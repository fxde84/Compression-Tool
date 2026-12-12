//! Edits apply only to a new, same-format copy of one source. No recipe state.
mod images;
mod media_tags;

use crate::{media, recipe::SourceReader};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

#[derive(Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Images,
    Video,
    Audio,
}

#[derive(Deserialize)]
pub struct Input {
    pub kind: Kind,
    pub source: PathBuf,
    pub archive_member: Option<String>,
}

impl Input {
    fn extension(&self) -> Result<String> {
        ensure!(
            self.source.is_absolute() && self.source.is_file(),
            "Bitte eine vorhandene Quelldatei auswählen."
        );
        let path = match &self.archive_member {
            Some(name) => {
                ensure!(
                    self.kind == Kind::Images && extension(&self.source)? == "zip",
                    "Ungültige ZIP-Quelle."
                );
                Path::new(name)
            }
            None => &self.source,
        };
        let ext = extension(path)?;
        ensure!(
            match self.kind {
                Kind::Images => crate::recipe::is_recipe_image(path),
                Kind::Video => matches!(ext.as_str(), "mp4" | "mkv"),
                Kind::Audio => matches!(
                    ext.as_str(),
                    "wav" | "flac" | "mp3" | "m4a" | "opus" | "ogg"
                ),
            },
            "Dateityp und Medienbereich passen nicht zusammen."
        );
        Ok(ext)
    }
}

fn extension(path: &Path) -> Result<String> {
    Ok(path
        .extension()
        .and_then(|s| s.to_str())
        .context("Dateiendung fehlt.")?
        .to_ascii_lowercase())
}

#[derive(Serialize, Debug)]
pub struct Field {
    id: String,
    group: String,
    name: String,
    value: String,
    editable: bool,
}
impl Field {
    fn new(group: &str, name: &str, value: impl ToString, editable: bool) -> Self {
        Self {
            id: format!("{group}/{name}"),
            group: group.into(),
            name: name.into(),
            value: value.to_string(),
            editable,
        }
    }
}
#[derive(Serialize)]
pub struct Inspection {
    revision: String,
    fields: Vec<Field>,
}

type Edits = BTreeMap<String, String>;

pub fn inspect(input: &Input, cancel: &AtomicBool) -> Result<Inspection> {
    let ext = input.extension()?;
    if input.kind == Kind::Images {
        let source =
            SourceReader::default().read(&input.source, input.archive_member.as_deref())?;
        return Ok(Inspection {
            revision: source.sha256,
            fields: images::fields(&source.bytes, &ext)?,
        });
    }
    media_tags::inspect(&input.source, &ext, cancel)
}

fn validate(fields: &[Field], changes: &Edits) -> Result<()> {
    ensure!(!changes.is_empty(), "Keine Änderungen.");
    for (id, value) in changes {
        let mut matches = fields.iter().filter(|f| f.id == *id);
        let f = matches.next().context("Unbekanntes Feld.")?;
        ensure!(
            matches.next().is_none() && f.editable,
            "Schreibgeschütztes oder mehrdeutiges Feld."
        );
        ensure!(
            value.len() <= 16_384 && !value.contains('\0'),
            "Text zu lang oder ungültig."
        );
    }
    Ok(())
}

fn verify(fields: &[Field], changes: &Edits) -> Result<()> {
    for (id, value) in changes {
        let actual = fields.iter().find(|f| f.id == *id).map_or("", |f| &f.value);
        ensure!(
            actual == value,
            "Das Format hat das Feld „{id}“ nicht wie gewünscht übernommen. Keine Kopie gespeichert."
        );
    }
    Ok(())
}

#[derive(Deserialize)]
pub struct Export {
    pub input: Input,
    pub revision: String,
    pub changes: Edits,
    pub destination: PathBuf,
}

pub fn export(job: Export, cancel: &AtomicBool) -> Result<()> {
    let Export {
        input,
        revision,
        changes,
        destination,
    } = job;
    let ext = input.extension()?;
    ensure!(
        destination.is_absolute() && extension(&destination)? == ext,
        "Bitte eine Zieldatei im ursprünglichen Format wählen."
    );
    ensure!(
        !media::destination_exists(&input.source, &destination)?,
        "Zieldatei bereits belegt."
    );
    let dir = destination.parent().context("Zielordner fehlt.")?;
    ensure!(dir.is_dir(), "Zielordner fehlt.");
    let mut tmp = tempfile::Builder::new()
        .suffix(&format!(".{ext}"))
        .tempfile_in(dir)?;
    let changed = "Die Quelle hat sich geändert. Bitte Metadaten neu laden.";
    if input.kind == Kind::Images {
        let source =
            SourceReader::default().read(&input.source, input.archive_member.as_deref())?;
        ensure!(source.sha256 == revision, "{changed}");
        validate(&images::fields(&source.bytes, &ext)?, &changes)?;
        let bytes = images::rewrite(source.bytes, &changes)?;
        verify(&images::fields(&bytes, &ext)?, &changes)?;
        tmp.write_all(&bytes)?;
    } else {
        let before = media_tags::inspect(&input.source, &ext, cancel)?;
        ensure!(before.revision == revision, "{changed}");
        validate(&before.fields, &changes)?;
        media_tags::rewrite(&input.source, &ext, &changes, tmp.path(), cancel)?;
        let after = media_tags::inspect(tmp.path(), &ext, cancel)?;
        verify(&after.fields, &changes)?;
        media_tags::verify_retained(&before.fields, &after.fields, &changes)?;
        ensure!(media_tags::stamp(&input.source)? == revision, "{changed}");
    }
    tmp.as_file().sync_all()?;
    media::check_cancel(cancel)?;
    tmp.persist_noclobber(destination).map_err(|e| e.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protected_unknown_and_ambiguous_fields_cannot_be_submitted() {
        let fields = [
            Field::new("Info", "codec_name", "aac", false),
            Field::new("Format", "title", "old", true),
            Field::new("PNG", "Comment", "one", true),
            Field::new("PNG", "Comment", "two", true),
        ];
        for key in ["Info/codec_name", "Format/unseen", "PNG/Comment"] {
            let edits = Edits::from([(key.to_owned(), "new".to_owned())]);
            assert!(validate(&fields, &edits).is_err());
        }
        let edits = Edits::from([("Format/title".to_owned(), "new".to_owned())]);
        assert!(validate(&fields, &edits).is_ok());
        assert!(verify(&fields, &edits).is_err());
    }

    #[test]
    fn export_rejects_mismatched_kind_format_and_occupied_paths() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let source = dir.path().join("source.jpg");
        let taken = dir.path().join("existing.jpg");
        std::fs::write(&source, b"source")?;
        std::fs::write(&taken, b"keep")?;
        let job = |kind, destination: PathBuf| Export {
            input: Input {
                kind,
                source: source.clone(),
                archive_member: None,
            },
            destination,
            revision: String::new(),
            changes: Edits::new(),
        };
        let cancel = AtomicBool::new(false);
        assert!(job(Kind::Audio, taken.clone()).input.extension().is_err());
        for path in [taken.clone(), source.clone(), dir.path().join("other.png")] {
            assert!(export(job(Kind::Images, path), &cancel).is_err());
        }
        assert_eq!(std::fs::read(taken)?, b"keep");
        assert_eq!(std::fs::read(source)?, b"source");
        assert_eq!(dir.path().read_dir()?.count(), 2);
        Ok(())
    }
}
