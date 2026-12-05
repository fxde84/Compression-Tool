mod read;
use crate::{Metadata, png_image::MAX_BYTES, resize::Raster};
use anyhow::{Context, Result, ensure};
use gif::{DisposalMethod, Encoder, Frame, Repeat};
pub(crate) use read::{Info, inspect, visit};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{borrow::Cow, collections::HashMap, io::Write};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Timing {
    pub delays_cs: Vec<u16>,
    pub repeat: Option<u16>,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            delays_cs: vec![0],
            repeat: None,
        }
    }
}

impl Timing {
    pub fn check_budget(&self, width: u32, height: u32) -> Result<()> {
        let count = self.delays_cs.len() as u64;
        ensure!(
            (1..=65535).contains(&count)
                && count * u64::from(width) * u64::from(height) * 4 <= 1 << 30,
            "GIF-Bildfolge überschreitet das Verarbeitungslimit (65535 Einzelbilder oder 1 GiB RGBA gesamt)"
        );
        Ok(())
    }
}

pub fn has_signature(bytes: &[u8]) -> bool {
    bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")
}

pub fn decode(bytes: &[u8]) -> Result<(Raster, Info, Metadata)> {
    let (info, metadata) = read::inspect(bytes)?;
    let mut first = None;
    visit(bytes, &info, true, |r| {
        first = Some(Raster {
            pixels: r.pixels.copy(),
            color: r.color,
        });
        Ok(())
    })?;
    Ok((first.context("GIF-Bild fehlt")?, info, metadata))
}

pub fn check_pixels(image: &Raster, reserve: bool, quality: Option<u8>) -> Result<()> {
    if quality.is_some() {
        ensure!(
            image
                .pixels
                .buffer()
                .chunks_exact(4)
                .all(|p| matches!(p[3], 0 | 255)),
            "GIF unterstützt nur vollständig transparente oder deckende Pixel"
        );
    } else {
        indexed(image, reserve, None)?;
    }
    Ok(())
}

fn indexed(
    image: &Raster,
    reserve_transparency: bool,
    quality: Option<u8>,
) -> Result<Frame<'static>> {
    let pixels = image.pixels.buffer();
    let transparent = pixels
        .chunks_exact(4)
        .find(|p| p[3] == 0)
        .map(|p| [p[0], p[1], p[2]]);
    let reserve = transparent.is_some() || reserve_transparency;
    let mut colors = HashMap::new();
    let mut palette = Vec::new();
    if reserve {
        palette.extend(transparent.unwrap_or([0; 3]));
    }
    let mut indices = Vec::with_capacity(pixels.len() / 4);
    let mut overflow = false;
    for p in pixels.chunks_exact(4) {
        ensure!(
            matches!(p[3], 0 | 255),
            "GIF unterstützt nur vollständig transparente oder deckende Pixel. Bei GIF-Quellen kann nearest die Transparenzkanten erhalten."
        );
        let rgb = [p[0], p[1], p[2]];
        if p[3] == 0 {
            ensure!(
                quality.is_some() || Some(rgb) == transparent,
                "Verlustfreies GIF erlaubt nur einen RGB-Wert unter transparenten Pixeln"
            );
            indices.push(0);
        } else if let Some(&index) = colors.get(&rgb) {
            indices.push(index);
        } else if let Ok(index) = u8::try_from(palette.len() / 3) {
            colors.insert(rgb, index);
            palette.extend(rgb);
            indices.push(index);
        } else {
            overflow = true;
        }
    }
    if overflow {
        let quality = quality.context("Verlustfreies GIF benötigt höchstens 256 Paletteneinträge je Einzelbild. Für eine Farbreduktion GIF-Qualität wählen.")?;
        // Train only on opaque pixels. A dedicated transparent index prevents
        // palette approximation from punching holes in opaque areas.
        let opaque: Vec<u8> = pixels
            .chunks_exact(4)
            .filter(|p| p[3] == 255)
            .flatten()
            .copied()
            .collect();
        let sample_factor = 1 + (100 - i32::from(quality)) * 29 / 100;
        let quantizer =
            color_quant::NeuQuant::new(sample_factor, 256 - usize::from(reserve), &opaque);
        palette.truncate(3 * usize::from(reserve));
        palette.extend(quantizer.color_map_rgb());
        indices.clear();
        indices.extend(pixels.chunks_exact(4).map(|p| {
            if p[3] == 0 {
                0
            } else {
                (quantizer.index_of(p) + usize::from(reserve)) as u8
            }
        }));
    }
    Ok(Frame {
        width: image.pixels.width().try_into()?,
        height: image.pixels.height().try_into()?,
        palette: Some(palette),
        transparent: reserve.then_some(0),
        buffer: Cow::Owned(indices),
        ..Frame::default()
    })
}

fn write_metadata(out: &mut Vec<u8>, icc: Option<&[u8]>, metadata: &Metadata) -> Result<()> {
    if let Some(profile) = icc {
        out.extend_from_slice(b"\x21\xff\x0bICCRGBG1012");
        for chunk in profile.chunks(255) {
            out.push(chunk.len() as u8);
            out.extend_from_slice(chunk);
        }
        out.push(0);
    }
    if let Some(xml) = &metadata.xmp {
        ensure!(!xml.contains(&0), "GIF-XMP erfordert XML ohne Nullbytes");
        // XMP includes the sub-block lengths in its XML bytes. The Adobe
        // trailer aligns the end to a sub-block boundary for any packet length.
        out.write_all(b"\x21\xff\x0bXMP DataXMP")?;
        out.write_all(xml)?;
        out.push(1);
        out.extend((0..=255u8).rev());
        out.push(0);
    }
    Ok(())
}

fn frame_hasher(image: &Raster) -> Sha256 {
    Sha256::new()
        .chain_update(image.pixels.width().to_le_bytes())
        .chain_update(image.pixels.height().to_le_bytes())
}

fn frame_hash(image: &Raster) -> sha2::digest::Output<Sha256> {
    frame_hasher(image)
        .chain_update(image.pixels.buffer())
        .finalize()
}

pub fn encode(
    timing: &Timing,
    reserve: bool,
    icc: Option<&[u8]>,
    metadata: &Metadata,
    quality: Option<u8>,
    produce: impl FnOnce(&mut dyn FnMut(&Raster) -> Result<()>) -> Result<()>,
) -> Result<Vec<u8>> {
    let mut encoder = None;
    let mut hashes = Vec::new();
    produce(&mut |image| {
        let mut frame = indexed(image, reserve, quality)?;
        let palette = frame.palette.as_deref().context("GIF-Palette fehlt")?;
        let expected = if quality.is_some() {
            let mut hash = frame_hasher(image);
            for (&index, p) in frame
                .buffer
                .iter()
                .zip(image.pixels.buffer().chunks_exact(4))
            {
                let n = usize::from(index) * 3;
                let alpha = if frame.transparent == Some(index) {
                    0
                } else {
                    255
                };
                ensure!(p[3] == alpha, "GIF-Transparenzprüfung fehlgeschlagen");
                hash.update([palette[n], palette[n + 1], palette[n + 2], alpha]);
            }
            hash.finalize()
        } else {
            frame_hash(image)
        };
        frame.delay = *timing
            .delays_cs
            .get(hashes.len())
            .context("Zu viele GIF-Einzelbilder")?;
        frame.dispose = if timing.delays_cs.len() > 1 {
            DisposalMethod::Background
        } else {
            DisposalMethod::Keep
        };
        if encoder.is_none() {
            let mut writer = Encoder::new(Vec::new(), frame.width, frame.height, palette)?;
            if let Some(n) = timing.repeat {
                writer.set_repeat(if n == 0 {
                    Repeat::Infinite
                } else {
                    Repeat::Finite(n)
                })?;
            }
            write_metadata(writer.get_mut(), icc, metadata)?;
            frame.palette = None;
            encoder = Some(writer);
        }
        let writer = encoder.as_mut().unwrap();
        writer.write_frame(&frame)?;
        ensure!(
            writer.get_ref().len() < MAX_BYTES,
            "GIF-Ausgabe übersteigt 128 MiB"
        );
        hashes.push(expected);
        Ok(())
    })?;
    let bytes = encoder.context("GIF-Bild fehlt")?.into_inner()?;
    verify(&bytes, timing, icc, metadata, &hashes)?;
    Ok(bytes)
}

pub fn repack(source: &[u8], icc: Option<&[u8]>, metadata: &Metadata) -> Result<Vec<u8>> {
    let mut extensions = Vec::new();
    write_metadata(&mut extensions, icc, metadata)?;
    let mut bytes = Vec::new();
    let (source_info, _) = read::parse(source, Some(&mut bytes), &extensions)?;
    let mut hashes = Vec::new();
    visit(source, &source_info, false, |image| {
        hashes.push(frame_hash(image));
        Ok(())
    })?;
    verify(&bytes, &source_info.timing, icc, metadata, &hashes)?;
    Ok(bytes)
}

fn verify(
    bytes: &[u8],
    timing: &Timing,
    icc: Option<&[u8]>,
    metadata: &Metadata,
    hashes: &[sha2::digest::Output<Sha256>],
) -> Result<()> {
    let (info, actual) = read::inspect(bytes)?;
    ensure!(
        info.timing == *timing && actual.icc.as_deref() == icc && actual.xmp == metadata.xmp,
        "GIF-Prüfung von Bildfolge, Dauer, Wiederholung oder Metadaten fehlgeschlagen"
    );
    let mut expected = hashes.iter();
    visit(bytes, &info, false, |image| {
        ensure!(
            expected.next() == Some(&frame_hash(image)),
            "GIF-Pixelprüfung fehlgeschlagen"
        );
        Ok(())
    })?;
    Ok(())
}
