use anyhow::{Context, Result, bail, ensure};
use std::io::{self, Read};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

#[derive(Debug)]
pub(super) struct Cancelled;

impl std::fmt::Display for Cancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Videoexport abgebrochen")
    }
}

impl std::error::Error for Cancelled {}

pub(super) fn check_cancel(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        return Err(Cancelled.into());
    }
    Ok(())
}

pub(super) fn command(name: &str) -> Result<Command> {
    let filename = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let search = std::env::var_os("PATH").unwrap_or_default();
    let executable = std::env::split_paths(&search)
        .filter(|entry| entry.is_absolute())
        .map(|entry| entry.join(&filename))
        .find(|path| path.is_file())
        .with_context(|| {
            format!("{filename} fehlt. FFmpeg und FFprobe im Suchpfad bereitstellen.")
        })?;
    let mut command = Command::new(executable);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW for desktop exports.
    }
    command.stdin(Stdio::null());
    Ok(command)
}

// Keep draining both pipes after the limit, so a verbose subprocess cannot
// block on a full pipe or cause an unbounded allocation.
fn capture(mut reader: impl Read, limit: usize) -> io::Result<(Vec<u8>, bool)> {
    let mut bytes = Vec::new();
    let mut truncated = false;
    let mut buffer = [0; 8192];
    loop {
        let count = reader.read(&mut buffer)?;
        if count == 0 {
            return Ok((bytes, truncated));
        }
        let keep = count.min(limit - bytes.len());
        bytes.extend_from_slice(&buffer[..keep]);
        truncated |= keep < count;
    }
}

pub(super) fn execute(command: &mut Command, cancel: &AtomicBool) -> Result<Vec<u8>> {
    check_cancel(cancel)?;
    let program = PathBuf::from(command.get_program());
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("{} starten", program.display()))?;
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    std::thread::scope(|scope| {
        let out = scope.spawn(|| capture(stdout, 512 * 1024));
        let err = scope.spawn(|| capture(stderr, 8 * 1024));
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if !cancel.load(Ordering::Relaxed) => {
                    std::thread::sleep(Duration::from_millis(40));
                }
                result => {
                    let _ = child.kill();
                    let _ = child.wait();
                    result?;
                    return Err(Cancelled.into());
                }
            }
        };
        let (output, truncated) = out
            .join()
            .map_err(|_| anyhow::anyhow!("Prozessausgabe lesen"))??;
        let (errors, _) = err
            .join()
            .map_err(|_| anyhow::anyhow!("Prozessfehler lesen"))??;
        if !status.success() {
            bail!(
                "{} meldet {status}: {}",
                program.display(),
                String::from_utf8_lossy(&errors).trim()
            );
        }
        ensure!(
            !truncated,
            "Die Mediendaten überschreiten die unterstützte Menge an Spurinformationen"
        );
        Ok(output)
    })
}
