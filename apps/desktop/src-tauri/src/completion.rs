use crate::diagnostics::Log;
use anyhow::{Context, Result, ensure};
use compression_core::{JobReport, OutputReport};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::os::windows::{
    ffi::{OsStrExt, OsStringExt},
    process::CommandExt,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Manager};
use windows_sys::Win32::{
    Media::Audio::{PlaySoundW, SND_MEMORY, SND_NODEFAULT, SND_SYNC},
    System::SystemInformation::GetSystemDirectoryW,
    UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
};

#[derive(Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Actions {
    sound: bool,
    open_folder: bool,
    clear_list: bool,
    end: End,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum End {
    #[default]
    None,
    Quit,
    Shutdown,
}

#[derive(Default, Serialize)]
pub(crate) struct Completion {
    eligible: bool,
    clear_list: bool,
    report_path: Option<PathBuf>,
    error: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
enum Effect<'a> {
    Sound,
    OpenFolder(&'a Path),
    ClearList,
    Quit,
    Shutdown,
}

pub(crate) fn finish(
    app: &AppHandle,
    id: u64,
    actions: Actions,
    root: Option<&Path>,
    expected: usize,
    manifest_ready: bool,
    report: &JobReport,
    cancel: &AtomicBool,
) -> Completion {
    let log = app.state::<Log>();
    let result = finish_with(
        actions,
        root,
        manifest_ready && fully_exported(report, expected),
        cancel,
        || {
            let path = log
                .save_report(id, report)
                .context("Abschlussbericht speichern")?;
            log.record(app, Some(id), "report.saved", "info", json!({"path":path}));
            Ok(path)
        },
        |effect| {
            let (event, detail) = match effect {
                Effect::Sound => {
                    play_chime()?;
                    ("completion.sound", json!({}))
                }
                Effect::OpenFolder(path) => {
                    open_folder(path)?;
                    ("completion.open_folder", json!({"path":path}))
                }
                Effect::ClearList => ("completion.clear_list", json!({})),
                Effect::Quit => {
                    // Closing discards the in-memory list together with the window.
                    log.record(
                        app,
                        Some(id),
                        "completion.quit",
                        "info",
                        json!({"clear_list":actions.clear_list}),
                    );
                    app.exit(0);
                    return Ok(());
                }
                Effect::Shutdown => {
                    request_shutdown()?;
                    ("completion.shutdown", json!({}))
                }
            };
            log.record(app, Some(id), event, "info", detail);
            Ok(())
        },
    );
    if let Some(error) = &result.error {
        log.record(
            app,
            Some(id),
            "completion.failed",
            "error",
            json!({"message":error}),
        );
    }
    result
}

fn fully_exported(report: &JobReport, expected: usize) -> bool {
    report.status == "completed"
        && expected > 0
        && report.outputs.len() == expected
        && report.outputs.iter().all(|row| {
            matches!(row, OutputReport::Success(r)
            if r.verified && r.output_bytes.is_some() && r.status != "skipped")
        })
        && report
            .original_actions
            .iter()
            .all(|r| r.status == "applied")
}

fn finish_with(
    actions: Actions,
    root: Option<&Path>,
    complete: bool,
    cancel: &AtomicBool,
    save: impl FnOnce() -> Result<PathBuf>,
    mut perform: impl FnMut(Effect<'_>) -> Result<()>,
) -> Completion {
    let mut outcome = Completion {
        eligible: complete && !cancel.load(Ordering::Acquire),
        ..Default::default()
    };
    if actions == Actions::default() {
        return outcome;
    }
    let result = (|| -> Result<()> {
        outcome.report_path = Some(save()?);
        if !outcome.eligible {
            return Ok(());
        }
        let mut steps = Vec::new();
        if actions.sound {
            steps.push(Effect::Sound);
        }
        if actions.open_folder {
            steps.push(Effect::OpenFolder(
                root.context("Die Zielbasis des Exports fehlt")?,
            ));
        }
        match actions.end {
            End::Quit => steps.push(Effect::Quit),
            End::Shutdown => steps.push(Effect::Shutdown),
            End::None => (),
        }
        for step in steps {
            if cancel.load(Ordering::Acquire) {
                outcome.eligible = false;
                return Ok(());
            }
            perform(step)?;
        }
        outcome.eligible = !cancel.load(Ordering::Acquire);
        if outcome.eligible && actions.clear_list {
            if actions.end != End::Quit {
                perform(Effect::ClearList)?;
            }
            outcome.clear_list = true;
        }
        Ok(())
    })();
    if let Err(error) = result {
        outcome.eligible = false;
        outcome.error = Some(format!("{error:#}"));
    }
    outcome
}

fn play_chime() -> Result<()> {
    const RATE: u32 = 22050;
    const SAMPLES: usize = 11025;
    let size = (2 * SAMPLES) as u32;
    let mut wave = Vec::with_capacity(44 + size as usize);
    wave.extend_from_slice(b"RIFF");
    wave.extend_from_slice(&(36 + size).to_le_bytes());
    wave.extend_from_slice(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    wave.extend_from_slice(&RATE.to_le_bytes());
    wave.extend_from_slice(&(RATE * 2).to_le_bytes());
    wave.extend_from_slice(b"\x02\0\x10\0data");
    wave.extend_from_slice(&size.to_le_bytes());
    for i in 0..SAMPLES {
        let t = i as f64 / RATE as f64;
        let gain = (t / 0.035).min(1.0) * (1.0 - i as f64 / (SAMPLES - 1) as f64).powi(2);
        let phase = std::f64::consts::TAU * 523.25 * t;
        let sample = (4500.0 * gain * (phase.sin() + 0.32 * (1.5 * phase).sin())) as i16;
        wave.extend_from_slice(&sample.to_le_bytes());
    }
    // SND_MEMORY expects RIFF bytes. Synchronous playback keeps this buffer alive until the fade ends.
    let played = unsafe {
        PlaySoundW(
            wave.as_ptr().cast(),
            std::ptr::null_mut(),
            SND_MEMORY | SND_SYNC | SND_NODEFAULT,
        )
    };
    ensure!(
        played != 0,
        "Windows konnte den Abschlusston nicht abspielen"
    );
    Ok(())
}

fn open_folder(path: &Path) -> Result<()> {
    ensure!(
        path.is_absolute() && path.is_dir(),
        "Der Ausgabeordner ist nicht verfügbar: {}",
        path.display()
    );
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let opened = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            windows_sys::core::w!("explore"),
            wide.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    } as isize;
    ensure!(
        opened > 32,
        "Explorer konnte den Ausgabeordner nicht öffnen (Windows-Code {opened})"
    );
    Ok(())
}

fn shutdown_command() -> Result<std::process::Command> {
    let mut system = vec![0u16; 32768];
    let len = unsafe { GetSystemDirectoryW(system.as_mut_ptr(), system.len() as u32) } as usize;
    ensure!(
        len > 0 && len < system.len(),
        "Windows-Systemverzeichnis nicht verfügbar"
    );
    let program = PathBuf::from(std::ffi::OsString::from_wide(&system[..len])).join("shutdown.exe");
    // /t 0 avoids implicit force-close associated with a positive timeout. No /f.
    let mut command = std::process::Command::new(program);
    command.args(["/s", "/t", "0"]).creation_flags(0x08000000); // CREATE_NO_WINDOW
    Ok(command)
}

fn request_shutdown() -> Result<()> {
    let status = shutdown_command()?
        .status()
        .context("Reguläres Herunterfahren bei Windows anfordern")?;
    ensure!(
        status.success(),
        "Windows hat die Anforderung zum Herunterfahren abgelehnt ({status})"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use compression_core::{plan_job, run_job};
    use std::fs;

    #[test]
    fn shutdown_command_addresses_local_windows_without_forcing_apps() -> Result<()> {
        let command = shutdown_command()?;
        let system_root = std::env::var_os("SystemRoot").context("SystemRoot fehlt")?;
        let expected = PathBuf::from(system_root)
            .join("System32")
            .join("shutdown.exe");
        assert_eq!(
            fs::canonicalize(command.get_program())?,
            expected.canonicalize()?
        );
        assert_eq!(command.get_args().collect::<Vec<_>>(), ["/s", "/t", "0"]);
        Ok(())
    }

    fn all_actions(end: End) -> Actions {
        Actions {
            sound: true,
            open_folder: true,
            clear_list: true,
            end,
        }
    }

    fn real_export(folder: &Path) -> Result<JobReport> {
        let job =
            serde_json::from_value(json!({"schema_version":1,"inputs":[{"source":"foto.png",
            "outputs":[{"destination":"web/a.png"},{"destination":"druck/a.png"}]}]}))?;
        run_job(plan_job(job, folder)?)
    }

    #[test]
    fn report_persisted_before_effects_and_never_overwritten() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let folder = temp.path();
        fs::write(
            folder.join("foto.png"),
            include_bytes!("../../../../tests/fixtures/avif-astronaut.png"),
        )?;
        let report = real_export(folder)?;
        let log = Log::start(Ok(folder.join("logs")));
        assert!(fully_exported(&report, 2));
        assert!(!fully_exported(&report, 3));
        for (i, end) in [End::Shutdown, End::Quit].into_iter().enumerate() {
            let id = (i + 1) as u64;
            let expected = serde_json::to_value(&report)?;
            let mut effects = Vec::new();
            let saved = std::cell::OnceCell::new();
            let result = finish_with(
                all_actions(end),
                Some(folder),
                true,
                &AtomicBool::new(false),
                || {
                    let path = log.save_report(id, &report)?;
                    saved.set(path.clone()).unwrap();
                    Ok(path)
                },
                |step| {
                    let value: serde_json::Value =
                        serde_json::from_reader(fs::File::open(saved.get().unwrap())?)?;
                    assert_eq!(value, expected);
                    if let Effect::OpenFolder(opened) = &step {
                        assert_eq!(*opened, folder);
                    }
                    effects.push(format!("{step:?}"));
                    Ok(())
                },
            );
            assert!(result.eligible && result.clear_list && result.error.is_none());
            assert_eq!(result.report_path.as_ref(), saved.get());
            let mut expected_effects = vec!["Sound".to_owned(), format!("OpenFolder({folder:?})")];
            match end {
                End::Shutdown => {
                    expected_effects.extend(["Shutdown".to_owned(), "ClearList".to_owned()])
                }
                End::Quit => expected_effects.push("Quit".to_owned()),
                End::None => unreachable!(),
            }
            assert_eq!(effects, expected_effects);
            assert!(log.save_report(id, &report).is_err());
        }
        let mut skipped = real_export(folder)?;
        assert_eq!(skipped.status, "completed");
        assert!(!fully_exported(&skipped, 2));
        for status in ["partial", "cancelled", "error"] {
            skipped.status = status;
            assert!(!fully_exported(&skipped, 2));
        }
        Ok(())
    }

    #[test]
    fn empty_selection_incomplete_or_failed_report_never_dispatch() {
        let token = AtomicBool::new(false);
        let default = finish_with(
            Actions::default(),
            None,
            true,
            &token,
            || panic!("default saved"),
            |_| panic!("default dispatched"),
        );
        assert!(default.report_path.is_none() && default.error.is_none());
        let action = all_actions(End::Shutdown);
        let missing = finish_with(
            action,
            None,
            true,
            &token,
            || anyhow::bail!("disk full"),
            |_| panic!("unsaved report dispatched"),
        );
        assert!(!missing.eligible && !missing.clear_list && missing.error.is_some());
        for (complete, cancelled) in [(false, false), (true, true)] {
            let skipped = finish_with(
                action,
                None,
                complete,
                &AtomicBool::new(cancelled),
                || Ok(PathBuf::from("saved.json")),
                |_| panic!("incomplete report dispatched"),
            );
            assert!(skipped.report_path.is_some() && !skipped.eligible && !skipped.clear_list);
        }
    }

    #[test]
    fn cancellation_during_playback_and_audio_errors_keep_session_open() {
        for fail_audio in [false, true] {
            let cancel = AtomicBool::new(false);
            let actions = all_actions(End::Shutdown);
            let mut calls = 0;
            let result = finish_with(
                actions,
                Some(Path::new("output")),
                true,
                &cancel,
                || Ok(PathBuf::from("saved.json")),
                |step| {
                    assert_eq!(step, Effect::Sound);
                    calls += 1;
                    if fail_audio {
                        anyhow::bail!("kein Audiogerät")
                    }
                    cancel.store(true, Ordering::Release);
                    Ok(())
                },
            );
            assert_eq!(calls, 1);
            assert_eq!(result.error.is_some(), fail_audio);
            assert!(!result.clear_list && !result.eligible);
        }
    }

    #[test]
    fn failed_shutdown_keeps_the_input_list() {
        let actions = Actions {
            clear_list: true,
            end: End::Shutdown,
            ..Default::default()
        };
        let result = finish_with(
            actions,
            None,
            true,
            &AtomicBool::new(false),
            || Ok(PathBuf::from("saved.json")),
            |step| {
                assert_eq!(step, Effect::Shutdown);
                anyhow::bail!("Anforderung abgelehnt")
            },
        );
        assert!(result.error.is_some() && !result.clear_list);
    }
}
