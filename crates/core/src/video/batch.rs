//! Ordered, sequential web exports. Each recording keeps its own audio and size settings.
use super::{VideoPlan, VideoReport, check_cancel, plan_cancellable_with_limit};
use crate::job::path_key;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Mp4,
    Webm,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Item {
    pub source: PathBuf,
    pub audio_stream_index: Option<u32>,
    pub max_bytes: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub output_root: PathBuf,
    pub format: Format,
    pub items: Vec<Item>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub schema_version: u32,
    pub kind: String,
    pub output_root: PathBuf,
    pub format: Format,
    pub items: Vec<PlanRow>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanRow {
    pub source: PathBuf,
    pub destination: PathBuf,
    pub plan: Option<VideoPlan>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RowReport {
    pub source: PathBuf,
    pub destination: PathBuf,
    pub status: String,
    pub report: Option<VideoReport>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Report {
    pub schema_version: u32,
    pub kind: String,
    pub status: String,
    pub items: Vec<RowReport>,
}

pub fn destination(output_root: &Path, source: &Path, format: Format) -> Result<PathBuf> {
    let mut name = source
        .file_stem()
        .context("Der Aufnahme fehlt ein Dateiname")?
        .to_owned();
    name.push(match format {
        Format::Mp4 => "-web.mp4",
        Format::Webm => "-web.webm",
    });
    Ok(output_root.join(name))
}

fn reserve(item: &Item, output_root: &Path, format: Format) -> PlanRow {
    let mut row = PlanRow {
        source: item.source.clone(),
        destination: output_root.to_owned(),
        plan: None,
        error: None,
    };
    let paths = (|| -> Result<()> {
        row.destination = destination(output_root, &item.source, format)?;
        row.source = std::path::absolute(&item.source)?;
        Ok(())
    })();
    row.error = paths.err().map(|error| error.to_string());
    row
}

// All outputs share one directory. Detect equal names before probing so that
// neither input wins a collision, even when the first one cannot be read.
fn name_key(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        PathBuf::from(path.to_string_lossy().to_lowercase())
    }
    #[cfg(not(windows))]
    {
        path.to_owned()
    }
}

fn duplicate_destinations(rows: &[PlanRow]) -> HashSet<PathBuf> {
    let mut seen = HashSet::new();
    let mut duplicates = HashSet::new();
    for row in rows {
        let key = name_key(&row.destination);
        if !seen.insert(key.clone()) {
            duplicates.insert(key);
        }
    }
    duplicates
}

pub fn plan(request: &Request, cancel: &AtomicBool) -> Result<Plan> {
    plan_guarded(request, cancel, |_, _| Ok(()))
}

/// Recheck grants for this recording directly before reading it.
pub fn plan_guarded(
    request: &Request,
    cancel: &AtomicBool,
    mut guard: impl FnMut(&Item, &Path) -> Result<()>,
) -> Result<Plan> {
    check_cancel(cancel)?;
    ensure!(
        !request.items.is_empty(),
        "Bitte mindestens eine Aufnahme auswählen"
    );
    ensure!(
        !request.output_root.as_os_str().is_empty(),
        "Bitte einen Zielordner wählen"
    );
    let output_root = std::path::absolute(&request.output_root)?;
    // A new directory may be created by the encoder. Check its first existing
    // ancestor without creating a directory during preview.
    for parent in output_root.ancestors() {
        match std::fs::metadata(parent) {
            Ok(metadata) => {
                ensure!(
                    metadata.is_dir(),
                    "Der Zielordner ist eine Datei: {}",
                    parent.display()
                );
                break;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                return Err(error)
                    .with_context(|| format!("Zielordner prüfen: {}", parent.display()));
            }
        }
    }
    let mut rows: Vec<_> = request
        .items
        .iter()
        .map(|item| reserve(item, &output_root, request.format))
        .collect();
    let duplicates = duplicate_destinations(&rows);
    let mut sources = HashSet::new();
    for (row, item) in rows.iter_mut().zip(&request.items) {
        check_cancel(cancel)?;
        if row.error.is_none() {
            sources.insert(name_key(&row.source));
            match guard(item, &row.destination).and_then(|()| path_key(&row.source)) {
                Ok(key) => {
                    sources.insert(key);
                }
                Err(error) => row.error = Some(format!("{error:#}")),
            }
        }
    }
    for (row, item) in rows.iter_mut().zip(&request.items) {
        check_cancel(cancel)?;
        if row.error.is_some() {
            continue;
        }
        let planned = (|| {
            ensure!(
                !duplicates.contains(&name_key(&row.destination)),
                "Mehrere Aufnahmen verwenden denselben Zieldateinamen: {}",
                row.destination.display()
            );
            guard(item, &row.destination)?;
            ensure!(
                !sources.contains(&name_key(&row.destination))
                    && !sources.contains(&path_key(&row.destination)?),
                "Die Zieldatei ist eine Quelle des Stapels: {}",
                row.destination.display()
            );
            plan_cancellable_with_limit(
                &row.source,
                &row.destination,
                item.audio_stream_index,
                item.max_bytes,
                cancel,
            )
        })();
        match planned {
            Ok(single) => row.plan = Some(single),
            Err(error) => row.error = Some(format!("{error:#}")),
        }
    }
    check_cancel(cancel)?;
    Ok(Plan {
        schema_version: 1,
        kind: "video_batch".into(),
        output_root,
        format: request.format,
        items: rows,
    })
}

impl Plan {
    fn validate(&self) -> Result<()> {
        ensure!(
            self.kind == "video_batch" && self.schema_version == 1,
            "Ungültige Videostapel-Planversion"
        );
        ensure!(
            self.output_root.is_absolute() && !self.items.is_empty(),
            "Ungültiger Videostapelplan"
        );
        let duplicates = duplicate_destinations(&self.items);
        let mut sources = HashSet::new();
        for row in &self.items {
            sources.insert(name_key(&row.source));
            if let Ok(key) = path_key(&row.source) {
                sources.insert(key);
            }
        }
        for row in &self.items {
            ensure!(
                row.plan.is_some() != row.error.is_some(),
                "Unvollständige Stapelzeile"
            );
            if let Some(single) = &row.plan {
                ensure!(
                    row.source.is_absolute()
                        && single.source.path == row.source
                        && single.destination == row.destination
                        && destination(&self.output_root, &row.source, self.format)?
                            == row.destination
                        && !duplicates.contains(&name_key(&row.destination))
                        && !sources.contains(&name_key(&row.destination))
                        && path_key(&row.destination).is_ok_and(|key| !sources.contains(&key)),
                    "Videostapelplan enthält einen widersprüchlichen Quell- oder Zielpfad"
                );
            }
        }
        Ok(())
    }
}

fn run_row(
    row: &PlanRow,
    cancel: &AtomicBool,
    guard: &mut impl FnMut(&VideoPlan) -> Result<()>,
) -> RowReport {
    let mut result = RowReport {
        source: row.source.clone(),
        destination: row.destination.clone(),
        status: "failed".into(),
        report: None,
        error: None,
    };
    if cancel.load(Ordering::Relaxed) {
        result.status = "cancelled".into();
    } else if let Some(single) = &row.plan {
        let executed = guard(single).and_then(|()| {
            if single.destination_exists {
                // A later deletion does not change the preview's skip decision.
                Ok(single.report("skipped_existing"))
            } else {
                super::run(single, cancel)
            }
        });
        match executed {
            Ok(report) => {
                result.status = report.status.clone();
                result.report = Some(report);
            }
            Err(error) => result.error = Some(format!("{error:#}")),
        }
    } else {
        result.error = row.error.clone();
    }
    result
}

pub fn run(
    plan: &Plan,
    cancel: &AtomicBool,
    progress: impl FnMut(usize, Option<&RowReport>),
) -> Result<Report> {
    run_guarded(plan, cancel, |_| Ok(()), progress)
}

/// Recheck caller-specific filesystem grants immediately before each recording.
/// The progress callback receives None at the start and the outcome at the end.
pub fn run_guarded(
    plan: &Plan,
    cancel: &AtomicBool,
    mut guard: impl FnMut(&VideoPlan) -> Result<()>,
    mut progress: impl FnMut(usize, Option<&RowReport>),
) -> Result<Report> {
    plan.validate()?;
    let mut items = Vec::with_capacity(plan.items.len());
    for (index, row) in plan.items.iter().enumerate() {
        if row.plan.is_some() && !cancel.load(Ordering::Relaxed) {
            progress(index, None);
        }
        let result = run_row(row, cancel, &mut guard);
        progress(index, Some(&result));
        items.push(result);
    }
    let complete = items
        .iter()
        .filter(|row| matches!(row.status.as_str(), "written" | "skipped_existing"))
        .count();
    let status = if items.iter().any(|row| row.status == "cancelled") {
        "cancelled"
    } else if complete == items.len() {
        "completed"
    } else if complete == 0 {
        "failed"
    } else {
        "partial"
    };
    Ok(Report {
        schema_version: 1,
        kind: "video_batch".into(),
        status: status.into(),
        items,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video::VideoSource;

    fn item(source: PathBuf) -> Item {
        Item {
            source,
            audio_stream_index: None,
            max_bytes: None,
        }
    }

    #[test]
    fn ambiguous_targets_and_sources_are_reserved_before_probing() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let request = Request {
            output_root: root.to_owned(),
            format: Format::Mp4,
            items: vec![
                item(root.join("a").join("OBS.mkv")),
                item(root.join("b").join("OBS.mp4")),
                item(root.join("recording.mkv")),
                item(root.join("recording-web.mp4")),
            ],
        };
        let plan = plan(&request, &AtomicBool::new(false)).unwrap();
        for row in &plan.items[..2] {
            assert!(
                row.error
                    .as_ref()
                    .unwrap()
                    .contains("denselben Zieldateinamen")
            );
        }
        assert!(
            plan.items[2]
                .error
                .as_ref()
                .unwrap()
                .contains("Quelle des Stapels")
        );
        assert!(plan.items[3].error.is_some()); // The source doesn't exist.
        assert!(!root.join("OBS-web.mp4").exists());
    }

    fn occupied(root: &Path, name: &str) -> PlanRow {
        let source = root.join(name);
        let destination = destination(root, &source, Format::Webm).unwrap();
        let single = VideoPlan {
            schema_version: 1,
            kind: "video_webm".into(),
            source: VideoSource {
                path: source.clone(),
                input_bytes: 20,
                duration_seconds: 1.0,
                width: 16,
                height: 16,
                frame_rate: "10/1".into(),
                video_stream_index: 0,
                video_codec: "h264".into(),
                sample_aspect_ratio: "1:1".into(),
                audio_tracks: vec![],
                omitted_streams: vec![],
            },
            source_sha256: String::new(),
            audio_stream_index: None,
            max_bytes: Some(12),
            destination: destination.clone(),
            destination_exists: true,
        };
        PlanRow {
            source,
            destination,
            plan: Some(single),
            error: None,
        }
    }

    #[test]
    fn output_root_must_be_a_directory_and_cannot_be_empty() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("datei");
        std::fs::write(&file, b"").unwrap();
        for output_root in [PathBuf::new(), file.clone(), file.join("unterordner")] {
            let request = Request {
                output_root,
                format: Format::Mp4,
                items: vec![item(dir.path().join("OBS.mkv"))],
            };
            assert!(plan(&request, &AtomicBool::new(false)).is_err());
        }
    }

    #[test]
    fn tampered_plan_cannot_write_another_missing_source() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let first = occupied(root, "first.mkv");
        let mut second = occupied(root, "second.mkv");
        second.source = first.destination.clone();
        second.plan = None;
        second.error = Some("Quelldatei fehlt".into());
        let plan = Plan {
            schema_version: 1,
            kind: "video_batch".into(),
            output_root: root.to_owned(),
            format: Format::Webm,
            items: vec![first, second],
        };
        assert!(plan.validate().is_err());
    }

    #[test]
    fn completed_results_survive_cancellation_and_skip_decisions_are_stable() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let plan = Plan {
            schema_version: 1,
            kind: "video_batch".into(),
            output_root: root.to_owned(),
            format: Format::Webm,
            items: vec![occupied(root, "first.mkv"), occupied(root, "second.mkv")],
        };
        let cancel = AtomicBool::new(false);
        let mut events = Vec::new();
        let report = run(&plan, &cancel, |index, result| {
            events.push((index, result.is_some()));
            if index == 0 && result.is_some() {
                cancel.store(true, Ordering::Relaxed);
            }
        })
        .unwrap();
        assert_eq!(report.status, "cancelled");
        assert_eq!(report.items[0].status, "skipped_existing");
        assert_eq!(report.items[1].status, "cancelled");
        assert_eq!(events, [(0, false), (0, true), (1, true)]);
        assert!(!report.items[0].destination.exists());
        assert!(!report.items[1].destination.exists());
    }
}
