use crate::access::Root;
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::io::{self, BufWriter, Seek, Write};
use std::path::Path;
use tempfile::NamedTempFile;

const DIRECTORY: &str = ".bildkompression-berichte";

#[derive(Clone, Debug, Serialize)]
pub(crate) struct ReportFile {
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
}

pub(crate) fn save(
    root: &Root,
    job_id: &str,
    report: &compression_core::JobReport,
) -> Result<ReportFile> {
    root.with_report_directory(DIRECTORY, |dir| write_report(dir, job_id, report))
        .context("Vollständigen MCP-Bericht in der Ausgabefreigabe speichern")
}

fn write_report(directory: &Path, job_id: &str, report: &impl Serialize) -> Result<ReportFile> {
    ensure!(
        job_id.starts_with("job-")
            && job_id.len() <= 100
            && job_id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-'),
        "Ungültige Auftragskennung"
    );
    let mut file = NamedTempFile::new_in(directory)?;
    {
        let mut writer = BufWriter::new(file.as_file_mut());
        serde_json::to_writer(&mut writer, report)?;
        writer.flush()?;
    }
    let input = file.as_file_mut();
    input.sync_all()?;
    input.rewind()?;
    let mut digest = Sha256::new();
    let bytes = io::copy(input, &mut digest)?;
    let sha256 = format!("{:x}", digest.finalize());
    let name = format!("{job_id}-{sha256}.json");
    // Drop the temporary file while the report directory handle still resolves its path.
    file.persist_noclobber(directory.join(&name))
        .map_err(io::Error::from)
        .context("Berichtdatei veröffentlichen")?;
    Ok(ReportFile {
        path: format!("{DIRECTORY}/{name}"),
        bytes,
        sha256,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::access::Access;
    use serde_json::json;
    use std::fs;

    #[test]
    fn publishes_exact_json_with_stable_relative_path_and_preserves_occupied_names() -> Result<()> {
        let output = tempfile::tempdir()?;
        let open = || Access::new(output.path().into(), output.path().into());
        let report = json!({"outputs": [], "status": "cancelled"});
        let stored = open()?
            .output
            .with_report_directory(DIRECTORY, |dir| write_report(dir, "job-test-1", &report))?;
        let path = open()?.output.file(Path::new(&stored.path))?;
        let raw = fs::read(&path)?;
        assert_eq!(raw, serde_json::to_vec(&report)?);
        assert_eq!(stored.bytes, raw.len() as u64);
        assert_eq!(stored.sha256, format!("{:x}", Sha256::digest(&raw)));
        assert!(stored.path.ends_with(&format!("-{}.json", stored.sha256)));

        fs::write(&path, "vorhanden")?;
        let error = open()?
            .output
            .with_report_directory(DIRECTORY, |dir| write_report(dir, "job-test-1", &report))
            .unwrap_err();
        assert_eq!(fs::read(&path)?, b"vorhanden");
        assert_eq!(fs::read_dir(path.parent().unwrap())?.count(), 1);
        assert_eq!(
            error.downcast_ref::<io::Error>().map(io::Error::kind),
            Some(io::ErrorKind::AlreadyExists)
        );
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn refuses_redirected_report_directory() -> Result<()> {
        let output = tempfile::tempdir()?;
        let elsewhere = tempfile::tempdir()?;
        let access = Access::new(output.path().into(), output.path().into())?;
        std::os::unix::fs::symlink(elsewhere.path(), output.path().join(DIRECTORY))?;
        assert!(
            access
                .output
                .with_report_directory(DIRECTORY, |dir| {
                    write_report(dir, "job-test-1", &json!({}))
                })
                .is_err()
        );
        assert!(fs::read_dir(elsewhere.path())?.next().is_none());
        Ok(())
    }
}
