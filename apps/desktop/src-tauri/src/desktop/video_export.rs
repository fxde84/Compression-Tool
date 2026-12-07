use super::SharedSession;
use compression_core::video::{self, VideoReport, VideoSource, batch};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::State;
use tauri::ipc::Channel;

#[tauri::command]
pub(super) async fn inspect_video(
    path: PathBuf,
    state: State<'_, SharedSession>,
) -> Result<VideoSource, String> {
    let cancel = start_video_check(&state)?;
    let result =
        tauri::async_runtime::spawn_blocking(move || video::inspect_cancellable(&path, &cancel))
            .await;
    state.lock().unwrap().active = None;
    result
        .map_err(|error| error.to_string())?
        .map_err(|error| format!("{error:#}"))
}

fn start_video_check(state: &SharedSession) -> Result<Arc<AtomicBool>, String> {
    let mut session = state.lock().unwrap();
    if session.active.is_some() {
        return Err("Ein Auftrag läuft bereits.".into());
    }
    let cancel = Arc::new(AtomicBool::new(false));
    session.video_plan = None;
    session.video_batch_plan = None;
    session.active = Some(cancel.clone());
    Ok(cancel)
}

#[derive(serde::Serialize)]
pub(super) struct Preview {
    id: u64,
    destination_exists: bool,
}

#[tauri::command]
pub(super) async fn plan_video(
    source: VideoSource,
    destination: PathBuf,
    audio_stream_index: Option<u32>,
    max_bytes: Option<u64>,
    state: State<'_, SharedSession>,
) -> Result<Preview, String> {
    if !destination.is_absolute() {
        return Err("Bitte für die Video-Zieldatei einen vollständigen Pfad wählen.".into());
    }
    let cancel = start_video_check(&state)?;
    let worker_cancel = cancel.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let plan = video::plan_cancellable_with_limit(
            &source.path,
            &destination,
            audio_stream_index,
            max_bytes,
            &worker_cancel,
        )?;
        anyhow::ensure!(
            plan.source == source,
            "Die Aufnahme hat sich seit der Auswahl geändert. Bitte erneut öffnen."
        );
        Ok::<_, anyhow::Error>(plan)
    })
    .await;
    let mut session = state.lock().unwrap();
    session.active = None;
    let plan = result
        .map_err(|error| error.to_string())?
        .map_err(|error| format!("{error:#}"))?;
    if cancel.load(Ordering::Relaxed) {
        return Err("Videoplanung abgebrochen.".into());
    }
    session.video_id += 1;
    let preview = Preview {
        id: session.video_id,
        destination_exists: plan.destination_exists,
    };
    if !plan.destination_exists {
        session.video_plan = Some(plan);
    }
    Ok(preview)
}

#[tauri::command]
pub(super) async fn export_video(
    id: u64,
    state: State<'_, SharedSession>,
) -> Result<VideoReport, String> {
    let cancel = Arc::new(AtomicBool::new(false));
    let plan = {
        let mut session = state.lock().unwrap();
        if session.active.is_some() || session.video_id != id {
            return Err("Bitte den Videoexport erneut prüfen.".into());
        }
        let plan = session
            .video_plan
            .take()
            .ok_or("Bitte den Videoexport erneut prüfen.")?;
        session.active = Some(cancel.clone());
        plan
    };
    let result = tauri::async_runtime::spawn_blocking(move || video::run(&plan, &cancel)).await;
    state.lock().unwrap().active = None;
    result
        .map_err(|error| error.to_string())?
        .map_err(|error| format!("{error:#}"))
}

#[derive(serde::Serialize)]
pub(super) struct InspectedRow {
    source: Option<VideoSource>,
    error: Option<String>,
    cancelled: bool,
}

#[tauri::command]
pub(super) async fn inspect_video_batch(
    paths: Vec<PathBuf>,
    on_progress: Channel<usize>,
    state: State<'_, SharedSession>,
) -> Result<Vec<InspectedRow>, String> {
    let cancel = start_video_check(&state)?;
    let result = tauri::async_runtime::spawn_blocking(move || {
        paths
            .into_iter()
            .enumerate()
            .map(|(index, path)| {
                if !cancel.load(Ordering::Relaxed) {
                    let _ = on_progress.send(index);
                    let inspected = video::inspect_cancellable(&path, &cancel);
                    if !cancel.load(Ordering::Relaxed) {
                        return match inspected {
                            Ok(source) => InspectedRow {
                                source: Some(source),
                                error: None,
                                cancelled: false,
                            },
                            Err(error) => InspectedRow {
                                source: None,
                                error: Some(format!("{error:#}")),
                                cancelled: false,
                            },
                        };
                    }
                }
                InspectedRow {
                    source: None,
                    error: None,
                    cancelled: true,
                }
            })
            .collect()
    })
    .await;
    state.lock().unwrap().active = None;
    result.map_err(|error| error.to_string())
}

#[derive(serde::Deserialize)]
pub(super) struct BatchInput {
    source: VideoSource,
    audio_stream_index: Option<u32>,
    max_bytes: Option<u64>,
}

#[tauri::command]
pub(super) async fn plan_video_batch(
    output_root: PathBuf,
    format: batch::Format,
    items: Vec<BatchInput>,
    state: State<'_, SharedSession>,
) -> Result<Value, String> {
    if !output_root.is_absolute() {
        return Err("Bitte einen vollständigen Pfad für den Zielordner wählen.".into());
    }
    let cancel = start_video_check(&state)?;
    let worker_cancel = cancel.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let request = batch::Request {
            output_root,
            format,
            items: items
                .iter()
                .map(|input| batch::Item {
                    source: input.source.path.clone(),
                    audio_stream_index: input.audio_stream_index,
                    max_bytes: input.max_bytes,
                })
                .collect(),
        };
        let mut plan = batch::plan(&request, &worker_cancel)?;
        for (row, input) in plan.items.iter_mut().zip(items) {
            if row.plan.as_ref().is_some_and(|p| p.source != input.source) {
                row.plan = None;
                row.error = Some(
                    "Die Aufnahme hat sich seit der Auswahl geändert. Bitte erneut öffnen.".into(),
                );
            }
        }
        Ok::<_, anyhow::Error>(plan)
    })
    .await;
    let mut session = state.lock().unwrap();
    session.active = None;
    let plan = result
        .map_err(|error| error.to_string())?
        .map_err(|error| format!("{error:#}"))?;
    if cancel.load(Ordering::Relaxed) {
        return Err("Stapelplanung abgebrochen.".into());
    }
    let rows: Vec<_> = plan
        .items
        .iter()
        .map(|row| {
            let status = match &row.plan {
                None => "error",
                Some(video) if video.destination_exists => "skipped_existing",
                Some(_) => "ready",
            };
            json!({"destination":row.destination,"status":status,"error":row.error})
        })
        .collect();
    session.video_id += 1;
    session.video_batch_plan = Some(plan);
    Ok(json!({"id":session.video_id,"items":rows}))
}

#[tauri::command]
pub(super) async fn export_video_batch(
    id: u64,
    on_progress: Channel<Value>,
    state: State<'_, SharedSession>,
) -> Result<batch::Report, String> {
    let cancel = Arc::new(AtomicBool::new(false));
    let plan = {
        let mut session = state.lock().unwrap();
        if session.active.is_some() || session.video_id != id {
            return Err("Bitte den Stapelexport erneut prüfen.".into());
        }
        let plan = session
            .video_batch_plan
            .take()
            .ok_or("Bitte den Stapelexport erneut prüfen.")?;
        session.active = Some(cancel.clone());
        plan
    };
    let result = tauri::async_runtime::spawn_blocking(move || {
        batch::run(&plan, &cancel, |index, row| {
            let progress = match row {
                Some(row) => {
                    json!({"index":index,"status":"finished","report":row.report,"error":row.error})
                }
                None => json!({"index":index,"status":"running"}),
            };
            let _ = on_progress.send(progress);
        })
    })
    .await;
    state.lock().unwrap().active = None;
    result
        .map_err(|error| error.to_string())?
        .map_err(|error| format!("{error:#}"))
}
