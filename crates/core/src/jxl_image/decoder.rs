use anyhow::{Context, Result, bail, ensure};
use gamut_jxl_sys::{decode as jxl, decode::JxlDecoderStatus as Status, types::JxlBasicInfo};
use std::marker::PhantomData;
use std::mem::MaybeUninit;
use std::ptr::NonNull;

use crate::png_image::MAX_BYTES;

// The decoder borrows its input until it is destroyed. JPEG output buffers must
// also outlive the decoder or be explicitly released before they are resized.
struct Decoder<'a>(NonNull<jxl::JxlDecoder>, PhantomData<&'a [u8]>);

impl Drop for Decoder<'_> {
    fn drop(&mut self) {
        unsafe { jxl::JxlDecoderDestroy(self.0.as_ptr()) };
    }
}

impl<'a> Decoder<'a> {
    fn new(bytes: &'a [u8], events: i32) -> Result<Self> {
        let handle = NonNull::new(unsafe { jxl::JxlDecoderCreate(std::ptr::null()) })
            .context("JPEG-XL-Decoder konnte nicht gestartet werden")?;
        let decoder = Self(handle, PhantomData);
        unsafe {
            ensure!(
                jxl::JxlDecoderSubscribeEvents(handle.as_ptr(), events) == Status::SUCCESS
                    && jxl::JxlDecoderSetInput(handle.as_ptr(), bytes.as_ptr(), bytes.len())
                        == Status::SUCCESS,
                "JPEG-XL-Decoder konnte die Eingabe nicht öffnen"
            );
            jxl::JxlDecoderCloseInput(handle.as_ptr());
        }
        Ok(decoder)
    }

    fn next(&mut self) -> Status {
        unsafe { jxl::JxlDecoderProcessInput(self.0.as_ptr()) }
    }

    fn basic_info(&self) -> Result<JxlBasicInfo> {
        let mut info = MaybeUninit::<JxlBasicInfo>::zeroed();
        ensure!(
            unsafe { jxl::JxlDecoderGetBasicInfo(self.0.as_ptr(), info.as_mut_ptr()) }
                == Status::SUCCESS,
            "Ungültiger JPEG-XL-Bildkopf"
        );
        Ok(unsafe { info.assume_init() })
    }
}

pub(crate) fn header(bytes: &[u8]) -> Result<JxlBasicInfo> {
    let mut decoder = Decoder::new(bytes, Status::BASIC_INFO.0)?;
    ensure!(
        decoder.next() == Status::BASIC_INFO,
        "Ungültiger JPEG-XL-Bildkopf"
    );
    decoder.basic_info()
}

pub(crate) fn dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let info = header(bytes).ok()?;
    Some((info.xsize, info.ysize))
}

pub(super) fn check_color_header(bytes: &[u8]) -> Result<()> {
    let mut decoder = Decoder::new(bytes, Status::COLOR_ENCODING.0)?;
    ensure!(
        decoder.next() == Status::COLOR_ENCODING,
        "libjxl kann das kodierte ICC-Profil nicht wieder lesen"
    );
    Ok(())
}

pub fn restore(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut jpeg = Vec::new();
    let mut decoder = Decoder::new(
        bytes,
        Status::BASIC_INFO.0 | Status::JPEG_RECONSTRUCTION.0 | Status::FULL_IMAGE.0,
    )?;
    let handle = decoder.0.as_ptr();
    let mut complete = false;
    loop {
        match decoder.next() {
            Status::BASIC_INFO => {
                let info = decoder.basic_info()?;
                let channels =
                    u64::from(info.num_color_channels) + u64::from(info.num_extra_channels);
                ensure!(
                    info.have_animation.0 == 0
                        && (1..=4).contains(&channels)
                        && u64::from(info.xsize) * u64::from(info.ysize)
                            <= MAX_BYTES as u64 / channels,
                    "JPEG-XL-Archiv überschreitet die unterstützten Einzelbildgrenzen"
                );
            }
            Status::JPEG_RECONSTRUCTION | Status::JPEG_NEED_MORE_OUTPUT => {
                let written = if jpeg.is_empty() {
                    0
                } else {
                    jpeg.len() - unsafe { jxl::JxlDecoderReleaseJPEGBuffer(handle) }
                };
                ensure!(
                    jpeg.len() < MAX_BYTES,
                    "Rekonstruiertes JPEG überschreitet 128 MiB"
                );
                jpeg.resize((2 * jpeg.len()).clamp(64 * 1024, MAX_BYTES), 0);
                let buffer = &mut jpeg[written..];
                ensure!(
                    unsafe {
                        jxl::JxlDecoderSetJPEGBuffer(handle, buffer.as_mut_ptr(), buffer.len())
                    } == Status::SUCCESS,
                    "JPEG-Rekonstruktionspuffer wurde abgewiesen"
                );
            }
            Status::FULL_IMAGE => complete = true,
            Status::SUCCESS if complete && !jpeg.is_empty() => {
                let remaining = unsafe { jxl::JxlDecoderReleaseJPEGBuffer(handle) };
                jpeg.truncate(jpeg.len() - remaining);
                return Ok(jpeg);
            }
            _ => bail!("JPEG XL enthält kein vollständig rekonstruierbares JPEG-Original"),
        }
    }
}
