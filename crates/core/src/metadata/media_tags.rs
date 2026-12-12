use super::{Edits, Field, Inspection};
use crate::media::{command, execute};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{fs, path::Path, sync::atomic::AtomicBool, time::UNIX_EPOCH};

pub(super) fn stamp(path: &Path) -> Result<String> {
    let info = fs::metadata(path)?;
    Ok(format!(
        "{}-{}",
        info.len(),
        info.modified()?.duration_since(UNIX_EPOCH)?.as_nanos()
    ))
}

const TECHNICAL: &[&str] = &[
    "encoder",
    "major_brand",
    "minor_version",
    "compatible_brands",
    "creation_time",
    "vendor_id",
    "handler_name",
    "duration",
    "language",
    "timecode",
    "bps",
    "number_of_frames",
    "number_of_bytes",
    "encoded_by",
    "encoding_tool",
    "date-eng",
];
fn tag_is_editable(name: &str) -> bool {
    !TECHNICAL.contains(&name)
        && !name.starts_with('_')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b' ' | b'-'))
}

fn tags(fields: &mut Vec<Field>, obj: &Value, group: &str, defaults: &[&str], can_edit: bool) {
    let start = fields.len();
    if let Some(tags) = obj["tags"].as_object() {
        for (key, value) in tags {
            let name = key.to_ascii_lowercase();
            let writable = can_edit && tag_is_editable(&name);
            fields.push(Field::new(
                group,
                &name,
                value.as_str().unwrap_or_default(),
                writable,
            ));
        }
    }
    for key in defaults {
        if !fields[start..].iter().any(|f| f.name == *key) {
            fields.push(Field::new(group, key, "", true));
        }
    }
}

pub(super) fn inspect(path: &Path, ext: &str, cancel: &AtomicBool) -> Result<Inspection> {
    let revision = stamp(path)?;
    let mut cmd = command("ffprobe")?;
    cmd.args([
        "-v",
        "error",
        "-protocol_whitelist",
        "file",
        "-show_format",
        "-show_streams",
        "-show_chapters",
        "-of",
        "json",
        "-i",
    ])
    .arg(path);
    let doc: Value = serde_json::from_slice(&execute(&mut cmd, cancel)?)?;
    ensure!(
        revision == stamp(path)?,
        "Die Quelle hat sich geändert. Bitte Metadaten neu laden."
    );
    let format = &doc["format"];
    let streams = doc["streams"]
        .as_array()
        .context("Keine Medienspuren gefunden.")?;
    let container = format["format_name"].as_str().unwrap_or_default();
    let expected = match ext {
        "m4a" | "mp4" => "mp4",
        "mkv" => "matroska",
        "opus" => "ogg",
        other => other,
    };
    ensure!(
        container.split(',').any(|item| item == expected),
        "Dateiformat und Endung stimmen nicht überein."
    );
    let mut fields = Vec::new();
    let ogg = matches!(ext, "ogg" | "opus");
    let defaults = &[
        "title",
        "artist",
        "album",
        "genre",
        "date",
        "track",
        "comment",
        "copyright",
    ][..];
    tags(
        &mut fields,
        format,
        "Format",
        if ogg { &[] } else { defaults },
        !ogg,
    );
    if matches!(ext, "mp4" | "m4a") {
        for field in &mut fields {
            field.editable &= field.name == "track" || mp4_text_key(&field.name).is_some();
        }
    }
    fields.push(Field::new("Info", "format", container, false));
    for (index, stream) in streams.iter().enumerate() {
        let group = format!("Stream {index}");
        tags(
            &mut fields,
            stream,
            &group,
            if ogg {
                defaults
            } else if ext == "mkv" {
                &["title"]
            } else {
                &[]
            },
            ogg || ext == "mkv",
        );
        for key in [
            "codec_type",
            "codec_name",
            "width",
            "height",
            "sample_rate",
            "channels",
            "channel_layout",
            "bit_rate",
        ] {
            if let Some(value) = stream.get(key) {
                fields.push(Field::new(
                    &format!("Info {index}"),
                    key,
                    value
                        .as_str()
                        .map(str::to_owned)
                        .unwrap_or_else(|| value.to_string()),
                    false,
                ));
            }
        }
    }
    if let Some(chapters) = doc["chapters"].as_array() {
        for (index, chapter) in chapters.iter().enumerate() {
            tags(
                &mut fields,
                chapter,
                &format!("Chapter {index}"),
                &[],
                false,
            );
        }
        fields.push(Field::new("Info", "chapters", chapters.len(), false));
    }
    Ok(Inspection { revision, fields })
}

pub(super) fn rewrite(
    path: &Path,
    ext: &str,
    changes: &Edits,
    temporary: &Path,
    cancel: &AtomicBool,
) -> Result<()> {
    if matches!(ext, "mp4" | "m4a") {
        return write_mp4(path, temporary, changes, cancel);
    }
    let mut cmd = command("ffmpeg")?;
    // Only the private temp file may be replaced. The final publish is no-clobber.
    cmd.args([
        "-nostdin",
        "-v",
        "error",
        "-y",
        "-protocol_whitelist",
        "file",
        "-i",
    ])
    .arg(path)
    .args([
        "-map",
        "0",
        "-c",
        "copy",
        "-map_metadata",
        "0",
        "-map_chapters",
        "0",
    ]);
    for (id, value) in changes {
        let (group, key) = id.split_once('/').context("Ungültiges Metadatenfeld.")?;
        if let Some(index) = group.strip_prefix("Stream ") {
            cmd.arg(format!("-metadata:s:{index}"));
        } else {
            cmd.arg("-metadata");
        }
        cmd.arg(format!("{key}={value}"));
    }
    cmd.arg(temporary);
    execute(&mut cmd, cancel)?;
    Ok(())
}

pub(super) fn verify_retained(before: &[Field], after: &[Field], changes: &Edits) -> Result<()> {
    for old in before {
        if changes.contains_key(&old.id)
            || old.value.is_empty()
            || matches!(
                old.name.as_str(),
                "bit_rate"
                    | "encoder"
                    | "duration"
                    | "major_brand"
                    | "minor_version"
                    | "compatible_brands"
            )
        {
            continue;
        }
        ensure!(
            after.iter().any(|f| f.id == old.id && f.value == old.value),
            "Feld „{}“ würde verloren gehen. Keine Kopie gespeichert.",
            old.id
        );
    }
    Ok(())
}

// A MOV remux can drop OBS per-track names. Keep the original tracks and edit
// only the metadata item list, including any artwork, in the private copy.
fn write_mp4(path: &Path, temporary: &Path, changes: &Edits, cancel: &AtomicBool) -> Result<()> {
    use mp4ameta::{ReadConfig, Tag, WriteConfig};
    use std::{
        fs::File,
        io::{Read, Write},
    };
    let mut source = File::open(path)?;
    let mut dest = File::create(temporary)?;
    let mut buf = vec![0; 256 * 1024];
    loop {
        crate::media::check_cancel(cancel)?;
        let n = source.read(&mut buf)?;
        if n == 0 {
            break;
        }
        dest.write_all(&buf[..n])?;
    }
    drop(dest);
    let mut tag = Tag::read_with_path(
        temporary,
        &ReadConfig {
            read_meta_items: true,
            read_image_data: true,
            ..ReadConfig::NONE
        },
    )?;
    for (id, value) in changes {
        let v = value.as_str();
        let key = id.strip_prefix("Format/").context("Ungültiges MP4-Feld.")?;
        if key == "track" {
            if v.is_empty() {
                tag.remove_track();
            } else {
                let (number, total) = v.split_once('/').unwrap_or((v, "0"));
                tag.set_track(
                    number.parse().context("Titelnummer fehlt.")?,
                    total.parse().context("Ungültige Titelanzahl.")?,
                );
            }
            continue;
        }
        let ident = mp4_text_key(key).context("Dieses MP4-Feld ist schreibgeschützt.")?;
        if key == "genre" {
            tag.remove_genres();
        }
        if v.is_empty() {
            tag.remove_data_of(&ident);
        } else {
            tag.set_data(ident, mp4ameta::Data::Utf8(value.clone()));
        }
    }
    tag.write_with_path(
        temporary,
        &WriteConfig {
            write_meta_items: true,
            ..WriteConfig::NONE
        },
    )?;
    Ok(())
}

fn mp4_text_key(name: &str) -> Option<mp4ameta::Fourcc> {
    use mp4ameta::ident;
    Some(match name {
        "title" => ident::TITLE,
        "artist" => ident::ARTIST,
        "album" => ident::ALBUM,
        "album_artist" => ident::ALBUM_ARTIST,
        "genre" => ident::CUSTOM_GENRE,
        "date" => ident::YEAR,
        "comment" => ident::COMMENT,
        "composer" => ident::COMPOSER,
        "lyrics" => ident::LYRICS,
        "description" => ident::DESCRIPTION,
        "copyright" => ident::COPYRIGHT,
        _ => return None,
    })
}
