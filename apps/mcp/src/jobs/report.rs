use crate::report_file::ReportFile;
use anyhow::{Context, Result, bail, ensure};
use compression_core::delivery::RepairResult;
use compression_core::{JobReport, OutputReport};
use rmcp::schemars;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io::ErrorKind;
use std::path::PathBuf;

// rmcp sends the JSON as both structuredContent and text. Bound the native
// report or row array before rmcp creates its second, escaped representation.
pub(crate) const MAX_BYTES: usize = 128 * 1024;
pub(crate) const MAX_ROWS: usize = 100;
pub(crate) const DEFAULT_ROWS: usize = 50;

#[derive(Clone, Copy, Default, PartialEq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(crate) enum ReportView {
    #[default]
    Auto,
    Summary,
    Page,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReportArgs {
    /// Job ID returned by run_job. Saved image reports require the same grants.
    pub(crate) job_id: String,
    /// auto returns small native reports inline or a summary. page returns output rows.
    #[serde(default)]
    pub(crate) view: ReportView,
    /// Zero-based index of the first output. Supplying an offset selects a page.
    pub(crate) offset: Option<usize>,
    /// Maximum number of outputs on this page. Follow next_offset for the next page.
    #[schemars(range(min = 1, max = 100))]
    pub(crate) limit: Option<usize>,
}

fn is_zero(v: &usize) -> bool {
    *v == 0
}

#[derive(Default, Serialize)]
struct Counts {
    written: usize,
    #[serde(skip_serializing_if = "is_zero")]
    reused: usize,
    skipped: usize,
    failed: usize,
    cancelled: usize,
}

pub(super) struct FinishedReport {
    report: Body,
    counts: Counts,
    file: Result<ReportFile, String>,
    manifest: Option<Result<PathBuf, String>>,
}

#[derive(Serialize)]
#[serde(untagged)]
enum Body {
    Images(JobReport),
    Media(Value),
    VideoBatch(compression_core::video::batch::Report),
    Repair(RepairResult),
}

impl FinishedReport {
    pub(super) fn new(report: JobReport, file: Result<ReportFile>) -> Self {
        let mut counts = Counts::default();
        for output in &report.outputs {
            match output {
                OutputReport::Success(row) if row.status == "skipped" => counts.skipped += 1,
                OutputReport::Success(row) if row.status == "reused" => counts.reused += 1,
                OutputReport::Success(_) => counts.written += 1,
                OutputReport::Error { .. } => counts.failed += 1,
                OutputReport::Cancelled { .. } => counts.cancelled += 1,
            }
        }
        Self {
            report: Body::Images(report),
            counts,
            manifest: None,
            file: file.map_err(|e| format!("{e:#}")),
        }
    }

    pub(super) fn media(report: &impl Serialize, file: Result<ReportFile>) -> Result<Self> {
        let report = serde_json::to_value(report)?;
        let status = report["status"]
            .as_str()
            .context("Medienbericht ohne Status")?;
        let mut counts = Counts::default();
        match status {
            "written" => counts.written = 1,
            "skipped_existing" | "byte_limit_unmet" => counts.skipped = 1,
            "cancelled" => counts.cancelled = 1,
            _ => bail!("Unbekannter Medienstatus im Bericht: {status}"),
        }
        Ok(Self {
            report: Body::Media(report),
            counts,
            manifest: None,
            file: file.map_err(|e| format!("{e:#}")),
        })
    }

    pub(super) fn video_batch(
        report: compression_core::video::batch::Report,
        file: Result<ReportFile>,
    ) -> Self {
        let mut counts = Counts::default();
        for row in &report.items {
            match row.status.as_str() {
                "written" => counts.written += 1,
                "skipped_existing" => counts.skipped += 1,
                "cancelled" => counts.cancelled += 1,
                _ => counts.failed += 1,
            }
        }
        Self {
            report: Body::VideoBatch(report),
            counts,
            manifest: None,
            file: file.map_err(|e| format!("{e:#}")),
        }
    }

    pub(super) fn repair(result: RepairResult, file: Result<ReportFile>) -> Self {
        Self {
            counts: Counts {
                reused: 0,
                written: result.written.len(),
                skipped: result.reverified.len() + result.omitted.len(),
                ..Default::default()
            },
            report: Body::Repair(result),
            file: file.map_err(|e| format!("{e:#}")),
            manifest: None,
        }
    }

    pub(super) fn set_manifest(&mut self, file: Option<Result<PathBuf>>) {
        self.manifest = file.map(|r| r.map_err(|e| format!("{e:#}")));
    }

    pub(super) fn status(&self) -> &str {
        if matches!(self.manifest, Some(Err(_))) {
            return "partial";
        }
        match &self.report {
            Body::Images(report) => report.status,
            Body::VideoBatch(report) => &report.status,
            Body::Repair(_) => "completed",
            Body::Media(report) if report["status"] == "byte_limit_unmet" => "byte_limit_unmet",
            Body::Media(_) if self.counts.cancelled > 0 => "cancelled",
            Body::Media(_) => "completed",
        }
    }

    fn total(&self) -> usize {
        match &self.report {
            Body::Images(report) => report.outputs.len(),
            Body::Media(_) => 1,
            Body::VideoBatch(report) => report.items.len(),
            Body::Repair(result) => result.repaired.len(),
        }
    }

    pub(super) fn completed_outputs(&self) -> usize {
        self.total() - self.counts.cancelled
    }

    pub(super) fn add_video_limit(&self, result: &mut Value) {
        if let Body::Media(report) = &self.report
            && !report["max_bytes"].is_null()
        {
            result["max_bytes"] = report["max_bytes"].clone();
            result["smallest_tested_bytes"] = report["smallest_tested_bytes"].clone();
        }
    }

    pub(super) fn add_file_info(&self, result: &mut Value) {
        match &self.manifest {
            Some(Ok(path)) => result["delivery_manifest"] = json!(path),
            Some(Err(error)) => result["delivery_manifest_error"] = json!(error),
            None => (),
        }
        match &self.file {
            Ok(file) => result["report_file"] = json!(file),
            Err(message) => result["report_file_error"] = json!(message),
        }
    }

    pub(super) fn response(&self, args: &ReportArgs) -> Result<Value> {
        let wants_page =
            args.view == ReportView::Page || args.offset.is_some() || args.limit.is_some();
        ensure!(
            args.view != ReportView::Summary || !wants_page,
            "Die Zusammenfassung verwendet weder offset noch limit"
        );
        let mut summary = serde_json::to_value(&self.counts)?;
        summary["status"] = json!(self.status());
        summary["total_outputs"] = json!(self.total());
        match &self.report {
            Body::Images(report) => {
                summary["schema_version"] = json!(report.schema_version);
                summary["omitted_variants"] = json!(report.omitted_variants.len());
                summary["size_totals"] = json!(report.size_totals);
                summary["performance"] = json!(report.performance);
            }
            Body::VideoBatch(report) => {
                summary["schema_version"] = json!(report.schema_version);
                summary["kind"] = json!(report.kind);
            }
            Body::Repair(_) => summary["kind"] = json!("delivery_repair"),
            Body::Media(report) => {
                for key in ["schema_version", "kind", "input_bytes", "output_bytes"] {
                    summary[key] = report[key].clone();
                }
                self.add_video_limit(&mut summary);
            }
        }
        let mut result = json!({"job_id":args.job_id,"mode":"summary","summary":summary});
        self.add_file_info(&mut result);
        if wants_page {
            let offset = args.offset.unwrap_or(0);
            let limit = args.limit.unwrap_or(DEFAULT_ROWS);
            ensure!(
                (1..=MAX_ROWS).contains(&limit),
                "limit muss zwischen 1 und {MAX_ROWS} liegen"
            );
            ensure!(
                offset <= self.total(),
                "offset liegt hinter dem letzten Berichtseintrag"
            );
            let (rows, next) = match &self.report {
                Body::Images(report) => page(&report.outputs, offset, limit),
                Body::VideoBatch(report) => page(&report.items, offset, limit),
                Body::Repair(result) => page(&result.repaired, offset, limit),
                Body::Media(report) => page(std::slice::from_ref(report), offset, limit),
            }
            .with_context(|| match &self.file {
                Ok(file) => format!("Vollständiger Bericht unter {}", file.path),
                Err(_) => "Dauerhafte Berichtsdatei konnte nicht gespeichert werden".into(),
            })?;
            result["mode"] = json!("page");
            result["outputs"] = rows;
            result["offset"] = json!(offset);
            result["next_offset"] = json!(next);
        } else if args.view == ReportView::Auto
            && self
                .file
                .as_ref()
                .map_or(true, |f| f.bytes <= MAX_BYTES as u64)
        {
            let mut buffer = vec![0; MAX_BYTES];
            if let Some(len) = encode_bounded(&self.report, &mut buffer)? {
                result["report"] = serde_json::from_slice(&buffer[..len])?;
                result["mode"] = json!("full");
            }
        }
        Ok(result)
    }
}

// Writing to a slice stops even a single very large row without allocating it.
pub(super) fn encode_bounded(value: &impl Serialize, buffer: &mut [u8]) -> Result<Option<usize>> {
    let capacity = buffer.len();
    let mut free = buffer;
    match serde_json::to_writer(&mut free, value) {
        Ok(()) => Ok(Some(capacity - free.len())),
        Err(e) if e.io_error_kind() == Some(ErrorKind::WriteZero) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

pub(super) fn page<T: Serialize>(
    outputs: &[T],
    offset: usize,
    limit: usize,
) -> Result<(Value, Option<usize>)> {
    rows(
        outputs.iter().skip(offset),
        outputs.len(),
        offset,
        limit,
        "Berichtseintrag",
    )
}

pub(super) fn rows<T: Serialize>(
    items: impl Iterator<Item = T>,
    total: usize,
    offset: usize,
    limit: usize,
    label: &str,
) -> Result<(Value, Option<usize>)> {
    ensure!(offset <= total, "Offset liegt hinter dem letzten Eintrag");
    ensure!(
        (1..=MAX_ROWS).contains(&limit),
        "limit muss zwischen 1 und {MAX_ROWS} liegen"
    );
    let mut buffer = vec![0; MAX_BYTES];
    buffer[0] = b'[';
    let mut used = 1;
    let mut next = offset;
    for row in items.take(limit) {
        let start = used + usize::from(next > offset);
        if start >= MAX_BYTES - 1 {
            break;
        }
        let Some(len) = encode_bounded(&row, &mut buffer[start..MAX_BYTES - 1])? else {
            if next == offset {
                bail!(
                    "{label} {offset} überschreitet das Seitenlimit von {MAX_BYTES} Byte. Weitere Einträge beginnen bei offset {}.",
                    offset + 1
                );
            }
            break;
        };
        if next > offset {
            buffer[used] = b',';
        }
        used = start + len;
        next += 1;
    }
    buffer[used] = b']';
    Ok((
        serde_json::from_slice(&buffer[..=used])?,
        (next < total).then_some(next),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_row_reaches_the_byte_limit_without_losing_the_next_row() -> Result<()> {
        let rows = ["x".repeat(MAX_BYTES - 4), "next".into()];
        let (first, next) = page(&rows, 0, MAX_ROWS)?;
        assert_eq!(first, json!([rows[0]]));
        assert_eq!(next, Some(1));
        assert_eq!(page(&rows, 1, MAX_ROWS)?, (json!(["next"]), None));
        Ok(())
    }

    #[test]
    fn oversized_row_has_an_index_and_later_rows_are_still_available() -> Result<()> {
        let rows = ["x".repeat(MAX_BYTES), "tail".into()];
        let error = page(&rows, 0, 1).unwrap_err();
        assert!(error.to_string().contains("Berichtseintrag 0"));
        let error = super::rows(rows.iter(), 2, 0, 1, "Planzeile").unwrap_err();
        assert!(error.to_string().contains("Planzeile 0"));
        assert!(error.to_string().contains("offset 1"));
        assert_eq!(page(&rows, 1, 1)?, (json!(["tail"]), None));
        assert_eq!(page(&rows, 2, 1)?, (json!([]), None));
        Ok(())
    }
}
