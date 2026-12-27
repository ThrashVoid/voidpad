//! What the user chose in Windows: scale, contrast, animations, colours.

use super::util::wide;
use crate::theme::{Color, SystemColors, Theme, rgb};
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{ERROR_SUCCESS, HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows_sys::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub fn high_contrast() -> bool {
    let mut hc: HIGHCONTRASTW = unsafe { std::mem::zeroed() };
    hc.cbSize = size_of::<HIGHCONTRASTW>() as u32;
    let ok = unsafe { SystemParametersInfoW(SPI_GETHIGHCONTRAST, hc.cbSize, &mut hc as *mut _ as _, 0) };
    ok != 0 && hc.dwFlags & HCF_HIGHCONTRASTON != 0
}

pub fn theme() -> Theme {
    if !high_contrast() {
        return Theme::LOGO;
    }
    let get = |i| -> Color {
        let c = unsafe { GetSysColor(i) };
        rgb(((c & 0xFF) << 16) | (c & 0xFF00) | ((c >> 16) & 0xFF))
    };
    Theme::high_contrast(SystemColors {
        window: get(COLOR_WINDOW),
        text: get(COLOR_WINDOWTEXT),
        link: get(COLOR_HOTLIGHT),
        highlight: get(COLOR_HIGHLIGHT),
        highlight_text: get(COLOR_HIGHLIGHTTEXT),
    })
}

/// False if the user switched animations off in Windows.
pub fn animations() -> bool {
    let mut on = 1i32;
    unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, &mut on as *mut i32 as _, 0) == 0 || on != 0 }
}

/// "Text size" in Windows' accessibility settings, from 1.0 to 2.25.
fn text_scale() -> f32 {
    let (key, name) = (wide(r"Software\Microsoft\Accessibility"), wide("TextScaleFactor"));
    let (mut v, mut len) = (100u32, 4u32);
    let r = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_DWORD, null_mut(), &mut v as *mut u32 as _, &mut len)
    };
    if r == ERROR_SUCCESS { v.clamp(100, 225) as f32 / 100.0 } else { 1.0 }
}

#[derive(Clone, Copy)]
pub struct Screen {
    /// Without the taskbar.
    pub work: RECT,
    pub dpi: u32,
    /// How much bigger than at 96 DPI things should be, text size included.
    pub scale: f32,
}

fn screen(m: HMONITOR) -> Screen {
    unsafe {
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(m, &mut info) == 0 {
            info.rcWork = RECT { left: 0, top: 0, right: GetSystemMetrics(SM_CXSCREEN), bottom: GetSystemMetrics(SM_CYSCREEN) };
        }
        let (mut x, mut y) = (96u32, 96u32);
        if GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y) < 0 || x == 0 {
            x = 96;
        }
        Screen { work: info.rcWork, dpi: x, scale: x as f32 / 96.0 * text_scale() }
    }
}

pub fn screen_at_cursor() -> Screen {
    let mut at = POINT { x: 0, y: 0 };
    unsafe {
        GetCursorPos(&mut at);
        screen(MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST))
    }
}

pub fn screen_of(hwnd: HWND) -> Screen {
    unsafe { screen(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST)) }
}
