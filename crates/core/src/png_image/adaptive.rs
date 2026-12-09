use super::{Fingerprint, SIGNATURE, optimize_level, palette, take_chunk};
use crate::Candidate;
use anyhow::Result;

// Limit extra pixel passes independently of the size of the compressed file.
pub(crate) const MAX_SEARCH_PIXELS: u64 = 4 * 1024 * 1024;
const MAX_FILTER_BYTES: u64 = 2 * 1024 * 1024;

fn image_data_size(bytes: &[u8]) -> Result<u64> {
    let mut chunks = &bytes[SIGNATURE.len()..];
    let mut size = 0;
    while !chunks.is_empty() {
        let chunk = take_chunk(&mut chunks)?;
        if &chunk[4..8] == b"IDAT" {
            size += (chunk.len() - 12) as u64;
        }
    }
    Ok(size)
}

fn worth_another_filter(image: &Fingerprint, compressed: u64) -> bool {
    let bits_per_row =
        u64::from(image.width) * image.color_type.samples() as u64 * u64::from(image.bit_depth);
    let scanlines = (bits_per_row.div_ceil(8) + 1) * u64::from(image.height);
    // Flat fills, contours and repeated patterns often benefit from a different
    // filter. Dense photographic data and tiny streams get the fast result.
    scanlines <= MAX_FILTER_BYTES && compressed >= 256 && compressed <= scanlines / 2
}

pub(super) fn optimize(source: &[u8], reference: &Fingerprint) -> Result<Candidate> {
    let fast = optimize_level(source, reference, 1)?;
    if u64::from(reference.width) * u64::from(reference.height) > MAX_SEARCH_PIXELS {
        return Ok(fast);
    }
    let best = match &fast {
        Candidate::Original(_) => source,
        Candidate::Smaller(bytes) | Candidate::Encoded(bytes) => bytes,
    };
    // IndexedImage stops as soon as it sees the 257th distinct RGBA value.
    // Quantization is never used; hidden RGB participates in the palette key.
    if let Some(indexed) = palette::search(source, best.len(), palette::Search::Quick)? {
        return Ok(Candidate::Smaller(indexed));
    }
    if worth_another_filter(reference, image_data_size(best)?)
        && let Candidate::Smaller(candidate) = optimize_level(source, reference, 2)?
        && candidate.len() < best.len()
    {
        return Ok(Candidate::Smaller(candidate));
    }
    Ok(fast)
}

#[cfg(test)]
mod tests {
    use super::*;
    use png::{BitDepth, ColorType};

    #[test]
    fn exact_palette_preserves_alpha_hidden_rgb_metadata_and_fast_size_bound() -> Result<()> {
        let colors = [
            [43, 107, 195, 0],
            [18, 185, 34, 0],
            [231, 82, 147, 1],
            [213, 71, 16, 255],
        ];
        let (width, height) = (127, 131);
        let mut pixels = Vec::new();
        let mut state = 17u32;
        for _ in 0..width * height {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            pixels.extend_from_slice(&colors[(state >> 30) as usize]);
        }
        let mut source = Vec::new();
        let mut encoder = png::Encoder::new(&mut source, width, height);
        encoder.set_color(ColorType::Rgba);
        encoder.set_depth(BitDepth::Eight);
        encoder.set_compression(png::Compression::NoCompression);
        encoder.add_text_chunk("Quelle".into(), "Testmuster".into())?;
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&pixels)?;
        writer.finish()?;
        let fingerprint = super::super::inspect(&source)?;
        let Candidate::Smaller(fast) = optimize_level(&source, &fingerprint, 1)? else {
            panic!("Das unkomprimierte Testbild muss kleiner werden");
        };
        let Candidate::Smaller(indexed) = optimize(&source, &fingerprint)? else {
            panic!("Exakte Palette erwartet");
        };
        assert!(indexed.len() < fast.len());
        let mut decoder = png::Decoder::new(std::io::Cursor::new(&indexed));
        decoder.set_transformations(png::Transformations::EXPAND);
        let mut reader = decoder.read_info()?;
        assert_eq!(reader.info().color_type, ColorType::Indexed);
        assert_eq!(reader.info().uncompressed_latin1_text[0].text, "Testmuster");
        let mut decoded = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut decoded)?;
        assert_eq!(decoded, pixels);
        let Candidate::Smaller(repeated) = optimize(&source, &fingerprint)? else {
            panic!("Wiederholung ergab keinen Kandidaten");
        };
        assert_eq!(repeated, indexed);
        Ok(())
    }
    #[test]
    fn more_than_256_hidden_colors_never_become_an_indexed_image() -> Result<()> {
        let mut pixels: Vec<u8> = (0..=255).flat_map(|x| [x, 0, 3, 0]).collect();
        pixels.extend_from_slice(&[0, 1, 3, 0]);
        let mut source = Vec::new();
        let mut encoder = png::Encoder::new(&mut source, 257, 1);
        encoder.set_color(ColorType::Rgba);
        encoder.set_depth(BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&pixels)?;
        writer.finish()?;
        let reference = super::super::inspect(&source)?;
        let result = match optimize(&source, &reference)? {
            Candidate::Original(_) => source,
            Candidate::Smaller(bytes) => bytes,
            Candidate::Encoded(_) => unreachable!(),
        };
        assert!(super::super::inspect(&result)? == reference);
        Ok(())
    }
}
