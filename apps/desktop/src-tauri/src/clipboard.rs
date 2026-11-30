use anyhow::{Context, Result, ensure};
use std::{ffi::OsString, io, os::windows::ffi::OsStringExt, path::PathBuf, ptr::null_mut};
use windows_sys::Win32::{
    System::{
        DataExchange::{
            CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
        },
        Ole::CF_HDROP,
    },
    UI::Shell::DragQueryFileW,
};

struct OpenClipboardGuard;

impl OpenClipboardGuard {
    fn open() -> Result<Self> {
        // WebView2 may briefly open the clipboard for its own Ctrl+V handler.
        for _ in 0..5 {
            if unsafe { OpenClipboard(null_mut()) } != 0 {
                return Ok(Self);
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        if unsafe { OpenClipboard(null_mut()) } == 0 {
            return Err(io::Error::last_os_error()).context("Windows-Zwischenablage öffnen");
        }
        Ok(Self)
    }
}

impl Drop for OpenClipboardGuard {
    fn drop(&mut self) {
        // This thread owns the open clipboard until all borrowed paths have been copied.
        unsafe { CloseClipboard() };
    }
}

pub fn file_paths() -> Result<Vec<PathBuf>> {
    let format = u32::from(CF_HDROP);
    if unsafe { IsClipboardFormatAvailable(format) } == 0 {
        return Ok(Vec::new());
    }
    let _clipboard = OpenClipboardGuard::open()?;
    if unsafe { IsClipboardFormatAvailable(format) } == 0 {
        return Ok(Vec::new());
    }
    // With CF_HDROP, Windows owns the HDROP handle and keeps it valid until CloseClipboard.
    let drop = unsafe { GetClipboardData(format) };
    if drop.is_null() {
        return Err(io::Error::last_os_error()).context("Dateiliste aus der Zwischenablage lesen");
    }
    let count = unsafe { DragQueryFileW(drop, u32::MAX, null_mut(), 0) };
    let mut paths = Vec::new();
    for index in 0..count {
        let length = unsafe { DragQueryFileW(drop, index, null_mut(), 0) };
        let size = length.checked_add(1).context("Dateipfad ist zu lang")?;
        ensure!(length > 0, "Leerer Dateipfad in der Zwischenablage");
        let mut name = vec![0u16; size as usize];
        let copied = unsafe { DragQueryFileW(drop, index, name.as_mut_ptr(), size) };
        ensure!(
            copied == length,
            "Dateipfad aus der Zwischenablage unvollständig"
        );
        paths.push(PathBuf::from(OsString::from_wide(&name[..copied as usize])));
    }
    Ok(paths)
}
