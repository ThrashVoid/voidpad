//! Small helpers shared by the Windows modules.

use windows_sys::Win32::System::SystemInformation::GetTickCount64;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn now_ms() -> u64 {
    unsafe { GetTickCount64() }
}

pub fn exe_path() -> String {
    std::env::current_exe()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default()
}
