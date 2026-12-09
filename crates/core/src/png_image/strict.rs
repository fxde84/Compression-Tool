use super::{
    Fingerprint, MAX_BYTES, SIGNATURE, inspect, palette, permits_recompression, take_chunk,
    transplant_idat,
};
use crate::Candidate;
use anyhow::{Context, Result};
use flate2::read::ZlibDecoder;
use sha2::{Digest, Sha256};
use std::io::Read;

// Bound Zopfli by the inflated scanlines, not by the often tiny PNG file size.
const FILTER_BUDGET: usize = 2 * 1024 * 1024;

pub(super) fn encode_oxipng(source: &[u8], level: u8) -> Result<Vec<u8>> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(source));
    let info = decoder.read_header_info()?;
    // Each nonempty Adam7 pass adds a filter byte and can round a partial
    // byte up. Seven passes per row is a conservative upper bound.
    let row_bits = u64::from(info.width) * info.color_type.samples() as u64 * info.bit_depth as u64;
    let row_overhead = if info.interlaced { 14 } else { 1 };
    let stream_bytes = (row_bits.div_ceil(8) + row_overhead)
        .checked_mul(u64::from(info.height))
        .context("PNG-Filterdaten zu groß")?;
    if let Some(bytes) = crate::performance::large_png_weight(
        source.len() as u64,
        info.width,
        info.height,
        info.bit_depth as u8,
    ) {
        crate::performance::check_working_set(bytes)?;
    }
    let options = oxipng::Options {
        optimize_alpha: false,
        scale_16: false,
        bit_depth_reduction: false,
        color_type_reduction: false,
        palette_reduction: false,
        grayscale_reduction: false,
        interlace: None,
        strip: oxipng::StripChunks::None,
        max_decompressed_size: Some(usize::try_from(stream_bytes)?.max(MAX_BYTES)),
        ..oxipng::Options::from_preset(level)
    };
    Ok(oxipng::optimize_from_memory(source, &options)?)
}

pub(super) fn oxipng_candidate(source: &[u8], level: u8) -> Result<Option<Vec<u8>>> {
    let trial = encode_oxipng(source, level)?;
    if trial == source {
        return Ok(None);
    }
    transplant_idat(source, &trial)
}

// The source has already passed inspect(). The second bound also limits the
// buffer for pathological streams padded with arbitrarily many empty blocks.
fn filter_bytes(source: &[u8]) -> Result<Option<Vec<u8>>> {
    let mut chunks = source
        .strip_prefix(SIGNATURE)
        .context("PNG-Signatur fehlt")?;
    let header = take_chunk(&mut chunks)?;
    let width = u64::from(u32::from_be_bytes(header[8..12].try_into()?));
    let height = u64::from(u32::from_be_bytes(header[12..16].try_into()?));
    let channels = match header[17] {
        0 | 3 => 1,
        2 => 3,
        4 => 2,
        6 => 4,
        _ => anyhow::bail!("Ungültiger PNG-Farbtyp"),
    };
    let row = (width * channels * u64::from(header[16])).div_ceil(8) + 1;
    if row.saturating_mul(height) > FILTER_BUDGET as u64 {
        return Ok(None);
    }
    let mut idat = Vec::new();
    while !chunks.is_empty() {
        let chunk = take_chunk(&mut chunks)?;
        if &chunk[4..8] == b"IDAT" {
            let body = &chunk[8..chunk.len() - 4];
            if idat.len() + body.len() > 2 * FILTER_BUDGET {
                return Ok(None);
            }
            idat.extend_from_slice(body);
        }
    }
    let mut filtered = Vec::new();
    ZlibDecoder::new(idat.as_slice())
        .take(FILTER_BUDGET as u64 + 1)
        .read_to_end(&mut filtered)?;
    Ok((filtered.len() <= FILTER_BUDGET).then_some(filtered))
}

fn recompress(source: &[u8], filtered: &[u8]) -> Result<Option<Vec<u8>>> {
    let mut body = Vec::new();
    // Keep the 15-iteration search and zlib wrapper. A reader wrapper, also
    // used by Oxipng, prevents per-slice Read specialization changing blocks.
    zopfli::compress(
        zopfli::Options::default(),
        zopfli::Format::Zlib,
        Box::new(filtered),
        &mut body,
    )?;
    let mut remaining = &source[SIGNATURE.len()..];
    let mut output = SIGNATURE.to_vec();
    let mut written = false;
    while !remaining.is_empty() {
        let chunk = take_chunk(&mut remaining)?;
        if &chunk[4..8] == b"IDAT" {
            if !written {
                super::write_chunk(&mut output, b"IDAT", &body)?;
                written = true;
            }
        } else {
            output.extend_from_slice(chunk);
        }
    }
    Ok((output.len() < source.len()).then_some(output))
}

pub(super) fn zopfli_candidate(source: &[u8]) -> Result<Option<Vec<u8>>> {
    match filter_bytes(source)? {
        Some(data) => recompress(source, &data),
        None => Ok(None),
    }
}

pub(super) fn smallest(
    source: &[u8],
    reference: &Fingerprint,
    allow_palette: bool,
) -> Result<Candidate> {
    let mut chunks = &source[SIGNATURE.len()..];
    while !chunks.is_empty() {
        if !permits_recompression(&take_chunk(&mut chunks)?[4..8]) {
            return Ok(Candidate::Original("properties_changed"));
        }
    }
    let mut best: Option<Vec<u8>> = None;
    let mut retain = |trial: Vec<u8>| -> Result<()> {
        if trial.len() < best.as_ref().map_or(source.len(), Vec::len)
            && inspect(&trial)? == *reference
        {
            best = Some(trial);
        }
        Ok(())
    };
    let mut seen = Vec::with_capacity(3);
    if let Some(filtered) = filter_bytes(source)? {
        seen.push(Sha256::digest(&filtered));
        if let Some(trial) = recompress(source, &filtered)? {
            retain(trial)?;
        }
    }
    for level in [4, 1] {
        if level == 1 && seen.is_empty() {
            break;
        }
        if let Some(trial) = oxipng_candidate(source, level)? {
            if !seen.is_empty()
                && let Some(filtered) = filter_bytes(&trial)?
            {
                let digest = Sha256::digest(&filtered);
                if !seen.contains(&digest) {
                    seen.push(digest);
                    if let Some(repacked) = recompress(&trial, &filtered)? {
                        retain(repacked)?;
                    }
                }
            }
            retain(trial)?;
        }
    }
    if allow_palette
        && let Some(indexed) = palette::search(
            source,
            best.as_ref().map_or(source.len(), Vec::len),
            palette::Search::Full,
        )?
    {
        best = Some(indexed);
    }
    Ok(best.map_or(Candidate::Original("no_savings"), Candidate::Smaller))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zopfli_budget_uses_inflated_scanlines() -> Result<()> {
        for (height, fits) in [(1023, true), (1024, false)] {
            let mut bytes = Vec::new();
            let mut encoder = png::Encoder::new(&mut bytes, 512, height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header()?;
            writer.write_image_data(&vec![0; 512 * height as usize * 4])?;
            writer.finish()?;
            assert!(bytes.len() < FILTER_BUDGET / 10);
            assert_eq!(filter_bytes(&bytes)?.is_some(), fits);
        }
        Ok(())
    }
}
