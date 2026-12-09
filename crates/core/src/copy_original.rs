use crate::{
    Metadata, Operation, Plan, Preset, Source, Target, XmpConflict, exif, extension, photo,
};
use anyhow::{Context, Result, bail, ensure};
use std::{io::Cursor, path::Path};

struct ImageInfo {
    size: (u32, u32),
    display_size: (u32, u32),
    depth: u8,
    color: String,
    tags: Option<photo::Tags>,
}

impl ImageInfo {
    // Only the container and naming metadata are needed. Never rasterize a master to copy it.
    fn read(data: &[u8], ext: &str, naming: bool) -> Result<Self> {
        let mut metadata = Metadata::default();
        let mut orientation = None;
        let (size, depth, color) = match ext {
            "png" => {
                if naming {
                    metadata = crate::png_image::naming_metadata(data)?;
                }
                let mut decoder = png::Decoder::new(Cursor::new(data));
                let h = decoder.read_header_info()?;
                (
                    (h.width, h.height),
                    h.bit_depth as u8,
                    format!("{:?}", h.color_type),
                )
            }
            "jpg" | "jpeg" | "jpe" => {
                if naming {
                    metadata = crate::jpeg_image::naming_metadata(data)?;
                }
                let h = turbojpeg::read_header(data)?;
                (
                    (h.width.try_into()?, h.height.try_into()?),
                    8,
                    format!("{:?}", h.colorspace),
                )
            }
            "webp" => {
                let h = webp::BitstreamFeatures::new(data).context("Ungültiger WebP-Bildkopf")?;
                if naming {
                    metadata = crate::webp_image::naming_metadata(data)?;
                }
                (
                    (h.width(), h.height()),
                    8,
                    if h.has_alpha() { "Rgba" } else { "Rgb" }.into(),
                )
            }
            "gif" => {
                let decoder = gif::DecodeOptions::new().read_info(data)?;
                if naming {
                    metadata = crate::gif_image::inspect(data)?.1;
                }
                (
                    (decoder.width().into(), decoder.height().into()),
                    8,
                    "Indexed".into(),
                )
            }
            "tif" | "tiff" => {
                let mut decoder = tiff::decoder::Decoder::new(Cursor::new(data))?;
                let color = decoder.colortype()?;
                if naming {
                    orientation = decoder.find_tag_unsigned(tiff::tags::Tag::Orientation)?;
                    ensure!(
                        orientation.is_none_or(|v| (1..=8).contains(&v)),
                        "Ungültige TIFF-Ausrichtung"
                    );
                    metadata.xmp = crate::tiff_image::read_xmp(&mut decoder)?;
                }
                (
                    decoder.dimensions()?,
                    color.bit_depth(),
                    format!("{color:?}"),
                )
            }
            "heic" | "heif" => {
                use heifer::heifer_isobmff::HeifFile;
                let h = heifer::read_info(data)?;
                let file = HeifFile::parse(data)?;
                let id = file.primary_id;
                let coded = file
                    .referenced_items(id, b"dimg")
                    .first()
                    .copied()
                    .unwrap_or(id);
                let mono = file
                    .hevc_config(coded)?
                    .is_some_and(|c| c.chroma_format == 0);
                let color = match (mono, h.has_alpha) {
                    (true, false) => "Grayscale",
                    (true, true) => "GrayscaleAlpha",
                    (false, false) => "Rgb",
                    (false, true) => "Rgba",
                };
                if naming {
                    let tags = heifer::item_metadata(&file, id)?;
                    metadata.exif = tags.exif;
                    metadata.xmp = tags.xmp;
                    if let Some(xml) = &mut metadata.xmp
                        && xml.last() == Some(&0)
                    {
                        xml.pop();
                    }
                }
                // heifer's dimensions already include the container transformations.
                orientation = Some(1);
                ((h.width, h.height), h.bit_depth, color.into())
            }
            "psd" => {
                let (width, height, alpha) = crate::psd_image::copy_info(data)?;
                (
                    (width, height),
                    8,
                    if alpha { "Rgba" } else { "Rgb" }.into(),
                )
            }
            "jxl" => {
                let h = crate::jxl_image::header(data)?;
                if naming {
                    metadata = crate::jxl_image::naming_metadata(data)?;
                }
                let color = match (h.num_color_channels, h.alpha_bits > 0) {
                    (1, false) => "Grayscale",
                    (1, true) => "GrayscaleAlpha",
                    (3, false) => "Rgb",
                    (3, true) => "Rgba",
                    _ => "JPEG XL",
                };
                // libjxl reports the display dimensions with its default orientation handling.
                orientation = Some(1);
                (
                    (h.xsize, h.ysize),
                    h.bits_per_sample.try_into()?,
                    color.into(),
                )
            }
            _ => bail!("Unbekanntes Quellformat der Originalkopie: {ext}"),
        };
        let tags = naming
            .then(|| photo::Tags::parse(metadata.exif, metadata.xmp))
            .transpose()?;
        let orientation = orientation.or_else(|| {
            let tags = tags.as_ref()?;
            tags.exif.as_ref().and_then(|e| e.orientation).or_else(|| {
                tags.xmp
                    .as_ref()
                    .and_then(crate::xmp::Source::common_orientation)
            })
        });
        Ok(Self {
            size,
            display_size: exif::oriented_size(size.0, size.1, orientation.unwrap_or(1)),
            depth,
            color,
            tags,
        })
    }
}

pub(super) fn dimensions(data: &[u8], format: &str, display: bool) -> Result<(u32, u32)> {
    let naming = display && !matches!(format, "heic" | "jxl");
    let info = ImageInfo::read(data, format, naming)?;
    Ok(if display {
        info.display_size
    } else {
        info.size
    })
}

pub(super) fn prepare(source: &Source, target: Target<'_>) -> Result<Plan> {
    ensure!(
        target.max_bytes.is_none() && target.min_quality.is_none(),
        "Originalkopie erlaubt kein Dateigrößenlimit"
    );
    let path = source
        .archive_member
        .as_deref()
        .map(Path::new)
        .unwrap_or(&source.path);
    let ext = extension(path);
    ensure!(
        ext == extension(target.path),
        "Originalkopie benötigt die Dateiendung der Quelle"
    );
    ensure!(
        target.copyright.is_none(),
        "Originalkopie erlaubt keine Metadatenbearbeitung"
    );
    let needs_tags = target.needs_photo()
        || target.needs_dimensions() && !matches!(ext.as_str(), "heic" | "heif" | "jxl");
    let info = ImageInfo::read(&source.bytes, &ext, needs_tags)?;
    let visible = info.display_size;
    let values = info
        .tags
        .as_ref()
        .map(|tags| target.photo_values(source, tags, XmpConflict::Error))
        .transpose()?
        .unwrap_or_default();
    let (destination, destination_exists) = target.resolve(source, visible, visible, &values)?;
    Ok(Plan {
        schema_version: 1,
        max_bytes: None,
        min_quality: None,
        skip_if_larger: target.skip_if_larger,
        operation: Operation::CopyOriginal,
        source: source.path.clone(),
        archive_member: source.archive_member.clone(),
        destination,
        preset: Preset::Fast,
        quality: None,
        source_sha256: source.sha256.clone(),
        input_bytes: source.bytes.len(),
        width: info.size.0,
        height: info.size.1,
        bit_depth: info.depth,
        color_type: info.color,
        destination_exists,
        resize: None,
        copyright: None,
    })
}
