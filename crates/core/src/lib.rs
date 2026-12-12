pub const VERSION: &str = env!("FX_VERSION");

pub mod audio;
mod avif_image;
mod byte_limit;
pub use byte_limit::ByteLimitReport;
mod capabilities;
pub use capabilities::capabilities;
mod comparison;
mod copy_original;
pub mod delivery;
pub use comparison::{ComparisonImage, ComparisonPair, ProofImage};
mod copyright;
mod exif;
mod gif_image;
pub use gif_image::Timing as GifTiming;
mod heic_image;
mod icc;
mod inspection;
pub use inspection::check_image;
mod job;
pub use job::series_crop::{SeriesCrop, SeriesCropSettings};
mod jpeg_image;
mod jxl_image;
mod media;
pub mod metadata;
mod originals;
pub mod performance;
pub use performance::{PerformanceLimits, PerformanceOptions, with_performance};
mod photo;
mod png_image;
mod proof_display;
use proof_display::proof_display_image;
mod psd_image;
mod recipe;
mod resize;
mod tiff_image;
pub mod video;
mod webp_image;
pub use webp_image::{WebpAttempt, WebpSelection, WebpSettings};
mod xmp;

pub use xmp::report::{
    XmpConflictDetail, XmpConflictError, XmpOrientationConflict, XmpValue, XmpValueSource,
};

pub use copyright::{CopyrightAction, CopyrightChange, CopyrightEdit, CopyrightMode};
pub use job::{
    BlockedOutput, DeferredPreview, Input, InputPlan, Job, JobPlan, JobProgress, JobReport,
    OmittedVariant, Output, OutputCheckpoints, OutputReport, PlanningFailures, PreviewImages,
    PreviewMeasurement, PreviewStart, SizeEstimate, SizeTotals, VariantPreview, plan_job,
    plan_job_cancellable, run_job, run_job_with_checkpoints, run_job_with_diagnostics,
    run_job_with_output_digests, run_job_with_progress,
};
pub use originals::{OriginalAction, OriginalReport};
use recipe::Target;
pub use recipe::{
    Recipe, RecipeSourceRow, is_recipe_image, list_recipe_sources, plan_recipe,
    plan_recipe_files_with_diagnostics, plan_recipe_selection_with_diagnostics,
    plan_recipe_with_diagnostics, recipe_source_selection_key,
};
pub use resize::{
    Compression, CropRect, EditOrder, Fit, IccAction, MetadataOutput, MetadataSettings, PhotoEdit,
    Resampling, Resize, ResizeResult, ResizeSettings, Size, XmpConflict,
};

use anyhow::{Context, Result, ensure};
use png_image::MAX_BYTES;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use tempfile::NamedTempFile;

/// The portable Windows package keeps its tools and user data next to the executable.
#[cfg(windows)]
pub fn portable_app_dir() -> std::io::Result<Option<PathBuf>> {
    package_dir("portable.flag")
}

#[cfg(windows)]
fn package_dir(marker_name: &str) -> std::io::Result<Option<PathBuf>> {
    let mut directory = std::env::current_exe()?;
    directory.pop();
    match fs::metadata(directory.join(marker_name)) {
        Ok(marker) if marker.is_file() => Ok(Some(directory)),
        Ok(_) => Err(std::io::Error::new(
            ErrorKind::InvalidData,
            format!("{marker_name} muss im Programmordner eine Datei sein."),
        )),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Keep structured planning and metadata diagnostics identical across local clients.
pub fn error_report(cause: &anyhow::Error) -> serde_json::Value {
    use serde_json::json;
    let mut error =
        json!({"schema_version": 1, "status": "error", "message": format!("{cause:#}")});
    if let Some(failures) = cause.downcast_ref::<PlanningFailures>() {
        if let Some(first) = failures.blocked_outputs.first() {
            error["message"] = json!(first.message);
        }
        error["blocked_outputs"] = json!(failures.blocked_outputs);
    }
    if let Some(conflict) = cause.downcast_ref::<XmpConflictError>() {
        error["destination"] = json!(conflict.destination);
        error["xmp_conflicts"] = json!(conflict.conflicts);
        if let Some(pair) = conflict.orientation {
            error["xmp_orientation_conflict"] = json!(pair);
        }
    }
    error
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Preset {
    Fast,
    FastRgba,
    Adaptive,
    Thorough,
    SmallestPixelExact,
    SmallestPixelExactRgba,
    WebpMaxLossless,
}

impl Preset {
    fn is_png_only(self) -> bool {
        matches!(
            self,
            Self::FastRgba
                | Self::Adaptive
                | Self::SmallestPixelExact
                | Self::SmallestPixelExactRgba
        )
    }

    fn requires_rgba(self) -> bool {
        matches!(self, Self::FastRgba | Self::SmallestPixelExactRgba)
    }

    fn validate_webp(
        self,
        format: Option<&str>,
        quality: Option<u8>,
        limit: Option<u64>,
    ) -> Result<()> {
        ensure!(
            self != Self::WebpMaxLossless
                || (format.is_none_or(|ext| ext == "webp") && quality.is_none() && limit.is_none()),
            "Maximal verlustfrei erfordert WebP ohne verlustbehaftete Qualität oder Dateigrößenlimit"
        );
        Ok(())
    }

    fn validate_output(self, operation: Operation, rgba: bool) -> Result<()> {
        ensure!(
            self != Self::WebpMaxLossless
                || matches!(
                    operation,
                    Operation::OptimizeWebpLossless
                        | Operation::ConvertPngToWebpLossless
                        | Operation::ResizeToWebpLossless
                ),
            "Maximal verlustfrei erfordert eine verlustfreie WebP-Ausgabe"
        );
        ensure!(
            !self.is_png_only()
                || matches!(
                    operation,
                    Operation::OptimizePngLossless | Operation::ResizeToPngLossless
                ),
            "Dieses PNG-Preset erfordert eine PNG-Ausgabe mit Bildoptimierung"
        );
        ensure!(
            !self.requires_rgba() || rgba,
            "RGBA beibehalten erfordert ein PNG mit dem Farbtyp RGBA oder ein berechnetes RGBA-Zielbild"
        );
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Operation {
    CopyOriginal,
    EditCopyright,
    OptimizePngLossless,
    OptimizeJpegLossless,
    OptimizeWebpLossless,
    ReencodeWebpLossy,
    ConvertPngToWebpLossless,
    ConvertPngToWebpLossy,
    ResizeToPngLossless,
    ResizeToTiffLossless,
    ResizeToAvifLossless,
    ResizeToAvifLossy,
    ResizeToHeicLossless,
    ResizeToHeicLossy,
    ResizeToJxlLossless,
    ResizeToGifLossless,
    ResizeToGifLossy,
    ArchiveJpegToJxl,
    RestoreJpegFromJxl,
    ResizeToJpegLossy,
    ResizeToWebpLossless,
    ResizeToWebpLossy,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub schema_version: u32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub skip_if_larger: bool,
    pub operation: Operation,
    pub source: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive_member: Option<String>,
    pub destination: PathBuf,
    pub preset: Preset,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quality: Option<u8>,
    pub source_sha256: String,
    pub input_bytes: usize,
    pub width: u32,
    pub height: u32,
    pub bit_depth: u8,
    pub color_type: String,
    pub destination_exists: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resize: Option<Resize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copyright: Option<PlannedCopyright>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_quality: Option<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannedCopyright {
    pub edit: CopyrightEdit,
    #[serde(flatten)]
    pub change: CopyrightChange,
}

impl Plan {
    fn apply_copyright<'b>(&self, bytes: &'b [u8]) -> Result<std::borrow::Cow<'b, [u8]>> {
        if let Some(notice) = &self.copyright
            && (self.operation != Operation::EditCopyright
                || notice.change.action != CopyrightAction::Unchanged)
        {
            return Ok(copyright::apply(bytes, &notice.change)?.into());
        }
        Ok(bytes.into())
    }

    fn finish_encoded(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(match self.apply_copyright(&bytes)? {
            std::borrow::Cow::Borrowed(_) => bytes,
            std::borrow::Cow::Owned(updated) => updated,
        })
    }
}

pub(crate) enum Candidate {
    Original(&'static str),
    Smaller(Vec<u8>),
    Encoded(Vec<u8>),
}

enum Reference {
    CopyOriginal,
    MetadataOnly,
    ArchiveJpeg,
    RestoredJpeg(Vec<u8>),
    Resize(Box<resize::ResizeSource>),
    Png(png_image::Fingerprint),
    Jpeg(jpeg_image::Fingerprint),
    Webp(webp_image::Image),
}

#[derive(Default, PartialEq, Eq)]
pub(crate) struct Metadata {
    pub icc: Option<Vec<u8>>,
    pub exif: Option<Vec<u8>>,
    pub xmp: Option<Vec<u8>>,
}

impl Metadata {
    fn read_exif(&mut self, tiff: &[u8]) -> Result<()> {
        ensure!(self.exif.is_none(), "Mehrere EXIF-Blöcke");
        self.exif = Some(tiff.to_vec());
        Ok(())
    }
}

pub struct Prepared {
    plan: Plan,
    source: Source,
    reference: Reference,
}

struct Source {
    naming_tags: std::cell::OnceCell<photo::Tags>,
    path: PathBuf,
    archive_member: Option<String>,
    bytes: Vec<u8>,
    sha256: String,
}

impl Prepared {
    pub fn plan(&self) -> &Plan {
        &self.plan
    }
}

fn entry_exists(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

pub fn prepare(source: &Path, destination: &Path, preset: Preset) -> Result<Prepared> {
    prepare_with_quality(source, destination, preset, None)
}

pub fn prepare_with_quality(
    source: &Path,
    destination: &Path,
    preset: Preset,
    quality: Option<u8>,
) -> Result<Prepared> {
    let source = read_source(source)?;
    let (plan, reference) = prepare_original(&source, Target::plain(destination), preset, quality)?;
    Ok(Prepared {
        plan,
        source,
        reference,
    })
}

fn read_source(source: &Path) -> Result<Source> {
    read_source_sized(source, None)
}

fn read_source_sized(source: &Path, expected_len: Option<usize>) -> Result<Source> {
    let source = std::path::absolute(source)?;
    let file =
        File::open(&source).with_context(|| format!("Quelle öffnen: {}", source.display()))?;
    let metadata = file.metadata()?;
    ensure!(metadata.is_file(), "Quelle ist keine reguläre Datei");
    source_from_reader(source, None, file, metadata.len(), expected_len)
}

fn source_from_reader(
    source: PathBuf,
    archive_member: Option<String>,
    reader: impl Read,
    size: u64,
    expected_len: Option<usize>,
) -> Result<Source> {
    ensure!(size <= MAX_BYTES as u64, "Quelldatei überschreitet 128 MiB");
    ensure!(
        expected_len.is_none_or(|n| n as u64 == size),
        "Dateigröße geändert"
    );
    let mut source_bytes = Vec::with_capacity(size as usize);
    reader
        .take(expected_len.unwrap_or(MAX_BYTES) as u64 + 1)
        .read_to_end(&mut source_bytes)?;
    ensure!(
        expected_len.is_none_or(|n| n == source_bytes.len()),
        "Dateigröße geändert"
    );
    ensure!(
        source_bytes.len() <= MAX_BYTES,
        "Quelldatei überschreitet 128 MiB"
    );
    ensure!(
        !avif_image::has_signature(&source_bytes),
        "AVIF ist derzeit als Ausgabeformat verfügbar. AVIF-Eingabe wird noch nicht unterstützt"
    );
    Ok(Source {
        naming_tags: Default::default(),
        sha256: format!("{:x}", Sha256::digest(&source_bytes)),
        path: source,
        archive_member,
        bytes: source_bytes,
    })
}

fn is_original_path(source: &Path, destination: &Path) -> bool {
    if source == destination {
        return true;
    }
    #[cfg(windows)]
    if source
        .as_os_str()
        .eq_ignore_ascii_case(destination.as_os_str())
    {
        return same_file::is_same_file(source, destination).unwrap_or(false);
    }
    false
}

fn check_destination(
    source: &Path,
    destination: &Path,
    allow_replacement: bool,
) -> Result<(PathBuf, bool)> {
    let destination = std::path::absolute(destination)?;
    let exists = entry_exists(&destination)?;
    if allow_replacement && is_original_path(source, &destination) {
        return Ok((source.to_owned(), exists));
    }
    ensure!(
        source != destination
            && !(exists
                && fs::canonicalize(source)? == fs::canonicalize(&destination).unwrap_or_default()),
        "Quelle und Ziel bezeichnen dieselbe Datei"
    );
    ensure!(destination.file_name().is_some(), "Zieldateiname fehlt");
    Ok((destination, exists))
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

fn prepare_original(
    source: &Source,
    target: Target<'_>,
    preset: Preset,
    quality: Option<u8>,
) -> Result<(Plan, Reference)> {
    ensure!(
        target.max_bytes.is_none() && target.min_quality.is_none(),
        "Dateigrößenlimit benötigt eine geplante JPEG- oder WebP-Neukodierung"
    );
    let destination = target.path;
    preset.validate_webp(Some(&extension(destination)), quality, target.max_bytes)?;
    if let Some(settings) = ResizeSettings::for_conversion(&source.bytes, destination, quality) {
        let image = resize::ResizeSource::read(source)?;
        let plan = image.prepare(source, target, preset, quality, settings)?;
        return Ok((plan, Reference::Resize(Box::new(image))));
    }
    let source_bytes = &source.bytes;
    let extension = extension(destination);
    if extension == "jxl" || jxl_image::has_signature(source_bytes) {
        ensure!(
            quality.is_none(),
            "JPEG-XL-Archivierung und Wiederherstellung erfolgen ohne Qualitätswahl"
        );
    }
    ensure!(
        quality.is_none_or(|q| q <= 100),
        "WebP-Qualität muss zwischen 0 und 100 liegen"
    );
    let webp_input = source_bytes.starts_with(b"RIFF") && source_bytes.get(8..12) == Some(b"WEBP");
    let webp_target = extension == "webp";
    ensure!(
        quality.is_none() || webp_target || webp_input,
        "Qualitätswahl erfordert WebP-Ausgabe"
    );
    let (reference, operation, width, height, bit_depth, color_type) = if jxl_image::has_signature(
        source_bytes,
    ) {
        ensure!(
            matches!(extension.as_str(), "jpg" | "jpeg" | "jpe") && quality.is_none(),
            "JPEG-XL-Archive lassen sich als ursprüngliches JPEG ohne Qualitätswahl wiederherstellen"
        );
        let bytes = jxl_image::restore(source_bytes)?;
        let header = jpeg_image::archive_header(&bytes)?;
        (
            Reference::RestoredJpeg(bytes),
            Operation::RestoreJpegFromJxl,
            header.width.try_into()?,
            header.height.try_into()?,
            8,
            format!("{:?}", header.colorspace),
        )
    } else if extension == "jxl" {
        let header = jpeg_image::archive_header(source_bytes)?;
        (
            Reference::ArchiveJpeg,
            Operation::ArchiveJpegToJxl,
            header.width.try_into()?,
            header.height.try_into()?,
            8,
            format!("{:?}", header.colorspace),
        )
    } else if webp_input || webp_target {
        let (image, operation) = if webp_input {
            (
                webp_image::read(source_bytes)?,
                if quality.is_some() {
                    Operation::ReencodeWebpLossy
                } else {
                    Operation::OptimizeWebpLossless
                },
            )
        } else {
            ensure!(
                source_bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
                "WebP-Ausgabe erfordert derzeit eine PNG- oder WebP-Quelle"
            );
            (
                png_image::for_webp(source_bytes)?,
                if quality.is_some() {
                    Operation::ConvertPngToWebpLossy
                } else {
                    Operation::ConvertPngToWebpLossless
                },
            )
        };
        let (width, height) = (image.width, image.height);
        let color = if image.alpha { "Rgba" } else { "Rgb" };
        (
            Reference::Webp(image),
            operation,
            width,
            height,
            8,
            color.to_owned(),
        )
    } else if source_bytes.starts_with(&[0xff, 0xd8]) {
        let image = jpeg_image::inspect(source_bytes)?;
        let (width, height, color) = (image.width, image.height, format!("{:?}", image.colorspace));
        (
            Reference::Jpeg(image),
            Operation::OptimizeJpegLossless,
            width,
            height,
            8,
            color,
        )
    } else {
        if let Some(weight) = performance::large_png_header_weight(source_bytes) {
            performance::check_working_set(weight)?;
        }
        let image = png_image::inspect(source_bytes)?;
        let (width, height, depth, color) = (
            image.width,
            image.height,
            image.bit_depth,
            format!("{:?}", image.color_type),
        );
        (
            Reference::Png(image),
            Operation::OptimizePngLossless,
            width,
            height,
            depth,
            color,
        )
    };
    if let Some(ext) = destination.extension().and_then(|s| s.to_str()) {
        match ext.to_ascii_lowercase().as_str() {
            "jpg" | "jpeg" | "jpe" => ensure!(
                matches!(
                    operation,
                    Operation::OptimizeJpegLossless | Operation::RestoreJpegFromJxl
                ),
                "JPEG-Ziel erfordert eine JPEG-Quelle"
            ),
            "png" => ensure!(
                operation == Operation::OptimizePngLossless,
                "PNG-Ziel erfordert eine PNG-Quelle"
            ),
            _ => (),
        }
    }
    let mut visible = (width, height);
    let mut photo = photo::Values::default();
    if target.needs_dimensions() || target.needs_photo() {
        let tags = if let Some(tags) = source.naming_tags.get() {
            tags
        } else {
            let metadata = match &reference {
                Reference::RestoredJpeg(bytes) => jpeg_image::naming_metadata(bytes)?,
                Reference::Jpeg(_) | Reference::ArchiveJpeg => {
                    jpeg_image::naming_metadata(source_bytes)?
                }
                Reference::Png(_) => png_image::naming_metadata(source_bytes)?,
                Reference::Webp(image) => Metadata {
                    exif: image
                        .metadata
                        .exif
                        .as_deref()
                        .map(|b| b.strip_prefix(b"Exif\0\0").unwrap_or(b).to_vec()),
                    xmp: image.metadata.xmp.clone(),
                    ..Default::default()
                },
                Reference::Resize(_) | Reference::MetadataOnly | Reference::CopyOriginal => {
                    unreachable!()
                }
            };
            let tags = photo::Tags::parse(metadata.exif, metadata.xmp)?;
            source.naming_tags.get_or_init(|| tags)
        };
        let orientation = tags
            .exif
            .as_ref()
            .and_then(|e| e.orientation)
            .or_else(|| tags.xmp.as_ref().and_then(xmp::Source::common_orientation))
            .unwrap_or(1);
        visible = exif::oriented_size(width, height, orientation);
        photo = target.photo_values(source, tags, XmpConflict::Error)?;
    }
    let (destination, destination_exists) = target.resolve(source, visible, visible, &photo)?;
    let copyright = target.plan_copyright(source)?;
    let (reference, operation) = if copyright.is_some()
        && !preset.is_png_only()
        && preset != Preset::WebpMaxLossless
        && matches!(
            operation,
            Operation::OptimizeJpegLossless
                | Operation::OptimizePngLossless
                | Operation::OptimizeWebpLossless
        ) {
        (Reference::MetadataOnly, Operation::EditCopyright)
    } else {
        (reference, operation)
    };
    preset.validate_output(
        operation,
        matches!(&reference, Reference::Png(p) if p.color_type == png::ColorType::Rgba),
    )?;
    let plan = Plan {
        skip_if_larger: target.skip_if_larger,
        max_bytes: None,
        min_quality: None,
        schema_version: 1,
        operation,
        source: source.path.clone(),
        archive_member: source.archive_member.clone(),
        destination,
        preset,
        quality,
        source_sha256: source.sha256.clone(),
        input_bytes: source_bytes.len(),
        width,
        height,
        bit_depth,
        color_type,
        destination_exists,
        resize: None,
        copyright,
    };
    Ok((plan, reference))
}

pub fn reopen(plan: Plan) -> Result<Prepared> {
    ensure!(plan.schema_version == 1, "Unbekannte Planversion");
    ensure!(
        plan.source.is_absolute() && plan.destination.is_absolute(),
        "Plan benötigt absolute Pfade"
    );
    let source =
        recipe::SourceReader::default().read(&plan.source, plan.archive_member.as_deref())?;
    let (actual, reference) = if plan.operation == Operation::CopyOriginal {
        (
            copy_original::prepare(&source, Target::from_plan(&plan))?,
            Reference::CopyOriginal,
        )
    } else if let Some(resize) = &plan.resize {
        let image = resize::ResizeSource::read(&source)?;
        let actual = image.prepare_with_crop(
            &source,
            Target::from_plan(&plan),
            plan.preset,
            plan.quality,
            resize.settings,
            resize.series_crop,
        )?;
        (actual, Reference::Resize(Box::new(image)))
    } else {
        prepare_original(&source, Target::from_plan(&plan), plan.preset, plan.quality)?
    };
    verify_plan(&plan, &actual)?;
    Ok(Prepared {
        plan: actual,
        source,
        reference,
    })
}

fn verify_plan(expected: &Plan, actual: &Plan) -> Result<()> {
    // A newly occupied destination must use the normal skip policy. A formerly
    // occupied destination becoming free changes the planned action and needs a new plan.
    ensure!(
        !expected.destination_exists || actual.destination_exists,
        "Ziel wurde entfernt. Auftrag neu planen"
    );
    let mut checked = actual.clone();
    checked.destination_exists = expected.destination_exists;
    // Earlier version-1 plans contain the resolution count only. Recompute their
    // details from the checked source; if supplied in a plan, details must match.
    if let (Some(old), Some(new)) = (&expected.resize, &mut checked.resize) {
        if old.xmp_conflicts.is_none() {
            new.xmp_conflicts = None;
        }
        if old.xmp_orientation_conflict.is_none() {
            new.xmp_orientation_conflict = None;
        }
    }
    ensure!(
        &checked == expected,
        "Quelle oder Plandaten geändert. Auftrag neu planen"
    );
    Ok(())
}

#[derive(Serialize)]
pub struct SizeChange {
    pub delta_bytes: i128,
    pub delta_percent: Option<f64>,
}

impl SizeChange {
    fn between(input_bytes: u64, output_bytes: u64) -> Self {
        let delta_bytes = i128::from(output_bytes) - i128::from(input_bytes);
        Self {
            delta_bytes,
            delta_percent: (input_bytes != 0)
                .then(|| delta_bytes as f64 * 100.0 / input_bytes as f64),
        }
    }
}

#[derive(Serialize)]
pub struct PngOutput {
    pub color_type: String,
    pub bit_depth: u8,
}

impl PngOutput {
    fn from_verified(preset: Preset, bytes: &[u8]) -> Result<Option<Self>> {
        if !preset.is_png_only() {
            return Ok(None);
        }
        let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        let header = decoder.read_header_info()?;
        ensure!(
            !preset.requires_rgba() || header.color_type == png::ColorType::Rgba,
            "Farbtyp der fertigen PNG-Ausgabe entspricht nicht der RGBA-Vorgabe"
        );
        Ok(Some(Self {
            color_type: format!("{:?}", header.color_type),
            bit_depth: header.bit_depth as u8,
        }))
    }
}

#[derive(Serialize)]
pub struct Report {
    #[serde(skip)]
    output_digest: Option<[u8; 32]>,
    pub schema_version: u32,
    pub plan: Plan,
    pub status: &'static str,
    pub reason: &'static str,
    pub output_bytes: Option<usize>,
    pub saved_bytes: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size_change: Option<SizeChange>,
    pub verified: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub jpeg_scan_mode: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub png_output: Option<PngOutput>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resize_result: Option<resize::ResizeResult>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compression: Option<resize::Compression>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub byte_limit: Option<ByteLimitReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub webp_selection: Option<WebpSelection>,
}

fn skipped(plan: Plan) -> Report {
    Report {
        output_digest: None,
        schema_version: 1,
        plan,
        status: "skipped",
        reason: "destination_exists",
        output_bytes: None,
        saved_bytes: None,
        size_change: None,
        verified: false,
        output_sha256: None,
        jpeg_scan_mode: None,
        png_output: None,
        resize_result: None,
        compression: None,
        byte_limit: None,
        webp_selection: None,
    }
}

pub fn run(job: Prepared) -> Result<Report> {
    run_cancellable(job, &AtomicBool::new(false))?.context("Bildexport abgebrochen")
}

/// A cancelled comparison returns no report and publishes no file.
pub fn run_cancellable(job: Prepared, cancelled: &AtomicBool) -> Result<Option<Report>> {
    let Prepared {
        plan,
        source,
        reference,
    } = job;
    match run_original(&source, plan, reference, Publication::Normal, cancelled) {
        Err(err) if err.is::<media::Cancelled>() => Ok(None),
        result => result.map(Some),
    }
}

enum Publication<'a> {
    Normal,
    WithDigest(Option<&'a dyn OutputCheckpoints>),
    Replacement(&'a mut NamedTempFile),
    Delivery(&'a mut NamedTempFile),
    Preview {
        replacing: bool,
        image: Option<&'a mut Vec<u8>>,
    },
}

impl Publication<'_> {
    fn replaces_original(&self) -> bool {
        matches!(
            self,
            Self::Replacement(_)
                | Self::Preview {
                    replacing: true,
                    ..
                }
        )
    }

    fn should_skip(&self, plan: &Plan) -> Result<bool> {
        Ok(!matches!(self, Self::Delivery(_))
            && !self.replaces_original()
            && (plan.destination_exists || entry_exists(&plan.destination)?))
    }

    fn output_digest(&self, bytes: &[u8]) -> Option<[u8; 32]> {
        matches!(
            self,
            Self::WithDigest(_) | Self::Replacement(_) | Self::Delivery(_)
        )
        .then(|| Sha256::digest(bytes).into())
    }
}

fn run_original(
    source: &Source,
    plan: Plan,
    reference: Reference,
    mut publication: Publication,
    cancelled: &AtomicBool,
) -> Result<Report> {
    if publication.should_skip(&plan)? {
        return Ok(skipped(plan));
    }
    let source_bytes = &source.bytes;
    let mut webp_selection = None;
    let candidate = match reference {
        Reference::CopyOriginal => Candidate::Original("sha256_verified"),
        Reference::MetadataOnly => Candidate::Original("copyright_verified"),
        Reference::ArchiveJpeg => {
            Candidate::Encoded(jxl_image::archive(source_bytes, plan.preset)?)
        }
        Reference::RestoredJpeg(bytes) => Candidate::Encoded(bytes),
        Reference::Resize(image) => return image.run(source, plan, publication, cancelled),
        Reference::Png(image) => png_image::optimize(source_bytes, &image, plan.preset)?,
        Reference::Jpeg(image) => jpeg_image::optimize(source_bytes, &image, plan.preset)?,
        Reference::Webp(image) if plan.preset == Preset::WebpMaxLossless => {
            let (candidate, selection) =
                webp_image::select(&image, &plan, source_bytes, cancelled)?;
            webp_selection = Some(selection);
            candidate
        }
        Reference::Webp(image) => webp_image::encode(
            &image,
            plan.preset,
            plan.quality,
            matches!(
                plan.operation,
                Operation::OptimizeWebpLossless | Operation::ReencodeWebpLossy
            )
            .then_some(plan.input_bytes),
        )?,
    };
    let (bytes, status, reason) = match &candidate {
        Candidate::Smaller(bytes) => (bytes, "optimized", "smaller_verified"),
        Candidate::Original(_)
            if (plan.preset.is_png_only() || webp_selection.is_some())
                && plan
                    .copyright
                    .as_ref()
                    .is_some_and(|notice| notice.change.action != CopyrightAction::Unchanged) =>
        {
            (source_bytes, "metadata_processed", "copyright_verified")
        }
        Candidate::Original(reason) => (
            source_bytes,
            if plan.operation == Operation::EditCopyright {
                "metadata_processed"
            } else {
                "original_copied"
            },
            *reason,
        ),
        Candidate::Encoded(bytes) => (
            bytes,
            if plan.operation == Operation::ReencodeWebpLossy {
                "reencoded"
            } else {
                "converted"
            },
            match plan.operation {
                Operation::ArchiveJpegToJxl => "jpeg_reconstruction_verified",
                Operation::RestoreJpegFromJxl => "jpeg_reconstructed",
                _ if plan.quality.is_some() => "lossy_verified",
                _ => "lossless_verified",
            },
        ),
    };
    let jpeg_scan_mode = if plan.operation == Operation::OptimizeJpegLossless {
        Some(if turbojpeg::read_header(bytes)?.is_progressive {
            "progressive"
        } else {
            "sequential"
        })
    } else {
        None
    };
    let bytes = if webp_selection
        .as_ref()
        .is_some_and(|s| s.selected.is_some())
    {
        // Both candidate sizes already include the requested copyright.
        std::borrow::Cow::Borrowed(bytes.as_slice())
    } else {
        plan.apply_copyright(bytes)?
    };
    let png_output = PngOutput::from_verified(plan.preset, &bytes)?;
    if let Some(mut report) = publish_or_skip(&plan, &bytes, &mut publication)? {
        report.webp_selection = webp_selection;
        return Ok(report);
    }
    Ok(Report {
        output_digest: publication.output_digest(&bytes),
        output_sha256: (plan.operation == Operation::CopyOriginal)
            .then(|| plan.source_sha256.clone()),
        schema_version: 1,
        status,
        reason,
        output_bytes: Some(bytes.len()),
        saved_bytes: if plan.copyright.is_some() || matches!(candidate, Candidate::Encoded(_)) {
            None
        } else {
            Some(plan.input_bytes - bytes.len())
        },
        verified: true,
        size_change: Some(SizeChange::between(
            plan.input_bytes as u64,
            bytes.len() as u64,
        )),
        jpeg_scan_mode,
        png_output,
        resize_result: None,
        compression: None,
        byte_limit: None,
        webp_selection,
        plan,
    })
}

fn publish_or_skip(
    plan: &Plan,
    bytes: &[u8],
    publication: &mut Publication,
) -> Result<Option<Report>> {
    if plan.skip_if_larger && bytes.len() > plan.input_bytes {
        return Ok(Some(Report {
            reason: "larger_than_original",
            output_bytes: Some(bytes.len()),
            ..skipped(plan.clone())
        }));
    }
    if let Publication::Preview { image, .. } = publication {
        if let Some(image) = image {
            ensure!(
                bytes.len() <= MAX_BYTES,
                "Die Ausgabedatei überschreitet die Vergleichsgrenze von 128 MiB."
            );
            image.extend_from_slice(bytes);
        }
        return Ok(None);
    }
    let destination = &plan.destination;
    if let Publication::Replacement(file) | Publication::Delivery(file) = publication {
        write_candidate(file, bytes, plan)?;
        return Ok(None);
    }
    let parent = destination.parent().context("Zielordner fehlt")?;
    fs::create_dir_all(parent)?;
    let mut temp = NamedTempFile::new_in(parent)?;
    write_candidate(&mut temp, bytes, plan)?;
    if let Publication::WithDigest(Some(checkpoints)) = publication {
        // Save the verified digest before the atomic rename. After a crash only
        // an existing, matching file can be reused. A missing file is retried.
        checkpoints.prepared(plan, Sha256::digest(bytes).into())?;
    }
    match temp.persist_noclobber(destination) {
        Ok(_) => Ok(None),
        Err(e) if e.error.kind() == ErrorKind::AlreadyExists => Ok(Some(skipped(plan.clone()))),
        Err(e) => Err(e.into()),
    }
}

fn write_candidate(file: &mut NamedTempFile, bytes: &[u8], plan: &Plan) -> Result<()> {
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    if plan.operation == Operation::CopyOriginal {
        let actual = originals::file_digest(&file.reopen()?)?;
        ensure!(
            format!("{actual:x}") == plan.source_sha256,
            "SHA-256 der geschriebenen Originalkopie weicht von der Quelle ab"
        );
    }
    Ok(())
}
