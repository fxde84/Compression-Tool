use crate::{Candidate, Preset, png_image::MAX_BYTES};
use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};
use turbojpeg::{Colorspace, Transform};

pub struct Fingerprint {
    pub width: u32,
    pub height: u32,
    pub colorspace: Colorspace,
    progressive: bool,
    metadata: [u8; 32],
    coefficients: [u8; 32],
}

// Read marker boundaries even between progressive scans. A byte-stuffed FF or
// restart marker inside entropy data does not introduce a metadata segment.
fn scan_markers(data: &[u8]) -> Result<[u8; 32]> {
    let mut rest = data
        .strip_prefix(&[0xff, 0xd8])
        .context("JPEG-Signatur fehlt")?;
    let mut hash = Sha256::new();
    let mut frame = false;
    let mut scans = 0;
    let mut entropy = false;
    loop {
        if entropy {
            let offset = rest
                .iter()
                .position(|&b| b == 0xff)
                .context("JPEG-Ende fehlt")?;
            rest = &rest[offset..];
        }
        ensure!(rest.first() == Some(&0xff), "Ungültiger JPEG-Marker");
        let marker = rest
            .iter()
            .position(|&b| b != 0xff)
            .context("JPEG-Marker abgeschnitten")?;
        let code = rest[marker];
        rest = &rest[marker + 1..];
        if entropy && matches!(code, 0x00 | 0xd0..=0xd7) {
            continue;
        }
        entropy = false;
        if code == 0xd9 {
            ensure!(
                frame && scans > 0 && rest.is_empty(),
                "Unvollständiges JPEG oder zusätzliche Daten nach dem Bildende"
            );
            return Ok(hash.finalize().into());
        }
        let length = usize::from(u16::from_be_bytes(
            rest.get(..2).context("JPEG-Segment fehlt")?.try_into()?,
        ));
        ensure!(
            length >= 2 && length <= rest.len(),
            "JPEG-Segment abgeschnitten"
        );
        let (segment, next) = rest.split_at(length);
        rest = next;
        let body = &segment[2..];
        match code {
            0xc0..=0xc2 => {
                ensure!(
                    !frame && body.len() >= 6 && body[0] == 8,
                    "Nur Einzelbilder mit 8-Bit-DCT werden unterstützt"
                );
                let channels = usize::from(body[5]);
                ensure!(
                    matches!(channels, 1 | 3 | 4) && body.len() == 6 + 3 * channels,
                    "Ungültige JPEG-Komponenten"
                );
                let height = usize::from(u16::from_be_bytes(body[1..3].try_into()?));
                let width = usize::from(u16::from_be_bytes(body[3..5].try_into()?));
                ensure!(
                    width > 0 && height > 0 && width * height <= MAX_BYTES / channels,
                    "JPEG-Abmessungen überschreiten das Pixelpufferlimit"
                );
                hash.update(body); // includes component IDs, sampling and quantization table selectors
                frame = true;
            }
            0xe0..=0xef | 0xfe => {
                ensure!(
                    !(code == 0xe2 && body.starts_with(b"MPF\0")),
                    "Mehrbild-JPEG wird nicht unterstützt"
                );
                ensure!(
                    !(code == 0xeb && body.starts_with(b"JP")),
                    "JPEG mit JUMBF-Container wird nicht unterstützt"
                );
                hash.update([code]);
                hash.update(segment);
            }
            0xda => {
                ensure!(frame && scans < 100, "Ungültige oder zu viele JPEG-Scans");
                scans += 1;
                entropy = true;
            }
            0xc4 | 0xdb | 0xdd => {} // Huffman tables, quantization tables, restart interval
            _ => bail!("Nicht unterstützter JPEG-Marker FF{code:02X}"),
        }
    }
}

fn transcode(data: &[u8], progressive: bool, copy_metadata: bool) -> Result<turbojpeg::OwnedBuf> {
    let mut transform = Transform::default();
    transform.optimize = true;
    transform.progressive = progressive;
    transform.copy_none = !copy_metadata;
    Ok(turbojpeg::transform(&transform, data)?)
}

pub fn inspect(data: &[u8]) -> Result<Fingerprint> {
    let metadata = scan_markers(data)?;
    let header = turbojpeg::read_header(data)?;
    // A fixed sequential, optimized serialization gives the same byte stream
    // for the same quantized blocks, quantization tables and component layout.
    let normalized = transcode(data, false, false)?;
    Ok(Fingerprint {
        width: header.width.try_into()?,
        height: header.height.try_into()?,
        colorspace: header.colorspace,
        progressive: header.is_progressive,
        metadata,
        coefficients: Sha256::digest(&*normalized).into(),
    })
}

pub fn optimize(data: &[u8], reference: &Fingerprint, preset: Preset) -> Result<Candidate> {
    let mut best = Candidate::Original("no_savings");
    let mut best_len = data.len();
    let modes = [reference.progressive, !reference.progressive];
    let count = if preset == Preset::Thorough { 2 } else { 1 };
    for &progressive in &modes[..count] {
        let output = transcode(data, progressive, true)?;
        if output.len() >= best_len {
            continue;
        }
        let actual = inspect(&output)?;
        if actual.metadata == reference.metadata
            && actual.colorspace == reference.colorspace
            && actual.coefficients == reference.coefficients
        {
            best_len = output.len();
            best = Candidate::Smaller(output.to_vec());
        } else if matches!(best, Candidate::Original(_)) {
            best = Candidate::Original("properties_changed");
        }
    }
    Ok(best)
}
