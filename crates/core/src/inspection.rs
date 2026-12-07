use crate::{
    gif_image, heic_image, jpeg_image, png_image, read_source, resize::Raster, tiff_image,
    webp_image,
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{io::Cursor, path::Path};

/// Read and validate a single image without naming or creating a destination.
pub fn check_image(path: &Path) -> Result<Value> {
    let source = read_source(path)?;
    let data = &source.bytes;
    let mut result = if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        let info = png_image::inspect(data)?;
        json!({"format": "png", "width": info.width, "height": info.height,
               "color_type": format!("{:?}", info.color_type), "bit_depth": info.bit_depth,
               "rgba16_sha256": png_rgba16_hash(data)?})
    } else if data.starts_with(&[0xff, 0xd8]) {
        let info = jpeg_image::inspect(data)?;
        json!({"format": "jpeg", "width": info.width, "height": info.height,
               "color_type": format!("{:?}", info.colorspace), "bit_depth": 8})
    } else if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP") {
        let info = webp_image::read(data)?;
        json!({"format": "webp", "width": info.width, "height": info.height,
               "color_type": if info.alpha { "Rgba" } else { "Rgb" }, "bit_depth": 8})
    } else {
        let (image, format): (Raster, &str) = if tiff_image::has_signature(data) {
            (tiff_image::decode(data)?.0, "tiff")
        } else if crate::psd_image::has_signature(data) {
            (crate::psd_image::decode(data)?.0, "psd")
        } else if heic_image::has_signature(data) {
            (heic_image::decode(data)?.0, "heic")
        } else if gif_image::has_signature(data) {
            (gif_image::decode(data)?.0, "gif")
        } else {
            bail!("Bildprüfung unterstützt PNG, JPEG, WebP, TIFF, HEIC, GIF und PSD");
        };
        json!({"format": format, "width": image.pixels.width(), "height": image.pixels.height(),
               "color_type": format!("{:?}", image.color), "bit_depth": image.depth() as u8})
    };
    result["bytes"] = json!(data.len());
    result["sha256"] = json!(source.sha256);
    Ok(result)
}

// Hash straight RGBA in row order before applying any profile or orientation.
// Expansion resolves palettes and transparency keys without losing hidden RGB or 16-bit samples.
fn png_rgba16_hash(data: &[u8]) -> Result<String> {
    let mut decoder = png::Decoder::new(Cursor::new(data));
    decoder.set_limits(png::Limits {
        bytes: png_image::MAX_BYTES,
    });
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::ALPHA);
    let mut reader = decoder.read_info()?;
    let size = reader
        .output_buffer_size()
        .context("PNG-Pixelpuffer zu groß")?;
    ensure!(
        size <= png_image::MAX_BYTES,
        "Expandiertes PNG überschreitet das Prüflimit von 128 MiB"
    );
    let mut decoded = vec![0; size];
    let frame = reader.next_frame(&mut decoded)?;
    reader.finish()?;
    let sample_bytes = match frame.bit_depth {
        png::BitDepth::Sixteen => 2,
        png::BitDepth::Eight => 1,
        _ => bail!("PNG-Prüfung benötigt expandierte Farbwerte"),
    };
    let stride = sample_bytes * frame.color_type.samples();
    let mut hash = Sha256::new();
    let mut buffer = Vec::with_capacity(4096 * 8);
    for block in decoded[..frame.buffer_size()].chunks(4096 * stride) {
        buffer.clear();
        for pixel in block.chunks_exact(stride) {
            let sample = |i: usize| {
                if sample_bytes == 1 {
                    [pixel[i]; 2]
                } else {
                    [pixel[2 * i], pixel[2 * i + 1]]
                }
            };
            let first = sample(0);
            let rgba = match frame.color_type {
                png::ColorType::Grayscale => [first, first, first, [255; 2]],
                png::ColorType::GrayscaleAlpha => [first, first, first, sample(1)],
                png::ColorType::Rgb => [first, sample(1), sample(2), [255; 2]],
                png::ColorType::Rgba => [first, sample(1), sample(2), sample(3)],
                png::ColorType::Indexed => bail!("PNG-Palette wurde nicht aufgelöst"),
            };
            buffer.extend_from_slice(rgba.as_flattened());
        }
        hash.update(&buffer);
    }
    Ok(format!("{:x}", hash.finalize()))
}
