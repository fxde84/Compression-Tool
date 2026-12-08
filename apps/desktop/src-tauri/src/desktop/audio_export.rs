use super::SharedSession;
use anyhow::{Context, Result, ensure};
use compression_core::audio::{self, AudioPlan};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{State, ipc::Channel};

struct BatchPreview {
    rows: Vec<Value>,
    plans: Vec<(usize, AudioPlan)>,
}

fn prepare(
    paths: &[PathBuf],
    destination: &Path,
    format: &str,
    bitrate_kbps: Option<u32>,
    cancel: &AtomicBool,
) -> Result<BatchPreview> {
    ensure!(!paths.is_empty(), "Bitte Audiodateien auswählen.");
    ensure!(
        destination.is_absolute() && paths.iter().all(|p| p.is_absolute()),
        "Bitte vollständige Quell- und Zielpfade angeben."
    );
    ensure!(
        matches!(format, "flac" | "mp3" | "m4a" | "opus" | "wav"),
        "Unbekanntes Audioformat."
    );
    let mut targets = Vec::with_capacity(paths.len());
    if paths.len() == 1 {
        ensure!(
            destination
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case(format)),
            "Die Zieldatei benötigt die Endung .{format}."
        );
        targets.push(destination.to_path_buf());
    } else {
        ensure!(!destination.is_file(), "Bitte einen Zielordner wählen.");
        for path in paths {
            let name = path
                .file_name()
                .context("Dateiname der Audioquelle fehlt.")?;
            targets.push(destination.join(name).with_extension(format));
        }
    }

    // Both conflicting rows must be visible before either can write the shared target.
    let target_keys: Vec<_> = targets
        .iter()
        .map(|target| {
            #[cfg(windows)]
            {
                target.to_string_lossy().to_lowercase()
            }
            #[cfg(not(windows))]
            {
                target.clone()
            }
        })
        .collect();
    let mut counts = BTreeMap::new();
    for key in &target_keys {
        *counts.entry(key).or_insert(0) += 1;
    }
    let mut rows = Vec::with_capacity(paths.len());
    let mut plans = Vec::new();
    for (index, (source, target)) in paths.iter().zip(targets).enumerate() {
        ensure!(!cancel.load(Ordering::Relaxed), "Audioplanung abgebrochen.");
        if counts[&target_keys[index]] > 1 {
            rows.push(json!({"destination":target,"error":"Mehrere Quellen haben denselben Zielnamen. Bitte einzeln mit verschiedenen Zielnamen exportieren."}));
            continue;
        }
        match audio::plan_cancellable(source, &target, bitrate_kbps, cancel) {
            Ok(plan) => {
                rows.push(json!({"destination":target, "source":plan.source,
                    "output_sample_rate":plan.output_sample_rate, "destination_exists":plan.destination_exists}));
                if !plan.destination_exists {
                    plans.push((index, plan));
                }
            }
            Err(error) => rows.push(json!({"destination":target, "error":format!("{error:#}")})),
        }
    }
    Ok(BatchPreview { rows, plans })
}

#[tauri::command]
pub(super) async fn plan_audio(
    paths: Vec<PathBuf>,
    destination: PathBuf,
    format: String,
    bitrate_kbps: Option<u32>,
    state: State<'_, SharedSession>,
) -> Result<Value, String> {
    let cancel = {
        let mut session = state.lock().unwrap();
        let cancel = session.begin_media_check()?;
        session.audio_plans.clear();
        cancel
    };
    let worker_cancel = cancel.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        prepare(&paths, &destination, &format, bitrate_kbps, &worker_cancel)
    })
    .await;
    let mut session = state.lock().unwrap();
    session.active = None;
    if cancel.load(Ordering::Relaxed) {
        return Err("Audioplanung abgebrochen.".into());
    }
    let preview = result
        .map_err(|error| error.to_string())?
        .map_err(|error| format!("{error:#}"))?;
    session.audio_id += 1;
    session.audio_plans = preview.plans;
    Ok(json!({"id":session.audio_id, "rows":preview.rows, "ready":session.audio_plans.len()}))
}

#[tauri::command]
pub(super) async fn export_audio(
    id: u64,
    progress: Channel<usize>,
    state: State<'_, SharedSession>,
) -> Result<Value, String> {
    let cancel = Arc::new(AtomicBool::new(false));
    let plans = {
        let mut session = state.lock().unwrap();
        if session.active.is_some() || session.audio_id != id || session.audio_plans.is_empty() {
            return Err("Bitte den Audioexport erneut prüfen.".into());
        }
        session.active = Some(cancel.clone());
        std::mem::take(&mut session.audio_plans)
    };
    let result = tauri::async_runtime::spawn_blocking(move || {
        let mut rows = Vec::new();
        for (index, plan) in plans {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            let _ = progress.send(index);
            let row = match audio::run(&plan, &cancel) {
                Ok(report) => json!({"index":index, "report":report}),
                Err(error) => json!({"index":index, "error":format!("{error:#}")}),
            };
            rows.push(row);
        }
        json!({"rows":rows, "cancelled":cancel.load(Ordering::Relaxed)})
    })
    .await;
    state.lock().unwrap().active = None;
    result.map_err(|error| error.to_string())
}
