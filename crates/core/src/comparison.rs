use crate::{
    JobReport, Operation, OriginalAction, OutputReport, PerformanceLimits, Report, performance,
    png_image::MAX_BYTES, recipe::SourceReader,
};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs::File,
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
};

/// A verified export can still be inspected when the source was removed after export.
#[derive(Clone)]
pub struct ProofImage {
    path: PathBuf,
    digest: [u8; 32],
    length: usize,
    display: Result<DisplayMemory, &'static str>,
}

#[derive(Debug, serde::Serialize)]
pub struct ProofImageError {
    pub status: &'static str,
    pub message: String,
}

impl ProofImageError {
    fn new(status: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }

    fn io(error: std::io::Error) -> Self {
        if error.kind() == ErrorKind::NotFound {
            Self::new("missing", "Die exportierte Datei fehlt am Zielpfad.")
        } else {
            Self::new(
                "unreadable",
                format!("Die Ausgabedatei lässt sich nicht lesen: {error}"),
            )
        }
    }

    fn changed() -> Self {
        Self::new(
            "changed",
            "Die Datei am Zielpfad wurde seit dem Export geändert.",
        )
    }
}

impl Report {
    pub fn proof_image(&self) -> Option<ProofImage> {
        self.proof_image_with_budget(u64::MAX)
    }

    pub fn proof_image_with_budget(&self, ram_budget: u64) -> Option<ProofImage> {
        let length = self.output_bytes.filter(|_| self.verified)?;
        let (width, height, depth) = self.resize_result.as_ref().map_or(
            (self.plan.width, self.plan.height, self.plan.bit_depth),
            |r| (r.output_width, r.output_height, r.output_bit_depth),
        );
        Some(ProofImage {
            path: self.plan.destination.clone(),
            digest: self.output_digest?,
            length,
            display: DisplayRaster::new(&self.plan.destination, length, width, height, depth)
                .map(|raster| DisplayMemory::new(&[raster], ram_budget)),
        })
    }
}

impl ProofImage {
    fn check(&self, meta: std::fs::Metadata) -> Result<DisplayMemory, ProofImageError> {
        if !meta.is_file() {
            return Err(ProofImageError::new(
                "unreadable",
                "Am Zielpfad liegt keine reguläre Bilddatei.",
            ));
        }
        if meta.len() != self.length as u64 {
            return Err(ProofImageError::changed());
        }
        self.display
            .map_err(|reason| ProofImageError::new("unreadable", reason))
    }

    /// Stat only the files on the requested page. Hash on load before giving bytes to the UI.
    pub fn check_file(&self) -> Result<(), ProofImageError> {
        self.check(self.path.metadata().map_err(ProofImageError::io)?)
            .map(|_| ())
    }

    pub fn display_bytes(&self) -> Result<Vec<u8>, ProofImageError> {
        let file = File::open(&self.path).map_err(ProofImageError::io)?;
        self.check(file.metadata().map_err(ProofImageError::io)?)?
            .check_available()
            .map_err(|error| ProofImageError::new("unreadable", error.to_string()))?;
        let mut bytes = Vec::with_capacity(self.length);
        file.take(self.length as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(ProofImageError::io)?;
        if bytes.len() != self.length || <[u8; 32]>::from(Sha256::digest(&bytes)) != self.digest {
            return Err(ProofImageError::changed());
        }
        crate::proof_display_image(bytes, &crate::extension(&self.path)).map_err(|error| {
            ProofImageError::new("unreadable", format!("Ausgabe anzeigen: {error:#}"))
        })
    }
}

/// A reference to the exact bytes verified during a local export. It is intentionally
/// neither serializable nor constructible from client-supplied paths or hashes.
#[derive(Clone)]
pub struct ComparisonImage {
    path: PathBuf,
    member: Option<String>,
    digest: String,
    length: usize,
    label: &'static str,
    display: DisplayMemory,
}

impl ComparisonImage {
    pub fn read(&self) -> Result<Vec<u8>> {
        self.display.check_available()?;
        let image = SourceReader::default()
            .read_sized(&self.path, self.member.as_deref(), Some(self.length))
            .with_context(|| {
                format!(
                    "{} für den Vergleich ist nicht mehr unverändert lesbar",
                    self.label
                )
            })?;
        ensure!(
            image.sha256 == self.digest,
            "{} wurde seit dem Export geändert",
            self.label
        );
        if crate::psd_image::has_signature(&image.bytes) {
            return crate::proof_display_image(image.bytes, "psd");
        }
        check_container(&image.bytes, true)?;
        Ok(image.bytes)
    }
}

pub(crate) fn check_container(bytes: &[u8], check_animation: bool) -> Result<()> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        if check_animation {
            let mut png = png::Decoder::new(std::io::Cursor::new(bytes));
            png.set_ignore_text_chunk(true);
            png.set_ignore_iccp_chunk(true);
            ensure!(
                png.read_info()?.info().animation_control.is_none(),
                "Der Bildvergleich unterstützt statische PNG-Bilder. Diese Datei ist animiert."
            );
        }
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        if check_animation {
            let info = webp::BitstreamFeatures::new(bytes).context("Ungültiger WebP-Bildkopf")?;
            ensure!(
                !info.has_animation(),
                "Der Bildvergleich unterstützt statische WebP-Bilder. Diese Datei ist animiert."
            );
        }
    } else {
        ensure!(
            bytes.starts_with(&[0xff, 0xd8]),
            "Der Bildvergleich unterstützt statische PNG-, JPEG- und WebP-Bilder."
        );
    }
    Ok(())
}

pub struct ComparisonPair {
    pub before: ComparisonImage,
    pub after: ComparisonImage,
}

pub(crate) struct DisplayRaster {
    pixels_bytes: u64,
    file_bytes: u64,
}

impl DisplayRaster {
    pub(crate) fn new(
        path: &Path,
        length: usize,
        width: u32,
        height: u32,
        depth: u8,
    ) -> Result<Self, &'static str> {
        if length > MAX_BYTES {
            return Err("Die Datei überschreitet die Übertragungsgrenze von 128 MiB je Bild.");
        }
        let pixels = u64::from(width) * u64::from(height);
        let pixels_bytes = pixels
            .checked_mul(if depth > 8 { 8 } else { 4 })
            .ok_or("Bildmaße sind für die Anzeige zu groß.")?;
        if pixels_bytes > MAX_BYTES as u64 && crate::extension(path) != "png" {
            return Err(
                "Der Pixelpuffer dieses Bildformats überschreitet die Anzeigegrenze von 128 MiB.",
            );
        }
        Ok(Self {
            pixels_bytes,
            file_bytes: length as u64,
        })
    }
}

/// Native-resolution browser surfaces and the decoded bitmap coexist while drawing.
/// PNG file bytes also cross IPC and become a Blob. Keep small previews on the existing path.
#[derive(Clone, Copy)]
pub(crate) struct DisplayMemory {
    pub(crate) required: u64,
    budget: u64,
}

impl DisplayMemory {
    pub(crate) fn new(rasters: &[DisplayRaster], budget: u64) -> Self {
        let required = if rasters.iter().any(|r| r.pixels_bytes > MAX_BYTES as u64) {
            Self::surface_bytes(rasters)
        } else {
            0
        };
        Self { required, budget }
    }

    pub(crate) fn surface_bytes(rasters: &[DisplayRaster]) -> u64 {
        rasters.iter().fold(0u64, |total, r| {
            total
                .saturating_add(performance::estimate_read_bytes(r.file_bytes))
                .saturating_add(r.pixels_bytes.saturating_mul(2))
        })
    }

    pub(crate) fn check_available(self) -> Result<()> {
        if self.required > 0 {
            let mut limits = PerformanceLimits::detect()?;
            limits.ram_budget_bytes = limits.ram_budget_bytes.min(self.budget);
            limits.check_input(self.required)?;
        }
        Ok(())
    }
}

impl ComparisonPair {
    fn from_report(report: &Report, ram_budget: u64) -> Result<Self, &'static str> {
        let plan = &report.plan;
        let length = report
            .output_bytes
            .filter(|_| report.verified)
            .ok_or("Für diese Variante wurde keine geprüfte Ausgabe geschrieben.")?;
        let digest = report
            .output_digest
            .ok_or("Für die Ausgabe fehlt die Prüfsumme des Exports.")?;
        let supported = |format| matches!(format, "png" | "jpeg" | "webp");
        let (formats_ok, width, height, depth) = match &report.resize_result {
            Some(result) => (
                (supported(result.input_format) || result.input_format == "psd")
                    && supported(result.output_format),
                result.output_width,
                result.output_height,
                result.output_bit_depth,
            ),
            None if plan.operation == Operation::CopyOriginal => (
                matches!(
                    crate::extension(&plan.destination).as_str(),
                    "png" | "jpg" | "jpeg" | "jpe" | "webp" | "psd"
                ),
                plan.width,
                plan.height,
                plan.bit_depth,
            ),
            None => (
                matches!(
                    plan.operation,
                    Operation::OptimizePngLossless
                        | Operation::OptimizeJpegLossless
                        | Operation::OptimizeWebpLossless
                        | Operation::ReencodeWebpLossy
                        | Operation::ConvertPngToWebpLossless
                        | Operation::ConvertPngToWebpLossy
                        | Operation::EditCopyright
                ),
                plan.width,
                plan.height,
                plan.bit_depth,
            ),
        };
        if !formats_ok {
            return Err(
                "Der Vergleich unterstützt statische PNG-, JPEG- und WebP-Bilder sowie PSD-Gesamtbilder als Quelle.",
            );
        }
        let source = plan
            .archive_member
            .as_deref()
            .map(Path::new)
            .unwrap_or(&plan.source);
        let before = DisplayRaster::new(
            source,
            plan.input_bytes,
            plan.width,
            plan.height,
            plan.bit_depth,
        )?;
        let after = DisplayRaster::new(&plan.destination, length, width, height, depth)?;
        let display = DisplayMemory::new(&[before, after], ram_budget);
        Ok(Self {
            before: ComparisonImage {
                path: plan.source.clone(),
                member: plan.archive_member.clone(),
                digest: plan.source_sha256.clone(),
                length: plan.input_bytes,
                label: "Das Original",
                display,
            },
            after: ComparisonImage {
                path: plan.destination.clone(),
                member: None,
                digest: format!("{:x}", sha2::digest::Output::<sha2::Sha256>::from(digest)),
                length,
                label: "Die Ausgabe",
                display,
            },
        })
    }
}

impl JobReport {
    pub fn comparison_pairs(&self) -> Vec<Result<ComparisonPair, &'static str>> {
        let changed: HashMap<&Path, _> = self
            .original_actions
            .iter()
            .filter(|action| action.status == "applied")
            .map(|action| (action.source.as_path(), action.action))
            .collect();
        self.outputs
            .iter()
            .map(|output| {
                let OutputReport::Success(report) = output else {
                    return Err("Für diese Variante wurde keine geprüfte Ausgabe geschrieben.");
                };
                match changed.get(report.plan.source.as_path()) {
                    Some(OriginalAction::Replace) => Err("Das Original wurde beim Export ersetzt."),
                    Some(OriginalAction::Trash) => {
                        Err("Das Original wurde in den Papierkorb verschoben.")
                    }
                    Some(OriginalAction::Delete) => Err("Das Original wurde beim Export gelöscht."),
                    _ => ComparisonPair::from_report(
                        report,
                        self.performance.preview.limits.ram_budget_bytes,
                    ),
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{plan_job, plan_recipe, run_job_with_output_digests};
    use sha2::{Digest, Sha256};
    use std::{fs, io::Write, sync::atomic::AtomicBool};
    use zip::{ZipWriter, write::SimpleFileOptions};

    fn png(width: u32, height: u32, shade: u8) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, width, height);
        encoder.set_color(png::ColorType::GrayscaleAlpha);
        encoder.set_compression(png::Compression::NoCompression);
        encoder
            .write_header()?
            .write_image_data(&vec![shade; width as usize * height as usize * 2])?;
        Ok(bytes)
    }

    fn archive(path: &Path, image: &[u8]) -> Result<()> {
        let mut zip = ZipWriter::new(fs::File::create(path)?);
        zip.start_file("Album/Bild.png", SimpleFileOptions::default())?;
        zip.write_all(image)?;
        zip.finish()?;
        Ok(())
    }

    #[test]
    fn verifies_original_zip_member_and_written_output_independently() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let source = temp.path().join("Album.zip");
        let output = temp.path().join("Ziel");
        let original = png(3, 5, 177)?;
        archive(&source, &original)?;
        let cancel = AtomicBool::new(false);
        let plan = plan_recipe(
            serde_json::from_str(r#"{"schema_version":1,"outputs":[{}]}"#)?,
            &source,
            &output,
            &cancel,
        )?
        .unwrap();
        let destination = plan.inputs[0].outputs[0].destination.clone();
        let report = run_job_with_output_digests(plan, &cancel, true, |_| {}, |_| {})?;
        let comparison = report
            .comparison_pairs()
            .pop()
            .unwrap()
            .map_err(anyhow::Error::msg)?;
        assert_eq!(comparison.before.read()?, original);
        let written = fs::read(&destination)?;
        assert_eq!(comparison.after.read()?, written);
        let changed = png(3, 5, 122)?;
        assert_eq!(changed.len(), original.len());
        archive(&source, &changed)?;
        assert!(
            comparison
                .before
                .read()
                .unwrap_err()
                .to_string()
                .contains("geändert")
        );
        assert_eq!(comparison.after.read()?, written);
        let mut changed_output = written;
        changed_output[0] ^= 1;
        fs::write(&destination, changed_output)?;
        assert!(
            comparison
                .after
                .read()
                .unwrap_err()
                .to_string()
                .contains("geändert")
        );
        Ok(())
    }

    #[test]
    fn skips_and_applied_original_actions_have_no_comparison() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let folder = temp.path();
        let original = png(2, 3, 20)?;
        for path in ["one.png", "two.png", "already.png"] {
            fs::write(folder.join(path), &original)?;
        }
        let job = serde_json::from_value(serde_json::json!({"schema_version":1,"inputs":[
            {"source":"one.png", "outputs":[{"destination":"already.png"}]},
            {"source":"two.png", "original_action":"delete","outputs":[{"destination":"ok.png"}]}
        ]}))?;
        let report = run_job_with_output_digests(
            plan_job(job, folder)?,
            &AtomicBool::new(false),
            true,
            |_| {},
            |_| {},
        )?;
        let pairs = report.comparison_pairs();
        assert!(
            pairs[0]
                .as_ref()
                .err()
                .unwrap()
                .contains("keine geprüfte Ausgabe")
        );
        assert!(pairs[1].as_ref().err().unwrap().contains("gelöscht"));
        assert!(!folder.join("two.png").exists());
        Ok(())
    }

    #[test]
    fn large_png_display_checks_both_surfaces_and_transfer_limits() -> Result<()> {
        let path = Path::new("photo.png");
        let raster =
            || DisplayRaster::new(path, 50_030_668, 13000, 6500, 8).map_err(anyhow::Error::msg);
        let single = DisplayMemory::new(&[raster()?], u64::MAX);
        let pair = DisplayMemory::new(&[raster()?, raster()?], 128 * 1024 * 1024);
        assert!(single.required >= 2 * 13000 * 6500 * 4);
        assert_eq!(pair.required, single.required * 2);
        assert!(
            pair.check_available()
                .unwrap_err()
                .to_string()
                .contains("RAM-Limit")
        );
        assert!(DisplayRaster::new(path, MAX_BYTES + 1, 1, 1, 8).is_err());
        assert!(DisplayRaster::new(path, 32, u32::MAX, u32::MAX, 16).is_err());
        Ok(())
    }

    #[test]
    fn reads_4000_pixel_png_larger_than_16_mib() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("4000.png");
        let bytes = png(4000, 4000, 75)?;
        assert!(bytes.len() > 16 * 1024 * 1024);
        fs::write(&path, &bytes)?;
        let image = ComparisonImage {
            path,
            member: None,
            length: bytes.len(),
            digest: format!("{:x}", Sha256::digest(&bytes)),
            label: "Die Ausgabe",
            display: DisplayMemory::new(&[], u64::MAX),
        };
        assert_eq!(image.read()?, bytes);
        assert!(DisplayRaster::new(Path::new("Bild.webp"), 100, 65535, 65535, 8).is_err());
        Ok(())
    }
}
