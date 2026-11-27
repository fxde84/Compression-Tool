mod jpeg_image;
mod png_image;

use anyhow::{Context, Result, ensure};
use png_image::MAX_BYTES;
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
    OptimizeJpegLossless,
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

pub(crate) enum Candidate {
    Original(&'static str),
    Smaller(Vec<u8>),
}

enum Reference {
    Png(png_image::Fingerprint),
    Jpeg(jpeg_image::Fingerprint),
}

pub struct Prepared {
    plan: Plan,
    source_bytes: Vec<u8>,
    reference: Reference,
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
    let (reference, operation, width, height, bit_depth, color_type) = if source_bytes
        .starts_with(&[0xff, 0xd8])
    {
        let image = jpeg_image::inspect(&source_bytes)?;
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
        let image = png_image::inspect(&source_bytes)?;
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
                operation == Operation::OptimizeJpegLossless,
                "JPEG-Ziel erfordert eine JPEG-Quelle"
            ),
            "png" => ensure!(
                operation == Operation::OptimizePngLossless,
                "PNG-Ziel erfordert eine PNG-Quelle"
            ),
            "webp" => anyhow::bail!("WebP-Ausgabe wird noch nicht unterstützt"),
            _ => (),
        }
    }
    let plan = Plan {
        schema_version: 1,
        operation,
        source,
        destination,
        preset,
        source_sha256: format!("{:x}", Sha256::digest(&source_bytes)),
        input_bytes: source_bytes.len(),
        width,
        height,
        bit_depth,
        color_type,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub jpeg_scan_mode: Option<&'static str>,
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
        jpeg_scan_mode: None,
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
    let candidate = match &reference {
        Reference::Png(image) => png_image::optimize(&source_bytes, image, plan.preset)?,
        Reference::Jpeg(image) => jpeg_image::optimize(&source_bytes, image, plan.preset)?,
    };
    let (bytes, reason) = match &candidate {
        Candidate::Smaller(bytes) => (bytes, "smaller_verified"),
        Candidate::Original(reason) => (&source_bytes, *reason),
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
        jpeg_scan_mode,
        plan,
    })
}
