use super::Timing;
use crate::{
    Metadata,
    png_image::MAX_BYTES,
    resize::{Raster, check_dimensions},
};
use anyhow::{Context, Result, bail, ensure};
use fast_image_resize::{PixelType, images::Image};
use gif::{DecodeOptions, DisposalMethod};

pub(crate) struct Info {
    pub timing: Timing,
    pub transparent: bool,
}

fn take<'a>(data: &mut &'a [u8], size: usize) -> Result<&'a [u8]> {
    let (head, rest) = data
        .split_at_checked(size)
        .context("Abgeschnittener GIF-Block")?;
    *data = rest;
    Ok(head)
}

fn subblocks<'a>(data: &mut &'a [u8]) -> Result<&'a [u8]> {
    let start = *data;
    loop {
        let size = take(data, 1)?[0] as usize;
        if size == 0 {
            return Ok(&start[..start.len() - data.len() - 1]);
        }
        take(data, size)?;
    }
}

fn table_size(flags: u8) -> usize {
    if flags & 128 == 0 {
        0
    } else {
        3 * (2 << (flags & 7))
    }
}

// The high-level decoder reports application extensions only before the first
// frame. Walk actual block boundaries so late metadata and loops are included.
pub fn inspect(bytes: &[u8]) -> Result<(Info, Metadata)> {
    parse(bytes, None, &[])
}

// In original geometry we can reuse the LZW image blocks and local palettes.
// Copy just the graphics and loop control; reconstruct selected metadata.
pub(super) fn parse(
    bytes: &[u8],
    mut output: Option<&mut Vec<u8>>,
    extensions: &[u8],
) -> Result<(Info, Metadata)> {
    let mut data = bytes;
    let header = take(&mut data, 13)?;
    ensure!(super::has_signature(header), "GIF-Signatur fehlt");
    let width = u16::from_le_bytes(header[6..8].try_into()?) as u32;
    let height = u16::from_le_bytes(header[8..10].try_into()?) as u32;
    check_dimensions(width, height, PixelType::U8x4)?;
    ensure!(
        matches!(header[12], 0 | 49),
        "GIF mit nichtquadratischen Pixeln wird nicht unterstützt"
    );
    take(&mut data, table_size(header[10]))?;
    if let Some(out) = output.as_deref_mut() {
        out.extend_from_slice(b"GIF89a");
        out.extend_from_slice(&bytes[6..bytes.len() - data.len()]);
        out.extend_from_slice(extensions);
    }
    let mut timing = Timing {
        delays_cs: Vec::new(),
        repeat: None,
    };
    let mut metadata = Metadata::default();
    let mut transparent = table_size(header[10]) == 0;
    let mut delay = 0;
    loop {
        let start = bytes.len() - data.len();
        let kind = take(&mut data, 1)?[0];
        let mut keep = kind == 0x2c;
        match kind {
            0x2c => {
                let descriptor = take(&mut data, 9)?;
                take(&mut data, table_size(descriptor[8]) + 1)?;
                subblocks(&mut data)?;
                timing.delays_cs.push(delay);
                timing.check_budget(width, height)?;
                delay = 0;
            }
            0x21 => {
                let label = take(&mut data, 1)?[0];
                let blocks = subblocks(&mut data)?;
                match label {
                    0xf9 => {
                        keep = true;
                        ensure!(
                            blocks.len() == 5 && blocks[0] == 4,
                            "Ungültiger GIF-Steuerblock"
                        );
                        ensure!(
                            blocks[1] & 2 == 0 && (blocks[1] >> 2) & 7 <= 3,
                            "Interaktive GIFs oder reservierte Löschmethoden werden nicht unterstützt"
                        );
                        transparent |= blocks[1] & 1 != 0;
                        delay = u16::from_le_bytes([blocks[2], blocks[3]]);
                    }
                    0xff => {
                        let mut app = blocks;
                        let size = take(&mut app, 1)?[0];
                        let id = take(&mut app, size.into())?;
                        match id {
                            b"NETSCAPE2.0" | b"ANIMEXTS1.0" => {
                                keep = true;
                                while !app.is_empty() {
                                    let n = take(&mut app, 1)?[0];
                                    let block = take(&mut app, n.into())?;
                                    if block.first() == Some(&1) {
                                        let count = u16::from_le_bytes(block[1..].try_into()?);
                                        ensure!(
                                            timing
                                                .repeat
                                                .replace(count)
                                                .is_none_or(|old| old == count),
                                            "Widersprüchliche GIF-Wiederholungen"
                                        );
                                    }
                                }
                            }
                            b"ICCRGBG1012" => {
                                ensure!(metadata.icc.is_none(), "Mehrere GIF-ICC-Profile");
                                let mut profile = Vec::new();
                                while !app.is_empty() {
                                    let n = take(&mut app, 1)?[0];
                                    profile.extend_from_slice(take(&mut app, n.into())?);
                                }
                                metadata.icc = Some(profile);
                            }
                            b"XMP DataXMP" => {
                                let end = app
                                    .len()
                                    .checked_sub(257)
                                    .context("Ungültiger GIF-XMP-Abschluss")?;
                                let (xml, ramp) = app.split_at(end);
                                ensure!(
                                    ramp[0] == 1 && ramp[1..].iter().copied().eq((0..=255u8).rev()),
                                    "Ungültiger GIF-XMP-Abschluss"
                                );
                                ensure!(
                                    metadata.xmp.is_none() && xml.len() <= crate::xmp::MAX_BYTES,
                                    "Doppeltes oder zu großes GIF-XMP"
                                );
                                metadata.xmp = Some(xml.to_vec());
                            }
                            _ => {}
                        }
                    }
                    0x01 => {
                        bail!("GIF mit sichtbarer Plain-Text-Erweiterung wird nicht unterstützt")
                    }
                    _ => {}
                }
            }
            0x3b => {
                if let Some(out) = output {
                    out.push(0x3b);
                }
                ensure!(
                    !timing.delays_cs.is_empty() && data.is_empty(),
                    "GIF ohne Einzelbilder oder mit Daten nach dem Ende"
                );
                return Ok((
                    Info {
                        timing,
                        transparent,
                    },
                    metadata,
                ));
            }
            _ => bail!("Unbekannter GIF-Block"),
        }
        if keep && let Some(out) = output.as_deref_mut() {
            out.extend_from_slice(&bytes[start..bytes.len() - data.len()]);
            ensure!(out.len() < MAX_BYTES, "GIF-Ausgabe übersteigt 128 MiB");
        }
    }
}

fn color(palette: &[u8], index: usize) -> Result<[u8; 4]> {
    let rgb = palette
        .get(3 * index..3 * index + 3)
        .context("Ungültiger GIF-Palettenindex")?;
    Ok([rgb[0], rgb[1], rgb[2], 255])
}

pub fn visit(
    bytes: &[u8],
    info: &Info,
    first_only: bool,
    mut show: impl FnMut(&Raster) -> Result<()>,
) -> Result<()> {
    let mut options = DecodeOptions::new();
    options.check_frame_consistency(true);
    options.check_lzw_end_code(true);
    options.set_memory_limit(gif::MemoryLimit::Bytes((MAX_BYTES as u64).try_into()?));
    let mut decoder = options.read_info(bytes)?;
    let (width, height) = (u32::from(decoder.width()), u32::from(decoder.height()));
    let global = decoder.global_palette().unwrap_or_default().to_vec();
    let background = decoder
        .bg_color()
        .map(|index| color(&global, index))
        .transpose()?
        .unwrap_or([0; 4]);
    let mut canvas = Raster {
        pixels: Image::new(width, height, PixelType::U8x4),
        color: png::ColorType::Rgba,
    };
    let stride = width as usize * 4;
    let mut count = 0;
    while let Some(frame) = decoder.read_next_frame()? {
        let palette = frame.palette.as_deref().unwrap_or(&global);
        let mut clear = background;
        if let Some(index) = frame.transparent {
            clear = color(palette, index.into())?;
            clear[3] = 0;
            if info.timing.delays_cs.len() > 1 {
                clear = [0; 4];
            }
        }
        if count == 0 {
            for p in canvas.pixels.buffer_mut().chunks_exact_mut(4) {
                p.copy_from_slice(&clear);
            }
        }
        let saved = (frame.dispose == DisposalMethod::Previous).then(|| canvas.pixels.copy());
        let w = usize::from(frame.width);
        ensure!(
            w > 0 && frame.height > 0 && frame.buffer.len() == w * usize::from(frame.height),
            "Ungültiges GIF-Teilbild"
        );
        let left = usize::from(frame.left) * 4;
        let top = usize::from(frame.top) * stride;
        for (y, row) in frame.buffer.chunks_exact(w).enumerate() {
            let start = top + y * stride + left;
            let dst = &mut canvas.pixels.buffer_mut()[start..start + 4 * w];
            for (&index, p) in row.iter().zip(dst.chunks_exact_mut(4)) {
                if Some(index) != frame.transparent {
                    p.copy_from_slice(&color(palette, index.into())?);
                }
            }
        }
        canvas.color = if canvas.pixels.buffer().chunks_exact(4).any(|p| p[3] == 0) {
            png::ColorType::Rgba
        } else {
            png::ColorType::Rgb
        };
        ensure!(
            info.timing.delays_cs.get(count) == Some(&frame.delay),
            "GIF-Einzelbilddauer widerspricht dem Steuerblock"
        );
        show(&canvas)?;
        count += 1;
        if first_only {
            return Ok(());
        }
        match frame.dispose {
            DisposalMethod::Previous => canvas.pixels = saved.unwrap(),
            DisposalMethod::Background => {
                for y in 0..usize::from(frame.height) {
                    let start = top + y * stride + left;
                    for p in canvas.pixels.buffer_mut()[start..start + 4 * w].chunks_exact_mut(4) {
                        p.copy_from_slice(&clear);
                    }
                }
            }
            _ => {}
        }
    }
    ensure!(
        count == info.timing.delays_cs.len(),
        "GIF-Bildfolge unvollständig"
    );
    Ok(())
}
