//! Where the settings live: a small file in %APPDATA%\VoidPad, and the "start
//! with Windows" entry in the registry.

use super::util::{exe_path, wide};
use crate::settings::{HoldKey, Settings};
use std::io::ErrorKind;
use std::path::PathBuf;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::Storage::FileSystem::{MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW};
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETSCREENREADER, SystemParametersInfoW};

fn folder() -> Option<PathBuf> {
    std::env::var_os("APPDATA").filter(|p| !p.is_empty()).map(|p| PathBuf::from(p).join("VoidPad"))
}

/// Where a crash is noted.
pub fn error_file() -> Option<PathBuf> {
    folder().map(|f| f.join("error.txt"))
}

pub struct Loaded {
    pub settings: Settings,
    /// There are no settings yet, so this is the first start.
    pub first_run: bool,
    /// There is a file, but it could not be read. It must not be overwritten
    /// with defaults unless the user changes something.
    pub unreadable: bool,
}

pub fn load() -> Loaded {
    let read = folder().map(|f| std::fs::read(f.join("settings.ini")));
    match read {
        Some(Ok(bytes)) => {
            Loaded { settings: Settings::parse(&String::from_utf8_lossy(&bytes)), first_run: false, unreadable: false }
        }
        Some(Err(e)) if e.kind() != ErrorKind::NotFound => {
            Loaded { settings: Settings::default(), first_run: false, unreadable: true }
        }
        _ => {
            let mut settings = Settings::default();
            if screen_reader() {
                // Screen readers use Caps Lock themselves.
                settings.hold_key = HoldKey::RightCtrl;
            }
            Loaded { settings, first_run: true, unreadable: false }
        }
    }
}

fn screen_reader() -> bool {
    let mut on = 0i32;
    unsafe { SystemParametersInfoW(SPI_GETSCREENREADER, 0, &mut on as *mut i32 as _, 0) != 0 && on != 0 }
}

/// Writes a new file next to the old one and swaps them, so a crash or a full
/// disk never leaves half a file behind.
pub fn save(s: &Settings) -> bool {
    let Some(folder) = folder() else { return false };
    let (new, file) = (folder.join("settings.new"), folder.join("settings.ini"));
    let _ = std::fs::create_dir_all(&folder);
    if std::fs::write(&new, s.to_ini()).is_err() {
        return false;
    }
    let (from, to) = (wide(&new.to_string_lossy()), wide(&file.to_string_lossy()));
    unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH) != 0 }
}

// ---- Start with Windows ----------------------------------------------------

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Task Manager and Settings note here what the user switched off.
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const NAME: &str = "VoidPad";

fn run_command() -> String {
    format!("\"{}\" --tray", exe_path())
}

fn read(key: &str, kind: REG_ROUTINE_FLAGS, data: &mut [u8]) -> Option<usize> {
    let mut len = data.len() as u32;
    let (key, name) = (wide(key), wide(NAME));
    let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), kind, null_mut(), data.as_mut_ptr() as _, &mut len) };
    (r == ERROR_SUCCESS).then_some(len as usize)
}

/// Will Windows start this copy of VoidPad when the user signs in?
pub fn starts_with_windows() -> bool {
    let mut buf = [0u8; 2048];
    let Some(len) = read(RUN, RRF_RT_REG_SZ, &mut buf) else { return false };
    let command: Vec<u16> = buf[..len].chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).take_while(|&c| c != 0).collect();
    let here = String::from_utf16_lossy(&command).to_lowercase().contains(&exe_path().to_lowercase());
    let mut flags = [0u8; 64];
    let off = read(APPROVED, RRF_RT_REG_BINARY, &mut flags).is_some_and(|len| len > 0 && flags[0] & 1 == 1);
    here && !off
}

/// Returns what is really the case afterwards.
pub fn set_starts_with_windows(on: bool) -> bool {
    let (run, approved, name) = (wide(RUN), wide(APPROVED), wide(NAME));
    unsafe {
        if on {
            let cmd = wide(&run_command());
            RegSetKeyValueW(HKEY_CURRENT_USER, run.as_ptr(), name.as_ptr(), REG_SZ, cmd.as_ptr() as _, (cmd.len() * 2) as u32);
            // The user just asked for it here, so an earlier "off" no longer counts.
            RegDeleteKeyValueW(HKEY_CURRENT_USER, approved.as_ptr(), name.as_ptr());
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, run.as_ptr(), name.as_ptr());
        }
    }
    starts_with_windows()
}
