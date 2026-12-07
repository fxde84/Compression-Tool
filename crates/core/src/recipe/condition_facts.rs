use crate::{
    PerformanceLimits, Source, copy_original, extension, gif_image, heic_image, jxl_image,
    performance, png_image::MAX_BYTES, psd_image, resize::Raster, tiff_image, webp_image,
};
use anyhow::{Context, Result, bail, ensure};
use std::{io::Cursor, path::Path};

/// File naming and recipe routing must agree on the detected image format.
pub(crate) fn source_format(source: &Source, source_name: &Path) -> Result<&'static str> {
    let data = &source.bytes;
    let format = if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        "png"
    } else if data.starts_with(&[0xff, 0xd8]) {
        "jpeg"
    } else if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP") {
        "webp"
    } else if psd_image::has_signature(data) {
        "psd"
    } else if tiff_image::has_signature(data) {
        "tiff"
    } else if gif_image::has_signature(data) {
        "gif"
    } else if jxl_image::has_signature(data) {
        "jxl"
    } else if heic_image::has_signature(data) {
        "heic"
    } else {
        bail!("Quellformat für die Variantenbedingungen konnte nicht erkannt werden");
    };
    let ext = extension(source_name);
    ensure!(
        super::format_family(&ext) == super::format_family(format),
        "Dateiendung .{ext} widerspricht dem erkannten Quellformat {format}"
    );
    Ok(format)
}

pub(crate) struct ConditionFacts {
    pub format: &'static str,
    pub dimensions: Option<(u32, u32)>,
    pub transparent: Option<bool>,
}

impl ConditionFacts {
    pub(crate) fn inspect(
        source: &Source,
        format: &'static str,
        need_dimensions: bool,
        need_transparency: bool,
        limits: &PerformanceLimits,
    ) -> Result<Self> {
        let data = &source.bytes;
        // Check the allocation estimate before decoding pixels, even for master-copy variants.
        let size = (need_dimensions || need_transparency && format != "jpeg")
            .then(|| copy_original::dimensions(data, format, need_dimensions))
            .transpose()?;
        let transparent = if !need_transparency {
            None
        } else if format == "jpeg" {
            Some(false)
        } else {
            let (width, height) = size.context("Quellmaße für die Transparenzprüfung fehlen")?;
            limits.check_input(performance::source_weight(data.len() as u64, width, height))?;
            Some(transparent_pixels(data, format)?)
        };
        Ok(Self {
            format,
            dimensions: size.filter(|_| need_dimensions),
            transparent,
        })
    }
}

fn transparent_pixels(data: &[u8], format: &str) -> Result<bool> {
    match format {
        "png" => png_transparency(data),
        "webp" => Ok(webp_image::read(data)?
            .pixels
            .chunks_exact(4)
            .any(|p| p[3] < 255)),
        "psd" => Ok(raster_transparency(&psd_image::decode(data)?.0)),
        "tiff" => Ok(raster_transparency(&tiff_image::decode(data)?.0)),
        "heic" => Ok(raster_transparency(&heic_image::decode(data)?.0)),
        "jxl" => jxl_image::has_transparent_pixels(data),
        "gif" => {
            let (info, _) = gif_image::inspect(data)?;
            let mut transparent = false;
            // visit() sets each composited frame's color type from its visible alpha.
            gif_image::visit(data, &info, false, |frame| {
                transparent |= frame.has_alpha();
                Ok(())
            })?;
            Ok(transparent)
        }
        _ => bail!("Transparenzprüfung für {format} wird nicht unterstützt"),
    }
}

fn raster_transparency(raster: &Raster) -> bool {
    let sample_bytes = if raster.depth() == png::BitDepth::Sixteen {
        2
    } else {
        1
    };
    alpha_below_max(raster.pixels.buffer(), 4, sample_bytes)
}

fn alpha_below_max(pixels: &[u8], channels: usize, sample_bytes: usize) -> bool {
    let stride = channels * sample_bytes;
    pixels
        .chunks_exact(stride)
        .any(|p| p[stride - sample_bytes..].iter().any(|&v| v != 255))
}

fn png_transparency(data: &[u8]) -> Result<bool> {
    let mut decoder = png::Decoder::new(Cursor::new(data));
    decoder.set_limits(png::Limits { bytes: MAX_BYTES });
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    // Expand the actual palette indices and tRNS keys. Keep 16-bit samples at full precision.
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder.read_info()?;
    ensure!(
        reader.info().animation_control.is_none(),
        "Transparenzprüfung unterstützt statische PNG-Bilder"
    );
    let (color, depth) = reader.output_color_type();
    if matches!(color, png::ColorType::Rgb | png::ColorType::Grayscale) {
        return Ok(false);
    }
    let size = reader
        .output_buffer_size()
        .filter(|&n| n <= MAX_BYTES)
        .context("PNG-Pixelpuffer überschreitet die Prüfgrenze von 128 MiB")?;
    let mut buffer = vec![0; size];
    let frame = reader.next_frame(&mut buffer)?;
    reader.finish()?;
    Ok(alpha_below_max(
        &buffer[..frame.buffer_size()],
        color.samples(),
        if depth == png::BitDepth::Sixteen {
            2
        } else {
            1
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Metadata, Preset};
    use std::borrow::Cow;

    #[test]
    fn palette_transparency_requires_a_referenced_nonopaque_entry() -> Result<()> {
        for (index, expected) in [(0u8, false), (1, true)] {
            let mut data = Vec::new();
            let mut png = png::Encoder::new(&mut data, 1, 1);
            png.set_color(png::ColorType::Indexed);
            png.set_palette(&[255, 0, 0, 150, 0, 0][..]);
            png.set_trns(&[255, 127][..]);
            png.write_header()?.write_image_data(&[index])?;
            assert_eq!(png_transparency(&data)?, expected);
        }
        Ok(())
    }

    #[test]
    fn compares_full_precision_alpha_in_png_tiff_and_jxl() -> Result<()> {
        for alpha in [u16::MAX, u16::MAX - 1] {
            let mut data = Vec::new();
            let mut png = png::Encoder::new(&mut data, 1, 1);
            png.set_color(png::ColorType::GrayscaleAlpha);
            png.set_depth(png::BitDepth::Sixteen);
            let [hi, lo] = alpha.to_be_bytes();
            png.write_header()?.write_image_data(&[31, 95, hi, lo])?;
            let raster = crate::png_image::for_resize(&data)?.0;
            let tiff = tiff_image::encode(&raster, None, None, Preset::Fast)?;
            let jxl = jxl_image::encode(&raster, None, &Metadata::default(), Preset::Fast)?;
            for (format, bytes) in [("png", data), ("tiff", tiff), ("jxl", jxl)] {
                assert_eq!(
                    transparent_pixels(&bytes, format)?,
                    alpha != u16::MAX,
                    "{format}"
                );
            }
        }
        Ok(())
    }

    #[test]
    fn gif_checks_composited_pixels_in_later_frames() -> Result<()> {
        let mut bytes = Vec::new();
        {
            let mut writer = gif::Encoder::new(&mut bytes, 2, 1, &[0, 0, 0, 99, 99, 99])?;
            writer.write_frame(&gif::Frame {
                width: 2,
                height: 1,
                transparent: Some(0),
                dispose: gif::DisposalMethod::Background,
                buffer: Cow::Borrowed(&[1, 1]),
                ..Default::default()
            })?;
            writer.write_frame(&gif::Frame {
                width: 1,
                height: 1,
                buffer: Cow::Borrowed(&[1]),
                ..Default::default()
            })?;
        }
        assert!(!gif_image::decode(&bytes)?.0.has_alpha());
        assert!(transparent_pixels(&bytes, "gif")?);
        Ok(())
    }
}
