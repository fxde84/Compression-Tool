use super::SharedSession;
use compression_core::metadata::{self, Export, Input, Inspection};
use tauri::State;

// Reading fields must not consume any of the three independent, reviewed plans.
#[tauri::command]
pub(super) async fn inspect_metadata(input: Input) -> Result<Inspection, String> {
    tauri::async_runtime::spawn_blocking(move || metadata::inspect(&input, &false.into()))
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| format!("{error:#}"))
}

#[tauri::command]
pub(super) async fn export_metadata(
    job: Export,
    state: State<'_, SharedSession>,
) -> Result<(), String> {
    let cancel = state.lock().unwrap().begin_media_check()?;
    let result = tauri::async_runtime::spawn_blocking(move || metadata::export(job, &cancel)).await;
    state.lock().unwrap().active = None;
    result
        .map_err(|error| error.to_string())?
        .map_err(|error| format!("{error:#}"))
}
