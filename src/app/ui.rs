//! The settings window. Everything is custom drawn with GDI+ in a dark theme
//! that matches Windows 11; changes save as soon as they are made.

use super::config::{self, HoldKey};
use super::gfx::{self, Align, Canvas, Font, argb, rgb};
use super::util::{now_ms, wide};
use super::{state, App};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const CLASS: &str = "VoidPadSettings";
const TIMER_REFRESH: usize = 1;
const WM_MOUSELEAVE: u32 = 0x02A3;

// Logical layout (96 DPI)
const W: f32 = 760.0;
const H: f32 = 460.0;
const PAD: f32 = 24.0;
const COL: f32 = (W - PAD * 3.0) / 2.0;
const RX: f32 = PAD * 2.0 + COL;

// Palette
const BG: u32 = rgb(0x121317);
const CARD: u32 = rgb(0x1A1C21);
const CARD_LINE: u32 = rgb(0x262931);
const TEXT: u32 = rgb(0xF2F3F5);
const TEXT2: u32 = rgb(0x9EA3AD);
const TEXT3: u32 = rgb(0x6F747E);
const ACCENT: u32 = rgb(0x8C7BFF);
const ACCENT2: u32 = rgb(0x6EE7F2);
const CHIP: u32 = rgb(0x1E2026);
const CHIP_HOVER: u32 = rgb(0x272A31);
const CHIP_LINE: u32 = rgb(0x2D3038);
const OK: u32 = rgb(0x45D483);
const WARN: u32 = rgb(0xF5B544);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Hit {
    Master,
    Chip(usize),
    Volume,
    Slider,
    Reverse,
    Freeze,
    Feedback,
    Startup,
}

#[derive(Clone, Copy)]
struct R {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl R {
    fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

fn r(x: f32, y: f32, w: f32, h: f32) -> R {
    R { x, y, w, h }
}

// Row geometry shared by paint and hit testing.
const CHIP_Y: f32 = 112.0;
const CHIP_H: f32 = 36.0;
const CHIP_GAP: f32 = 8.0;
const GEST_Y: f32 = 230.0;
const GEST_ROW: f32 = 46.0;
const SET_Y: f32 = 112.0;
const SLIDER_H: f32 = 72.0;
const TOG_ROW: f32 = 46.0;
const FOOT_Y: f32 = 392.0;

fn chip_rect(i: usize) -> R {
    let cw = (COL - CHIP_GAP * 2.0) / 3.0;
    let (cx, cy) = (i % 3, i / 3);
    r(PAD + cx as f32 * (cw + CHIP_GAP), CHIP_Y + cy as f32 * (CHIP_H + CHIP_GAP), cw, CHIP_H)
}

fn switch_rect_in_row(row: R) -> R {
    r(row.x + row.w - 16.0 - 40.0, row.y + (row.h - 22.0) / 2.0, 40.0, 22.0)
}

fn gesture_row(i: usize) -> R {
    r(PAD, GEST_Y + i as f32 * GEST_ROW, COL, GEST_ROW)
}

fn slider_track() -> R {
    r(RX + 16.0, SET_Y + 50.0, COL - 32.0, 4.0)
}

fn toggle_row(i: usize) -> R {
    r(RX, SET_Y + SLIDER_H + i as f32 * TOG_ROW, COL, TOG_ROW)
}

const TOGGLES: [(Hit, &str); 4] = [
    (Hit::Reverse, "Reverse swipe direction"),
    (Hit::Freeze, "Freeze pointer while holding"),
    (Hit::Feedback, "Show on-screen feedback"),
    (Hit::Startup, "Start with Windows"),
];

fn master_rect() -> R {
    r(W - PAD - 44.0, 34.0, 44.0, 24.0)
}

fn hit_test(x: f32, y: f32) -> Option<Hit> {
    if master_rect().contains(x, y) {
        return Some(Hit::Master);
    }
    for i in 0..HoldKey::ALL.len() {
        if chip_rect(i).contains(x, y) {
            return Some(Hit::Chip(i));
        }
    }
    if gesture_row(2).contains(x, y) {
        return Some(Hit::Volume);
    }
    let t = slider_track();
    if r(t.x - 10.0, t.y - 14.0, t.w + 20.0, t.h + 28.0).contains(x, y) {
        return Some(Hit::Slider);
    }
    for (i, (h, _)) in TOGGLES.iter().enumerate() {
        if toggle_row(i).contains(x, y) {
            return Some(*h);
        }
    }
    None
}

pub struct Ui {
    pub hwnd: HWND,
    scale: f32,
    hover: Option<Hit>,
    dragging: bool,
    tracking: bool,
    startup: bool,
}

pub fn register(hinst: HINSTANCE) {
    unsafe {
        let cls = wide(CLASS);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst,
            hIcon: LoadImageW(hinst, 1 as _, IMAGE_ICON, 0, 0, LR_DEFAULTSIZE) as HICON,
            hIconSm: LoadImageW(hinst, 1 as _, IMAGE_ICON, 16, 16, 0) as HICON,
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            hbrBackground: std::ptr::null_mut(),
            lpszClassName: cls.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassExW(&wc);
    }
}

const STYLE: WINDOW_STYLE = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;

fn outer_size(dpi: u32) -> (i32, i32) {
    let s = dpi as f32 / 96.0;
    let mut rc = RECT { left: 0, top: 0, right: (W * s).round() as i32, bottom: (H * s).round() as i32 };
    unsafe { AdjustWindowRectExForDpi(&mut rc, STYLE, 0, 0, dpi) };
    (rc.right - rc.left, rc.bottom - rc.top)
}

/// Opens the settings window, or brings the open one to the front.
pub fn open(app: &mut App) {
    unsafe {
        if let Some(ui) = &app.ui {
            if IsIconic(ui.hwnd) != 0 {
                ShowWindow(ui.hwnd, SW_RESTORE);
            }
            SetForegroundWindow(ui.hwnd);
            return;
        }
        // Centre on the monitor with the cursor.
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
        let (w, h) = outer_size(dx);
        let wa = mi.rcWork;
        let x = wa.left + ((wa.right - wa.left - w) / 2).max(0);
        let y = wa.top + ((wa.bottom - wa.top - h) / 2).max(0);
        let title = wide("VoidPad");
        let cls = wide(CLASS);
        let hwnd = CreateWindowExW(
            0,
            cls.as_ptr(),
            title.as_ptr(),
            STYLE,
            x,
            y,
            w,
            h,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            app.hinst,
            std::ptr::null(),
        );
        if hwnd.is_null() {
            return;
        }
        // Dark title bar (Windows 10 2004+) and matching caption colour (Windows 11).
        let dark: i32 = 1;
        DwmSetWindowAttribute(hwnd, 20, &dark as *const _ as *const _, 4);
        let caption: u32 = 0x0017_1312; // COLORREF is 0x00BBGGRR
        DwmSetWindowAttribute(hwnd, 35, &caption as *const _ as *const _, 4);
        let ui = Ui {
            hwnd,
            scale: GetDpiForWindow(hwnd).max(96) as f32 / 96.0,
            hover: None,
            dragging: false,
            tracking: false,
            startup: config::start_with_windows(),
        };
        app.ui = Some(ui);
        // The window may have been created on another monitor's DPI.
        let dpi = GetDpiForWindow(hwnd).max(96);
        let (w2, h2) = outer_size(dpi);
        if (w2, h2) != (w, h) {
            SetWindowPos(hwnd, std::ptr::null_mut(), 0, 0, w2, h2, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
        SetTimer(hwnd, TIMER_REFRESH, 1000, None);
        ShowWindow(hwnd, SW_SHOWNORMAL);
        SetForegroundWindow(hwnd);
    }
}

pub fn refresh(app: &App) {
    if let Some(ui) = &app.ui {
        unsafe { InvalidateRect(ui.hwnd, std::ptr::null(), 0) };
    }
}

fn sensitivity_word(s: u8) -> &'static str {
    match s {
        1..=3 => "Relaxed",
        4..=7 => "Balanced",
        _ => "Light touch",
    }
}

fn draw_switch(c: &Canvas, rr: R, s: f32, on: bool, hover: bool) {
    let (x, y, w, h) = (rr.x * s, rr.y * s, rr.w * s, rr.h * s);
    if on {
        c.fill_rrect(x, y, w, h, h / 2.0, if hover { gfx::mix(ACCENT, rgb(0xFFFFFF), 0.12) } else { ACCENT });
        c.fill_circle(x + w - h / 2.0, y + h / 2.0, h / 2.0 - 3.0 * s, rgb(0xFFFFFF));
    } else {
        c.fill_rrect(x, y, w, h, h / 2.0, if hover { rgb(0x30333B) } else { rgb(0x24262D) });
        c.stroke_rrect(x + 0.5, y + 0.5, w - 1.0, h - 1.0, h / 2.0, rgb(0x3A3E48), 1.0);
        c.fill_circle(x + h / 2.0, y + h / 2.0, h / 2.0 - 4.0 * s, rgb(0xA3A8B2));
    }
}

fn paint(app: &App, ui: &Ui, hdc: HDC, cw: i32, ch: i32) {
    let s = ui.scale;
    let cfg = &app.cfg;
    let Some(c) = Canvas::from_hdc(hdc, true) else { return };
    c.clear(BG);

    let fams = ["Segoe UI Variable Text", "Segoe UI", "Tahoma", "Arial"];
    let semi = ["Segoe UI Variable Text Semibold", "Segoe UI Semibold", "Segoe UI", "Tahoma", "Arial"];
    let disp = ["Segoe UI Variable Display Semib", "Segoe UI Semibold", "Segoe UI", "Tahoma", "Arial"];
    let (Some(f_title), Some(f_body), Some(f_body_semi), Some(f_small), Some(f_label)) = (
        Font::new(&disp, 24.0 * s, false),
        Font::new(&fams, 14.0 * s, false),
        Font::new(&semi, 14.0 * s, false),
        Font::new(&fams, 12.5 * s, false),
        Font::new(&semi, 11.5 * s, false),
    ) else {
        return;
    };
    let t = |txt: &str, f: &Font, x: f32, y: f32, w: f32, h: f32, col: u32, a: Align| c.text(txt, f, x * s, y * s, w * s, h * s, col, a);
    let card = |rr: R| {
        c.fill_rrect(rr.x * s, rr.y * s, rr.w * s, rr.h * s, 14.0 * s, CARD);
        c.stroke_rrect(rr.x * s + 0.5, rr.y * s + 0.5, rr.w * s - 1.0, rr.h * s - 1.0, 14.0 * s, CARD_LINE, 1.0);
    };
    let divider = |x: f32, y: f32, w: f32| c.rect(x * s, y * s, w * s, (1.0 * s).max(1.0), CARD_LINE);

    // Header
    gfx::logo(&c, PAD * s, 22.0 * s, 48.0 * s);
    t("VoidPad", &f_title, PAD + 62.0, 20.0, 300.0, 32.0, TEXT, Align::Near);
    t(
        &format!("Hold {} and use your touchpad to control music.", cfg.hold_key.label()),
        &f_small,
        PAD + 62.0,
        50.0,
        460.0,
        20.0,
        TEXT2,
        Align::Near,
    );
    let m = master_rect();
    t(if cfg.enabled { "On" } else { "Paused" }, &f_body_semi, m.x - 90.0, m.y, 80.0, m.h, if cfg.enabled { TEXT } else { WARN }, Align::Far);
    draw_switch(&c, m, s, cfg.enabled, ui.hover == Some(Hit::Master));

    // ---- Left column: hold key ----
    t("HOLD KEY", &f_label, PAD + 2.0, 86.0, 200.0, 18.0, TEXT3, Align::Near);
    for (i, k) in HoldKey::ALL.iter().enumerate() {
        let rr = chip_rect(i);
        let sel = *k == cfg.hold_key;
        let hov = ui.hover == Some(Hit::Chip(i));
        let (x, y, w, h) = (rr.x * s, rr.y * s, rr.w * s, rr.h * s);
        if sel {
            c.fill_rrect(x, y, w, h, 10.0 * s, rgb(0xF4F4F6));
            t(k.label(), &f_body_semi, rr.x, rr.y, rr.w, rr.h, rgb(0x121317), Align::Center);
        } else {
            c.fill_rrect(x, y, w, h, 10.0 * s, if hov { CHIP_HOVER } else { CHIP });
            c.stroke_rrect(x + 0.5, y + 0.5, w - 1.0, h - 1.0, 10.0 * s, CHIP_LINE, 1.0);
            t(k.label(), &f_body, rr.x, rr.y, rr.w, rr.h, rgb(0xD6D9DF), Align::Center);
        }
    }

    // ---- Left column: gestures ----
    t("GESTURES", &f_label, PAD + 2.0, GEST_Y - 26.0, 200.0, 18.0, TEXT3, Align::Near);
    card(r(PAD, GEST_Y, COL, GEST_ROW * 3.0));
    let rows: [(&str, &str); 3] = [
        ("Swipe left or right", if cfg.invert { "Next · Previous" } else { "Previous · Next" }),
        ("Tap or click", "Play / Pause"),
        ("Swipe up or down", ""),
    ];
    for (i, (what, does)) in rows.iter().enumerate() {
        let rr = gesture_row(i);
        if i > 0 {
            divider(rr.x + 16.0, rr.y, rr.w - 32.0);
        }
        let (ix, iy, isz) = ((rr.x + 16.0) * s, (rr.y + 9.0) * s, 28.0 * s);
        c.fill_rrect(ix, iy, isz, isz, 8.0 * s, rgb(0x262833));
        let (gx, gy, gs) = (ix + isz / 2.0, iy + isz / 2.0, isz * 0.5);
        match i {
            0 => {
                gfx::glyph_prev(&c, gx - gs * 0.36, gy, gs * 0.75, ACCENT);
                gfx::glyph_next(&c, gx + gs * 0.36, gy, gs * 0.75, ACCENT);
            }
            1 => gfx::glyph_play_pause(&c, gx, gy, gs, ACCENT),
            _ => gfx::glyph_volume(&c, gx, gy, gs, ACCENT, true),
        }
        t(what, &f_body, rr.x + 56.0, rr.y, 180.0, rr.h, TEXT, Align::Near);
        if i < 2 {
            t(does, &f_body_semi, rr.x + rr.w - 196.0, rr.y, 180.0, rr.h, TEXT2, Align::Far);
        } else {
            t("Volume", &f_body_semi, rr.x + rr.w - 196.0 - 56.0, rr.y, 180.0, rr.h, TEXT2, Align::Far);
            draw_switch(&c, switch_rect_in_row(rr), s, cfg.volume_gesture, ui.hover == Some(Hit::Volume));
        }
    }

    // ---- Right column: settings ----
    t("SETTINGS", &f_label, RX + 2.0, 86.0, 200.0, 18.0, TEXT3, Align::Near);
    card(r(RX, SET_Y, COL, SLIDER_H + TOG_ROW * 4.0));
    t("Sensitivity", &f_body, RX + 16.0, SET_Y + 10.0, 160.0, 26.0, TEXT, Align::Near);
    t(
        &format!("{} · {}", sensitivity_word(cfg.sensitivity), cfg.sensitivity),
        &f_body_semi,
        RX + COL - 216.0,
        SET_Y + 10.0,
        200.0,
        26.0,
        TEXT2,
        Align::Far,
    );
    let tr = slider_track();
    let frac = (cfg.sensitivity - 1) as f32 / 9.0;
    c.fill_rrect(tr.x * s, tr.y * s, tr.w * s, tr.h * s, 2.0 * s, rgb(0x2B2E36));
    c.fill_rrect_gradient(tr.x * s, tr.y * s, (tr.w * frac).max(tr.h) * s, tr.h * s, 2.0 * s, ACCENT, ACCENT2, true);
    for k in 0..10 {
        let tx = tr.x + tr.w * k as f32 / 9.0;
        c.fill_circle(tx * s, (tr.y + tr.h / 2.0) * s, 1.4 * s, if (k as f32) / 9.0 <= frac { argb(120, 255, 255, 255) } else { rgb(0x3A3E48) });
    }
    let kx = tr.x + tr.w * frac;
    let ky = tr.y + tr.h / 2.0;
    let kr = if ui.dragging || ui.hover == Some(Hit::Slider) { 9.0 } else { 8.0 };
    c.fill_circle(kx * s, (ky + 1.0) * s, (kr + 1.0) * s, argb(70, 0, 0, 0));
    c.fill_circle(kx * s, ky * s, kr * s, rgb(0xFFFFFF));

    for (i, (h, label)) in TOGGLES.iter().enumerate() {
        let rr = toggle_row(i);
        divider(rr.x + 16.0, rr.y, rr.w - 32.0);
        t(label, &f_body, rr.x + 16.0, rr.y, rr.w - 90.0, rr.h, TEXT, Align::Near);
        let on = match h {
            Hit::Reverse => cfg.invert,
            Hit::Freeze => cfg.freeze_pointer,
            Hit::Feedback => cfg.show_osd,
            Hit::Startup => ui.startup,
            _ => false,
        };
        draw_switch(&c, switch_rect_in_row(rr), s, on, ui.hover == Some(*h));
    }

    // ---- Footer: status ----
    let fr = r(PAD, FOOT_Y, W - PAD * 2.0, 44.0);
    card(fr);
    let present = app.touchpad_present;
    c.fill_circle((fr.x + 20.0) * s, (fr.y + fr.h / 2.0) * s, 4.5 * s, if present { OK } else { WARN });
    let status = if present {
        "Precision touchpad found"
    } else {
        "No precision touchpad found, so mouse movement is used"
    };
    t(status, &f_small, fr.x + 34.0, fr.y, 380.0, fr.h, TEXT2, Align::Near);

    let now = now_ms();
    let (live, col) = if !cfg.enabled {
        ("Paused. Turn VoidPad on to use gestures".to_string(), WARN)
    } else if app.hold.held {
        match app.last_action {
            Some((a, at)) if at >= app.hold.start => (format!("Holding {}  ·  {}", cfg.hold_key.label(), a.label()), ACCENT),
            _ => (format!("Holding {}  ·  swipe or tap now", cfg.hold_key.label()), ACCENT),
        }
    } else {
        match app.last_action {
            Some((a, at)) if now.saturating_sub(at) < 5000 => (format!("Last: {}", a.label()), TEXT),
            _ => (format!("Try it: hold {} and swipe", cfg.hold_key.label()), TEXT3),
        }
    };
    t(&live, &f_body_semi, fr.x + fr.w - 336.0, fr.y, 320.0, fr.h, col, Align::Far);
    let _ = (cw, ch);
}

fn set_hover(ui: &mut Ui, h: Option<Hit>) -> bool {
    if ui.hover != h {
        ui.hover = h;
        true
    } else {
        false
    }
}

fn slider_set(app: &mut App, x_logical: f32) -> bool {
    let tr = slider_track();
    let f = ((x_logical - tr.x) / tr.w).clamp(0.0, 1.0);
    let v = (1.0 + f * 9.0).round() as u8;
    if v != app.cfg.sensitivity {
        app.cfg.sensitivity = v;
        super::apply_config(app);
        true
    } else {
        false
    }
}

fn click(app: &mut App, h: Hit) {
    match h {
        Hit::Master => app.cfg.enabled = !app.cfg.enabled,
        Hit::Chip(i) => app.cfg.hold_key = HoldKey::ALL[i],
        Hit::Volume => app.cfg.volume_gesture = !app.cfg.volume_gesture,
        Hit::Reverse => app.cfg.invert = !app.cfg.invert,
        Hit::Freeze => app.cfg.freeze_pointer = !app.cfg.freeze_pointer,
        Hit::Feedback => app.cfg.show_osd = !app.cfg.show_osd,
        Hit::Startup => {
            if let Some(ui) = app.ui.as_mut() {
                ui.startup = !ui.startup;
                config::set_start_with_windows(ui.startup);
                ui.startup = config::start_with_windows();
            }
            return;
        }
        Hit::Slider => return,
    }
    super::apply_config(app);
}

fn logical(ui: &Ui, lp: LPARAM) -> (f32, f32) {
    let x = (lp & 0xFFFF) as i16 as f32;
    let y = ((lp >> 16) & 0xFFFF) as i16 as f32;
    (x / ui.scale, y / ui.scale)
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        let app = state();
        let Some(app) = app else { return DefWindowProcW(hwnd, msg, wp, lp) };
        match msg {
            WM_PAINT => {
                let mut ps: PAINTSTRUCT = std::mem::zeroed();
                let hdc = BeginPaint(hwnd, &mut ps);
                let mut rc: RECT = std::mem::zeroed();
                GetClientRect(hwnd, &mut rc);
                let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
                if let Some(ui) = &app.ui {
                    let mem = CreateCompatibleDC(hdc);
                    let bmp = CreateCompatibleBitmap(hdc, w.max(1), h.max(1));
                    let old = SelectObject(mem, bmp);
                    paint(app, ui, mem, w, h);
                    BitBlt(hdc, 0, 0, w, h, mem, 0, 0, SRCCOPY);
                    SelectObject(mem, old);
                    DeleteObject(bmp);
                    DeleteDC(mem);
                }
                EndPaint(hwnd, &ps);
                0
            }
            WM_ERASEBKGND => 1,
            WM_MOUSEMOVE => {
                let Some(ui) = app.ui.as_mut() else { return 0 };
                let (x, y) = logical(ui, lp);
                if !ui.tracking {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    TrackMouseEvent(&mut tme);
                    ui.tracking = true;
                }
                let mut dirty = set_hover(ui, hit_test(x, y));
                if ui.dragging {
                    dirty |= slider_set(app, x);
                }
                if dirty {
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                }
                0
            }
            WM_MOUSELEAVE => {
                if let Some(ui) = app.ui.as_mut() {
                    ui.tracking = false;
                    if set_hover(ui, None) {
                        InvalidateRect(hwnd, std::ptr::null(), 0);
                    }
                }
                0
            }
            WM_LBUTTONDOWN => {
                let Some(ui) = app.ui.as_mut() else { return 0 };
                let (x, y) = logical(ui, lp);
                if let Some(h) = hit_test(x, y) {
                    if h == Hit::Slider {
                        ui.dragging = true;
                        SetCapture(hwnd);
                        slider_set(app, x);
                    } else {
                        click(app, h);
                    }
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                }
                0
            }
            WM_LBUTTONUP => {
                if let Some(ui) = app.ui.as_mut() {
                    if ui.dragging {
                        ui.dragging = false;
                        ReleaseCapture();
                        InvalidateRect(hwnd, std::ptr::null(), 0);
                    }
                }
                0
            }
            WM_KEYDOWN => {
                // Arrow keys nudge the sensitivity; Esc closes.
                let vk = wp as u16;
                if vk == VK_ESCAPE {
                    DestroyWindow(hwnd);
                } else if vk == VK_LEFT || vk == VK_RIGHT {
                    let s = app.cfg.sensitivity as i32 + if vk == VK_RIGHT { 1 } else { -1 };
                    app.cfg.sensitivity = s.clamp(1, 10) as u8;
                    super::apply_config(app);
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                }
                0
            }
            WM_SETCURSOR => {
                if (lp & 0xFFFF) as u32 == HTCLIENT {
                    if let Some(ui) = &app.ui {
                        let id = if ui.hover.is_some() { IDC_HAND } else { IDC_ARROW };
                        SetCursor(LoadCursorW(std::ptr::null_mut(), id));
                        return 1;
                    }
                }
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_TIMER => {
                if wp == TIMER_REFRESH {
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                }
                0
            }
            WM_DPICHANGED => {
                if let Some(ui) = app.ui.as_mut() {
                    ui.scale = ((wp >> 16) & 0xFFFF).max(96) as f32 / 96.0;
                }
                let rc = &*(lp as *const RECT);
                SetWindowPos(hwnd, std::ptr::null_mut(), rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top, SWP_NOZORDER | SWP_NOACTIVATE);
                InvalidateRect(hwnd, std::ptr::null(), 0);
                0
            }
            WM_ACTIVATE => {
                if let Some(ui) = app.ui.as_mut() {
                    ui.startup = config::start_with_windows();
                }
                InvalidateRect(hwnd, std::ptr::null(), 0);
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_DESTROY => {
                KillTimer(hwnd, TIMER_REFRESH);
                app.ui = None;
                0
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}
