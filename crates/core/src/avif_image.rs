use crate::{Metadata, Preset, resize::Raster};
use anyhow::{Context, Result, ensure};
use libavif_sys as avif;
use std::{ffi::CStr, ptr::NonNull, slice};

pub fn has_signature(data: &[u8]) -> bool {
    if data.get(4..8) != Some(b"ftyp") {
        return false;
    }
    let input = avif::avifROData {
        data: data.as_ptr(),
        size: data.len(),
    };
    unsafe { avif::avifPeekCompatibleFileType(&input) != 0 }
}

// Pair each libavif allocation with its matching destructor, including error paths.
struct Handle<T> {
    ptr: NonNull<T>,
    destroy: unsafe extern "C" fn(*mut T),
}

impl<T> Handle<T> {
    fn new(ptr: *mut T, destroy: unsafe extern "C" fn(*mut T)) -> Result<Self> {
        Ok(Self {
            ptr: NonNull::new(ptr).context("libavif: Speicheranforderung fehlgeschlagen")?,
            destroy,
        })
    }
}

impl<T> Drop for Handle<T> {
    fn drop(&mut self) {
        unsafe { (self.destroy)(self.ptr.as_ptr()) };
    }
}

#[derive(Default)]
struct Output(avif::avifRWData);

impl Drop for Output {
    fn drop(&mut self) {
        unsafe { avif::avifRWDataFree(&mut self.0) };
    }
}

fn checked(code: avif::avifResult) -> Result<()> {
    ensure!(
        code == avif::AVIF_RESULT_OK,
        "AVIF: {}",
        unsafe { CStr::from_ptr(avif::avifResultToString(code)) }.to_string_lossy()
    );
    Ok(())
}

// The owner is a live libavif image or encoded buffer for the duration of the borrow.
unsafe fn bytes(data: &avif::avifRWData) -> &[u8] {
    if data.size == 0 {
        &[]
    } else {
        unsafe { slice::from_raw_parts(data.data, data.size) }
    }
}

fn rgba_layout(image: &avif::avifImage) -> avif::avifRGBImage {
    let mut rgb = avif::avifRGBImage::default();
    unsafe { avif::avifRGBImageSetDefaults(&mut rgb, image) };
    rgb.format = avif::AVIF_RGB_FORMAT_RGBA;
    rgb.depth = 8;
    rgb.rowBytes = image.width * 4;
    rgb
}

pub fn encode(
    raster: &Raster,
    icc: Option<&[u8]>,
    metadata: &Metadata,
    preset: Preset,
    quality: Option<u8>,
) -> Result<Vec<u8>> {
    let (width, height) = (raster.pixels.width(), raster.pixels.height());
    ensure!(
        raster.depth() == png::BitDepth::Eight,
        "AVIF-Ausgabe erfordert 8 Bit pro Kanal"
    );
    let gray = matches!(
        raster.color,
        png::ColorType::Grayscale | png::ColorType::GrayscaleAlpha
    );
    let alpha = matches!(
        raster.color,
        png::ColorType::Rgba | png::ColorType::GrayscaleAlpha
    );
    let format = if gray {
        avif::AVIF_PIXEL_FORMAT_YUV400
    } else {
        avif::AVIF_PIXEL_FORMAT_YUV444
    };
    let mut output = Output::default();
    // libavif copies the metadata and reads the packed RGBA input during RGBToYUV.
    // The output buffer remains owned by Output until verification and copying finish.
    unsafe {
        let mut owner = Handle::new(
            avif::avifImageCreate(width, height, 8, format),
            avif::avifImageDestroy,
        )?;
        let image = owner.ptr.as_mut();
        image.yuvRange = avif::AVIF_RANGE_FULL;
        image.matrixCoefficients = if quality.is_none() && !gray {
            avif::AVIF_MATRIX_COEFFICIENTS_IDENTITY
        } else {
            avif::AVIF_MATRIX_COEFFICIENTS_BT601
        } as u16;
        if icc.is_none() {
            image.colorPrimaries = avif::AVIF_COLOR_PRIMARIES_BT709 as u16;
            image.transferCharacteristics = avif::AVIF_TRANSFER_CHARACTERISTICS_SRGB as u16;
        }
        if let Some(p) = icc {
            checked(avif::avifImageSetProfileICC(image, p.as_ptr(), p.len()))?;
        }
        if let Some(p) = &metadata.exif {
            checked(avif::avifImageSetMetadataExif(image, p.as_ptr(), p.len()))?;
        }
        if let Some(p) = &metadata.xmp {
            checked(avif::avifImageSetMetadataXMP(image, p.as_ptr(), p.len()))?;
        }
        let mut rgb = rgba_layout(image);
        rgb.ignoreAlpha = i32::from(!alpha);
        rgb.pixels = raster.pixels.buffer().as_ptr().cast_mut();
        checked(avif::avifImageRGBToYUV(image, &rgb))?;

        let mut encoder = Handle::new(avif::avifEncoderCreate(), avif::avifEncoderDestroy)?;
        let settings = encoder.ptr.as_mut();
        settings.maxThreads = 1;
        settings.speed = match preset {
            Preset::Fast => 8,
            _ => 4,
        };
        settings.quality = i32::from(quality.unwrap_or(100));
        settings.qualityAlpha = avif::AVIF_QUALITY_LOSSLESS as i32;
        // SINGLE permits omission of an opaque alpha plane. Preserve explicit RGBA.
        if alpha {
            checked(avif::avifEncoderAddImage(
                settings,
                image,
                1,
                avif::AVIF_ADD_IMAGE_FLAG_NONE,
            ))?;
            checked(avif::avifEncoderFinish(settings, &mut output.0))?;
        } else {
            checked(avif::avifEncoderWrite(settings, image, &mut output.0))?;
        }
        let encoded = bytes(&output.0);
        verify(encoded, raster, alpha, icc, metadata, quality.is_none())?;
        Ok(encoded.to_vec())
    }
}

fn verify(
    encoded: &[u8],
    raster: &Raster,
    alpha: bool,
    icc: Option<&[u8]>,
    metadata: &Metadata,
    exact: bool,
) -> Result<()> {
    // Decode only our in-memory output, using the planned dimensions as allocation limits.
    unsafe {
        let mut decoder = Handle::new(avif::avifDecoderCreate(), avif::avifDecoderDestroy)?;
        let reader = decoder.ptr.as_mut();
        reader.maxThreads = 1;
        let (width, height) = (raster.pixels.width(), raster.pixels.height());
        reader.imageDimensionLimit = width.max(height);
        reader.imageSizeLimit = width * height;
        reader.imageCountLimit = 1;
        let mut owner = Handle::new(avif::avifImageCreateEmpty(), avif::avifImageDestroy)?;
        let image = owner.ptr.as_mut();
        checked(avif::avifDecoderReadMemory(
            reader,
            image,
            encoded.as_ptr(),
            encoded.len(),
        ))?;
        let decoded_alpha = !image.alphaPlane.is_null();
        ensure!(
            (image.width, image.height, image.depth) == (width, height, 8)
                && decoded_alpha == alpha
                && image.alphaPremultiplied == 0,
            "AVIF-Prüfung von Bildmaßen, Farbtiefe oder Alphakanal fehlgeschlagen"
        );
        ensure!(
            bytes(&image.icc) == icc.unwrap_or_default()
                && bytes(&image.exif) == metadata.exif.as_deref().unwrap_or_default()
                && bytes(&image.xmp) == metadata.xmp.as_deref().unwrap_or_default(),
            "AVIF-Prüfung von ICC, EXIF oder XMP fehlgeschlagen"
        );
        let mut pixels = vec![0; raster.pixels.buffer().len()];
        let mut rgb = rgba_layout(image);
        rgb.pixels = pixels.as_mut_ptr();
        checked(avif::avifImageYUVToRGB(image, &mut rgb))?;
        let expected = raster.pixels.buffer();
        if exact {
            ensure!(
                pixels == expected,
                "Verlustfreie AVIF-Ausgabe verändert Farb- oder Alphawerte"
            );
        } else {
            ensure!(
                pixels
                    .chunks_exact(4)
                    .zip(expected.chunks_exact(4))
                    .all(|(a, b)| a[3] == b[3]),
                "AVIF-Qualitätsausgabe verändert Alphawerte"
            );
        }
    }
    Ok(())
}
