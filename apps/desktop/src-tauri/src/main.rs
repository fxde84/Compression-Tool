#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(not(windows))]
compile_error!("Dieses Desktop-Ziel erfordert Windows.");

#[cfg(windows)]
mod clipboard;
#[cfg(windows)]
mod completion;
#[cfg(windows)]
mod desktop;
#[cfg(windows)]
mod diagnostics;
#[cfg(windows)]
mod editor;

#[cfg(windows)]
mod startup;
#[cfg(windows)]
mod updates;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    startup::run()
}
