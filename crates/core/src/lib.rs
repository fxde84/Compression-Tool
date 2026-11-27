mod png_image;

use anyhow::{Context, Result, ensure};
use png_image::{Fingerprint, MAX_BYTES, inspect};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use tempfile::NamedTempFile;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Preset {
    Fast,
    Thorough,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Operation {
    OptimizePngLossless,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub schema_version: u32,
    pub operation: Operation,
    pub source: PathBuf,
    pub destination: PathBuf,
    pub preset: Preset,
    pub source_sha256: String,
    pub input_bytes: usize,
    pub width: u32,
    pub height: u32,
    pub bit_depth: u8,
    pub color_type: String,
    pub destination_exists: bool,
}

pub struct Prepared {
    plan: Plan,
    source_bytes: Vec<u8>,
    reference: Fingerprint,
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
    let source = std::path::absolute(source)?;
    let destination = std::path::absolute(destination)?;
    let destination_exists = entry_exists(&destination)?;
    ensure!(
        source != destination
            && !(destination_exists
                && fs::canonicalize(&source)?
                    == fs::canonicalize(&destination).unwrap_or_default()),
        "Quelle und Ziel bezeichnen dieselbe Datei"
    );
    ensure!(destination.file_name().is_some(), "Zieldateiname fehlt");
    let file =
        File::open(&source).with_context(|| format!("Quelle öffnen: {}", source.display()))?;
    let metadata = file.metadata()?;
    ensure!(metadata.is_file(), "Quelle ist keine reguläre Datei");
    ensure!(
        metadata.len() <= MAX_BYTES as u64,
        "Quelldatei überschreitet 128 MiB"
    );
    let mut source_bytes = Vec::with_capacity(metadata.len() as usize);
    file.take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut source_bytes)?;
    ensure!(
        source_bytes.len() <= MAX_BYTES,
        "Quelldatei überschreitet 128 MiB"
    );
    let reference = inspect(&source_bytes)?;
    let plan = Plan {
        schema_version: 1,
        operation: Operation::OptimizePngLossless,
        source,
        destination,
        preset,
        source_sha256: format!("{:x}", Sha256::digest(&source_bytes)),
        input_bytes: source_bytes.len(),
        width: reference.width,
        height: reference.height,
        bit_depth: reference.bit_depth,
        color_type: format!("{:?}", reference.color_type),
        destination_exists,
    };
    Ok(Prepared {
        plan,
        source_bytes,
        reference,
    })
}

pub fn reopen(plan: Plan) -> Result<Prepared> {
    ensure!(plan.schema_version == 1, "Unbekannte Planversion");
    ensure!(
        plan.source.is_absolute() && plan.destination.is_absolute(),
        "Plan benötigt absolute Pfade"
    );
    let job = prepare(&plan.source, &plan.destination, plan.preset)?;
    // A newly occupied destination must use the normal skip policy. A formerly
    // occupied destination becoming free changes the planned action and needs a new plan.
    ensure!(
        !plan.destination_exists || job.plan.destination_exists,
        "Ziel wurde entfernt. Auftrag neu planen"
    );
    let expected = Plan {
        destination_exists: job.plan.destination_exists,
        ..plan
    };
    ensure!(
        job.plan == expected,
        "Quelle oder Plandaten geändert. Auftrag neu planen"
    );
    Ok(job)
}

#[derive(Serialize)]
pub struct Report {
    pub schema_version: u32,
    pub plan: Plan,
    pub status: &'static str,
    pub reason: &'static str,
    pub output_bytes: Option<usize>,
    pub saved_bytes: Option<usize>,
    pub verified: bool,
}

fn skipped(plan: Plan) -> Report {
    Report {
        schema_version: 1,
        plan,
        status: "skipped",
        reason: "destination_exists",
        output_bytes: None,
        saved_bytes: None,
        verified: false,
    }
}

pub fn run(job: Prepared) -> Result<Report> {
    let Prepared {
        plan,
        source_bytes,
        reference,
    } = job;
    if plan.destination_exists || entry_exists(&plan.destination)? {
        return Ok(skipped(plan));
    }
    let level = match plan.preset {
        Preset::Fast => 1,
        Preset::Thorough => 4,
    };
    let options = oxipng::Options {
        optimize_alpha: false,
        scale_16: false,
        bit_depth_reduction: false,
        color_type_reduction: false,
        palette_reduction: false,
        grayscale_reduction: false,
        interlace: None,
        strip: oxipng::StripChunks::None,
        max_decompressed_size: Some(MAX_BYTES),
        ..oxipng::Options::from_preset(level)
    };
    let candidate = oxipng::optimize_from_memory(&source_bytes, &options)?;
    let reconstructed = if candidate != source_bytes {
        png_image::transplant_idat(&source_bytes, &candidate)?
    } else {
        None
    };
    let (bytes, reason) = if candidate == source_bytes {
        (&source_bytes, "no_savings")
    } else {
        match reconstructed.as_ref() {
            Some(png) if png.len() >= source_bytes.len() => (&source_bytes, "no_savings"),
            Some(png) if inspect(png)? == reference => (png, "smaller_verified"),
            _ => (&source_bytes, "properties_changed"),
        }
    };
    let parent = plan.destination.parent().context("Zielordner fehlt")?;
    fs::create_dir_all(parent)?;
    let mut temp = NamedTempFile::new_in(parent)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    match temp.persist_noclobber(&plan.destination) {
        Ok(_) => (),
        Err(e) if e.error.kind() == ErrorKind::AlreadyExists => return Ok(skipped(plan)),
        Err(e) => return Err(e.into()),
    }
    Ok(Report {
        schema_version: 1,
        status: if reason == "smaller_verified" {
            "optimized"
        } else {
            "original_copied"
        },
        reason,
        output_bytes: Some(bytes.len()),
        saved_bytes: Some(plan.input_bytes - bytes.len()),
        verified: true,
        plan,
    })
}
