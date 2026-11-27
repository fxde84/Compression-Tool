use crate::{Metadata, Preset, resize::Raster};
use anyhow::{Result, ensure};
use heifer::heifer_isobmff::{
    ItemId,
    boxes::{ColorInfo, HevcConfig},
    writer::{ALPHA_URN, HeifWriter, ImageSpec},
};
use heifer_hevc_enc::encoder::{
    ChromaFormat, CodingOptions, EncodedPicture, EncoderConfig, Planes16, SpeedPreset,
    encode_picture16_with,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Layer {
    Color,
    Gray,
    Alpha,
}

struct LayerEncoder {
    layer: Layer,
    config: EncoderConfig,
    coding: CodingOptions,
}

impl LayerEncoder {
    fn new(layer: Layer, preset: Preset, quality: Option<u8>, profiled: bool) -> Self {
        // GBR uses the identity matrix. A monochrome item carries one full-range plane.
        let matrix = if layer == Layer::Color { 0 } else { 6 };
        let colour = if profiled || layer == Layer::Alpha {
            (2, 2, matrix)
        } else {
            (1, 13, matrix)
        };
        Self {
            layer,
            config: EncoderConfig {
                qp: quality.map_or(0, |q| (((100 - u16::from(q)) * 51 + 50) / 100) as u8),
                full_range: true,
                colour,
                speed: match preset {
                    Preset::Fast => SpeedPreset::Fast,
                    Preset::Thorough => SpeedPreset::Slow,
                },
            },
            coding: CodingOptions {
                chroma_format: if layer == Layer::Color {
                    ChromaFormat::Chroma444
                } else {
                    ChromaFormat::Monochrome
                },
                lossless: quality.is_none() || layer == Layer::Alpha,
            },
        }
    }

    fn write(
        &self,
        writer: &mut HeifWriter,
        raster: &Raster,
        icc: Option<&[u8]>,
    ) -> Result<ItemId> {
        const TILE: u32 = 512;
        let (width, height) = (raster.pixels.width(), raster.pixels.height());
        let (cols, rows) = (width.div_ceil(TILE), height.div_ceil(TILE));
        let grid = rows * cols > 1;
        let tile_size = if grid {
            (width.clamp(64, TILE), height.clamp(64, TILE))
        } else {
            (width, height)
        };
        let (primaries, transfer, matrix) = self.config.colour;
        let color = (self.layer != Layer::Alpha).then_some(ColorInfo::Nclx {
            primaries: primaries.into(),
            transfer: transfer.into(),
            matrix: matrix.into(),
            full_range: true,
        });
        let auxiliary = (self.layer == Layer::Alpha).then_some(ALPHA_URN);
        let mut items = Vec::with_capacity((rows * cols) as usize);
        for row in 0..rows {
            for col in 0..cols {
                let picture = self.encode_tile(raster, (col * TILE, row * TILE), tile_size)?;
                let config = HevcConfig {
                    profile_idc: picture.profile_idc,
                    level_idc: picture.level_idc,
                    chroma_format: picture.chroma_format,
                    bit_depth_luma: 8,
                    bit_depth_chroma: 8,
                    nal_length_size: 4,
                    nal_units: picture.parameter_sets,
                };
                let mut spec =
                    ImageSpec::new(picture.width, picture.height, config, &picture.slices);
                spec.color = color.clone();
                spec.hidden = grid || auxiliary.is_some();
                if !grid {
                    spec.auxiliary_type = auxiliary;
                }
                items.push(writer.add_image(&spec));
            }
        }
        let id = if grid {
            writer.add_grid(
                rows as u16,
                cols as u16,
                width,
                height,
                &items,
                color.as_ref(),
                auxiliary,
            )
        } else {
            items[0]
        };
        if let Some(bytes) = icc {
            writer.add_icc_profile(id, bytes);
        }
        Ok(id)
    }

    fn encode_tile(
        &self,
        raster: &Raster,
        origin: (u32, u32),
        size: (u32, u32),
    ) -> Result<EncodedPicture> {
        let (width, height) = (raster.pixels.width(), raster.pixels.height());
        let buf = raster.pixels.buffer();
        let count = (size.0 * size.1) as usize;
        let mut luma = Vec::with_capacity(count);
        let mut chroma = (self.layer == Layer::Color)
            .then(|| (Vec::with_capacity(count), Vec::with_capacity(count)));
        let channel = match self.layer {
            Layer::Color => 1,
            Layer::Gray => 0,
            Layer::Alpha => 3,
        };
        for y in 0..size.1 {
            let row = (origin.1 + y).min(height - 1) * width;
            for x in 0..size.0 {
                let px = 4 * (row + (origin.0 + x).min(width - 1)) as usize;
                luma.push(u16::from(buf[px + channel]));
                if let Some((blue, red)) = &mut chroma {
                    blue.push(u16::from(buf[px + 2]));
                    red.push(u16::from(buf[px]));
                }
            }
        }
        let planes = Planes16 {
            bit_depth: 8,
            y: &luma,
            chroma: chroma.as_ref().map(|(b, r)| (b.as_slice(), r.as_slice())),
        };
        Ok(encode_picture16_with(
            size.0,
            size.1,
            planes,
            &self.coding,
            &self.config,
        )?)
    }
}

pub(crate) fn encode(
    raster: &Raster,
    icc: Option<&[u8]>,
    metadata: &Metadata,
    preset: Preset,
    quality: Option<u8>,
) -> Result<Vec<u8>> {
    ensure!(
        raster.depth() == png::BitDepth::Eight,
        "HEIC-Ausgabe erfordert 8 Bit pro Kanal"
    );
    let mut writer = HeifWriter::new();
    let layer = match raster.color {
        png::ColorType::Grayscale | png::ColorType::GrayscaleAlpha => Layer::Gray,
        _ => Layer::Color,
    };
    let primary =
        LayerEncoder::new(layer, preset, quality, icc.is_some()).write(&mut writer, raster, icc)?;
    if raster.has_alpha() {
        let alpha = LayerEncoder::new(Layer::Alpha, preset, None, false).write(
            &mut writer,
            raster,
            None,
        )?;
        writer.add_reference(*b"auxl", alpha, &[primary]);
    }
    writer.set_primary(primary);
    if let Some(exif) = &metadata.exif {
        writer.add_exif(primary, exif);
    }
    if let Some(xmp) = &metadata.xmp {
        writer.add_xmp(primary, xmp);
    }
    let mut bytes = writer.finish();
    if layer == Layer::Color {
        // The writer declares Main profile. 4:4:4 uses HEVC Range Extensions (heix).
        ensure!(
            bytes.get(4..24) == Some(b"ftypheic\0\0\0\0mif1heic"),
            "Unerwarteter HEIF-Dateikopf"
        );
        bytes[8..12].copy_from_slice(b"heix");
        bytes[20..24].copy_from_slice(b"heix");
    }
    let (decoded, info) = super::decode(&bytes)?;
    ensure!(
        decoded.pixels.width() == raster.pixels.width()
            && decoded.pixels.height() == raster.pixels.height()
            && decoded.color == raster.color,
        "HEIC-Prüfung: Bildmaße oder Farbkanäle unterscheiden sich"
    );
    let actual = decoded.pixels.buffer();
    let expected = raster.pixels.buffer();
    if quality.is_none() {
        ensure!(
            actual == expected,
            "HEIC-Prüfung: Verlustfreie Farb- oder Alphawerte unterscheiden sich"
        );
    } else {
        ensure!(
            actual
                .iter()
                .skip(3)
                .step_by(4)
                .eq(expected.iter().skip(3).step_by(4)),
            "HEIC-Prüfung: Alphawerte unterscheiden sich"
        );
    }
    ensure!(
        info.icc.as_deref() == icc && info.exif == metadata.exif && info.xmp == metadata.xmp,
        "HEIC-Prüfung: ICC, EXIF oder XMP unterscheiden sich"
    );
    Ok(bytes)
}
