use super::{
    InputPlan, JobPlan, PerformanceLimits, Reservation, SizeTotals, encode_planned_output,
    path_key, scheduler,
};
use crate::{
    OriginalAction, Plan, Publication, SizeChange, extension, performance, recipe::SourceReader,
    resize::ResizeSource,
};
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::{
    collections::HashMap,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

const SAMPLE_LIMIT: usize = 3;

#[derive(Serialize)]
pub struct SizeEstimate {
    pub sampled_sources: usize,
    pub total_sources: usize,
    /// Heterogeneous or conditional jobs show only measured sample bytes.
    pub sample_only: bool,
    pub totals: SizeTotals,
}

fn check_cancelled(cancelled: &AtomicBool) -> Result<()> {
    ensure!(
        !cancelled.load(Ordering::Acquire),
        "Größenschätzung abgebrochen."
    );
    Ok(())
}

fn measure_group(
    input: &InputPlan,
    reader: &mut SourceReader,
    limits: &PerformanceLimits,
    cancelled: &AtomicBool,
) -> Result<(u64, bool)> {
    let first = &input.outputs[0];
    let reserved = performance::estimate_input_bytes(&input.outputs);
    limits.check_input(reserved)?;
    let _slot = Reservation::acquire(limits, reserved, cancelled, None)
        .context("Größenschätzung abgebrochen.")?;
    let source = reader.read_sized(
        &first.source,
        first.archive_member.as_deref(),
        Some(first.input_bytes),
    )?;
    ensure!(
        source.sha256 == first.source_sha256,
        "Quelle geändert. Auftrag neu planen"
    );
    ensure!(
        performance::estimate_execution_bytes(&source.bytes, &input.outputs)? <= reserved,
        "RAM-Schätzung passt nicht zur Quelle. Auftrag neu planen"
    );
    let resize = input
        .outputs
        .iter()
        .any(|plan| plan.resize.is_some())
        .then(|| ResizeSource::read(&source))
        .transpose()?;
    let mut output_bytes = 0;
    let mut replacement_bytes = 0;
    let mut complete = true;
    for plan in &input.outputs {
        check_cancelled(cancelled)?;
        let replacing =
            input.original_action == OriginalAction::Replace && plan.destination == plan.source;
        let report = encode_planned_output(
            &source,
            resize.as_ref(),
            plan,
            Publication::Preview {
                replacing,
                image: None,
            },
            cancelled,
        )?;
        if report.verified {
            let bytes = report
                .output_bytes
                .context("Größe der gemessenen Ausgabe fehlt")? as u64;
            if replacing {
                replacement_bytes = bytes;
            } else {
                output_bytes += bytes;
            }
        } else {
            complete = false;
        }
    }
    // Export publishes a staged replacement only when every other variant succeeded.
    Ok((
        output_bytes + if complete { replacement_bytes } else { 0 },
        complete,
    ))
}

fn comparable_output(left: &Plan, right: &Plan) -> bool {
    let input_format = |p: &Plan| {
        extension(
            p.archive_member
                .as_deref()
                .map(Path::new)
                .unwrap_or(&p.source),
        )
    };
    input_format(left) == input_format(right)
        && left.operation == right.operation
        && left.preset == right.preset
        && left.quality == right.quality
        && left.resize.as_ref().map(|r| r.settings) == right.resize.as_ref().map(|r| r.settings)
        && left.copyright.as_ref().map(|c| &c.edit) == right.copyright.as_ref().map(|c| &c.edit)
        && !left.skip_if_larger
        && !right.skip_if_larger
        && left.max_bytes.is_none()
        && right.max_bytes.is_none()
        && !left.destination_exists
        && !right.destination_exists
}

impl JobPlan {
    /// Encode the variants of at most three source images entirely in memory.
    /// Small batches are measured in full. Homogeneous batches are split into
    /// size-ranked thirds; the median source's ratio is applied within its third.
    pub fn estimate_size(&self, cancelled: &AtomicBool) -> Result<SizeEstimate> {
        scheduler::check_entry()?;
        check_cancelled(cancelled)?;
        ensure!(
            self.schema_version == 1
                && (!self.inputs.is_empty() || !self.omitted_variants.is_empty()),
            "Vorschau fehlt"
        );
        let mut source_keys = HashMap::new();
        let mut groups = HashMap::new();
        for input in &self.inputs {
            check_cancelled(cancelled)?;
            let first = input
                .outputs
                .first()
                .context("Ausgaben für Quelle fehlen")?;
            let key = match source_keys.entry(&first.source) {
                std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::hash_map::Entry::Vacant(entry) => {
                    entry.insert(path_key(&first.source)?)
                }
            };
            groups
                .entry((key.clone(), first.archive_member.as_deref()))
                .or_insert_with(Vec::new)
                .push(input);
        }
        let mut sources: Vec<_> = groups.into_values().collect();
        sources.sort_by(|a, b| {
            let a = &a[0].outputs[0];
            let b = &b[0].outputs[0];
            a.input_bytes
                .cmp(&b.input_bytes)
                .then_with(|| a.source.cmp(&b.source))
                .then_with(|| a.archive_member.cmp(&b.archive_member))
        });
        let total_sources = sources.len();
        let sampled_sources = SAMPLE_LIMIT.min(total_sources);
        let reference = self
            .inputs
            .first()
            .map_or(&[][..], |i| i.outputs.as_slice());
        let mut can_project = total_sources > sampled_sources
            && self.omitted_variants.is_empty()
            && sources.iter().all(|groups| {
                groups.len() == 1
                    && groups[0].outputs.len() == reference.len()
                    && reference
                        .iter()
                        .zip(&groups[0].outputs)
                        .all(|(a, b)| comparable_output(a, b))
            });
        let limits = PerformanceLimits::for_plan(self.performance_options)?;
        let mut reader = SourceReader::default();
        let (mut measured_input, mut measured_output) = (0, 0);
        let (mut projected_input, mut projected_output) = (0, 0);
        for i in 0..sampled_sources {
            check_cancelled(cancelled)?;
            let bucket = &sources
                [i * total_sources / sampled_sources..(i + 1) * total_sources / sampled_sources];
            let sample = &bucket[bucket.len() / 2];
            let size = sample[0].outputs[0].input_bytes as u64;
            let mut output = 0;
            for group in sample {
                let (measured, complete) = measure_group(group, &mut reader, &limits, cancelled)?;
                output += measured;
                can_project &= complete;
            }
            if output == 0 {
                // In the export report a source with no written variant is also excluded.
                can_project = false;
                continue;
            }
            measured_input += size;
            measured_output += output;
            if can_project {
                let bucket_input: u64 = bucket
                    .iter()
                    .map(|s| s[0].outputs[0].input_bytes as u64)
                    .sum();
                let scaled = u128::from(bucket_input) * u128::from(output);
                projected_input += bucket_input;
                projected_output +=
                    u64::try_from((scaled + u128::from(size / 2)) / u128::from(size))?;
            }
        }
        check_cancelled(cancelled)?;
        let (input_bytes, output_bytes) = if can_project {
            (projected_input, projected_output)
        } else {
            (measured_input, measured_output)
        };
        Ok(SizeEstimate {
            sampled_sources,
            total_sources,
            sample_only: !can_project && sampled_sources < total_sources,
            totals: SizeTotals {
                input_bytes,
                output_bytes,
                change: SizeChange::between(input_bytes, output_bytes),
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{plan_job, plan_recipe, run_job};
    use serde_json::json;
    use std::{fs, io::Write};
    use zip::{ZipWriter, write::SimpleFileOptions};

    const IMAGE: &[u8] = include_bytes!("../../../../tests/fixtures/avif-astronaut.png");

    #[test]
    fn folder_and_zip_variants_measure_the_same_bytes_as_export() -> Result<()> {
        let root = tempfile::tempdir()?;
        let folder = root.path().join("Quelle");
        fs::create_dir(&folder)?;
        let archive = root.path().join("Bilder.zip");
        let mut zip = ZipWriter::new(fs::File::create(&archive)?);
        for name in ["A.png", "B.png"] {
            fs::write(folder.join(name), IMAGE)?;
            zip.start_file(name, SimpleFileOptions::default())?;
            zip.write_all(IMAGE)?;
        }
        zip.finish()?;
        let cancelled = AtomicBool::new(false);
        for (index, input) in [folder, archive].into_iter().enumerate() {
            let recipe = serde_json::from_value(json!({"schema_version":1,"outputs":[
                {"folder":"breit","resize":{"size":{"mode":"width","width":32}}},
                {"folder":"hoch","resize":{"size":{"mode":"height","height":20}}}
            ]}))?;
            let target = root.path().join(format!("Export{index}"));
            let plan = plan_recipe(recipe, &input, &target, &cancelled)?.unwrap();
            let estimate = plan.estimate_size(&cancelled)?;
            assert!(!target.exists());
            assert_eq!((estimate.sampled_sources, estimate.total_sources), (2, 2));
            assert_eq!(estimate.totals.input_bytes, IMAGE.len() as u64 * 2);
            let totals = run_job(plan)?.size_totals;
            assert_eq!(estimate.totals.output_bytes, totals.output_bytes);
            assert_eq!(
                estimate.totals.change.delta_bytes,
                totals.change.delta_bytes
            );
        }
        Ok(())
    }

    #[test]
    fn byte_limits_measure_written_bytes_and_disable_projection_for_untested_sources() -> Result<()>
    {
        let root = tempfile::tempdir()?;
        let folder = root.path().join("Quelle");
        fs::create_dir(&folder)?;
        for i in 0..4 {
            fs::write(folder.join(format!("{i}.png")), IMAGE)?;
        }
        let recipe = serde_json::from_value(json!({"schema_version":1,"outputs":[
            {"format":"webp", "max_bytes":100000, "quality":80, "resize":{"size":{"mode":"width","width":32}}},
            {"format":"jpg", "max_bytes":1, "min_quality":75, "quality":75}
        ]}))?;
        let target = root.path().join("Export");
        let cancelled = AtomicBool::new(false);
        let plan = plan_recipe(recipe, &folder, &target, &cancelled)?.unwrap();
        let estimate = plan.estimate_size(&cancelled)?;
        assert!(estimate.sample_only);
        assert_eq!((estimate.sampled_sources, estimate.total_sources), (3, 4));
        assert!(estimate.totals.output_bytes > 0);
        assert!(!target.exists());
        let report = run_job(plan)?;
        assert_eq!(
            report.size_totals.output_bytes * 3,
            estimate.totals.output_bytes * 4
        );
        assert_eq!(fs::read_dir(target)?.count(), 4);
        Ok(())
    }

    #[test]
    fn estimate_preserves_originals_occupied_targets_and_cancelled_jobs() -> Result<()> {
        let root = tempfile::tempdir()?;
        let source = root.path().join("Foto.png");
        fs::write(&source, IMAGE)?;
        let occupied = root.path().join("Belegt.png");
        fs::write(&occupied, b"vorhanden")?;
        for action in ["replace", "delete", "trash"] {
            let primary = if action == "replace" {
                "Foto.png"
            } else {
                "Export/Foto.png"
            };
            let job = serde_json::from_value(json!({"schema_version":1,"inputs":[
                {"source":"Foto.png","original_action":action, "outputs":[
                    {"destination":primary},{"destination":"Belegt.png"}
                ]}
            ]}))?;
            let plan = plan_job(job, root.path())?;
            assert!(plan.estimate_size(&AtomicBool::new(true)).is_err());
            let estimate = plan.estimate_size(&AtomicBool::new(false))?;
            assert_eq!(estimate.totals.output_bytes == 0, action == "replace");
            assert_eq!(fs::read(&source)?, IMAGE);
            assert_eq!(fs::read(&occupied)?, b"vorhanden");
            assert!(!root.path().join("Export").exists());
        }
        Ok(())
    }

    #[test]
    fn three_source_projection_counts_every_original_once_and_reports_growth() -> Result<()> {
        let root = tempfile::tempdir()?;
        let folder = root.path().join("Quelle");
        fs::create_dir(&folder)?;
        for i in 0..7 {
            fs::write(folder.join(format!("{i}.png")), IMAGE)?;
        }
        let target = root.path().join("Ausgabe");
        for conditional in [true, false] {
            let recipe = serde_json::from_value(json!({"schema_version":1,"outputs":[
                {"folder":"A", "skip_if_larger":conditional},{"folder":"B"}
            ]}))?;
            let cancelled = AtomicBool::new(false);
            let plan = plan_recipe(recipe, &folder, &target, &cancelled)?.unwrap();
            let estimate = plan.estimate_size(&cancelled)?;
            assert!(!target.exists());
            assert_eq!((estimate.sampled_sources, estimate.total_sources), (3, 7));
            assert_eq!(estimate.sample_only, conditional);
            assert_eq!(
                estimate.totals.input_bytes,
                IMAGE.len() as u64 * if conditional { 3 } else { 7 }
            );
            assert!(estimate.totals.change.delta_bytes > 0);
            if !conditional {
                assert_eq!(
                    estimate.totals.output_bytes,
                    run_job(plan)?.size_totals.output_bytes
                );
            }
        }
        Ok(())
    }
}
