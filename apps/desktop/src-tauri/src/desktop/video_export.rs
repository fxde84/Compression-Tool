use super::SharedSession;
use compression_core::video::{self, VideoReport, VideoSource};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::State;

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
