use crate::{heic_image, jxl_image, photo::Tags, png_image, resize::check_dimensions, tiff_image};
use anyhow::{Error, Result, bail, ensure};
use fast_image_resize::PixelType;
use jxl_oxide::PixelFormat;
use png::{BitDepth, ColorType};

/// Prepare the verified export for the WebView, retaining its native dimensions and alpha.
/// Formats supported directly by the browser keep their original bytes and color metadata.
pub(super) fn proof_display_image(bytes: Vec<u8>, format: &str) -> Result<Vec<u8>> {
    let (mut raster, metadata, orientation) = match format {
        "png" | "jpg" | "jpeg" | "jpe" | "webp" | "gif" | "avif" => return Ok(bytes),
        "jxl" => return jxl_png(&bytes),
        "psd" => {
            let (raster, metadata) = crate::psd_image::decode(&bytes)?;
            drop(bytes);
            return psd_raster_png(&raster, metadata.icc.as_deref());
        }
        "heic" | "heif" => {
            let (image, metadata) = heic_image::decode(&bytes)?;
            // The HEIC decoder already applies the container's display transform.
            (image, metadata, 1)
        }
        "tif" | "tiff" => {
            let (image, metadata, orientation) = tiff_image::decode(&bytes)?;
            let tags = Tags::parse(None, metadata.xmp.clone())?;
            let orientation = orientation
                .or_else(|| tags.xmp?.common_orientation())
                .unwrap_or(1);
            (image, metadata, orientation)
        }
        _ => bail!("Dieses Bildformat kann im Prüfbogen nicht angezeigt werden."),
    };
    drop(bytes);
    if orientation != 1 {
        raster.pixels = crate::exif::orient(&raster.pixels, orientation);
    }
    let mut info = png::Info::with_size(raster.pixels.width(), raster.pixels.height());
    info.color_type = raster.color;
    info.bit_depth = raster.depth();
    info.icc_profile = metadata.icc.map(Into::into);
    display_png(info, &png_image::packed_samples(&raster)?)
}

fn display_png(info: png::Info<'_>, samples: &[u8]) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::with_info(&mut bytes, info)?;
    encoder.set_compression(png::Compression::Fastest);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(samples)?;
    writer.finish()?;
    Ok(bytes)
}

/// Display the merged RGB8 PSD using its straight RGBA pixels and source profile.
pub(crate) fn psd_raster_png(
    raster: &crate::resize::Raster,
    icc: Option<&[u8]>,
) -> Result<Vec<u8>> {
    let mut info = png::Info::with_size(raster.pixels.width(), raster.pixels.height());
    info.color_type = ColorType::Rgba;
    info.bit_depth = BitDepth::Eight;
    info.icc_profile = icc.map(Into::into);
    if icc.is_none() {
        info.srgb = Some(png::SrgbRenderingIntent::Perceptual);
    }
    display_png(info, raster.pixels.buffer())
}

fn jxl_png(bytes: &[u8]) -> Result<Vec<u8>> {
    let header = jxl_image::header(bytes)?;
    let high_depth = header.bits_per_sample.max(header.alpha_bits) > 8;
    check_dimensions(
        header.xsize,
        header.ysize,
        if high_depth {
            PixelType::U16x4
        } else {
            PixelType::U8x4
        },
    )?;
    let image = jxl_image::read(bytes)?;
    let mut info = png::Info::with_size(image.width(), image.height());
    info.color_type = match image.pixel_format() {
        PixelFormat::Gray => ColorType::Grayscale,
        PixelFormat::Graya => ColorType::GrayscaleAlpha,
        PixelFormat::Rgb => ColorType::Rgb,
        PixelFormat::Rgba => ColorType::Rgba,
        _ => bail!("Der Prüfbogen unterstützt JPEG XL in RGB oder Graustufen."),
    };
    info.icc_profile = Some(image.rendered_icc().into());
    let count = info.width as usize * info.height as usize * info.color_type.samples();
    let render = image.render_frame(0).map_err(Error::from_boxed)?;
    let mut stream = render.stream();
    let mut samples;
    if high_depth {
        info.bit_depth = BitDepth::Sixteen;
        samples = Vec::with_capacity(count * 2);
        let mut block = [0u16; 4096];
        while samples.len() < count * 2 {
            let n = stream.write_to_buffer(&mut block);
            ensure!(n > 0, "JPEG-XL-Pixelraster ist unvollständig");
            samples.extend(block[..n].iter().flat_map(|x| x.to_be_bytes()));
        }
    } else {
        info.bit_depth = BitDepth::Eight;
        samples = vec![0u8; count];
        ensure!(
            stream.write_to_buffer(&mut samples) == count,
            "JPEG-XL-Pixelraster ist unvollständig"
        );
    }
    display_png(info, &samples)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Metadata, Preset, resize::Raster};
    use fast_image_resize::images::Image;

    #[test]
    fn tiff_and_jxl_keep_16_bit_color_and_alpha_at_native_size() -> Result<()> {
        let (w, h) = (65, 27);
        let samples = (0..w * h * 4)
            .flat_map(|i| ((i * 13 + 19) as u16).to_ne_bytes())
            .collect();
        let raster = Raster {
            pixels: Image::from_vec_u8(w, h, samples, PixelType::U16x4)?,
            color: ColorType::Rgba,
        };
        let tiff = tiff_image::encode(&raster, None, None, Preset::Fast)?;
        let jxl = jxl_image::encode(&raster, None, &Metadata::default(), Preset::Fast)?;
        for (format, bytes) in [("tiff", tiff), ("jxl", jxl)] {
            let display = proof_display_image(bytes, format)?;
            let (decoded, _, _) = png_image::for_resize(&display)?;
            assert_eq!(decoded.depth(), raster.depth());
            assert_eq!((decoded.pixels.width(), decoded.pixels.height()), (w, h));
            assert_eq!(decoded.pixels.buffer(), raster.pixels.buffer(), "{format}");
        }
        Ok(())
    }

    #[test]
    fn heic_keeps_alpha_and_color_for_the_sheet() -> Result<()> {
        let (w, h) = (32, 32);
        let samples = (0..w * h)
            .flat_map(|i| [137, 42, 195, (i % 256) as u8])
            .collect();
        let raster = Raster {
            pixels: Image::from_vec_u8(w, h, samples, PixelType::U8x4)?,
            color: ColorType::Rgba,
        };
        let bytes = heic_image::encode(&raster, None, &Metadata::default(), Preset::Fast, None)?;
        let (decoded, _, _) = png_image::for_resize(&proof_display_image(bytes, "heic")?)?;
        assert_eq!((decoded.pixels.width(), decoded.pixels.height()), (w, h));
        assert_eq!(decoded.pixels.buffer(), raster.pixels.buffer());
        Ok(())
    }
}
