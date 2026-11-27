use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::io::Cursor;

pub const MAX_BYTES: usize = 128 * 1024 * 1024;

#[derive(PartialEq, Eq)]
pub struct Fingerprint {
    pub width: u32,
    pub height: u32,
    pub bit_depth: u8,
    pub color_type: png::ColorType,
    pixels: [u8; 32],
    metadata: [u8; 32],
}

// Hash every non-IDAT chunk verbatim, including its position before/after image data.
// This covers palette, transparency, ICC, EXIF and private chunks unknown to the codec.
fn metadata_hash(data: &[u8]) -> Result<[u8; 32]> {
    let mut chunks = data
        .strip_prefix(b"\x89PNG\r\n\x1a\n")
        .context("Keine PNG-Datei")?;
    let mut hash = Sha256::new();
    let mut saw_idat = false;
    while chunks.len() >= 12 {
        let length = u32::from_be_bytes(chunks[..4].try_into()?) as usize;
        ensure!(length <= chunks.len() - 12, "PNG-Chunk ist abgeschnitten");
        let (chunk, rest) = chunks.split_at(length + 12);
        let kind = &chunk[4..8];
        let crc = u32::from_be_bytes(chunk[8 + length..].try_into()?);
        ensure!(
            crc32fast::hash(&chunk[4..8 + length]) == crc,
            "PNG-Prüfsumme ungültig"
        );
        ensure!(
            !matches!(kind, b"acTL" | b"fcTL" | b"fdAT"),
            "Animierte PNGs werden noch nicht unterstützt"
        );
        if kind == b"IDAT" {
            if !saw_idat {
                hash.update(b"IDAT");
            }
            saw_idat = true;
        } else {
            hash.update(chunk);
        }
        if kind == b"IEND" {
            ensure!(
                rest.is_empty() && length == 0 && saw_idat,
                "Ungültiges PNG-Ende"
            );
            return Ok(hash.finalize().into());
        }
        chunks = rest;
    }
    anyhow::bail!("PNG-Ende fehlt")
}

pub fn inspect(data: &[u8]) -> Result<Fingerprint> {
    let metadata = metadata_hash(data)?;
    let mut decoder = png::Decoder::new(Cursor::new(data));
    decoder.set_limits(png::Limits { bytes: MAX_BYTES });
    decoder.ignore_checksums(false);
    decoder.set_transformations(png::Transformations::IDENTITY);
    let mut reader = decoder.read_info()?;
    let len = reader
        .output_buffer_size()
        .context("PNG-Abmessungen zu groß")?;
    ensure!(len <= MAX_BYTES, "Dekodiertes PNG überschreitet 128 MiB");
    let mut pixels = vec![0; len];
    let frame = reader.next_frame(&mut pixels)?;
    reader.finish()?;
    Ok(Fingerprint {
        width: frame.width,
        height: frame.height,
        bit_depth: frame.bit_depth as u8,
        color_type: frame.color_type,
        pixels: Sha256::digest(&pixels[..frame.buffer_size()]).into(),
        metadata,
    })
}
