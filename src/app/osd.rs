//! The pill at the bottom of the screen that shows what a gesture did. It never
//! takes the focus or a click.

use super::gfx::{Align, Bitmap, Canvas, Text};
use super::paint::{Symbol, symbol};
use super::system;
use super::util::{instance, now_ms, wide};
use crate::live::Glide;
use crate::theme::Theme;
use crate::view::{Measure, Rect, Style};
use std::cell::RefCell;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CLASS: &str = "VoidPadFeedback";
const TIMER: usize = 1;
const FADE_IN_MS: u64 = 110;
const FADE_OUT_MS: u64 = 240;

const HEIGHT: f32 = 60.0;
const VOLUME_WIDTH: f32 = 280.0;
const MAX_TEXT: f32 = 340.0;
/// Room for the shadow around the pill.
const MARGIN: f32 = 26.0;
/// Between the pill and the taskbar.
const LIFT: f32 = 36.0;

#[derive(Clone, PartialEq, Debug)]
pub struct Message {
    /// A later message with the same id replaces this one, unless it is already gone.
    pub id: u32,
    pub symbol: Symbol,
    pub title: String,
    pub detail: String,
    /// Shows a bar and a number instead of the texts.
    pub level: Option<f32>,
    pub stay_ms: u64,
}

struct Pill {
    hwnd: HWND,
    message: Option<Message>,
    picture: Option<Bitmap>,
    at: POINT,
    opacity: Glide,
    hide_at: u64,
    hiding: bool,
    /// The highest id so far.
    last_id: u32,
}

thread_local! {
    static PILL: RefCell<Option<Pill>> = const { RefCell::new(None) };
}

fn create() -> HWND {
    let class = wide(CLASS);
    unsafe {
        let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance(), lpszClassName: class.as_ptr(), ..std::mem::zeroed() };
        RegisterClassW(&wc);
        let ex = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        CreateWindowExW(ex, class.as_ptr(), null(), WS_POPUP, 0, 0, 1, 1, null_mut(), null_mut(), instance(), null())
    }
}

pub fn show(m: Message) {
    if PILL.with_borrow(|p| p.is_none()) {
        let hwnd = create();
        if hwnd.is_null() {
            return;
        }
        let pill = Pill {
            hwnd,
            message: None,
            picture: None,
            at: POINT { x: 0, y: 0 },
            opacity: Glide::at(0.0),
            hide_at: 0,
            hiding: false,
            last_id: 0,
        };
        PILL.set(Some(pill));
    }
    let screen = system::screen_at_cursor();
    let hwnd = PILL.with_borrow_mut(|p| {
        let p = p.as_mut()?;
        let now = now_ms();
        if m.id != 0 {
            let same = !p.hiding && p.message.as_ref().is_some_and(|old| old.id == m.id);
            if m.id <= p.last_id && !same {
                return None; // news about something that is no longer on the screen
            }
            p.last_id = m.id;
        }
        let picture = draw(&m, &system::theme(), screen.scale)?;
        let work = screen.work;
        p.at = POINT {
            x: work.left + (work.right - work.left - picture.w) / 2,
            y: work.bottom - ((LIFT + HEIGHT + MARGIN) * screen.scale).round() as i32,
        };
        p.picture = Some(picture);
        p.hide_at = now + m.stay_ms;
        p.message = Some(m);
        p.hiding = false;
        p.opacity.go(now, 1.0, if system::animations() { FADE_IN_MS } else { 0 });
        p.present(now);
        Some(p.hwnd)
    });
    if let Some(hwnd) = hwnd {
        unsafe {
            SetTimer(hwnd, TIMER, 15, None);
            SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
    }
}

pub fn close() {
    if let Some(p) = PILL.take() {
        unsafe { DestroyWindow(p.hwnd) };
    }
}

impl Pill {
    fn present(&self, now: u64) {
        let Some(pic) = &self.picture else { return };
        let size = SIZE { cx: pic.w, cy: pic.h };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: (self.opacity.get(now) * 255.0).round() as u8,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let zero = POINT { x: 0, y: 0 };
        unsafe { UpdateLayeredWindow(self.hwnd, null_mut(), &self.at, &size, pic.dc, &zero, 0, &blend, ULW_ALPHA) };
    }

    /// Returns what the timer should do next: how long to wait, or `None` to hide.
    fn step(&mut self) -> Option<u32> {
        let now = now_ms();
        if now >= self.hide_at && !self.hiding {
            self.hiding = true;
            self.opacity.go(now, 0.0, if system::animations() { FADE_OUT_MS } else { 0 });
        }
        self.present(now);
        if self.hiding {
            return (self.opacity.get(now) > 0.0).then_some(15);
        }
        let full = self.opacity.get(now) >= 1.0;
        Some(if full { (self.hide_at.saturating_sub(now) as u32).max(1) } else { 15 })
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER if wp == TIMER => {
            let next = PILL.with(|p| p.try_borrow_mut().ok().and_then(|mut p| p.as_mut().map(|p| p.step())));
            unsafe {
                match next {
                    Some(Some(ms)) => {
                        SetTimer(hwnd, TIMER, ms, None);
                    }
                    Some(None) => {
                        KillTimer(hwnd, TIMER);
                        ShowWindow(hwnd, SW_HIDE);
                    }
                    None => {}
                }
            }
            0
        }
        WM_NCHITTEST => HTTRANSPARENT as LRESULT,
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

/// Draws the pill with its shadow.
pub fn draw(m: &Message, t: &Theme, scale: f32) -> Option<Bitmap> {
    let text = Text::new(scale, true);
    let title = text.fit(&m.title, Style::Label, MAX_TEXT);
    let detail = text.fit(&m.detail, Style::Note, MAX_TEXT);
    let words = text.width(&title, Style::Label).max(text.width(&detail, Style::Note));
    let w = if m.level.is_some() { VOLUME_WIDTH } else { (10.0 + 40.0 + 13.0 + words + 24.0).ceil() };
    let px = |v: f32| (v * scale).ceil() as i32;
    let mut picture = Bitmap::new(px(w + MARGIN * 2.0), px(HEIGHT + MARGIN * 2.0))?;

    let pill = Rect::new(MARGIN, MARGIN, w, HEIGHT);
    let tile = Rect::new(pill.x + 10.0, pill.y + 10.0, 40.0, 40.0);
    let x = tile.right() + 13.0;
    let middle = pill.y + HEIGHT / 2.0;
    {
        let c = Canvas::see_through(&mut picture, scale)?;
        c.clear();
        if !t.high_contrast {
            c.shadow(pill, 18.0, t.shadow, 0.42, 18.0, 6.0);
        }
        c.rounded(pill, 18.0, t.pill);
        c.border(pill, 18.0, t.pill_line, if t.high_contrast { 2.0 } else { 1.5 });
        c.rounded(tile, 9.0, if m.symbol == Symbol::Muted { t.tile_muted } else { t.accent });
        symbol(&c, m.symbol, tile.center(), 17.0, t.on_accent);
        if let Some(level) = m.level {
            let bar = Rect::new(x, middle - 3.0, pill.right() - 62.0 - x, 6.0);
            c.rounded(bar, 3.0, t.track);
            if level > 0.0 {
                let fill = if m.symbol == Symbol::Muted { t.tile_muted } else { t.accent };
                c.rounded(Rect { w: (bar.w * level.min(1.0)).max(6.0), ..bar }, 3.0, fill);
            }
        }
    }
    let dc = picture.dc;
    if let Some(level) = m.level {
        let number = format!("{}", (level * 100.0).round());
        text.draw(dc, &number, pill.right() - 20.0, middle + 5.5, Style::Key, t.ink, Align::Right);
    } else if detail.is_empty() {
        text.draw(dc, &title, x, middle + 5.0, Style::Label, t.ink, Align::Left);
    } else {
        text.draw(dc, &title, x, middle - 3.0, Style::Label, t.ink, Align::Left);
        text.draw(dc, &detail, x, middle + 15.0, Style::Note, t.ink2, Align::Left);
    }
    // GDI text leaves holes in the alpha channel. The pill is solid there.
    let row = picture.w as usize;
    let (left, right) = (px(x) as usize - 2, (px(pill.right() - 18.0) as usize).min(row));
    let (top, bottom) = (px(pill.y + 4.0) as usize, px(pill.bottom() - 4.0) as usize);
    for line in picture.pixels().chunks_exact_mut(row).take(bottom).skip(top) {
        for p in &mut line[left..right] {
            *p |= 0xFF00_0000;
        }
    }
    Some(picture)
}
