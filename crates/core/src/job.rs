use crate::{
    Plan, Preset, Report, ResizeSettings, Source, prepare_original, read_source,
    resize::ResizeSource, run_original, verify_plan,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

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
    ensure!(job.schema_version == 1, "Unbekannte Auftragsversion");
    ensure!(!job.inputs.is_empty(), "Auftrag enthält keine Quellen");
    let mut paths = Vec::with_capacity(job.inputs.len());
    for input in &job.inputs {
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
    for (input, (source_path, destinations)) in job.inputs.into_iter().zip(paths) {
        let source = read_source(&source_path)?;
        let resize_source = input
            .outputs
            .iter()
            .any(|output| output.resize.is_some())
            .then(|| ResizeSource::read(&source))
            .transpose()
            .with_context(|| {
                format!(
                    "Quelle für Größenänderung prüfen: {}",
                    source.path.display()
                )
            })?;
        let outputs =
            input
                .outputs
                .into_iter()
                .zip(destinations)
                .map(|(output, destination)| {
                    let preset = output.preset.unwrap_or(Preset::Fast);
                    match output.resize {
                        Some(settings) => resize_source
                            .as_ref()
                            .expect("Skalierungsquelle")
                            .prepare(&source, &destination, preset, output.quality, settings),
                        None => prepare_original(&source, &destination, preset, output.quality)
                            .map(|(plan, _)| plan),
                    }
                    .with_context(|| format!("Ziel planen: {}", destination.display()))
                })
                .collect::<Result<_>>()?;
        inputs.push(InputPlan { outputs });
    }
    Ok(JobPlan {
        schema_version: 1,
        inputs,
    })
}

fn run_output(
    source: &Source,
    resize_source: Option<&ResizeSource>,
    expected: &Plan,
) -> Result<Report> {
    if let Some(resize) = expected.resize {
        let resize_source = resize_source.context("Skalierungsquelle fehlt")?;
        let actual = resize_source.prepare(
            source,
            &expected.destination,
            expected.preset,
            expected.quality,
            resize.settings,
        )?;
        verify_plan(expected, &actual)?;
        resize_source.run(actual)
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
    let mut outputs = Vec::new();
    for input in plan.inputs {
        let first = &input.outputs[0];
        let source = read_source(&first.source).and_then(|source| {
            ensure!(
                source.sha256 == first.source_sha256,
                "Quelle geändert. Auftrag neu planen"
            );
            Ok(source)
        });
        let resize_source = match &source {
            Ok(source) if input.outputs.iter().any(|output| output.resize.is_some()) => {
                ResizeSource::read(source).map(Some)
            }
            _ => Ok(None),
        };
        for expected in input.outputs {
            let result = match (&source, &resize_source) {
                (Err(error), _) => Err(anyhow::anyhow!("{error:#}")),
                (_, Err(error)) if expected.resize.is_some() => Err(anyhow::anyhow!("{error:#}")),
                (Ok(source), resize_source) => run_output(
                    source,
                    resize_source.as_ref().ok().and_then(Option::as_ref),
                    &expected,
                ),
            };
            outputs.push(match result {
                Ok(report) => OutputReport::Success(report),
                Err(error) => OutputReport::Error {
                    plan: expected,
                    status: "error",
                    message: format!("{error:#}"),
                },
            });
        }
    }
    let status = if outputs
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
