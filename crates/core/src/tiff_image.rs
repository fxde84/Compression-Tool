use crate::resize::{Raster, check_dimensions};
use crate::{Metadata, Preset, Resampling, ResizeSettings, Size, extension};
use anyhow::{Result, bail, ensure};
use fast_image_resize::{PixelType, images::Image, pixels::U16x4};
use png::ColorType;
use std::{borrow::Cow, io::Cursor};
use tiff::decoder::Decoder;
use tiff::encoder::{Compression, DeflateLevel, TiffEncoder, TiffValue, colortype};
use tiff::tags::{ExtraSamples, Tag, Type};

const XMP: Tag = Tag::Unknown(700);

pub fn has_signature(bytes: &[u8]) -> bool {
    matches!(
        bytes.get(..4),
        Some(b"II\x2a\0" | b"MM\0\x2a" | b"II\x2b\0" | b"MM\0\x2b")
    )
}

pub fn original_size(source: &[u8], destination: &std::path::Path) -> Option<ResizeSettings> {
    (has_signature(source) || matches!(extension(destination).as_str(), "tif" | "tiff")).then_some(
        ResizeSettings {
            size: Size::Percent { percent: 100.0 },
            allow_upscale: false,
            resampling: Resampling::Nearest,
            metadata: Default::default(),
        },
    )
}

fn blob(decoder: &mut Decoder<Cursor<&[u8]>>, tag: Tag, limit: usize) -> Result<Option<Vec<u8>>> {
    let mut directory = decoder.image_ifd();
    let Some(entry) = directory.find_entry(tag) else {
        return Ok(None);
    };
    ensure!(
        matches!(entry.field_type(), Type::BYTE | Type::UNDEFINED)
            && (1..=limit as u64).contains(&entry.count()),
        "Ungültiger TIFF-Datenblock {tag:?}"
    );
    let mut bytes = vec![0; entry.count() as usize];
    let read = directory.find_tag_bytes(tag, &mut bytes, 0)?;
    ensure!(read == Some(bytes.len()), "TIFF-Datenblock abgeschnitten");
    Ok(Some(bytes))
}

pub fn decode(bytes: &[u8]) -> Result<(Raster, Metadata, Option<u8>)> {
    ensure!(
        matches!(bytes.get(..4), Some(b"II\x2a\0" | b"MM\0\x2a")),
        "BigTIFF wird noch nicht unterstützt"
    );
    let mut decoder = Decoder::new(Cursor::new(bytes))?;
    ensure!(
        !decoder.more_images() && decoder.image_ifd().find_entry(Tag::SubIfd).is_none(),
        "Mehrseitiges TIFF oder TIFF mit Unterbildern wird noch nicht unterstützt"
    );
    ensure!(
        decoder
            .image_ifd()
            .find_entry(Tag::Unknown(37724))
            .is_none(),
        "TIFF mit Photoshop-Ebenen wird noch nicht unterstützt"
    );
    let orientation: Option<u8> = decoder.find_tag_unsigned(Tag::Orientation)?;
    ensure!(
        orientation.is_none_or(|v| (1..=8).contains(&v)),
        "Ungültige TIFF-Ausrichtung"
    );
    let photo: u16 = decoder.get_tag_unsigned(Tag::PhotometricInterpretation)?;
    let count: u16 = decoder
        .find_tag_unsigned(Tag::SamplesPerPixel)?
        .unwrap_or(1);
    let extra = decoder
        .find_tag_unsigned_vec::<u16>(Tag::ExtraSamples)?
        .unwrap_or_default();
    let color = match (photo, count, extra.as_slice()) {
        (0 | 1, 1, []) => ColorType::Grayscale,
        (1, 2, [2]) => ColorType::GrayscaleAlpha,
        (2, 3, []) => ColorType::Rgb,
        (2, 4, [2]) => ColorType::Rgba,
        _ => bail!("TIFF benötigt Graustufen oder RGB, optional mit unassoziiertem Alpha"),
    };
    ensure!(
        decoder
            .find_tag_unsigned::<u16>(Tag::PlanarConfiguration)?
            .unwrap_or(1)
            == 1,
        "TIFF mit getrennten Kanalebenen wird noch nicht unterstützt"
    );
    let bits = decoder.get_tag_u16_vec(Tag::BitsPerSample)?;
    ensure!(
        bits.len() == usize::from(count)
            && matches!(bits[0], 8 | 16)
            && bits.iter().all(|b| *b == bits[0]),
        "TIFF erfordert 8 oder 16 Bit je Kanal"
    );
    if let Some(formats) = decoder.find_tag_unsigned_vec::<u16>(Tag::SampleFormat)? {
        ensure!(
            formats.iter().all(|v| *v == 1),
            "TIFF erfordert vorzeichenlose Ganzzahlen"
        );
    }
    let metadata = Metadata {
        icc: blob(&mut decoder, Tag::IccProfile, bytes.len())?,
        xmp: blob(&mut decoder, XMP, crate::xmp::MAX_BYTES)?,
        exif: None,
    };
    if metadata.icc.is_none() {
        let directory = decoder.image_ifd();
        ensure!(
            [301, 318, 319].into_iter().all(|tag| directory
                .find_entry(Tag::from_u16_exhaustive(tag))
                .is_none()),
            "TIFF mit eigener Farbkalibrierung erfordert ein ICC-Profil"
        );
    }
    let (width, height) = decoder.dimensions()?;
    let size = usize::from(bits[0] / 8);
    let pixel_type = if size == 1 {
        PixelType::U8x4
    } else {
        PixelType::U16x4
    };
    check_dimensions(width, height, pixel_type)?;
    let mut pixels = Image::new(width, height, pixel_type);
    if color == ColorType::Rgba {
        decoder.read_image_bytes(pixels.buffer_mut())?;
    } else {
        let stride = color.samples() * size;
        let mut packed = vec![0; width as usize * height as usize * stride];
        decoder.read_image_bytes(&mut packed)?;
        for (src, dst) in packed
            .chunks_exact(stride)
            .zip(pixels.buffer_mut().chunks_exact_mut(4 * size))
        {
            if color == ColorType::Rgb {
                dst[..3 * size].copy_from_slice(src);
            } else {
                for channel in dst[..3 * size].chunks_exact_mut(size) {
                    channel.copy_from_slice(&src[..size]);
                }
            }
            if color == ColorType::GrayscaleAlpha {
                dst[3 * size..].copy_from_slice(&src[size..]);
            } else {
                dst[3 * size..].fill(0xff);
            }
        }
    }
    Ok((Raster { pixels, color }, metadata, orientation))
}

// The ICC tag requires TIFF type UNDEFINED. Plain byte slices encode as BYTE.
struct IccBytes<'a>(&'a [u8]);

impl TiffValue for IccBytes<'_> {
    const BYTE_LEN: u8 = 1;
    const FIELD_TYPE: Type = Type::UNDEFINED;
    fn count(&self) -> usize {
        self.0.len()
    }
    fn data(&self) -> Cow<'_, [u8]> {
        Cow::Borrowed(self.0)
    }
}

fn write_image<C: colortype::ColorType>(
    encoder: &mut TiffEncoder<Cursor<&mut Vec<u8>>>,
    image: &Raster,
    samples: &[C::Inner],
    icc: Option<&[u8]>,
    xmp: Option<&[u8]>,
) -> Result<()>
where
    [C::Inner]: TiffValue,
{
    let mut writer = encoder.new_image::<C>(image.pixels.width(), image.pixels.height())?;
    if matches!(image.color, ColorType::GrayscaleAlpha | ColorType::Rgba) {
        writer.extra_samples(&[ExtraSamples::UnassociatedAlpha])?;
    }
    if let Some(profile) = icc {
        writer
            .encoder()
            .write_tag(Tag::IccProfile, IccBytes(profile))?;
    }
    if let Some(packet) = xmp {
        writer.encoder().write_tag(XMP, packet)?;
    }
    writer.write_data(samples)?;
    Ok(())
}

pub fn encode(
    image: &Raster,
    icc: Option<&[u8]>,
    xmp: Option<&[u8]>,
    preset: Preset,
) -> Result<Vec<u8>> {
    let channels: &[usize] = match image.color {
        ColorType::Grayscale => &[0],
        ColorType::GrayscaleAlpha => &[0, 3],
        ColorType::Rgb => &[0, 1, 2],
        ColorType::Rgba => &[0, 1, 2, 3],
        ColorType::Indexed => bail!("TIFF benötigt ein aufgelöstes Farbraster"),
    };
    let gray = channels.len() <= 2;
    let mut bytes = Vec::new();
    let level = match preset {
        Preset::Fast => DeflateLevel::Fast,
        Preset::Thorough => DeflateLevel::Best,
    };
    let mut encoder =
        TiffEncoder::new(Cursor::new(&mut bytes))?.with_compression(Compression::Deflate(level));
    if image.depth() == png::BitDepth::Eight {
        let samples: Vec<_> = image
            .pixels
            .buffer()
            .chunks_exact(4)
            .flat_map(|p| channels.iter().map(move |&i| p[i]))
            .collect();
        if gray {
            write_image::<colortype::Gray8>(&mut encoder, image, &samples, icc, xmp)?;
        } else {
            write_image::<colortype::RGB8>(&mut encoder, image, &samples, icc, xmp)?;
        }
    } else {
        let typed = image.pixels.typed_image::<U16x4>().unwrap();
        let samples: Vec<_> = typed
            .pixels()
            .iter()
            .flat_map(|p| channels.iter().map(move |&i| p.0[i]))
            .collect();
        if gray {
            write_image::<colortype::Gray16>(&mut encoder, image, &samples, icc, xmp)?;
        } else {
            write_image::<colortype::RGB16>(&mut encoder, image, &samples, icc, xmp)?;
        }
    }
    let (decoded, metadata, _) = decode(&bytes)?;
    ensure!(
        decoded.color == image.color
            && decoded.depth() == image.depth()
            && (decoded.pixels.width(), decoded.pixels.height())
                == (image.pixels.width(), image.pixels.height())
            && decoded.pixels.buffer() == image.pixels.buffer()
            && metadata.icc.as_deref() == icc
            && metadata.xmp.as_deref() == xmp,
        "TIFF-Prüfung von Pixeln oder Metadaten fehlgeschlagen"
    );
    Ok(bytes)
}
