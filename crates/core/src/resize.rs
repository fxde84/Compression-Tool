mod photo_edit;
pub use photo_edit::{CropRect, EditOrder, PhotoEdit};

use crate::icc::IccProfile;
use crate::{
    Candidate, Operation, Plan, Preset, Publication, Report, Source, Target, extension, jpeg_image,
    png_image, publish_or_skip, skipped, tiff_image, webp_image,
};
use crate::{Metadata, XmpConflictDetail, XmpOrientationConflict};
use anyhow::{Context, Result, bail, ensure};
use fast_image_resize::{
    FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer, create_srgb_mapper, images::Image,
    pixels::F32x4,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fit {
    #[default]
    Contain,
    Pad,
    Crop,
    Stretch,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Resampling {
    #[default]
    Smooth,
    Nearest,
    Lanczos3,
}

impl Resampling {
    fn algorithm(self) -> ResizeAlg {
        match self {
            Self::Smooth => ResizeAlg::Convolution(FilterType::Bilinear),
            Self::Nearest => ResizeAlg::Nearest,
            Self::Lanczos3 => ResizeAlg::Convolution(FilterType::Lanczos3),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum Size {
    Original,
    Percent {
        percent: f64,
    },
    Width {
        width: u32,
    },
    Height {
        height: u32,
    },
    ShortEdge {
        length: u32,
    },
    LongEdge {
        length: u32,
    },
    Box {
        width: u32,
        height: u32,
        #[serde(default)]
        fit: Fit,
    },
}

impl Size {
    pub(crate) fn validate(self) -> Result<()> {
        match self {
            Self::Original => (),
            Self::Percent { percent } => ensure!(
                percent.is_finite() && percent > 0.0,
                "Prozentwert muss größer als null sein"
            ),
            Self::Width { width } => check_axis(width)?,
            Self::Height { height } => check_axis(height)?,
            Self::ShortEdge { length } | Self::LongEdge { length } => check_axis(length)?,
            Self::Box { width, height, .. } => {
                check_axis(width)?;
                check_axis(height)?;
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResizeSettings {
    pub size: Size,
    #[serde(default)]
    pub allow_upscale: bool,
    #[serde(default)]
    pub resampling: Resampling,
    #[serde(default, skip_serializing_if = "MetadataSettings::is_default")]
    pub metadata: MetadataSettings,
    #[serde(default, skip_serializing_if = "PhotoEdit::is_empty")]
    pub photo_edit: PhotoEdit,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MetadataSettings {
    pub exif: bool,
    pub xmp: bool,
    #[serde(skip_serializing_if = "XmpConflict::is_error")]
    pub xmp_conflict: XmpConflict,
}

impl MetadataSettings {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum XmpConflict {
    #[default]
    Error,
    PreferNative,
    #[serde(rename = "prefer_tag_700")]
    PreferTag700,
}

impl XmpConflict {
    fn is_error(&self) -> bool {
        *self == Self::Error
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MetadataOutput {
    pub exif: bool,
    pub xmp: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Resize {
    pub settings: ResizeSettings,
    pub output_width: u32,
    pub output_height: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gif_timing: Option<crate::GifTiming>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icc_action: Option<IccAction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exif_orientation: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xmp_orientation: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub applied_orientation: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heic_container_orientation: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata_output: Option<MetadataOutput>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xmp_conflicts_resolved: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xmp_conflicts: Option<Vec<XmpConflictDetail>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xmp_orientation_conflict: Option<XmpOrientationConflict>,
    // Append optional fields to preserve positionally encoded schema-v1 data.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub series_crop: Option<crate::SeriesCrop>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IccAction {
    Preserve,
    GrayToSrgb,
}

struct Geometry {
    output: (u32, u32),
    content: (u32, u32),
    crop: bool,
}

impl Geometry {
    fn output_color(&self, source: png::ColorType) -> png::ColorType {
        if self.output == self.content {
            return source;
        }
        match source {
            png::ColorType::Grayscale | png::ColorType::GrayscaleAlpha => {
                png::ColorType::GrayscaleAlpha
            }
            _ => png::ColorType::Rgba,
        }
    }
}

fn crop_color(color: png::ColorType, padding: u32) -> png::ColorType {
    match (padding, color) {
        (0, original) => original,
        (_, png::ColorType::Grayscale | png::ColorType::GrayscaleAlpha) => {
            png::ColorType::GrayscaleAlpha
        }
        _ => png::ColorType::Rgba,
    }
}

pub(crate) const MAX_AXIS: u32 = 65_535;

pub(crate) fn check_dimensions(width: u32, height: u32, pixel_type: PixelType) -> Result<()> {
    check_axis(width)?;
    check_axis(height)?;
    ensure!(
        u64::from(width) * u64::from(height) * pixel_type.size() as u64
            <= png_image::MAX_BYTES as u64,
        "RGBA-Pixelpuffer für die Größenänderung überschreitet 128 MiB"
    );
    Ok(())
}

pub(crate) fn check_png_source_size(
    width: u32,
    height: u32,
    pixel_type: PixelType,
    file_size: usize,
) -> Result<()> {
    check_axis(width)?;
    check_axis(height)?;
    let bytes = u64::from(width) * u64::from(height) * pixel_type.size() as u64;
    png_image::check_decode_budget(file_size, usize::try_from(bytes)?)
}

fn check_axis(value: u32) -> Result<()> {
    ensure!(
        (1..=MAX_AXIS).contains(&value),
        "Erlaubt sind 1 bis {MAX_AXIS} Pixel je Achse"
    );
    Ok(())
}

impl ResizeSettings {
    pub(crate) fn original_size() -> Self {
        Self {
            size: Size::Percent { percent: 100.0 },
            allow_upscale: false,
            resampling: Resampling::Nearest,
            metadata: MetadataSettings::default(),
            photo_edit: PhotoEdit::default(),
        }
    }

    /// Use the same geometry rules for memory admission and for the actual resize.
    pub(crate) fn estimated_dimensions(self, width: u32, height: u32) -> Option<(u32, u32)> {
        self.geometry(width, height, PixelType::U8x4, false)
            .ok()
            .map(|geometry| geometry.output)
    }

    pub(crate) fn for_conversion(
        source: &[u8],
        destination: &std::path::Path,
        quality: Option<u8>,
    ) -> Option<Self> {
        let ext = extension(destination);
        if crate::jxl_image::has_signature(source)
            || (ext == "jxl" && source.starts_with(&[0xff, 0xd8]))
        {
            return None;
        }
        (crate::psd_image::has_signature(source)
            || tiff_image::has_signature(source)
            || crate::gif_image::has_signature(source)
            || crate::heic_image::has_signature(source)
            || matches!(
                ext.as_str(),
                "tif" | "tiff" | "avif" | "heic" | "heif" | "jxl" | "gif"
            )
            || quality.is_some() && matches!(ext.as_str(), "jpg" | "jpeg" | "jpe"))
        .then(Self::original_size)
    }

    fn geometry(
        self,
        width: u32,
        height: u32,
        pixel_type: PixelType,
        profiled: bool,
    ) -> Result<Geometry> {
        self.size.validate()?;
        let (width, height) = self.photo_edit.dimensions((width, height))?;
        let ratio_x = |target| f64::from(target) / f64::from(width);
        let ratio_y = |target| f64::from(target) / f64::from(height);
        let scale = |ratio: f64| {
            let ratio = if self.allow_upscale {
                ratio
            } else {
                ratio.min(1.0)
            };
            let dim = |value| (f64::from(value) * ratio).round().max(1.0) as u32;
            (dim(width), dim(height))
        };
        let make = |content| Geometry {
            output: content,
            content,
            crop: false,
        };
        let by_edge =
            |target: u32, original: u32| make(scale(f64::from(target) / f64::from(original)));
        let geometry = match self.size {
            Size::Original => make((width, height)),
            Size::Percent { percent } => make(scale(percent / 100.0)),
            Size::Width { width: target } => by_edge(target, width),
            Size::Height { height: target } => by_edge(target, height),
            Size::ShortEdge { length } => by_edge(length, width.min(height)),
            Size::LongEdge { length } => by_edge(length, width.max(height)),
            Size::Box { width, height, fit } => {
                let output = (width, height);
                let content = scale(ratio_x(width).min(ratio_y(height)));
                match fit {
                    Fit::Contain => make(content),
                    Fit::Pad => Geometry {
                        output,
                        content,
                        crop: false,
                    },
                    Fit::Crop | Fit::Stretch => {
                        ensure!(
                            self.allow_upscale || ratio_x(width).max(ratio_y(height)) <= 1.0,
                            "Zielbox erfordert Hochskalieren. allow_upscale aktivieren oder andere Maße wählen"
                        );
                        Geometry {
                            output,
                            content: output,
                            crop: fit == Fit::Crop,
                        }
                    }
                }
            }
        };
        check_dimensions(geometry.output.0, geometry.output.1, pixel_type)?;
        if self.resampling != Resampling::Nearest && geometry.content != (width, height) {
            // Convolution can use either source width or source height for its intermediate plane.
            let working_pixel = if self.resampling == Resampling::Lanczos3
                || pixel_type == PixelType::U16x4
                || profiled
            {
                PixelType::F32x4
            } else {
                PixelType::U16x4
            };
            let (target_width, target_height) = geometry.content;
            if profiled || self.resampling == Resampling::Lanczos3 {
                let largest = (u64::from(width) * u64::from(height))
                    .max(u64::from(target_width) * u64::from(target_height));
                ensure!(
                    largest * 16 <= 2 * png_image::MAX_BYTES as u64,
                    "{}-Arbeitspuffer überschreitet 256 MiB",
                    if profiled { "ICC" } else { "Lanczos3" }
                );
            }
            let mixed_area = (u64::from(width) * u64::from(target_height))
                .max(u64::from(height) * u64::from(target_width));
            ensure!(
                mixed_area * working_pixel.size() as u64 <= 2 * png_image::MAX_BYTES as u64,
                "Zwischenpuffer für geglättete Größenänderung überschreitet 256 MiB"
            );
        }
        Ok(geometry)
    }
}

/// Straight RGBA samples in native precision, plus the channel layout for PNG export.
pub(crate) struct Raster {
    pub pixels: Image<'static>,
    pub color: png::ColorType,
}

impl Raster {
    pub fn from_rgba8(image: webp_image::Image) -> Result<Self> {
        Ok(Self {
            pixels: Image::from_vec_u8(image.width, image.height, image.pixels, PixelType::U8x4)?,
            color: if image.alpha {
                png::ColorType::Rgba
            } else {
                png::ColorType::Rgb
            },
        })
    }

    pub fn depth(&self) -> png::BitDepth {
        match self.pixels.pixel_type() {
            PixelType::U8x4 => png::BitDepth::Eight,
            PixelType::U16x4 => png::BitDepth::Sixteen,
            _ => unreachable!("Skalierungsraster erfordert RGBA8 oder RGBA16"),
        }
    }

    pub(crate) fn has_alpha(&self) -> bool {
        matches!(
            self.color,
            png::ColorType::GrayscaleAlpha | png::ColorType::Rgba
        )
    }

    fn into_rgba8(self) -> Result<webp_image::Image> {
        ensure!(
            self.depth() == png::BitDepth::Eight,
            "Ziel unterstützt nur 8 Bit pro Kanal"
        );
        Ok(webp_image::Image {
            width: self.pixels.width(),
            height: self.pixels.height(),
            alpha: self.has_alpha(),
            pixels: self.pixels.into_vec(),
            metadata: Default::default(),
            source_is_vp8: false,
        })
    }
}

type AlphaBounds = (u32, u32, u32, u32);

pub(crate) struct ResizeSource {
    visible_bounds: std::sync::OnceLock<Option<AlphaBounds>>,
    gif: Option<crate::gif_image::Info>,
    image: Raster,
    source_orientation: Option<u8>,
    raster_orientation: u8,
    png: png_image::ResizeInfo,
    format: &'static str,
    icc: Option<IccProfile>,
    tags: crate::photo::Tags,
}

impl ResizeSource {
    pub(crate) fn read(source: &Source) -> Result<Self> {
        let bytes = &source.bytes;
        ensure!(
            !crate::jxl_image::has_signature(bytes),
            "JPEG-XL-Eingabe unterstützt die Wiederherstellung des archivierten JPEG in Originalgröße"
        );
        let mut png = png_image::ResizeInfo::default();
        let mut tiff_orientation = None;
        let mut gif = None;
        let (mut image, format, metadata) =
            if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
                let mut image = webp_image::read(bytes)?;
                let mut metadata = std::mem::take(&mut image.metadata);
                if let Some(tiff) = metadata
                    .exif
                    .as_deref()
                    .and_then(|v| v.strip_prefix(b"Exif\0\0"))
                {
                    metadata.exif = Some(tiff.to_vec());
                }
                (Raster::from_rgba8(image)?, "webp", metadata)
            } else if bytes.starts_with(&[0xff, 0xd8]) {
                let (image, metadata) = jpeg_image::for_resize(bytes)?;
                (image, "jpeg", metadata)
            } else if crate::gif_image::has_signature(bytes) {
                let (image, info, metadata) = crate::gif_image::decode(bytes)?;
                gif = Some(info);
                (image, "gif", metadata)
            } else if crate::heic_image::has_signature(bytes) {
                let (image, metadata) = crate::heic_image::decode(bytes)?;
                (image, "heic", metadata)
            } else if crate::psd_image::has_signature(bytes) {
                let (image, metadata) = crate::psd_image::decode(bytes)?;
                (image, "psd", metadata)
            } else if tiff_image::has_signature(bytes) {
                let (image, metadata, orientation) = tiff_image::decode(bytes)?;
                tiff_orientation = orientation;
                (image, "tiff", metadata)
            } else {
                let (image, info, metadata) = png_image::for_resize(bytes)?;
                png = info;
                (image, "png", metadata)
            };
        let tags = crate::photo::Tags::parse(metadata.exif, metadata.xmp)?;
        let exif_orientation =
            tiff_orientation.or_else(|| tags.exif.as_ref().and_then(|e| e.orientation));
        // Rotate once when all outputs share the same display orientation. Otherwise
        // keep the encoded layout so each target can select its own reference.
        let raster_orientation = exif_orientation
            .or_else(|| tags.xmp.as_ref().and_then(|p| p.common_orientation()))
            .unwrap_or(1);
        if format != "heic" && raster_orientation != 1 {
            image.pixels = crate::exif::orient(&image.pixels, raster_orientation);
        }
        let gray = matches!(
            image.color,
            png::ColorType::Grayscale | png::ColorType::GrayscaleAlpha
        );
        let icc = metadata
            .icc
            .map(|bytes| IccProfile::new(bytes, gray, image.depth() == png::BitDepth::Sixteen))
            .transpose()?;
        Ok(Self {
            visible_bounds: Default::default(),
            gif,
            image,
            source_orientation: exif_orientation,
            raster_orientation,
            png,
            format,
            icc,
            tags,
        })
    }

    /// Bounds use display coordinates, with exclusive right and bottom edges.
    pub(crate) fn series_bounds(&self) -> Result<((u32, u32), Option<AlphaBounds>)> {
        ensure!(
            self.format == "png",
            "Serienzuschnitt erfordert statische PNG-Master"
        );
        ensure!(
            self.source_orientation.is_some()
                || self
                    .tags
                    .xmp
                    .as_ref()
                    .is_none_or(|x| x.orientation_conflict().is_none()),
            "Serienzuschnitt benötigt eine eindeutige Bildausrichtung"
        );
        let pixels = &self.image.pixels;
        let size = (pixels.width(), pixels.height());
        let bounds = self.visible_bounds.get_or_init(|| {
            if !self.image.has_alpha() {
                return Some((0, 0, size.0, size.1));
            }
            let bytes = pixels.pixel_type().size();
            let alpha = bytes - bytes / 4;
            let mut extent = (size.0, size.1, 0, 0);
            for (y, row) in pixels
                .buffer()
                .chunks_exact(size.0 as usize * bytes)
                .enumerate()
            {
                for (x, pixel) in row.chunks_exact(bytes).enumerate() {
                    if pixel[alpha..].iter().any(|&byte| byte != 0) {
                        extent.0 = extent.0.min(x as u32);
                        extent.1 = extent.1.min(y as u32);
                        extent.2 = extent.2.max(x as u32 + 1);
                        extent.3 = y as u32 + 1;
                    }
                }
            }
            (extent.2 != 0).then_some(extent)
        });
        Ok((size, *bounds))
    }

    fn validate_series_crop(&self, frame: crate::SeriesCrop) -> Result<(u32, u32)> {
        let ((w, h), bounds) = self.series_bounds()?;
        ensure!(
            frame.width > 0
                && frame.height > 0
                && frame
                    .x
                    .checked_add(frame.width)
                    .is_some_and(|right| right <= w)
                && frame
                    .y
                    .checked_add(frame.height)
                    .is_some_and(|bottom| bottom <= h),
            "Serienrahmen liegt außerhalb der Quelle. Auftrag neu planen"
        );
        ensure!(
            frame.empty == bounds.is_none()
                && bounds.is_none_or(|(left, top, right, bottom)| frame.x <= left
                    && frame.y <= top
                    && frame.x + frame.width >= right
                    && frame.y + frame.height >= bottom),
            "Serienrahmen passt nicht zu den sichtbaren Pixeln. Auftrag neu planen"
        );
        let (width, height) = frame.canvas_size()?;
        check_dimensions(width, height, self.image.pixels.pixel_type())?;
        Ok((width, height))
    }

    fn render(
        &self,
        geometry: &Geometry,
        settings: ResizeSettings,
        applied: Option<u8>,
        frame: Option<crate::SeriesCrop>,
    ) -> Result<Raster> {
        let cropped = if let Some(frame) = frame {
            let (width, height) = self.validate_series_crop(frame)?;
            let pixel_type = self.image.pixels.pixel_type();
            let mut canvas = Image::new(width, height, pixel_type);
            let bytes = pixel_type.size();
            let offset = frame.padding as usize * bytes;
            let length = frame.width as usize * bytes;
            let dst_rows = canvas
                .buffer_mut()
                .chunks_exact_mut(width as usize * bytes)
                .skip(frame.padding as usize);
            let src_rows = self
                .image
                .pixels
                .buffer()
                .chunks_exact(self.image.pixels.width() as usize * bytes)
                .skip(frame.y as usize)
                .take(frame.height as usize);
            let left = frame.x as usize * bytes;
            for (dst, src) in dst_rows.zip(src_rows) {
                dst[offset..offset + length].copy_from_slice(&src[left..left + length]);
            }
            let raster = Raster {
                pixels: canvas,
                color: crop_color(self.image.color, frame.padding),
            };
            if settings.photo_edit.is_empty()
                && geometry.content == (width, height)
                && geometry.output == geometry.content
            {
                return Ok(raster);
            }
            Some(raster)
        } else {
            None
        };
        resize_pixels(
            cropped.as_ref().unwrap_or(&self.image),
            self.pending_rotation(applied),
            geometry,
            settings,
            self.icc.as_ref(),
            self.png.gamma,
        )
    }

    /// WebViews can display this lossless representation of the merged PSD pixels.
    pub(crate) fn psd_preview_png(&self) -> Result<Vec<u8>> {
        ensure!(
            self.format == "psd",
            "PSD-Gesamtbild für die Vorschau erforderlich"
        );
        crate::proof_display::psd_raster_png(
            &self.image,
            self.icc.as_ref().map(|p| p.bytes.as_slice()),
        )
    }

    fn pending_rotation(&self, applied: Option<u8>) -> u8 {
        if self.format != "heic" && self.raster_orientation == 1 {
            applied.unwrap_or(1)
        } else {
            1
        }
    }

    fn reserve_gif_transparency(&self, geometry: &Geometry) -> bool {
        self.gif.as_ref().is_some_and(|info| {
            info.timing.delays_cs.len() > 1
                && (info.transparent || geometry.content != geometry.output)
        })
    }

    fn original_gif(
        &self,
        edit: PhotoEdit,
        geometry: &Geometry,
        applied: Option<u8>,
        quality: Option<u8>,
    ) -> Option<&crate::gif_image::Info> {
        self.gif.as_ref().filter(|_| {
            quality.is_none()
                && edit.is_empty()
                && self.raster_orientation == 1
                && applied.unwrap_or(1) == 1
                && geometry.output == geometry.content
                && geometry.output == (self.image.pixels.width(), self.image.pixels.height())
        })
    }

    fn visit_gif_frames(
        &self,
        source: &Source,
        geometry: &Geometry,
        settings: ResizeSettings,
        applied: Option<u8>,
        frame: Option<crate::SeriesCrop>,
        mut show: impl FnMut(&Raster) -> Result<()>,
    ) -> Result<()> {
        if let Some(info) = &self.gif
            && info.timing.delays_cs.len() > 1
        {
            return crate::gif_image::visit(&source.bytes, info, false, |raw| {
                let rendered = resize_pixels(
                    raw,
                    applied.unwrap_or(self.raster_orientation),
                    geometry,
                    settings,
                    self.icc.as_ref(),
                    None,
                )?;
                show(&rendered)
            });
        }
        show(&self.render(geometry, settings, applied, frame)?)
    }

    fn output_metadata(
        &self,
        settings: MetadataSettings,
        width: u32,
        height: u32,
    ) -> Result<(Metadata, &[XmpConflictDetail])> {
        let mut result = Metadata::default();
        if settings.exif
            && let Some(exif) = &self.tags.exif
        {
            result.exif = exif.normalized(width, height)?;
        }
        if settings.xmp
            && let Some(source) = &self.tags.xmp
        {
            let (bytes, conflicts) = source.normalized(settings.xmp_conflict, width, height)?;
            result.xmp = Some(bytes);
            return Ok((result, conflicts));
        }
        Ok((result, &[]))
    }

    pub(crate) fn prepare(
        &self,
        source: &Source,
        target: Target<'_>,
        preset: Preset,
        quality: Option<u8>,
        settings: ResizeSettings,
    ) -> Result<Plan> {
        self.prepare_with_crop(source, target, preset, quality, settings, None)
    }

    pub(crate) fn prepare_with_crop(
        &self,
        source: &Source,
        target: Target<'_>,
        preset: Preset,
        quality: Option<u8>,
        settings: ResizeSettings,
        frame: Option<crate::SeriesCrop>,
    ) -> Result<Plan> {
        let ext = extension(target.path);
        preset.validate_webp(Some(&ext), quality, target.max_bytes)?;
        ensure!(
            self.format != "psd" || ext == "webp",
            "Für das zusammengesetzte PSD-Bild WebP als Ausgabeformat wählen"
        );
        let range = crate::recipe::limit_qualities(
            Some(&ext),
            target.max_bytes,
            target.min_quality,
            quality,
        )?;
        let quality = range.map(|(_, max)| max).or(quality);
        let pixels = &self.image.pixels;
        let exif_orientation = self.source_orientation;
        // The decoded raster is shared across variants. Each target must account for the original text.
        ensure!(
            !self.png.has_copyright_text || target.copyright.is_some(),
            "Größenänderung mit PNG-Copyright-Text erfordert eine Copyright-Regel für diese Ausgabe"
        );
        ensure!(
            self.format != "tiff" || !settings.metadata.exif,
            "EXIF-Übernahme aus TIFF wird noch nicht unterstützt"
        );
        let rotation_hint = if self.format == "heic" {
            Some(1)
        } else {
            exif_orientation
        };
        let xmp_orientation = self
            .tags
            .xmp
            .as_ref()
            .map(|xmp| xmp.orientation(settings.metadata, rotation_hint))
            .transpose()?
            .flatten();
        let applied_orientation = xmp_orientation.map(|xmp| rotation_hint.unwrap_or(xmp));
        let (width, height) = crate::exif::oriented_size(
            pixels.width(),
            pixels.height(),
            self.pending_rotation(applied_orientation),
        );
        let working_size = if let Some(frame) = frame {
            ensure!(
                self.pending_rotation(applied_orientation) == 1,
                "Serienzuschnitt benötigt eine eindeutige Bildausrichtung"
            );
            self.validate_series_crop(frame)?
        } else {
            (width, height)
        };
        let working_color = crop_color(self.image.color, frame.map_or(0, |f| f.padding));
        let geometry = settings.geometry(
            working_size.0,
            working_size.1,
            pixels.pixel_type(),
            self.icc.is_some(),
        )?;
        let (output_width, output_height) = geometry.output;
        let photo = target.photo_values(source, &self.tags, settings.metadata.xmp_conflict)?;
        let (destination, destination_exists) =
            target.resolve(source, (width, height), geometry.output, &photo)?;
        let (metadata, conflicts) =
            self.output_metadata(settings.metadata, output_width, output_height)?;
        if settings.resampling != Resampling::Nearest
            && geometry.content != settings.photo_edit.dimensions(working_size)?
        {
            ensure!(
                self.icc.as_ref().is_none_or(IccProfile::can_filter),
                "ICC-Profil unterstützt die Rücktransformation für {} nicht. Nearest ist möglich",
                if settings.resampling == Resampling::Lanczos3 {
                    "lanczos3"
                } else {
                    "smooth"
                }
            );
        }
        ensure!(
            self.png.gamma.is_none() || ext == "png",
            "PNG mit eigenständigem gAMA-Wert benötigt beim Skalieren ein PNG-Ziel"
        );
        ensure!(
            ext == "gif"
                || self
                    .gif
                    .as_ref()
                    .is_none_or(|g| g.timing.delays_cs.len() == 1),
            "Animierte GIFs benötigen ein GIF-Ziel, damit alle Einzelbilder erhalten bleiben"
        );
        let mut gif_timing = None;
        ensure!(
            self.image.depth() != png::BitDepth::Sixteen
                || matches!(ext.as_str(), "png" | "tif" | "tiff" | "jxl"),
            "16-Bit-Bild erfordert ein PNG-, TIFF- oder JPEG-XL-Ziel für 16 Bit pro Kanal"
        );
        let operation = match (ext.as_str(), quality) {
            ("png", None) => Operation::ResizeToPngLossless,
            ("gif", quality) => {
                let mode = match quality {
                    None => Operation::ResizeToGifLossless,
                    Some(0..=100) => Operation::ResizeToGifLossy,
                    _ => bail!("GIF-Qualität muss zwischen 0 und 100 liegen"),
                };
                ensure!(
                    metadata.exif.is_none(),
                    "EXIF-Übernahme in GIF wird nicht unterstützt"
                );
                ensure!(
                    self.icc.as_ref().is_none_or(|p| !p.is_gray()),
                    "Die GIF-Palette erfordert ein RGB-Farbprofil"
                );
                let timing = self
                    .gif
                    .as_ref()
                    .map(|g| g.timing.clone())
                    .unwrap_or_default();
                timing.check_budget(output_width, output_height)?;
                let reserve = self.reserve_gif_transparency(&geometry);
                if let Some(info) =
                    self.original_gif(settings.photo_edit, &geometry, applied_orientation, quality)
                {
                    crate::gif_image::visit(&source.bytes, info, false, |_| Ok(()))?;
                } else {
                    self.visit_gif_frames(
                        source,
                        &geometry,
                        settings,
                        applied_orientation,
                        frame,
                        |r| crate::gif_image::check_pixels(r, reserve, quality),
                    )?;
                }
                gif_timing = Some(timing);
                mode
            }
            ("jxl", None) => Operation::ResizeToJxlLossless,
            ("jxl", Some(_)) => bail!("JPEG-XL-Ausgabe unterstützt nur verlustfreie Kompression"),
            ("heic" | "heif", None) => Operation::ResizeToHeicLossless,
            ("heic" | "heif", Some(0..=100)) => Operation::ResizeToHeicLossy,
            ("heic" | "heif", _) => bail!("HEIC-Qualität muss zwischen 0 und 100 liegen"),
            ("avif", quality) => {
                ensure!(
                    output_width.max(output_height)
                        <= libavif_sys::AVIF_DEFAULT_IMAGE_DIMENSION_LIMIT,
                    "AVIF unterstützt hier höchstens 32768 Pixel je Achse"
                );
                match quality {
                    None => Operation::ResizeToAvifLossless,
                    Some(0..=100) => Operation::ResizeToAvifLossy,
                    _ => bail!("AVIF-Qualität muss zwischen 0 und 100 liegen"),
                }
            }
            ("tif" | "tiff", None) => {
                ensure!(
                    metadata.exif.is_none(),
                    "EXIF-Übernahme in TIFF wird noch nicht unterstützt"
                );
                Operation::ResizeToTiffLossless
            }
            ("tif" | "tiff", Some(_)) => {
                bail!("TIFF-Ausgabe unterstützt nur verlustfreie Kompression")
            }
            ("jpg" | "jpeg" | "jpe", Some(1..=100)) => {
                jpeg_image::check_app1_sizes(&metadata)?;
                ensure!(
                    self.icc
                        .as_ref()
                        .is_none_or(|p| p.bytes.len() <= jpeg_image::MAX_ICC_BYTES),
                    "ICC-Profil für JPEG zu groß"
                );
                ensure!(
                    !matches!(
                        working_color,
                        png::ColorType::Rgba | png::ColorType::GrayscaleAlpha
                    ) && geometry.output == geometry.content,
                    "JPEG-Ausgabe unterstützt keinen Alphakanal oder transparenten Rand"
                );
                ensure!(
                    output_width.max(output_height) <= jpeg_image::MAX_AXIS,
                    "JPEG erlaubt höchstens {} Pixel je Achse",
                    jpeg_image::MAX_AXIS
                );
                Operation::ResizeToJpegLossy
            }
            ("jpg" | "jpeg" | "jpe", _) => {
                bail!("JPEG-Ausgabe erfordert eine Qualität von 1 bis 100")
            }
            ("webp", None) => Operation::ResizeToWebpLossless,
            ("webp", Some(0..=100)) => Operation::ResizeToWebpLossy,
            ("webp", Some(_)) => bail!("WebP-Qualität muss zwischen 0 und 100 liegen"),
            ("png", Some(_)) => bail!("PNG-Ausgabe unterstützt keine verlustbehaftete Qualität"),
            _ => {
                bail!(
                    "Größenänderung erfordert PNG, JPEG, WebP, TIFF, AVIF, HEIC, JPEG XL oder GIF als Ziel"
                )
            }
        };
        preset.validate_output(
            operation,
            geometry.output_color(working_color) == png::ColorType::Rgba,
        )?;
        if matches!(
            operation,
            Operation::ResizeToWebpLossless | Operation::ResizeToWebpLossy
        ) {
            webp_image::check_dimensions(output_width, output_height)?;
        }
        let metadata_output =
            (settings.metadata.exif || settings.metadata.xmp).then_some(MetadataOutput {
                exif: metadata.exif.is_some(),
                xmp: metadata.xmp.is_some(),
            });
        let copyright = target.plan_copyright(source)?;
        if operation == Operation::ResizeToJpegLossy
            && let Some(notice) = &copyright
        {
            crate::copyright::check_jpeg_output(metadata, &notice.change)?;
        }
        Ok(Plan {
            copyright,
            skip_if_larger: target.skip_if_larger,
            max_bytes: target.max_bytes,
            min_quality: range.map(|(min, _)| min),
            schema_version: 1,
            operation,
            source: source.path.clone(),
            archive_member: source.archive_member.clone(),
            destination,
            preset,
            quality,
            source_sha256: source.sha256.clone(),
            input_bytes: source.bytes.len(),
            width,
            height,
            bit_depth: self.image.depth() as u8,
            color_type: format!("{:?}", self.image.color),
            destination_exists,
            resize: Some(Resize {
                series_crop: frame,
                settings,
                gif_timing,
                output_width,
                output_height,
                exif_orientation: exif_orientation.or_else(|| self.tags.exif.as_ref().map(|_| 1)),
                xmp_orientation,
                applied_orientation,
                heic_container_orientation: (self.format == "heic").then_some(true),
                metadata_output,
                xmp_conflicts_resolved: (!conflicts.is_empty()).then_some(conflicts.len()),
                xmp_conflicts: if conflicts.is_empty() {
                    None
                } else {
                    Some(
                        conflicts
                            .iter()
                            .map(|c| c.for_output(output_width, output_height))
                            .collect::<Result<_>>()?,
                    )
                },
                xmp_orientation_conflict: self
                    .tags
                    .xmp
                    .as_ref()
                    .and_then(|xmp| xmp.orientation_conflict()),
                icc_action: self.icc.as_ref().map(|p| {
                    if p.is_gray() && ext == "webp" {
                        IccAction::GrayToSrgb
                    } else {
                        IccAction::Preserve
                    }
                }),
            }),
        })
    }

    pub(crate) fn run(
        &self,
        source: &Source,
        plan: Plan,
        mut publication: Publication,
        cancelled: &std::sync::atomic::AtomicBool,
    ) -> Result<Report> {
        if publication.should_skip(&plan)? {
            return Ok(skipped(plan));
        }
        let resize = plan.resize.as_ref().expect("Größenplan");
        let working_size = resize
            .series_crop
            .map(|frame| frame.canvas_size())
            .transpose()?
            .unwrap_or((plan.width, plan.height));
        let geometry = resize.settings.geometry(
            working_size.0,
            working_size.1,
            self.image.pixels.pixel_type(),
            self.icc.is_some(),
        )?;
        let render = || {
            self.render(
                &geometry,
                resize.settings,
                resize.applied_orientation,
                resize.series_crop,
            )
        };
        let (output_width, output_height) = geometry.output;
        let (metadata, _) =
            self.output_metadata(resize.settings.metadata, output_width, output_height)?;
        let mut byte_limit = None;
        let mut webp_selection = None;
        let (bytes, output_format, codec, reason) = match plan.operation {
            Operation::ResizeToGifLossless | Operation::ResizeToGifLossy => {
                let icc = self.icc.as_ref().map(|p| p.bytes.as_slice());
                let bytes = if self
                    .original_gif(
                        resize.settings.photo_edit,
                        &geometry,
                        resize.applied_orientation,
                        plan.quality,
                    )
                    .is_some()
                {
                    crate::gif_image::repack(&source.bytes, icc, &metadata)?
                } else {
                    crate::gif_image::encode(
                        resize.gif_timing.as_ref().expect("GIF-Plan"),
                        self.reserve_gif_transparency(&geometry),
                        icc,
                        &metadata,
                        plan.quality,
                        |show| {
                            self.visit_gif_frames(
                                source,
                                &geometry,
                                resize.settings,
                                resize.applied_orientation,
                                resize.series_crop,
                                show,
                            )
                        },
                    )?
                };
                (
                    bytes,
                    "gif",
                    "gif/weezl",
                    if plan.quality.is_some() {
                        "lossy_verified"
                    } else {
                        "lossless_verified"
                    },
                )
            }
            Operation::ResizeToJxlLossless => {
                let image = render()?;
                let bytes = crate::jxl_image::encode(
                    &image,
                    self.icc.as_ref().map(|p| p.bytes.as_slice()),
                    &metadata,
                    plan.preset,
                )?;
                (bytes, "jxl", "libjxl", "lossless_verified")
            }
            Operation::ResizeToHeicLossless | Operation::ResizeToHeicLossy => {
                let image = render()?;
                let bytes = crate::heic_image::encode(
                    &image,
                    self.icc.as_ref().map(|p| p.bytes.as_slice()),
                    &metadata,
                    plan.preset,
                    plan.quality,
                )?;
                (
                    bytes,
                    "heic",
                    "heifer-hevc-enc",
                    if plan.quality.is_some() {
                        "lossy_verified"
                    } else {
                        "lossless_verified"
                    },
                )
            }
            Operation::ResizeToAvifLossless | Operation::ResizeToAvifLossy => {
                let image = render()?;
                let bytes = crate::avif_image::encode(
                    &image,
                    self.icc.as_ref().map(|p| p.bytes.as_slice()),
                    &metadata,
                    plan.preset,
                    plan.quality,
                )?;
                (
                    bytes,
                    "avif",
                    "libavif/libaom",
                    if plan.quality.is_some() {
                        "lossy_verified"
                    } else {
                        "lossless_verified"
                    },
                )
            }
            Operation::ResizeToTiffLossless => {
                let image = render()?;
                let bytes = tiff_image::encode(
                    &image,
                    self.icc.as_ref().map(|p| p.bytes.as_slice()),
                    metadata.xmp.as_deref(),
                    plan.preset,
                )?;
                (bytes, "tiff", "tiff/deflate", "lossless_verified")
            }
            Operation::ResizeToPngLossless => {
                let image = render()?;
                let mut png = self.png;
                if (self
                    .raster_orientation
                    .max(self.pending_rotation(resize.applied_orientation))
                    >= 5)
                    ^ matches!(resize.settings.photo_edit.rotation, 90 | 270)
                    && let Some(density) = &mut png.density
                {
                    std::mem::swap(&mut density.xppu, &mut density.yppu);
                }
                let (bytes, reason) = png_image::encode_resized(
                    &image,
                    png,
                    self.icc.as_ref().map(|p| p.bytes.as_slice()),
                    &metadata,
                    plan.preset,
                )?;
                (bytes, "png", "oxipng", reason)
            }
            Operation::ResizeToJpegLossy
            | Operation::ResizeToWebpLossless
            | Operation::ResizeToWebpLossy => {
                let jpeg = plan.operation == Operation::ResizeToJpegLossy;
                let mut image = render()?.into_rgba8()?;
                image.metadata = metadata;
                if !jpeg && let Some(profile) = &self.icc {
                    if profile.is_gray() {
                        profile.gray_to_webp_srgb(&mut image)?;
                    } else {
                        image.metadata.icc = Some(profile.bytes.clone());
                    }
                }
                let encode = |quality: Option<u8>| {
                    if jpeg {
                        return jpeg_image::encode_resized(
                            &image,
                            quality.context("JPEG-Qualität fehlt")?,
                            plan.preset,
                            self.icc.as_ref(),
                            &image.metadata,
                        );
                    }
                    let Candidate::Encoded(bytes) =
                        webp_image::encode(&image, plan.preset, quality, None)?
                    else {
                        unreachable!("WebP-Ausgabe wird aus neuen Pixeln kodiert");
                    };
                    Ok(bytes)
                };
                let bytes = if plan.preset == Preset::WebpMaxLossless {
                    let (Candidate::Encoded(bytes), selection) =
                        webp_image::select(&image, &plan, &source.bytes, cancelled)?
                    else {
                        unreachable!("WebP-Ausgabe wird aus neuen Pixeln kodiert");
                    };
                    webp_selection = Some(selection);
                    bytes
                } else if let Some(max_bytes) = plan.max_bytes {
                    let (result, candidate) = crate::byte_limit::search(
                        max_bytes,
                        plan.min_quality.unwrap_or(u8::from(jpeg)),
                        plan.quality.unwrap_or(100),
                        |q| plan.finish_encoded(encode(Some(q))?),
                    )?;
                    let Some(candidate) = candidate else {
                        return Ok(Report {
                            reason: "byte_limit_unmet",
                            byte_limit: Some(result),
                            ..skipped(plan)
                        });
                    };
                    byte_limit = Some(result);
                    candidate
                } else {
                    encode(plan.quality)?
                };
                (
                    bytes,
                    if jpeg { "jpeg" } else { "webp" },
                    if jpeg { "libjpeg-turbo" } else { "libwebp" },
                    if plan.quality.is_some() {
                        "lossy_verified"
                    } else {
                        "lossless_verified"
                    },
                )
            }
            _ => unreachable!("Unbekannte Operation für Größenänderung"),
        };
        let bytes = if byte_limit.is_some() || webp_selection.is_some() {
            bytes
        } else {
            plan.finish_encoded(bytes)?
        };
        let png_output = crate::PngOutput::from_verified(plan.preset, &bytes)?;
        let output_bit_depth = png_output
            .as_ref()
            .map_or(self.image.depth() as u8, |p| p.bit_depth);
        if let Some(mut report) = publish_or_skip(&plan, &bytes, &mut publication)? {
            report.byte_limit = byte_limit;
            report.webp_selection = webp_selection;
            return Ok(report);
        }
        Ok(Report {
            output_digest: publication.output_digest(&bytes),
            output_sha256: None,
            schema_version: 1,
            status: "resized",
            reason,
            output_bytes: Some(bytes.len()),
            saved_bytes: None,
            size_change: Some(crate::SizeChange::between(
                plan.input_bytes as u64,
                bytes.len() as u64,
            )),
            verified: true,
            jpeg_scan_mode: None,
            png_output,
            resize_result: Some(ResizeResult {
                input_width: plan.width,
                input_height: plan.height,
                output_width,
                output_height,
                output_bit_depth,
                input_format: self.format,
                output_format,
                dimensions_changed: (plan.width, plan.height) != (output_width, output_height),
            }),
            compression: Some(Compression {
                codec,
                mode: if plan.quality.is_some() {
                    "lossy"
                } else {
                    "lossless"
                },
            }),
            byte_limit,
            webp_selection,
            plan,
        })
    }
}

#[derive(Serialize)]
pub struct ResizeResult {
    pub input_width: u32,
    pub input_height: u32,
    pub output_width: u32,
    pub output_height: u32,
    pub output_bit_depth: u8,
    pub input_format: &'static str,
    pub output_format: &'static str,
    pub dimensions_changed: bool,
}

#[derive(Serialize)]
pub struct Compression {
    pub codec: &'static str,
    pub mode: &'static str,
}

fn resize_pixels(
    source: &Raster,
    rotation: u8,
    geometry: &Geometry,
    settings: ResizeSettings,
    icc: Option<&IccProfile>,
    gamma: Option<png::ScaledFloat>,
) -> Result<Raster> {
    let (width, height) = geometry.output;
    let (content_width, content_height) = geometry.content;
    let resampling = settings.resampling;
    let mut oriented = (rotation != 1).then(|| crate::exif::orient(&source.pixels, rotation));
    settings.photo_edit.apply(&source.pixels, &mut oriented)?;
    let input = oriented.as_ref().unwrap_or(&source.pixels);
    let pixel_type = input.pixel_type();
    let mut pixels = if (input.width(), input.height()) == geometry.content {
        oriented.unwrap_or_else(|| source.pixels.copy())
    } else {
        let mut output = Image::new(content_width, content_height, pixel_type);
        let mut options = ResizeOptions::new()
            .resize_alg(resampling.algorithm())
            .use_alpha(false);
        if geometry.crop {
            options = options.fit_into_destination(None);
        }
        let mut resizer = Resizer::new();
        match (resampling, icc) {
            (Resampling::Nearest, _) => {
                resizer.resize(input, &mut output, &options)?;
            }
            (_, Some(profile)) => profile.filter(input, &mut output, &options)?,
            (_, None) if pixel_type == PixelType::U16x4 => {
                filter_float::<2>(input, &mut output, &options, gamma.map(|g| g.into_value()))?;
            }
            (Resampling::Lanczos3, None) => {
                filter_float::<1>(input, &mut output, &options, gamma.map(|g| g.into_value()))?;
            }
            (_, None) => {
                let mapper = if let Some(gamma) = gamma {
                    let g = gamma.into_value();
                    fast_image_resize::PixelComponentMapper::new(|v| v.powf(1.0 / g), |v| v.powf(g))
                } else {
                    create_srgb_mapper()
                };
                let mut linear = Image::new(input.width(), input.height(), PixelType::U16x4);
                mapper.forward_map(input, &mut linear)?;
                let mut filtered = Image::new(content_width, content_height, PixelType::U16x4);
                let options = options.use_alpha(true);
                resizer.resize(&linear, &mut filtered, &options)?;
                mapper.backward_map(&filtered, &mut output)?;
                for pixel in output.buffer_mut().chunks_exact_mut(4) {
                    if pixel[3] == 0 {
                        pixel[..3].fill(0);
                    }
                }
            }
        }
        output
    };
    if geometry.output != geometry.content {
        let mut canvas = Image::new(width, height, pixel_type);
        let pixel_bytes = pixel_type.size();
        let left = ((width - content_width) / 2) as usize * pixel_bytes;
        let top = ((height - content_height) / 2) as usize;
        let stride = width as usize * pixel_bytes;
        for (row, content) in pixels
            .buffer()
            .chunks_exact(content_width as usize * pixel_bytes)
            .enumerate()
        {
            let start = (row + top) * stride + left;
            canvas.buffer_mut()[start..start + content.len()].copy_from_slice(content);
        }
        pixels = canvas;
    }
    Ok(Raster {
        pixels,
        color: geometry.output_color(source.color),
    })
}

pub(crate) fn read_sample(bytes: &[u8]) -> u16 {
    if bytes.len() == 1 {
        u16::from(bytes[0])
    } else {
        u16::from_ne_bytes([bytes[0], bytes[1]])
    }
}

pub(crate) fn write_sample(bytes: &mut [u8], value: u16) {
    if bytes.len() == 1 {
        bytes[0] = value.min(255) as u8;
    } else {
        bytes.copy_from_slice(&value.to_ne_bytes());
    }
}

fn filter_float<const SAMPLE_BYTES: usize>(
    input: &Image,
    output: &mut Image,
    options: &ResizeOptions,
    gamma: Option<f32>,
) -> Result<()> {
    let max = if SAMPLE_BYTES == 1 { 255.0 } else { 65535.0 };
    // Both convolution passes need signed samples: the negative lobes of Lanczos
    // can push even an opaque diagonal edge outside the nominal range between passes.
    // Alpha in source sample units also preserves faint color in 16-bit images.
    let to_light = |v: f32| {
        let srgb = v / max;
        if let Some(g) = gamma {
            srgb.powf(1.0 / g)
        } else if srgb <= 0.04045 {
            srgb / 12.92
        } else {
            ((srgb + 0.055) / 1.055).powf(2.4)
        }
    };
    let light8 = if SAMPLE_BYTES == 1 {
        std::array::from_fn::<_, 256, _>(|v| to_light(v as f32))
    } else {
        [0.0; 256]
    };
    let mut linear = Image::new(input.width(), input.height(), PixelType::F32x4);
    for (pixel, dst) in input
        .buffer()
        .chunks_exact(4 * SAMPLE_BYTES)
        .zip(linear.typed_image_mut::<F32x4>().unwrap().pixels_mut())
    {
        let alpha = f32::from(read_sample(&pixel[3 * SAMPLE_BYTES..]));
        for (color, dst) in pixel.chunks_exact(SAMPLE_BYTES).zip(&mut dst.0[..3]) {
            let light = if SAMPLE_BYTES == 1 {
                light8[usize::from(color[0])]
            } else {
                to_light(f32::from(read_sample(color)))
            };
            *dst = light * alpha;
        }
        dst.0[3] = alpha;
    }
    let mut filtered = Image::new(output.width(), output.height(), PixelType::F32x4);
    Resizer::new().resize(&linear, &mut filtered, options)?;
    drop(linear);
    let filtered = filtered.typed_image::<F32x4>().unwrap();
    for (pixel, dst) in filtered
        .pixels()
        .iter()
        .zip(output.buffer_mut().chunks_exact_mut(4 * SAMPLE_BYTES))
    {
        let alpha = pixel.0[3];
        let coverage = alpha.clamp(0.0, max).round() as u16;
        if coverage == 0 {
            dst.fill(0);
            continue;
        }
        for (color, dst) in pixel.0[..3].iter().zip(dst.chunks_exact_mut(SAMPLE_BYTES)) {
            let light = (*color / alpha).clamp(0.0, 1.0);
            let srgb = if let Some(g) = gamma {
                light.powf(g)
            } else if light <= 0.0031308 {
                light * 12.92
            } else {
                1.055 * light.powf(1.0 / 2.4) - 0.055
            };
            write_sample(dst, (srgb * max).round() as u16);
        }
        write_sample(&mut dst[3 * SAMPLE_BYTES..], coverage);
    }
    Ok(())
}
