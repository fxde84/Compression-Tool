use crate::{
    Candidate, Operation, Plan, Preset, Report, Source, check_destination, extension, jpeg_image,
    png_image, publish, should_skip, skipped, webp_image,
};
use anyhow::{Result, bail, ensure};
use fast_image_resize::{
    FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer, create_srgb_mapper,
    images::{Image, ImageRef},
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
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum Size {
    Percent {
        percent: f64,
    },
    Width {
        width: u32,
    },
    Height {
        height: u32,
    },
    Box {
        width: u32,
        height: u32,
        #[serde(default)]
        fit: Fit,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResizeSettings {
    pub size: Size,
    #[serde(default)]
    pub allow_upscale: bool,
    #[serde(default)]
    pub resampling: Resampling,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Resize {
    pub settings: ResizeSettings,
    pub output_width: u32,
    pub output_height: u32,
}

struct Geometry {
    output: (u32, u32),
    content: (u32, u32),
    crop: bool,
}

const MAX_AXIS: u32 = 65_535;

pub(crate) fn check_dimensions(width: u32, height: u32) -> Result<()> {
    check_axis(width)?;
    check_axis(height)?;
    ensure!(
        u64::from(width) * u64::from(height) * 4 <= png_image::MAX_BYTES as u64,
        "RGBA-Pixelpuffer für die Größenänderung überschreitet 128 MiB"
    );
    Ok(())
}

fn check_axis(value: u32) -> Result<()> {
    ensure!(
        (1..=MAX_AXIS).contains(&value),
        "Erlaubt sind 1 bis {MAX_AXIS} Pixel je Achse"
    );
    Ok(())
}

impl ResizeSettings {
    fn geometry(self, width: u32, height: u32) -> Result<Geometry> {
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
        let geometry = match self.size {
            Size::Percent { percent } => {
                ensure!(
                    percent.is_finite() && percent > 0.0,
                    "Prozentwert muss größer als null sein"
                );
                make(scale(percent / 100.0))
            }
            Size::Width { width } => {
                check_axis(width)?;
                make(scale(ratio_x(width)))
            }
            Size::Height { height } => {
                check_axis(height)?;
                make(scale(ratio_y(height)))
            }
            Size::Box { width, height, fit } => {
                check_axis(width)?;
                check_axis(height)?;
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
        check_dimensions(geometry.output.0, geometry.output.1)?;
        if self.resampling == Resampling::Smooth {
            // U16 convolution can use either source width or source height for its intermediate plane.
            let (target_width, target_height) = geometry.content;
            let mixed_area = (u64::from(width) * u64::from(target_height))
                .max(u64::from(height) * u64::from(target_width));
            ensure!(
                mixed_area * 8 <= 2 * png_image::MAX_BYTES as u64,
                "Zwischenpuffer für geglättete Größenänderung überschreitet 256 MiB"
            );
        }
        Ok(geometry)
    }
}

pub(crate) struct ResizeSource {
    image: webp_image::Image,
    intent: png::SrgbRenderingIntent,
    format: &'static str,
}

impl ResizeSource {
    pub(crate) fn read(source: &Source) -> Result<Self> {
        let bytes = &source.bytes;
        let intent = png::SrgbRenderingIntent::Perceptual;
        if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
            let image = webp_image::read(bytes)?;
            ensure!(
                image.metadata == webp_image::Metadata::default(),
                "Größenänderung unterstützt WebP mit ICC, EXIF oder XMP noch nicht"
            );
            Ok(Self {
                image,
                intent,
                format: "webp",
            })
        } else if bytes.starts_with(&[0xff, 0xd8]) {
            Ok(Self {
                image: jpeg_image::for_resize(bytes)?,
                intent,
                format: "jpeg",
            })
        } else {
            let (image, intent) = png_image::for_resize(bytes)?;
            Ok(Self {
                image,
                intent,
                format: "png",
            })
        }
    }

    pub(crate) fn prepare(
        &self,
        source: &Source,
        destination: &std::path::Path,
        preset: Preset,
        quality: Option<u8>,
        settings: ResizeSettings,
    ) -> Result<Plan> {
        let (destination, destination_exists) = check_destination(&source.path, destination)?;
        let (width, height) = (self.image.width, self.image.height);
        let geometry = settings.geometry(width, height)?;
        let (output_width, output_height) = geometry.output;
        let operation = match (extension(&destination).as_str(), quality) {
            ("png", None) => Operation::ResizeToPngLossless,
            ("jpg" | "jpeg" | "jpe", Some(1..=100)) => {
                ensure!(
                    !self.image.alpha && geometry.output == geometry.content,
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
            _ => bail!("Größenänderung erfordert eine PNG-, JPEG- oder WebP-Zieldatei"),
        };
        if matches!(
            operation,
            Operation::ResizeToWebpLossless | Operation::ResizeToWebpLossy
        ) {
            webp_image::check_dimensions(output_width, output_height)?;
        }
        Ok(Plan {
            schema_version: 1,
            operation,
            source: source.path.clone(),
            destination,
            preset,
            quality,
            source_sha256: source.sha256.clone(),
            input_bytes: source.bytes.len(),
            width,
            height,
            bit_depth: 8,
            color_type: if self.image.alpha { "Rgba" } else { "Rgb" }.into(),
            destination_exists,
            resize: Some(Resize {
                settings,
                output_width,
                output_height,
            }),
        })
    }

    pub(crate) fn run(&self, plan: Plan) -> Result<Report> {
        if should_skip(&plan)? {
            return Ok(skipped(plan));
        }
        let resize = plan.resize.expect("Größenplan");
        let geometry = resize.settings.geometry(plan.width, plan.height)?;
        let image = resize_pixels(&self.image, &geometry, resize.settings.resampling)?;
        let (bytes, output_format, codec, reason) = match plan.operation {
            Operation::ResizeToPngLossless => {
                let (bytes, reason) = png_image::encode_resized(&image, self.intent, plan.preset)?;
                (bytes, "png", "oxipng", reason)
            }
            Operation::ResizeToJpegLossy => {
                let quality = plan.quality.expect("JPEG-Qualität");
                let bytes = jpeg_image::encode_resized(&image, quality, plan.preset)?;
                (bytes, "jpeg", "libjpeg-turbo", "lossy_verified")
            }
            Operation::ResizeToWebpLossless | Operation::ResizeToWebpLossy => {
                let Candidate::Encoded(bytes) =
                    webp_image::encode(&image, plan.preset, plan.quality, None)?
                else {
                    unreachable!("WebP-Ausgabe wird aus neuen Pixeln kodiert");
                };
                (
                    bytes,
                    "webp",
                    "libwebp",
                    if plan.quality.is_some() {
                        "lossy_verified"
                    } else {
                        "lossless_verified"
                    },
                )
            }
            _ => unreachable!("Unbekannte Operation für Größenänderung"),
        };
        if !publish(&plan.destination, &bytes)? {
            return Ok(skipped(plan));
        }
        Ok(Report {
            schema_version: 1,
            status: "resized",
            reason,
            output_bytes: Some(bytes.len()),
            saved_bytes: None,
            verified: true,
            jpeg_scan_mode: None,
            resize_result: Some(ResizeResult {
                input_width: plan.width,
                input_height: plan.height,
                output_width: image.width,
                output_height: image.height,
                input_format: self.format,
                output_format,
                dimensions_changed: (plan.width, plan.height) != (image.width, image.height),
            }),
            compression: Some(Compression {
                codec,
                mode: if plan.quality.is_some() {
                    "lossy"
                } else {
                    "lossless"
                },
            }),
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
    source: &webp_image::Image,
    geometry: &Geometry,
    resampling: Resampling,
) -> Result<webp_image::Image> {
    let (width, height) = geometry.output;
    let (content_width, content_height) = geometry.content;
    let mut pixels = if (source.width, source.height) == geometry.content {
        source.pixels.clone()
    } else {
        let input = ImageRef::new(source.width, source.height, &source.pixels, PixelType::U8x4)?;
        let mut output = Image::new(content_width, content_height, PixelType::U8x4);
        let mut options = ResizeOptions::new();
        if geometry.crop {
            options = options.fit_into_destination(None);
        }
        let mut resizer = Resizer::new();
        match resampling {
            Resampling::Nearest => {
                let options = options.resize_alg(ResizeAlg::Nearest).use_alpha(false);
                resizer.resize(&input, &mut output, &options)?;
            }
            Resampling::Smooth => {
                let mapper = create_srgb_mapper();
                let mut linear = Image::new(source.width, source.height, PixelType::U16x4);
                mapper.forward_map(&input, &mut linear)?;
                let mut filtered = Image::new(content_width, content_height, PixelType::U16x4);
                let options = options
                    .resize_alg(ResizeAlg::Convolution(FilterType::Bilinear))
                    .use_alpha(true);
                resizer.resize(&linear, &mut filtered, &options)?;
                mapper.backward_map(&filtered, &mut output)?;
                for pixel in output.buffer_mut().chunks_exact_mut(4) {
                    if pixel[3] == 0 {
                        pixel[..3].fill(0);
                    }
                }
            }
        }
        output.into_vec()
    };
    let padded = geometry.output != geometry.content;
    if padded {
        let mut canvas = vec![0; width as usize * height as usize * 4];
        let left = ((width - content_width) / 2) as usize * 4;
        let top = ((height - content_height) / 2) as usize;
        let stride = width as usize * 4;
        for (row, content) in pixels.chunks_exact(content_width as usize * 4).enumerate() {
            let start = (row + top) * stride + left;
            canvas[start..start + content.len()].copy_from_slice(content);
        }
        pixels = canvas;
    }
    Ok(webp_image::Image {
        width,
        height,
        alpha: source.alpha || padded,
        pixels,
        metadata: Default::default(),
        source_is_vp8: false,
    })
}
