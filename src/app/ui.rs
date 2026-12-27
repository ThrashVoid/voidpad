//! The settings window: passes input to the `View`, draws it, and keeps screen
//! readers up to date.
//!
//! The window's state is in a RefCell. It is only borrowed for a moment and never
//! while calling something in Windows that can send this window a message.

use super::gfx::{self, Bitmap, Text};
use super::util::{instance, now_ms, size_of_rect, wide};
use super::{a11y, paint, system};
use crate::gesture::Gesture;
use crate::live::{Live, PadFrame};
use crate::settings::{SENSITIVITY_MAX, SENSITIVITY_MIN};
use crate::theme::Theme;
use crate::view::*;
use std::cell::RefCell;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CLASS: &str = "VoidPadSettings";
const STYLE: WINDOW_STYLE = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
const TIMER_LIVE: usize = 1;
/// A screen reader wants something done.
const WM_A11Y: u32 = WM_APP + 1;
const WM_MOUSELEAVE: u32 = 0x02A3;
const ID_STATUS: i32 = 100;
const ID_MENU: i32 = 200;

struct Window {
    hwnd: HWND,
    view: View,
    live: Live,
    theme: Theme,
    text: Text,
    /// The part that rarely changes, and what it was drawn for.
    background: Option<(Bitmap, (Theme, bool))>,
    back: Option<Bitmap>,
    /// Windows will tell when the pointer leaves.
    tracking: bool,
    /// The live timer is running.
    ticking: bool,
    a11y: Option<a11y::Accessible>,
}

thread_local! {
    static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Window) -> R) -> Option<R> {
    // `try_`: messages can still arrive while the thread ends or the state is in use.
    WINDOW.try_with(|w| w.try_borrow_mut().ok().and_then(|mut w| w.as_mut().map(f))).ok().flatten()
}

pub fn is_open() -> bool {
    with(|_| ()).is_some()
}

// ---- Opening and changing ------------------------------------------------------

fn register() {
    unsafe {
        let class = wide(CLASS);
        let icon = |w, h| LoadImageW(instance(), 1 as _, IMAGE_ICON, GetSystemMetrics(w), GetSystemMetrics(h), 0) as HICON;
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(proc),
            hInstance: instance(),
            hIcon: icon(SM_CXICON, SM_CYICON),
            hIconSm: icon(SM_CXSMICON, SM_CYSMICON),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassExW(&wc); // fails harmlessly the second time
    }
}

/// Outer size for the given scale, and the scale that fits the screen.
fn fit(s: system::Screen) -> (f32, i32, i32) {
    let outer = |scale: f32| {
        let mut r = RECT { left: 0, top: 0, right: (WIDTH * scale).round() as i32, bottom: (HEIGHT * scale).round() as i32 };
        unsafe { AdjustWindowRectExForDpi(&mut r, STYLE, 0, 0, s.dpi) };
        size_of_rect(&r)
    };
    let (room_w, room_h) = size_of_rect(&s.work);
    let (frame_w, frame_h) = {
        let (w, h) = outer(1.0);
        (w as f32 - WIDTH, h as f32 - HEIGHT)
    };
    let most = ((room_w as f32 - frame_w) / WIDTH).min((room_h as f32 - frame_h) / HEIGHT);
    let scale = s.scale.min(most).max(0.75);
    let (w, h) = outer(scale);
    (scale, w, h)
}

/// Opens the window, or brings the open one to the front.
pub fn open(model: Model) {
    if let Some(hwnd) = with(|w| w.hwnd) {
        unsafe {
            if IsIconic(hwnd) != 0 {
                ShowWindow(hwnd, SW_RESTORE);
            }
            SetForegroundWindow(hwnd);
        }
        return;
    }
    register();
    let screen = system::screen_at_cursor();
    let (scale, w, h) = fit(screen);
    let (room_w, room_h) = size_of_rect(&screen.work);
    let (x, y) = (screen.work.left + ((room_w - w) / 2).max(0), screen.work.top + ((room_h - h) / 2).max(0));
    let hwnd = unsafe {
        let (class, title) = (wide(CLASS), wide("VoidPad"));
        CreateWindowExW(0, class.as_ptr(), title.as_ptr(), STYLE, x, y, w, h, null_mut(), null_mut(), instance(), null())
    };
    if hwnd.is_null() {
        return super::trouble::say("VoidPad is on, but its window could not be opened. Restarting VoidPad may help.");
    }
    let text = Text::new(scale, false);
    let mut live = Live::new(system::animations());
    let view = View::new(model, &text);
    for c in Control::ALL {
        live.switch(0, c, view.model.is_on(c), true);
    }
    let mut window = Window {
        hwnd,
        view,
        live,
        theme: system::theme(),
        text,
        background: None,
        back: None,
        tracking: false,
        ticking: false,
        a11y: None,
    };
    window.a11y = Some(a11y::Accessible::new(windows::Win32::Foundation::HWND(hwnd as _), WM_A11Y, window.snapshot()));
    let theme = window.theme;
    WINDOW.set(Some(window));
    title_bar(hwnd, &theme);
    rescale(hwnd, None);
    unsafe {
        ShowWindow(hwnd, SW_SHOWNORMAL);
        SetForegroundWindow(hwnd);
    }
}

pub fn close() {
    if let Some(hwnd) = with(|w| w.hwnd) {
        unsafe { DestroyWindow(hwnd) };
    }
}

/// Shows new facts.
pub fn set(model: Model) {
    update(|w| {
        w.view.model = model;
        None
    });
}

/// Fingers moved on the pad.
pub fn frame(f: PadFrame) {
    animate(|w, now| w.live.frame(now, f));
}

pub fn released() {
    animate(|w, now| w.live.release(now));
}

pub fn fired(g: Gesture) {
    animate(|w, now| w.live.fired(now, g));
}

fn animate(f: impl FnOnce(&mut Window, u64)) {
    let hwnd = with(|w| {
        f(w, now_ms());
        w.start_ticking()
    });
    if let Some(hwnd) = hwnd.flatten() {
        unsafe { SetTimer(hwnd, TIMER_LIVE, 15, None) };
    }
}

/// Changes something, then does everything that has to follow: layout,
/// animation, painting, screen readers, and saving.
fn update(f: impl FnOnce(&mut Window) -> Option<Change>) {
    let done = with(|w| {
        let sensitivity = w.view.model.settings.sensitivity;
        let change = f(w);
        w.view.arrange(&w.text);
        let now = now_ms();
        for c in Control::ALL {
            w.live.switch(now, c, w.view.model.is_on(c), false);
        }
        if w.view.model.settings.sensitivity != sensitivity {
            w.live.measure(now);
        }
        let events = w.a11y.as_ref().map(|a| a.update(w.snapshot()));
        (w.hwnd, change, events, w.start_ticking())
    });
    let Some((hwnd, change, events, tick)) = done else { return };
    unsafe {
        InvalidateRect(hwnd, null(), 0);
        if tick.is_some() {
            SetTimer(hwnd, TIMER_LIVE, 15, None);
        }
    }
    if let Some(events) = events {
        events.raise();
    }
    match change {
        Some(Change::Close) => close(),
        Some(c) => super::changed(c),
        None => {}
    }
}

/// Blue like the logo's, where Windows allows it (Windows 11).
fn title_bar(hwnd: HWND, t: &Theme) {
    const DEFAULT: u32 = 0xFFFF_FFFF;
    unsafe {
        let set = |id: u32, v: u32| DwmSetWindowAttribute(hwnd, id, &v as *const u32 as _, 4) >= 0;
        let custom = |c| if t.high_contrast { DEFAULT } else { gfx::colorref(c) };
        let blue = set(35, custom(t.title_bar)) && !t.high_contrast;
        set(36, custom(t.title_text));
        set(34, custom(t.title_bar));
        set(20, blue as u32); // white buttons
        // The logo is right below, so the bar does not repeat it.
        let hide = WTA_OPTIONS {
            dwFlags: if blue { WTNCA_NODRAWCAPTION | WTNCA_NODRAWICON } else { 0 },
            dwMask: WTNCA_NODRAWCAPTION | WTNCA_NODRAWICON,
        };
        SetWindowThemeAttribute(hwnd, WTA_NONCLIENT, &hide as *const _ as _, size_of::<WTA_OPTIONS>() as u32);
    }
}

/// The scale or the screen changed. `corner` is where Windows wants the window.
fn rescale(hwnd: HWND, corner: Option<POINT>) {
    let screen = system::screen_of(hwnd);
    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
    let screen = system::Screen { dpi, scale: screen.scale / screen.dpi as f32 * dpi as f32, ..screen };
    let (scale, w, h) = fit(screen);
    let changed = with(|win| {
        if win.text.scale == scale {
            return false;
        }
        win.text = Text::new(scale, false);
        win.background = None;
        true
    });
    let mut now: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetWindowRect(hwnd, &mut now) };
    let at = corner.unwrap_or(POINT { x: now.left, y: now.top });
    if size_of_rect(&now) != (w, h) || (at.x, at.y) != (now.left, now.top) {
        unsafe { SetWindowPos(hwnd, null_mut(), at.x, at.y, w, h, SWP_NOZORDER | SWP_NOACTIVATE) };
    }
    if changed == Some(true) {
        update(|_| None);
    }
}

/// Colours, contrast or animations may have changed.
fn restyle(hwnd: HWND) {
    let (theme, motion) = (system::theme(), system::animations());
    let changed = with(|w| {
        w.live.motion = motion;
        std::mem::replace(&mut w.theme, theme) != theme
    });
    if changed == Some(true) {
        title_bar(hwnd, &theme);
        unsafe { InvalidateRect(hwnd, null(), 0) };
    }
    rescale(hwnd, None);
}

// ---- Drawing -----------------------------------------------------------------------

impl Window {
    /// Returns the window if its timer has to be started.
    fn start_ticking(&mut self) -> Option<HWND> {
        let start = !self.ticking && self.live.moving(now_ms());
        self.ticking |= start;
        start.then_some(self.hwnd)
    }

    fn paint(&mut self, dc: HDC, dirty: &RECT, w: i32, h: i32) {
        let key = (self.theme, self.view.model.settings.enabled);
        if self.background.as_ref().is_none_or(|(b, k)| *k != key || (b.w, b.h) != (w, h)) {
            let Some(b) = Bitmap::new(w, h) else { return };
            paint::background(b.dc, &self.theme, self.text.scale, key.1);
            self.background = Some((b, key));
        }
        if self.back.as_ref().is_none_or(|b| (b.w, b.h) != (w, h)) {
            self.back = Bitmap::new(w, h);
        }
        let (Some((base, _)), Some(back)) = (&self.background, &self.back) else { return };
        let (dw, dh) = size_of_rect(dirty);
        let at = POINT { x: dirty.left, y: dirty.top };
        unsafe {
            let region = CreateRectRgnIndirect(dirty);
            SelectClipRgn(back.dc, region);
            DeleteObject(region);
        }
        gfx::copy(back.dc, base.dc, at, dw, dh);
        let now = now_ms();
        let look = paint::Look { view: &self.view, live: &self.live, now, theme: &self.theme, text: &self.text };
        paint::foreground(back.dc, &look);
        unsafe {
            GdiFlush();
            SelectClipRgn(back.dc, null_mut());
        }
        gfx::copy(dc, back.dc, at, dw, dh);
    }

    // ---- Screen readers ---------------------------------------------------------------

    fn snapshot(&self) -> a11y::Snapshot {
        let mut corner = POINT { x: 0, y: 0 };
        let focused = unsafe {
            ClientToScreen(self.hwnd, &mut corner);
            GetFocus() == self.hwnd
        };
        let s = self.text.scale;
        let place = |r: Rect| a11y::Rect {
            x: (corner.x as f32 + r.x * s) as f64,
            y: (corner.y as f32 + r.y * s) as f64,
            w: (r.w * s) as f64,
            h: (r.h * s) as f64,
        };
        let item = |n: Node| {
            let d = self.view.describe(n);
            let open = matches!((n, self.view.menu), (Node::Control(c), Some(m)) if m.owner == c);
            let kind = match d.role {
                Role::Switch => a11y::Kind::Switch { on: d.checked },
                Role::DropDown => a11y::Kind::Menu { value: d.value, open },
                Role::Slider => a11y::Kind::Slider {
                    value: self.view.model.settings.sensitivity as f64,
                    min: SENSITIVITY_MIN as f64,
                    max: SENSITIVITY_MAX as f64,
                    step: 1.0,
                    text: d.value,
                },
                Role::Button => a11y::Kind::Button,
                Role::MenuItem => a11y::Kind::MenuItem { chosen: d.checked },
                Role::Text => a11y::Kind::Status,
            };
            a11y::Item { id: id_of(n), name: d.name, help: d.help, kind, rect: place(d.rect), enabled: true }
        };
        a11y::Snapshot {
            title: "VoidPad".into(),
            rect: place(Rect::new(0.0, 0.0, WIDTH, HEIGHT)),
            items: self.view.nodes().into_iter().map(item).collect(),
            focus: focused.then(|| id_of(self.view.focused_node())),
        }
    }

    fn a11y_action(&mut self, id: i32, action: usize, value: f64) -> Option<Change> {
        let node = self.view.nodes().into_iter().find(|&n| id_of(n) == id)?;
        match (action, node) {
            (a11y::ACT_FOCUS, Node::Control(c)) => {
                self.view.focus = c;
                self.view.focus_visible = true;
                None
            }
            (a11y::ACT_FOCUS, Node::MenuItem(i)) => {
                self.view.menu.as_mut()?.active = Some(i);
                None
            }
            (a11y::ACT_PRESS | a11y::ACT_OPEN, Node::Control(c)) => self.view.activate(c, true),
            (a11y::ACT_PRESS, Node::MenuItem(i)) => self.view.choose(i),
            (a11y::ACT_CLOSE, _) => {
                self.view.menu = None;
                None
            }
            (a11y::ACT_SET_VALUE, Node::Control(Control::Sensitivity)) => self.view.set_sensitivity(value.round() as u8),
            _ => None,
        }
    }
}

fn id_of(n: Node) -> i32 {
    match n {
        Node::Control(c) => c.index() as i32 + 1,
        Node::Status => ID_STATUS,
        Node::MenuItem(i) => ID_MENU + i as i32,
    }
}

// ---- Input ----------------------------------------------------------------------------

fn position(lp: LPARAM) -> (i32, i32) {
    ((lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32)
}

/// In 96-DPI pixels.
fn logical(w: &Window, lp: LPARAM) -> (f32, f32) {
    let (x, y) = position(lp);
    ((x as f32 + 0.5) / w.text.scale, (y as f32 + 0.5) / w.text.scale)
}

fn key_of(vk: u16) -> Option<Key> {
    let shift = unsafe { GetKeyState(VK_SHIFT as i32) } < 0;
    Some(match vk {
        VK_TAB if shift => Key::BackTab,
        VK_TAB => Key::Tab,
        VK_RETURN => Key::Enter,
        VK_SPACE => Key::Space,
        VK_ESCAPE => Key::Escape,
        VK_LEFT => Key::Left,
        VK_RIGHT => Key::Right,
        VK_UP => Key::Up,
        VK_DOWN => Key::Down,
        VK_HOME => Key::Home,
        VK_END => Key::End,
        VK_PRIOR => Key::PageUp,
        VK_NEXT => Key::PageDown,
        _ => return None,
    })
}

fn moved(hwnd: HWND, wp: WPARAM, lp: LPARAM) {
    let mut change = None;
    let done = with(|w| {
        let (x, y) = logical(w, lp);
        // MK_LBUTTON: the release may have gone to another window.
        if w.view.sliding && wp & 0x0001 == 0 {
            w.view.cancel();
        }
        change = w.view.drag(x);
        (w.view.pointer_at(Some((x, y))), !std::mem::replace(&mut w.tracking, true))
    });
    let Some((repaint, track)) = done else { return };
    if track {
        let mut t =
            TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
        unsafe { TrackMouseEvent(&mut t) };
    }
    if change.is_some() {
        update(|_| change);
    } else if repaint {
        unsafe { InvalidateRect(hwnd, null(), 0) };
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_PAINT => {
                let mut ps: PAINTSTRUCT = std::mem::zeroed();
                let dc = BeginPaint(hwnd, &mut ps);
                let mut r: RECT = std::mem::zeroed();
                GetClientRect(hwnd, &mut r);
                if r.right > 0 && r.bottom > 0 {
                    with(|w| w.paint(dc, &ps.rcPaint, r.right, r.bottom));
                }
                EndPaint(hwnd, &ps);
                return 0;
            }
            WM_ERASEBKGND => return 1,
            WM_TIMER if wp == TIMER_LIVE => {
                let state = with(|w| {
                    let now = now_ms();
                    let more = w.live.moving(now);
                    w.ticking = more;
                    (more, w.live.switching(now), w.text.scale)
                });
                let Some((more, switching, s)) = state else { return 0 };
                if !more {
                    KillTimer(hwnd, TIMER_LIVE);
                }
                // One last time after everything came to rest, too.
                let px = |v: f32| (v * s) as i32;
                let pad = RECT { left: px(PAD.x) - 2, top: px(PAD.y) - 2, right: px(PAD.right()) + 3, bottom: px(PAD.bottom()) + 3 };
                InvalidateRect(hwnd, if more && !switching { &pad } else { null() }, 0);
                return 0;
            }
            WM_MOUSEMOVE => {
                moved(hwnd, wp, lp);
                return 0;
            }
            WM_MOUSELEAVE => {
                let repaint = with(|w| {
                    w.tracking = false;
                    w.view.pointer_at(None)
                });
                if repaint == Some(true) {
                    InvalidateRect(hwnd, null(), 0);
                }
                return 0;
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                SetCapture(hwnd);
                update(|w| {
                    let (x, y) = logical(w, lp);
                    w.view.press(x, y)
                });
                return 0;
            }
            WM_LBUTTONUP => {
                update(|w| {
                    let (x, y) = logical(w, lp);
                    w.view.release(x, y)
                });
                ReleaseCapture();
                return 0;
            }
            WM_CAPTURECHANGED => {
                update(|w| {
                    w.view.cancel();
                    None
                });
                return 0;
            }
            WM_KEYDOWN => {
                let Some(key) = key_of(wp as u16) else { return DefWindowProcW(hwnd, msg, wp, lp) };
                // Holding a key down must not switch things on and off.
                let repeat = lp & (1 << 30) != 0;
                if !(repeat && matches!(key, Key::Enter | Key::Space | Key::Escape)) {
                    update(|w| w.view.key(key));
                }
                return 0;
            }
            WM_CHAR => {
                if let Some(c) = char::from_u32(wp as u32).filter(|c| c.is_alphanumeric()) {
                    update(|w| w.view.key(Key::Char(c)));
                }
                return 0;
            }
            WM_ACTIVATE => {
                if wp & 0xFFFF == WA_INACTIVE as usize {
                    update(|w| {
                        w.view.deactivate();
                        None
                    });
                } else {
                    super::window_active();
                }
            }
            WM_SETFOCUS | WM_KILLFOCUS | WM_EXITSIZEMOVE => {
                update(|_| None);
                return 0;
            }
            WM_GETOBJECT => {
                use windows::Win32::Foundation as wf;
                let (h, w, l) = (wf::HWND(hwnd as _), wf::WPARAM(wp), wf::LPARAM(lp));
                let answer = with(|win| win.a11y.as_ref().and_then(|a| a.on_get_object(h, w, l)));
                if let Some(answer) = answer.flatten() {
                    return answer().0;
                }
            }
            WM_A11Y => {
                let (id, action) = (wp as u32 as i32, wp >> 32);
                if action == a11y::ACT_FOCUS {
                    SetFocus(hwnd);
                }
                update(|w| w.a11y_action(id, action, f64::from_bits(lp as u64)));
                return 0;
            }
            WM_DPICHANGED => {
                let r = &*(lp as *const RECT);
                rescale(hwnd, Some(POINT { x: r.left, y: r.top }));
                return 0;
            }
            WM_DISPLAYCHANGE => rescale(hwnd, None),
            WM_SETTINGCHANGE | WM_SYSCOLORCHANGE | WM_THEMECHANGED => restyle(hwnd),
            WM_DESTROY => {
                let window = WINDOW.try_with(|w| w.try_borrow_mut().ok().and_then(|mut w| w.take())).ok().flatten();
                if let Some(a) = window.and_then(|mut w| w.a11y.take()) {
                    a.destroy();
                }
                super::window_closed();
                return 0;
            }
            _ => {}
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}
