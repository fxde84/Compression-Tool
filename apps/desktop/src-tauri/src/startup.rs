use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::ptr::null_mut;

use anyhow::{Context, Result};
use windows_sys::Win32::UI::{
    Shell::ShellExecuteW,
    WindowsAndMessaging::{
        IDYES, MB_DEFBUTTON2, MB_ICONERROR, MB_ICONWARNING, MB_OK, MB_YESNO, MESSAGEBOX_RESULT,
        MESSAGEBOX_STYLE, MessageBoxW, SW_SHOWNORMAL,
    },
};

const WEBVIEW2_DOWNLOAD: &str = "https://developer.microsoft.com/microsoft-edge/webview2/#download";

fn language_for_ui_id(id: u16) -> &'static str {
    // The low ten bits of a Windows LANGID are the primary language, independent of region.
    const LANG_GERMAN: u16 = 0x07;
    if id & 0x03ff == LANG_GERMAN {
        "de"
    } else {
        "en"
    }
}

pub(crate) fn system_language() -> &'static str {
    language_for_ui_id(unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() })
}

pub(crate) fn system_text(german: &'static str, english: &'static str) -> &'static str {
    if system_language() == "de" {
        german
    } else {
        english
    }
}

pub(crate) struct PortableData {
    pub(crate) profile: PathBuf,
    pub(crate) logs: PathBuf,
}

impl PortableData {
    fn prepare(app_dir: &Path) -> Result<Self> {
        let data = app_dir.join("Daten");
        let paths = Self {
            profile: data.join("WebView2"),
            logs: data.join("Logs"),
        };
        for dir in [&paths.profile, &paths.logs] {
            std::fs::create_dir_all(dir)
                .and_then(|()| tempfile::tempfile_in(dir).map(drop))
                .with_context(|| {
                    let reason = system_text(
                        "Der portable Datenordner ist nicht beschreibbar.",
                        "The portable data folder is not writable.",
                    );
                    format!("{reason}\n{}", dir.display())
                })?;
        }
        Ok(paths)
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

fn message(text: &str, style: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
    // All buffers stay alive until this synchronous native dialog returns.
    unsafe {
        MessageBoxW(
            null_mut(),
            wide(text).as_ptr(),
            wide("FX Compress & Convert").as_ptr(),
            style,
        )
    }
}

pub(crate) fn show_error(text: &str) {
    message(text, MB_OK | MB_ICONERROR);
}

fn missing_runtime() {
    let choice = message(
        system_text(
            "Zum Start benötigt FX Compress & Convert die Microsoft Edge WebView2 Runtime. \
             Windows konnte sie nicht finden oder verwenden.\n\n\
             Möchtest du die offizielle Microsoft-Downloadseite im Browser öffnen? \
             Starte die App nach der Installation der Evergreen Runtime erneut.",
            "FX Compress & Convert needs the Microsoft Edge WebView2 Runtime to start. \
             Windows could not find or use it.\n\n\
             Would you like to open the official Microsoft download page in your browser? \
             Restart the app after installing the Evergreen Runtime.",
        ),
        MB_YESNO | MB_DEFBUTTON2 | MB_ICONWARNING,
    );
    if choice == IDYES {
        // The URL is a fixed Microsoft HTTPS address. Only open it on explicit confirmation.
        let result = unsafe {
            ShellExecuteW(
                null_mut(),
                wide("open").as_ptr(),
                wide(WEBVIEW2_DOWNLOAD).as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        if result as isize <= 32 {
            let reason = system_text(
                "Die Downloadseite konnte nicht geöffnet werden.",
                "The download page could not be opened.",
            );
            show_error(&format!("{reason}\n\n{WEBVIEW2_DOWNLOAD}"));
        }
    }
}

pub(crate) fn run() -> ExitCode {
    if !matches!(tauri::webview_version(), Ok(version) if !version.is_empty() && version != "0.0.0.0")
    {
        missing_runtime();
        return ExitCode::FAILURE;
    }
    let data = compression_core::portable_app_dir()
        .with_context(|| {
            system_text(
                "Der portable Programmordner konnte nicht ermittelt werden.",
                "The portable application folder could not be located.",
            )
        })
        .and_then(|dir| dir.as_deref().map(PortableData::prepare).transpose());
    match data.and_then(|data| {
        crate::desktop::run(data).with_context(|| {
            system_text(
                "Das Programmfenster konnte nicht gestartet werden.",
                "The application window could not be started.",
            )
        })
    }) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            show_error(&format!("{error:#}"));
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_display_language_selects_german_for_all_german_regions() {
        for id in [0x0407, 0x0807, 0x0c07, 0x1007, 0x1407] {
            assert_eq!(language_for_ui_id(id), "de");
        }
        for id in [0x0409, 0x040c, 0x0411, 0x1400] {
            assert_eq!(language_for_ui_id(id), "en");
        }
    }

    #[test]
    fn portable_data_is_created_next_to_app_and_keeps_existing_files() {
        let root = tempfile::tempdir().unwrap();
        let data = PortableData::prepare(root.path()).unwrap();
        assert_eq!(data.profile, root.path().join("Daten/WebView2"));
        assert_eq!(data.logs, root.path().join("Daten/Logs"));
        let settings = data.profile.join("existing");
        std::fs::write(&settings, b"saved").unwrap();
        PortableData::prepare(root.path()).unwrap();
        assert_eq!(std::fs::read(settings).unwrap(), b"saved");
    }

    #[test]
    fn unusable_portable_directory_reports_the_path() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("Daten"), b"keep").unwrap();
        let error = PortableData::prepare(root.path())
            .err()
            .unwrap()
            .to_string();
        assert!(error.contains(system_text("nicht beschreibbar", "not writable")));
        assert!(error.contains(&root.path().display().to_string()));
    }
}
