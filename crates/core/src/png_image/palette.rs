use super::{MAX_BYTES, SIGNATURE, strict, take_chunk};
use anyhow::{Context, Result, ensure};
use png::{BitDepth, ColorType};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, io::Cursor};

fn chunks(data: &[u8]) -> Result<impl Iterator<Item = Result<&[u8]>>> {
    let mut rest = data.strip_prefix(SIGNATURE).context("PNG-Signatur fehlt")?;
    Ok(std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let chunk = take_chunk(&mut rest);
        if chunk.is_err() {
            rest = &[];
        }
        Some(chunk)
    }))
}

// Keep all independent chunks verbatim, including their order on either side of IDAT.
// bKGD, hIST and sBIT, for example, refer to the source palette or color representation.
fn metadata(data: &[u8]) -> Result<Option<(usize, [u8; 32])>> {
    let mut hash = Sha256::new();
    let mut length = 0;
    let mut indexed = false;
    let mut saw_data = false;
    for chunk in chunks(data)? {
        let chunk = chunk?;
        let kind = &chunk[4..8];
        match kind {
            b"IHDR" => {
                ensure!(chunk.len() == 25, "Ungültiger PNG-Header");
                let (depth, color) = (chunk[16], chunk[17]);
                indexed = color == 3;
                if !matches!((color, depth), (2 | 6, 8) | (3, 1 | 2 | 4 | 8)) || chunk[20] != 0 {
                    return Ok(None);
                }
            }
            // A suggested palette in a truecolor PNG is separate metadata.
            b"PLTE" if !indexed => return Ok(None),
            b"PLTE" | b"tRNS" | b"IEND" => (),
            b"IDAT" => {
                if !saw_data {
                    hash.update(b"IDAT");
                    saw_data = true;
                }
            }
            _ => {
                // PNG's safe-to-copy bit explicitly allows an ancillary chunk to accompany
                // changed critical chunks. Also retain known color-independent ancillary data.
                if !(kind[0].is_ascii_lowercase() && kind[3].is_ascii_lowercase())
                    && !matches!(
                        kind,
                        b"cHRM"
                            | b"gAMA"
                            | b"iCCP"
                            | b"sRGB"
                            | b"cICP"
                            | b"cLLI"
                            | b"mDCV"
                            | b"pHYs"
                            | b"sPLT"
                            | b"tIME"
                    )
                {
                    return Ok(None);
                }
                hash.update(chunk);
                length += chunk.len();
            }
        }
    }
    Ok(Some((length, hash.finalize().into())))
}

fn reader(data: &[u8]) -> Result<png::Reader<Cursor<&[u8]>>> {
    let mut decoder = png::Decoder::new(Cursor::new(data));
    decoder.set_limits(png::Limits { bytes: MAX_BYTES });
    decoder.ignore_checksums(false);
    decoder.set_ignore_iccp_chunk(true);
    decoder.set_ignore_text_chunk(true);
    decoder.set_transformations(png::Transformations::ALPHA | png::Transformations::EXPAND);
    Ok(decoder.read_info()?)
}

struct IndexedImage {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
    colors: Vec<[u8; 4]>,
    counts: Vec<u32>,
}

impl IndexedImage {
    fn read(data: &[u8]) -> Result<Option<Self>> {
        let mut reader = reader(data)?;
        let (width, height) = reader.info().size();
        let has_rgb_key =
            reader.info().color_type == ColorType::Rgb && reader.info().trns.is_some();
        if reader.output_color_type() != (ColorType::Rgba, BitDepth::Eight)
            || u64::from(width) * u64::from(height) > (MAX_BYTES / 4) as u64
        {
            return Ok(None);
        }
        let mut colors = Vec::new();
        let mut counts = Vec::new();
        let mut lookup = HashMap::new();
        let mut pixels = Vec::new();
        while let Some(row) = reader.next_row()? {
            for rgba in row.data().chunks_exact(4) {
                let color: [u8; 4] = rgba.try_into()?;
                let index = match lookup.get(&color) {
                    Some(&index) => index,
                    None => {
                        let Ok(index) = u8::try_from(colors.len()) else {
                            return Ok(None);
                        };
                        colors.push(color);
                        counts.push(0);
                        lookup.insert(color, index);
                        index
                    }
                };
                counts[usize::from(index)] += 1;
                pixels.push(index);
            }
        }
        reader.finish()?;
        // An unused truecolor transparency key has no representative among the samples.
        // Retain the strict container rather than discarding that declared color.
        if has_rgb_key && colors.iter().all(|color| color[3] != 0) {
            return Ok(None);
        }
        Ok(Some(Self {
            width,
            height,
            pixels,
            colors,
            counts,
        }))
    }

    fn orders(&self, extended: bool) -> Vec<Vec<usize>> {
        let first = (0..self.colors.len()).collect::<Vec<_>>();
        let mut alpha = first.clone();
        alpha.sort_by_key(|&i| (self.colors[i][3], self.colors[i]));
        let mut orders = vec![first, alpha];
        if extended {
            let mut frequency = orders[0].clone();
            frequency.sort_by_key(|&i| (std::cmp::Reverse(self.counts[i]), self.colors[i]));
            let mut rgba = orders[0].clone();
            rgba.sort_by_key(|&i| self.colors[i]);
            orders.extend([frequency, rgba]);
        }
        let mut distinct = Vec::new();
        for order in orders {
            if !distinct.contains(&order) {
                distinct.push(order);
            }
        }
        distinct
    }

    fn encode(&self, order: &[usize], depth: BitDepth) -> Result<Vec<u8>> {
        let mut palette = Vec::with_capacity(order.len() * 3);
        let mut alpha = Vec::with_capacity(order.len());
        let mut mapping = [0; 256];
        for (index, &old) in order.iter().enumerate() {
            mapping[old] = index as u8;
            palette.extend_from_slice(&self.colors[old][..3]);
            alpha.push(self.colors[old][3]);
        }
        let bits = depth as usize;
        let width = self.width as usize;
        let stride = (width * bits).div_ceil(8);
        let mut packed = vec![0; stride * self.height as usize];
        for (row, output) in self
            .pixels
            .chunks_exact(width)
            .zip(packed.chunks_exact_mut(stride))
        {
            for (x, &old) in row.iter().enumerate() {
                let offset = x * bits;
                output[offset / 8] |= mapping[usize::from(old)] << (8 - bits - offset % 8);
            }
        }
        let mut bytes = Vec::new();
        let mut png = png::Encoder::new(&mut bytes, self.width, self.height);
        png.set_color(ColorType::Indexed);
        png.set_depth(depth);
        png.set_palette(palette);
        if let Some(last) = alpha.iter().rposition(|&a| a != 255) {
            alpha.truncate(last + 1);
            png.set_trns(alpha);
        }
        png.set_filter(png::Filter::NoFilter);
        let mut writer = png.write_header()?;
        writer.write_image_data(&packed)?;
        writer.finish()?;
        Ok(bytes)
    }

    fn matches(&self, bytes: &[u8]) -> Result<bool> {
        let mut result = reader(bytes)?;
        if result.info().size() != (self.width, self.height)
            || result.output_color_type() != (ColorType::Rgba, BitDepth::Eight)
        {
            return Ok(false);
        }
        for expected in self.pixels.chunks_exact(self.width as usize) {
            let Some(row) = result.next_row()? else {
                return Ok(false);
            };
            if row.data().len() != expected.len() * 4
                || !row
                    .data()
                    .chunks_exact(4)
                    .zip(expected)
                    .all(|(rgba, &index)| rgba == self.colors[usize::from(index)])
            {
                return Ok(false);
            }
        }
        let finished = result.next_row()?.is_none();
        result.finish()?;
        Ok(finished)
    }
}

// In indexed sources preserve PLTE/tRNS positions. In truecolor sources even a
// profile after the old tRNS must precede the new PLTE, so insert both before IDAT.
fn restore_metadata(source: &[u8], encoded: &[u8]) -> Result<Vec<u8>> {
    let mut header = None;
    let mut palette = None;
    let mut transparency = &[][..];
    let mut idats = Vec::new();
    for chunk in chunks(encoded)? {
        let chunk = chunk?;
        match &chunk[4..8] {
            b"IHDR" => header = Some(chunk),
            b"PLTE" => palette = Some(chunk),
            b"tRNS" => transparency = chunk,
            b"IDAT" => idats.push(chunk),
            _ => (),
        }
    }
    let mut add_palette = Some(palette.context("PNG-Kandidat ohne Palette")?);
    let mut result = SIGNATURE.to_vec();
    for chunk in chunks(source)? {
        let chunk = chunk?;
        match &chunk[4..8] {
            b"IHDR" => result.extend_from_slice(header.context("PNG-Kandidat ohne Header")?),
            b"PLTE" => {
                result.extend_from_slice(add_palette.take().context("Doppelte PNG-Palette")?)
            }
            b"tRNS" => {
                if add_palette.is_none() {
                    result.extend_from_slice(transparency);
                }
            }
            b"IDAT" => {
                if let Some(palette) = add_palette.take() {
                    result.extend_from_slice(palette);
                    result.extend_from_slice(transparency);
                }
                for idat in idats.drain(..) {
                    result.extend_from_slice(idat);
                }
            }
            _ => result.extend_from_slice(chunk),
        }
    }
    Ok(result)
}

fn shortlist(best: &mut Vec<Vec<u8>>, bytes: Vec<u8>, limit: usize) {
    if best.contains(&bytes) {
        return;
    }
    let rank = best.partition_point(|v| v.len() <= bytes.len());
    if rank < limit {
        best.insert(rank, bytes);
        best.truncate(limit);
    }
}

fn full_search(
    image: &IndexedImage,
    compact: BitDepth,
    mut bound: usize,
) -> Result<Option<Vec<u8>>> {
    // On larger images limit full compression trials and retained candidate buffers.
    let extended = image.pixels.len() <= 512 * 1024;
    let mut depths = vec![compact];
    if extended && compact != BitDepth::Eight {
        depths.push(BitDepth::Eight);
    }
    let limit = if extended { 6 } else { 1 };
    let mut best = Vec::new();
    for order in image.orders(extended) {
        for &depth in &depths {
            let bytes = image.encode(&order, depth)?;
            if let Some(optimized) = strict::oxipng_candidate(&bytes, 4)? {
                shortlist(&mut best, optimized, limit);
            }
            shortlist(&mut best, bytes, limit);
        }
    }
    let mut winner = None;
    for bytes in best {
        let bytes = strict::zopfli_candidate(&bytes)?.unwrap_or(bytes);
        if bytes.len() < bound {
            bound = bytes.len();
            winner = Some(bytes);
        }
    }
    Ok(winner)
}

fn quick_search(image: &IndexedImage, compact: BitDepth) -> Result<Vec<u8>> {
    // First-seen color order keeps neighboring runs together. Move opaque colors
    // to the end so trailing 255 values need no transparency table entries.
    let mut order: Vec<_> = (0..image.colors.len()).collect();
    order.sort_by_key(|&index| image.colors[index][3] == 255);
    let bytes = image.encode(&order, compact)?;
    Ok(strict::oxipng_candidate(&bytes, 1)?
        .filter(|trial| trial.len() < bytes.len())
        .unwrap_or(bytes))
}

pub(super) enum Search {
    Quick,
    Full,
}

pub(super) fn search(source: &[u8], best_len: usize, search: Search) -> Result<Option<Vec<u8>>> {
    let Some((overhead, expected_metadata)) = metadata(source)? else {
        return Ok(None);
    };
    let Some(image) = IndexedImage::read(source)? else {
        return Ok(None);
    };
    let compact = match image.colors.len() {
        0..=2 => BitDepth::One,
        3..=4 => BitDepth::Two,
        5..=16 => BitDepth::Four,
        _ => BitDepth::Eight,
    };
    let bound = best_len.saturating_sub(overhead);
    let winner = match search {
        Search::Quick => Some(quick_search(&image, compact)?).filter(|v| v.len() < bound),
        Search::Full => full_search(&image, compact, bound)?,
    };
    let Some(winner) = winner else {
        return Ok(None);
    };
    let candidate = restore_metadata(source, &winner)?;
    if candidate.len() >= best_len
        || metadata(&candidate)? != Some((overhead, expected_metadata))
        || !image.matches(&candidate)?
    {
        return Ok(None);
    }
    Ok(Some(candidate))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add_chunk(source: &[u8], kind: &[u8; 4], bytes: &[u8], before: &[u8; 4]) -> Result<Vec<u8>> {
        let mut result = SIGNATURE.to_vec();
        let mut inserted = false;
        for chunk in chunks(source)? {
            let chunk = chunk?;
            if &chunk[4..8] == before && !inserted {
                super::super::write_chunk(&mut result, kind, bytes)?;
                inserted = true;
            }
            result.extend_from_slice(chunk);
        }
        assert!(inserted);
        Ok(result)
    }

    fn rgb_with_key(blue: u8) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, 2, 1);
        encoder.set_color(ColorType::Rgb);
        encoder.set_depth(BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        writer.write_chunk(png::chunk::tRNS, &[0, 1, 0, 2, 0, blue])?;
        writer.write_chunk(png::chunk::sRGB, &[0])?;
        writer.write_image_data(&[1, 2, 3, 7, 8, 9])?;
        writer.finish()?;
        Ok(bytes)
    }

    #[test]
    fn rgb_key_and_color_profile_keep_their_meaning_in_an_indexed_png() -> Result<()> {
        let source = add_chunk(&rgb_with_key(3)?, b"vpAg", b"before", b"IDAT")?;
        let source = add_chunk(&source, b"vpAg", b"after", b"IEND")?;
        let image = IndexedImage::read(&source)?.unwrap();
        let candidate = restore_metadata(&source, &image.encode(&[0, 1], BitDepth::One)?)?;
        let types: Vec<_> = chunks(&candidate)?
            .map(|c| c.map(|c| &c[4..8]))
            .collect::<Result<_>>()?;
        assert_eq!(
            types,
            [
                b"IHDR", b"sRGB", b"vpAg", b"PLTE", b"tRNS", b"IDAT", b"vpAg", b"IEND"
            ]
        );
        assert!(image.matches(&candidate)?);
        assert_eq!(metadata(&source)?, metadata(&candidate)?);
        assert!(IndexedImage::read(&rgb_with_key(99)?)?.is_none());
        Ok(())
    }

    #[test]
    fn source_specific_background_histogram_and_private_data_keep_the_original_representation()
    -> Result<()> {
        let rgb = rgb_with_key(3)?;
        let indexed = IndexedImage::read(&rgb)?
            .unwrap()
            .encode(&[0, 1], BitDepth::One)?;
        for source in [
            add_chunk(&indexed, b"bKGD", &[1], b"IDAT")?,
            add_chunk(&indexed, b"hIST", &[0, 1, 0, 1], b"IDAT")?,
            add_chunk(&rgb, b"bKGD", &[0, 7, 0, 8, 0, 9], b"IDAT")?,
            add_chunk(&rgb, b"vpAG", b"position-dependent", b"IDAT")?,
        ] {
            super::super::inspect(&source)?;
            for mode in [Search::Quick, Search::Full] {
                assert!(search(&source, usize::MAX, mode)?.is_none());
            }
        }
        Ok(())
    }
}
