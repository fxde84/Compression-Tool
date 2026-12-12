use super::{Edits, Field};
use crate::{Metadata, copyright, exif::Exif, jpeg_image, png_image, webp_image, xmp};
use anyhow::{Context, Result, bail, ensure};
use std::ops::Range;

// The Windows XP fields store UTF-16LE even in a big-endian TIFF.
const TEXT: &[(u16, &str)] = &[
    (0x9c9b, "XPTitle"),
    (0x9c9d, "XPAuthor"),
    (0x9c9e, "XPKeywords"),
    (0x9c9c, "XPComment"),
    (0x9c9f, "XPSubject"),
    (0x010e, "ImageDescription"),
    (0x013b, "Artist"),
    (0x0131, "Software"),
    (0x010f, "Make"),
    (0x0110, "Model"),
];
fn packets(bytes: &[u8], ext: &str) -> Result<Metadata> {
    match ext {
        "jpg" | "jpeg" | "jpe" => Ok(jpeg_image::copyright_metadata(bytes)?.0),
        "png" => png_image::copyright_metadata(bytes),
        "webp" => webp_image::copyright_metadata(bytes),
        "jxl" => crate::jxl_image::naming_metadata(bytes),
        "tiff" | "tif" => Ok(Metadata {
            exif: Some(bytes.to_vec()),
            ..Default::default()
        }),
        _ => Ok(Metadata::default()),
    }
}

fn png_text(bytes: &[u8], fields: &mut Vec<Field>) -> Result<()> {
    let reader = png_image::read_info(bytes)?;
    let info = reader.info();
    let mut budget = xmp::MAX_BYTES;
    let mut insert = |name: &str, value: String| -> Result<()> {
        budget = budget
            .checked_sub(value.len())
            .context("Zu viele PNG-Textdaten.")?;
        if !matches!(name, "Copyright" | "XML:com.adobe.xmp") {
            fields.push(Field::new("PNG", name, value, true));
        }
        Ok(())
    };
    for entry in &info.uncompressed_latin1_text {
        insert(&entry.keyword, entry.text.clone())?;
    }
    for mut entry in info.compressed_latin1_text.iter().cloned() {
        entry.decompress_text_with_limit(xmp::MAX_BYTES)?;
        insert(&entry.keyword, entry.get_text()?)?;
    }
    for mut entry in info.utf8_text.iter().cloned() {
        entry.decompress_text_with_limit(xmp::MAX_BYTES)?;
        insert(&entry.keyword, entry.get_text()?)?;
    }
    for name in [
        "Title",
        "Author",
        "Description",
        "Comment",
        "Software",
        "Source",
        "Disclaimer",
        "Warning",
        "Creation Time",
    ] {
        let count = fields.iter().filter(|f| f.name == name).count();
        if count == 0 {
            fields.push(Field::new("PNG", name, "", true));
        }
    }
    let mut names = std::collections::BTreeMap::new();
    for field in fields.iter() {
        *names.entry(field.name.clone()).or_insert(0) += 1;
    }
    for field in fields.iter_mut() {
        field.editable &= names[&field.name] == 1 && field.name.is_ascii();
    }
    Ok(())
}

fn xmp_fields(packet: &[u8], group: &str, write: bool) -> Result<Vec<(Field, Range<usize>)>> {
    let text = std::str::from_utf8(packet)?;
    let doc = xmp::document(text)?;
    let mut result = Vec::new();
    let mut counts = std::collections::BTreeMap::new();
    let mut add = |name: &str, value: &str, range: Range<usize>| {
        let count = counts.entry(name.to_string()).or_insert(0);
        *count += 1;
        let editable = write
            && matches!(
                name,
                "title"
                    | "creator"
                    | "description"
                    | "subject"
                    | "Label"
                    | "Headline"
                    | "Credit"
                    | "Source"
                    | "City"
                    | "Country"
                    | "State"
                    | "Instructions"
                    | "CaptionWriter"
                    | "AuthorsPosition"
                    | "CreatorTool"
                    | "Location"
                    | "UsageTerms"
            );
        let label = if *count > 1 {
            format!("{name} [{count}]")
        } else {
            name.to_string()
        };
        result.push((Field::new(group, &label, value, editable), range));
    };
    for node in doc.descendants().filter(|n| n.is_element()) {
        for attr in node
            .attributes()
            .filter(|a| !matches!(a.name(), "about" | "lang" | "parseType"))
        {
            add(attr.name(), attr.value(), xmp::attribute_range(text, attr));
        }
        if node.children().any(|c| c.is_element()) || node.text().is_none() {
            continue;
        }
        let mut name = node.tag_name().name();
        if name == "li"
            && let Some(parent) = node.ancestors().nth(2)
        {
            name = parent.tag_name().name();
        }
        if let Ok((range, value)) = xmp::property_value(node, text) {
            add(name, value, range);
        }
    }
    Ok(result)
}

pub(super) fn fields(bytes: &[u8], ext: &str) -> Result<Vec<Field>> {
    let mut fields = Vec::new();
    let editable = matches!(ext, "jpg" | "jpeg" | "jpe" | "png" | "webp");
    let metadata = packets(bytes, ext)?;
    if ext == "png" {
        png_text(bytes, &mut fields)?;
    }
    if editable {
        let value = copyright::current(bytes)?;
        fields.push(Field::new(
            "Copyright",
            "Copyright",
            value.unwrap_or_default(),
            true,
        ));
    }
    let raw = metadata.exif.as_deref().unwrap_or(copyright::EMPTY_TIFF);
    if let Some(packet) = metadata.xmp {
        fields.extend(
            xmp_fields(&packet, "XMP", editable)?
                .into_iter()
                .map(|(f, _)| f),
        );
    }
    if let Ok(exif) = Exif::parse(raw) {
        if let Some(packet) = exif.embedded_xmp() {
            fields.extend(
                xmp_fields(packet, "XMP 700", false)?
                    .into_iter()
                    .map(|(f, _)| f),
            );
        }
        if editable {
            for &(tag, name) in TEXT {
                if let Ok(value) = exif.editable_text(tag)
                    && (value.is_some() || ext != "png")
                {
                    fields.push(Field::new("EXIF", name, value.unwrap_or_default(), true));
                }
            }
        }
    }
    let mut reader = exif::Reader::new();
    reader.continue_on_error(true);
    let parsed = if let Some(raw) = metadata.exif {
        reader.read_raw(raw)
    } else if !editable {
        reader.read_from_container(&mut std::io::Cursor::new(bytes))
    } else {
        return Ok(fields);
    };
    if let Ok(data) = parsed.or_else(|e| e.distill_partial_result(|_| {})) {
        for entry in data.fields().take(2048) {
            if editable
                && entry.ifd_num == exif::In::PRIMARY
                && (entry.tag == exif::Tag::Copyright
                    || TEXT.iter().any(|&(tag, name)| {
                        tag == entry.tag.number()
                            && fields.iter().any(|f| f.group == "EXIF" && f.name == name)
                    }))
            {
                continue;
            }
            let value = match &entry.value {
                exif::Value::Undefined(b, _) | exif::Value::Byte(b) if b.len() > 128 => {
                    format!("{} Bytes", b.len())
                }
                _ => entry
                    .display_value()
                    .with_unit(&data)
                    .to_string()
                    .chars()
                    .take(4096)
                    .collect(),
            };
            fields.push(Field::new(
                &format!("IFD {}", entry.ifd_num.0),
                &entry.tag.to_string(),
                value,
                false,
            ));
        }
    }
    Ok(fields)
}

pub(super) fn rewrite(mut bytes: Vec<u8>, changes: &Edits) -> Result<Vec<u8>> {
    if let Some(value) = changes.get("Copyright/Copyright") {
        let edit = copyright::CopyrightEdit {
            value: value.clone(),
            mode: copyright::CopyrightMode::Replace,
        };
        bytes = copyright::apply(&bytes, &copyright::inspect(&bytes, &edit)?)?;
    }
    let png = changes
        .iter()
        .filter_map(|(id, v)| id.strip_prefix("PNG/").map(|key| (key, v.as_str())))
        .collect::<std::collections::BTreeMap<_, _>>();
    if !png.is_empty() {
        bytes = png_image::edit_text(&bytes, png)?;
    }
    let mut entries = Vec::new();
    for &(tag, key) in TEXT {
        if let Some(text) = changes.get(&format!("EXIF/{key}")) {
            let xp = tag >= 0x9c9b;
            let data = if text.is_empty() {
                vec![]
            } else if xp {
                text.encode_utf16()
                    .chain([0])
                    .flat_map(u16::to_le_bytes)
                    .collect()
            } else {
                ensure!(
                    text.is_ascii(),
                    "EXIF-Feld „{key}“ benötigt ASCII. Für Unicode bitte ein XP-Feld verwenden."
                );
                text.bytes().chain([0]).collect()
            };
            entries.push((tag, if xp { 1 } else { 2 }, data));
        }
    }
    let edit_xmp = changes.keys().any(|id| id.starts_with("XMP/"));
    if entries.is_empty() && !edit_xmp {
        return Ok(bytes);
    }
    let ext = if bytes.starts_with(&[0xff, 0xd8]) {
        "jpeg"
    } else if bytes.starts_with(b"\x89PNG") {
        "png"
    } else {
        "webp"
    };
    let metadata = packets(&bytes, ext)?;
    let raw = metadata.exif.as_deref().unwrap_or(copyright::EMPTY_TIFF);
    let exif = if entries.is_empty() {
        raw.to_vec()
    } else {
        Exif::parse(raw)?.with_entries(&entries, None)?
    };
    let packet = if edit_xmp {
        let mut packet = String::from_utf8(metadata.xmp.context("XMP-Paket fehlt.")?)?;
        let mut edits = xmp_fields(packet.as_bytes(), "XMP", true)?;
        edits.sort_by_key(|(_, range)| range.start);
        for (field, range) in edits.into_iter().rev() {
            if let Some(value) = changes.get(&field.id) {
                let escaped = xmp::escaped(value)
                    .replace('\'', "&apos;")
                    .replace('>', "&gt;");
                packet.replace_range(range, &escaped);
            }
        }
        Some(packet.into_bytes())
    } else {
        None
    };
    match ext {
        "jpeg" => {
            jpeg_image::with_copyright_metadata(&bytes, &exif, packet.as_deref(), None, false)
        }
        "png" => png_image::with_copyright_metadata(&bytes, &exif, packet.as_deref(), None),
        "webp" => webp_image::with_copyright_metadata(&bytes, &exif, packet.as_deref()),
        _ => bail!("Bildformat wird nicht unterstützt."),
    }
}
