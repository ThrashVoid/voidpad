//! Draws the settings window from a `View`. Nothing here decides anything.

use super::gfx::{Align, Canvas, Text};
use crate::gesture::{Action, Gesture};
use crate::live::Live;
use crate::settings::{SENSITIVITY_MAX, SENSITIVITY_MIN};
use crate::theme::{Color, Theme, alpha, fade, mix};
use crate::view::*;
use crate::wordmark;
use windows_sys::Win32::Graphics::Gdi::HDC;
use windows_sys::Win32::UI::WindowsAndMessaging::{DI_NORMAL, DestroyIcon, DrawIconEx, HICON, IMAGE_ICON, LoadImageW};

const VERSION: &str = concat!("VoidPad ", env!("CARGO_PKG_VERSION"));
/// Where the logo is.
const ICON: Rect = Rect::new(32.0, 16.0, 40.0, 40.0);
/// The sizes in the icon file.
const ICON_SIZES: [i32; 7] = [40, 48, 64, 80, 96, 128, 256];

pub struct Look<'a> {
    pub view: &'a View,
    pub live: &'a Live,
    pub now: u64,
    pub theme: &'a Theme,
    pub text: &'a Text,
}

/// Text is drawn after the shapes, because GDI and GDI+ cannot take turns quickly.
struct Words<'a> {
    text: &'a Text,
    list: Vec<(String, f32, f32, Style, Color, Align)>,
}

impl Words<'_> {
    fn put(&mut self, s: &str, x: f32, y: f32, style: Style, c: Color, align: Align) {
        self.list.push((s.to_string(), x, y, style, c, align));
    }
    fn left(&mut self, s: &str, x: f32, y: f32, style: Style, c: Color) {
        self.put(s, x, y, style, c, Align::Left);
    }
    fn draw(self, dc: HDC) {
        for (s, x, y, style, c, align) in self.list {
            self.text.draw(dc, &s, x, y, style, c, align);
        }
    }
}

// ---- Symbols -------------------------------------------------------------------

#[derive(Clone, Copy)]
enum Way {
    Left,
    Right,
    Up,
    Down,
}

fn chevron(c: &Canvas, (x, y): (f32, f32), way: Way, s: f32, color: Color, width: f32) {
    let h = s * 0.5;
    let p = match way {
        Way::Left => [(h, -s), (-h, 0.0), (h, s)],
        Way::Right => [(-h, -s), (h, 0.0), (-h, s)],
        Way::Up => [(-s, h), (0.0, -h), (s, h)],
        Way::Down => [(-s, -h), (0.0, h), (s, -h)],
    };
    c.line(&p.map(|(px, py)| (x + px, y + py)), color, width);
}

/// The symbols for what a gesture does. `s` is about half their size.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Symbol {
    PlayPause,
    Play,
    Pause,
    Next,
    Previous,
    Speaker,
    Muted,
    Nothing,
    Tray,
}

impl Symbol {
    pub fn of(a: Option<Action>) -> Symbol {
        match a {
            Some(Action::PlayPause) => Symbol::PlayPause,
            Some(Action::Next) => Symbol::Next,
            Some(Action::Previous) => Symbol::Previous,
            Some(Action::Mute) => Symbol::Muted,
            Some(Action::VolumeUp | Action::VolumeDown) => Symbol::Speaker,
            None => Symbol::Nothing,
        }
    }
}

pub fn symbol(c: &Canvas, which: Symbol, (x, y): (f32, f32), s: f32, color: Color) {
    let bar = |bx: f32, w: f32, h: f32| c.rounded_free(Rect::new(x + bx, y - h / 2.0, w, h), 1.4, color);
    match which {
        Symbol::PlayPause => {
            c.shape(&[(x - s * 0.62, y - s * 0.45), (x - s * 0.02, y), (x - s * 0.62, y + s * 0.45)], color, 1.5);
            bar(s * 0.18, s * 0.17, s * 0.98);
            bar(s * 0.5, s * 0.17, s * 0.98);
        }
        Symbol::Play => c.shape(&[(x - s * 0.3, y - s * 0.46), (x + s * 0.44, y), (x - s * 0.3, y + s * 0.46)], color, 2.0),
        Symbol::Pause => {
            bar(-s * 0.42, s * 0.27, s * 0.96);
            bar(s * 0.15, s * 0.27, s * 0.96);
        }
        Symbol::Next | Symbol::Previous => {
            let k = if which == Symbol::Next { 1.0 } else { -1.0 };
            c.shape(&[(x - k * s * 0.42, y - s * 0.4), (x + k * s * 0.18, y), (x - k * s * 0.42, y + s * 0.4)], color, 1.6);
            let w = s * 0.17;
            bar(if k > 0.0 { s * 0.32 } else { -s * 0.32 - w }, w, s * 0.94);
        }
        Symbol::Speaker | Symbol::Muted => {
            let (x, k) = (x - s * 0.1, s / 17.0);
            let p = [(-9.0, -3.5), (-5.0, -3.5), (0.5, -8.5), (0.5, 8.5), (-5.0, 3.5), (-9.0, 3.5)];
            c.shape(&p.map(|(px, py)| (x + px * k, y + py * k)), color, 1.2);
            if which == Symbol::Speaker {
                c.arc((x + 1.5 * k, y), 5.5 * k, -48.0, 48.0, color, 1.8 * k);
                c.arc((x + 1.5 * k, y), 10.0 * k, -48.0, 48.0, color, 1.8 * k);
            } else {
                c.line(&[(x + 5.0 * k, y - 3.7 * k), (x + 12.0 * k, y + 3.7 * k)], color, 1.8 * k);
                c.line(&[(x + 12.0 * k, y - 3.7 * k), (x + 5.0 * k, y + 3.7 * k)], color, 1.8 * k);
            }
        }
        Symbol::Nothing => c.line(&[(x - s * 0.4, y), (x + s * 0.4, y)], color, 2.5),
        // Like the button in the taskbar that shows the hidden icons
        Symbol::Tray => chevron(c, (x, y), Way::Up, s * 0.5, color, 2.8),
    }
}

fn icon(dc: HDC, scale: f32, on: bool) {
    let want = ICON.w * scale;
    let size = ICON_SIZES.into_iter().min_by(|a, b| (*a as f32 - want).abs().total_cmp(&(*b as f32 - want).abs())).unwrap_or(40);
    let (cx, cy) = ICON.center();
    let at = |c: f32| (c * scale).round() as i32 - size / 2;
    unsafe {
        let id = if on { 1usize } else { 2 };
        let icon = LoadImageW(super::util::instance(), id as _, IMAGE_ICON, size, size, 0) as HICON;
        DrawIconEx(dc, at(cx), at(cy), icon, size, size, 0, std::ptr::null_mut(), DI_NORMAL);
        DestroyIcon(icon);
    }
}

// ---- What never moves -------------------------------------------------------------

/// The background and everything on it that only changes with the settings or the scale.
pub fn background(dc: HDC, t: &Theme, scale: f32, enabled: bool) {
    {
        let Some(c) = Canvas::new(dc, scale) else { return };
        c.sky(Rect::new(0.0, 0.0, WIDTH, HEIGHT), t.sky_top, t.sky_bottom);
        if !t.high_contrast {
            hill(&c, if enabled { t.hill } else { t.hill_off });
        }
        // The divider and the word next to the icon
        c.rounded(Rect::new(84.0, 24.0, 1.5, 25.0), 0.7, if t.high_contrast { t.line } else { mix(t.line, t.ink3, 0.15) });
        let k = 22.0 / wordmark::HEIGHT;
        let word = |path: &str, color: Color| c.outline(&wordmark::steps(path), (97.0, 25.5), k, &[(0.0, color)], (0.0, 0.0));
        word(wordmark::VOID, t.ink);
        word(wordmark::TILE, if enabled || t.high_contrast { t.accent } else { t.switch_line });
        word(wordmark::PAD, t.on_accent);

        // The pad and the card
        if !t.high_contrast {
            c.shadow(PAD, 16.0, t.shadow, 0.24, 14.0, 5.0);
            c.shadow(CARD, 16.0, t.shadow, 0.17, 14.0, 5.0);
        }
        if enabled {
            c.rounded_gradient(PAD, 16.0, (0.0, PAD.y), (0.0, PAD.bottom()), &[(0.0, t.pad_top), (1.0, t.pad_bottom)]);
        } else {
            c.rounded(PAD, 16.0, t.pad_off);
        }
        c.rounded(CARD, 16.0, t.card);
        c.border(CARD, 16.0, t.card_line, 1.5);
        for i in 0..Control::ROWS.len() {
            c.rect(Rect::new(CARD_X, ROW_Y + i as f32 * ROW_H, CARD_W, 1.0), t.line);
        }
    }
    icon(dc, scale, enabled);
}

fn hill(c: &Canvas, colors: [Color; 3]) {
    use wordmark::Step::*;
    let (w, h) = (WIDTH, HEIGHT);
    let steps = [
        Move((0.0, h - 22.0)),
        Curve([(140.0, h - 40.0), (300.0, h - 42.0), (470.0, h - 28.0)]),
        Curve([(640.0, h - 14.0), (780.0, h - 8.0), (w, h - 6.0)]),
        Line((w, h + 1.0)),
        Line((0.0, h + 1.0)),
    ];
    c.outline(&steps, (0.0, 0.0), 1.0, &[(0.0, colors[0]), (0.5, colors[1]), (1.0, colors[2])], (-1.0, w + 1.0));
}

// ---- Everything else ------------------------------------------------------------------

pub fn foreground(dc: HDC, look: &Look) {
    let mut words = Words { text: look.text, list: vec![] };
    {
        let Some(c) = Canvas::new(dc, look.text.scale) else { return };
        look.header(&c, &mut words);
        look.pad(&c, &mut words);
        look.card(&c, &mut words);
        look.footer(&c, &mut words);
        if look.view.menu.is_none() {
            look.focus_ring(&c);
        }
    }
    words.draw(dc);
    // The finger is on top of the pad and what is written there.
    if look.shows_fingers()
        && let Some(c) = Canvas::new(dc, look.text.scale)
    {
        look.fingers(&c);
    }
    if look.view.menu.is_some() {
        let mut words = Words { text: look.text, list: vec![] };
        if let Some(c) = Canvas::new(dc, look.text.scale) {
            look.menu(&c, &mut words);
        }
        words.draw(dc);
    }
}

impl Look<'_> {
    fn hovers(&self, c: Control) -> bool {
        self.view.hover == Some(Target::Control(c)) && !self.view.sliding
    }
    fn presses(&self, c: Control) -> bool {
        self.view.pressed == Some(Target::Control(c)) && self.hovers(c)
    }

    fn switch(&self, c: &Canvas, which: Control, x: f32, y: f32) {
        let t = self.theme;
        let k = self.live.switch_at(self.now, which);
        let hover = self.hovers(which);
        let r = Rect::new(x, y, SWITCH.0, SWITCH.1);
        if k < 1.0 {
            c.rounded(r, SWITCH.1 / 2.0, t.switch_fill);
            c.border(r, SWITCH.1 / 2.0, if hover { t.ink2 } else { t.switch_line }, 1.5);
        }
        if k > 0.0 {
            c.rounded(r, SWITCH.1 / 2.0, fade(if hover { t.accent_pressed } else { t.accent }, k));
        }
        let knob = 5.5 + k + if self.presses(which) { 1.0 } else { 0.0 };
        c.circle((x + 10.0 + (SWITCH.0 - 20.0) * k, y + SWITCH.1 / 2.0), knob, mix(t.switch_line, t.on_accent, k));
    }

    fn header(&self, c: &Canvas, w: &mut Words) {
        let (t, v, m) = (self.theme, self.view, &self.view.model);
        let on = m.settings.enabled;
        let x = WIDTH - 32.0 - SWITCH.0;
        w.put(if on { "On" } else { "Off" }, x - 12.0, 41.0, Style::Strong, t.ink, Align::Right);
        self.switch(c, Control::Power, x, 26.0);

        w.left("Hold", 32.0, HEADLINE_Y, Style::Headline, t.ink);
        let r = v.layout.rect(Control::HoldKey);
        let open = v.menu.is_some_and(|m| m.owner == Control::HoldKey);
        let down = m.held || self.presses(Control::HoldKey);
        // A key cap that goes down when the real one does
        let top = Rect::new(r.x, r.y + if down { 2.0 } else { 0.0 }, r.w, r.h - 3.0);
        let (fill, line, ink, edge) = if m.held {
            (t.accent, t.accent, t.on_accent, t.accent_pressed)
        } else if self.hovers(Control::HoldKey) || open {
            (if t.high_contrast { t.key } else { t.menu_hover }, t.accent, t.ink, t.key_edge)
        } else {
            (t.key, t.key_line, t.ink, t.key_edge)
        };
        c.rounded(Rect::new(r.x, r.y + 6.0, r.w, r.h - 6.0), 8.0, edge);
        c.rounded(top, 8.0, fill);
        c.border(top, 8.0, line, 1.0);
        w.left(m.settings.hold_key.label(), r.x + 16.0, top.y + 25.0, Style::Key, ink);
        chevron(c, (r.right() - 20.0, top.y + 20.0), Way::Down, 4.5, if m.held { ink } else { t.ink2 }, 1.8);
        w.left(m.headline_end(), v.layout.headline_end_x, HEADLINE_Y, Style::Headline, t.ink);
    }

    fn pad(&self, c: &Canvas, w: &mut Words) {
        let (t, v, m, now) = (self.theme, self.view, &self.view.model, self.now);
        let on = m.settings.enabled;
        let measuring = on && (v.sliding || self.live.measuring(now));
        let (cx, cy) = PAD.center();
        // How far the middle steps back while fingers are on the pad
        let quiet = if measuring { 1.0 } else { self.live.busy(now) * 0.6 };
        let under = if on { mix(t.pad_top, t.pad_bottom, 0.5) } else { t.pad_off };
        let off = if on { 0.0 } else { 0.55 };

        if on && !measuring {
            self.ripple(c, (cx, cy), 1.0 - quiet);
        }
        let glow = self.live.glow(now).filter(|_| on);
        if let Some((g, k)) = glow {
            self.glow(c, g, k);
        }
        if let Some((g, k)) = self.live.ring(now).filter(|_| on) {
            let r = 26.0 + 44.0 * k;
            c.ring((cx, cy), r, fade(t.accent, 0.8 * (1.0 - k)), if g == Gesture::Tap { 4.0 } else { 7.0 });
        }
        c.border(PAD, 16.0, if m.held { t.accent } else { t.pad_line }, if m.held { 2.0 } else { 1.5 });

        for g in Gesture::ALL {
            self.gesture(c, w, g, under, quiet, off, glow.filter(|x| x.0 == g).map_or(0.0, |x| x.1));
        }
        if !on {
            w.put("Gestures are off", cx, cy + 6.0, Style::Notice, t.ink, Align::Center);
        } else if measuring {
            self.measure(c, w, (cx, cy));
        }
    }

    /// The rings around the middle, as in the logo.
    fn ripple(&self, c: &Canvas, at: (f32, f32), k: f32) {
        let t = self.theme;
        if t.high_contrast || k <= 0.0 {
            return;
        }
        let (from, to) = (165.0, 341.0);
        c.arc(at, 54.0, from, to, fade(t.halo, k), 30.0);
        c.arc(at, 40.0, from, to, fade(t.ripple, k), 6.0);
        c.arc(at, 56.0, from, to, fade(t.ripple, k), 6.0);
    }

    fn glow(&self, c: &Canvas, g: Gesture, k: f32) {
        let t = self.theme;
        let (reach_x, reach_y) = (PAD.w * 0.42, PAD.h * 0.42);
        let (cx, cy) = PAD.center();
        let (from, to) = match g {
            Gesture::SwipeLeft => ((PAD.x, cy), (PAD.x + reach_x, cy)),
            Gesture::SwipeRight => ((PAD.right(), cy), (PAD.right() - reach_x, cy)),
            Gesture::SwipeUp => ((cx, PAD.y), (cx, PAD.y + reach_y)),
            _ => ((cx, PAD.bottom()), (cx, PAD.bottom() - reach_y)),
        };
        // The gradient would repeat past its end, so only fill the part it covers.
        let area = Rect::new(from.0.min(to.0), from.1.min(to.1), (from.0 - to.0).abs(), (from.1 - to.1).abs());
        let area = if area.h == 0.0 { Rect { y: PAD.y, h: PAD.h, ..area } } else { Rect { x: PAD.x, w: PAD.w, ..area } };
        let stops: Vec<(f32, Color)> = (0..=12)
            .map(|i| i as f32 / 12.0)
            .map(|x| (x, alpha(t.accent, (0.72 * k * (1.0 - x).powf(2.2) * 255.0) as u8)))
            .collect();
        c.within(area, || c.rounded_gradient(PAD, 16.0, from, to, &stops));
    }

    #[allow(clippy::too_many_arguments)]
    fn gesture(&self, c: &Canvas, w: &mut Words, g: Gesture, under: Color, quiet: f32, off: f32, glow: f32) {
        let (t, v, m) = (self.theme, self.view, &self.view.model);
        let which = Control::Gesture(g);
        let tap = matches!(g, Gesture::Tap | Gesture::TwoFingerTap);
        let hide = match (g, quiet >= 1.0) {
            (Gesture::Tap, true) => 1.0,
            (_, true) => 0.6,
            _ if tap => quiet * 0.9,
            _ => 0.0,
        };
        let dim = hide.max(off);
        if dim >= 1.0 || (g == Gesture::Tap && !m.settings.enabled) {
            return;
        }
        let r = v.layout.rect(which);
        let open = v.menu.is_some_and(|m| m.owner == which);
        if open || self.hovers(which) {
            c.rounded(r, 10.0, if self.presses(which) || open { alpha(t.plate, 0xD9) } else { t.plate });
            if t.high_contrast {
                c.border(r, 10.0, t.accent, 2.0);
            }
        }
        let nothing = g.action(&m.settings).is_none();
        let shade = |color: Color| mix(mix(color, t.on_accent, glow.min(1.0)), under, dim);
        let ink = shade(if nothing { t.ink3 } else { t.ink });
        let small = shade(t.ink2);
        let mark = shade(if nothing { t.switch_line } else { t.accent });
        let label = m.action_name(g);
        let (cx, cy) = PAD.center();
        match g {
            Gesture::SwipeLeft => {
                chevron(c, (PAD.x + 28.0, cy), Way::Left, 8.0, mark, 2.6);
                w.left(label, PAD.x + 48.0, cy + 5.0, Style::Label, ink);
            }
            Gesture::SwipeRight => {
                chevron(c, (PAD.right() - 28.0, cy), Way::Right, 8.0, mark, 2.6);
                w.put(label, PAD.right() - 48.0, cy + 5.0, Style::Label, ink, Align::Right);
            }
            Gesture::SwipeUp => {
                chevron(c, (cx, PAD.y + 26.0), Way::Up, 8.0, mark, 2.6);
                w.put(label, cx, PAD.y + 56.0, Style::Label, ink, Align::Center);
            }
            Gesture::SwipeDown => {
                chevron(c, (cx, PAD.bottom() - 26.0), Way::Down, 8.0, mark, 2.6);
                w.put(label, cx, PAD.bottom() - 46.0, Style::Label, ink, Align::Center);
            }
            Gesture::Tap => {
                c.circle((cx, cy), 26.0, mark);
                symbol(c, Symbol::of(g.action(&m.settings)), (cx + 0.5, cy), 17.0, mix(t.on_accent, under, dim * 0.7));
                w.put(label, cx, cy + 50.0, Style::Label, ink, Align::Center);
                w.put(m.gesture_name(g), cx, cy + 68.0, Style::Small, small, Align::Center);
            }
            Gesture::TwoFingerTap => {
                let x = PAD.right() - 28.0;
                let start = x - w.text.width(label, Style::Label);
                w.put(label, x, PAD.bottom() - 44.0, Style::Label, ink, Align::Right);
                w.put(m.gesture_name(g), x, PAD.bottom() - 25.0, Style::Small, small, Align::Right);
                c.circle((start - 28.0, PAD.bottom() - 46.0), 5.5, mark);
                c.circle((start - 14.0, PAD.bottom() - 53.0), 5.5, mark);
            }
        }
    }

    /// The length of a swipe at this sensitivity.
    fn measure(&self, c: &Canvas, w: &mut Words, (cx, cy): (f32, f32)) {
        let t = self.theme;
        let half = crate::gesture::GestureEngine::new(self.view.model.settings).swipe_threshold() * PAD.w / 2.0;
        c.line(&[(cx - half, cy), (cx + half, cy)], t.accent, 3.0);
        c.line(&[(cx - half, cy - 14.0), (cx - half, cy + 14.0)], t.accent, 3.0);
        self.finger(c, (cx + half, cy), 1.0);
        w.put("Swipe at least this far", cx, cy + 44.0, Style::Label, t.ink, Align::Center);
    }

    fn finger(&self, c: &Canvas, at: (f32, f32), k: f32) {
        let t = self.theme;
        c.circle(at, 13.0, fade(t.on_accent, k));
        c.circle(at, 9.0, fade(t.accent, k));
    }

    fn shows_fingers(&self) -> bool {
        let measuring = self.view.sliding || self.live.measuring(self.now);
        let any = self.live.fingers(self.now).1 > 0.0 || self.live.trail(self.now).next().is_some();
        self.view.model.settings.enabled && !measuring && any
    }

    fn fingers(&self, c: &Canvas) {
        let t = self.theme;
        // Keep the dots inside the pad.
        let inside = PAD.grow(-16.0);
        let at = |x: f32, y: f32| {
            ((PAD.x + x * PAD.w).clamp(inside.x, inside.right()), (PAD.y + y * PAD.h).clamp(inside.y, inside.bottom()))
        };
        let trail: Vec<(f32, f32)> = self.live.trail(self.now).filter(|p| p.2 > 0.0).map(|(x, y, _)| at(x, y)).collect();
        c.tail(&trail, 9.0, fade(t.accent, 0.4));
        let (points, k) = self.live.fingers(self.now);
        if k > 0.0 {
            for &(x, y) in points {
                c.circle(at(x, y), 21.0, fade(t.on_accent, k * 0.45));
            }
            for &(x, y) in points {
                self.finger(c, at(x, y), k);
            }
        }
    }

    fn card(&self, c: &Canvas, w: &mut Words) {
        let (t, v, m) = (self.theme, self.view, &self.view.model);
        w.left("Sensitivity", CARD_X, CARD.y + 28.0, Style::Body, t.ink);
        w.put(m.sensitivity_name(), CARD_X + CARD_W, CARD.y + 28.0, Style::Body, t.ink2, Align::Right);
        let k = (m.settings.sensitivity - SENSITIVITY_MIN) as f32 / (SENSITIVITY_MAX - SENSITIVITY_MIN) as f32;
        let bar = |k: f32| Rect::new(CARD_X, SLIDER_Y - 2.0, CARD_W * k, 4.0);
        c.rounded(bar(1.0), 2.0, t.track);
        if k > 0.0 {
            c.rounded(bar(k), 2.0, t.accent);
        }
        let knob = (CARD_X + CARD_W * k, SLIDER_Y);
        if !t.high_contrast {
            c.circle((knob.0, knob.1 + 1.0), 11.0, fade(t.shadow, 0.25));
        }
        c.circle(knob, 10.0, t.switch_fill);
        c.ring(knob, 9.75, if t.high_contrast { t.ink } else { t.key_line }, 0.75);
        c.circle(knob, if v.sliding || self.hovers(Control::Sensitivity) { 7.0 } else { 5.5 }, t.accent);
        if v.focus_visible && v.focus == Control::Sensitivity && v.menu.is_none() {
            c.ring(knob, 14.0, t.focus, 2.0);
        }
        w.left("Long swipes", CARD_X, CARD.y + 75.0, Style::Small, t.ink2);
        w.put("Short swipes", CARD_X + CARD_W, CARD.y + 75.0, Style::Small, t.ink2, Align::Right);

        for (i, row) in Control::ROWS.into_iter().enumerate() {
            let y = ROW_Y + i as f32 * ROW_H;
            let (title, help) = m.row_text(row);
            let room = CARD_W - SWITCH.0 - 12.0;
            w.left(title, CARD_X, y + 25.0, Style::Body, t.ink);
            let help = w.text.fit(&help, Style::Small, room);
            w.left(&help, CARD_X, y + 43.0, Style::Small, t.ink2);
            self.switch(c, row, CARD_X + CARD_W - SWITCH.0, y + 19.0);
        }
    }

    fn footer(&self, c: &Canvas, w: &mut Words) {
        let (t, v, m) = (self.theme, self.view, &self.view.model);
        let (tone, text) = m.status();
        let dot = match tone {
            Tone::Ready => t.good,
            Tone::Live => t.accent,
            Tone::Off => t.switch_line,
            Tone::Warning => t.warn,
        };
        c.circle((PAD.x + 6.0, STATUS_Y - 5.0), 4.5, dot);
        let text = w.text.fit(&text, Style::Note, PAD.w - 20.0);
        w.left(&text, PAD.x + 20.0, STATUS_Y, Style::Note, if tone == Tone::Warning { t.warn } else { t.ink2 });
        if v.shows_hint(w.text) {
            w.put(HINT, PAD.right(), STATUS_Y, Style::Note, t.ink3, Align::Right);
        }
        if v.can_use(Control::Reset) {
            if self.hovers(Control::Reset) {
                c.rounded(v.layout.rect(Control::Reset), 6.0, t.plate);
            }
            w.left(v.reset_text(), CARD_X, STATUS_Y, Style::Note, t.link);
        }
        w.put(VERSION, CARD_X + CARD_W, STATUS_Y, Style::Small, t.ink3, Align::Right);
    }

    fn focus_ring(&self, c: &Canvas) {
        let v = self.view;
        // The slider has its own ring, around the knob.
        if v.focus_visible && v.focus != Control::Sensitivity {
            let radius = if v.focus == Control::Reset { 6.0 } else { 10.0 };
            c.border(v.layout.rect(v.focus).grow(1.0), radius, self.theme.focus, 2.0);
        }
    }

    fn menu(&self, c: &Canvas, w: &mut Words) {
        let (t, v) = (self.theme, self.view);
        let Some(menu) = v.menu else { return };
        let r = v.layout.menu;
        if !t.high_contrast {
            c.shadow(r, 10.0, t.shadow, 0.36, 18.0, 8.0);
        }
        c.rounded(r, 10.0, t.menu);
        c.border(r, 10.0, t.menu_line, 1.0);
        if let Some(title) = menu_title(menu.owner, &v.model) {
            w.left(title, r.x + 16.0, r.y + 24.0, Style::Small, t.ink2);
        }
        let chosen = menu_selected(menu.owner, &v.model.settings);
        for (i, name) in menu_items(menu.owner).into_iter().enumerate() {
            let at = v.layout.menu_item(i);
            let active = menu.active == Some(i);
            let ink = if active { t.menu_hover_text } else { t.ink };
            if active {
                c.rounded(at, 7.0, t.menu_hover);
                if v.focus_visible {
                    c.border(at, 7.0, t.focus, 1.5);
                }
            }
            let y = at.center().1;
            w.left(name, r.x + 16.0, y + 5.0, if i == chosen { Style::Strong } else { Style::Body }, ink);
            if i == chosen {
                let x = r.right() - 28.0;
                let tick = if active || t.high_contrast { ink } else { t.accent };
                c.line(&[(x, y), (x + 4.0, y + 4.0), (x + 12.0, y - 5.0)], tick, 2.2);
            }
        }
    }
}
