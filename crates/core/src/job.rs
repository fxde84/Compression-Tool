use crate::{
    OriginalAction, OriginalReport, Plan, Preset, Report, ResizeSettings, SizeChange, Source,
    Target, XmpConflictDetail, XmpConflictError, XmpOrientationConflict, originals,
    prepare_original,
    recipe::{PackName, SourceReader},
    resize::ResizeSource,
    run_original, verify_plan,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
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
    #[serde(default)]
    pub original_action: OriginalAction,
    pub source: PathBuf,
    pub outputs: Vec<Output>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Output {
    #[serde(default)]
    pub skip_if_larger: bool,
    pub destination: PathBuf,
    pub preset: Option<Preset>,
    pub quality: Option<u8>,
    pub resize: Option<ResizeSettings>,
    #[serde(default)]
    pub copyright: Option<crate::CopyrightEdit>,
}

pub(crate) struct BatchInput {
    pub original_action: OriginalAction,
    pub source: PathBuf,
    pub archive_member: Option<String>,
    pub outputs: Vec<(Output, Option<PackName>)>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JobPlan {
    pub schema_version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_root: Option<PathBuf>,
    pub inputs: Vec<InputPlan>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InputPlan {
    #[serde(default)]
    pub original_action: OriginalAction,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_output_count: Option<usize>,
    pub outputs: Vec<Plan>,
}

#[derive(Debug, Serialize)]
pub struct BlockedOutput {
    pub source: PathBuf,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub archive_member: Option<String>,
    pub destination: PathBuf,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub xmp_conflicts: Option<Vec<XmpConflictDetail>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub xmp_orientation_conflict: Option<XmpOrientationConflict>,
}

impl BlockedOutput {
    fn from_error(
        source: &Path,
        member: Option<&str>,
        destination: PathBuf,
        error: &mut anyhow::Error,
    ) -> Self {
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
            archive_member: member.map(str::to_owned),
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
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub original_actions: Vec<OriginalReport>,
    pub schema_version: u32,
    pub status: &'static str,
    pub outputs: Vec<OutputReport>,
    pub size_totals: SizeTotals,
}

#[derive(Serialize)]
pub struct SizeTotals {
    pub input_bytes: u64,
    pub output_bytes: u64,
    #[serde(flatten)]
    pub change: SizeChange,
}

impl SizeTotals {
    fn from_outputs(outputs: &[OutputReport], source_keys: &HashMap<&Path, PathBuf>) -> Self {
        let mut counted_sources = HashSet::new();
        let mut input_bytes = 0;
        let mut output_bytes = 0;
        for output in outputs {
            if let OutputReport::Success(report) = output
                && report.verified
                && let Some(bytes) = report.output_bytes
            {
                let key = (
                    &source_keys[report.plan.source.as_path()],
                    report.plan.archive_member.as_deref(),
                );
                if counted_sources.insert(key) {
                    input_bytes += report.plan.input_bytes as u64;
                }
                output_bytes += bytes as u64;
            }
        }
        Self {
            input_bytes,
            output_bytes,
            change: SizeChange::between(input_bytes, output_bytes),
        }
    }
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
pub(crate) fn path_key(path: &Path) -> Result<PathBuf> {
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
    entries: impl IntoIterator<Item = (&'a Path, Option<&'a str>, &'a Path, OriginalAction)>,
    output_root: Option<&Path>,
) -> Result<HashMap<&'a Path, PathBuf>> {
    if let Some(root) = output_root {
        ensure!(
            path_key(root)? == root,
            "Ausgabeordner wurde umgeleitet. Auftrag neu planen"
        );
    }
    let mut source_keys = HashMap::new();
    let mut targets = HashMap::new();
    for (source, member, destination, action) in entries {
        if let std::collections::hash_map::Entry::Vacant(slot) = source_keys.entry(source) {
            slot.insert(path_key(source)?);
        }
        let key = path_key(destination)?;
        if let Some(root) = output_root {
            ensure!(
                key.starts_with(root) && key != root,
                "Ziel liegt außerhalb des Ausgabeordners: {}",
                destination.display()
            );
            for parent in destination.ancestors().skip(1) {
                match fs::metadata(parent) {
                    Ok(meta) => {
                        ensure!(
                            meta.is_dir(),
                            "Zielordner ist eine Datei: {}",
                            parent.display()
                        );
                        break;
                    }
                    Err(e)
                        if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) =>
                    {
                        ()
                    }
                    Err(e) => return Err(e.into()),
                }
            }
            ensure!(
                !destination.is_dir(),
                "Zieldatei ist bereits ein Ordner: {}",
                destination.display()
            );
        }
        let replaces_self =
            action == OriginalAction::Replace && crate::is_original_path(source, destination);
        if let Some((other, other_member, _)) = targets.insert(key, (source, member, replaces_self))
        {
            let label = |path: &Path, entry: Option<&str>| match entry {
                Some(name) => format!("{} [{}]", path.display(), name),
                None => path.display().to_string(),
            };
            anyhow::bail!(
                "Mehrere Ausgaben verwenden dasselbe Ziel: {} ({} und {})",
                destination.display(),
                label(other, other_member),
                label(source, member)
            );
        }
    }
    let sources: HashSet<_> = source_keys.values().collect();
    for (key, (_, _, replaces_self)) in &targets {
        ensure!(
            *replaces_self || !sources.contains(key),
            "Ziel ist eine Quelle des Auftrags: {}",
            key.display()
        );
        ensure!(
            !key.ancestors()
                .skip(1)
                .any(|parent| targets.contains_key(parent)),
            "Ziel liegt unter einem anderen Ausgabeziel: {}",
            key.display()
        );
    }
    Ok(source_keys)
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
    let inputs = job
        .inputs
        .into_iter()
        .map(|input| BatchInput {
            original_action: input.original_action,
            source: input.source,
            archive_member: None,
            outputs: input.outputs.into_iter().map(|o| (o, None)).collect(),
        })
        .collect();
    plan_inputs(inputs, base, cancelled, None, |_| {})
}

pub(crate) fn plan_inputs(
    batch: Vec<BatchInput>,
    base: &Path,
    cancelled: &AtomicBool,
    output_root: Option<PathBuf>,
    mut on_blocked: impl FnMut(&BlockedOutput),
) -> Result<Option<JobPlan>> {
    ensure!(!batch.is_empty(), "Auftrag enthält keine Quellen");
    let mut paths = Vec::with_capacity(batch.len());
    for input in &batch {
        if cancelled.load(Ordering::Relaxed) {
            return Ok(None);
        }
        ensure!(!input.outputs.is_empty(), "Quelle enthält keine Ausgaben");
        ensure!(!input.source.as_os_str().is_empty(), "Quellpfad fehlt");
        let source = std::path::absolute(base.join(&input.source))?;
        let destinations = input
            .outputs
            .iter()
            .map(|(output, _)| {
                ensure!(!output.destination.as_os_str().is_empty(), "Zielpfad fehlt");
                Ok(std::path::absolute(base.join(&output.destination))?)
            })
            .collect::<Result<Vec<_>>>()?;
        paths.push((source, destinations));
    }
    if output_root.is_none() {
        check_paths(
            paths
                .iter()
                .zip(&batch)
                .flat_map(|((source, dests), input)| {
                    dests.iter().map(move |dest| {
                        (
                            source.as_path(),
                            input.archive_member.as_deref(),
                            dest.as_path(),
                            input.original_action,
                        )
                    })
                }),
            None,
        )?;
    }
    let mut reader = SourceReader::default();
    let mut inputs = Vec::with_capacity(batch.len());
    let mut blocked_outputs = Vec::new();
    let mut first_error = None;
    for (mut input, (source_path, destinations)) in batch.into_iter().zip(paths) {
        if cancelled.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let source = reader.read(&source_path, input.archive_member.as_deref());
        if let Ok(ref source) = source {
            for (output, _) in &mut input.outputs {
                if output.resize.is_none() {
                    output.resize = ResizeSettings::for_conversion(
                        &source.bytes,
                        &output.destination,
                        output.quality,
                    );
                }
            }
        }
        let resize_source = read_resize_source(
            &source,
            input.outputs.iter().any(|(o, _)| o.resize.is_some()),
        );
        let mut outputs = Vec::with_capacity(input.outputs.len());
        for ((output, naming), destination) in input.outputs.into_iter().zip(destinations) {
            if cancelled.load(Ordering::Relaxed) {
                return Ok(None);
            }
            let preset = output.preset.unwrap_or(Preset::Fast);
            let target = Target {
                copyright: output.copyright.as_ref(),
                allow_replacement: input.original_action == OriginalAction::Replace,
                skip_if_larger: output.skip_if_larger,
                path: &destination,
                naming: naming.as_ref(),
            };
            let plan = match (&source, &resize_source, output.resize) {
                (Err(error), _, _) | (_, Err(error), Some(_)) => Err(anyhow::anyhow!("{error:#}")),
                (Ok(source), Ok(Some(resize)), Some(settings)) => {
                    resize.prepare(source, target, preset, output.quality, settings)
                }
                (Ok(source), _, None) => {
                    prepare_original(source, target, preset, output.quality).map(|(plan, _)| plan)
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
                    let blocked = BlockedOutput::from_error(
                        &source_path,
                        input.archive_member.as_deref(),
                        destination,
                        &mut error,
                    );
                    on_blocked(&blocked);
                    blocked_outputs.push(blocked);
                    first_error.get_or_insert(error);
                }
            }
        }
        inputs.push(InputPlan {
            original_action: input.original_action,
            original_output_count: (input.original_action != OriginalAction::Keep)
                .then_some(outputs.len()),
            outputs,
        });
    }
    if cancelled.load(Ordering::Relaxed) {
        return Ok(None);
    }
    if let Some(error) = first_error {
        return Err(error.context(PlanningFailures { blocked_outputs }));
    }
    let plan = JobPlan {
        schema_version: 1,
        inputs,
        output_root,
    };
    if plan.output_root.is_some() {
        check_plan_paths(&plan)?;
    } else {
        // Explicit job paths were checked before reading the images.
        originals::validate_inputs(&plan.inputs)?;
    }
    Ok(Some(plan))
}

fn check_plan_paths(plan: &JobPlan) -> Result<HashMap<&Path, PathBuf>> {
    originals::validate_inputs(&plan.inputs)?;
    check_paths(
        plan.inputs.iter().flat_map(|input| {
            input.outputs.iter().map(move |p| {
                (
                    p.source.as_path(),
                    p.archive_member.as_deref(),
                    p.destination.as_path(),
                    input.original_action,
                )
            })
        }),
        plan.output_root.as_deref(),
    )
}

fn run_output(
    source: &Source,
    resize_source: Option<&ResizeSource>,
    expected: &Plan,
    action: OriginalAction,
    staged: &mut Option<tempfile::NamedTempFile>,
    output_digests: bool,
) -> Result<Report> {
    let publication = match action {
        OriginalAction::Keep if !output_digests => crate::Publication::Normal,
        OriginalAction::Replace if expected.source == expected.destination => {
            let parent = expected.source.parent().context("Quellordner fehlt")?;
            crate::Publication::Replacement(staged.insert(tempfile::NamedTempFile::new_in(parent)?))
        }
        _ => crate::Publication::WithDigest,
    };
    let target = Target {
        allow_replacement: matches!(publication, crate::Publication::Replacement(_)),
        ..Target::from_plan(expected)
    };
    if let Some(resize) = &expected.resize {
        let resize_source = resize_source.context("Skalierungsquelle fehlt")?;
        let actual = resize_source.prepare(
            source,
            target,
            expected.preset,
            expected.quality,
            resize.settings,
        )?;
        verify_plan(expected, &actual)?;
        resize_source.run(source, actual, publication)
    } else {
        let (actual, reference) =
            prepare_original(source, target, expected.preset, expected.quality)?;
        verify_plan(expected, &actual)?;
        run_original(source, actual, reference, publication)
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub archive_member: Option<&'a str>,
    pub destination: &'a Path,
    pub status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

pub fn run_job_with_progress(
    plan: JobPlan,
    cancelled: &AtomicBool,
    progress: impl FnMut(JobProgress<'_>),
) -> Result<JobReport> {
    run_job_with_diagnostics(plan, cancelled, progress, |_| {})
}

pub fn run_job_with_diagnostics(
    plan: JobPlan,
    cancelled: &AtomicBool,
    progress: impl FnMut(JobProgress<'_>),
    on_original: impl FnMut(&OriginalReport),
) -> Result<JobReport> {
    run_job_with_output_digests(plan, cancelled, false, progress, on_original)
}

/// Optionally retain fingerprints of the exact published bytes for later image comparisons.
pub fn run_job_with_output_digests(
    plan: JobPlan,
    cancelled: &AtomicBool,
    output_digests: bool,
    mut progress: impl FnMut(JobProgress<'_>),
    mut on_original: impl FnMut(&OriginalReport),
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
                && output.archive_member == first.archive_member
                && output.source_sha256 == first.source_sha256),
            "Ausgaben einer Quelle haben widersprüchliche Plandaten"
        );
    }
    let source_keys = check_plan_paths(&plan)?;
    let mut reader = SourceReader::default();
    let total: usize = plan.inputs.iter().map(|input| input.outputs.len()).sum();
    let mut notify = |index, plan: &Plan, status, message| {
        progress(JobProgress {
            schema_version: 1,
            index,
            total,
            source: &plan.source,
            archive_member: plan.archive_member.as_deref(),
            destination: &plan.destination,
            status,
            message,
        })
    };
    let mut outputs = Vec::with_capacity(total);
    let mut original_actions = Vec::new();
    let mut record_original = |action: OriginalReport| {
        on_original(&action);
        original_actions.push(action);
    };
    for input in &plan.inputs {
        if cancelled.load(Ordering::Relaxed) {
            let start = outputs.len();
            outputs.extend(
                input
                    .outputs
                    .iter()
                    .cloned()
                    .map(|plan| OutputReport::Cancelled {
                        plan,
                        status: "cancelled",
                    }),
            );
            if input.original_action != OriginalAction::Keep {
                record_original(originals::finish(
                    input,
                    &mut outputs[start..],
                    None,
                    cancelled,
                ));
            }
            continue;
        }
        let first = &input.outputs[0];
        let source = reader
            .read(&first.source, first.archive_member.as_deref())
            .and_then(|source| {
                ensure!(
                    source.sha256 == first.source_sha256,
                    "Quelle geändert. Auftrag neu planen"
                );
                Ok(source)
            });
        let resize_source =
            read_resize_source(&source, input.outputs.iter().any(|o| o.resize.is_some()));
        let start = outputs.len();
        let mut staged = None;
        for expected in &input.outputs {
            if cancelled.load(Ordering::Relaxed) {
                outputs.push(OutputReport::Cancelled {
                    plan: expected.clone(),
                    status: "cancelled",
                });
                continue;
            }
            let index = outputs.len() + 1;
            notify(index, expected, "started", None);
            let result = match (&source, &resize_source) {
                (Err(error), _) => Err(anyhow::anyhow!("{error:#}")),
                (_, Err(error)) if expected.resize.is_some() => Err(anyhow::anyhow!("{error:#}")),
                (Ok(source), resize_source) => run_output(
                    source,
                    resize_source.as_ref().ok().and_then(Option::as_ref),
                    expected,
                    input.original_action,
                    &mut staged,
                    output_digests,
                ),
            };
            notify(
                index,
                expected,
                result.as_ref().map_or("error", |report| {
                    if report.verified && expected.source == expected.destination {
                        "staged"
                    } else {
                        report.status
                    }
                }),
                result.as_ref().err().map(|error| format!("{error:#}")),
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
        if input.original_action != OriginalAction::Keep {
            record_original(originals::finish(
                input,
                &mut outputs[start..],
                staged,
                cancelled,
            ));
        }
    }
    let status = if cancelled.load(Ordering::Relaxed) {
        "cancelled"
    } else if outputs
        .iter()
        .all(|output| matches!(output, OutputReport::Success(_)))
        && original_actions
            .iter()
            .all(|action| action.status == "applied")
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
    // Original actions finalize staged replacements and can revise earlier success rows.
    let size_totals = SizeTotals::from_outputs(&outputs, &source_keys);
    Ok(JobReport {
        original_actions,
        schema_version: 1,
        status,
        outputs,
        size_totals,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_source_across_job_groups_counts_once_in_size_totals() -> Result<()> {
        let root = tempfile::tempdir()?;
        let folder = root.path();
        fs::create_dir(folder.join("Bilder"))?;
        let image = include_bytes!("../../../tests/fixtures/avif-astronaut.png");
        fs::write(folder.join("Foto.png"), image)?;
        let job = serde_json::from_value(serde_json::json!({"schema_version":1,"inputs":[
            {"source":"Foto.png","outputs":[{"destination":"a.png"}]},
            {"source":"Bilder/../Foto.png","outputs":[{"destination":"b.png"}]}
        ]}))?;
        let result = run_job(plan_job(job, folder)?)?;
        let written =
            fs::metadata(folder.join("a.png"))?.len() + fs::metadata(folder.join("b.png"))?.len();
        assert_eq!(result.size_totals.input_bytes, image.len() as u64);
        assert_eq!(result.size_totals.output_bytes, written);
        assert_eq!(
            result.size_totals.change.delta_bytes,
            i128::from(written) - image.len() as i128
        );
        Ok(())
    }

    #[test]
    fn cancelled_preflight_needs_no_source_and_creates_no_output() -> Result<()> {
        let root = tempfile::tempdir()?;
        let job = Job {
            schema_version: 1,
            inputs: vec![Input {
                original_action: OriginalAction::Keep,
                source: "missing.png".into(),
                outputs: vec![Output {
                    copyright: None,
                    skip_if_larger: false,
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
