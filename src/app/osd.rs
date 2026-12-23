//! On-screen feedback: a small dark pill near the bottom of the screen that
//! fades in, shows what VoidPad just did, and fades out. Click-through and it
//! never takes focus.

use super::gfx::{self, Align, Canvas, Font, argb, rgb};
use super::util::{now_ms, wide};
use crate::gesture::Action;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Graphics::GdiPlus::*;
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CLASS: &str = "VoidPadFeedback";
const TIMER_ANIM: usize = 1;
const TIMER_LEVEL: usize = 2;
const FADE_IN_MS: u64 = 110;
const HOLD_MS: u64 = 1100;
const FADE_OUT_MS: u64 = 240;
const PIXEL_FORMAT_32BPP_PARGB: i32 = 0xE200B;

pub struct Osd {
    hwnd: HWND,
    action: Option<Action>,
    level: Option<(f32, bool)>,
    shown_at: u64,
    pos: POINT,
    size: SIZE,
    scale: f32,
    mem_dc: HDC,
    bmp: HBITMAP,
    old_bmp: HGDIOBJ,
    bits: *mut u8,
}

impl Osd {
    pub fn new(hinst: HINSTANCE) -> Osd {
        unsafe {
            let cls = wide(CLASS);
            let wc = WNDCLASSW {
                lpfnWndProc: Some(osd_proc),
                hInstance: hinst,
                lpszClassName: cls.as_ptr(),
                hCursor: std::ptr::null_mut(),
                ..std::mem::zeroed()
            };
            RegisterClassW(&wc);
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                cls.as_ptr(),
                wide("VoidPad").as_ptr(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                hinst,
                std::ptr::null(),
            );
            Osd {
                hwnd,
                action: None,
                level: None,
                shown_at: 0,
                pos: POINT { x: 0, y: 0 },
                size: SIZE { cx: 0, cy: 0 },
                scale: 1.0,
                mem_dc: std::ptr::null_mut(),
                bmp: std::ptr::null_mut(),
                old_bmp: std::ptr::null_mut(),
                bits: std::ptr::null_mut(),
            }
        }
    }

    pub fn show(&mut self, a: Action) {
        self.action = Some(a);
        let volume = matches!(a, Action::VolUp | Action::VolDown);
        if !volume {
            self.level = None;
        }
        let now = now_ms();
        // Keep a pill that is already fully visible from flickering.
        let age = now.saturating_sub(self.shown_at);
        self.shown_at = if self.visible() && age >= FADE_IN_MS { now - FADE_IN_MS } else { now };
        self.place();
        self.render();
        self.update_alpha();
        unsafe {
            ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            SetWindowPos(self.hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            SetTimer(self.hwnd, TIMER_ANIM, 15, None);
            if volume {
                // The key press reaches the audio service a moment later.
                SetTimer(self.hwnd, TIMER_LEVEL, 70, None);
            }
        }
    }

    fn visible(&self) -> bool {
        self.action.is_some() && now_ms().saturating_sub(self.shown_at) < FADE_IN_MS + HOLD_MS + FADE_OUT_MS
    }

    fn place(&mut self) {
        unsafe {
            let mut pt = POINT { x: 0, y: 0 };
            GetCursorPos(&mut pt);
            let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
            let mut mi: MONITORINFO = std::mem::zeroed();
            mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            GetMonitorInfoW(mon, &mut mi);
            let (mut dx, mut dy) = (96u32, 96u32);
            if GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) < 0 {
                dx = 96;
            }
            let scale = dx as f32 / 96.0;
            let w = (300.0 * scale).round() as i32;
            let h = (96.0 * scale).round() as i32;
            let wa = mi.rcWork;
            let x = wa.left + (wa.right - wa.left - w) / 2;
            let y = wa.bottom - h - (36.0 * scale) as i32;
            if scale != self.scale || w != self.size.cx || h != self.size.cy {
                self.free_surface();
            }
            self.scale = scale;
            self.pos = POINT { x, y };
            self.size = SIZE { cx: w, cy: h };
            if self.mem_dc.is_null() {
                self.alloc_surface();
            }
        }
    }

    fn alloc_surface(&mut self) {
        unsafe {
            let screen = GetDC(std::ptr::null_mut());
            self.mem_dc = CreateCompatibleDC(screen);
            ReleaseDC(std::ptr::null_mut(), screen);
            let mut bi: BITMAPINFO = std::mem::zeroed();
            bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            bi.bmiHeader.biWidth = self.size.cx;
            bi.bmiHeader.biHeight = -self.size.cy; // top-down
            bi.bmiHeader.biPlanes = 1;
            bi.bmiHeader.biBitCount = 32;
            let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
            self.bmp = CreateDIBSection(self.mem_dc, &bi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
            self.bits = bits as *mut u8;
            self.old_bmp = SelectObject(self.mem_dc, self.bmp);
        }
    }

    fn free_surface(&mut self) {
        unsafe {
            if !self.mem_dc.is_null() {
                SelectObject(self.mem_dc, self.old_bmp);
                DeleteObject(self.bmp);
                DeleteDC(self.mem_dc);
            }
        }
        self.mem_dc = std::ptr::null_mut();
        self.bmp = std::ptr::null_mut();
        self.bits = std::ptr::null_mut();
    }

    fn render(&mut self) {
        let Some(action) = self.action else { return };
        if self.bits.is_null() {
            return;
        }
        let (w, h) = (self.size.cx, self.size.cy);
        unsafe {
            std::ptr::write_bytes(self.bits, 0, (w * h * 4) as usize);
            let mut bmp = std::ptr::null_mut();
            if GdipCreateBitmapFromScan0(w, h, w * 4, PIXEL_FORMAT_32BPP_PARGB, self.bits, &mut bmp) != 0 {
                return;
            }
            let mut g = std::ptr::null_mut();
            GdipGetImageGraphicsContext(bmp as *mut GpImage, &mut g);
            if let Some(c) = Canvas::from_graphics(g) {
                draw(&c, action, self.level, self.scale, w as f32, h as f32);
            }
            GdipDisposeImage(bmp as *mut GpImage);
        }
    }

    fn update_alpha(&self) -> bool {
        let age = now_ms().saturating_sub(self.shown_at);
        let (alpha, lift) = if age < FADE_IN_MS {
            let t = age as f32 / FADE_IN_MS as f32;
            (t, (1.0 - t) * 8.0)
        } else if age < FADE_IN_MS + HOLD_MS {
            (1.0, 0.0)
        } else if age < FADE_IN_MS + HOLD_MS + FADE_OUT_MS {
            (1.0 - (age - FADE_IN_MS - HOLD_MS) as f32 / FADE_OUT_MS as f32, 0.0)
        } else {
            (0.0, 0.0)
        };
        unsafe {
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: (alpha * 255.0).round() as u8,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let pos = POINT { x: self.pos.x, y: self.pos.y + (lift * self.scale) as i32 };
            let src = POINT { x: 0, y: 0 };
            UpdateLayeredWindow(self.hwnd, std::ptr::null_mut(), &pos, &self.size, self.mem_dc, &src, 0, &blend, ULW_ALPHA);
        }
        alpha > 0.0
    }

    fn on_timer(&mut self, id: usize) {
        unsafe {
            if id == TIMER_LEVEL {
                KillTimer(self.hwnd, TIMER_LEVEL);
                self.level = super::audio::level();
                self.render();
                self.update_alpha();
                return;
            }
            if !self.update_alpha() {
                KillTimer(self.hwnd, TIMER_ANIM);
                ShowWindow(self.hwnd, SW_HIDE);
                self.action = None;
            }
        }
    }
}

fn draw(c: &Canvas, action: Action, level: Option<(f32, bool)>, s: f32, w: f32, h: f32) {
    let margin = 18.0 * s;
    let (px, py, pw, ph) = (margin, margin, w - margin * 2.0, h - margin * 2.0);
    let r = ph / 2.0;
    // soft shadow
    for i in 0..6 {
        let k = (6 - i) as f32 * 2.2 * s;
        c.fill_rrect(px - k, py - k + 3.0 * s, pw + k * 2.0, ph + k * 2.0, r + k, argb(10, 0, 0, 0));
    }
    c.fill_rrect(px, py, pw, ph, r, argb(244, 24, 25, 31));
    c.stroke_rrect(px + 0.5, py + 0.5, pw - 1.0, ph - 1.0, r, argb(36, 255, 255, 255), 1.0);

    // icon disc
    let d = ph - 16.0 * s;
    let (cx, cy) = (px + 8.0 * s + d / 2.0, py + ph / 2.0);
    c.fill_circle(cx, cy, d / 2.0, rgb(0xF4F4F6));
    let ink = rgb(0x15161B);
    let gs = d * 0.5;
    match action {
        Action::Next => gfx::glyph_next(c, cx, cy, gs, ink),
        Action::Prev => gfx::glyph_prev(c, cx, cy, gs, ink),
        Action::PlayPause => gfx::glyph_play_pause(c, cx, cy, gs, ink),
        Action::VolUp => gfx::glyph_volume(c, cx, cy, gs, ink, true),
        Action::VolDown => gfx::glyph_volume(c, cx, cy, gs, ink, false),
    }

    let fams = ["Segoe UI Variable Text", "Segoe UI", "Tahoma", "Arial"];
    let semi = ["Segoe UI Variable Text Semibold", "Segoe UI Semibold", "Segoe UI", "Tahoma", "Arial"];
    let (Some(f_title), Some(f_sub)) = (Font::new(&semi, 15.0 * s, false), Font::new(&fams, 12.0 * s, false)) else { return };
    let tx = cx + d / 2.0 + 14.0 * s;
    let tw = px + pw - tx - 22.0 * s;
    let volume = matches!(action, Action::VolUp | Action::VolDown);
    if volume {
        let title = match level {
            Some((_, true)) => "Muted".to_string(),
            Some((l, false)) => format!("Volume {}%", (l * 100.0).round() as i32),
            None => action.label().to_string(),
        };
        c.text(&title, &f_title, tx, py + ph * 0.16, tw, ph * 0.38, rgb(0xF4F4F6), Align::Near);
        let by = py + ph * 0.66;
        let bh = 4.0 * s;
        c.fill_rrect(tx, by, tw, bh, bh / 2.0, argb(46, 255, 255, 255));
        if let Some((l, m)) = level {
            let fw = (tw * l.clamp(0.0, 1.0)).max(bh);
            c.fill_rrect(tx, by, fw, bh, bh / 2.0, if m { rgb(0x80848E) } else { rgb(0xA99CFF) });
        }
    } else {
        c.text(action.label(), &f_title, tx, py + ph * 0.14, tw, ph * 0.4, rgb(0xF4F4F6), Align::Near);
        c.text("VoidPad", &f_sub, tx, py + ph * 0.52, tw, ph * 0.32, rgb(0x9A9FA9), Align::Near);
    }
}

thread_local! {
    static OSD: std::cell::Cell<*mut Osd> = const { std::cell::Cell::new(std::ptr::null_mut()) };
}

/// The OSD lives for the whole app; its window procedure finds it here.
pub fn install(osd: Box<Osd>) -> &'static mut Osd {
    let p = Box::into_raw(osd);
    OSD.with(|c| c.set(p));
    unsafe { &mut *p }
}

unsafe extern "system" fn osd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if msg == WM_TIMER {
            let p = OSD.with(|c| c.get());
            if !p.is_null() {
                (*p).on_timer(wp);
            }
            return 0;
        }
        if msg == WM_NCHITTEST {
            return HTTRANSPARENT as LRESULT;
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}
