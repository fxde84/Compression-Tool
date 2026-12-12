use anyhow::{Context, Result};
use compression_core::JobReport;
use serde_json::{Value, json};
use std::fs::{File, OpenOptions, create_dir_all};
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

struct Writer {
    file: Option<File>,
    path: Option<PathBuf>,
    error: Option<String>,
}

pub struct Log {
    writer: Mutex<Writer>,
}

impl Log {
    pub fn start(directory: anyhow::Result<PathBuf>) -> Self {
        let opened = directory.and_then(|folder| {
            create_dir_all(&folder)?;
            let stamp = OffsetDateTime::now_utc().unix_timestamp_nanos();
            let path = folder.join(format!("desktop-{stamp}-{}.jsonl", std::process::id()));
            let file = OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&path)?;
            Ok((file, path))
        });
        let writer = match opened {
            Ok((file, path)) => Writer {
                file: Some(file),
                path: Some(path),
                error: None,
            },
            Err(error) => Writer {
                file: None,
                path: None,
                error: Some(error.to_string()),
            },
        };
        Self {
            writer: Mutex::new(writer),
        }
    }

    pub fn status(&self) -> Value {
        let writer = self.writer.lock().unwrap();
        json!({"path":writer.path, "error":writer.error, "version":compression_core::VERSION})
    }

    pub fn save_report(&self, id: u64, report: &JobReport) -> Result<PathBuf> {
        let session = self
            .writer
            .lock()
            .unwrap()
            .path
            .clone()
            .context("Berichtsordner ist nicht verfügbar")?;
        let folder = session
            .parent()
            .context("Protokollordner fehlt")?
            .join("reports");
        create_dir_all(&folder)
            .with_context(|| format!("Berichtsordner anlegen: {}", folder.display()))?;
        let name = session
            .file_stem()
            .and_then(|s| s.to_str())
            .context("Sitzungsname fehlt")?;
        let path = folder.join(format!("{name}-auftrag-{id}.json"));
        let mut file = tempfile::NamedTempFile::new_in(&folder)?;
        {
            let mut writer = io::BufWriter::new(file.as_file_mut());
            serde_json::to_writer_pretty(&mut writer, report)?;
            writer.write_all(b"\n")?;
            writer.flush()?;
        }
        file.as_file().sync_all()?;
        file.persist_noclobber(&path)
            .with_context(|| format!("Abschlussbericht speichern: {}", path.display()))?;
        Ok(path)
    }

    pub fn record(
        &self,
        app: &AppHandle,
        job: Option<u64>,
        event: &str,
        level: &str,
        detail: Value,
    ) {
        let mut writer = self.writer.lock().unwrap();
        let Some(file) = writer.file.as_mut() else {
            return;
        };
        let timestamp = OffsetDateTime::now_utc()
            .format(&Rfc3339)
            .expect("UTC-Zeitstempel");
        let mut line =
            json!({"time":timestamp,"level":level,"event":event,"job":job,"detail":detail})
                .to_string();
        line.push('\n');
        // A complete, independently readable JSON record after every event.
        if let Err(error) = file.write_all(line.as_bytes()).and_then(|_| file.flush()) {
            writer.file = None;
            writer.error = Some(error.to_string());
            drop(writer);
            let _ = app.emit("diagnostics-error", self.status());
        }
    }

    pub fn open_folder(&self) -> io::Result<()> {
        let writer = self.writer.lock().unwrap();
        let folder = writer
            .path
            .as_deref()
            .and_then(|path| path.parent())
            .ok_or_else(|| io::Error::other("Protokollordner ist nicht verfügbar."))?;
        std::process::Command::new("explorer.exe")
            .arg(folder)
            .spawn()?;
        Ok(())
    }
}
