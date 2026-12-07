use crate::{CANCELLED, USAGE, handle_interrupt, run_batch, run_batch_report};
use anyhow::{Context, Result, bail, ensure};
use compression_core::{
    JobPlan, Recipe, delivery, plan_recipe_files_with_diagnostics,
    plan_recipe_selection_with_diagnostics,
};
use serde_json::{Value, json};
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

pub(super) const DELIVERY_USAGE: &str = "compression-tool run --recipe REZEPT.json (--input ORDNER_ODER_ZIP | --file BILD ...) --output ZIEL --manifest ZIEL/bildlieferung.json\ncompression-tool delivery check --recipe REZEPT.json (--input ORDNER_ODER_ZIP | --file BILD ...) --output ZIEL [--manifest DATEI] > reparaturplan.json\ncompression-tool delivery repair --recipe REZEPT.json (--input ORDNER_ODER_ZIP | --file BILD ...) --output ZIEL [--manifest DATEI] --approved-plan reparaturplan.json";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Action {
    Plan,
    Run,
    Check,
    Repair,
}

pub(super) fn delivery(args: &[OsString]) -> Result<Value> {
    let [cmd, recipe, path, source, first, rest @ ..] = args else {
        bail!(DELIVERY_USAGE);
    };
    ensure!(recipe == "--recipe", DELIVERY_USAGE);
    let action = match cmd.to_str() {
        Some("check") => Action::Check,
        Some("repair") => Action::Repair,
        _ => bail!(DELIVERY_USAGE),
    };
    execute(action, Path::new(path), source, first, rest)
}

pub(super) fn execute(
    action: Action,
    recipe_file: &Path,
    source_flag: &OsStr,
    first: &OsStr,
    mut args: &[OsString],
) -> Result<Value> {
    let files_mode = source_flag == "--file";
    ensure!(
        files_mode || source_flag == "--input",
        "Quelle über --file oder --input wählen"
    );
    let mut files = Vec::new();
    if files_mode {
        files.push(PathBuf::from(first));
    }
    let mut selected = Vec::new();
    let mut output = None;
    let mut progress = false;
    let mut manifest = None;
    let mut approval = None;
    while !args.is_empty() {
        args = match args {
            [flag, path, tail @ ..] if flag == "--file" && files_mode => {
                files.push(PathBuf::from(path));
                tail
            }
            [flag, key, tail @ ..] if flag == "--include-source" => {
                ensure!(
                    !files_mode,
                    "--include-source erfordert --input mit einem Ordner oder ZIP"
                );
                selected.push(
                    key.to_str()
                        .context("Quellenschlüssel ist kein Unicode-Text")?
                        .to_owned(),
                );
                tail
            }
            [flag, dir, tail @ ..] if flag == "--output" && output.is_none() => {
                output = Some(Path::new(dir));
                tail
            }
            [flag, path, tail @ ..] if flag == "--manifest" && manifest.is_none() => {
                ensure!(
                    action != Action::Plan,
                    "--manifest erfordert run oder delivery"
                );
                manifest = Some(std::path::absolute(path)?);
                tail
            }
            [flag, path, tail @ ..] if flag == "--approved-plan" && approval.is_none() => {
                ensure!(
                    action == Action::Repair,
                    "--approved-plan erfordert delivery repair"
                );
                approval = Some(Path::new(path));
                tail
            }
            [flag, tail @ ..] if flag == "--progress" && !progress => {
                ensure!(action == Action::Run, "--progress erfordert run");
                progress = true;
                tail
            }
            _ if matches!(action, Action::Check | Action::Repair) => bail!(DELIVERY_USAGE),
            _ => bail!(USAGE),
        }
    }

    ensure!(
        action != Action::Repair || approval.is_some(),
        "Für die Reparatur den zuvor geprüften Plan mit --approved-plan angeben"
    );
    let recipe: Recipe = serde_json::from_reader(File::open(recipe_file).context("Rezept öffnen")?)
        .context("Rezept lesen")?;
    handle_interrupt()?;
    let input = Path::new(first);
    let root = if files_mode {
        recipe.files_output_directory(&files, output)?
    } else {
        recipe.output_directory(input, output)?
    };
    let plan = if files_mode {
        plan_recipe_files_with_diagnostics(recipe, &files, &root, &CANCELLED, |_| {})?
    } else {
        let keys = (!selected.is_empty()).then_some(selected.as_slice());
        plan_recipe_selection_with_diagnostics(recipe, input, &root, keys, &CANCELLED, |_| {})?
    };
    let Some(plan) = plan else {
        return Ok(
            json!({"schema_version":1,"status":"cancelled","phase":"planning","outputs":[]}),
        );
    };

    match action {
        Action::Plan => Ok(serde_json::to_value(plan)?),
        Action::Run => match manifest {
            Some(path) => run_with_manifest(plan, &std::path::absolute(&root)?, &path, progress),
            None => run_batch(plan, progress),
        },
        Action::Check | Action::Repair => {
            let path = manifest.unwrap_or(std::path::absolute(root)?.join(delivery::MANIFEST_NAME));
            if let Some(approval) = approval {
                let approved =
                    serde_json::from_reader(File::open(approval).context("Reparaturplan öffnen")?)
                        .context("Reparaturplan lesen")?;
                match delivery::repair_file_cancellable(&path, &plan, &approved, &CANCELLED) {
                    Ok(report) => Ok(serde_json::to_value(report)?),
                    Err(error) if CANCELLED.load(Ordering::Acquire) => Ok(json!({
                        "schema_version": 1, "status": "cancelled", "phase": "repair",
                        "message": format!("{error:#}")
                    })),
                    Err(error) => Err(error),
                }
            } else {
                Ok(serde_json::to_value(delivery::check_file(&path, &plan)?)?)
            }
        }
    }
}

fn run_with_manifest(plan: JobPlan, root: &Path, path: &Path, progress: bool) -> Result<Value> {
    delivery::validate_manifest_export(path, &plan)?;
    let report = run_batch_report(plan, progress, true)?;
    if report.status == "completed" {
        delivery::create_manifest(path, root, &report)?;
        let mut result = serde_json::to_value(report)?;
        result["delivery_manifest"] = json!(path);
        Ok(result)
    } else {
        Ok(serde_json::to_value(report)?)
    }
}
