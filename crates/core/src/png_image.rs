use crate::{Metadata, resize::Raster};
use anyhow::{Context, Result, ensure};
use fast_image_resize::{PixelType, images::Image as PixelImage, pixels::U16x4};
use sha2::{Digest, Sha256};
use std::io::Cursor;

mod adaptive;
mod copyright;
mod palette;
mod strict;
pub(crate) use copyright::{
    copyright_metadata, edit_text, read_info, text_copyright, with_copyright_metadata,
};

pub const MAX_BYTES: usize = 128 * 1024 * 1024;
pub(crate) use adaptive::MAX_SEARCH_PIXELS;
const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

fn write_chunk(out: &mut Vec<u8>, kind: &[u8; 4], body: &[u8]) -> Result<()> {
    out.extend_from_slice(&u32::try_from(body.len())?.to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(body);
    out.extend_from_slice(&crc32fast::hash(&out[start..]).to_be_bytes());
    Ok(())
}

#[derive(PartialEq, Eq)]
pub struct Fingerprint {
    pub width: u32,
    pub height: u32,
    pub bit_depth: u8,
    pub color_type: png::ColorType,
    pixels: [u8; 32],
    metadata: [u8; 32],
    icc_digest: Option<[u8; 32]>,
}

fn take_chunk<'a>(chunks: &mut &'a [u8]) -> Result<&'a [u8]> {
    ensure!(chunks.len() >= 12, "PNG-Chunk fehlt");
    let length = u32::from_be_bytes(chunks[..4].try_into()?) as usize;
    ensure!(length <= chunks.len() - 12, "PNG-Chunk ist abgeschnitten");
    let (chunk, rest) = chunks.split_at(length + 12);
    *chunks = rest;
    Ok(chunk)
}

// Hash every non-IDAT chunk verbatim, including its position before/after image data.
// This covers palette, transparency, ICC, EXIF and private chunks unknown to the codec.
fn metadata_hash(data: &[u8]) -> Result<[u8; 32]> {
    let mut chunks = data.strip_prefix(SIGNATURE).context("Keine PNG-Datei")?;
    let mut hash = Sha256::new();
    let mut saw_idat = false;
    while !chunks.is_empty() {
        let chunk = take_chunk(&mut chunks)?;
        let length = chunk.len() - 12;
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
                chunks.is_empty() && length == 0 && saw_idat,
                "Ungültiges PNG-Ende"
            );
            return Ok(hash.finalize().into());
        }
    }
    anyhow::bail!("PNG-Ende fehlt")
}

// Oxipng can normalize an ICC profile or reorder ancillary chunks while recompressing.
// Keep the source container and replace only its contiguous IDAT sequence.
pub fn transplant_idat(source: &[u8], candidate: &[u8]) -> Result<Option<Vec<u8>>> {
    let mut original = source
        .strip_prefix(SIGNATURE)
        .context("PNG-Signatur fehlt")?;
    let mut optimized = candidate
        .strip_prefix(SIGNATURE)
        .context("PNG-Signatur fehlt")?;
    let header = take_chunk(&mut original)?;
    if header != take_chunk(&mut optimized)? {
        return Ok(None);
    }
    let mut output = SIGNATURE.to_vec();
    output.extend_from_slice(header);
    while !original.is_empty() {
        let chunk = take_chunk(&mut original)?;
        let kind = &chunk[4..8];
        if kind == b"IDAT" {
            // The candidate is exhausted at the first source IDAT.
            while !optimized.is_empty() {
                let replacement = take_chunk(&mut optimized)?;
                if &replacement[4..8] == b"IDAT" {
                    output.extend_from_slice(replacement);
                }
            }
        } else {
            // Unknown unsafe-to-copy chunks can contain signatures or byte offsets.
            if !permits_recompression(kind) {
                return Ok(None);
            }
            output.extend_from_slice(chunk);
        }
    }
    Ok(Some(output))
}

fn permits_recompression(kind: &[u8]) -> bool {
    kind[3].is_ascii_lowercase()
        || matches!(
            kind,
            b"IHDR"
                | b"IDAT"
                | b"IEND"
                | b"PLTE"
                | b"bKGD"
                | b"cHRM"
                | b"cICP"
                | b"cLLI"
                | b"gAMA"
                | b"hIST"
                | b"iCCP"
                | b"mDCV"
                | b"pHYs"
                | b"sBIT"
                | b"sRGB"
                | b"sPLT"
                | b"tIME"
                | b"tRNS"
        )
}

// Raster bytes and compressed-file bytes are different limits. Keep the
// existing decoder metadata/row bound; budget large caller-owned frames.
pub(crate) fn check_decode_budget(file_size: usize, raster_bytes: usize) -> Result<()> {
    if raster_bytes > MAX_BYTES {
        crate::performance::check_working_set(
            crate::performance::estimate_read_bytes(file_size as u64)
                .saturating_add(MAX_BYTES as u64)
                .saturating_add((raster_bytes as u64).saturating_mul(2)),
        )?;
    }
    Ok(())
}

pub fn inspect(data: &[u8]) -> Result<Fingerprint> {
    inspect_metadata(data, None)
}

const XMP_KEY: &str = "XML:com.adobe.xmp";

fn xmp_bytes(info: &png::Info) -> Result<Option<Vec<u8>>> {
    let mut packets = info.utf8_text.iter().filter(|c| c.keyword == XMP_KEY);
    let Some(chunk) = packets.next() else {
        return Ok(None);
    };
    ensure!(packets.next().is_none(), "Mehrere PNG-XMP-Blöcke");
    let mut chunk = chunk.clone();
    chunk
        .decompress_text_with_limit(crate::xmp::MAX_BYTES)
        .context("PNG-XMP dekomprimieren")?;
    Ok(Some(chunk.get_text()?.into_bytes()))
}

fn inspect_metadata(data: &[u8], expected: Option<&Metadata>) -> Result<Fingerprint> {
    let metadata = metadata_hash(data)?;
    let mut decoder = png::Decoder::new(Cursor::new(data));
    decoder.set_limits(png::Limits { bytes: MAX_BYTES });
    decoder.ignore_checksums(false);
    decoder.set_transformations(png::Transformations::IDENTITY);
    let mut reader = decoder.read_info()?;
    let len = reader
        .output_buffer_size()
        .context("PNG-Abmessungen zu groß")?;
    check_decode_budget(data.len(), len)?;
    let (width, height) = reader.info().size();
    let (color_type, bit_depth) = reader.output_color_type();
    let mut hash = Sha256::new();
    if reader.info().interlaced {
        // Adam7 rows arrive in pass order; compare the reconstructed raster.
        let mut pixels = vec![0; len];
        let frame = reader.next_frame(&mut pixels)?;
        hash.update(&pixels[..frame.buffer_size()]);
    } else {
        while let Some(row) = reader.next_row()? {
            hash.update(row.data());
        }
    }
    reader.finish()?;
    if let Some(expected) = expected {
        ensure!(
            reader.info().exif_metadata.as_deref() == expected.exif.as_deref()
                && xmp_bytes(reader.info())? == expected.xmp,
            "PNG-Prüfung von EXIF/XMP fehlgeschlagen"
        );
    }
    Ok(Fingerprint {
        width,
        height,
        bit_depth: bit_depth as u8,
        color_type,
        pixels: hash.finalize().into(),
        metadata,
        icc_digest: reader
            .info()
            .icc_profile
            .as_deref()
            .map(|icc| Sha256::digest(icc).into()),
    })
}

pub fn naming_metadata(data: &[u8]) -> Result<Metadata> {
    let mut decoder = png::Decoder::new(Cursor::new(data));
    decoder.set_limits(png::Limits { bytes: MAX_BYTES });
    let mut reader = decoder.read_info()?;
    reader.finish()?;
    Ok(Metadata {
        exif: reader.info().exif_metadata.as_deref().map(<[u8]>::to_vec),
        xmp: xmp_bytes(reader.info())?,
        ..Default::default()
    })
}

#[derive(Clone, Copy, Default)]
pub(crate) struct ResizeInfo {
    pub intent: Option<png::SrgbRenderingIntent>,
    pub density: Option<png::PixelDimensions>,
    pub gamma: Option<png::ScaledFloat>,
    pub has_copyright_text: bool,
}

pub fn for_resize(data: &[u8]) -> Result<(Raster, ResizeInfo, Metadata)> {
    metadata_hash(data)?;
    let mut chunks = &data[SIGNATURE.len()..];
    let mut has_chromaticities = false;
    let mut png_info = ResizeInfo::default();
    let mut saw_idat = false;
    let mut has_icc = false;
    let mut has_xmp = false;
    let mut metadata = Metadata::default();
    let mut has_srgb = false;
    let mut image_data_started = false;
    while !chunks.is_empty() {
        let chunk = take_chunk(&mut chunks)?;
        let kind = &chunk[4..8];
        match kind {
            b"IHDR" | b"tRNS" | b"IEND" => (),
            b"PLTE" => image_data_started = true,
            b"IDAT" => {
                image_data_started = true;
                saw_idat = true;
            }
            b"pHYs" => {
                ensure!(
                    !saw_idat && png_info.density.is_none() && chunk.len() == 21,
                    "Ungültiger, doppelter oder verspäteter PNG-pHYs-Block"
                );
                let unit = match chunk[16] {
                    0 => png::Unit::Unspecified,
                    1 => png::Unit::Meter,
                    _ => anyhow::bail!("Ungültige PNG-pHYs-Einheit"),
                };
                png_info.density = Some(png::PixelDimensions {
                    xppu: u32::from_be_bytes(chunk[8..12].try_into()?),
                    yppu: u32::from_be_bytes(chunk[12..16].try_into()?),
                    unit,
                });
            }
            b"sRGB" => has_srgb = true,
            b"eXIf" => metadata.read_exif(&chunk[8..chunk.len() - 4])?,
            b"iTXt" if chunk[8..chunk.len() - 4].starts_with(b"XML:com.adobe.xmp\0") => {
                ensure!(!has_xmp, "Mehrere PNG-XMP-Blöcke");
                has_xmp = true;
            }
            b"tEXt" | b"zTXt" | b"iTXt"
                if chunk[8..chunk.len() - 4].starts_with(b"Copyright\0") =>
            {
                png_info.has_copyright_text = true;
            }
            b"iCCP" => {
                ensure!(
                    !has_icc && !image_data_started,
                    "Doppelter oder verspäteter PNG-iCCP-Block"
                );
                has_icc = true;
            }
            b"gAMA" => {
                ensure!(
                    png_info.gamma.is_none() && !image_data_started && chunk.len() == 16,
                    "Ungültiger, doppelter oder verspäteter PNG-gAMA-Block"
                );
                let value = u32::from_be_bytes(chunk[8..12].try_into()?);
                ensure!(value > 0, "Ungültiger PNG-Gammawert");
                png_info.gamma = Some(png::ScaledFloat::from_scaled(value));
            }
            b"cHRM" => has_chromaticities = true,
            _ => anyhow::bail!(
                "Größenänderung unterstützt den PNG-Block {} noch nicht",
                String::from_utf8_lossy(kind)
            ),
        }
    }
    ensure!(
        !(has_icc && has_srgb),
        "PNG enthält widersprüchliche iCCP- und sRGB-Blöcke"
    );
    let mut decoder = png::Decoder::new(Cursor::new(data));
    decoder.ignore_checksums(false);
    decoder.set_limits(png::Limits { bytes: MAX_BYTES });
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder.read_info()?;
    let info = reader.info();
    let (width, height) = (info.width, info.height);
    let pixel_type = if info.bit_depth == png::BitDepth::Sixteen {
        PixelType::U16x4
    } else {
        PixelType::U8x4
    };
    crate::resize::check_png_source_size(width, height, pixel_type, data.len())?;
    ensure!(
        !has_chromaticities || info.srgb.is_some() || has_icc,
        "Größenänderung mit cHRM erfordert eine sRGB-Kennzeichnung oder ein ICC-Profil"
    );
    png_info.intent = info.srgb;
    if has_icc || has_srgb {
        png_info.gamma = None; // The profile or sRGB transfer curve takes precedence.
    }
    metadata.icc = if has_icc {
        Some(
            info.icc_profile
                .as_deref()
                .context("PNG-iCCP-Profil konnte nicht dekodiert werden")?
                .to_vec(),
        )
    } else {
        None
    };
    let mut decoded = vec![
        0;
        reader
            .output_buffer_size()
            .context("PNG-Pixelpuffer zu groß")?
    ];
    let frame = reader.next_frame(&mut decoded)?;
    reader.finish()?;
    if has_xmp {
        metadata.xmp = Some(xmp_bytes(reader.info())?.context("Ungültiger PNG-XMP-Block")?);
    }
    if frame.bit_depth == png::BitDepth::Sixteen {
        let color = frame.color_type;
        let mut pixels = PixelImage::new(width, height, PixelType::U16x4);
        let mut typed = pixels.typed_image_mut::<U16x4>().unwrap();
        for (src, dst) in decoded
            .chunks_exact(color.samples() * 2)
            .zip(typed.pixels_mut())
        {
            let sample = |index: usize| u16::from_be_bytes([src[2 * index], src[2 * index + 1]]);
            dst.0 = match color {
                png::ColorType::Grayscale => [sample(0), sample(0), sample(0), u16::MAX],
                png::ColorType::GrayscaleAlpha => [sample(0), sample(0), sample(0), sample(1)],
                png::ColorType::Rgb => [sample(0), sample(1), sample(2), u16::MAX],
                png::ColorType::Rgba => [sample(0), sample(1), sample(2), sample(3)],
                png::ColorType::Indexed => anyhow::bail!("Ungültiger 16-Bit-PNG-Farbtyp"),
            };
        }
        return Ok((Raster { pixels, color }, png_info, metadata));
    }
    let (pixels, alpha) = match frame.color_type {
        png::ColorType::Rgba => (decoded, true),
        png::ColorType::Rgb => (
            decoded
                .chunks_exact(3)
                .flat_map(|p| [p[0], p[1], p[2], 255])
                .collect(),
            false,
        ),
        png::ColorType::Grayscale => (
            decoded.into_iter().flat_map(|p| [p, p, p, 255]).collect(),
            false,
        ),
        png::ColorType::GrayscaleAlpha => (
            decoded
                .chunks_exact(2)
                .flat_map(|p| [p[0], p[0], p[0], p[1]])
                .collect(),
            true,
        ),
        png::ColorType::Indexed => anyhow::bail!("PNG-Palette konnte nicht aufgelöst werden"),
    };
    Ok((
        Raster {
            pixels: PixelImage::from_vec_u8(width, height, pixels, PixelType::U8x4)?,
            color: if metadata.icc.is_some()
                && matches!(
                    frame.color_type,
                    png::ColorType::Grayscale | png::ColorType::GrayscaleAlpha
                ) {
                frame.color_type
            } else if alpha {
                png::ColorType::Rgba
            } else {
                png::ColorType::Rgb
            },
        },
        png_info,
        metadata,
    ))
}

pub(super) fn packed_samples(image: &Raster) -> Result<std::borrow::Cow<'_, [u8]>> {
    let color = image.color;
    Ok(match image.depth() {
        png::BitDepth::Eight if color == png::ColorType::Rgba => image.pixels.buffer().into(),
        png::BitDepth::Eight => {
            let pixels = image.pixels.buffer().chunks_exact(4);
            match color {
                png::ColorType::Grayscale => pixels.map(|p| p[0]).collect(),
                png::ColorType::GrayscaleAlpha => pixels.flat_map(|p| [p[0], p[3]]).collect(),
                _ => pixels.flat_map(|p| [p[0], p[1], p[2]]).collect::<Vec<_>>(),
            }
            .into()
        }
        png::BitDepth::Sixteen => {
            let channels: &[usize] = match color {
                png::ColorType::Grayscale => &[0],
                png::ColorType::GrayscaleAlpha => &[0, 3],
                png::ColorType::Rgb => &[0, 1, 2],
                png::ColorType::Rgba => &[0, 1, 2, 3],
                png::ColorType::Indexed => anyhow::bail!("Ungültiger 16-Bit-PNG-Farbtyp"),
            };
            let mut bytes = Vec::with_capacity(image.pixels.buffer().len() / 4 * channels.len());
            for pixel in image.pixels.typed_image::<U16x4>().unwrap().pixels() {
                for &channel in channels {
                    bytes.extend_from_slice(&pixel.0[channel].to_be_bytes());
                }
            }
            bytes.into()
        }
        _ => unreachable!("Skalierungsraster erfordert 8 oder 16 Bit"),
    })
}

pub fn encode_resized(
    image: &Raster,
    png_info: ResizeInfo,
    icc: Option<&[u8]>,
    metadata: &Metadata,
    preset: crate::Preset,
) -> Result<(Vec<u8>, &'static str)> {
    let (width, height) = (image.pixels.width(), image.pixels.height());
    let (depth, color) = (image.depth(), image.color);
    let packed = packed_samples(image)?;
    let samples = packed.as_ref();
    let mut bytes = Vec::new();
    let mut info = png::Info::with_size(width, height);
    info.color_type = color;
    info.bit_depth = depth;
    info.pixel_dims = png_info.density;
    info.source_gamma = png_info.gamma;
    info.icc_profile = icc.map(std::borrow::Cow::Borrowed);
    info.exif_metadata = metadata.exif.as_deref().map(std::borrow::Cow::Borrowed);
    let mut encoder = png::Encoder::with_info(&mut bytes, info)?;
    if let Some(xmp) = &metadata.xmp {
        encoder.add_itxt_chunk(XMP_KEY.to_owned(), std::str::from_utf8(xmp)?.to_owned())?;
    }
    if icc.is_none() && png_info.gamma.is_none() {
        encoder.set_source_srgb(
            png_info
                .intent
                .unwrap_or(png::SrgbRenderingIntent::Perceptual),
        );
    }
    let mut writer = encoder.write_header()?;
    writer.write_image_data(samples)?;
    writer.finish()?;
    let reference = inspect_metadata(&bytes, Some(metadata))?;
    ensure!(
        (
            reference.width,
            reference.height,
            reference.bit_depth,
            reference.color_type
        ) == (width, height, depth as u8, color)
            && reference.pixels == <[u8; 32]>::from(Sha256::digest(samples)),
        "PNG-Prüfung der skalierten Pixel fehlgeschlagen"
    );
    ensure!(
        reference.icc_digest == icc.map(|p| Sha256::digest(p).into()),
        "PNG-ICC-Prüfung fehlgeschlagen"
    );
    match optimize(&bytes, &reference, preset)? {
        crate::Candidate::Smaller(optimized) => Ok((optimized, "smaller_verified")),
        crate::Candidate::Original(reason) => Ok((bytes, reason)),
        crate::Candidate::Encoded(_) => unreachable!("PNG-Optimierung kodiert kein anderes Format"),
    }
}

pub fn for_webp(data: &[u8]) -> Result<crate::webp_image::Image> {
    use crate::webp_image::{Image, check_dimensions};
    metadata_hash(data)?;
    let mut chunks = &data[SIGNATURE.len()..];
    let mut metadata = Metadata::default();
    let mut has_icc = false;
    while !chunks.is_empty() {
        let chunk = take_chunk(&mut chunks)?;
        let kind = &chunk[4..8];
        let body = &chunk[8..chunk.len() - 4];
        match kind {
            b"IHDR" | b"IDAT" | b"IEND" => (),
            b"iCCP" => {
                ensure!(!has_icc, "Mehrere PNG-Farbprofile");
                has_icc = true;
            }
            b"eXIf" => ensure!(
                metadata.exif.replace(body.to_vec()).is_none(),
                "Mehrere EXIF-Blöcke"
            ),
            b"iTXt" => {
                let xmp = body
                    .strip_prefix(b"XML:com.adobe.xmp\0\0\0\0\0")
                    .context("Nur unkomprimiertes Standard-XMP ist nach WebP übertragbar")?;
                ensure!(
                    metadata.xmp.replace(xmp.to_vec()).is_none(),
                    "Mehrere XMP-Blöcke"
                );
            }
            _ => anyhow::bail!(
                "PNG-Block {} kann derzeit nicht unverändert nach WebP übernommen werden",
                String::from_utf8_lossy(kind)
            ),
        }
    }
    let mut decoder = png::Decoder::new(Cursor::new(data));
    decoder.ignore_checksums(false);
    decoder.set_limits(png::Limits { bytes: MAX_BYTES });
    let mut reader = decoder.read_info()?;
    let info = reader.info();
    let (width, height) = (info.width, info.height);
    check_dimensions(width, height)?;
    ensure!(
        info.bit_depth == png::BitDepth::Eight
            && matches!(info.color_type, png::ColorType::Rgb | png::ColorType::Rgba),
        "WebP-Export erfordert ein RGB- oder RGBA-PNG mit 8 Bit pro Kanal"
    );
    let alpha = info.color_type == png::ColorType::Rgba;
    if has_icc {
        metadata.icc = Some(
            info.icc_profile
                .as_deref()
                .context("PNG-Farbprofil konnte nicht gelesen werden")?
                .to_vec(),
        );
    }
    let mut pixels = vec![
        0;
        reader
            .output_buffer_size()
            .context("PNG-Pixelpuffer zu groß")?
    ];
    reader.next_frame(&mut pixels)?;
    reader.finish()?;
    if !alpha {
        pixels = pixels
            .chunks_exact(3)
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect();
    }
    Ok(Image {
        width,
        height,
        alpha,
        pixels,
        metadata,
        source_is_vp8: false,
    })
}

pub fn optimize(
    source_bytes: &[u8],
    reference: &Fingerprint,
    preset: crate::Preset,
) -> Result<crate::Candidate> {
    use crate::Preset;
    let level = match preset {
        Preset::Fast | Preset::FastRgba => 1,
        Preset::Thorough => 4,
        Preset::WebpMaxLossless => anyhow::bail!("WebP-Preset für PNG nicht zulässig"),
        Preset::Adaptive => return adaptive::optimize(source_bytes, reference),
        Preset::SmallestPixelExact | Preset::SmallestPixelExactRgba => {
            return strict::smallest(
                source_bytes,
                reference,
                preset == Preset::SmallestPixelExact,
            );
        }
    };
    optimize_level(source_bytes, reference, level)
}

fn optimize_level(
    source_bytes: &[u8],
    reference: &Fingerprint,
    level: u8,
) -> Result<crate::Candidate> {
    use crate::Candidate;
    let candidate = strict::encode_oxipng(source_bytes, level)?;
    if candidate == source_bytes {
        return Ok(Candidate::Original("no_savings"));
    }
    Ok(match transplant_idat(source_bytes, &candidate)? {
        Some(bytes) if bytes.len() >= source_bytes.len() => Candidate::Original("no_savings"),
        Some(bytes) if inspect(&bytes)? == *reference => Candidate::Smaller(bytes),
        _ => Candidate::Original("properties_changed"),
    })
}
