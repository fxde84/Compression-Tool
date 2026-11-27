use crate::{
    Metadata,
    png_image::MAX_BYTES,
    resize::{Raster, check_dimensions},
};
use anyhow::{Result, ensure};
use fast_image_resize::{PixelType, images::Image};
use heifer::heifer_isobmff::{
    HeifFile,
    boxes::{ColorInfo, Property},
};
mod encode;
pub(crate) use encode::encode;

pub fn has_signature(bytes: &[u8]) -> bool {
    bytes.get(4..8) == Some(b"ftyp")
        && matches!(
            heifer::check_file_type(bytes),
            heifer::FileTypeResult::Supported | heifer::FileTypeResult::MayBe
        )
}

pub fn decode(bytes: &[u8]) -> Result<(Raster, Metadata)> {
    let info = heifer::read_info(bytes)?;
    ensure!(
        info.has_primary_image && !info.has_sequence && info.kind != heifer::FileKind::Sequence,
        "HEIC-Bildsequenzen werden noch nicht unterstützt"
    );
    ensure!(
        matches!(&info.item_type.0, b"hvc1" | b"grid"),
        "HEIC-Import erfordert ein HEVC-Einzelbild oder Bildraster"
    );
    ensure!(
        info.bit_depth == 8,
        "HEIC-Import unterstützt derzeit SDR-Fotos mit 8 Bit je Kanal"
    );
    check_dimensions(info.width, info.height, PixelType::U8x4)?;

    let file = HeifFile::parse(bytes)?;
    let id = file.primary_id;
    ensure!(
        file.top_level_image_ids().len() == 1,
        "HEIC-Sammlungen mit mehreren Hauptbildern werden noch nicht unterstützt"
    );
    let tiles = file.referenced_items(id, b"dimg");
    for &tile in tiles {
        ensure!(
            file.item(tile)?.item_type.0 == *b"hvc1",
            "Das HEIC-Bildraster benötigt HEVC-Kacheln"
        );
    }
    for item in std::iter::once(id).chain(tiles.iter().copied()) {
        ensure!(
            file.referenced_items(item, b"prem").is_empty(),
            "HEIC mit vormultipliziertem Alpha wird noch nicht unterstützt"
        );
        ensure!(
            !file.item_properties(item)?.any(|p| matches!(
                p,
                Property::Color(ColorInfo::Nclx {
                    transfer: 16 | 18,
                    ..
                })
            )),
            "HEIC mit HDR-Transferfunktion wird noch nicht unterstützt"
        );
    }
    let auxiliary = heifer::item_auxiliary_images(&file, id)?;
    ensure!(
        auxiliary.iter().all(|a| a.is_alpha()),
        "HEIC enthält ein zusätzliches Bild, etwa eine HDR-Gainmap oder Tiefenkarte"
    );
    ensure!(
        auxiliary.iter().all(|a| a.bit_depth == 8),
        "HEIC-Alpha erfordert 8 Bit je Kanal"
    );
    let mut metadata = heifer::item_metadata(&file, id)?;
    // Some cameras terminate the MIME item's UTF-8 XMP packet with a NUL.
    if let Some(xmp) = &mut metadata.xmp
        && xmp.last() == Some(&0)
    {
        xmp.pop();
    }
    let options = heifer::Options::new()
        .with_max_threads(1)
        .with_max_pixels((MAX_BYTES / 4) as u64);
    // An embedded ICC profile describes the decoded samples. Without an ICC
    // profile, interpret NCLX/VUI and convert to the core's sRGB working input.
    let image = if metadata.icc_profile.is_some() {
        heifer::decode_rgba8(bytes, &options)?
    } else {
        heifer::decode_srgb_rgba8(bytes, &options)?
    };
    ensure!(
        (image.width, image.height) == (info.width, info.height),
        "HEIC-Bildmaße widersprechen der Vorschau"
    );
    let coded_item = tiles.first().copied().unwrap_or(id);
    let mono = file
        .hevc_config(coded_item)?
        .is_some_and(|config| config.chroma_format == 0);
    // A monochrome HEVC item may describe the expanded RGB samples with an RGB ICC profile.
    let gray = mono
        && metadata
            .icc_profile
            .as_ref()
            .is_none_or(|p| p.get(16..20) == Some(b"GRAY"));
    let raster = Raster {
        color: match (gray, image.has_alpha) {
            (true, true) => png::ColorType::GrayscaleAlpha,
            (true, false) => png::ColorType::Grayscale,
            (false, true) => png::ColorType::Rgba,
            (false, false) => png::ColorType::Rgb,
        },
        pixels: Image::from_vec_u8(image.width, image.height, image.data, PixelType::U8x4)?,
    };
    Ok((
        raster,
        Metadata {
            icc: metadata.icc_profile,
            exif: metadata.exif,
            xmp: metadata.xmp,
        },
    ))
}
