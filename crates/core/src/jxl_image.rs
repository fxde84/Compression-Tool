use crate::{Metadata, Preset, png_image::MAX_BYTES, resize::Raster};
use anyhow::{Context, Error, Result, bail, ensure};
use fast_image_resize::pixels::U16x4;
use gamut_core::{
    Dimensions, EncodeImage, Gray8, Gray16, GrayAlpha8, GrayAlpha16, ImageRef, Pixel, Rgb8, Rgb16,
    Rgba8, Rgba16,
};
use gamut_jxl::{ColorSpec, Container, Effort, JxlEncoder};
use jxl_oxide::{AllocTracker, AuxBoxData, FrameBufferSample, InitializeResult, JxlImage};
use png::ColorType;
mod decoder;
mod icc;
pub use decoder::restore;
pub(crate) use decoder::{dimensions, header};

pub fn has_signature(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xff, 0x0a]) || bytes.starts_with(b"\0\0\0\x0cJXL \r\n\x87\n")
}

fn encoder(preset: Preset) -> JxlEncoder {
    JxlEncoder::lossless()
        .with_container(Container::IsoBmff)
        .with_effort(match preset {
            Preset::Fast => Effort::Falcon,
            _ => Effort::Tortoise,
        })
}

pub(super) fn read(bytes: &[u8]) -> Result<JxlImage> {
    let mut reader = JxlImage::builder()
        .alloc_tracker(AllocTracker::with_limit(4 * MAX_BYTES))
        .build_uninit();
    // Consume the complete container, including metadata boxes after the last frame.
    let consumed = reader.feed_bytes(bytes).map_err(Error::from_boxed)?;
    let InitializeResult::Initialized(mut image) = reader.try_init().map_err(Error::from_boxed)?
    else {
        bail!("Unvollständiger JPEG-XL-Bildkopf")
    };
    let tail = image
        .feed_bytes(&bytes[consumed..])
        .map_err(Error::from_boxed)?;
    ensure!(consumed + tail == bytes.len(), "Unvollständige JPEG-XL-Box");
    image.finalize().map_err(Error::from_boxed)?;
    ensure!(
        image.is_loading_done()
            && image.num_loaded_frames() == 1
            && image.image_header().metadata.animation.is_none(),
        "JPEG XL erfordert ein vollständiges Einzelbild"
    );
    Ok(image)
}

pub(super) fn naming_metadata(bytes: &[u8]) -> Result<Metadata> {
    let image = read(bytes)?;
    let exif = match image.aux_boxes().first_exif().map_err(Error::from_boxed)? {
        AuxBoxData::Data(e) => Some(e.payload()[e.tiff_header_offset() as usize..].to_vec()),
        _ => None,
    };
    let xmp = match image.aux_boxes().first_xml() {
        AuxBoxData::Data(x) => Some(x.to_vec()),
        _ => None,
    };
    Ok(Metadata {
        exif,
        xmp,
        ..Default::default()
    })
}

pub(super) fn has_transparent_pixels(bytes: &[u8]) -> Result<bool> {
    let header = header(bytes)?;
    if header.alpha_bits == 0 {
        return Ok(false);
    }
    ensure!(
        header.alpha_bits <= 16 && header.alpha_exponent_bits == 0,
        "JPEG-XL-Transparenzprüfung unterstützt ganzzahliges Alpha bis 16 Bit"
    );
    let image = read(bytes)?;
    let format = image.pixel_format();
    ensure!(
        format.has_alpha(),
        "JPEG-XL-Alphakanal fehlt im dekodierten Raster"
    );
    let render = image.render_frame(0).map_err(Error::from_boxed)?;
    let mut stream = render.stream();
    let channels = format.channels();
    let mut buffer = vec![0u16; channels * 1024];
    loop {
        let count = stream.write_to_buffer(&mut buffer);
        if count == 0 {
            return Ok(false);
        }
        if buffer[..count]
            .chunks_exact(channels)
            .any(|pixel| pixel[channels - 1] < u16::MAX)
        {
            return Ok(true);
        }
    }
}

pub fn archive(jpeg: &[u8], preset: Preset) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    encoder(preset).recompress_jpeg(jpeg, &mut bytes)?;
    icc::ensure_readable(&mut bytes)?;
    ensure!(
        bytes.len() <= MAX_BYTES,
        "JPEG-XL-Archiv überschreitet das Eingabelimit zur Wiederherstellung"
    );
    ensure!(
        restore(&bytes)? == jpeg,
        "JPEG-Rekonstruktion weicht von der Originaldatei ab"
    );
    Ok(bytes)
}

fn encode_samples<P: Pixel>(
    encoder: &JxlEncoder,
    samples: &[P::Sample],
    dims: Dimensions,
    icc: Option<&[u8]>,
    metadata: &Metadata,
) -> Result<Vec<u8>>
where
    JxlEncoder: EncodeImage<P>,
    P::Sample: FrameBufferSample + PartialEq + Default,
{
    let mut bytes = encoder.encode_to_vec(ImageRef::<P>::new(samples, dims)?)?;
    if icc.is_some() {
        icc::ensure_readable(&mut bytes)?;
    }
    let image = read(&bytes)?;
    let exif = image.aux_boxes().first_exif().map_err(Error::from_boxed)?;
    let xml = image.aux_boxes().first_xml();
    ensure!(
        image.width() == dims.width
            && image.height() == dims.height
            && image.pixel_format().channels() == P::CHANNELS
            && !image.pixel_format().has_black()
            && image.image_header().metadata.bit_depth.bits_per_sample()
                == (size_of::<P::Sample>() * 8) as u32
            && image.original_icc() == icc
            && match exif {
                AuxBoxData::Data(e) =>
                    e.tiff_header_offset() == 0 && Some(e.payload()) == metadata.exif.as_deref(),
                _ => metadata.exif.is_none(),
            }
            && match xml {
                AuxBoxData::Data(x) => Some(x) == metadata.xmp.as_deref(),
                _ => metadata.xmp.is_none(),
            },
        "JPEG-XL-Prüfung der Bildeigenschaften oder Metadaten fehlgeschlagen"
    );
    let render = image.render_frame(0).map_err(Error::from_boxed)?;
    let mut stream = render.stream();
    let mut buffer = vec![P::Sample::default(); 4096];
    for chunk in samples.chunks(buffer.len()) {
        let output = &mut buffer[..chunk.len()];
        ensure!(
            stream.write_to_buffer(output) == chunk.len() && output == chunk,
            "JPEG-XL-Pixelprüfung fehlgeschlagen"
        );
    }
    Ok(bytes)
}

pub fn encode(
    image: &Raster,
    icc: Option<&[u8]>,
    metadata: &Metadata,
    preset: Preset,
) -> Result<Vec<u8>> {
    let mut encoder = encoder(preset);
    if let Some(profile) = icc {
        encoder = encoder.with_color(ColorSpec::Icc(profile.to_vec()));
    }
    if let Some(exif) = &metadata.exif {
        encoder = encoder.with_exif(exif);
    }
    if let Some(xmp) = &metadata.xmp {
        encoder = encoder.with_xmp(std::str::from_utf8(xmp).context("JPEG-XL-XMP benötigt UTF-8")?);
    }
    let dims = Dimensions::new(image.pixels.width(), image.pixels.height())?;
    let channels: &[usize] = match image.color {
        ColorType::Grayscale => &[0],
        ColorType::GrayscaleAlpha => &[0, 3],
        ColorType::Rgb => &[0, 1, 2],
        ColorType::Rgba => &[0, 1, 2, 3],
        ColorType::Indexed => bail!("JPEG XL erfordert ein aufgelöstes Farbraster"),
    };
    if image.depth() == png::BitDepth::Eight {
        let packed: Vec<_> = image
            .pixels
            .buffer()
            .chunks_exact(4)
            .flat_map(|p| channels.iter().map(move |&i| p[i]))
            .collect();
        match image.color {
            ColorType::Grayscale => encode_samples::<Gray8>(&encoder, &packed, dims, icc, metadata),
            ColorType::GrayscaleAlpha => {
                encode_samples::<GrayAlpha8>(&encoder, &packed, dims, icc, metadata)
            }
            ColorType::Rgb => encode_samples::<Rgb8>(&encoder, &packed, dims, icc, metadata),
            _ => encode_samples::<Rgba8>(&encoder, &packed, dims, icc, metadata),
        }
    } else {
        let typed = image
            .pixels
            .typed_image::<U16x4>()
            .context("16-Bit-Raster erwartet")?;
        let packed: Vec<_> = typed
            .pixels()
            .iter()
            .flat_map(|p| channels.iter().map(move |&i| p.0[i]))
            .collect();
        match image.color {
            ColorType::Grayscale => {
                encode_samples::<Gray16>(&encoder, &packed, dims, icc, metadata)
            }
            ColorType::GrayscaleAlpha => {
                encode_samples::<GrayAlpha16>(&encoder, &packed, dims, icc, metadata)
            }
            ColorType::Rgb => encode_samples::<Rgb16>(&encoder, &packed, dims, icc, metadata),
            _ => encode_samples::<Rgba16>(&encoder, &packed, dims, icc, metadata),
        }
    }
}
