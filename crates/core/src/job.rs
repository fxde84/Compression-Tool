use crate::{
    Plan, Preset, Report, ResizeSettings, Source, XmpConflictDetail, XmpConflictError,
    XmpOrientationConflict, prepare_original, read_source, resize::ResizeSource, run_original,
    verify_plan,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fmt;
use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Job {
    pub schema_version: u32,
    pub inputs: Vec<Input>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub source: PathBuf,
    pub outputs: Vec<Output>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Output {
    pub destination: PathBuf,
    pub preset: Option<Preset>,
    pub quality: Option<u8>,
    pub resize: Option<ResizeSettings>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JobPlan {
    pub schema_version: u32,
    pub inputs: Vec<InputPlan>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InputPlan {
    pub outputs: Vec<Plan>,
}

#[derive(Debug, Serialize)]
pub struct BlockedOutput {
    pub source: PathBuf,
    pub destination: PathBuf,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub xmp_conflicts: Option<Vec<XmpConflictDetail>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub xmp_orientation_conflict: Option<XmpOrientationConflict>,
}

impl BlockedOutput {
    fn from_error(source: &Path, destination: PathBuf, error: &mut anyhow::Error) -> Self {
        let (xmp_conflicts, xmp_orientation_conflict) =
            match error.downcast_mut::<XmpConflictError>() {
                Some(conflict) => {
                    conflict.destination = destination.clone();
                    (Some(conflict.conflicts.clone()), conflict.orientation)
                }
                None => (None, None),
            };
        Self {
            source: source.to_owned(),
            destination,
            message: format!("{error:#}"),
            xmp_conflicts,
            xmp_orientation_conflict,
        }
    }
}

#[derive(Debug)]
pub struct PlanningFailures {
    pub blocked_outputs: Vec<BlockedOutput>,
}

impl fmt::Display for PlanningFailures {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Blockierte Ausgaben bei der Planung: {}",
            self.blocked_outputs.len()
        )
    }
}

#[derive(Serialize)]
pub struct JobReport {
    pub schema_version: u32,
    pub status: &'static str,
    pub outputs: Vec<OutputReport>,
}

#[derive(Serialize)]
#[serde(untagged)]
pub enum OutputReport {
    Success(Report),
    Cancelled {
        plan: Plan,
        status: &'static str,
    },
    Error {
        plan: Plan,
        status: &'static str,
        message: String,
    },
}

// Resolve existing ancestors to catch target aliases through junctions and
// symlinks, even if the target directory itself hasn't been created yet.
fn path_key(path: &Path) -> Result<PathBuf> {
    ensure!(path.is_absolute(), "Auftrag benötigt absolute Pfade");
    for ancestor in path.ancestors() {
        match fs::canonicalize(ancestor) {
            Ok(mut resolved) => {
                let tail = path.strip_prefix(ancestor)?;
                ensure!(
                    !tail
                        .components()
                        .any(|component| component == Component::ParentDir),
                    "Dateipfad enthält einen nicht aufgelösten übergeordneten Ordner: {}",
                    path.display()
                );
                #[cfg(windows)]
                for name in tail.iter() {
                    ensure!(
                        !name.to_string_lossy().ends_with([' ', '.'])
                            && !name.to_string_lossy().contains(':'),
                        "Ungültiger Windows-Dateipfad: {}",
                        path.display()
                    );
                }
                resolved.push(tail);
                #[cfg(windows)]
                let resolved = PathBuf::from(resolved.to_string_lossy().to_lowercase());
                return Ok(resolved);
            }
            Err(error)
                if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) =>
            {
                ()
            }
            Err(error) => {
                return Err(error).with_context(|| format!("Pfad prüfen: {}", path.display()));
            }
        }
    }
    anyhow::bail!("Pfad kann nicht aufgelöst werden: {}", path.display());
}

fn check_paths<'a>(
    sources: impl IntoIterator<Item = &'a Path>,
    destinations: impl IntoIterator<Item = &'a Path>,
) -> Result<()> {
    let sources = sources
        .into_iter()
        .map(path_key)
        .collect::<Result<HashSet<_>>>()?;
    let mut targets = HashSet::new();
    for destination in destinations {
        let key = path_key(destination)?;
        ensure!(
            !sources.contains(&key),
            "Ziel ist eine Quelle des Auftrags: {}",
            destination.display()
        );
        ensure!(
            targets.insert(key),
            "Mehrere Ausgaben verwenden dasselbe Ziel: {}",
            destination.display()
        );
    }
    for key in &targets {
        ensure!(
            !key.ancestors()
                .skip(1)
                .any(|parent| targets.contains(parent)),
            "Ziel liegt unter einem anderen Ausgabeziel: {}",
            key.display()
        );
    }
    Ok(())
}

pub fn plan_job(job: Job, base: &Path) -> Result<JobPlan> {
    plan_job_cancellable(job, base, &AtomicBool::new(false))?.context("Planung abgebrochen")
}

fn read_resize_source(source: &Result<Source>, needed: bool) -> Result<Option<ResizeSource>> {
    match source {
        Ok(source) if needed => ResizeSource::read(source).map(Some).with_context(|| {
            format!(
                "Quelle für Größenänderung prüfen: {}",
                source.path.display()
            )
        }),
        _ => Ok(None),
    }
}

/// A cancelled preflight has no executable plan and has written no outputs.
pub fn plan_job_cancellable(
    job: Job,
    base: &Path,
    cancelled: &AtomicBool,
) -> Result<Option<JobPlan>> {
    ensure!(job.schema_version == 1, "Unbekannte Auftragsversion");
    ensure!(!job.inputs.is_empty(), "Auftrag enthält keine Quellen");
    let mut paths = Vec::with_capacity(job.inputs.len());
    for input in &job.inputs {
        if cancelled.load(Ordering::Relaxed) {
            return Ok(None);
        }
        ensure!(!input.outputs.is_empty(), "Quelle enthält keine Ausgaben");
        ensure!(!input.source.as_os_str().is_empty(), "Quellpfad fehlt");
        let source = std::path::absolute(base.join(&input.source))?;
        let destinations = input
            .outputs
            .iter()
            .map(|output| {
                ensure!(!output.destination.as_os_str().is_empty(), "Zielpfad fehlt");
                Ok(std::path::absolute(base.join(&output.destination))?)
            })
            .collect::<Result<Vec<_>>>()?;
        paths.push((source, destinations));
    }
    check_paths(
        paths.iter().map(|(source, _)| source.as_path()),
        paths
            .iter()
            .flat_map(|(_, destinations)| destinations.iter().map(PathBuf::as_path)),
    )?;
    let mut inputs = Vec::with_capacity(job.inputs.len());
    let mut blocked_outputs = Vec::new();
    let mut first_error = None;
    for (mut input, (source_path, destinations)) in job.inputs.into_iter().zip(paths) {
        if cancelled.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let source = read_source(&source_path);
        if let Ok(ref source) = source {
            for output in &mut input.outputs {
                if output.resize.is_none() {
                    output.resize = ResizeSettings::for_conversion(
                        &source.bytes,
                        &output.destination,
                        output.quality,
                    );
                }
            }
        }
        let resize_source =
            read_resize_source(&source, input.outputs.iter().any(|o| o.resize.is_some()));
        let mut outputs = Vec::with_capacity(input.outputs.len());
        for (output, destination) in input.outputs.into_iter().zip(destinations) {
            if cancelled.load(Ordering::Relaxed) {
                return Ok(None);
            }
            let preset = output.preset.unwrap_or(Preset::Fast);
            let plan = match (&source, &resize_source, output.resize) {
                (Err(error), _, _) | (_, Err(error), Some(_)) => Err(anyhow::anyhow!("{error:#}")),
                (Ok(source), Ok(Some(resize)), Some(settings)) => {
                    resize.prepare(source, &destination, preset, output.quality, settings)
                }
                (Ok(source), _, None) => {
                    prepare_original(source, &destination, preset, output.quality)
                        .map(|(plan, _)| plan)
                }
                (Ok(_), Ok(None), Some(_)) => unreachable!("Skalierungsquelle fehlt"),
            }
            .with_context(|| {
                format!(
                    "Ausgabe planen: {} → {}",
                    source_path.display(),
                    destination.display()
                )
            });
            match plan {
                Ok(plan) => outputs.push(plan),
                Err(mut error) => {
                    blocked_outputs.push(BlockedOutput::from_error(
                        &source_path,
                        destination,
                        &mut error,
                    ));
                    first_error.get_or_insert(error);
                }
            }
        }
        inputs.push(InputPlan { outputs });
    }
    if cancelled.load(Ordering::Relaxed) {
        return Ok(None);
    }
    if let Some(error) = first_error {
        return Err(error.context(PlanningFailures { blocked_outputs }));
    }
    Ok(Some(JobPlan {
        schema_version: 1,
        inputs,
    }))
}

fn run_output(
    source: &Source,
    resize_source: Option<&ResizeSource>,
    expected: &Plan,
) -> Result<Report> {
    if let Some(resize) = &expected.resize {
        let resize_source = resize_source.context("Skalierungsquelle fehlt")?;
        let actual = resize_source.prepare(
            source,
            &expected.destination,
            expected.preset,
            expected.quality,
            resize.settings,
        )?;
        verify_plan(expected, &actual)?;
        resize_source.run(source, actual)
    } else {
        let (actual, reference) = prepare_original(
            source,
            &expected.destination,
            expected.preset,
            expected.quality,
        )?;
        verify_plan(expected, &actual)?;
        run_original(source, actual, reference)
    }
}

pub fn run_job(plan: JobPlan) -> Result<JobReport> {
    run_job_with_progress(plan, &AtomicBool::new(false), |_| {})
}

#[derive(Serialize)]
pub struct JobProgress<'a> {
    pub schema_version: u32,
    pub index: usize,
    pub total: usize,
    pub source: &'a Path,
    pub destination: &'a Path,
    pub status: &'static str,
}

pub fn run_job_with_progress(
    plan: JobPlan,
    cancelled: &AtomicBool,
    mut progress: impl FnMut(JobProgress<'_>),
) -> Result<JobReport> {
    ensure!(plan.schema_version == 1, "Unbekannte Planversion");
    ensure!(!plan.inputs.is_empty(), "Plan enthält keine Quellen");
    for input in &plan.inputs {
        let first = input
            .outputs
            .first()
            .context("Plan enthält keine Ausgaben für eine Quelle")?;
        ensure!(
            input.outputs.iter().all(|output| output.schema_version == 1
                && output.source == first.source
                && output.source_sha256 == first.source_sha256),
            "Ausgaben einer Quelle haben widersprüchliche Plandaten"
        );
    }
    check_paths(
        plan.inputs
            .iter()
            .map(|input| input.outputs[0].source.as_path()),
        plan.inputs.iter().flat_map(|input| {
            input
                .outputs
                .iter()
                .map(|output| output.destination.as_path())
        }),
    )?;
    let total: usize = plan.inputs.iter().map(|input| input.outputs.len()).sum();
    let mut notify = |index, plan: &Plan, status| {
        progress(JobProgress {
            schema_version: 1,
            index,
            total,
            source: &plan.source,
            destination: &plan.destination,
            status,
        })
    };
    let mut outputs = Vec::with_capacity(total);
    'batch: for input in &plan.inputs {
        if cancelled.load(Ordering::Relaxed) {
            break;
        }
        let first = &input.outputs[0];
        let source = read_source(&first.source).and_then(|source| {
            ensure!(
                source.sha256 == first.source_sha256,
                "Quelle geändert. Auftrag neu planen"
            );
            Ok(source)
        });
        let resize_source =
            read_resize_source(&source, input.outputs.iter().any(|o| o.resize.is_some()));
        for expected in &input.outputs {
            if cancelled.load(Ordering::Relaxed) {
                break 'batch;
            }
            let index = outputs.len() + 1;
            notify(index, expected, "started");
            let result = match (&source, &resize_source) {
                (Err(error), _) => Err(anyhow::anyhow!("{error:#}")),
                (_, Err(error)) if expected.resize.is_some() => Err(anyhow::anyhow!("{error:#}")),
                (Ok(source), resize_source) => run_output(
                    source,
                    resize_source.as_ref().ok().and_then(Option::as_ref),
                    expected,
                ),
            };
            notify(
                index,
                expected,
                result.as_ref().map_or("error", |report| report.status),
            );
            outputs.push(match result {
                Ok(report) => OutputReport::Success(report),
                Err(error) => OutputReport::Error {
                    plan: expected.clone(),
                    status: "error",
                    message: format!("{error:#}"),
                },
            });
        }
    }
    let status = if outputs.len() < total {
        let remaining = plan
            .inputs
            .into_iter()
            .flat_map(|input| input.outputs)
            .skip(outputs.len());
        outputs.extend(remaining.map(|plan| OutputReport::Cancelled {
            plan,
            status: "cancelled",
        }));
        "cancelled"
    } else if outputs
        .iter()
        .all(|output| matches!(output, OutputReport::Success(_)))
    {
        "completed"
    } else if outputs
        .iter()
        .any(|output| matches!(output, OutputReport::Success(_)))
    {
        "partial"
    } else {
        "error"
    };
    Ok(JobReport {
        schema_version: 1,
        status,
        outputs,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelled_preflight_needs_no_source_and_creates_no_output() -> Result<()> {
        let root = tempfile::tempdir()?;
        let job = Job {
            schema_version: 1,
            inputs: vec![Input {
                source: "missing.png".into(),
                outputs: vec![Output {
                    destination: "out/image.png".into(),
                    preset: None,
                    quality: None,
                    resize: None,
                }],
            }],
        };
        let plan = plan_job_cancellable(job, root.path(), &AtomicBool::new(true))?;
        assert!(plan.is_none());
        assert!(!root.path().join("out").exists());
        Ok(())
    }
}
