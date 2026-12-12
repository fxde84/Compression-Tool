use super::{Reservation, encode_planned_output, scheduler};
use crate::{
    ByteLimitReport, Operation, OriginalAction, PerformanceLimits, PerformanceOptions, Plan,
    Publication, Report,
    comparison::{self, DisplayMemory, DisplayRaster},
    extension, performance,
    png_image::MAX_BYTES,
    recipe::SourceReader,
    resize::ResizeSource,
};
use anyhow::{Context, Result, ensure};
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

/// Displayable source and verified candidate (a lossless PNG for either PSD side).
/// Neither depends on a file written to the export directory.
pub struct PreviewImages {
    pub before: Vec<u8>,
    pub after: Vec<u8>,
    /// Actual candidate file length before preparing it for the WebView.
    pub output_bytes: usize,
    /// Check again at handoff if large native-resolution browser surfaces are required.
    pub display_ram_bytes: u64,
    pub byte_limit: Option<ByteLimitReport>,
    pub webp_selection: Option<crate::WebpSelection>,
}

pub enum VariantPreview {
    Ready(PreviewImages),
    Skipped {
        reason: String,
        byte_limit: Option<ByteLimitReport>,
    },
}

/// Start a source-first trial, or use the sequential trial if simultaneous drawing
/// and encoding would exceed the available memory.
pub enum PreviewStart {
    Complete(VariantPreview),
    Source(Box<DeferredPreview>),
}

pub enum PreviewMeasurement {
    Ready {
        output_bytes: usize,
        after: Option<Vec<u8>>,
        webp_selection: Option<crate::WebpSelection>,
        byte_limit: Option<ByteLimitReport>,
    },
    Skipped {
        reason: String,
        byte_limit: Option<ByteLimitReport>,
    },
}

pub struct DeferredPreview {
    source: crate::Source,
    plan: Plan,
    replacing: bool,
    pub options: PerformanceOptions,
    pub same_pixels: bool,
    pub display_ram_bytes: u64,
    reserved: u64,
}

impl DeferredPreview {
    pub fn bytes(&self) -> &[u8] {
        &self.source.bytes
    }
    pub fn into_bytes(self) -> Vec<u8> {
        self.source.bytes
    }

    /// The encoder works from the very same SHA-verified source as the visible original.
    pub fn measure(
        self,
        cached: Option<usize>,
        cancelled: &AtomicBool,
    ) -> Result<PreviewMeasurement> {
        scheduler::check_entry()?;
        ensure!(
            !cancelled.load(Ordering::Acquire),
            "Bildvorschau abgebrochen."
        );
        let occupied = || PreviewMeasurement::Skipped {
            reason: skipped_message(&crate::skipped(self.plan.clone())),
            byte_limit: None,
        };
        if !self.replacing && crate::entry_exists(&self.plan.destination)? {
            return Ok(occupied());
        }
        if self.same_pixels
            && let Some(size) = cached
        {
            return Ok(PreviewMeasurement::Ready {
                output_bytes: size,
                after: None,
                webp_selection: None,
                byte_limit: None,
            });
        }
        let limits = PerformanceLimits::for_plan(self.options)?;
        limits.check_input(self.reserved)?;
        let _slot = Reservation::acquire(&limits, self.reserved, cancelled, None)
            .context("Bildvorschau abgebrochen.")?;
        let resize = self
            .plan
            .resize
            .as_ref()
            .map(|_| ResizeSource::read(&self.source))
            .transpose()?;
        let mut after = (!self.same_pixels).then(Vec::new);
        let report = encode_planned_output(
            &self.source,
            resize.as_ref(),
            &self.plan,
            Publication::Preview {
                replacing: self.replacing,
                image: after.as_mut(),
            },
            cancelled,
        )?;
        if !report.verified {
            return Ok(PreviewMeasurement::Skipped {
                reason: skipped_message(&report),
                byte_limit: report.byte_limit,
            });
        }
        if !self.replacing && crate::entry_exists(&self.plan.destination)? {
            return Ok(occupied());
        }
        let output_bytes = report
            .output_bytes
            .context("Größe der gemessenen Ausgabe fehlt")?;
        ensure!(
            after.as_ref().is_none_or(|v| v.len() == output_bytes),
            "Ausgabegröße der Bildvorschau ist inkonsistent."
        );
        Ok(PreviewMeasurement::Ready {
            output_bytes,
            after,
            byte_limit: report.byte_limit,
            webp_selection: report.webp_selection,
        })
    }
}

impl Plan {
    /// Opening a large image only needs a read slot. If a previous encoder is still
    /// finishing, the next original can appear as soon as the shared budget allows it.
    pub fn start_visual_preview(
        &self,
        action: OriginalAction,
        options: PerformanceOptions,
        cached_size: bool,
        cancelled: &AtomicBool,
    ) -> Result<Option<PreviewStart>> {
        let path = self
            .archive_member
            .as_deref()
            .map(Path::new)
            .unwrap_or(&self.source);
        if u64::from(self.width) * u64::from(self.height) < 8_000_000
            || !matches!(
                extension(path).as_str(),
                "png" | "jpg" | "jpeg" | "jpe" | "webp"
            )
            || self.operation == Operation::CopyOriginal
        {
            return Ok(None);
        }
        scheduler::check_entry()?;
        let limits = PerformanceLimits::for_plan(options)?;
        let same_pixels = self.operation == Operation::OptimizePngLossless
            && self.resize.is_none()
            && self
                .copyright
                .as_ref()
                .is_none_or(|notice| notice.change.action == crate::CopyrightAction::Unchanged);
        let display_ram_bytes = DisplayMemory::surface_bytes(&self.visual_rasters()?);
        let plans = std::slice::from_ref(self);
        let encode_bytes = performance::estimate_input_bytes(plans);
        let reserved = encode_bytes.saturating_add(display_ram_bytes);
        let admission = if same_pixels && cached_size {
            display_ram_bytes
        } else {
            reserved
        };
        if admission > limits.ram_budget_bytes {
            return Ok(None);
        }
        let _slot = Reservation::acquire(&limits, display_ram_bytes, cancelled, None)
            .context("Bildvorschau abgebrochen.")?;
        let source = self.read_preview_source()?;
        comparison::check_container(&source.bytes, true)?;
        ensure!(
            performance::estimate_execution_bytes(&source.bytes, plans)? <= encode_bytes,
            "RAM-Schätzung passt nicht zur Quelle. Auftrag neu planen."
        );
        ensure!(
            !source.bytes.starts_with(b"\x89PNG\r\n\x1a\n")
                || source.bytes.get(24) != Some(&16)
                || self.bit_depth > 8,
            "PNG-Bittiefe stimmt nicht mit dem Bildkopf überein. Auftrag neu planen"
        );
        let replacing = action == OriginalAction::Replace && self.source == self.destination;
        let (_, exists) = crate::check_destination(&self.source, &self.destination, replacing)?;
        ensure!(
            !self.destination_exists || exists,
            "Ziel wurde entfernt. Auftrag neu planen"
        );
        if exists && !replacing {
            return Ok(Some(PreviewStart::Complete(VariantPreview::Skipped {
                reason: skipped_message(&crate::skipped(self.clone())),
                byte_limit: None,
            })));
        }
        Ok(Some(PreviewStart::Source(Box::new(DeferredPreview {
            source,
            plan: self.clone(),
            replacing,
            options,
            same_pixels,
            display_ram_bytes,
            reserved,
        }))))
    }

    fn read_preview_source(&self) -> Result<crate::Source> {
        let source = SourceReader::default().read_sized(
            &self.source,
            self.archive_member.as_deref(),
            Some(self.input_bytes),
        )?;
        ensure!(
            source.sha256 == self.source_sha256,
            "Quelle geändert. Auftrag neu planen."
        );
        Ok(source)
    }

    fn visual_rasters(&self) -> Result<[DisplayRaster; 2]> {
        let source = self
            .archive_member
            .as_deref()
            .map(Path::new)
            .unwrap_or(&self.source);
        let supported = |p: &Path| {
            matches!(
                extension(p).as_str(),
                "png" | "jpg" | "jpeg" | "jpe" | "webp"
            )
        };
        ensure!(
            (supported(source) || extension(source) == "psd")
                && (supported(&self.destination)
                    || self.operation == Operation::CopyOriginal
                        && extension(&self.destination) == "psd"),
            "Der Bildvergleich unterstützt statische PNG-, JPEG- und WebP-Bilder sowie PSD-Gesamtbilder als Quelle."
        );
        let (w, h) = self.resize.as_ref().map_or((self.width, self.height), |r| {
            (r.output_width, r.output_height)
        });
        let output_depth = match self.operation {
            Operation::ResizeToJpegLossy
            | Operation::ResizeToWebpLossless
            | Operation::ResizeToWebpLossy => 8,
            _ => self.bit_depth,
        };
        let before = DisplayRaster::new(
            source,
            self.input_bytes,
            self.width,
            self.height,
            self.bit_depth,
        )
        .map_err(anyhow::Error::msg)?;
        // A metadata edit may enlarge the container even for lossless PNG.
        let unchanged_metadata = self
            .copyright
            .as_ref()
            .is_none_or(|notice| notice.change.action == crate::CopyrightAction::Unchanged);
        let max_length = if self.operation == Operation::CopyOriginal
            || self.operation == Operation::OptimizePngLossless && unchanged_metadata
        {
            self.input_bytes
        } else {
            MAX_BYTES
        };
        let after = DisplayRaster::new(&self.destination, max_length, w, h, output_depth)
            .map_err(anyhow::Error::msg)?;
        Ok([before, after])
    }

    fn visual_display_memory(&self, budget: u64) -> Result<DisplayMemory> {
        Ok(DisplayMemory::new(&self.visual_rasters()?, budget))
    }

    pub fn check_visual_preview(&self) -> Result<()> {
        self.visual_display_memory(u64::MAX)?.check_available()
    }

    /// Use the same RAM snapshot for all rows in the plan.
    pub fn check_visual_preview_for_limits(&self, limits: &PerformanceLimits) -> Result<()> {
        limits.check_input(
            self.visual_display_memory(limits.ram_budget_bytes)?
                .required,
        )
    }

    /// Run the same verified encoder and skip rules as export, without publishing any
    /// file, creating output directories, or applying original actions.
    pub fn preview_images(
        &self,
        action: OriginalAction,
        options: PerformanceOptions,
        cancelled: &AtomicBool,
    ) -> Result<VariantPreview> {
        scheduler::check_entry()?;
        let limits = PerformanceLimits::for_plan(options)?;
        let display = self.visual_display_memory(limits.ram_budget_bytes)?;
        let plans = std::slice::from_ref(self);
        // A byte-identical archive copy normally needs no pixel buffer; displaying its
        // PSD composite does, so apply the raster budget to this preview.
        let psd_copy =
            self.operation == Operation::CopyOriginal && extension(&self.destination) == "psd";
        let reserved = if psd_copy {
            performance::source_weight(self.input_bytes as u64, self.width, self.height)
        } else {
            performance::estimate_input_bytes(plans)
        }
        .max(display.required);
        limits.check_input(reserved)?;
        let _slot = Reservation::acquire(&limits, reserved, cancelled, None)
            .context("Bildvorschau abgebrochen.")?;
        let source = self.read_preview_source()?;
        ensure!(
            performance::estimate_execution_bytes(&source.bytes, plans)? <= reserved,
            "RAM-Schätzung passt nicht zur Quelle. Auftrag neu planen."
        );
        let psd = crate::psd_image::has_signature(&source.bytes);
        if !psd {
            comparison::check_container(&source.bytes, self.operation == Operation::CopyOriginal)?;
        }
        let resize = self
            .resize
            .as_ref()
            .map(|_| ResizeSource::read(&source))
            .transpose()?;
        let mut after = Vec::new();
        let report = encode_planned_output(
            &source,
            resize.as_ref(),
            self,
            Publication::Preview {
                replacing: action == OriginalAction::Replace && self.source == self.destination,
                image: Some(&mut after),
            },
            cancelled,
        )?;
        ensure!(
            !cancelled.load(Ordering::Acquire),
            "Bildvorschau abgebrochen."
        );
        if !report.verified {
            return Ok(VariantPreview::Skipped {
                reason: skipped_message(&report),
                byte_limit: report.byte_limit,
            });
        }
        ensure!(
            report.output_bytes == Some(after.len()),
            "Ausgabegröße der Bildvorschau ist inkonsistent."
        );
        let output_bytes = after.len();
        let before = if psd_copy {
            // The candidate has been verified byte-identical, so decode its pixels once.
            drop(after);
            let display = crate::proof_display_image(source.bytes, "psd")?;
            after = display.clone();
            display
        } else if psd {
            resize
                .context("PSD-Gesamtbild für Vergleich fehlt")?
                .psd_preview_png()?
        } else {
            source.bytes
        };
        Ok(VariantPreview::Ready(PreviewImages {
            before,
            after,
            output_bytes,
            display_ram_bytes: display.required,
            byte_limit: report.byte_limit,
            webp_selection: report.webp_selection,
        }))
    }
}

fn skipped_message(report: &Report) -> String {
    if let Some(limit) = &report.byte_limit
        && report.reason == "byte_limit_unmet"
    {
        return format!(
            "Das Dateigrößenlimit von {} Byte ist nicht erreichbar. Kleinste getestete Ausgabe: {} Byte bei Qualität {}.",
            limit.max_bytes, limit.smallest_bytes, limit.smallest_quality
        );
    }
    match (report.reason, report.output_bytes) {
        ("destination_exists", _) => {
            "Der Export würde die Variante überspringen, weil die Zieldatei bereits vorhanden ist."
                .into()
        }
        ("larger_than_original", Some(size)) => format!(
            "Die Variante ist mit {size} Byte größer als das Original ({} Byte). Laut Rezept wird sie übersprungen.",
            report.plan.input_bytes
        ),
        _ => format!(
            "Die Variante wird beim Export übersprungen ({}).",
            report.reason
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{plan_job, run_job};
    use serde_json::json;
    use std::fs;

    const IMAGE: &[u8] = include_bytes!("../../../../tests/fixtures/avif-astronaut.png");

    #[test]
    fn deferred_size_and_render_match_the_real_trial_and_check_new_destinations() -> Result<()> {
        let root = tempfile::tempdir()?;
        fs::write(root.path().join("Quelle.png"), IMAGE)?;
        let job = serde_json::from_value(json!({"schema_version":1,"inputs":[
            {"source":"Quelle.png","outputs":[{"destination":"Groß.png"},
              {"destination":"Vergleich.webp","preset":"webp_max_lossless"},
              {"destination":"Klein.jpg","quality":82,"resize":{"size":{"mode":"width","width":24}}}]}
        ]}))?;
        let job = plan_job(job, root.path())?;
        let cancelled = AtomicBool::new(false);
        for plan in &job.inputs[0].outputs {
            let native = plan.operation == Operation::OptimizePngLossless;
            let make_trial = || -> Result<DeferredPreview> {
                Ok(DeferredPreview {
                    source: plan.read_preview_source()?,
                    plan: plan.clone(),
                    replacing: false,
                    options: job.performance_options,
                    same_pixels: native,
                    display_ram_bytes: 0,
                    reserved: performance::estimate_input_bytes(std::slice::from_ref(plan)),
                })
            };
            let VariantPreview::Ready(sequential) =
                plan.preview_images(OriginalAction::Keep, job.performance_options, &cancelled)?
            else {
                anyhow::bail!("Variante fehlt")
            };
            // A different transform always computes its own verified bytes, even with a cached number.
            let cached = (!native).then_some(1);
            let PreviewMeasurement::Ready {
                output_bytes,
                after,
                webp_selection,
                ..
            } = make_trial()?.measure(cached, &cancelled)?
            else {
                anyhow::bail!("Vorgezogene Vorschau fehlt")
            };
            assert_eq!(output_bytes, sequential.output_bytes);
            assert_eq!(webp_selection, sequential.webp_selection);
            assert_eq!(
                webp_selection.is_some(),
                plan.preset == crate::Preset::WebpMaxLossless
            );
            if native {
                assert!(after.is_none());
            } else {
                assert_eq!(after.as_deref(), Some(sequential.after.as_slice()));
            }
            let pending = make_trial()?;
            fs::write(&plan.destination, b"belegt")?;
            assert!(matches!(
                pending.measure(Some(output_bytes), &cancelled)?,
                PreviewMeasurement::Skipped { .. }
            ));
        }
        Ok(())
    }

    #[test]
    fn previews_only_selected_output_and_matches_final_containers() -> Result<()> {
        let root = tempfile::tempdir()?;
        let source = root.path().join("Foto.png");
        fs::write(&source, IMAGE)?;
        let job = serde_json::from_value(json!({"schema_version":1,"inputs":[
            {"source":"Foto.png","original_action":"replace","outputs":[
                {"destination":"Foto.png"},
                {"destination":"Ziel/Master.png", "copy_original":true},
                {"destination":"Ziel/Bild.jpg", "max_bytes":100000, "quality":80,
                 "resize":{"size":{"mode":"width","width":41}}},
                {"destination":"Ziel/Bild.webp", "quality":75},
                {"destination":"Ziel/Klein.webp", "preset":"webp_max_lossless",
                 "resize":{"size":{"mode":"width","width":32}}},
                {"destination":"Ziel/Klein.png", "resize":{"size":{"mode":"width","width":32}}}
            ]}
        ]}))?;
        let plan = plan_job(job, root.path())?;
        let input = &plan.inputs[0];
        let cancelled = AtomicBool::new(false);
        let mut candidates = Vec::new();
        for variant in input.outputs.iter().rev() {
            let VariantPreview::Ready(images) = variant.preview_images(
                input.original_action,
                plan.performance_options,
                &cancelled,
            )?
            else {
                anyhow::bail!("Unerwartet übersprungene Variante");
            };
            assert_eq!(images.before, IMAGE);
            assert_eq!(images.byte_limit.is_some(), variant.max_bytes.is_some());
            if variant.operation == Operation::CopyOriginal {
                assert_eq!(images.after, IMAGE);
            }
            candidates.push((variant.destination.clone(), images.after));
        }
        assert_eq!(fs::read(&source)?, IMAGE);
        assert!(!root.path().join("Ziel").exists());
        let estimate = plan.estimate_size(&cancelled)?;
        let report = run_job(plan)?;
        assert_eq!(report.status, "completed");
        assert_eq!(
            estimate.totals.output_bytes,
            report.size_totals.output_bytes
        );
        for (destination, bytes) in candidates {
            assert_eq!(fs::read(destination)?, bytes);
        }
        Ok(())
    }

    #[test]
    fn skipped_changed_and_cancelled_trials_leave_every_file_untouched() -> Result<()> {
        let root = tempfile::tempdir()?;
        let source = root.path().join("Foto.png");
        fs::write(&source, IMAGE)?;
        let occupied = root.path().join("Ziel.webp");
        fs::write(&occupied, b"vorhanden")?;
        let job = serde_json::from_value(json!({"schema_version":1,"inputs":[
            {"source":"Foto.png","original_action":"delete","outputs":[
                {"destination":"Ziel.webp","quality":70},
                {"destination":"Klein.jpg","quality":70,"min_quality":70,"max_bytes":1},
                {"destination":"Kopie.png","copy_original":true}
            ]}
        ]}))?;
        let plan = plan_job(job, root.path())?;
        let input = &plan.inputs[0];
        let preview = |index: usize| {
            input.outputs[index].preview_images(
                input.original_action,
                plan.performance_options,
                &AtomicBool::new(false),
            )
        };
        let VariantPreview::Skipped { reason, .. } = preview(0)? else {
            anyhow::bail!("Ziel ist belegt");
        };
        assert!(reason.contains("vorhanden"));
        let VariantPreview::Skipped {
            byte_limit: Some(limit),
            reason,
        } = preview(1)?
        else {
            anyhow::bail!("Limit ist unerreichbar");
        };
        assert!(limit.smallest_bytes > 1 && reason.contains(&limit.smallest_bytes.to_string()));
        assert!(
            input.outputs[2]
                .preview_images(
                    input.original_action,
                    plan.performance_options,
                    &AtomicBool::new(true)
                )
                .is_err()
        );
        assert!(
            input.outputs[2]
                .preview_images(
                    input.original_action,
                    PerformanceOptions {
                        ram_mib: Some(1),
                        threads: None
                    },
                    &AtomicBool::new(false)
                )
                .is_err()
        );
        assert_eq!(fs::read(&source)?, IMAGE);
        assert_eq!(fs::read(&occupied)?, b"vorhanden");
        let mut changed = IMAGE.to_vec();
        changed[0] ^= 1;
        fs::write(&source, &changed)?;
        let error = preview(2)
            .err()
            .context("Die geänderte Quelle wurde akzeptiert")?;
        assert!(error.to_string().contains("Quelle geändert"));
        assert_eq!(fs::read_dir(root.path())?.count(), 2);
        Ok(())
    }

    #[test]
    fn reports_growth_and_refuses_an_animated_master_as_a_still() -> Result<()> {
        let root = tempfile::tempdir()?;
        for (name, animated) in [("Punkt.png", false), ("Animation.png", true)] {
            let mut png = png::Encoder::new(fs::File::create(root.path().join(name))?, 1, 1);
            if animated {
                png.set_animated(2, 0)?;
            }
            let mut image = png.write_header()?;
            image.write_image_data(&[127])?;
            if animated {
                image.write_image_data(&[59])?;
            }
            image.finish()?;
        }
        let job = serde_json::from_value(json!({"schema_version":1,"inputs":[
            {"source":"Punkt.png","outputs":[{"destination":"Ziel/Punkt.jpg","quality":85,"skip_if_larger":true}]},
            {"source":"Animation.png","outputs":[{"destination":"Ziel/Animation.png","copy_original":true}]}
        ]}))?;
        let plan = plan_job(job, root.path())?;
        let preview = |index: usize| {
            plan.inputs[index].outputs[0].preview_images(
                OriginalAction::Keep,
                plan.performance_options,
                &AtomicBool::new(false),
            )
        };
        let VariantPreview::Skipped { reason, .. } = preview(0)? else {
            anyhow::bail!("Größenregel fehlt");
        };
        assert!(reason.contains("Byte größer als das Original"));
        let error = preview(1)
            .err()
            .context("Animation als Einzelbild akzeptiert")?;
        assert!(error.to_string().contains("animiert"));
        assert!(!root.path().join("Ziel").exists());
        Ok(())
    }
}
