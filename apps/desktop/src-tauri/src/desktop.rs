use crate::completion::{Actions, Completion};
use crate::diagnostics::Log;
use anyhow::{Context, Result, bail, ensure};
use compression_core::{
    BlockedOutput, ComparisonImage, ComparisonPair, JobPlan, JobReport, PerformanceOptions,
    PlanningFailures, Recipe, RecipeSourceRow, is_recipe_image, list_recipe_sources,
    plan_recipe_files_with_diagnostics, plan_recipe_selection_with_diagnostics,
    recipe_source_selection_key, run_job_with_output_digests, with_performance,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager, State, ipc::Channel};

mod audio_export;
mod delivery;
mod metadata;
mod proof_sheet;
mod video_export;
mod visual_preview;
use visual_preview::VisualPreview;

// The frontend receives a view of the plan. Only this native copy can be executed.
#[derive(Default)]
struct Session {
    id: u64,
    preview: Option<JobPlan>,
    video_id: u64,
    video_plan: Option<compression_core::video::VideoPlan>,
    video_batch_plan: Option<compression_core::video::batch::Plan>,
    audio_id: u64,
    audio_plans: Vec<(usize, compression_core::audio::AudioPlan)>,
    comparisons: Vec<Result<ComparisonPair, &'static str>>,
    proof_context: proof_sheet::ProofContext,
    delivery_approval: Option<compression_core::delivery::RepairPlan>,
    proof_sheet: Option<Arc<proof_sheet::Sheet>>,
    visual: VisualPreview,
    active: Option<Arc<AtomicBool>>,
    list_request: u64,
    list_cancel: Option<Arc<AtomicBool>>,
}

type SharedSession = Mutex<Session>;

impl Session {
    fn begin_media_check(&mut self) -> Result<Arc<AtomicBool>, String> {
        if self.active.is_some() {
            return Err("Ein Auftrag läuft bereits.".into());
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.active = Some(cancel.clone());
        Ok(cancel)
    }

    fn begin_video_plan(&mut self) -> Result<Arc<AtomicBool>, String> {
        let cancel = self.begin_media_check()?;
        self.video_plan = None;
        self.video_batch_plan = None;
        Ok(cancel)
    }

    fn begin_export(&mut self, id: u64, cancel: Arc<AtomicBool>) -> Option<JobPlan> {
        if self.active.is_some() || self.id != id {
            return None;
        }
        let plan = self.preview.take()?;
        self.visual.clear();
        self.active = Some(cancel);
        Some(plan)
    }

    fn comparison(
        &self,
        id: u64,
        index: usize,
        side: ComparisonSide,
    ) -> Result<ComparisonImage, String> {
        if self.id != id || self.active.is_some() {
            return Err(
                "Dieser Exportbericht ist nicht mehr für den Bildvergleich verfügbar.".into(),
            );
        }
        let pair = self
            .comparisons
            .get(index)
            .ok_or("Keine Vergleichsbilder für diese Berichtszeile.")?
            .as_ref()
            .map_err(|reason| reason.to_string())?;
        Ok(match side {
            ComparisonSide::Before => &pair.before,
            ComparisonSide::After => &pair.after,
        }
        .clone())
    }
}

#[derive(serde::Serialize)]
struct ExportResult {
    #[serde(flatten)]
    report: JobReport,
    completion: Completion,
    delivery_manifest: Option<Result<PathBuf, String>>,
    comparison_reasons: Vec<Option<&'static str>>,
}

#[derive(serde::Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum ComparisonSide {
    Before,
    After,
}

#[tauri::command]
async fn comparison_image(
    id: u64,
    index: usize,
    side: ComparisonSide,
    state: State<'_, SharedSession>,
    reader: State<'_, tauri::async_runtime::Mutex<()>>,
) -> Result<tauri::ipc::Response, String> {
    // A rapid sequence of row changes must not allocate a full-size native
    // image buffer or a blocking worker for every queued request.
    let _slot = reader.lock().await;
    let image = state.lock().unwrap().comparison(id, index, side)?;
    let bytes = tauri::async_runtime::spawn_blocking(move || image.read())
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| format!("{error:#}"))?;
    if state.lock().unwrap().id != id {
        return Err("Dieser Exportbericht ist nicht mehr für den Bildvergleich verfügbar.".into());
    }
    Ok(tauri::ipc::Response::new(bytes))
}

fn failure(error: anyhow::Error) -> Value {
    if let Some(failed) = error.downcast_ref::<PlanningFailures>() {
        json!({"message": "Die Vorschau enthält blockierte Ausgaben.", "blocked": failed.blocked_outputs})
    } else {
        json!({"message": format!("{error:#}")})
    }
}

fn load_recipe(selection: &str, file: Option<&Path>, draft: Option<Value>) -> Result<Recipe> {
    let data = match selection {
        "original" => r#"{"schema_version":1,"outputs":[{}]}"#,
        "smallest_pixel_exact" => {
            include_str!("../../../../examples/kleinste-pixelgleiche-png.json")
        }
        "edges" => include_str!("../../../../examples/fotokanten.json"),
        "editor" => return crate::editor::parse_draft(draft.context("Rezeptentwurf fehlt")?),
        "custom" => {
            let path = file.context("Bitte eine Rezeptdatei auswählen.")?;
            return serde_json::from_reader(
                File::open(path).with_context(|| format!("Rezept öffnen: {}", path.display()))?,
            )
            .context("JSON-Rezept lesen");
        }
        _ => bail!("Unbekannte Rezeptauswahl"),
    };
    Ok(serde_json::from_str(data)?)
}

fn container_output_directory(
    recipe: &Recipe,
    input: &Path,
    output: Option<&Path>,
) -> Result<PathBuf> {
    ensure!(
        input.is_absolute(),
        "Bitte einen vollständigen Ordner- oder ZIP-Pfad wählen."
    );
    ensure!(
        output.is_none_or(Path::is_absolute),
        "Bitte einen vollständigen Zielpfad wählen."
    );
    if output.is_none() && !recipe.use_input_folder {
        let base = if input.is_dir() {
            input
        } else {
            input.parent().context("Quellordner fehlt")?
        };
        Ok(base.join("Export"))
    } else {
        recipe.output_directory(input, output)
    }
}

fn prepare(
    input: PathBuf,
    files: Option<Vec<PathBuf>>,
    included_sources: Option<Vec<String>>,
    recipe: Recipe,
    output: Option<PathBuf>,
    cancel: &AtomicBool,
    on_blocked: impl FnMut(&BlockedOutput),
) -> Result<Option<JobPlan>> {
    if let Some(paths) = files {
        ensure!(
            output.as_deref().is_none_or(Path::is_absolute),
            "Bitte einen vollständigen Zielpfad wählen."
        );
        ensure!(
            input.as_os_str().is_empty() && included_sources.is_none(),
            "Bitte eine eindeutige Quellauswahl treffen."
        );
        let first = paths
            .first()
            .context("Bitte mindestens ein Bild hinzufügen.")?;
        ensure!(
            paths.iter().all(|p| p.is_absolute()),
            "Bitte vollständige Bildpfade wählen."
        );
        let destination = if output.is_none() && !recipe.use_input_folder {
            first.parent().context("Quellordner fehlt")?.join("Export")
        } else {
            recipe.files_output_directory(&paths, output.as_deref())?
        };
        return plan_recipe_files_with_diagnostics(
            recipe,
            &paths,
            &destination,
            cancel,
            on_blocked,
        );
    }
    let output = container_output_directory(&recipe, &input, output.as_deref())?;
    plan_recipe_selection_with_diagnostics(
        recipe,
        &input,
        &output,
        included_sources.as_deref(),
        cancel,
        on_blocked,
    )
}

#[tauri::command]
async fn list_sources(
    request: u64,
    input: PathBuf,
    selection: String,
    file: Option<PathBuf>,
    draft: Option<Value>,
    output: Option<PathBuf>,
    state: State<'_, SharedSession>,
) -> Result<Vec<RecipeSourceRow>, String> {
    let cancel = {
        let mut session = state.lock().unwrap();
        if request <= session.list_request {
            return Ok(Vec::new());
        }
        session.list_request = request;
        if let Some(previous) = session.list_cancel.take() {
            previous.store(true, Ordering::Relaxed);
        }
        if input.as_os_str().is_empty() {
            return Ok(Vec::new());
        }
        let cancel = Arc::new(AtomicBool::new(false));
        session.list_cancel = Some(cancel.clone());
        cancel
    };
    tauri::async_runtime::spawn_blocking(move || -> Result<_> {
        // The user can inspect a source before selecting their custom recipe.
        let selection =
            if selection == "custom" && file.as_deref().is_none_or(|p| p.as_os_str().is_empty()) {
                "original"
            } else {
                &selection
            };
        let recipe = load_recipe(selection, file.as_deref(), draft)?;
        let output = container_output_directory(&recipe, &input, output.as_deref())?;
        Ok(list_recipe_sources(&recipe, &input, &output, &cancel)?.unwrap_or_default())
    })
    .await
    .context("Quellen auflisten")
    .and_then(|result| result)
    .map_err(|error| format!("{error:#}"))
}

#[tauri::command]
async fn clipboard_files() -> Result<Vec<PathBuf>, String> {
    tauri::async_runtime::spawn_blocking(crate::clipboard::file_paths)
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| format!("{error:#}"))
}

#[tauri::command]
async fn classify_sources(paths: Vec<PathBuf>) -> Result<Value, String> {
    if paths.is_empty() {
        return Err("Bitte mindestens eine Quelle wählen.".into());
    }
    let videos = paths
        .iter()
        .filter(|path| {
            path.extension().is_some_and(|ext| {
                ext.eq_ignore_ascii_case("mp4") || ext.eq_ignore_ascii_case("mkv")
            }) && !path.is_dir()
        })
        .count();
    if videos > 0 {
        return if videos == paths.len() {
            Ok(json!("video"))
        } else {
            Err(
                "Bitte für den Videoexport ausschließlich MP4- oder MKV-Aufnahmen auswählen."
                    .into(),
            )
        };
    }
    let mut images = Vec::with_capacity(paths.len());
    let mut has_audio = false;
    for path in &paths {
        let info = path
            .metadata()
            .map_err(|error| format!("Quelle prüfen: {}: {error}", path.display()))?;
        let zip = path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"));
        if info.is_dir() || (info.is_file() && zip) {
            return if paths.len() == 1 {
                Ok(json!("container"))
            } else {
                Err("Bitte einen Ordner oder ein ZIP einzeln öffnen.".into())
            };
        }
        if info.is_file() && compression_core::audio::is_audio_path(path) {
            has_audio = true;
            continue;
        }
        if !info.is_file() || !is_recipe_image(path) {
            return Err(format!(
                "Kein unterstütztes Dateiformat: {}",
                path.display()
            ));
        }
        // Match the recipe planner's Windows path comparison, while retaining the
        // selected spelling for names, source reports and original-file actions.
        let canonical = path
            .canonicalize()
            .map_err(|error| format!("Bildpfad prüfen: {}: {error}", path.display()))?;
        images.push(json!({
            "selection_key": canonical.to_string_lossy().to_lowercase(),
            "input_bytes": info.len(),
        }));
    }
    if has_audio {
        if !images.is_empty() {
            return Err("Bitte für einen Audioexport nur Audiodateien zusammen wählen.".into());
        }
        return Ok(json!("audio"));
    }
    Ok(json!(images))
}

#[tauri::command]
fn log_status(log: State<'_, Log>) -> Value {
    log.status()
}

#[tauri::command]
fn set_window_appearance(
    window: tauri::Window,
    theme: Option<tauri::Theme>,
    background: [u8; 3],
    text: [u8; 3],
) -> Result<(), String> {
    use windows_sys::Win32::{
        Foundation::E_INVALIDARG,
        Graphics::Dwm::{DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DwmSetWindowAttribute},
    };

    window.set_theme(theme).map_err(|error| error.to_string())?;
    let hwnd = window.hwnd().map_err(|error| error.to_string())?;
    for (attribute, [r, g, b]) in [(DWMWA_CAPTION_COLOR, background), (DWMWA_TEXT_COLOR, text)] {
        let color = u32::from_le_bytes([r, g, b, 0]);
        // DWM copies this COLORREF during the call on the window's UI thread.
        let result = unsafe {
            DwmSetWindowAttribute(
                hwnd.0,
                attribute as u32,
                (&raw const color).cast(),
                size_of_val(&color) as u32,
            )
        };
        if result == E_INVALIDARG {
            // Earlier Windows versions use the native light/dark theme set above.
            return Ok(());
        }
        if result < 0 {
            return Err(format!(
                "Windows-Titelleiste einfärben: Fehler {result:#010x}"
            ));
        }
    }
    Ok(())
}

#[tauri::command]
fn open_log_folder(log: State<'_, Log>) -> Result<(), String> {
    log.open_folder().map_err(|error| error.to_string())
}

#[tauri::command]
fn log_ui_error(app: AppHandle, log: State<'_, Log>, message: String) {
    log.record(&app, None, "ui.error", "error", json!({"message":message}));
}

#[tauri::command]
async fn preview(
    input: PathBuf,
    files: Option<Vec<PathBuf>>,
    included_sources: Option<Vec<String>>,
    selection: String,
    file: Option<PathBuf>,
    draft: Option<Value>,
    output: Option<PathBuf>,
    performance: Option<PerformanceOptions>,
    state: State<'_, SharedSession>,
    reader: State<'_, tauri::async_runtime::Mutex<()>>,
    app: AppHandle,
) -> Result<Value, Value> {
    let cancel = Arc::new(AtomicBool::new(false));
    let id = {
        let mut session = state.lock().unwrap();
        if session.active.is_some() {
            let detail = json!({"message":"Ein Auftrag läuft bereits."});
            app.state::<Log>().record(
                &app,
                Some(session.id),
                "preview.rejected",
                "warning",
                detail.clone(),
            );
            return Err(detail);
        }
        session.preview = None;
        session.comparisons.clear();
        session.proof_sheet = None;
        session.delivery_approval = None;
        session.proof_context = Default::default();
        session.visual.reset();
        session.active = Some(cancel.clone());
        session.id += 1;
        session.id
    };
    let log = app.state::<Log>();
    log.record(
        &app,
        Some(id),
        "preview.start",
        "info",
        json!({"input":input,"files":files,"included_sources":included_sources.as_deref(),"recipe":selection,"recipe_file":file,"draft_outputs":draft.as_ref().and_then(|v| v["outputs"].as_array()).map(Vec::len),"output":output}),
    );
    let file_count = files.as_ref().map_or(0, Vec::len);
    let container = files.is_none().then(|| input.clone());
    let worker = app.clone();
    let _slot = reader.lock().await;
    let result = tauri::async_runtime::spawn_blocking(move || {
        let log = worker.state::<Log>();
        with_performance(performance.unwrap_or_default(), || {
            let recipe = load_recipe(&selection, file.as_deref(), draft)?;
            let context = proof_sheet::ProofContext::new(&recipe, files.as_deref());
            let plan = prepare(input, files, included_sources, recipe, output, &cancel, |row| {
                log.record(&worker, Some(id), "preview.blocked", "error",
                    json!({"source":row.source,"archive_member":row.archive_member,"destination":row.destination,"message":row.message}));
            })?;
            Ok(plan.map(|plan| (plan, context)))
        })
    })
    .await;
    let mut session = state.lock().unwrap();
    session.active = None;
    let Some((plan, context)) = result
        .context("Vorschau erstellen")
        .and_then(|v| v)
        .map_err(|error| {
            log.record(
                &app,
                Some(id),
                "preview.failed",
                "error",
                json!({"message":format!("{error:#}")}),
            );
            failure(error)
        })?
    else {
        let detail = json!({"message":"Vorschau abgebrochen."});
        log.record(&app, Some(id), "preview.cancelled", "info", detail.clone());
        return Err(detail);
    };
    let source_rows = container
        .map(|root| planned_source_rows(&root, &plan))
        .transpose()
        .map_err(failure)?;
    log.record(
        &app,
        Some(id),
        "preview.ready",
        "info",
        json!({"sources":source_rows.as_ref().map_or(file_count, Vec::len),
            "outputs":plan.inputs.iter().map(|i|i.outputs.len()).sum::<usize>(),
            "omitted_variants":plan.omitted_variants.len(),"output":plan.output_root}),
    );
    let reasons: Vec<Vec<_>> = plan
        .inputs
        .iter()
        .map(|input| {
            input
                .outputs
                .iter()
                .map(|output| {
                    plan.performance
                        .as_ref()
                        .map_or_else(
                            || output.check_visual_preview(),
                            |p| output.check_visual_preview_for_limits(&p.limits),
                        )
                        .err()
                        .map(|error| error.to_string())
                })
                .collect()
        })
        .collect();
    let view =
        json!({"id":id, "plan":&plan, "source_rows":source_rows, "visual_preview_reasons":reasons});
    if plan.inputs.is_empty() {
        session.proof_sheet = Some(Arc::new(context.sheet(
            &[],
            &plan.omitted_variants,
            u64::MAX,
        )));
    }
    session.proof_context = context;
    session.preview = Some(plan);
    Ok(view)
}

fn planned_source_rows(root: &Path, plan: &JobPlan) -> Result<Vec<RecipeSourceRow>> {
    let mut sources = BTreeMap::new();
    for input in &plan.inputs {
        let output = input
            .outputs
            .first()
            .context("Ausgabe im Quellenplan fehlt")?;
        sources.insert((&output.source, &output.archive_member), output.input_bytes);
    }
    for omitted in &plan.omitted_variants {
        sources.insert(
            (&omitted.source, &omitted.archive_member),
            omitted.input_bytes,
        );
    }
    sources
        .into_iter()
        .map(|((source, member), size)| {
            let name = member
                .as_deref()
                .map(Path::new)
                .unwrap_or(source)
                .file_name()
                .context("Dateiname fehlt")?
                .to_string_lossy()
                .into_owned();
            Ok(RecipeSourceRow {
                name,
                source: source.clone(),
                archive_member: member.clone(),
                input_bytes: size as u64,
                selection_key: recipe_source_selection_key(root, source, member.as_deref())?,
            })
        })
        .collect()
}

#[tauri::command]
async fn estimate_size(
    id: u64,
    state: State<'_, SharedSession>,
    reader: State<'_, tauri::async_runtime::Mutex<()>>,
) -> Result<compression_core::SizeEstimate, String> {
    let cancel = Arc::new(AtomicBool::new(false));
    let plan = state
        .lock()
        .unwrap()
        .begin_export(id, cancel.clone())
        .ok_or("Bitte die Vorschau neu erstellen.")?;
    let _slot = reader.lock().await;
    let result = tauri::async_runtime::spawn_blocking(move || {
        let result = plan.estimate_size(&cancel);
        (plan, result)
    })
    .await;
    let mut session = state.lock().unwrap();
    session.active = None;
    let (plan, estimate) = result.map_err(|error| error.to_string())?;
    session.preview = Some(plan);
    estimate.map_err(|error| format!("{error:#}"))
}

#[tauri::command]
async fn export(
    id: u64,
    progress: Channel<Value>,
    actions: Option<Actions>,
    save_manifest: Option<bool>,
    state: State<'_, SharedSession>,
    reader: State<'_, tauri::async_runtime::Mutex<()>>,
    app: AppHandle,
) -> Result<ExportResult, Value> {
    let cancel = Arc::new(AtomicBool::new(false));
    let (plan, proof_context) = {
        let mut session = state.lock().unwrap();
        let Some(plan) = session.begin_export(id, cancel.clone()) else {
            let detail = json!({"message":"Bitte die Vorschau neu erstellen."});
            app.state::<Log>()
                .record(&app, Some(id), "export.rejected", "warning", detail.clone());
            return Err(detail);
        };
        (plan, std::mem::take(&mut session.proof_context))
    };
    let log = app.state::<Log>();
    log.record(
        &app,
        Some(id),
        "export.start",
        "info",
        json!({"output":plan.output_root}),
    );
    let worker = app.clone();
    let _slot = reader.lock().await;
    let result = tauri::async_runtime::spawn_blocking(move || -> Result<_> {
        let log = worker.state::<Log>();
        let output_root = plan.output_root.clone();
        let expected = plan.inputs.iter().map(|input| input.outputs.len()).sum();
        let manifest_path = if save_manifest.unwrap_or(false) {
            let path = delivery::path(&plan)?;
            compression_core::delivery::validate_manifest_export(&path, &plan)?;
            Some(path)
        } else {
            None
        };
        let report = run_job_with_output_digests(
            plan,
            &cancel,
            true,
            |event| {
                let level = if event.status == "error" {
                    "error"
                } else {
                    "info"
                };
                let detail = json!(event);
                log.record(&worker, Some(id), "export.output", level, detail.clone());
                let _ = progress.send(detail);
            },
            |action| {
                log.record(
                    &worker,
                    Some(id),
                    "export.original",
                    if action.status == "error" {
                        "error"
                    } else {
                        "info"
                    },
                    json!(action),
                );
            },
        )?;
        log.record(
            &worker,
            Some(id),
            "export.finished",
            match report.status {
                "error" => "error",
                "partial" => "warning",
                _ => "info",
            },
            json!({"status":report.status, "outputs":report.outputs.len()}),
        );
        let delivery_manifest = manifest_path.map(|path| {
            compression_core::delivery::create_manifest(&path, path.parent().unwrap(), &report)
                .map(|_| path)
                .map_err(|error| format!("{error:#}"))
        });
        let completion = crate::completion::finish(
            &worker,
            id,
            actions.unwrap_or_default(),
            output_root.as_deref(),
            expected,
            !matches!(delivery_manifest, Some(Err(_))),
            &report,
            &cancel,
        );
        let comparisons = report.comparison_pairs();
        let proof_sheet = proof_context.sheet(
            &report.outputs,
            &report.omitted_variants,
            report.performance.preview.limits.ram_budget_bytes,
        );
        let comparison_reasons = comparisons
            .iter()
            .map(|pair| pair.as_ref().err().copied())
            .collect();
        Ok((
            ExportResult {
                report,
                completion,
                delivery_manifest,
                comparison_reasons,
            },
            comparisons,
            proof_sheet,
        ))
    })
    .await;
    let mut session = state.lock().unwrap();
    session.active = None;
    result
        .context("Stapelexport ausführen")
        .and_then(|v| v)
        .map(|(response, comparisons, proof_sheet)| {
            session.comparisons = comparisons;
            session.proof_sheet = Some(Arc::new(proof_sheet));
            response
        })
        .map_err(|error| {
            log.record(
                &app,
                Some(id),
                "export.failed",
                "error",
                json!({"message":format!("{error:#}")}),
            );
            failure(error)
        })
}

#[tauri::command]
fn cancel(app: AppHandle, state: State<'_, SharedSession>) {
    let session = state.lock().unwrap();
    if let Some(cancel) = &session.active {
        cancel.store(true, Ordering::Relaxed);
        app.state::<Log>().record(
            &app,
            Some(session.id),
            "cancel.requested",
            "info",
            json!({}),
        );
    }
}

pub fn run(portable: Option<crate::startup::PortableData>) -> tauri::Result<()> {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(SharedSession::default())
        .manage(tauri::async_runtime::Mutex::new(()))
        .setup(move |app| {
            let log_dir = std::env::var_os("COMPRESSION_TOOL_LOG_DIR").map(PathBuf::from)
                .or_else(|| portable.as_ref().map(|data| data.logs.clone()));
            let directory = match log_dir {
                Some(path) => Ok(path),
                None => app.path().app_local_data_dir().map(|p| p.join("logs")).map_err(Into::into),
            };
            let log = Log::start(directory);
            log.record(app.handle(), None, "session.start", "info",
                json!({"version":app.package_info().version.to_string(),"pid":std::process::id(),"exe":std::env::current_exe().ok()}));
            app.manage(log);
            // Configure the profile before WebView2 creates the first window.
            let config = &app.config().app.windows[0];
            let window = tauri::WebviewWindowBuilder::from_config(app.handle(), config)
                .and_then(|builder| {
                    let builder = match portable {
                        Some(data) => builder.data_directory(data.profile),
                        None => builder,
                    };
                    let language = crate::startup::system_language();
                    builder
                        .initialization_script(format!("window.__FX_SYSTEM_LANGUAGE__ = '{language}';"))
                        .build()
                });
            if let Err(error) = window {
                let reason = crate::startup::system_text(
                    "Das Programmfenster konnte nicht geöffnet werden.\n\nPrüfe die Microsoft Edge WebView2 Runtime und die Schreibrechte des Datenordners.",
                    "The application window could not be opened.\n\nCheck the Microsoft Edge WebView2 Runtime and make sure you can write to the data folder.",
                );
                crate::startup::show_error(&format!("{reason}\n\n{error}"));
                app.handle().exit(1);
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let state = window.state::<SharedSession>();
                let mut session = state.lock().unwrap();
                session.visual.clear();
                if let Some(listing) = &session.list_cancel {
                    listing.store(true, Ordering::Relaxed);
                }
                if let Some(active) = &session.active {
                    // Let the active output finish and show the cancellation report.
                    api.prevent_close();
                    active.store(true, Ordering::Relaxed);
                    window.state::<Log>().record(window.app_handle(), Some(session.id), "cancel.requested", "info", json!({"reason":"window_close"}));
                }
            }
        })
        .invoke_handler(tauri::generate_handler![list_sources, preview, estimate_size, export, comparison_image, proof_sheet::proof_page, proof_sheet::proof_image, delivery::check_delivery, delivery::repair_delivery, visual_preview::preview_variant, visual_preview::measure_preview_variant, visual_preview::preview_variant_image, visual_preview::release_variant_preview, video_export::inspect_video, video_export::inspect_video_batch, video_export::plan_video, video_export::export_video, video_export::plan_video_batch, video_export::export_video_batch, metadata::inspect_metadata, metadata::export_metadata, audio_export::plan_audio, audio_export::export_audio, cancel, log_status, open_log_folder, log_ui_error, set_window_appearance, classify_sources, clipboard_files, crate::editor::read_editor_recipe, crate::editor::save_editor_recipe, crate::updates::newer_release_version, crate::updates::open_release_page])
        .run(tauri::generate_context!())
}

#[cfg(test)]
mod completion_session_tests {
    use super::*;

    #[test]
    fn image_access_requires_the_current_idle_report_and_a_supported_row() {
        let mut session = Session {
            id: 8,
            comparisons: vec![Err("Übersprungen")],
            ..Default::default()
        };
        assert!(
            session
                .comparison(7, 0, ComparisonSide::Before)
                .err()
                .unwrap()
                .contains("Exportbericht")
        );
        assert!(
            session
                .comparison(8, 1, ComparisonSide::After)
                .err()
                .unwrap()
                .contains("Berichtszeile")
        );
        assert_eq!(
            session
                .comparison(8, 0, ComparisonSide::After)
                .err()
                .unwrap(),
            "Übersprungen"
        );
        session.active = Some(Arc::new(AtomicBool::new(false)));
        assert!(
            session
                .comparison(8, 0, ComparisonSide::Before)
                .err()
                .unwrap()
                .contains("Exportbericht")
        );
    }

    #[test]
    fn export_id_can_only_consume_the_preview_once() {
        let mut session = Session {
            id: 42,
            preview: Some(JobPlan {
                schema_version: 1,
                output_root: None,
                inputs: vec![],
                omitted_variants: vec![],
                performance_options: PerformanceOptions::default(),
                performance: None,
            }),
            ..Default::default()
        };
        let token = || Arc::new(AtomicBool::new(false));
        assert!(session.begin_export(41, token()).is_none());
        assert!(session.begin_export(42, token()).is_some());
        assert!(session.begin_export(42, token()).is_none());
        session.active = None;
        assert!(session.begin_export(42, token()).is_none());
    }
}
