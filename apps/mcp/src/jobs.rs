use crate::{access::Access, report_file};
use anyhow::{Context, Result, bail, ensure};
use compression_core::{
    JobPlan, Operation, OriginalAction, Preset, Recipe, audio, check_image,
    plan_recipe_files_with_diagnostics, plan_recipe_with_diagnostics, run_job_with_output_digests,
    video,
};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{SystemTime, UNIX_EPOCH};

const SESSION_LIMIT: usize = 32;

mod delivery;
pub(crate) use delivery::DeliveryMode;
mod report;
use report::FinishedReport;
pub(crate) use report::ReportArgs;

#[derive(Default, Serialize)]
struct PendingPng {
    fast: usize,
    fast_rgba: usize,
    adaptive: usize,
    thorough: usize,
    smallest_pixel_exact: usize,
    smallest_pixel_exact_rgba: usize,
}

#[derive(Default, Serialize)]
struct Workload {
    total_outputs: usize,
    omitted_variants: usize,
    existing_outputs: usize,
    pending_png: PendingPng,
    #[serde(skip_serializing_if = "Option::is_none")]
    hint: Option<&'static str>,
}

impl Workload {
    fn from_plan(plan: &JobPlan) -> Self {
        let mut work = Self {
            omitted_variants: plan.omitted_variants.len(),
            ..Self::default()
        };
        for output in plan.inputs.iter().flat_map(|input| &input.outputs) {
            work.total_outputs += 1;
            if output.destination_exists {
                work.existing_outputs += 1;
                continue;
            }
            if matches!(
                output.operation,
                Operation::OptimizePngLossless | Operation::ResizeToPngLossless
            ) {
                let count = match output.preset {
                    Preset::Fast => &mut work.pending_png.fast,
                    Preset::FastRgba => &mut work.pending_png.fast_rgba,
                    Preset::Adaptive => &mut work.pending_png.adaptive,
                    Preset::Thorough => &mut work.pending_png.thorough,
                    Preset::WebpMaxLossless => continue,
                    Preset::SmallestPixelExact => &mut work.pending_png.smallest_pixel_exact,
                    Preset::SmallestPixelExactRgba => {
                        &mut work.pending_png.smallest_pixel_exact_rgba
                    }
                };
                *count += 1;
            }
        }
        if work.pending_png.smallest_pixel_exact + work.pending_png.smallest_pixel_exact_rgba > 0 {
            work.hint = Some(
                "Die smallest_pixel_exact-Presets suchen zusätzliche verlustfreie PNG-Kodierungen. Für eine Laufzeitschätzung einige repräsentative Quellen mit demselben Rezept in ein freies Ziel exportieren. fast und fast_rgba verwenden weniger Kompressionsversuche bei derselben Skalierung.",
            );
        } else if work.pending_png.adaptive > 0 {
            work.hint = Some(
                "adaptive startet mit schneller PNG-Kompression und wählt weitere verlustfreie Versuche nach dem Bildinhalt. Der Zeitbedarf hängt vom Motiv ab.",
            );
        }
        work
    }
}

enum Approved {
    Images {
        plan: JobPlan,
        output: PathBuf,
        record: bool,
    },
    Repair(delivery::Review),
    Video(video::VideoPlan),
    Audio(audio::AudioPlan),
    VideoBatch(video::batch::Plan),
}

fn validate_media_paths(access: &Access, source: &Path, destination: &Path) -> Result<()> {
    access
        .source
        .file(source.strip_prefix(&access.source.path)?)?;
    access
        .output
        .destination(destination.strip_prefix(&access.output.path)?)?;
    Ok(())
}

impl Approved {
    fn validate(&self, access: &Access) -> Result<()> {
        let (source, destination) = match self {
            Self::Images {
                plan,
                output,
                record,
            } => {
                access.validate_plan(plan, output)?;
                if *record {
                    let path = delivery::manifest_path(access, output)?;
                    compression_core::delivery::validate_manifest_export(&path, plan)?;
                }
                return Ok(());
            }
            Self::Repair(review) => return review.validate(access),
            Self::VideoBatch(batch) => {
                for plan in batch.items.iter().filter_map(|row| row.plan.as_ref()) {
                    // Missing sources and an occupied directory are row errors.
                    // Invalid grants must stop the job before the worker starts.
                    access
                        .source
                        .source_candidate(plan.source.path.strip_prefix(&access.source.path)?)?;
                    access.output.destination_candidate(
                        plan.destination.strip_prefix(&access.output.path)?,
                    )?;
                }
                return Ok(());
            }
            Self::Video(plan) => (&plan.source.path, &plan.destination),
            Self::Audio(plan) => (&plan.source.path, &plan.destination),
        };
        validate_media_paths(access, source, destination)
    }

    fn run(
        self,
        access: &Access,
        id: &str,
        cancel: &AtomicBool,
        completed: &AtomicUsize,
    ) -> Result<FinishedReport> {
        self.validate(access)?;
        match self {
            Self::Repair(review) => review.run(access, id, cancel),
            Self::Images {
                plan,
                output,
                record,
            } => {
                let report = run_job_with_output_digests(
                    plan,
                    cancel,
                    record,
                    |event| {
                        if event.status != "started" {
                            completed.fetch_add(1, Ordering::Relaxed);
                        }
                    },
                    |_| {},
                )?;
                let file = report_file::save(&access.output, id, &report);
                let manifest = (record && report.status == "completed").then(|| {
                    let path = delivery::manifest_path(access, &output)?;
                    compression_core::delivery::create_manifest(&path, &output, &report)?;
                    Ok(path.strip_prefix(&access.output.path)?.to_owned())
                });
                let mut finished = FinishedReport::new(report, file);
                finished.set_manifest(manifest);
                Ok(finished)
            }
            Self::VideoBatch(plan) => {
                let report = video::batch::run_guarded(
                    &plan,
                    cancel,
                    |item| validate_media_paths(access, &item.source.path, &item.destination),
                    |_, row| {
                        if row.is_some_and(|r| r.status != "cancelled") {
                            completed.fetch_add(1, Ordering::Relaxed);
                        }
                    },
                )?;
                let file = report_file::save(&access.output, id, &report);
                Ok(FinishedReport::video_batch(report, file))
            }
            Self::Video(plan) => {
                let report = video::run(&plan, cancel)?;
                let file = report_file::save(&access.output, id, &report);
                FinishedReport::media(&report, file)
            }
            Self::Audio(plan) => {
                let report = audio::run(&plan, cancel)?;
                let file = report_file::save(&access.output, id, &report);
                FinishedReport::media(&report, file)
            }
        }
    }
}

enum Phase {
    Planned(Approved),
    Running(Arc<AtomicBool>),
    Finished(Arc<FinishedReport>),
    Failed(String),
}

struct Entry {
    phase: Phase,
    completed: Arc<AtomicUsize>,
    total: usize,
}

impl Entry {
    fn status(&self, job_id: &str) -> Result<Value> {
        let status = match &self.phase {
            Phase::Planned(_) => bail!("Auftrag wurde noch nicht gestartet"),
            Phase::Running(cancel) if cancel.load(Ordering::Relaxed) => "cancelling",
            Phase::Running(_) => "running",
            Phase::Finished(finished) => finished.status(),
            Phase::Failed(_) => "error",
        };
        let mut result = json!({"job_id":job_id,"status":status,
            "completed_outputs":self.completed.load(Ordering::Relaxed),"total_outputs":self.total});
        match &self.phase {
            Phase::Failed(message) => result["message"] = json!(message),
            Phase::Finished(finished) => {
                finished.add_file_info(&mut result);
                finished.add_video_limit(&mut result);
            }
            _ => {}
        }
        Ok(result)
    }
}

#[derive(Default)]
struct Registry {
    next: u64,
    entries: BTreeMap<u64, Entry>,
    worker: Option<JoinHandle<()>>,
}

fn lock(registry: &Mutex<Registry>) -> MutexGuard<'_, Registry> {
    registry
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(crate) struct Jobs {
    access: Arc<Access>,
    registry: Arc<Mutex<Registry>>,
    closing: AtomicBool,
    session: String,
}

impl Jobs {
    pub(crate) fn new(source_root: PathBuf, output_root: PathBuf) -> Result<Self> {
        Ok(Self {
            access: Arc::new(Access::new(source_root, output_root)?),
            registry: Arc::new(Mutex::new(Registry::default())),
            closing: AtomicBool::new(false),
            session: format!(
                "{:x}-{:x}",
                std::process::id(),
                SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
            ),
        })
    }

    fn open(&self) -> Result<()> {
        ensure!(!self.closing.load(Ordering::Acquire), "Server wird beendet");
        Ok(())
    }

    fn key(&self, id: &str, kind: &str) -> Result<u64> {
        id.strip_prefix(&format!("{kind}-{}-", self.session))
            .filter(|tail| tail.len() <= 20)
            .and_then(|tail| tail.parse().ok())
            .context("Unbekannte Sitzungs-ID")
    }

    pub(crate) fn get_capabilities(&self) -> Result<Value> {
        Ok(json!({
            "core": compression_core::capabilities(),
            "tools": ["get_capabilities","plan_job","run_job","get_job_status","get_report","cancel_job","check_images","get_delivery_page","inspect_video","plan_video","plan_video_batch","inspect_audio","plan_audio"],
            "source_root": self.access.source.path, "output_root": self.access.output.path,
            "delivery_modes":["record","check"],
            "original_actions": ["keep"], "path_mode": "relative_to_root",
            "on_conflict": "skip", "max_active_jobs": 1, "max_session_plans": SESSION_LIMIT,
            "reports": {"views":["auto","summary","page"],"file_root":"output","digest":"sha256",
                "max_inline_bytes":report::MAX_BYTES,"max_page_output_bytes":report::MAX_BYTES,
                "default_page_rows":report::DEFAULT_ROWS,"max_page_rows":report::MAX_ROWS},
            "check_images_formats": ["png","jpeg","webp","tiff","heic","gif","psd"]
        }))
    }

    pub(crate) fn plan_job(
        &self,
        recipe: Value,
        files: Option<Vec<PathBuf>>,
        input: Option<PathBuf>,
        output: PathBuf,
        delivery_mode: Option<DeliveryMode>,
    ) -> Result<Value> {
        self.open()?;
        let recipe: Recipe = serde_json::from_value(recipe).context("Ungültiges Rezept")?;
        ensure!(
            recipe.original_action == OriginalAction::Keep,
            "MCP bewahrt die Originaldateien (original_action: keep)"
        );
        recipe.validate_settings()?;
        let target = self.access.output.directory(&output)?;
        let mut folders = Vec::new();
        for variant in &recipe.outputs {
            let folder = self
                .access
                .output
                .directory(&output.join(&variant.folder))?;
            if !folders.contains(&folder) {
                folders.push(folder);
            }
        }
        // The core derives final filenames from metadata and ZIP members. Check
        // existing output trees before it resolves names against the filesystem.
        for folder in &folders {
            if folder.exists() {
                self.access.check_tree(folder, &[], &self.closing)?;
            }
        }
        let plan = match (files, input) {
            (Some(files), None) => {
                ensure!(!files.is_empty(), "Dateiliste ist leer");
                let paths = files
                    .iter()
                    .map(|file| self.access.source.file(file))
                    .collect::<Result<Vec<_>>>()?;
                plan_recipe_files_with_diagnostics(recipe, &paths, &target, &self.closing, |_| {})?
            }
            (None, Some(input)) => {
                let source = self.access.source.container(&input)?;
                if source.is_dir() {
                    let same = target.exists() && same_file::is_same_file(&source, &target)?;
                    let excluded = if same {
                        &folders[..]
                    } else {
                        std::slice::from_ref(&target)
                    };
                    self.access.check_tree(&source, excluded, &self.closing)?;
                }
                plan_recipe_with_diagnostics(recipe, &source, &target, &self.closing, |_| {})?
            }
            _ => bail!("Genau eine Quelle wählen: files oder input"),
        }
        .context("Planung abgebrochen")?;
        self.access.validate_plan(&plan, &target)?;
        if matches!(delivery_mode, Some(DeliveryMode::Check)) {
            return self.check_delivery(plan, target);
        }
        let record = matches!(delivery_mode, Some(DeliveryMode::Record));
        if record {
            let path = delivery::manifest_path(&self.access, &target)?;
            compression_core::delivery::validate_manifest_export(&path, &plan)?;
        }
        let workload = Workload::from_plan(&plan);
        let view = serde_json::to_value(&plan)?;
        let id = self.register(
            Approved::Images {
                plan,
                output: target,
                record,
            },
            workload.total_outputs,
        )?;
        Ok(json!({"plan_id":id, "plan":view, "workload":workload}))
    }

    pub(crate) fn inspect_video(&self, source: &Path) -> Result<Value> {
        self.open()?;
        let path = self.access.source.file(source)?;
        Ok(serde_json::to_value(video::inspect(&path)?)?)
    }

    pub(crate) fn plan_video(
        &self,
        source: &Path,
        destination: &Path,
        audio_stream: Option<u32>,
        max_bytes: Option<u64>,
    ) -> Result<Value> {
        self.open()?;
        let path = self.access.source.file(source)?;
        let target = self.access.output.destination(destination)?;
        let plan = video::plan_cancellable_with_limit(
            &path,
            &target,
            audio_stream,
            max_bytes,
            &self.closing,
        )?;
        self.register_media(
            serde_json::to_value(&plan)?,
            plan.destination_exists,
            Approved::Video(plan),
        )
    }

    pub(crate) fn inspect_audio(&self, source: &Path) -> Result<Value> {
        self.open()?;
        let path = self.access.source.file(source)?;
        Ok(serde_json::to_value(audio::inspect_cancellable(
            &path,
            &self.closing,
        )?)?)
    }

    pub(crate) fn plan_audio(
        &self,
        source: &Path,
        destination: &Path,
        bitrate_kbps: Option<u32>,
    ) -> Result<Value> {
        self.open()?;
        let path = self.access.source.file(source)?;
        let target = self.access.output.destination(destination)?;
        let plan = audio::plan_cancellable(&path, &target, bitrate_kbps, &self.closing)?;
        self.register_media(
            serde_json::to_value(&plan)?,
            plan.destination_exists,
            Approved::Audio(plan),
        )
    }

    fn register_media(
        &self,
        view: Value,
        destination_exists: bool,
        approved: Approved,
    ) -> Result<Value> {
        approved.validate(&self.access)?;
        let id = self.register(approved, 1)?;
        let existing = usize::from(destination_exists);
        Ok(
            json!({"plan_id":id, "plan":view, "workload":{"total_outputs":1,"existing_outputs":existing}}),
        )
    }

    pub(crate) fn plan_video_batch(&self, args: crate::VideoBatchArgs) -> Result<Value> {
        self.open()?;
        let output_root = self.access.output.directory(&args.output_root)?;
        let mut items = Vec::with_capacity(args.items.len());
        for item in args.items {
            let source = self.access.source.source_candidate(&item.source)?;
            let target = video::batch::destination(&output_root, &source, args.format)?;
            self.access
                .output
                .destination_candidate(target.strip_prefix(&self.access.output.path)?)?;
            items.push(video::batch::Item {
                source,
                audio_stream_index: item.audio_stream_index,
                max_bytes: item.max_bytes,
            });
        }
        let request = video::batch::Request {
            output_root,
            format: args.format,
            items,
        };
        let plan = video::batch::plan_guarded(&request, &self.closing, |item, target| {
            validate_media_paths(&self.access, &item.source, target)
        })?;
        let total = plan.items.len();
        let existing = plan
            .items
            .iter()
            .filter_map(|row| row.plan.as_ref())
            .filter(|item| item.destination_exists)
            .count();
        let errors = plan.items.iter().filter(|row| row.error.is_some()).count();
        let view = serde_json::to_value(&plan)?;
        let approved = Approved::VideoBatch(plan);
        approved.validate(&self.access)?;
        let id = self.register(approved, total)?;
        Ok(
            json!({"plan_id":id, "plan":view, "workload":{"total_outputs":total,
            "existing_outputs":existing, "planning_errors":errors}}),
        )
    }

    fn register(&self, approved: Approved, total: usize) -> Result<String> {
        let mut registry = lock(&self.registry);
        self.open()?;
        if registry.entries.len() >= SESSION_LIMIT {
            let oldest = registry
                .entries
                .iter()
                .find(|(_, entry)| !matches!(entry.phase, Phase::Running(_)))
                .map(|(key, _)| *key)
                .context("Alle Sitzungsplätze belegt")?;
            registry.entries.remove(&oldest);
        }
        registry.next += 1;
        let key = registry.next;
        registry.entries.insert(
            key,
            Entry {
                phase: Phase::Planned(approved),
                total,
                completed: Arc::new(AtomicUsize::new(0)),
            },
        );
        Ok(format!("plan-{}-{key}", self.session))
    }

    pub(crate) fn run_job(&self, plan_id: &str) -> Result<Value> {
        let key = self.key(plan_id, "plan")?;
        let job_id = format!("job-{}-{key}", self.session);
        let mut registry = lock(&self.registry);
        self.open()?;
        let entry = registry
            .entries
            .get(&key)
            .context("Plan ist abgelaufen oder unbekannt")?;
        let Phase::Planned(approved) = &entry.phase else {
            return entry.status(&job_id);
        };
        ensure!(
            !registry
                .entries
                .values()
                .any(|entry| matches!(entry.phase, Phase::Running(_))),
            "Ein anderer Export läuft bereits"
        );
        approved.validate(&self.access)?;
        let cancel = Arc::new(AtomicBool::new(false));
        let entry = registry.entries.get_mut(&key).unwrap();
        let completed = Arc::clone(&entry.completed);
        let Phase::Planned(approved) =
            std::mem::replace(&mut entry.phase, Phase::Running(Arc::clone(&cancel)))
        else {
            unreachable!()
        };
        let initial_status = entry.status(&job_id)?;
        let book = Arc::clone(&self.registry);
        let access = Arc::clone(&self.access);
        match thread::Builder::new()
            .name("mcp-export".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    approved.run(&access, &job_id, &cancel, &completed)
                }));
                let phase = match result {
                    Ok(Ok(finished)) => {
                        completed.store(finished.completed_outputs(), Ordering::Relaxed);
                        Phase::Finished(Arc::new(finished))
                    }
                    Ok(Err(err)) => Phase::Failed(format!("{err:#}")),
                    Err(_) => Phase::Failed("Export-Thread unerwartet beendet".into()),
                };
                if let Some(entry) = lock(&book).entries.get_mut(&key) {
                    entry.phase = phase;
                }
            }) {
            Ok(worker) => registry.worker = Some(worker),
            Err(error) => {
                registry.entries.get_mut(&key).unwrap().phase = Phase::Failed(error.to_string());
                return Err(error).context("Export-Thread starten");
            }
        }
        Ok(initial_status)
    }

    pub(crate) fn get_job_status(&self, job_id: &str) -> Result<Value> {
        let key = self.key(job_id, "job")?;
        lock(&self.registry)
            .entries
            .get(&key)
            .context("Unbekannter Auftrag")?
            .status(job_id)
    }

    pub(crate) fn cancel_job(&self, job_id: &str) -> Result<Value> {
        let key = self.key(job_id, "job")?;
        let book = lock(&self.registry);
        let entry = book.entries.get(&key).context("Unbekannter Auftrag")?;
        if let Phase::Running(cancel) = &entry.phase {
            cancel.store(true, Ordering::Release);
        }
        entry.status(job_id)
    }

    pub(crate) fn get_report(&self, args: &ReportArgs) -> Result<Value> {
        let key = self.key(&args.job_id, "job")?;
        let report = match &lock(&self.registry)
            .entries
            .get(&key)
            .context("Unbekannter Auftrag")?
            .phase
        {
            Phase::Finished(report) => Arc::clone(report),
            Phase::Failed(error) => bail!("Export ohne Abschlussbericht beendet: {error}"),
            _ => bail!("Abschlussbericht liegt noch nicht vor"),
        };
        report.response(args)
    }

    pub(crate) fn check_images(&self, files: Vec<PathBuf>, output: bool) -> Result<Value> {
        ensure!(!files.is_empty(), "Dateiliste ist leer");
        let root = if output {
            &self.access.output
        } else {
            &self.access.source
        };
        let mut images = Vec::with_capacity(files.len());
        for file in files {
            self.open()?;
            let path = root.file(&file)?;
            let mut image =
                check_image(&path).with_context(|| format!("Bild prüfen: {}", file.display()))?;
            image["path"] = json!(path.strip_prefix(&root.path)?);
            images.push(image);
        }
        Ok(json!({"root":if output {"output"} else {"source"},"images":images}))
    }

    pub(crate) fn shutdown(&self) {
        let worker = {
            let mut registry = lock(&self.registry);
            self.closing.store(true, Ordering::Release);
            for entry in registry.entries.values() {
                if let Phase::Running(cancel) = &entry.phase {
                    cancel.store(true, Ordering::Release);
                }
            }
            registry.worker.take()
        };
        if let Some(worker) = worker {
            let _ = worker.join();
        }
    }
}
