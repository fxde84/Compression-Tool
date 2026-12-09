//! Reads the full-resolution image data section of an 8-bit RGB PSD v1.
use crate::Metadata;
use crate::resize::{Raster, check_dimensions};
use anyhow::{Context, Result, bail, ensure};
use fast_image_resize::{PixelType, images::Image};

const MISSING_COMPOSITE: &str = "Kein verwendbares PSD-Gesamtbild. In Photoshop mit „Kompatibilität von PSD- und PSB-Dateien maximieren“ erneut speichern.";

pub(crate) fn has_signature(bytes: &[u8]) -> bool {
    bytes.starts_with(b"8BPS")
}

fn take<'a>(input: &mut &'a [u8], length: usize) -> Result<&'a [u8]> {
    let (value, rest) = input
        .split_at_checked(length)
        .context("PSD-Daten abgeschnitten")?;
    *input = rest;
    Ok(value)
}

fn u16_be(input: &mut &[u8]) -> Result<u16> {
    Ok(u16::from_be_bytes(take(input, 2)?.try_into()?))
}

fn u32_be(input: &mut &[u8]) -> Result<u32> {
    Ok(u32::from_be_bytes(take(input, 4)?.try_into()?))
}

fn section<'a>(input: &mut &'a [u8]) -> Result<&'a [u8]> {
    let length = u32_be(input)? as usize;
    take(input, length)
}

#[derive(Default)]
struct Resources<'a> {
    icc: Option<&'a [u8]>,
    alpha_ids: Option<&'a [u8]>,
}

fn read_resources(mut input: &[u8]) -> Result<Resources<'_>> {
    let mut res = Resources::default();
    while !input.is_empty() {
        ensure!(
            take(&mut input, 4)? == b"8BIM",
            "Ungültige PSD-Ressourcensignatur"
        );
        let id = u16_be(&mut input)?;
        let name_len = usize::from(take(&mut input, 1)?[0]);
        take(&mut input, name_len + (1 + name_len) % 2)?;
        let data = section(&mut input)?;
        take(&mut input, data.len() % 2)?;
        match id {
            1039 => {
                ensure!(
                    !data.is_empty() && res.icc.replace(data).is_none(),
                    "Leeres oder mehrfaches PSD-Farbprofil"
                );
            }
            1053 => {
                ensure!(
                    data.len().is_multiple_of(4) && res.alpha_ids.replace(data).is_none(),
                    "Ungültige PSD-Alphakanal-Kennungen"
                );
            }
            1057 => {
                let mut version = data;
                ensure!(
                    u32_be(&mut version)? == 1,
                    "Unbekannte PSD-Versionsinformation"
                );
                match take(&mut version, 1)?[0] {
                    0 => bail!(MISSING_COMPOSITE),
                    1 => (),
                    _ => bail!("Ungültige Kennzeichnung des PSD-Gesamtbilds"),
                }
                for _ in 0..2 {
                    let count = u32_be(&mut version)? as usize;
                    take(
                        &mut version,
                        count.checked_mul(2).context("PSD-Textlänge zu groß")?,
                    )?;
                }
                u32_be(&mut version)?;
            }
            _ => (),
        }
    }
    Ok(res)
}

fn layer_count(mut info: &[u8]) -> Result<i16> {
    Ok(if info.is_empty() {
        0
    } else {
        u16_be(&mut info)? as i16
    })
}

fn transparency_channel(
    mut layers: &[u8],
    ids: Option<&[u8]>,
    channels: usize,
) -> Result<Option<usize>> {
    let mut count = 0;
    let mut merged_tag = false;
    if !layers.is_empty() {
        count = layer_count(section(&mut layers)?)?;
        // Some PSD writers omit the empty global layer mask before the tagged blocks.
        if layers.len() >= 4 && !matches!(&layers[..4], b"8BIM" | b"8B64") {
            section(&mut layers)?;
        }
        while layers.len() >= 12 {
            ensure!(
                matches!(take(&mut layers, 4)?, b"8BIM" | b"8B64"),
                "Ungültiger PSD-Ebenenzusatz"
            );
            let key = take(&mut layers, 4)?;
            let body = section(&mut layers)?;
            take(&mut layers, (4 - body.len() % 4) % 4)?;
            if key == b"Layr" {
                let alternate = layer_count(body)?;
                if count == 0 || alternate < 0 {
                    count = alternate;
                }
            }
            merged_tag |= key == b"Mtrn";
        }
        ensure!(
            layers.len() <= 3 && layers.iter().all(|&b| b == 0),
            "Unvollständiger PSD-Ebenenzusatz"
        );
    }
    // Adobe encodes merged transparency in the first extra channel when
    // the layer count is negative. Other extra channels are selections.
    if count < 0 {
        ensure!(
            channels > 3,
            "Der gekennzeichnete PSD-Transparenzkanal fehlt"
        );
        return Ok(Some(3));
    }
    if let Some(ids) = ids.filter(|_| merged_tag || count == 0) {
        let count = ids.len() / 4;
        ensure!(
            count <= channels - 3,
            "Mehr PSD-Alphakennungen als Zusatzkanäle"
        );
        if let Some(i) = ids.chunks_exact(4).position(|id| id == [0; 4]) {
            return Ok(Some(channels - count + i));
        }
    }
    if merged_tag {
        ensure!(
            channels == 4,
            "PSD-Gesamtbildtransparenz ist keinem eindeutigen Kanal zugeordnet"
        );
        return Ok(Some(3));
    }
    Ok(None)
}

// A PSD PackBits row is an independent packet stream. No packet may write
// past the row, and even discarded selection channels must have valid rows.
fn unpack_row(mut data: &[u8], width: usize, mut output: Option<&mut [u8]>) -> Result<()> {
    let mut filled = 0;
    while !data.is_empty() {
        let control = take(&mut data, 1)?[0];
        let count = match control {
            0..=127 => usize::from(control) + 1,
            128 => continue,
            _ => 257 - usize::from(control),
        };
        let end = filled + count;
        ensure!(end <= width, "PSD-RLE überschreitet die Zeilenbreite");
        if control < 128 {
            let literal = take(&mut data, count)?;
            if let Some(row) = output.as_deref_mut() {
                row[filled..end].copy_from_slice(literal);
            }
        } else {
            let sample = take(&mut data, 1)?[0];
            if let Some(row) = output.as_deref_mut() {
                row[filled..end].fill(sample);
            }
        }
        filled = end;
    }
    ensure!(filled == width, "PSD-RLE-Zeile enthält zu wenige Pixel");
    Ok(())
}

struct Composite<'a> {
    width: u32,
    height: u32,
    channels: usize,
    alpha: Option<usize>,
    icc: Option<&'a [u8]>,
    row_lengths: &'a [u8],
    samples: &'a [u8],
}

impl Composite<'_> {
    /// With no destination, validate PackBits packet lengths without allocating any pixels.
    fn read_rows(&self, mut pixels: Option<&mut [u8]>) -> Result<()> {
        let mut lengths = self.row_lengths;
        let mut input = self.samples;
        let packed = !lengths.is_empty();
        if !packed && pixels.is_none() {
            return Ok(()); // The raw byte count was checked when parsing the header.
        }
        let w = self.width as usize;
        let mut scratch = vec![0; if packed && pixels.is_some() { w } else { 0 }];
        for channel in 0..self.channels {
            let slot = if channel < 3 {
                Some(channel)
            } else if Some(channel) == self.alpha {
                Some(3)
            } else {
                None
            };
            for y in 0..self.height as usize {
                let wanted = pixels.is_some() && slot.is_some();
                let values = if packed {
                    let count = usize::from(u16_be(&mut lengths)?);
                    unpack_row(
                        take(&mut input, count)?,
                        w,
                        wanted.then_some(scratch.as_mut_slice()),
                    )?;
                    &scratch[..]
                } else {
                    take(&mut input, w)?
                };
                if let (Some(buffer), Some(offset)) = (pixels.as_deref_mut(), slot) {
                    let row = &mut buffer[y * 4 * w..(y + 1) * 4 * w];
                    for (p, value) in row.chunks_exact_mut(4).zip(values) {
                        p[offset] = *value;
                    }
                }
            }
        }
        Ok(())
    }
}

// Photoshop's merged RGB is stored over white. Undo the matte in sample
// space before passing straight RGBA to resampling, colour management or WebP.
// Alpha zero contains no recoverable foreground colour; keep the stored RGB.
fn unmatte(pixel: &mut [u8]) {
    let alpha = u32::from(pixel[3]);
    if alpha == 0 || alpha == 255 {
        return;
    }
    for channel in &mut pixel[..3] {
        let associated = u32::from(*channel).saturating_sub(255 - alpha);
        *channel = ((associated * 255 + alpha / 2) / alpha) as u8;
    }
}

fn parse(mut bytes: &[u8]) -> Result<Composite<'_>> {
    ensure!(
        bytes.len() <= crate::png_image::MAX_BYTES,
        "PSD-Datei überschreitet 128 MiB"
    );
    ensure!(take(&mut bytes, 4)? == b"8BPS", "Ungültige PSD-Signatur");
    ensure!(
        u16_be(&mut bytes)? == 1,
        "PSD-Version nicht unterstützt. PSD v1 verwenden; PSB wird noch nicht unterstützt."
    );
    ensure!(
        take(&mut bytes, 6)? == [0; 6],
        "Ungültige reservierte PSD-Kopfdaten"
    );
    let channels = usize::from(u16_be(&mut bytes)?);
    let height = u32_be(&mut bytes)?;
    let width = u32_be(&mut bytes)?;
    let depth = u16_be(&mut bytes)?;
    let mode = u16_be(&mut bytes)?;
    ensure!(
        mode == 3,
        "PSD-Farbmodus {mode} wird nicht unterstützt. RGB verwenden."
    );
    ensure!(
        depth == 8,
        "PSD mit {depth} Bit pro Kanal wird nicht unterstützt. RGB mit 8 Bit pro Kanal verwenden."
    );
    ensure!((3..=56).contains(&channels), "Ungültige PSD-Kanalzahl");
    ensure!(
        width <= 30_000 && height <= 30_000,
        "PSD v1 erlaubt höchstens 30.000 Pixel pro Achse"
    );
    check_dimensions(width, height, PixelType::U8x4)?;
    section(&mut bytes)?; // No palette is needed for RGB documents.
    let resources = read_resources(section(&mut bytes)?)?;
    let alpha = transparency_channel(section(&mut bytes)?, resources.alpha_ids, channels)?;
    let compression = u16_be(&mut bytes).context(MISSING_COMPOSITE)?;
    ensure!(
        compression <= 1,
        "PSD-Kompression {compression} wird noch nicht unterstützt. RAW oder RLE/PackBits verwenden."
    );
    let rows = height as usize * channels;
    let row_lengths = if compression == 1 {
        take(&mut bytes, 2 * rows).context(MISSING_COMPOSITE)?
    } else {
        &[][..]
    };
    let encoded_len = if compression == 1 {
        row_lengths
            .chunks_exact(2)
            .map(|p| u64::from(u16::from_be_bytes([p[0], p[1]])))
            .sum()
    } else {
        rows as u64 * u64::from(width)
    };
    ensure!(
        encoded_len == bytes.len() as u64,
        "{MISSING_COMPOSITE} Ungültige Länge der Gesamtbilddaten."
    );
    Ok(Composite {
        width,
        height,
        channels,
        alpha,
        icc: resources.icc,
        row_lengths,
        samples: bytes,
    })
}

pub(crate) fn copy_info(bytes: &[u8]) -> Result<(u32, u32, bool)> {
    let source = parse(bytes)?;
    source.read_rows(None)?;
    Ok((source.width, source.height, source.alpha.is_some()))
}

pub(crate) fn decode(bytes: &[u8]) -> Result<(Raster, Metadata)> {
    let source = parse(bytes)?;
    let mut pixels = Image::new(source.width, source.height, PixelType::U8x4);
    source.read_rows(Some(pixels.buffer_mut()))?;
    let color = if source.alpha.is_some() {
        for p in pixels.buffer_mut().chunks_exact_mut(4) {
            unmatte(p);
        }
        png::ColorType::Rgba
    } else {
        for p in pixels.buffer_mut().chunks_exact_mut(4) {
            p[3] = 255;
        }
        png::ColorType::Rgb
    };
    let metadata = Metadata {
        icc: source.icc.map(<[u8]>::to_vec),
        ..Metadata::default()
    };
    Ok((Raster { pixels, color }, metadata))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packbits_checks_row_boundaries_and_accepts_noops() -> Result<()> {
        let mut row = [0; 5];
        unpack_row(&[1, 24, 91, 128, 254, 130, 128], 5, Some(&mut row))?;
        assert_eq!(row, [24, 91, 130, 130, 130]);
        assert!(unpack_row(&[255, 0], 1, None).is_err());
        assert!(unpack_row(&[2, 1], 3, None).is_err());
        assert!(unpack_row(&[0, 0], 2, None).is_err());
        Ok(())
    }

    #[test]
    fn white_matte_and_transparent_samples() {
        let mut half = [255, 191, 127, 128];
        unmatte(&mut half);
        assert_eq!(half, [255, 128, 0, 128]);
        let mut invisible = [11, 33, 99, 0];
        unmatte(&mut invisible);
        assert_eq!(invisible, [11, 33, 99, 0]);
    }

    #[test]
    fn stored_selections_do_not_become_opacity() -> Result<()> {
        assert_eq!(transparency_channel(&[], None, 4)?, None);
        let ids = [0, 0, 0, 5, 0, 0, 0, 0];
        assert_eq!(transparency_channel(&[], Some(&ids), 5)?, Some(4));
        let positive = [0, 0, 0, 2, 0, 1];
        assert_eq!(transparency_channel(&positive, Some(&ids), 5)?, None);
        let negative = [0, 0, 0, 2, 255, 255];
        assert_eq!(transparency_channel(&negative, Some(&ids), 5)?, Some(3));
        Ok(())
    }
}
