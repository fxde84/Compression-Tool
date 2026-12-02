use crate::resize::{read_sample, write_sample};
use anyhow::{Context, Result, ensure};
use fast_image_resize::{
    FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer, images::Image, pixels::F32x4,
};
use lcms2::{Flags, Intent, PixelFormat, Profile, Tag, TagSignature, Transform};

/// Color transforms operate on straight samples independently of coverage.
pub(crate) struct IccProfile {
    pub bytes: Vec<u8>,
    gray: bool,
    sample_bytes: usize,
    transform: LinearTransform,
}

enum LinearTransform {
    Curves(Vec<Vec<f32>>),
    Xyz {
        forward: Transform<u8, [f32; 3]>,
        inverse: Option<Transform<[f32; 3], u8>>,
    },
}

// A linear primary matrix commutes with the weighted filter. Omitting the
// matrix and its inverse avoids cancellation against a saturated neighbor
// channel (e.g. RGB16 [65535, 1, 1]). A LUT profile must use its actual PCS.
fn channel_curves(profile: &Profile, gray: bool, max: u16) -> Option<Vec<Vec<f32>>> {
    use TagSignature::*;
    let lut_tags = [
        AToB0Tag, AToB1Tag, AToB2Tag, BToA0Tag, BToA1Tag, BToA2Tag, DToB0Tag, DToB1Tag, DToB2Tag,
        DToB3Tag, BToD0Tag, BToD1Tag, BToD2Tag, BToD3Tag,
    ];
    if !profile.is_matrix_shaper() || lut_tags.iter().any(|&tag| profile.has_tag(tag)) {
        return None;
    }
    let tags: &[TagSignature] = if gray {
        &[TagSignature::GrayTRCTag]
    } else {
        &[
            TagSignature::RedTRCTag,
            TagSignature::GreenTRCTag,
            TagSignature::BlueTRCTag,
        ]
    };
    tags.iter()
        .map(|&tag| {
            let Tag::ToneCurve(trc) = profile.read_tag(tag) else {
                return None;
            };
            let samples: Vec<f32> = (0..=max)
                .map(|v| trc.eval(f32::from(v) / f32::from(max)))
                .collect();
            (samples.iter().all(|v| v.is_finite())
                && samples.is_sorted()
                && samples[0] < samples[usize::from(max)])
            .then_some(samples)
        })
        .collect()
}

impl LinearTransform {
    fn forward(&self, packed: &[u8], linear: &mut [[f32; 3]], sample_bytes: usize) {
        match self {
            Self::Xyz { forward, .. } => forward.transform_pixels(packed, linear),
            Self::Curves(curves) => {
                for (src, dst) in packed.chunks_exact(curves.len() * sample_bytes).zip(linear) {
                    for ((c, sample), curve) in dst
                        .iter_mut()
                        .zip(src.chunks_exact(sample_bytes))
                        .zip(curves)
                    {
                        *c = curve[usize::from(read_sample(sample))];
                    }
                }
            }
        }
    }

    fn inverse(&self, linear: &[[f32; 3]], packed: &mut [u8], sample_bytes: usize) -> Result<()> {
        match self {
            Self::Xyz { inverse, .. } => inverse
                .as_ref()
                .context("ICC-Rücktransformation fehlt")?
                .transform_pixels(linear, packed),
            Self::Curves(curves) => {
                for (src, dst) in linear
                    .iter()
                    .zip(packed.chunks_exact_mut(curves.len() * sample_bytes))
                {
                    for ((&light, sample), curve) in src
                        .iter()
                        .zip(dst.chunks_exact_mut(sample_bytes))
                        .zip(curves)
                    {
                        let high = curve.partition_point(|&v| v < light).min(curve.len() - 1);
                        let low = high.saturating_sub(1);
                        let code = if light - curve[low] < curve[high] - light {
                            low
                        } else {
                            high
                        };
                        write_sample(sample, code as u16);
                    }
                }
            }
        }
        Ok(())
    }
}

impl IccProfile {
    pub fn new(bytes: Vec<u8>, gray: bool, sixteen: bool) -> Result<Self> {
        ensure!(
            bytes.len() >= 132
                && u32::from_be_bytes(bytes[..4].try_into()?) as usize == bytes.len()
                && &bytes[36..40] == b"acsp",
            "Ungültiger ICC-Profilkopf oder unvollständiges Profil"
        );
        ensure!(
            matches!(bytes[8], 2 | 4)
                && matches!(&bytes[12..16], b"scnr" | b"mntr" | b"prtr" | b"spac")
                && matches!(&bytes[20..24], b"XYZ " | b"Lab "),
            "Nicht unterstützte ICC-Profilklasse, Version oder PCS"
        );
        ensure!(
            &bytes[16..20] == if gray { b"GRAY" } else { b"RGB " },
            "ICC-Farbraum passt nicht zu den Bildkanälen"
        );
        let profile = Profile::new_icc(&bytes).context("ICC-Profil lesen")?;
        let xyz = Profile::new_xyz();
        let format = match (gray, sixteen) {
            (true, false) => PixelFormat::GRAY_8,
            (true, true) => PixelFormat::GRAY_16,
            (false, false) => PixelFormat::RGB_8,
            (false, true) => PixelFormat::RGB_16,
        };
        let intent = Intent::RelativeColorimetric;
        let to_xyz = Transform::new_flags(
            &profile,
            format,
            &xyz,
            PixelFormat::XYZ_FLT,
            intent,
            Flags::NO_OPTIMIZE,
        )
        .context("ICC-Transformation nach XYZ erstellen")?;
        let transform = match channel_curves(&profile, gray, if sixteen { u16::MAX } else { 255 }) {
            Some(trcs) => LinearTransform::Curves(trcs),
            None => LinearTransform::Xyz {
                forward: to_xyz,
                inverse: Transform::new_flags(
                    &xyz,
                    PixelFormat::XYZ_FLT,
                    &profile,
                    format,
                    intent,
                    Flags::NO_OPTIMIZE,
                )
                .ok(),
            },
        };
        Ok(Self {
            bytes,
            gray,
            sample_bytes: if sixteen { 2 } else { 1 },
            transform,
        })
    }

    pub fn is_gray(&self) -> bool {
        self.gray
    }

    pub fn can_filter(&self) -> bool {
        !matches!(self.transform, LinearTransform::Xyz { inverse: None, .. })
    }

    pub fn filter(&self, input: &Image, output: &mut Image, options: &ResizeOptions) -> Result<()> {
        let sample_bytes = self.sample_bytes;
        let color_bytes = if self.gray {
            sample_bytes
        } else {
            3 * sample_bytes
        };
        let width = input.width() as usize;
        let mut packed = vec![0; width * color_bytes];
        let mut colors = vec![[0.0; 3]; width];
        let mut linear = Image::new(input.width(), input.height(), PixelType::F32x4);
        for (row, work) in input.buffer().chunks_exact(width * 4 * sample_bytes).zip(
            linear
                .typed_image_mut::<F32x4>()
                .unwrap()
                .pixels_mut()
                .chunks_exact_mut(width),
        ) {
            for (src, device) in row
                .chunks_exact(4 * sample_bytes)
                .zip(packed.chunks_exact_mut(color_bytes))
            {
                device.copy_from_slice(&src[..color_bytes]);
            }
            self.transform.forward(&packed, &mut colors, sample_bytes);
            for ((src, color), work) in row.chunks_exact(4 * sample_bytes).zip(&colors).zip(work) {
                let a = f32::from(read_sample(&src[3 * sample_bytes..]));
                work.0 = [color[0] * a, color[1] * a, color[2] * a, a];
            }
        }
        let mut filtered = Image::new(output.width(), output.height(), PixelType::F32x4);
        Resizer::new().resize(&linear, &mut filtered, options)?;
        drop(linear);
        let clamp_xyz = options.algorithm == ResizeAlg::Convolution(FilterType::Lanczos3)
            && matches!(self.transform, LinearTransform::Xyz { .. });
        let width = output.width() as usize;
        packed.resize(width * color_bytes, 0);
        colors.resize(width, [0.0; 3]);
        for (work, row) in filtered
            .typed_image::<F32x4>()
            .unwrap()
            .pixels()
            .chunks_exact(width)
            .zip(
                output
                    .buffer_mut()
                    .chunks_exact_mut(width * 4 * sample_bytes),
            )
        {
            for (p, color) in work.iter().zip(&mut colors) {
                let [x, y, z, a] = p.0;
                *color = if a.round() > 0.0 {
                    let straight = [x / a, y / a, z / a];
                    if clamp_xyz {
                        // Negative lobes can leave the ICC XYZ PCS range (u1.15).
                        straight.map(|v| v.clamp(0.0, 65535.0 / 32768.0))
                    } else {
                        straight
                    }
                } else {
                    [0.0; 3]
                };
            }
            self.transform.inverse(&colors, &mut packed, sample_bytes)?;
            for ((p, device), dst) in work
                .iter()
                .zip(packed.chunks_exact(color_bytes))
                .zip(row.chunks_exact_mut(4 * sample_bytes))
            {
                let a = p.0[3].round() as u16;
                if a == 0 {
                    dst.fill(0);
                    continue;
                }
                dst[..color_bytes].copy_from_slice(device);
                if self.gray {
                    dst[sample_bytes..2 * sample_bytes].copy_from_slice(device);
                    dst[2 * sample_bytes..3 * sample_bytes].copy_from_slice(device);
                }
                write_sample(&mut dst[3 * sample_bytes..], a);
            }
        }
        Ok(())
    }

    /// WebP stores RGB. Convert a profiled gray result into its default sRGB space.
    pub fn gray_to_webp_srgb(&self, image: &mut crate::webp_image::Image) -> Result<()> {
        let profile = Profile::new_icc(&self.bytes)?;
        let transform = Transform::<u8, [u8; 3]>::new_flags(
            &profile,
            PixelFormat::GRAY_8,
            &Profile::new_srgb(),
            PixelFormat::RGB_8,
            Intent::RelativeColorimetric,
            Flags::NO_OPTIMIZE,
        )?;
        let mut gray = vec![0; image.width as usize];
        let mut rgb = vec![[0; 3]; gray.len()];
        for row in image.pixels.chunks_exact_mut(gray.len() * 4) {
            for (p, g) in row.chunks_exact(4).zip(&mut gray) {
                *g = p[0];
            }
            transform.transform_pixels(&gray, &mut rgb);
            for (p, rgb) in row.chunks_exact_mut(4).zip(&rgb) {
                p[..3].copy_from_slice(rgb);
            }
        }
        Ok(())
    }
}
