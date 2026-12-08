use super::SharedSession;
use compression_core::{OmittedVariant, OutputReport, Plan, ProofImage, Recipe};
use serde::Serialize;
use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
};
use tauri::State;

const STALE: &str = "Dieser Prüfbogen ist nicht mehr aktuell.";

#[derive(Default)]
pub(super) struct ProofContext {
    labels: Vec<Option<String>>,
    // Explicit file selection retains the user's order. Folder and ZIP plans use path order.
    file_order: HashMap<PathBuf, usize>,
}

#[derive(Default)]
struct SourceRows<'a> {
    written: Vec<(usize, &'a OutputReport)>,
    omitted: BTreeMap<usize, &'a OmittedVariant>,
}

#[derive(Clone, Serialize)]
pub(super) struct Row {
    index: usize,
    source: PathBuf,
    archive_member: Option<String>,
    variant_index: usize,
    label: Option<String>,
    destination: Option<PathBuf>,
    status: &'static str,
    reason: Option<String>,
    export_status: Option<&'static str>,
    report_index: Option<usize>,
    #[serde(skip)]
    image: Option<ProofImage>,
    #[serde(skip)]
    check_destination: bool,
}

#[derive(Clone, Serialize)]
struct Variant {
    index: usize,
    label: Option<String>,
}

pub(super) struct Sheet {
    rows: Vec<Row>,
    variants: Vec<Variant>,
}

impl ProofContext {
    pub(super) fn new(recipe: &Recipe, files: Option<&[PathBuf]>) -> Self {
        let mut file_order = HashMap::new();
        for (index, file) in files.unwrap_or_default().iter().enumerate() {
            file_order.entry(file.clone()).or_insert(index);
        }
        Self {
            labels: recipe
                .outputs
                .iter()
                .map(|variant| variant.label.clone())
                .collect(),
            file_order,
        }
    }

    pub(super) fn sheet(
        &self,
        outputs: &[OutputReport],
        omitted: &[OmittedVariant],
        ram_budget: u64,
    ) -> Sheet {
        let mut sources: BTreeMap<(&Path, Option<&Path>), SourceRows> = BTreeMap::new();
        for row in omitted {
            let key = (
                row.source.as_path(),
                row.archive_member.as_deref().map(Path::new),
            );
            sources
                .entry(key)
                .or_default()
                .omitted
                .insert(row.variant_index, row);
        }
        for (index, output) in outputs.iter().enumerate() {
            let plan = output_plan(output);
            let key = (
                plan.source.as_path(),
                plan.archive_member.as_deref().map(Path::new),
            );
            sources
                .entry(key)
                .or_default()
                .written
                .push((index, output));
        }
        let mut sources: Vec<_> = sources.into_iter().collect();
        if !self.file_order.is_empty() {
            sources.sort_by_key(|((file, _), _)| {
                self.file_order.get(*file).copied().unwrap_or(usize::MAX)
            });
        }
        let mut rows = Vec::with_capacity(outputs.len() + omitted.len());
        for ((source, member), group) in sources {
            let mut written = group.written.into_iter();
            for (variant_index, label) in self.labels.iter().enumerate() {
                let mut row = Row {
                    index: rows.len(),
                    source: source.to_owned(),
                    archive_member: member.map(|m| m.to_string_lossy().into_owned()),
                    variant_index,
                    label: label.clone(),
                    destination: None,
                    status: "omitted",
                    reason: None,
                    export_status: None,
                    report_index: None,
                    image: None,
                    check_destination: false,
                };
                if let Some(omitted) = group.omitted.get(&variant_index) {
                    row.reason = Some(omitted.reasons.join(" "));
                } else if let Some((index, output)) = written.next() {
                    row.apply_output(index, output, ram_budget);
                } else {
                    // The report or omission-only preview supplies one entry per variant.
                    continue;
                }
                rows.push(row);
            }
        }
        let variants = self
            .labels
            .iter()
            .enumerate()
            .map(|(index, label)| Variant {
                index,
                label: label.clone(),
            })
            .collect();
        Sheet { rows, variants }
    }
}

fn output_plan(output: &OutputReport) -> &Plan {
    match output {
        OutputReport::Success(report) => &report.plan,
        OutputReport::Error { plan, .. } | OutputReport::Cancelled { plan, .. } => plan,
    }
}

impl Row {
    fn apply_output(&mut self, index: usize, output: &OutputReport, ram_budget: u64) {
        self.report_index = Some(index);
        self.destination = Some(output_plan(output).destination.clone());
        let (status, reason, export, check_destination) = match output {
            OutputReport::Success(report) if report.verified => {
                self.image = report.proof_image_with_budget(ram_budget);
                if self.image.is_some() {
                    ("present", None, report.status, false)
                } else {
                    (
                        "unreadable",
                        Some("Die Prüfsumme der exportierten Datei fehlt.".into()),
                        report.status,
                        false,
                    )
                }
            }
            OutputReport::Success(report) => {
                let reason = match report.reason {
                    "destination_exists" => {
                        "Ziel war bereits belegt. Der Export hat die vorhandene Datei übersprungen."
                    }
                    "byte_limit_unmet" => "Das Dateigrößenlimit war unerreichbar.",
                    "larger_than_original" => "Die Variante wäre größer als das Original.",
                    "original_retained" => "Das Original wurde beibehalten.",
                    _ => "Für diese Variante wurde keine Datei geschrieben.",
                };
                (
                    "skipped",
                    Some(reason.to_owned()),
                    report.status,
                    report.reason == "destination_exists",
                )
            }
            OutputReport::Error {
                status, message, ..
            } => ("error", Some(message.clone()), *status, true),
            OutputReport::Cancelled { status, .. } => (
                "cancelled",
                Some("Der Export wurde abgebrochen.".into()),
                *status,
                true,
            ),
        };
        self.status = status;
        self.export_status = Some(export);
        self.reason = reason;
        self.check_destination = check_destination;
    }

    fn inspect(&mut self) {
        if let Some(image) = &self.image {
            if let Err(failure) = image.check_file() {
                self.status = failure.status;
                self.reason = Some(failure.message);
            }
        } else if self.check_destination
            && let Some(path) = &self.destination
            && let Err(error) = path.metadata()
        {
            let unavailable = if error.kind() == std::io::ErrorKind::NotFound {
                self.status = "missing";
                "Die Datei fehlt am Zielpfad.".to_owned()
            } else {
                self.status = "unreadable";
                format!("Zielpfad nicht lesbar: {error}")
            };
            self.reason = Some(format!(
                "{} {unavailable}",
                self.reason.as_deref().unwrap_or("")
            ));
        }
    }
}

#[derive(Serialize)]
pub(super) struct Page {
    total: usize,
    rows: Vec<Row>,
    variants: Vec<Variant>,
}

#[derive(Clone, Copy, serde::Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(super) enum Filter {
    #[default]
    All,
    Omitted,
    Missing,
}

impl Sheet {
    fn page(&self, offset: usize, limit: usize, variant: Option<usize>, filter: Filter) -> Page {
        let end = offset.saturating_add(limit);
        let mut page = Page {
            total: 0,
            rows: Vec::new(),
            variants: self.variants.clone(),
        };
        for row in &self.rows {
            if variant.is_some_and(|v| row.variant_index != v)
                || (filter == Filter::Omitted && row.status != "omitted")
            {
                continue;
            }
            if filter == Filter::Missing {
                if row.image.is_none() && !row.check_destination {
                    continue;
                }
                let mut row = row.clone();
                row.inspect();
                if row.status != "missing" {
                    continue;
                }
                if (offset..end).contains(&page.total) {
                    page.rows.push(row);
                }
            } else if (offset..end).contains(&page.total) {
                let mut row = row.clone();
                row.inspect();
                page.rows.push(row);
            }
            page.total += 1;
        }
        page
    }
}

fn current_sheet(state: &super::Session, id: u64) -> Result<&std::sync::Arc<Sheet>, &'static str> {
    if state.id != id || state.active.is_some() {
        return Err(STALE);
    }
    state.proof_sheet.as_ref().ok_or(STALE)
}

#[tauri::command]
pub(super) async fn proof_page(
    id: u64,
    offset: usize,
    limit: usize,
    variant_index: Option<usize>,
    filter: Option<Filter>,
    state: State<'_, SharedSession>,
) -> Result<Page, String> {
    if !(1..=48).contains(&limit) {
        return Err("Eine Seite des Prüfbogens umfasst 1 bis 48 Einträge.".into());
    }
    let sheet = current_sheet(&state.lock().unwrap(), id)?.clone();
    let page = tauri::async_runtime::spawn_blocking(move || {
        sheet.page(offset, limit, variant_index, filter.unwrap_or_default())
    })
    .await
    .map_err(|error| error.to_string())?;
    current_sheet(&state.lock().unwrap(), id)?;
    Ok(page)
}

#[tauri::command]
pub(super) async fn proof_image(
    id: u64,
    index: usize,
    state: State<'_, SharedSession>,
    reader: State<'_, tauri::async_runtime::Mutex<()>>,
) -> Result<tauri::ipc::Response, serde_json::Value> {
    let failure = |message: &str| serde_json::json!({"status":"unreadable","message": message});
    let _slot = reader.lock().await;
    let image = {
        let session = state.lock().unwrap();
        let sheet = current_sheet(&session, id).map_err(failure)?;
        sheet
            .rows
            .get(index)
            .and_then(|row| row.image.clone())
            .ok_or_else(|| failure("Für diesen Eintrag ist kein exportiertes Bild verfügbar."))?
    };
    let display = tauri::async_runtime::spawn_blocking(move || image.display_bytes())
        .await
        .map_err(|error| failure(&error.to_string()))?
        .map_err(|error| serde_json::json!(error))?;
    current_sheet(&state.lock().unwrap(), id).map_err(failure)?;
    Ok(tauri::ipc::Response::new(display))
}

#[cfg(test)]
mod tests {
    use super::*;
    use compression_core::{plan_recipe_files_with_diagnostics, run_job_with_output_digests};
    use std::{fs, sync::atomic::AtomicBool};

    #[test]
    fn keeps_recipe_and_file_order_and_finds_missing_rows_beyond_the_first_page()
    -> anyhow::Result<()> {
        let temp = tempfile::tempdir()?;
        let files = ["z.png", "a.png", "b.png"].map(|name| temp.path().join(name));
        let png = include_bytes!("../../../../../tests/fixtures/avif-astronaut.png");
        for path in &files {
            fs::write(path, png)?;
        }
        let recipe = serde_json::from_value(serde_json::json!({"schema_version":1,
        "outputs":[
            {"label":"Foto","when":{"source_formats":["jpg"]},"folder":"Fotos"},
            {"label":"Master","copy_original":true,"folder":"Master"}
        ]}))?;
        let context = ProofContext::new(&recipe, Some(&files));
        let cancel = AtomicBool::new(false);
        let target = temp.path().join("Export");
        fs::create_dir_all(target.join("Master"))?;
        let occupied = target.join("Master/a.png");
        fs::write(&occupied, b"Vorhanden")?;
        let plan =
            plan_recipe_files_with_diagnostics(recipe, &files, &target, &cancel, |_| {})?.unwrap();
        let report = run_job_with_output_digests(plan, &cancel, true, |_| {}, |_| {})?;
        let sheet = context.sheet(
            &report.outputs,
            &report.omitted_variants,
            report.performance.preview.limits.ram_budget_bytes,
        );
        let first = sheet.page(0, 3, None, Filter::All);
        assert_eq!(first.total, 6);
        assert_eq!(first.rows[0].source, files[0]);
        assert_eq!(
            first.rows[1]
                .image
                .as_ref()
                .unwrap()
                .display_bytes()
                .unwrap(),
            png
        );
        assert_eq!(sheet.page(0, 1, None, Filter::Missing).total, 0);
        let skipped = sheet.page(1, 1, Some(1), Filter::All);
        assert_eq!(
            (skipped.rows[0].index, skipped.rows[0].status),
            (3, "skipped")
        );
        let omitted = sheet.page(1, 1, Some(0), Filter::Omitted);
        assert_eq!(
            (
                omitted.total,
                omitted.rows[0].index,
                omitted.rows[0].label.as_deref()
            ),
            (3, 2, Some("Foto"))
        );
        assert_eq!(sheet.page(0, 1, Some(1), Filter::Omitted).total, 0);
        fs::remove_file(target.join("Master/b.png"))?;
        let missing = sheet.page(0, 1, Some(1), Filter::Missing);
        assert_eq!(
            (missing.total, missing.rows[0].index, missing.rows[0].status),
            (1, 5, "missing")
        );
        fs::remove_file(occupied)?;
        assert_eq!(sheet.page(1, 1, Some(1), Filter::Missing).rows[0].index, 5);
        assert!(sheet.page(usize::MAX, 1, None, Filter::All).rows.is_empty());
        let mut changed = png.to_vec();
        changed[20] ^= 1;
        fs::write(target.join("Master/z.png"), changed)?;
        assert_eq!(
            first.rows[1]
                .image
                .as_ref()
                .unwrap()
                .display_bytes()
                .unwrap_err()
                .status,
            "changed"
        );
        Ok(())
    }
}
