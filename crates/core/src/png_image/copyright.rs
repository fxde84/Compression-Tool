use super::{MAX_BYTES, SIGNATURE, XMP_KEY, take_chunk, xmp_bytes};
use crate::Metadata;
use anyhow::{Context, Result, ensure};
use png::text_metadata::{EncodableTextChunk, ITXtChunk};
use std::io::Cursor;

pub(crate) fn read_info(bytes: &[u8]) -> Result<png::Reader<Cursor<&[u8]>>> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_limits(png::Limits { bytes: MAX_BYTES });
    decoder.ignore_checksums(false);
    let mut reader = decoder.read_info()?;
    reader.finish()?;
    Ok(reader)
}

pub(crate) fn copyright_metadata(bytes: &[u8]) -> Result<Metadata> {
    let mut chunks = bytes
        .strip_prefix(SIGNATURE)
        .context("PNG-Signatur fehlt")?;
    let mut metadata = Metadata::default();
    let mut has_xmp = false;
    while !chunks.is_empty() {
        let chunk = take_chunk(&mut chunks)?;
        let body = &chunk[8..chunk.len() - 4];
        match &chunk[4..8] {
            b"eXIf" => metadata.read_exif(body)?,
            b"iTXt" if body.starts_with(b"XML:com.adobe.xmp\0") => {
                ensure!(!has_xmp, "Mehrere PNG-XMP-Blöcke");
                has_xmp = true;
            }
            b"acTL" | b"fcTL" | b"fdAT" => {
                anyhow::bail!("Copyright-Bearbeitung unterstützt nur statische PNGs")
            }
            _ => {}
        }
    }
    if has_xmp {
        metadata.xmp = xmp_bytes(read_info(bytes)?.info())?;
    }
    Ok(metadata)
}

pub(crate) fn text_copyright(bytes: &[u8]) -> Result<Option<String>> {
    let mut chunks = bytes
        .strip_prefix(SIGNATURE)
        .context("PNG-Signatur fehlt")?;
    while !chunks.is_empty() {
        let chunk = take_chunk(&mut chunks)?;
        if matches!(&chunk[4..8], b"tEXt" | b"zTXt" | b"iTXt")
            && chunk[8..].starts_with(b"Copyright\0")
        {
            let reader = read_info(bytes)?;
            let info = reader.info();
            let mut found = None;
            let mut record = |text: String| -> Result<()> {
                if !text.trim().is_empty() {
                    ensure!(
                        found.as_ref().is_none_or(|old| old == &text),
                        "Widersprüchliche Copyright-Textfelder im PNG"
                    );
                    found = Some(text);
                }
                Ok(())
            };
            for entry in info
                .uncompressed_latin1_text
                .iter()
                .filter(|v| v.keyword == "Copyright")
            {
                record(entry.text.clone())?;
            }
            for mut entry in info
                .compressed_latin1_text
                .iter()
                .filter(|v| v.keyword == "Copyright")
                .cloned()
            {
                entry.decompress_text_with_limit(crate::xmp::MAX_BYTES)?;
                record(entry.get_text()?)?;
            }
            for mut entry in info
                .utf8_text
                .iter()
                .filter(|v| v.keyword == "Copyright")
                .cloned()
            {
                entry.decompress_text_with_limit(crate::xmp::MAX_BYTES)?;
                record(entry.get_text()?)?;
            }
            return Ok(found);
        }
    }
    Ok(None)
}

fn write_text(out: &mut Vec<u8>, chunk: &[u8], key: &str, value: &str) -> Result<()> {
    let mut text = ITXtChunk::new(key, value);
    if &chunk[4..8] == b"iTXt" {
        let body = &chunk[8..chunk.len() - 4];
        // After the keyword, NUL, compression flag and method come language and translated keyword.
        let mut fields = body
            .get(key.len() + 3..)
            .context("Ungültiges PNG-iTXt-Feld")?
            .splitn(3, |&b| b == 0);
        text.language_tag =
            std::str::from_utf8(fields.next().context("PNG-Sprachangabe fehlt")?)?.into();
        text.translated_keyword =
            std::str::from_utf8(fields.next().context("PNG-Schlüsselwort fehlt")?)?.into();
        ensure!(fields.next().is_some(), "Ungültiges PNG-iTXt-Feld");
    }
    text.encode(out)?;
    Ok(())
}

pub(crate) fn with_copyright_metadata(
    bytes: &[u8],
    exif: &[u8],
    updated_xmp: Option<&[u8]>,
    notice: Option<&str>,
) -> Result<Vec<u8>> {
    let mut chunks = bytes
        .strip_prefix(SIGNATURE)
        .context("PNG-Signatur fehlt")?;
    let mut out = SIGNATURE.to_vec();
    let mut wrote_exif = false;
    while !chunks.is_empty() {
        let chunk = take_chunk(&mut chunks)?;
        let kind = &chunk[4..8];
        if !wrote_exif && matches!(kind, b"eXIf" | b"IDAT") {
            super::write_chunk(&mut out, b"eXIf", exif)?;
            wrote_exif = true;
        }
        let body = &chunk[8..chunk.len() - 4];
        match kind {
            b"eXIf" => {}
            b"tEXt" | b"zTXt" | b"iTXt" if body.starts_with(b"Copyright\0") && notice.is_some() => {
                write_text(&mut out, chunk, "Copyright", notice.unwrap())?
            }
            b"iTXt" if body.starts_with(b"XML:com.adobe.xmp\0") => {
                if let Some(packet) = updated_xmp {
                    write_text(&mut out, chunk, XMP_KEY, std::str::from_utf8(packet)?)?;
                } else {
                    out.extend_from_slice(chunk);
                }
            }
            _ => out.extend_from_slice(chunk),
        }
    }
    ensure!(wrote_exif, "PNG-Bilddaten fehlen");
    Ok(out)
}

/// Preserve language tags and all non-target chunks, including the original IDAT.
pub(crate) fn edit_text(
    bytes: &[u8],
    mut edits: std::collections::BTreeMap<&str, &str>,
) -> Result<Vec<u8>> {
    let mut chunks = bytes
        .strip_prefix(SIGNATURE)
        .context("PNG-Signatur fehlt")?;
    let mut out = SIGNATURE.to_vec();
    while !chunks.is_empty() {
        let chunk = take_chunk(&mut chunks)?;
        match &chunk[4..8] {
            b"tEXt" | b"zTXt" | b"iTXt" => {
                let key: String = chunk[8..chunk.len() - 4]
                    .iter()
                    .take_while(|&&c| c != 0)
                    .copied()
                    .map(char::from)
                    .collect();
                if let Some(value) = edits.remove(key.as_str()) {
                    if !value.is_empty() {
                        write_text(&mut out, chunk, &key, value)?;
                    }
                    continue;
                }
            }
            b"IEND" => {
                for (key, value) in &edits {
                    if !value.is_empty() {
                        ITXtChunk::new(*key, *value).encode(&mut out)?;
                    }
                }
            }
            _ => {}
        }
        out.extend_from_slice(chunk);
    }
    Ok(out)
}
