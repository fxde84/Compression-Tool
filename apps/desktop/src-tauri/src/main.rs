#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(not(windows))]
compile_error!("Dieses Desktop-Ziel erfordert Windows.");

#[cfg(windows)]
mod clipboard;
#[cfg(windows)]
mod desktop;
#[cfg(windows)]
mod diagnostics;

fn main() {
    #[cfg(windows)]
    desktop::run();
}
