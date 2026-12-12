use crate::{
    OriginalAction, OriginalReport, Plan, Preset, Report, ResizeSettings, SizeChange, Source,
    Target, XmpConflictDetail, XmpConflictError, XmpOrientationConflict, originals,
    performance::{self, PerformanceLimits, PerformanceOptions},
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

mod estimate;
pub use estimate::SizeEstimate;
mod preview;
pub use preview::{
    DeferredPreview, PreviewImages, PreviewMeasurement, PreviewStart, VariantPreview,
};
pub(crate) mod scheduler;
pub(crate) mod series_crop;
use scheduler::{JobUsage, Reservation};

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
    #[serde(default)]
    pub copy_original: bool,
    #[serde(default)]
    pub max_bytes: Option<u64>,
    #[serde(default)]
    pub min_quality: Option<u8>,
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
    #[serde(default, skip_serializing_if = "default_options")]
    pub performance_options: PerformanceOptions,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub performance: Option<PerformancePreview>,
    pub inputs: Vec<InputPlan>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub omitted_variants: Vec<OmittedVariant>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OmittedVariant {
    pub source: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive_member: Option<String>,
    pub input_bytes: usize,
    /// Zero-based index in the recipe, including preceding unmatched variants.
    pub variant_index: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub reasons: Vec<String>,
}

fn default_options(options: &PerformanceOptions) -> bool {
    *options == PerformanceOptions::default()
}

#[derive(Serialize, Deserialize)]
pub struct PerformancePreview {
    #[serde(flatten)]
    pub limits: PerformanceLimits,
    pub estimated_parallel_inputs: usize,
}

impl PerformancePreview {
    fn new(limits: PerformanceLimits, weights: &[u64], inputs: &[InputPlan]) -> Self {
        let estimated_parallel_inputs = if inputs
            .iter()
            .any(|i| i.original_action != OriginalAction::Keep)
        {
            1
        } else {
            performance::estimated_parallel_inputs(weights, &limits)
        };
        Self {
            limits,
            estimated_parallel_inputs,
        }
    }
}

#[derive(Serialize)]
pub struct ExecutionPerformance {
    #[serde(flatten)]
    pub preview: PerformancePreview,
    pub peak_active_inputs: usize,
    pub peak_reserved_bytes: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InputPlan {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estimated_ram_bytes: Option<u64>,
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
    pub performance: ExecutionPerformance,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub original_actions: Vec<OriginalReport>,
    pub schema_version: u32,
    pub status: &'static str,
    pub outputs: Vec<OutputReport>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub omitted_variants: Vec<OmittedVariant>,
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
    omitted: &'a [OmittedVariant],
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
    for row in omitted {
        if let std::collections::hash_map::Entry::Vacant(slot) =
            source_keys.entry(row.source.as_path())
        {
            slot.insert(path_key(&row.source)?);
        }
    }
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
    plan_inputs(inputs, base, cancelled, None, None, |_| {})
}

pub(crate) fn plan_inputs(
    mut batch: Vec<BatchInput>,
    base: &Path,
    cancelled: &AtomicBool,
    output_root: Option<PathBuf>,
    series_settings: Option<crate::SeriesCropSettings>,
    mut on_blocked: impl FnMut(&BlockedOutput),
) -> Result<Option<JobPlan>> {
    scheduler::check_entry()?;
    ensure!(!batch.is_empty(), "Auftrag enthält keine Quellen");
    for input in &mut batch {
        if cancelled.load(Ordering::Relaxed) {
            return Ok(None);
        }
        ensure!(!input.outputs.is_empty(), "Quelle enthält keine Ausgaben");
        ensure!(!input.source.as_os_str().is_empty(), "Quellpfad fehlt");
        input.source = std::path::absolute(base.join(&input.source))?;
        for (output, _) in &mut input.outputs {
            ensure!(!output.destination.as_os_str().is_empty(), "Zielpfad fehlt");
            output.destination = std::path::absolute(base.join(&output.destination))?;
        }
    }
    if output_root.is_none() {
        check_paths(
            batch.iter().flat_map(|input| {
                input.outputs.iter().map(move |(output, _)| {
                    (
                        input.source.as_path(),
                        input.archive_member.as_deref(),
                        output.destination.as_path(),
                        input.original_action,
                    )
                })
            }),
            &[],
            None,
        )?;
    }
    let mut reader = SourceReader::default();
    let mut inputs = Vec::with_capacity(batch.len());
    let mut blocked_outputs = Vec::new();
    let mut first_error = None;
    let mut omitted_variants = Vec::new();
    let options = PerformanceOptions::current()?;
    let limits = PerformanceLimits::for_plan(options)?;
    let series = match series_settings {
        Some(settings) => {
            let Some(series) = series_crop::analyze(&batch, settings, &limits, cancelled)? else {
                return Ok(None);
            };
            Some(series)
        }
        None => None,
    };
    let mut weights = Vec::with_capacity(batch.len());
    for (index, mut input) in batch.into_iter().enumerate() {
        let crop_member = series.as_ref().map(|members| &members[index]);
        let frame = crop_member.map(|member| member.frame);
        // The size of an unplanned raster is not known when opening the source.
        // Reserve the budget exclusively for this preflight before reading it.
        let Some(_reservation) =
            Reservation::acquire(&limits, limits.ram_budget_bytes, cancelled, None)
        else {
            return Ok(None);
        };
        let member = input.archive_member.as_deref();
        let source_path = input.source;
        let original_variant_count = input.outputs.len();
        let source = reader.byte_len(&source_path, member).and_then(|length| {
            limits.check_input(performance::estimate_read_bytes(length))?;
            let source = reader.read_sized(&source_path, member, Some(length.try_into()?))?;
            if let Some(member) = crop_member {
                ensure!(
                    source.sha256 == member.source_sha256,
                    "Quelle seit der Rahmenberechnung geändert. Serienzuschnitt neu planen"
                );
            }
            crate::recipe::conditions::apply(
                &source,
                &mut input.outputs,
                &limits,
                &mut omitted_variants,
            )?;
            Ok(source)
        });
        if input.outputs.is_empty() {
            continue;
        }
        let has_omissions = input.outputs.len() < original_variant_count;
        if let Ok(ref source) = source {
            for (output, _) in &mut input.outputs {
                if !output.copy_original && output.resize.is_none() {
                    output.resize = if output.max_bytes.is_some() {
                        let mut settings = ResizeSettings::original_size();
                        // The native same-size WebP path retains these blocks.
                        if crate::extension(&output.destination) == "webp"
                            && source.bytes.starts_with(b"RIFF")
                            && source.bytes.get(8..12) == Some(b"WEBP")
                        {
                            settings.metadata.exif = true;
                            settings.metadata.xmp = true;
                        }
                        Some(settings)
                    } else {
                        ResizeSettings::for_conversion(
                            &source.bytes,
                            &output.destination,
                            output.quality,
                        )
                    };
                }
            }
        }
        let source = source.and_then(|source| {
            limits.check_input(performance::estimate_batch_planning_bytes(
                &source.bytes,
                &input.outputs,
                frame,
            ))?;
            Ok(source)
        });
        let resize_source = read_resize_source(
            &source,
            input
                .outputs
                .iter()
                .any(|(o, _)| !o.copy_original && o.resize.is_some()),
        );
        let mut outputs = Vec::with_capacity(input.outputs.len());
        for (output, naming) in input.outputs {
            if cancelled.load(Ordering::Relaxed) {
                return Ok(None);
            }
            let destination = output.destination;
            let preset = output.preset.unwrap_or(Preset::Fast);
            let target = Target {
                copyright: output.copyright.as_ref(),
                allow_replacement: input.original_action == OriginalAction::Replace,
                skip_if_larger: output.skip_if_larger,
                max_bytes: output.max_bytes,
                min_quality: output.min_quality,
                path: &destination,
                naming: naming.as_ref(),
            };
            let plan = match (&source, &resize_source, output.resize) {
                (Ok(source), _, _) if output.copy_original => {
                    if output.preset.is_some()
                        || output.quality.is_some()
                        || output.resize.is_some()
                        || output.copyright.is_some()
                    {
                        Err(anyhow::anyhow!(
                            "Originalkopie erlaubt keine Bild- oder Metadatenbearbeitung"
                        ))
                    } else {
                        crate::copy_original::prepare(source, target)
                    }
                }
                (Err(error), _, _) | (_, Err(error), Some(_)) => Err(anyhow::anyhow!("{error:#}")),
                (Ok(source), Ok(Some(resize)), Some(settings)) => resize.prepare_with_crop(
                    source,
                    target,
                    preset,
                    output.quality,
                    settings,
                    frame,
                ),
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
                    scheduler::call_listener(|| on_blocked(&blocked));
                    blocked_outputs.push(blocked);
                    first_error.get_or_insert(error);
                }
            }
        }
        let bytes = performance::estimate_input_bytes(&outputs);
        if !outputs.is_empty() {
            limits
                .check_input(bytes)
                .with_context(|| format!("RAM-Budget für {}", source_path.display()))?;
        }
        weights.push(bytes);
        // A conditional in-place output can be absent while other derivatives apply.
        // There is then no verified replacement to publish for this source.
        if has_omissions
            && input.original_action == OriginalAction::Replace
            && outputs.iter().all(|p| p.source != p.destination)
        {
            input.original_action = OriginalAction::Keep;
        }
        inputs.push(InputPlan {
            estimated_ram_bytes: Some(bytes),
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
        performance: Some(PerformancePreview::new(limits, &weights, &inputs)),
        performance_options: options,
        schema_version: 1,
        inputs,
        omitted_variants,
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

pub(crate) fn check_plan_paths(plan: &JobPlan) -> Result<HashMap<&Path, PathBuf>> {
    series_crop::validate_planned(&plan.inputs)?;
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
        &plan.omitted_variants,
        plan.output_root.as_deref(),
    )
}

/// Optional durable evidence for verified outputs of a keep-original batch.
pub trait OutputCheckpoints: Sync {
    fn prepared(&self, plan: &Plan, digest: [u8; 32]) -> Result<()>;
    fn reuse(&self, plan: &Plan) -> Result<Option<([u8; 32], usize)>>;
}

fn run_output(
    source: &Source,
    resize_source: Option<&ResizeSource>,
    expected: &Plan,
    action: OriginalAction,
    staged: &mut Option<tempfile::NamedTempFile>,
    work: &ExportWork<'_>,
) -> Result<Report> {
    let publication = match action {
        OriginalAction::Keep if !work.output_digests => crate::Publication::Normal,
        OriginalAction::Replace if expected.source == expected.destination => {
            let parent = expected.source.parent().context("Quellordner fehlt")?;
            crate::Publication::Replacement(staged.insert(tempfile::NamedTempFile::new_in(parent)?))
        }
        _ => crate::Publication::WithDigest(work.checkpoints),
    };
    let mut report =
        encode_planned_output(source, resize_source, expected, publication, work.cancelled)?;
    if report.reason == "destination_exists"
        && let Some(checkpoints) = work.checkpoints
        && let Some((digest, size)) = checkpoints.reuse(&report.plan)?
    {
        report.status = "reused";
        report.reason = "sha256_verified";
        report.verified = true;
        report.output_digest = Some(digest);
        report.output_bytes = Some(size);
        report.size_change = Some(SizeChange::between(
            report.plan.input_bytes as u64,
            size as u64,
        ));
    }
    Ok(report)
}

fn encode_planned_output(
    source: &Source,
    resize_source: Option<&ResizeSource>,
    expected: &Plan,
    publication: crate::Publication,
    cancelled: &AtomicBool,
) -> Result<Report> {
    let target = Target {
        allow_replacement: publication.replaces_original(),
        ..Target::from_plan(expected)
    };
    if expected.operation == crate::Operation::CopyOriginal {
        let actual = crate::copy_original::prepare(source, target)?;
        verify_plan(expected, &actual)?;
        run_original(
            source,
            actual,
            crate::Reference::CopyOriginal,
            publication,
            cancelled,
        )
    } else if let Some(resize) = &expected.resize {
        let resize_source = resize_source.context("Skalierungsquelle fehlt")?;
        let actual = resize_source.prepare_with_crop(
            source,
            target,
            expected.preset,
            expected.quality,
            resize.settings,
            resize.series_crop,
        )?;
        verify_plan(expected, &actual)?;
        resize_source.run(source, actual, publication, cancelled)
    } else {
        let (actual, reference) =
            prepare_original(source, target, expected.preset, expected.quality)?;
        verify_plan(expected, &actual)?;
        run_original(source, actual, reference, publication, cancelled)
    }
}

pub(crate) fn stage_delivery(
    plan: &Plan,
    file: &mut tempfile::NamedTempFile,
    options: PerformanceOptions,
    cancelled: &AtomicBool,
) -> Result<Report> {
    scheduler::check_entry()?;
    let plans = std::slice::from_ref(plan);
    let reserved = performance::estimate_input_bytes(plans);
    let limits = PerformanceLimits::for_plan(options)?;
    limits.check_input(reserved)?;
    let _slot = Reservation::acquire(&limits, reserved, cancelled, None)
        .context("Reparatur abgebrochen")?;
    let source = SourceReader::default().read_sized(
        &plan.source,
        plan.archive_member.as_deref(),
        Some(plan.input_bytes),
    )?;
    ensure!(
        source.sha256 == plan.source_sha256,
        "Quelle geändert. Lieferung erneut prüfen"
    );
    ensure!(
        performance::estimate_execution_bytes(&source.bytes, plans)? <= reserved,
        "RAM-Schätzung passt nicht zur Quelle"
    );
    let resize = plan
        .resize
        .as_ref()
        .map(|_| ResizeSource::read(&source))
        .transpose()?;
    encode_planned_output(
        &source,
        resize.as_ref(),
        plan,
        crate::Publication::Delivery(file),
        cancelled,
    )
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

struct InputResult {
    outputs: Vec<OutputReport>,
    original: Option<OriginalReport>,
}

struct ExportWork<'a> {
    limits: &'a PerformanceLimits,
    weights: &'a [u64],
    offsets: &'a [usize],
    inputs: &'a [InputPlan],
    total: usize,
    cancelled: &'a AtomicBool,
    output_digests: bool,
    checkpoints: Option<&'a dyn OutputCheckpoints>,
    usage: JobUsage,
    archive: std::sync::Mutex<SourceReader>,
}

impl<'a> ExportWork<'a> {
    fn read_source(&self, first: &Plan) -> Result<Source> {
        let length = Some(first.input_bytes);
        if let Some(member) = first.archive_member.as_deref() {
            // Share the ZIP directory. Only the seek/read of a member needs the archive cursor.
            self.archive
                .lock()
                .unwrap()
                .read_sized(&first.source, Some(member), length)
        } else {
            crate::read_source_sized(&first.source, length)
        }
    }

    fn run_input(&self, index: usize, mut progress: impl FnMut(JobProgress<'a>)) -> InputResult {
        let input = &self.inputs[index];
        let reserved = self.weights[index];
        let reservation =
            Reservation::acquire(self.limits, reserved, self.cancelled, Some(&self.usage));
        let mut staged = None;
        let mut outputs = Vec::with_capacity(input.outputs.len());
        if reservation.is_some() {
            let first = &input.outputs[0];
            let source = self
                .read_source(first)
                .context("Quelle geändert oder nicht mehr lesbar. Auftrag neu planen")
                .and_then(|source| {
                    ensure!(
                        source.sha256 == first.source_sha256,
                        "Quelle geändert. Auftrag neu planen"
                    );
                    ensure!(
                        performance::estimate_execution_bytes(&source.bytes, &input.outputs)?
                            <= reserved,
                        "RAM-Schätzung passt nicht zur Quelle. Auftrag neu planen"
                    );
                    Ok(source)
                });
            let resize_source =
                read_resize_source(&source, input.outputs.iter().any(|o| o.resize.is_some()));
            for (variant, expected) in input.outputs.iter().enumerate() {
                if self.cancelled.load(Ordering::Acquire) {
                    break;
                }
                let mut notify = |status, message| {
                    progress(JobProgress {
                        schema_version: 1,
                        index: self.offsets[index] + variant + 1,
                        total: self.total,
                        source: &expected.source,
                        archive_member: expected.archive_member.as_deref(),
                        destination: &expected.destination,
                        status,
                        message,
                    })
                };
                notify("started", None);
                let result = match (&source, &resize_source) {
                    (Err(error), _) => Err(anyhow::anyhow!("{error:#}")),
                    (_, Err(error)) if expected.resize.is_some() => {
                        Err(anyhow::anyhow!("{error:#}"))
                    }
                    (Ok(source), resize_source) => run_output(
                        source,
                        resize_source.as_ref().ok().and_then(Option::as_ref),
                        expected,
                        input.original_action,
                        &mut staged,
                        self,
                    ),
                };
                outputs.push(match result {
                    Ok(report) => {
                        let status = if report.verified && expected.source == expected.destination {
                            "staged"
                        } else {
                            report.status
                        };
                        notify(status, None);
                        OutputReport::Success(report)
                    }
                    Err(error) if error.is::<crate::media::Cancelled>() => {
                        notify("cancelled", None);
                        break;
                    }
                    Err(error) => {
                        let message = format!("{error:#}");
                        notify("error", Some(message.clone()));
                        OutputReport::Error {
                            plan: expected.clone(),
                            status: "error",
                            message,
                        }
                    }
                });
            }
        }
        for expected in &input.outputs[outputs.len()..] {
            outputs.push(OutputReport::Cancelled {
                plan: expected.clone(),
                status: "cancelled",
            });
        }
        let original = (input.original_action != OriginalAction::Keep)
            .then(|| originals::finish(input, &mut outputs, staged, self.cancelled));
        InputResult { outputs, original }
    }

    fn run_parallel(&self, mut progress: impl FnMut(JobProgress<'_>)) -> Result<Vec<InputResult>> {
        use std::{
            sync::{atomic::AtomicUsize, mpsc},
            thread,
        };
        enum Event<'a> {
            Progress(JobProgress<'a>),
            Finished(usize, InputResult),
        }
        let cursor = AtomicUsize::new(0);
        let cursor = &cursor;
        let mut groups: Vec<Option<InputResult>> = (0..self.inputs.len()).map(|_| None).collect();
        let workers = self.limits.max_threads.min(self.inputs.len());
        thread::scope(|scope| -> Result<()> {
            let (send, receive) = mpsc::sync_channel(workers.saturating_mul(2));
            for worker in 0..workers {
                let sender = send.clone();
                let result = thread::Builder::new()
                    .name(format!("bildkern-{worker}"))
                    .spawn_scoped(scope, move || {
                        loop {
                            let index = cursor.fetch_add(1, Ordering::Relaxed);
                            if index >= self.inputs.len() {
                                break;
                            }
                            let group = self.run_input(index, |p| {
                                let _ = sender.send(Event::Progress(p));
                            });
                            if sender.send(Event::Finished(index, group)).is_err() {
                                break;
                            }
                        }
                    });
                if let Err(error) = result {
                    if worker == 0 {
                        return Err(error).context("Export-Thread starten");
                    }
                    break;
                }
            }
            drop(send);
            for event in receive {
                match event {
                    Event::Progress(p) => progress(p),
                    Event::Finished(index, group) => groups[index] = Some(group),
                }
            }
            Ok(())
        })?;
        groups
            .into_iter()
            .map(|group| group.context("Ergebnis einer Quelle fehlt"))
            .collect()
    }
}

/// Optionally retain fingerprints of the exact published bytes for later image comparisons.
pub fn run_job_with_output_digests(
    plan: JobPlan,
    cancelled: &AtomicBool,
    output_digests: bool,
    progress: impl FnMut(JobProgress<'_>),
    on_original: impl FnMut(&OriginalReport),
) -> Result<JobReport> {
    execute(plan, cancelled, output_digests, None, progress, on_original)
}

pub fn run_job_with_checkpoints(
    plan: JobPlan,
    cancelled: &AtomicBool,
    checkpoints: &dyn OutputCheckpoints,
    progress: impl FnMut(JobProgress<'_>),
) -> Result<JobReport> {
    ensure!(
        plan.inputs
            .iter()
            .all(|i| i.original_action == OriginalAction::Keep),
        "Fortsetzbare Aufträge müssen Originale behalten"
    );
    execute(plan, cancelled, true, Some(checkpoints), progress, |_| {})
}

fn execute(
    plan: JobPlan,
    cancelled: &AtomicBool,
    output_digests: bool,
    checkpoints: Option<&dyn OutputCheckpoints>,
    mut progress: impl FnMut(JobProgress<'_>),
    mut on_original: impl FnMut(&OriginalReport),
) -> Result<JobReport> {
    scheduler::check_entry()?;
    ensure!(plan.schema_version == 1, "Unbekannte Planversion");
    ensure!(
        !plan.inputs.is_empty() || !plan.omitted_variants.is_empty(),
        "Plan enthält keine Quellen"
    );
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
    let limits = PerformanceLimits::for_plan(plan.performance_options)?;
    let mut weights = Vec::with_capacity(plan.inputs.len());
    let mut offsets = Vec::with_capacity(plan.inputs.len());
    let mut total = 0;
    for input in &plan.inputs {
        // Recompute on this host. Stored previews and estimates are informational.
        let bytes = performance::estimate_input_bytes(&input.outputs);
        limits
            .check_input(bytes)
            .with_context(|| format!("RAM-Budget für {}", input.outputs[0].source.display()))?;
        weights.push(bytes);
        offsets.push(total);
        total += input.outputs.len();
    }
    let preview = PerformancePreview::new(limits, &weights, &plan.inputs);
    let work = ExportWork {
        limits: &preview.limits,
        weights: &weights,
        offsets: &offsets,
        inputs: &plan.inputs,
        total,
        cancelled,
        output_digests,
        checkpoints,
        usage: JobUsage::default(),
        archive: std::sync::Mutex::default(),
    };
    let mut outputs = Vec::with_capacity(total);
    let mut original_actions = Vec::new();
    if preview.estimated_parallel_inputs <= 1 {
        for index in 0..work.inputs.len() {
            let group = work.run_input(index, |event| scheduler::call_listener(|| progress(event)));
            outputs.extend(group.outputs);
            if let Some(action) = group.original {
                scheduler::call_listener(|| on_original(&action));
                original_actions.push(action);
            }
        }
    } else {
        for group in work.run_parallel(|event| scheduler::call_listener(|| progress(event)))? {
            outputs.extend(group.outputs);
        }
    }
    let peak_active_inputs = work.usage.peak_active.load(Ordering::Relaxed);
    let peak_reserved_bytes = work.usage.peak_bytes.load(Ordering::Relaxed);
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
        performance: ExecutionPerformance {
            preview,
            peak_active_inputs,
            peak_reserved_bytes,
        },
        original_actions,
        schema_version: 1,
        status,
        outputs,
        omitted_variants: plan.omitted_variants,
        size_totals,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synchronous_callbacks_reject_nested_batches_and_release_the_guard() -> Result<()> {
        let root = tempfile::tempdir()?;
        fs::write(
            root.path().join("Foto.png"),
            include_bytes!("../../../tests/fixtures/avif-astronaut.png"),
        )?;
        let job = serde_json::from_value(serde_json::json!({"schema_version": 1, "inputs": [
            {"source": "Foto.png", "outputs": [{"destination": "Export.png"}]}
        ]}))?;
        let plan = plan_job(job, root.path())?;
        let mut checked = false;
        let report = run_job_with_progress(plan, &AtomicBool::new(false), |event| {
            if event.status == "started" {
                // Empty calls fail promptly even if this guard regresses, keeping the test bounded.
                let job = Job {
                    schema_version: 1,
                    inputs: vec![],
                };
                let error = plan_job(job, root.path()).err().unwrap();
                assert!(error.to_string().contains("Stapel-Callback"));
                let nested =
                    serde_json::from_value(serde_json::json!({"schema_version": 1, "inputs": []}))
                        .unwrap();
                let error = run_job(nested).err().unwrap();
                assert!(error.to_string().contains("Stapel-Callback"));
                checked = true;
            }
        })?;
        assert!(checked);
        assert_eq!(report.status, "completed");
        scheduler::check_entry()
    }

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
                    copy_original: false,
                    copyright: None,
                    skip_if_larger: false,
                    destination: "out/image.png".into(),
                    preset: None,
                    quality: None,
                    max_bytes: None,
                    min_quality: None,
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
