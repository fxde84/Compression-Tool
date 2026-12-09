use super::SharedSession;
use anyhow::{Context, Result};
use compression_core::{
    JobPlan,
    delivery::{self, MANIFEST_NAME, RepairResult},
};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::{Arc, atomic::AtomicBool};
use tauri::State;

pub(super) fn path(plan: &JobPlan) -> Result<PathBuf> {
    Ok(plan
        .output_root
        .as_ref()
        .context("Zielordner der Lieferung fehlt.")?
        .join(MANIFEST_NAME))
}

#[tauri::command]
pub(super) async fn check_delivery(
    id: u64,
    state: State<'_, SharedSession>,
    reader: State<'_, tauri::async_runtime::Mutex<()>>,
) -> Result<Value, String> {
    let current = {
        let mut session = state.lock().unwrap();
        let plan = session
            .begin_export(id, Arc::new(AtomicBool::new(false)))
            .ok_or("Bitte die Lieferung mit dem aktuellen Rezept erneut prüfen.")?;
        session.delivery_approval = None;
        plan
    };
    let _slot = reader.lock().await;
    let worker = tauri::async_runtime::spawn_blocking(move || {
        let result = path(&current).and_then(|path| {
            let approved = delivery::check_file(&path, &current)?;
            Ok((path, approved))
        });
        (current, result)
    })
    .await;
    let mut session = state.lock().unwrap();
    session.active = None;
    let (current, result) = worker.map_err(|error| error.to_string())?;
    session.preview = Some(current);
    let (path, approved) = result.map_err(|error| format!("{error:#}"))?;
    let entries: Vec<_> = approved
        .entries
        .iter()
        .map(|row| json!({"destination": &row.destination, "status": row.status}))
        .collect();
    let view = json!({"path": path, "entries": entries});
    session.delivery_approval = Some(approved);
    Ok(view)
}

#[tauri::command]
pub(super) async fn repair_delivery(
    id: u64,
    state: State<'_, SharedSession>,
    reader: State<'_, tauri::async_runtime::Mutex<()>>,
) -> Result<RepairResult, String> {
    let cancel = Arc::new(AtomicBool::new(false));
    let (current, approved) = {
        let mut session = state.lock().unwrap();
        if session.id != id || session.active.is_some() || session.delivery_approval.is_none() {
            return Err("Bitte zuerst den aktuellen Reparaturplan prüfen.".into());
        }
        let current = session
            .begin_export(id, cancel.clone())
            .ok_or("Die Vorschau ist abgelaufen. Bitte die Lieferung erneut prüfen.")?;
        (current, session.delivery_approval.take().unwrap())
    };
    let _slot = reader.lock().await;
    let result = tauri::async_runtime::spawn_blocking(move || -> Result<_> {
        delivery::repair_file_cancellable(&path(&current)?, &current, &approved, &cancel)
    })
    .await;
    state.lock().unwrap().active = None;
    result
        .map_err(|error| error.to_string())?
        .map_err(|error| format!("{error:#}"))
}
