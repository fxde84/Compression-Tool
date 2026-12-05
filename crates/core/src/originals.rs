use crate::{InputPlan, OutputReport, job::path_key};
use anyhow::{Context, Result, ensure};
use same_file::Handle;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use tempfile::NamedTempFile;

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OriginalAction {
    #[default]
    Keep,
    Replace,
    Trash,
    Delete,
}

#[derive(Serialize)]
pub struct OriginalReport {
    pub source: PathBuf,
    pub action: OriginalAction,
    pub status: &'static str,
    pub reason: String,
}

pub(crate) fn validate_inputs(inputs: &[InputPlan]) -> Result<()> {
    if inputs
        .iter()
        .all(|i| i.original_action == OriginalAction::Keep)
    {
        return Ok(());
    }
    let mut sources = HashMap::new();
    for input in inputs {
        let first = input
            .outputs
            .first()
            .context("Quelle enthält keine Varianten")?;
        let key = path_key(&first.source)?;
        if let Some(previous) = sources.insert(key, input.original_action) {
            ensure!(
                previous == OriginalAction::Keep && input.original_action == OriginalAction::Keep,
                "Originalaktion für mehrfach aufgeführte Quelle: {}",
                first.source.display()
            );
        }
        if input.original_action == OriginalAction::Keep {
            continue;
        }
        ensure!(
            first.archive_member.is_none(),
            "Für Bilder in einem ZIP ist nur Behalten möglich"
        );
        ensure!(
            input.original_output_count == Some(input.outputs.len()),
            "Varianten für die Originalaktion fehlen oder wurden hinzugefügt"
        );
        match fs::symlink_metadata(&first.source) {
            Ok(meta) => ensure!(
                meta.is_file(),
                "Originalaktion benötigt eine reguläre Quelldatei: {}",
                first.source.display()
            ),
            // A previous run may already have processed this source. Report it
            // in its own group so the other sources in a saved plan can finish.
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
        if input.original_action == OriginalAction::Replace {
            ensure!(
                input
                    .outputs
                    .iter()
                    .filter(|p| p.destination == p.source)
                    .count()
                    == 1,
                "Ersetzen benötigt genau eine Variante mit dem Originalpfad als Ziel: {}",
                first.source.display()
            );
        }
    }
    Ok(())
}

pub(crate) fn file_digest(mut file: &File) -> Result<sha2::digest::Output<Sha256>> {
    let mut digest = Sha256::new();
    io::copy(&mut file, &mut digest)?;
    Ok(digest.finalize())
}

// Windows cannot replace an open target using MoveFileEx. Serialize the
// final check and rename even while the original handle has to be closed.
#[cfg(windows)]
fn windows_action_lock(source: &std::path::Path) -> Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x04000000;
    let key = path_key(source)?;
    let hash = Sha256::digest(key.as_os_str().as_encoded_bytes());
    let guard = source.with_file_name(format!(".compression-original-{hash:x}.lock"));
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .share_mode(0)
        .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
        .open(guard)
        .context("Originalaktion ist bereits aktiv oder der Quellordner ist gesperrt")
}

fn read_guard(path: &std::path::Path) -> Result<File> {
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 1;
        options.share_mode(FILE_SHARE_READ);
    }
    Ok(options.open(path)?)
}

fn check_export(report: &crate::Report, staged: Option<&NamedTempFile>) -> Result<Option<Handle>> {
    let dest = &report.plan.destination;
    let replacement = dest == &report.plan.source;
    let path = if replacement {
        staged.context("Ersatzdatei fehlt")?.path()
    } else {
        dest
    };
    let meta =
        fs::symlink_metadata(path).with_context(|| format!("Ausgabe fehlt: {}", dest.display()))?;
    let file = if replacement {
        File::open(path)?
    } else {
        read_guard(path)?
    };
    file.try_lock_shared()
        .context("Ausgabe wird bereits verwendet")?;
    ensure!(
        meta.is_file()
            && Some(meta.len() as usize) == report.output_bytes
            && Some(file_digest(&file)?.into()) == report.output_digest,
        "Ausgabe wurde geändert: {}",
        dest.display()
    );
    Ok(if replacement {
        None
    } else {
        Some(Handle::from_file(file)?)
    })
}

fn apply(
    input: &InputPlan,
    rows: &mut [OutputReport],
    staged: Option<NamedTempFile>,
    cancelled: &AtomicBool,
) -> Result<()> {
    let first = &input.outputs[0];
    let path = &first.source;
    #[cfg(windows)]
    let _guard = windows_action_lock(path)?;
    ensure!(
        fs::symlink_metadata(path)?.is_file(),
        "Original ist keine reguläre Datei mehr"
    );
    let original = Handle::from_file(read_guard(path)?)?;
    let file = original.as_file();
    file.try_lock().context("Original wird bereits verwendet")?;
    let hash = file_digest(file)?;
    let metadata = file.metadata()?;
    ensure!(
        format!("{hash:x}") == first.source_sha256,
        "Original wurde nach der Vorschau geändert: {}",
        path.display()
    );
    let mut checked_files = Vec::new();
    for row in rows {
        let OutputReport::Success(report) = row else {
            anyhow::bail!("Variante fehlt")
        };
        match check_export(report, staged.as_ref()) {
            Ok(Some(handle)) => checked_files.push((report.plan.destination.clone(), handle)),
            Ok(None) => (),
            Err(error) => {
                *row = OutputReport::Error {
                    plan: report.plan.clone(),
                    status: "error",
                    message: format!("{error:#}"),
                };
                return Err(error);
            }
        }
    }
    for (destination, handle) in &checked_files {
        ensure!(
            Handle::from_path(destination)? == *handle,
            "Ausgabe wurde ausgetauscht: {}",
            destination.display()
        );
    }
    ensure!(
        Handle::from_path(path)? == original
            && file.metadata()?.modified()? == metadata.modified()?,
        "Original wurde während des Exports ausgetauscht"
    );
    ensure!(!cancelled.load(Ordering::Relaxed), "Auftrag abgebrochen");
    #[cfg(windows)]
    drop(original);
    match input.original_action {
        OriginalAction::Replace => {
            let staged = staged.context("Ersatzdatei fehlt")?;
            staged.as_file().set_permissions(metadata.permissions())?;
            staged.persist(path)?;
        }
        OriginalAction::Trash => trash::delete(path).context("In den Papierkorb verschieben")?,
        OriginalAction::Delete => fs::remove_file(path).context("Original dauerhaft löschen")?,
        OriginalAction::Keep => unreachable!(),
    }
    Ok(())
}

pub(crate) fn finish(
    input: &InputPlan,
    rows: &mut [OutputReport],
    staged: Option<NamedTempFile>,
    cancelled: &AtomicBool,
) -> OriginalReport {
    let (status, reason) = if cancelled.load(Ordering::Relaxed) {
        ("retained", "cancelled".into())
    } else if !rows
        .iter()
        .all(|row| matches!(row, OutputReport::Success(report) if report.verified))
    {
        ("retained", "incomplete_outputs".into())
    } else {
        match apply(input, rows, staged, cancelled) {
            Ok(()) => ("applied", "all_outputs_verified".into()),
            Err(error) => ("error", format!("{error:#}")),
        }
    };
    if status != "applied" {
        for row in rows {
            if let OutputReport::Success(report) = row
                && report.verified
                && report.plan.destination == report.plan.source
            {
                *report = crate::Report {
                    reason: "original_retained",
                    ..crate::skipped(report.plan.clone())
                };
            }
        }
    }
    OriginalReport {
        action: input.original_action,
        source: input.outputs[0].source.clone(),
        status,
        reason,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Job, plan_job, run_job, run_job_with_progress};
    use serde_json::json;
    use std::path::Path;

    const PHOTO: &[u8] = include_bytes!("../../../tests/fixtures/avif-astronaut.png");

    fn plan_copy(root: &Path, action: OriginalAction) -> Result<crate::JobPlan> {
        fs::write(root.join("Foto.png"), PHOTO)?;
        let job: Job = serde_json::from_value(json!({"schema_version": 1,
            "inputs": [{"source":"Foto.png", "original_action":action, "outputs":[
                {"destination":"Vorschau.png","resize":{"size":{"mode":"width","width":40}}}
            ]}]
        }))?;
        plan_job(job, root)
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn system_trash_restores_only_the_disposable_photo() -> Result<()> {
        let root = tempfile::tempdir()?;
        let source = root.path().join("Foto.png");
        let plan = plan_copy(root.path(), OriginalAction::Trash)?;
        let report = run_job(plan)?;
        let action = &report.original_actions[0];
        assert_eq!(action.status, "applied", "{}", action.reason);
        assert!(!source.exists() && root.path().join("Vorschau.png").is_file());
        let item = trash::os_limited::list()?
            .into_iter()
            .find(|item| {
                item.name == "Foto.png"
                    && same_file::is_same_file(&item.original_parent, root.path()).unwrap_or(false)
            })
            .context("Testkopie im Systempapierkorb fehlt")?;
        trash::os_limited::restore_all([item])?;
        assert_eq!(fs::read(source)?, PHOTO);
        Ok(())
    }

    #[test]
    fn write_failure_after_preparing_replacement_keeps_original() -> Result<()> {
        let root = tempfile::tempdir()?;
        let source = root.path().join("Foto.png");
        fs::write(&source, PHOTO)?;
        let job: Job = serde_json::from_value(json!({"schema_version": 1,
            "inputs": [{"source":"Foto.png", "original_action":"replace", "outputs":[
                {"destination":"Foto.png"}, {"destination":"Web/Foto.png"}
            ]}]
        }))?;
        let plan = plan_job(job, root.path())?;
        let report = run_job_with_progress(plan, &AtomicBool::new(false), |event| {
            if event.status == "staged" {
                fs::write(root.path().join("Web"), b"Datei statt Ordner").unwrap();
            }
        })?;
        assert_eq!(report.status, "partial");
        assert_eq!(report.original_actions[0].status, "retained");
        assert!(matches!(&report.outputs[1], OutputReport::Error { .. }));
        assert!(
            matches!(&report.outputs[0], OutputReport::Success(row) if row.size_change.is_none())
        );
        assert_eq!(
            (
                report.size_totals.input_bytes,
                report.size_totals.output_bytes
            ),
            (0, 0)
        );
        assert!(report.size_totals.change.delta_percent.is_none());
        assert_eq!(fs::read(source)?, PHOTO);
        Ok(())
    }

    #[test]
    fn final_check_detects_missing_or_changed_files_and_cancellation() -> Result<()> {
        for change in [
            "removed_output",
            "changed_output",
            "changed_source",
            "cancelled",
        ] {
            let root = tempfile::tempdir()?;
            let source = root.path().join("Foto.png");
            let plan = plan_copy(root.path(), OriginalAction::Delete)?;
            let cancelled = AtomicBool::new(false);
            let report = run_job_with_progress(plan, &cancelled, |event| {
                if event.status != "resized" {
                    return;
                }
                match change {
                    "removed_output" => fs::remove_file(event.destination).unwrap(),
                    "changed_output" => {
                        let mut bytes = fs::read(event.destination).unwrap();
                        bytes[0] ^= 1;
                        fs::write(event.destination, bytes).unwrap();
                    }
                    "changed_source" => fs::write(&source, b"Neue Aufnahme").unwrap(),
                    "cancelled" => cancelled.store(true, Ordering::Relaxed),
                    _ => unreachable!(),
                }
            })?;
            assert_ne!(report.status, "completed");
            assert_ne!(report.original_actions[0].status, "applied");
            if matches!(change, "removed_output" | "changed_output") {
                assert!(matches!(&report.outputs[0], OutputReport::Error { .. }));
            }
            assert_eq!(
                fs::read(&source)?,
                if change == "changed_source" {
                    b"Neue Aufnahme"
                } else {
                    PHOTO
                }
            );
        }
        Ok(())
    }
}
