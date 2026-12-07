use super::{BatchInput, InputPlan, Reservation};
use crate::{
    PerformanceLimits, performance,
    recipe::SourceReader,
    resize::{MAX_AXIS, ResizeSource},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeriesCropSettings {
    /// Transparent border on each side, measured in master pixels before resizing.
    #[serde(default)]
    pub padding: u32,
}

impl SeriesCropSettings {
    pub(crate) fn validate(self) -> Result<()> {
        ensure!(
            self.padding <= MAX_AXIS / 2,
            "Rand des Serienzuschnitts darf höchstens {} Pixel betragen",
            MAX_AXIS / 2
        );
        Ok(())
    }
}

/// Visible union in oriented source coordinates; padding is applied outside this rectangle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeriesCrop {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub padding: u32,
    pub empty: bool,
}

impl SeriesCrop {
    pub fn canvas_size(self) -> Result<(u32, u32)> {
        let span = |length| -> Result<u32> {
            let padded = u64::from(length) + 2 * u64::from(self.padding);
            ensure!(
                length > 0 && padded <= u64::from(MAX_AXIS),
                "Serienzuschnitt mit Rand muss je Achse zwischen 1 und {MAX_AXIS} Pixel ergeben"
            );
            Ok(padded as u32)
        };
        Ok((span(self.width)?, span(self.height)?))
    }
}

/// A stored recipe plan describes one selected series. A locally valid crop on one
/// image can still shift that image relative to its siblings if its saved frame was edited.
pub(super) fn validate_planned(inputs: &[InputPlan]) -> Result<()> {
    let mut group = None;
    for input in inputs {
        let mut source_empty = None;
        for plan in &input.outputs {
            let frame = plan.resize.as_ref().and_then(|resize| resize.series_crop);
            if plan.operation == crate::Operation::CopyOriginal {
                ensure!(
                    frame.is_none(),
                    "Originalkopie enthält einen Serienzuschnitt. Auftrag neu planen"
                );
                continue;
            }
            if let Some(frame) = frame {
                ensure!(
                    *source_empty.get_or_insert(frame.empty) == frame.empty,
                    "Serienzuschnitt meldet für dieselbe Quelle unterschiedliche Transparenz. Auftrag neu planen"
                );
            }
            let geometry = frame.map(|frame| SeriesCrop {
                empty: false,
                ..frame
            });
            ensure!(
                *group.get_or_insert(geometry) == geometry,
                "Derivate im Stapel haben unterschiedliche Serienrahmen. Auftrag neu planen"
            );
        }
    }
    Ok(())
}

pub(super) struct Member {
    pub(super) source_sha256: String,
    pub(super) frame: SeriesCrop,
}

/// Read one master at a time under the same reservation policy as normal planning.
/// Retain only its digest and emptiness for the second pass used to plan concrete variants.
pub(super) fn analyze(
    batch: &[BatchInput],
    settings: SeriesCropSettings,
    limits: &PerformanceLimits,
    cancelled: &AtomicBool,
) -> Result<Option<Vec<Member>>> {
    let mut reader = SourceReader::default();
    let mut members = Vec::with_capacity(batch.len());
    let mut dimensions = None;
    let mut union: Option<(u32, u32, u32, u32)> = None;
    for input in batch {
        let Some(_slot) = Reservation::acquire(limits, limits.ram_budget_bytes, cancelled, None)
        else {
            return Ok(None);
        };
        let member = input.archive_member.as_deref();
        let name = member.map(std::path::Path::new).unwrap_or(&input.source);
        let (size, visible, digest) = (|| -> Result<_> {
            let length = reader.byte_len(&input.source, member)?;
            limits.check_input(performance::estimate_read_bytes(length))?;
            let source = reader.read_sized(&input.source, member, Some(length.try_into()?))?;
            ensure!(
                source.bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
                "Serienzuschnitt benötigt statische PNG-Master"
            );
            limits.check_input(performance::estimate_series_scan_bytes(&source.bytes))?;
            let (size, visible) = ResizeSource::read(&source)?.series_bounds()?;
            Ok((size, visible, source.sha256))
        })()
        .with_context(|| format!("Serienzuschnitt für {} prüfen", name.display()))?;
        if cancelled.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let expected = *dimensions.get_or_insert(size);
        ensure!(
            expected == size,
            "Serienzuschnitt benötigt gleich große Master: {} hat {} × {} Pixel, erwartet {} × {}",
            name.display(),
            size.0,
            size.1,
            expected.0,
            expected.1
        );
        if let Some((x, y, right, bottom)) = visible {
            union = Some(match union {
                Some((left, top, r, b)) => (x.min(left), y.min(top), right.max(r), bottom.max(b)),
                None => (x, y, right, bottom),
            });
        }
        members.push((digest, visible.is_none()));
    }
    let (x, y, right, bottom) = union.context("Alle ausgewählten PNG-Master sind vollständig transparent. Der Serienzuschnitt hat keinen sichtbaren Rahmen.")?;
    let frame = SeriesCrop {
        x,
        y,
        width: right - x,
        height: bottom - y,
        padding: settings.padding,
        empty: false,
    };
    frame.canvas_size()?;
    Ok(Some(
        members
            .into_iter()
            .map(|(source_sha256, empty)| Member {
                source_sha256,
                frame: SeriesCrop { empty, ..frame },
            })
            .collect(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_batch_refuses_a_shifted_member_before_writing_any_file() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let source = temp.path().join("input");
        let target = temp.path().join("output");
        std::fs::create_dir(&source)?;
        for (name, x) in [("links.png", 1), ("rechts.png", 3)] {
            let mut pixels = [0; 5 * 4];
            pixels[x * 4 + 3] = 255;
            let file = std::fs::File::create(source.join(name))?;
            let mut encoder = png::Encoder::new(file, 5, 1);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.write_header()?.write_image_data(&pixels)?;
        }
        let recipe = serde_json::from_value(serde_json::json!({
            "schema_version": 1, "series_crop": {"padding": 0},
            "outputs": [{"folder":"Originale","copy_original":true}, {"folder":"Icons"}]
        }))?;
        let mut plan = crate::plan_recipe(recipe, &source, &target, &AtomicBool::new(false))?
            .context("Plan fehlt")?;
        let frame = plan.inputs[1].outputs[1]
            .resize
            .as_mut()
            .unwrap()
            .series_crop
            .as_mut()
            .unwrap();
        // Both rectangles contain this source's only opaque pixel at x=3 and have identical size.
        assert_eq!((frame.x, frame.width), (1, 3));
        frame.x = 2;
        let error = crate::run_job(plan)
            .err()
            .context("Verschobener Rahmen wurde akzeptiert")?;
        assert!(error.to_string().contains("Serienrahmen"));
        assert!(!target.exists());
        Ok(())
    }

    #[test]
    fn padding_and_canvas_respect_existing_image_limits_before_allocation() -> Result<()> {
        let frame = SeriesCrop {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
            padding: MAX_AXIS / 2,
            empty: false,
        };
        assert_eq!(frame.canvas_size()?, (MAX_AXIS, MAX_AXIS));
        assert!(SeriesCrop { width: 2, ..frame }.canvas_size().is_err());
        assert!(SeriesCrop { height: 0, ..frame }.canvas_size().is_err());
        assert!(
            SeriesCrop {
                padding: u32::MAX,
                ..frame
            }
            .canvas_size()
            .is_err()
        );
        let invalid: crate::Recipe = serde_json::from_value(serde_json::json!({
            "schema_version": 1, "series_crop": {"padding": MAX_AXIS / 2 + 1}, "outputs": [{}]
        }))?;
        assert!(invalid.validate_settings().is_err());
        Ok(())
    }
}
