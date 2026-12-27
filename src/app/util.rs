//! Small helpers shared by the Windows modules.

pub use voidpad_core::util::{instance, now_ms, post, wide};
use windows_sys::Win32::Foundation::RECT;

pub fn exe_path() -> String {
    std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
}

pub fn size_of_rect(r: &RECT) -> (i32, i32) {
    (r.right - r.left, r.bottom - r.top)
}
