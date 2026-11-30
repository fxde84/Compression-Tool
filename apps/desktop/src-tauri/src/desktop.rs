use anyhow::{Context, Result, bail, ensure};
use compression_core::{
    JobPlan, JobReport, PlanningFailures, Recipe, plan_recipe, run_job_with_progress,
};
use serde_json::{Value, json};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{Manager, State, ipc::Channel};

// The frontend receives a view of the plan. Only this native copy can be executed.
#[derive(Default)]
struct Session {
    id: u64,
    preview: Option<JobPlan>,
    active: Option<Arc<AtomicBool>>,
}

type SharedSession = Mutex<Session>;

fn failure(error: anyhow::Error) -> Value {
    if let Some(failed) = error.downcast_ref::<PlanningFailures>() {
        json!({"message": "Die Vorschau enthält blockierte Ausgaben.", "blocked": failed.blocked_outputs})
    } else {
        json!({"message": format!("{error:#}")})
    }
}

fn load_recipe(selection: &str, file: Option<&Path>) -> Result<Recipe> {
    let data = match selection {
        "original" => r#"{"schema_version":1,"outputs":[{}]}"#,
        "sizes" => include_str!("../../../../examples/mehrgroessen.json"),
        "edges" => include_str!("../../../../examples/fotokanten.json"),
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

fn prepare(
    input: PathBuf,
    selection: String,
    file: Option<PathBuf>,
    output: Option<PathBuf>,
    cancel: &AtomicBool,
) -> Result<JobPlan> {
    ensure!(
        input.is_absolute(),
        "Bitte einen vollständigen Ordner- oder ZIP-Pfad wählen."
    );
    ensure!(
        output.as_ref().is_none_or(|p| p.is_absolute()),
        "Bitte einen vollständigen Zielpfad wählen."
    );
    let recipe = load_recipe(&selection, file.as_deref())?;
    let output = if output.is_none() && !recipe.use_input_folder {
        let base = if input.is_dir() {
            input.as_path()
        } else {
            input.parent().context("Quellordner fehlt")?
        };
        base.join("Export")
    } else {
        recipe.output_directory(&input, output.as_deref())?
    };
    plan_recipe(recipe, &input, &output, cancel)?.context("Vorschau abgebrochen.")
}

#[tauri::command]
async fn preview(
    input: PathBuf,
    selection: String,
    file: Option<PathBuf>,
    output: Option<PathBuf>,
    state: State<'_, SharedSession>,
) -> Result<Value, Value> {
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut session = state.lock().unwrap();
        if session.active.is_some() {
            return Err(json!({"message":"Ein Auftrag läuft bereits."}));
        }
        session.preview = None;
        session.active = Some(cancel.clone());
    }
    let result = tauri::async_runtime::spawn_blocking(move || {
        prepare(input, selection, file, output, &cancel)
    })
    .await;
    let mut session = state.lock().unwrap();
    session.active = None;
    let plan = result
        .context("Vorschau erstellen")
        .and_then(|v| v)
        .map_err(failure)?;
    session.id += 1;
    let view = json!({"id":session.id, "plan":&plan});
    session.preview = Some(plan);
    Ok(view)
}

#[tauri::command]
async fn export(
    id: u64,
    progress: Channel<Value>,
    state: State<'_, SharedSession>,
) -> Result<JobReport, Value> {
    let cancel = Arc::new(AtomicBool::new(false));
    let plan = {
        let mut session = state.lock().unwrap();
        if session.active.is_some() || session.id != id || session.preview.is_none() {
            return Err(json!({"message":"Bitte die Vorschau neu erstellen."}));
        }
        session.active = Some(cancel.clone());
        session.preview.take().unwrap()
    };
    let result = tauri::async_runtime::spawn_blocking(move || {
        run_job_with_progress(plan, &cancel, |event| {
            let _ = progress.send(json!(event));
        })
    })
    .await;
    state.lock().unwrap().active = None;
    result
        .context("Stapelexport ausführen")
        .and_then(|v| v)
        .map_err(failure)
}

#[tauri::command]
fn cancel(state: State<'_, SharedSession>) {
    if let Some(cancel) = &state.lock().unwrap().active {
        cancel.store(true, Ordering::Relaxed);
    }
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(SharedSession::default())
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let state = window.state::<SharedSession>();
                if let Some(active) = &state.lock().unwrap().active {
                    // Let the active output finish and show the cancellation report.
                    api.prevent_close();
                    active.store(true, Ordering::Relaxed);
                }
            }
        })
        .invoke_handler(tauri::generate_handler![preview, export, cancel])
        .run(tauri::generate_context!())
        .expect("Windows-Oberfläche starten");
}
