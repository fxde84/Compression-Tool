//! Persistent evidence for a recipe delivery and a read-only, confirmable repair plan.
use crate::{
    JobPlan, JobReport, OriginalAction, OutputReport, Plan, job, originals, recipe::SourceReader,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::{BufReader, ErrorKind, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use tempfile::NamedTempFile;

mod check;
mod repair;
#[cfg(test)]
mod tests;
pub use check::check_file;
pub use repair::{repair_file, repair_file_cancellable};

pub const MANIFEST_NAME: &str = "bildlieferung.json";
const LOCK_NAME: &str = ".bildlieferung.lock";
// Bump the renderer revision when a change invalidates previously approved exports.
const CORE_VERSION: &str = concat!(env!("FX_VERSION"), "/1");

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeliveryManifest {
    pub schema_version: u32,
    pub output_root: PathBuf,
    pub entries: Vec<DeliveredOutput>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeliveredOutput {
    pub destination: PathBuf,
    pub source: PathBuf,
    pub archive_member: Option<String>,
    pub source_sha256: String,
    pub variant_sha256: String,
    pub core_version: String,
    pub output_sha256: Option<String>,
    pub omitted_reason: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub awaiting_publication: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryStatus {
    Valid,
    Missing,
    Damaged,
    Outdated,
    Untracked,
    Obsolete,
    Omitted,
}

impl DeliveryStatus {
    pub fn is_repairable(&self) -> bool {
        matches!(self, Self::Missing | Self::Damaged | Self::Outdated)
    }
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RepairEntry {
    pub destination: PathBuf,
    pub status: DeliveryStatus,
    pub observed_sha256: Option<String>,
    pub variant_sha256: Option<String>,
    pub source_sha256: Option<String>,
    pub source_identity_sha256: Option<String>,
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RepairPlan {
    pub schema_version: u32,
    pub manifest_sha256: String,
    pub entries: Vec<RepairEntry>,
}

#[derive(Debug, Default, Serialize)]
pub struct RepairResult {
    pub repaired: Vec<PathBuf>,
    pub written: Vec<PathBuf>,
    pub reverified: Vec<PathBuf>,
    pub omitted: Vec<PathBuf>,
}

fn fingerprint(value: &impl Serialize) -> Result<String> {
    Ok(format!("{:x}", Sha256::digest(serde_json::to_vec(value)?)))
}

pub fn variant_hash(plan: &Plan) -> Result<String> {
    // All effective encoder settings, including newly added serde fields, participate.
    // The destination is matched separately and occupancy changes immediately after export.
    let mut recipe = serde_json::to_value(plan)?;
    let fields = recipe.as_object_mut().context("Ausgabeplan fehlt")?;
    for key in [
        "source",
        "archive_member",
        "source_sha256",
        "destination",
        "destination_exists",
    ] {
        fields.remove(key);
    }
    if plan.preset == crate::Preset::WebpMaxLossless {
        fields.insert(
            "webp_candidates".into(),
            serde_json::to_value(crate::webp_image::SETTINGS)?,
        );
    }
    fingerprint(&recipe)
}

fn safe_relative(path: &Path) -> bool {
    !path.as_os_str().is_empty() && path.components().all(|c| matches!(c, Component::Normal(_)))
}

fn relative_destination(root: &Path, path: &Path) -> Result<PathBuf> {
    ensure!(path.is_absolute(), "Lieferziel muss absolut sein");
    let mut tail = Vec::new();
    for ancestor in path.ancestors() {
        if job::path_key(ancestor)? == root {
            let relative: PathBuf = tail.into_iter().rev().collect();
            ensure!(safe_relative(&relative), "Ungültiger relativer Lieferpfad");
            ensure!(
                job::path_key(path)?.starts_with(root),
                "Lieferziel außerhalb des Ausgabeordners"
            );
            return Ok(relative);
        }
        check_node(ancestor)?;
        tail.push(
            ancestor
                .file_name()
                .context("Lieferziel außerhalb des Ausgabeordners")?,
        );
    }
    anyhow::bail!("Lieferziel außerhalb des Ausgabeordners")
}

fn check_node(path: &Path) -> Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            #[cfg(windows)]
            let redirected = {
                use std::os::windows::fs::MetadataExt;
                meta.file_attributes() & 0x400 != 0
            };
            #[cfg(not(windows))]
            let redirected = meta.file_type().is_symlink();
            ensure!(
                !redirected,
                "Lieferpfad wurde umgeleitet: {}",
                path.display()
            );
            Ok(Some(meta))
        }
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("Lieferpfad prüfen: {}", path.display())),
    }
}

fn file_hash(path: &Path) -> Result<Option<String>> {
    let Some(meta) = check_node(path)? else {
        return Ok(None);
    };
    ensure!(
        meta.is_file(),
        "Lieferziel ist keine reguläre Datei: {}",
        path.display()
    );
    Ok(Some(format!(
        "{:x}",
        originals::file_digest(&File::open(path)?)?
    )))
}

fn check_location(path: &Path, root: &Path) -> Result<()> {
    ensure!(
        path.is_absolute() && path.file_name().is_some() && crate::extension(path) == "json",
        "Liefermanifest benötigt einen absoluten JSON-Dateipfad"
    );
    ensure!(
        job::path_key(path.parent().context("Manifestordner fehlt")?)? == root,
        "Liefermanifest muss direkt im gewählten Ausgabeordner liegen"
    );
    if let Some(meta) = check_node(path)? {
        ensure!(meta.is_file(), "Manifestpfad ist keine Datei");
    }
    Ok(())
}

fn plan_root(plan: &JobPlan) -> Result<&Path> {
    ensure!(plan.schema_version == 1, "Unbekannte Planversion");
    let root = plan
        .output_root
        .as_deref()
        .context("Lieferprüfung benötigt einen Rezeptplan mit Ausgabeordner")?;
    ensure!(
        plan.inputs
            .iter()
            .all(|i| i.original_action == OriginalAction::Keep),
        "Lieferprüfung benötigt die Originalaktion Behalten"
    );
    job::check_plan_paths(plan)?;
    Ok(root)
}

fn named_paths(path: &Path, plan: &JobPlan) -> Result<()> {
    let root = plan_root(plan)?;
    check_location(path, root)?;
    let manifest = job::path_key(path)?;
    let lock = job::path_key(&root.join(LOCK_NAME))?;
    for input in &plan.inputs {
        for p in &input.outputs {
            let destination = job::path_key(&p.destination)?;
            let source = job::path_key(&p.source)?;
            ensure!(
                destination != manifest
                    && destination != lock
                    && source != manifest
                    && source != lock,
                "Liefermanifest kollidiert mit Quelle oder Ausgabe"
            );
            relative_destination(root, &p.destination)?;
        }
    }
    Ok(())
}

pub fn validate_manifest_export(path: &Path, plan: &JobPlan) -> Result<()> {
    named_paths(path, plan)?;
    ensure!(
        check_node(path)?.is_none(),
        "Liefermanifest existiert bereits: {}",
        path.display()
    );
    Ok(())
}

fn lock(root: &Path) -> Result<File> {
    let file = root.join(LOCK_NAME);
    if let Some(meta) = check_node(&file)? {
        ensure!(meta.is_file(), "Ungültige Sperrdatei für Lieferungen");
    }
    let guard = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(file)?;
    guard
        .try_lock()
        .context("Eine andere Lieferprüfung oder Reparatur verwendet den Ausgabeordner")?;
    Ok(guard)
}

fn persist(path: &Path, value: &DeliveryManifest, create: bool) -> Result<()> {
    let mut file = NamedTempFile::new_in(path.parent().context("Manifestordner fehlt")?)?;
    serde_json::to_writer_pretty(&mut file, value)?;
    writeln!(file)?;
    file.as_file().sync_all()?;
    if create {
        file.persist_noclobber(path)?;
    } else {
        file.persist(path)?;
    }
    Ok(())
}

fn delivered(
    relative: PathBuf,
    p: &Plan,
    digest: Option<String>,
    reason: Option<&str>,
) -> Result<DeliveredOutput> {
    Ok(DeliveredOutput {
        destination: relative,
        source: p.source.clone(),
        archive_member: p.archive_member.clone(),
        source_sha256: p.source_sha256.clone(),
        core_version: CORE_VERSION.into(),
        variant_sha256: variant_hash(p)?,
        output_sha256: digest,
        omitted_reason: reason.map(str::to_owned),
        awaiting_publication: false,
    })
}

pub fn create_manifest(
    path: &Path,
    output_root: &Path,
    report: &JobReport,
) -> Result<DeliveryManifest> {
    ensure!(
        report.status == "completed" && report.original_actions.is_empty(),
        "Liefermanifest benötigt einen abgeschlossenen Export mit erhaltenen Originalen"
    );
    let root = job::path_key(output_root)?;
    check_location(path, &root)?;
    fs::create_dir_all(&root)?;
    let _guard = lock(&root)?;
    ensure!(
        check_node(path)?.is_none(),
        "Liefermanifest existiert bereits"
    );
    let mut entries = Vec::new();
    for row in &report.outputs {
        let OutputReport::Success(row) = row else {
            anyhow::bail!("Lieferexport enthält Fehler")
        };
        let p = &row.plan;
        let relative = relative_destination(&root, &p.destination)?;
        ensure!(
            job::path_key(path)? != job::path_key(&p.destination)?
                && job::path_key(&p.destination)? != root.join(LOCK_NAME),
            "Liefermanifest kollidiert mit Ausgabe"
        );
        let (digest, reason) = if row.verified {
            let digest = format!(
                "{:x}",
                sha2::digest::Output::<Sha256>::from(
                    row.output_digest.context("Export ohne Ausgabeprüfsummen")?
                )
            );
            ensure!(
                file_hash(&p.destination)?.as_ref() == Some(&digest),
                "Lieferdatei seit Export geändert: {}",
                relative.display()
            );
            (Some(digest), None)
        } else if matches!(row.reason, "larger_than_original" | "byte_limit_unmet") {
            (None, Some(row.reason))
        } else if row.reason == "destination_exists" {
            // An occupied target was never written or verified by this export.
            continue;
        } else {
            anyhow::bail!("Ausgabe ohne Prüfnachweis: {}", relative.display())
        };
        entries.push(delivered(relative, p, digest, reason)?);
    }
    let manifest = DeliveryManifest {
        schema_version: 1,
        output_root: root,
        entries,
    };
    persist(path, &manifest, true)?;
    Ok(manifest)
}
