//! Small helpers shared by the Windows modules.

use windows_sys::Win32::Foundation::{HINSTANCE, HWND, RECT};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemInformation::{GetTickCount, GetTickCount64};
use windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn now_ms() -> u64 {
    unsafe { GetTickCount64() }
}

/// The time of a message or a hook event, on the clock of `now_ms`.
pub fn event_ms(time: u32) -> u64 {
    let ago = unsafe { GetTickCount() }.wrapping_sub(time) as u64;
    // Made-up input can carry any time, or none.
    now_ms().saturating_sub(if ago < 5000 { ago } else { 0 })
}

pub fn exe_path() -> String {
    std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
}

pub fn instance() -> HINSTANCE {
    unsafe { GetModuleHandleW(std::ptr::null()) }
}

pub fn post(hwnd: HWND, msg: u32, wp: usize, lp: isize) -> bool {
    !hwnd.is_null() && unsafe { PostMessageW(hwnd, msg, wp, lp) != 0 }
}

pub fn size_of_rect(r: &RECT) -> (i32, i32) {
    (r.right - r.left, r.bottom - r.top)
}
