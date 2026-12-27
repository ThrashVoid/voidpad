//! The settings window without Windows: where everything is, what it says, and
//! what a click or a key press does. All of it is plain data, so it is unit
//! tested on any OS. `app::paint` draws it and `app::ui` feeds it with input.
//!
//! Positions are in 96-DPI pixels; the window scales them for the display.

use crate::gesture::{Action, Gesture};
use crate::settings::{HoldKey, SENSITIVITY_MAX, SENSITIVITY_MIN, Settings, SwipeAction, TapAction};

pub const WIDTH: f32 = 912.0;
pub const HEIGHT: f32 = 524.0;
/// The picture of the touchpad.
pub const PAD: Rect = Rect { x: 32.0, y: 126.0, w: 512.0, h: 320.0 };
/// The settings next to it.
pub const CARD: Rect = Rect { x: 572.0, y: 126.0, w: 308.0, h: 320.0 };
/// Left edge and width of what is inside the card.
pub const CARD_X: f32 = CARD.x + 20.0;
pub const CARD_W: f32 = CARD.w - 40.0;
pub const SLIDER_Y: f32 = CARD.y + 49.0;
pub const ROW_Y: f32 = CARD.y + 86.0;
pub const ROW_H: f32 = 58.0;
/// Baseline of the line of text below the pad and the card.
pub const STATUS_Y: f32 = 474.0;
pub const HEADLINE_Y: f32 = 99.0;
pub const SWITCH: (f32, f32) = (40.0, 20.0);

const MENU_ITEM_H: f32 = 34.0;
const MENU_TITLE_H: f32 = 30.0;
const MENU_PADDING: f32 = 4.0;
const EDGE: f32 = 8.0;

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn center(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
    pub fn grow(&self, by: f32) -> Rect {
        Rect::new(self.x - by, self.y - by, self.w + by * 2.0, self.h + by * 2.0)
    }
}

/// The text sizes in use.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Style {
    Headline,
    /// "Gestures are off", across the pad.
    Notice,
    Key,
    Label,
    Strong,
    Body,
    Note,
    Small,
}

impl Style {
    pub const ALL: [Style; 8] =
        [Style::Headline, Style::Notice, Style::Key, Style::Label, Style::Strong, Style::Body, Style::Note, Style::Small];

    /// Height in 96-DPI pixels.
    pub fn size(self) -> f32 {
        match self {
            Style::Headline => 23.0,
            Style::Notice => 18.0,
            Style::Key => 16.0,
            Style::Label => 15.0,
            Style::Strong | Style::Body => 14.0,
            Style::Note => 13.0,
            Style::Small => 12.0,
        }
    }
    pub fn semibold(self) -> bool {
        matches!(self, Style::Headline | Style::Notice | Style::Key | Style::Label | Style::Strong)
    }
}

/// Measures text; the real thing asks Windows.
pub trait Measure {
    fn width(&self, text: &str, style: Style) -> f32;
}

/// Everything that can be clicked or reached with the keyboard.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Control {
    Power,
    HoldKey,
    Gesture(Gesture),
    Sensitivity,
    SwapTracks,
    FreezePointer,
    Feedback,
    Startup,
    Reset,
}

impl Control {
    /// In the order the Tab key visits them.
    pub const ALL: [Control; 14] = [
        Control::Power,
        Control::HoldKey,
        Control::Gesture(Gesture::SwipeUp),
        Control::Gesture(Gesture::SwipeLeft),
        Control::Gesture(Gesture::Tap),
        Control::Gesture(Gesture::SwipeRight),
        Control::Gesture(Gesture::SwipeDown),
        Control::Gesture(Gesture::TwoFingerTap),
        Control::Sensitivity,
        Control::SwapTracks,
        Control::FreezePointer,
        Control::Feedback,
        Control::Startup,
        Control::Reset,
    ];
    /// The rows with a switch, from top to bottom.
    pub const ROWS: [Control; 4] = [Control::SwapTracks, Control::FreezePointer, Control::Feedback, Control::Startup];

    pub fn index(self) -> usize {
        Control::ALL.iter().position(|&c| c == self).unwrap_or(0)
    }
}

/// What the window shows. The app keeps this up to date.
#[derive(Clone, PartialEq, Debug)]
pub struct Model {
    pub settings: Settings,
    /// VoidPad opens when Windows starts.
    pub startup: bool,
    /// A precision touchpad is connected.
    pub touchpad: bool,
    /// VoidPad can see the keyboard.
    pub listening: bool,
    pub held: bool,
    /// What the last gesture did, for a few seconds.
    pub result: Option<String>,
}

impl Default for Model {
    fn default() -> Self {
        Model { settings: Settings::default(), startup: false, touchpad: true, listening: true, held: false, result: None }
    }
}

impl Model {
    /// "Tap", or "Click" when there is only a mouse.
    pub fn gesture_name(&self, g: Gesture) -> &'static str {
        match (g, self.touchpad) {
            (Gesture::SwipeLeft, _) => "Swipe left",
            (Gesture::SwipeRight, _) => "Swipe right",
            (Gesture::SwipeUp, _) => "Swipe up",
            (Gesture::SwipeDown, _) => "Swipe down",
            (Gesture::Tap, true) => "Tap",
            (Gesture::Tap, false) => "Click",
            (Gesture::TwoFingerTap, true) => "Two-finger tap",
            (Gesture::TwoFingerTap, false) => "Right-click",
        }
    }
    pub fn action_name(&self, g: Gesture) -> &'static str {
        g.action(&self.settings).map_or(NOTHING, Action::label)
    }
    pub fn headline_end(&self) -> &'static str {
        if self.touchpad { "while you swipe or tap" } else { "while you swipe or click" }
    }
    pub fn sensitivity_name(&self) -> &'static str {
        match self.settings.sensitivity {
            0..=2 => "Very low",
            3..=4 => "Low",
            5..=6 => "Medium",
            7..=8 => "High",
            _ => "Very high",
        }
    }
    /// Is this switch on?
    pub fn is_on(&self, c: Control) -> bool {
        let s = &self.settings;
        match c {
            Control::Power => s.enabled,
            Control::SwapTracks => s.swap_tracks,
            Control::FreezePointer => s.freeze_pointer,
            Control::Feedback => s.show_feedback,
            Control::Startup => self.startup,
            _ => false,
        }
    }
    /// Title and explanation of a row with a switch.
    pub fn row_text(&self, c: Control) -> (&'static str, String) {
        let s = &self.settings;
        match c {
            Control::SwapTracks => {
                // Say what it means for the direction that changes tracks.
                let way = if s.swipe_x != SwipeAction::Tracks && s.swipe_y == SwipeAction::Tracks { "up" } else { "right" };
                let track = if s.swap_tracks { "previous" } else { "next" };
                ("Swap next and previous", format!("Swipe {way} for the {track} track"))
            }
            Control::FreezePointer => ("Keep the pointer still", format!("While you hold {}", s.hold_key.label())),
            Control::Feedback => ("On-screen feedback", "Shows the track or the volume".into()),
            Control::Startup => ("Start with Windows", "Opens quietly in the tray".into()),
            _ => ("", String::new()),
        }
    }

    pub fn status(&self) -> (Tone, String) {
        let key = self.settings.hold_key.label();
        if !self.listening {
            return (Tone::Warning, "VoidPad can't see the keyboard. Quit it from the tray and open it again.".into());
        }
        if !self.settings.enabled {
            return (Tone::Off, format!("VoidPad is off. Your {} works as usual.", if self.touchpad { "touchpad" } else { "mouse" }));
        }
        if let Some(r) = &self.result {
            return (if self.held { Tone::Live } else { Tone::Ready }, r.clone());
        }
        if self.held {
            return (Tone::Live, if self.touchpad { "Listening. Swipe, tap, or let go." } else { "Listening. Move the mouse, click, or let go." }.into());
        }
        if !self.touchpad {
            return (Tone::Ready, format!("No precision touchpad found. Hold {key} and move the mouse instead."));
        }
        let useful = [Gesture::SwipeRight, Gesture::SwipeUp, Gesture::Tap, Gesture::TwoFingerTap];
        match useful.into_iter().find(|g| g.action(&self.settings).is_some()) {
            Some(g) => (Tone::Ready, format!("Try it: hold {key} and {}.", lower_first(self.gesture_name(g)))),
            None => (Tone::Warning, "Nothing to do yet. Click an action on the pad to choose one.".into()),
        }
    }
}

const NOTHING: &str = "Nothing";
pub const HINT: &str = "Click an action to change it";

fn lower_first(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_lowercase().chain(c).collect())
}

/// The colour of the dot in front of the status text.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tone {
    Ready,
    Live,
    Off,
    Warning,
}

/// The open drop-down menu.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Menu {
    pub owner: Control,
    /// The item under the pointer or keyboard.
    pub active: Option<usize>,
}

fn swipe_menu_name(a: SwipeAction) -> &'static str {
    match a {
        SwipeAction::Tracks => "Previous and next track",
        SwipeAction::Volume => "Volume",
        SwipeAction::Nothing => NOTHING,
    }
}

fn tap_menu_name(a: TapAction) -> &'static str {
    match a {
        TapAction::PlayPause => Action::PlayPause.label(),
        TapAction::Mute => Action::Mute.label(),
        TapAction::Next => Action::Next.label(),
        TapAction::Previous => Action::Previous.label(),
        TapAction::Nothing => NOTHING,
    }
}

/// Does this control open a menu?
pub fn has_menu(c: Control) -> bool {
    matches!(c, Control::HoldKey | Control::Gesture(_))
}

pub fn menu_title(c: Control, m: &Model) -> Option<&'static str> {
    match c {
        Control::Gesture(Gesture::SwipeLeft | Gesture::SwipeRight) => Some("Swipe left or right"),
        Control::Gesture(Gesture::SwipeUp | Gesture::SwipeDown) => Some("Swipe up or down"),
        Control::Gesture(g) => Some(m.gesture_name(g)),
        _ => None,
    }
}

pub fn menu_items(c: Control) -> Vec<&'static str> {
    match c {
        Control::HoldKey => HoldKey::ALL.iter().map(|k| k.label()).collect(),
        Control::Gesture(Gesture::Tap | Gesture::TwoFingerTap) => TapAction::ALL.iter().map(|&a| tap_menu_name(a)).collect(),
        Control::Gesture(_) => SwipeAction::ALL.iter().map(|&a| swipe_menu_name(a)).collect(),
        _ => vec![],
    }
}

/// Which item of the menu is the current setting?
pub fn menu_selected(c: Control, s: &Settings) -> usize {
    fn at<T: PartialEq>(all: &[T], x: T) -> usize {
        all.iter().position(|a| *a == x).unwrap_or(0)
    }
    match c {
        Control::HoldKey => at(&HoldKey::ALL, s.hold_key),
        Control::Gesture(Gesture::SwipeLeft | Gesture::SwipeRight) => at(&SwipeAction::ALL, s.swipe_x),
        Control::Gesture(Gesture::SwipeUp | Gesture::SwipeDown) => at(&SwipeAction::ALL, s.swipe_y),
        Control::Gesture(Gesture::Tap) => at(&TapAction::ALL, s.tap),
        Control::Gesture(Gesture::TwoFingerTap) => at(&TapAction::ALL, s.two_finger_tap),
        _ => 0,
    }
}

fn menu_choose(c: Control, item: usize, s: &mut Settings) {
    match c {
        Control::HoldKey => s.hold_key = HoldKey::ALL[item],
        Control::Gesture(Gesture::SwipeLeft | Gesture::SwipeRight) => s.swipe_x = SwipeAction::ALL[item],
        Control::Gesture(Gesture::SwipeUp | Gesture::SwipeDown) => s.swipe_y = SwipeAction::ALL[item],
        Control::Gesture(Gesture::Tap) => s.tap = TapAction::ALL[item],
        Control::Gesture(Gesture::TwoFingerTap) => s.two_finger_tap = TapAction::ALL[item],
        _ => {}
    }
}

/// Where everything is right now. Depends on the length of the texts.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Layout {
    rects: [Rect; Control::ALL.len()],
    /// Where the headline goes on after the key.
    pub headline_end_x: f32,
    pub menu: Rect,
    pub menu_title: bool,
}

impl Layout {
    pub fn rect(&self, c: Control) -> Rect {
        self.rects[c.index()]
    }

    fn new(m: &Model, menu: Option<Menu>, reset_text: &str, w: &dyn Measure) -> Layout {
        let (cx, cy) = PAD.center();
        let mut l = Layout::default();
        for c in Control::ALL {
            l.rects[c.index()] = match c {
                Control::Power => {
                    let text = w.width(if m.settings.enabled { "On" } else { "Off" }, Style::Strong);
                    Rect::new(WIDTH - 32.0 - SWITCH.0 - 12.0 - text - 10.0, 18.0, text + 10.0 + 12.0 + SWITCH.0 + 8.0, 36.0)
                }
                Control::HoldKey => {
                    let x = 32.0 + w.width("Hold", Style::Headline) + 13.0;
                    Rect::new(x, 73.0, (w.width(m.settings.hold_key.label(), Style::Key) + 57.0).max(120.0), 41.0)
                }
                Control::Gesture(g) => {
                    let label = w.width(m.action_name(g), Style::Label);
                    match g {
                        Gesture::SwipeLeft => Rect::new(PAD.x + 10.0, cy - 20.0, label + 52.0, 40.0),
                        Gesture::SwipeRight => Rect::new(PAD.right() - 10.0 - label - 52.0, cy - 20.0, label + 52.0, 40.0),
                        Gesture::SwipeUp => Rect::new(cx - label / 2.0 - 18.0, PAD.y + 10.0, label + 36.0, 58.0),
                        Gesture::SwipeDown => Rect::new(cx - label / 2.0 - 18.0, PAD.bottom() - 68.0, label + 36.0, 58.0),
                        Gesture::Tap => Rect::new(cx - label / 2.0 - 18.0, cy - 34.0, label + 36.0, 110.0),
                        Gesture::TwoFingerTap => {
                            let inner = (label + 34.0).max(w.width(m.gesture_name(g), Style::Small));
                            Rect::new(PAD.right() - 28.0 - inner - 14.0, PAD.bottom() - 70.0, inner + 28.0, 60.0)
                        }
                    }
                }
                Control::Sensitivity => Rect::new(CARD.x + 10.0, CARD.y + 8.0, CARD.w - 20.0, 74.0),
                Control::Reset => Rect::new(CARD_X - 8.0, STATUS_Y - 18.0, w.width(reset_text, Style::Note) + 16.0, 26.0),
                row => {
                    let i = Control::ROWS.iter().position(|&r| r == row).unwrap_or(0) as f32;
                    Rect::new(CARD.x + 10.0, ROW_Y + i * ROW_H + 3.0, CARD.w - 20.0, ROW_H - 5.0)
                }
            };
        }
        l.headline_end_x = l.rect(Control::HoldKey).right() + 13.0;
        if let Some(menu) = menu {
            l.place_menu(menu.owner, m, w);
        }
        l
    }

    fn place_menu(&mut self, c: Control, m: &Model, w: &dyn Measure) {
        let items = menu_items(c);
        let title = menu_title(c, m);
        let widest = items.iter().map(|t| w.width(t, Style::Strong)).fold(0.0, f32::max);
        let wide = title.map_or(0.0, |t| w.width(t, Style::Small)).max(widest + 40.0) + 32.0;
        let wide = wide.max(180.0).ceil();
        let high = items.len() as f32 * MENU_ITEM_H + MENU_PADDING * 2.0 + if title.is_some() { MENU_TITLE_H } else { 0.0 };
        let at = self.rect(c);
        let x = match c {
            Control::Gesture(Gesture::SwipeRight | Gesture::TwoFingerTap) => at.right() - wide,
            Control::HoldKey | Control::Gesture(Gesture::SwipeLeft) => at.x,
            _ => at.center().0 - wide / 2.0,
        };
        let (below, above) = (at.bottom() + 6.0, at.y - 6.0 - high);
        let lowest = HEIGHT - EDGE - high;
        // Below if there is room, else above unless that would hide the headline.
        let y = if below <= lowest || above < HEADLINE_Y { below.min(lowest) } else { above };
        self.menu = Rect::new(x.clamp(EDGE, WIDTH - EDGE - wide), y, wide, high);
        self.menu_title = title.is_some();
    }

    pub fn menu_item(&self, i: usize) -> Rect {
        let top = self.menu.y + MENU_PADDING + if self.menu_title { MENU_TITLE_H } else { 0.0 };
        Rect::new(self.menu.x + MENU_PADDING, top + i as f32 * MENU_ITEM_H, self.menu.w - MENU_PADDING * 2.0, MENU_ITEM_H)
    }
}

/// What the pointer is on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Target {
    Control(Control),
    MenuItem(usize),
    /// The rest of an open menu.
    Menu,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Tab,
    BackTab,
    Enter,
    Space,
    Escape,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    Char(char),
}

/// What the app must do after some input.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Change {
    Settings(Settings),
    Startup(bool),
    Close,
}

/// The window's state: the model, and what the user is doing with it.
#[derive(Clone, Debug)]
pub struct View {
    pub model: Model,
    pub layout: Layout,
    pub hover: Option<Target>,
    pub pressed: Option<Target>,
    pub focus: Control,
    /// The keyboard is in use, so show what is focused.
    pub focus_visible: bool,
    pub menu: Option<Menu>,
    /// The slider knob is being dragged.
    pub sliding: bool,
    /// Settings from before the last reset, until something else changes.
    before_reset: Option<Settings>,
}

impl View {
    pub fn new(model: Model, w: &dyn Measure) -> View {
        let mut v = View {
            model,
            layout: Layout::default(),
            hover: None,
            pressed: None,
            focus: Control::Power,
            focus_visible: false,
            menu: None,
            sliding: false,
            before_reset: None,
        };
        v.arrange(w);
        v
    }

    /// Call after the model or the menu changed.
    pub fn arrange(&mut self, w: &dyn Measure) {
        if !self.can_use(self.focus) {
            self.focus = Control::Startup;
        }
        self.layout = Layout::new(&self.model, self.menu, self.reset_text(), w);
    }

    pub fn reset_text(&self) -> &'static str {
        if self.before_reset.is_some() { "Undo reset" } else { "Reset to defaults" }
    }

    /// The hint at the end of the status line gives way to longer texts.
    pub fn shows_hint(&self, w: &dyn Measure) -> bool {
        let used = 20.0 + w.width(&self.model.status().1, Style::Note);
        self.model.settings.enabled && !self.model.held && used + 24.0 + w.width(HINT, Style::Note) <= PAD.w
    }

    /// "Reset to defaults" is only there when there is something to reset.
    pub fn can_use(&self, c: Control) -> bool {
        c != Control::Reset || self.before_reset.is_some() || self.model.settings != self.model.settings.reset()
    }

    pub fn target_at(&self, x: f32, y: f32) -> Option<Target> {
        if let Some(menu) = self.menu {
            let items = menu_items(menu.owner).len();
            if let Some(i) = (0..items).find(|&i| self.layout.menu_item(i).contains(x, y)) {
                return Some(Target::MenuItem(i));
            }
            return self.layout.menu.contains(x, y).then_some(Target::Menu);
        }
        let hit = |c: &Control| self.can_use(*c) && self.layout.rect(*c).contains(x, y);
        let c = Control::ALL.into_iter().find(hit)?;
        // Only the slider itself reacts, not the words around it.
        let off_track = c == Control::Sensitivity && (y - SLIDER_Y).abs() > 16.0;
        (!off_track).then_some(Target::Control(c))
    }

    /// Returns true if something looks different now.
    pub fn pointer_at(&mut self, at: Option<(f32, f32)>) -> bool {
        let before = (self.hover, self.menu);
        self.hover = at.and_then(|(x, y)| self.target_at(x, y));
        if let (Some(menu), Some(Target::MenuItem(i))) = (&mut self.menu, self.hover) {
            menu.active = Some(i);
        }
        before != (self.hover, self.menu)
    }

    pub fn press(&mut self, x: f32, y: f32) -> Option<Change> {
        self.focus_visible = false;
        self.pointer_at(Some((x, y)));
        self.pressed = self.hover;
        if self.menu.is_some() {
            if self.hover.is_none() {
                self.menu = None; // a click elsewhere only closes the menu
            }
            return None;
        }
        if let Some(Target::Control(c)) = self.pressed {
            self.focus = c;
            if c == Control::Sensitivity {
                self.sliding = true;
                return self.slide_to(x);
            }
        }
        None
    }

    pub fn drag(&mut self, x: f32) -> Option<Change> {
        if self.sliding { self.slide_to(x) } else { None }
    }

    pub fn release(&mut self, x: f32, y: f32) -> Option<Change> {
        self.pointer_at(Some((x, y)));
        let pressed = self.pressed.take();
        if std::mem::take(&mut self.sliding) || pressed != self.hover {
            return None;
        }
        match pressed? {
            Target::Control(c) => self.activate(c, false),
            Target::MenuItem(i) => self.choose(i),
            Target::Menu => None,
        }
    }

    /// The mouse button is no longer ours, for example because the window lost it.
    pub fn cancel(&mut self) {
        self.pressed = None;
        self.sliding = false;
    }

    /// The window is no longer in front.
    pub fn deactivate(&mut self) {
        self.cancel();
        self.menu = None;
        self.hover = None;
    }

    fn slide_to(&mut self, x: f32) -> Option<Change> {
        let k = ((x - CARD_X) / CARD_W).clamp(0.0, 1.0);
        let steps = (SENSITIVITY_MAX - SENSITIVITY_MIN) as f32;
        self.set_sensitivity(SENSITIVITY_MIN + (k * steps).round() as u8)
    }

    pub fn set_sensitivity(&mut self, value: u8) -> Option<Change> {
        let sensitivity = value.clamp(SENSITIVITY_MIN, SENSITIVITY_MAX);
        self.apply(Settings { sensitivity, ..self.model.settings })
    }

    /// Stores new settings. `None` if nothing changed.
    fn apply(&mut self, s: Settings) -> Option<Change> {
        if s == self.model.settings {
            return None;
        }
        // Switching VoidPad on or off does not stand in the way of "Undo reset".
        if s != (Settings { enabled: s.enabled, ..self.model.settings }) {
            self.before_reset = None;
        }
        self.model.settings = s;
        Some(Change::Settings(s))
    }

    /// Does what a click on the control does.
    pub fn activate(&mut self, c: Control, with_keyboard: bool) -> Option<Change> {
        let mut s = self.model.settings;
        match c {
            _ if !self.can_use(c) => return None,
            Control::Power => s.enabled = !s.enabled,
            Control::SwapTracks => s.swap_tracks = !s.swap_tracks,
            Control::FreezePointer => s.freeze_pointer = !s.freeze_pointer,
            Control::Feedback => s.show_feedback = !s.show_feedback,
            Control::Startup => {
                self.model.startup = !self.model.startup;
                return Some(Change::Startup(self.model.startup));
            }
            Control::Reset => {
                if let Some(old) = self.before_reset.take() {
                    self.model.settings = Settings { enabled: s.enabled, tray_hint_seen: s.tray_hint_seen, ..old };
                } else {
                    self.model.settings = s.reset();
                    self.before_reset = Some(s);
                }
                return Some(Change::Settings(self.model.settings));
            }
            Control::HoldKey | Control::Gesture(_) => {
                self.focus = c;
                self.menu = Some(Menu { owner: c, active: with_keyboard.then(|| menu_selected(c, &s)) });
                return None;
            }
            Control::Sensitivity => return None,
        }
        self.apply(s)
    }

    /// Picks an item of the open menu.
    pub fn choose(&mut self, item: usize) -> Option<Change> {
        let owner = self.menu.take()?.owner;
        self.hover = None;
        let mut s = self.model.settings;
        if item < menu_items(owner).len() {
            menu_choose(owner, item, &mut s);
        }
        self.apply(s)
    }

    pub fn key(&mut self, key: Key) -> Option<Change> {
        if self.menu.is_some() {
            return self.menu_key(key);
        }
        match key {
            Key::Tab | Key::BackTab => {
                if std::mem::replace(&mut self.focus_visible, true) || self.focus != Control::Power {
                    self.move_focus(key == Key::Tab);
                }
                None
            }
            Key::Escape => Some(Change::Close),
            _ if self.focus == Control::Sensitivity => {
                let v = self.model.settings.sensitivity;
                self.focus_visible = true;
                match key {
                    Key::Left | Key::Down => self.set_sensitivity(v.saturating_sub(1)),
                    Key::Right | Key::Up => self.set_sensitivity(v + 1),
                    Key::PageDown => self.set_sensitivity(v.saturating_sub(3)),
                    Key::PageUp => self.set_sensitivity(v + 3),
                    Key::Home => self.set_sensitivity(SENSITIVITY_MIN),
                    Key::End => self.set_sensitivity(SENSITIVITY_MAX),
                    _ => None,
                }
            }
            Key::Enter | Key::Space => {
                self.focus_visible = true;
                self.activate(self.focus, true)
            }
            // Down opens a drop-down, as everywhere in Windows.
            Key::Down if has_menu(self.focus) => {
                self.focus_visible = true;
                self.activate(self.focus, true)
            }
            _ => None,
        }
    }

    fn move_focus(&mut self, forward: bool) {
        let n = Control::ALL.len();
        let mut i = self.focus.index();
        loop {
            i = if forward { i + 1 } else { i + n - 1 } % n;
            if self.can_use(Control::ALL[i]) {
                break;
            }
        }
        self.focus = Control::ALL[i];
    }

    fn menu_key(&mut self, key: Key) -> Option<Change> {
        let menu = self.menu.as_mut()?;
        let items = menu_items(menu.owner);
        let n = items.len();
        match key {
            Key::Escape => {
                self.menu = None;
                self.focus_visible = true;
            }
            Key::Tab | Key::BackTab => {
                self.menu = None;
                self.focus_visible = true;
                self.move_focus(key == Key::Tab);
            }
            Key::Down => menu.active = Some(menu.active.map_or(0, |i| (i + 1) % n)),
            Key::Up => menu.active = Some(menu.active.map_or(n - 1, |i| (i + n - 1) % n)),
            Key::Home | Key::PageUp => menu.active = Some(0),
            Key::End | Key::PageDown => menu.active = Some(n - 1),
            Key::Enter | Key::Space => {
                self.focus_visible = true;
                let item = menu.active?;
                return self.choose(item);
            }
            Key::Char(c) => {
                // Jump to the next item that starts with this letter.
                let start = menu.active.map_or(0, |i| i + 1);
                let is = |i: &usize| items[*i].chars().next().is_some_and(|f| f.eq_ignore_ascii_case(&c));
                menu.active = (start..start + n).map(|i| i % n).find(is).or(menu.active);
            }
            Key::Left | Key::Right => {}
        }
        None
    }
}

// ---- For screen readers --------------------------------------------------------

/// A part of the window, as a screen reader sees it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Node {
    Control(Control),
    Status,
    MenuItem(usize),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    Switch,
    DropDown,
    Slider,
    Button,
    Text,
    MenuItem,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Description {
    pub role: Role,
    pub name: String,
    pub value: String,
    pub help: String,
    /// Switched on, or the chosen item.
    pub checked: bool,
    /// What pressing it does, in one word. Empty if it cannot be pressed.
    pub action: &'static str,
    pub rect: Rect,
}

impl View {
    /// Everything there is to visit, in reading order.
    pub fn nodes(&self) -> Vec<Node> {
        let controls = Control::ALL.into_iter().filter(|&c| self.can_use(c)).map(Node::Control);
        let items = self.menu.map_or(0, |m| menu_items(m.owner).len());
        controls.chain([Node::Status]).chain((0..items).map(Node::MenuItem)).collect()
    }

    pub fn focused_node(&self) -> Node {
        match self.menu {
            Some(Menu { active: Some(i), .. }) => Node::MenuItem(i),
            _ => Node::Control(self.focus),
        }
    }

    pub fn describe(&self, n: Node) -> Description {
        let m = &self.model;
        let d = |role, name: &str, value: String, action, rect| Description {
            role,
            name: name.into(),
            value,
            help: String::new(),
            checked: false,
            action,
            rect,
        };
        match n {
            Node::Status => d(Role::Text, &m.status().1, String::new(), "", Rect::new(PAD.x, STATUS_Y - 18.0, PAD.w, 26.0)),
            Node::MenuItem(i) => {
                let owner = self.menu.map_or(Control::HoldKey, |m| m.owner);
                let name = menu_items(owner).get(i).copied().unwrap_or_default();
                Description {
                    checked: menu_selected(owner, &m.settings) == i,
                    ..d(Role::MenuItem, name, String::new(), "Choose", self.layout.menu_item(i))
                }
            }
            Node::Control(c) => {
                let at = self.layout.rect(c);
                match c {
                    Control::Power => Description { checked: m.is_on(c), ..d(Role::Switch, "Gestures", String::new(), "Switch", at) },
                    Control::HoldKey => d(Role::DropDown, "Key to hold", m.settings.hold_key.label().into(), "Open", at),
                    Control::Gesture(g) => d(Role::DropDown, m.gesture_name(g), m.action_name(g).into(), "Open", at),
                    Control::Sensitivity => {
                        let value = format!("{}, {} of {SENSITIVITY_MAX}", m.sensitivity_name(), m.settings.sensitivity);
                        Description { help: "Higher needs shorter swipes".into(), ..d(Role::Slider, "Sensitivity", value, "", at) }
                    }
                    Control::Reset => d(Role::Button, self.reset_text(), String::new(), "Press", at),
                    row => {
                        let (name, help) = m.row_text(row);
                        Description { checked: m.is_on(row), help, ..d(Role::Switch, name, String::new(), "Switch", at) }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How wide Segoe UI is, within a few percent.
    struct Ruler;
    impl Measure for Ruler {
        fn width(&self, text: &str, style: Style) -> f32 {
            let letter = |c| match c {
                'f' | 'i' | 'j' | 'l' | 'r' | 't' | 'I' | ' ' | '.' | ',' | ':' | '/' | '\'' | '-' => 0.30,
                'm' | 'w' | 'M' | 'W' => 0.86,
                _ => 0.55,
            };
            text.chars().map(letter).sum::<f32>() * style.size() * if style.semibold() { 1.03 } else { 0.97 }
        }
    }

    #[test]
    fn the_ruler_is_realistic() {
        // Measured with the real font metrics.
        for (text, style, real) in [
            ("Previous track", Style::Label, 97.6),
            ("Volume down", Style::Label, 96.0),
            ("Play / pause", Style::Label, 83.8),
            ("while you swipe or tap", Style::Headline, 238.5),
            ("Click an action to change it", Style::Note, 155.1),
            ("No precision touchpad found. Hold Caps Lock and move the mouse instead.", Style::Note, 436.3),
        ] {
            let ratio = Ruler.width(text, style) / real;
            assert!((0.94..1.10).contains(&ratio), "{text}: {ratio}");
        }
    }

    fn view_of(settings: Settings) -> View {
        View::new(Model { settings, ..Default::default() }, &Ruler)
    }
    fn view() -> View {
        view_of(Settings::default())
    }
    /// Presses and releases in the middle of something.
    fn click(v: &mut View, r: Rect) -> Option<Change> {
        let (x, y) = r.center();
        let down = v.press(x, y);
        let up = v.release(x, y);
        v.arrange(&Ruler);
        assert!(down.is_none() || up.is_none());
        down.or(up)
    }
    fn click_on(v: &mut View, c: Control) -> Option<Change> {
        click(v, v.layout.rect(c))
    }
    fn key(v: &mut View, k: Key) -> Option<Change> {
        let r = v.key(k);
        v.arrange(&Ruler);
        r
    }

    /// Every combination of what the texts on the pad depend on.
    fn many_views() -> Vec<View> {
        let mut all = vec![];
        for hold_key in HoldKey::ALL {
            for x in SwipeAction::ALL {
                for y in SwipeAction::ALL {
                    for tap in TapAction::ALL {
                        for touchpad in [true, false] {
                            let settings = Settings { hold_key, swipe_x: x, swipe_y: y, tap, two_finger_tap: tap, ..Default::default() };
                            all.push(View::new(Model { settings, touchpad, ..Default::default() }, &Ruler));
                        }
                    }
                }
            }
        }
        all
    }

    // ---- Layout ----------------------------------------------------------------

    #[test]
    fn nothing_overlaps_or_leaves_the_window() {
        let window = Rect::new(0.0, 0.0, WIDTH, HEIGHT);
        for v in many_views() {
            let rects: Vec<_> = Control::ALL.iter().map(|&c| (c, v.layout.rect(c))).collect();
            for (i, (c, r)) in rects.iter().enumerate() {
                assert!(r.w > 20.0 && r.h > 20.0, "{c:?} {r:?}");
                assert!(r.x >= window.x && r.y >= window.y && r.right() <= window.right() && r.bottom() <= window.bottom(), "{c:?} {r:?}");
                if let Control::Gesture(_) = c {
                    assert!(r.x > PAD.x && r.right() < PAD.right() && r.y > PAD.y && r.bottom() < PAD.bottom(), "{c:?} {r:?}");
                }
                for (d, q) in &rects[i + 1..] {
                    let apart = r.right() <= q.x || q.right() <= r.x || r.bottom() <= q.y || q.bottom() <= r.y;
                    assert!(apart, "{c:?} {r:?} and {d:?} {q:?} with {:?}", v.model.settings);
                }
            }
        }
    }

    #[test]
    fn menus_fit_and_leave_the_headline_readable() {
        for v in many_views() {
            for c in Control::ALL.into_iter().filter(|&c| has_menu(c)) {
                let mut v = v.clone();
                v.activate(c, false);
                v.arrange(&Ruler);
                let r = v.layout.menu;
                assert!(r.x >= EDGE && r.right() <= WIDTH - EDGE && r.bottom() <= HEIGHT - EDGE, "{c:?} {r:?}");
                assert!(r.y > HEADLINE_Y, "{c:?} {r:?}");
                let last = v.layout.menu_item(menu_items(c).len() - 1);
                assert!((last.bottom() - (r.bottom() - MENU_PADDING)).abs() < 0.01);
            }
        }
    }

    #[test]
    fn every_control_is_found_where_it_is() {
        for v in many_views() {
            for c in Control::ALL {
                let (x, y) = v.layout.rect(c).center();
                let y = if c == Control::Sensitivity { SLIDER_Y } else { y };
                assert_eq!(v.target_at(x, y), v.can_use(c).then_some(Target::Control(c)));
            }
            assert_eq!(v.target_at(5.0, 5.0), None);
            assert_eq!(v.target_at(-50.0, 9999.0), None);
        }
    }

    // ---- Mouse -------------------------------------------------------------------

    #[test]
    fn a_click_flips_a_switch() {
        let mut v = view();
        let Some(Change::Settings(s)) = click_on(&mut v, Control::Power) else { panic!() };
        assert!(!s.enabled);
        let Some(Change::Settings(s)) = click_on(&mut v, Control::SwapTracks) else { panic!() };
        assert!(s.swap_tracks && !s.enabled);
        let Some(Change::Settings(s)) = click_on(&mut v, Control::FreezePointer) else { panic!() };
        assert!(!s.freeze_pointer);
        let Some(Change::Settings(s)) = click_on(&mut v, Control::Feedback) else { panic!() };
        assert!(!s.show_feedback);
        assert_eq!(click_on(&mut v, Control::Startup), Some(Change::Startup(true)));
        assert_eq!(click_on(&mut v, Control::Startup), Some(Change::Startup(false)));
        assert!(!v.focus_visible, "no focus ring for the mouse");
    }

    #[test]
    fn moving_away_before_letting_go_cancels_a_click() {
        let mut v = view();
        let (x, y) = v.layout.rect(Control::SwapTracks).center();
        assert_eq!(v.press(x, y), None);
        assert_eq!(v.release(x, y + ROW_H), None);
        assert_eq!(v.model.settings, Settings::default());
        // Nor does letting go of a press that began elsewhere.
        assert_eq!(v.press(5.0, 5.0), None);
        assert_eq!(v.release(x, y), None);
        v.press(x, y);
        v.cancel();
        assert_eq!(v.release(x, y), None);
    }

    #[test]
    fn the_slider_follows_the_pointer() {
        let mut v = view();
        let sensitivity = |c: Option<Change>| match c {
            Some(Change::Settings(s)) => Some(s.sensitivity),
            None => None,
            other => panic!("{other:?}"),
        };
        assert_eq!(sensitivity(v.press(CARD_X, SLIDER_Y)), Some(1));
        assert_eq!(sensitivity(v.drag(CARD_X + CARD_W)), Some(10));
        assert_eq!(sensitivity(v.drag(9999.0)), None, "already there");
        assert_eq!(sensitivity(v.drag(-9999.0)), Some(1));
        assert_eq!(v.release(CARD_X + CARD_W, SLIDER_Y), None);
        assert!(!v.sliding);
        assert_eq!(sensitivity(v.drag(CARD_X + CARD_W)), None, "no longer dragging");
        // The words above and below do not react.
        assert_eq!(v.press(CARD_X + 5.0, CARD.y + 20.0), None);
        assert_eq!(v.model.settings.sensitivity, 1);
    }

    #[test]
    fn choosing_from_every_menu() {
        for c in Control::ALL.into_iter().filter(|&c| has_menu(c)) {
            for i in 0..menu_items(c).len() {
                let mut v = view();
                assert_eq!(click_on(&mut v, c), None);
                assert_eq!(v.menu.map(|m| m.owner), Some(c));
                let was = menu_selected(c, &v.model.settings);
                let item = v.layout.menu_item(i);
                let change = click(&mut v, item);
                assert!(v.menu.is_none());
                assert_eq!(menu_selected(c, &v.model.settings), i);
                assert_eq!(change.is_some(), was != i, "{c:?} {i}");
            }
        }
    }

    #[test]
    fn a_click_outside_only_closes_the_menu() {
        let mut v = view();
        click_on(&mut v, Control::HoldKey);
        let power = v.layout.rect(Control::Power);
        assert_eq!(click(&mut v, power), None);
        assert!(v.menu.is_none() && v.model.settings.enabled);
        assert!(matches!(click(&mut v, power), Some(Change::Settings(_))), "the next click works");
        // The title of a menu is not a button.
        click_on(&mut v, Control::Gesture(Gesture::Tap));
        let title = Rect::new(v.layout.menu.x, v.layout.menu.y + 2.0, v.layout.menu.w, 20.0);
        assert_eq!(click(&mut v, title), None);
        assert!(v.menu.is_some());
        v.deactivate();
        assert!(v.menu.is_none());
    }

    #[test]
    fn hovering_reports_only_real_changes() {
        let mut v = view();
        let (x, y) = v.layout.rect(Control::Startup).center();
        assert!(v.pointer_at(Some((x, y))));
        assert!(!v.pointer_at(Some((x + 1.0, y))));
        assert!(v.pointer_at(None));
        assert!(!v.pointer_at(None));
    }

    // ---- Keyboard ------------------------------------------------------------------

    #[test]
    fn tab_visits_everything_and_comes_round() {
        let mut v = view_of(Settings { sensitivity: 9, ..Default::default() });
        for c in Control::ALL {
            key(&mut v, Key::Tab);
            assert_eq!(v.focus, c);
            assert!(v.focus_visible);
        }
        key(&mut v, Key::Tab);
        assert_eq!(v.focus, Control::Power);
        key(&mut v, Key::BackTab);
        assert_eq!(v.focus, Control::Reset);
        // Without anything to reset, that stop is skipped.
        let mut v = view();
        key(&mut v, Key::BackTab);
        key(&mut v, Key::BackTab);
        assert_eq!(v.focus, Control::Startup);
    }

    #[test]
    fn tab_goes_on_from_the_last_click() {
        let mut v = view();
        click_on(&mut v, Control::SwapTracks);
        key(&mut v, Key::Tab);
        assert_eq!(v.focus, Control::FreezePointer);
    }

    #[test]
    fn everything_works_from_the_keyboard() {
        for k in [Key::Space, Key::Enter] {
            let mut v = view();
            v.focus = Control::SwapTracks;
            assert!(matches!(key(&mut v, k), Some(Change::Settings(s)) if s.swap_tracks));
            v.focus = Control::HoldKey;
            assert_eq!(key(&mut v, k), None);
            assert_eq!(v.menu.unwrap().active, Some(0), "starts at the current choice");
            key(&mut v, Key::Down);
            assert!(matches!(key(&mut v, k), Some(Change::Settings(s)) if s.hold_key == HoldKey::RightCtrl));
            assert!(v.menu.is_none());
            assert_eq!(v.focus, Control::HoldKey);
        }
        let mut v = view();
        v.focus = Control::Gesture(Gesture::Tap);
        key(&mut v, Key::Down);
        assert!(v.menu.is_some(), "Down opens a drop-down");
        key(&mut v, Key::Up);
        assert_eq!(v.menu.unwrap().active, Some(4), "and wraps around");
        key(&mut v, Key::Down);
        assert_eq!(v.menu.unwrap().active, Some(0));
        key(&mut v, Key::Char('p'));
        assert_eq!(v.menu.unwrap().active, Some(3), "Previous track");
        key(&mut v, Key::Char('P'));
        assert_eq!(v.menu.unwrap().active, Some(0), "Play / pause");
        key(&mut v, Key::Char('z'));
        assert_eq!(v.menu.unwrap().active, Some(0));
    }

    #[test]
    fn escape_closes_the_menu_first_and_the_window_second() {
        let mut v = view();
        v.focus = Control::HoldKey;
        key(&mut v, Key::Enter);
        assert_eq!(key(&mut v, Key::Escape), None);
        assert!(v.menu.is_none());
        assert_eq!(key(&mut v, Key::Escape), Some(Change::Close));
    }

    #[test]
    fn arrow_keys_move_the_slider() {
        let mut v = view();
        v.focus = Control::Sensitivity;
        let mut at = |k| {
            key(&mut v, k);
            v.model.settings.sensitivity
        };
        assert_eq!([at(Key::Right), at(Key::Up), at(Key::Left), at(Key::Down)], [6, 7, 6, 5]);
        assert_eq!([at(Key::PageUp), at(Key::PageUp), at(Key::PageUp)], [8, 10, 10]);
        assert_eq!([at(Key::PageDown), at(Key::Home), at(Key::Left), at(Key::End)], [7, 1, 1, 10]);
    }

    #[test]
    fn keys_do_nothing_strange_elsewhere() {
        for c in Control::ALL {
            for k in [Key::Left, Key::Right, Key::Up, Key::Home, Key::End, Key::PageUp, Key::Char('x')] {
                let mut v = view();
                v.focus = c;
                let change = key(&mut v, k);
                assert!(change.is_none() || c == Control::Sensitivity, "{c:?} {k:?}");
                assert!(v.menu.is_none());
            }
        }
    }

    // ---- Reset -----------------------------------------------------------------------

    #[test]
    fn reset_can_be_undone() {
        let mine = Settings { sensitivity: 9, tap: TapAction::Next, enabled: false, tray_hint_seen: true, ..Default::default() };
        let mut v = view_of(mine);
        assert_eq!(v.reset_text(), "Reset to defaults");
        let Some(Change::Settings(s)) = click_on(&mut v, Control::Reset) else { panic!() };
        assert_eq!(s, Settings { enabled: false, tray_hint_seen: true, ..Default::default() });
        assert_eq!(v.reset_text(), "Undo reset");
        // Switching VoidPad on in between is fine.
        click_on(&mut v, Control::Power);
        let Some(Change::Settings(s)) = click_on(&mut v, Control::Reset) else { panic!() };
        assert_eq!(s, Settings { enabled: true, ..mine });
        assert_eq!(v.reset_text(), "Reset to defaults");
    }

    #[test]
    fn another_change_ends_the_chance_to_undo() {
        let mut v = view_of(Settings { sensitivity: 9, ..Default::default() });
        click_on(&mut v, Control::Reset);
        assert!(v.can_use(Control::Reset));
        click_on(&mut v, Control::FreezePointer);
        assert_eq!(v.reset_text(), "Reset to defaults");
        click_on(&mut v, Control::FreezePointer);
        assert!(!v.can_use(Control::Reset), "everything is at its default");
        // The focus does not stay on something that is gone.
        let mut v = view_of(Settings { sensitivity: 9, ..Default::default() });
        v.focus = Control::Reset;
        v.model.settings.sensitivity = 5;
        v.arrange(&Ruler);
        assert_eq!(v.focus, Control::Startup);
    }

    // ---- Words --------------------------------------------------------------------------

    #[test]
    fn the_status_says_what_is_going_on() {
        let status = |f: fn(&mut Model)| {
            let mut m = Model::default();
            f(&mut m);
            m.status()
        };
        assert_eq!(status(|_| {}), (Tone::Ready, "Try it: hold Caps Lock and swipe right.".into()));
        assert_eq!(status(|m| m.held = true), (Tone::Live, "Listening. Swipe, tap, or let go.".into()));
        assert_eq!(status(|m| m.settings.enabled = false), (Tone::Off, "VoidPad is off. Your touchpad works as usual.".into()));
        assert_eq!(
            status(|m| {
                m.held = true;
                m.result = Some("Next track".into());
            }),
            (Tone::Live, "Next track".into())
        );
        assert_eq!(status(|m| m.touchpad = false).1, "No precision touchpad found. Hold Caps Lock and move the mouse instead.");
        assert_eq!(status(|m| m.listening = false).0, Tone::Warning);
        assert_eq!(status(|m| m.settings.swipe_x = SwipeAction::Nothing).1, "Try it: hold Caps Lock and swipe up.");
        let (tone, text) = status(|m| {
            (m.settings.swipe_x, m.settings.swipe_y) = (SwipeAction::Nothing, SwipeAction::Nothing);
            (m.settings.tap, m.settings.two_finger_tap) = (TapAction::Nothing, TapAction::Nothing);
        });
        assert!(tone == Tone::Warning && text.contains("Click an action"));
    }

    #[test]
    fn explanations_match_the_settings() {
        let mut m = Model::default();
        assert_eq!(m.row_text(Control::SwapTracks).1, "Swipe right for the next track");
        m.settings.swap_tracks = true;
        assert_eq!(m.row_text(Control::SwapTracks).1, "Swipe right for the previous track");
        assert_eq!(m.action_name(Gesture::SwipeRight), "Previous track");
        (m.settings.swipe_x, m.settings.swipe_y) = (SwipeAction::Volume, SwipeAction::Tracks);
        assert_eq!(m.row_text(Control::SwapTracks).1, "Swipe up for the previous track");
        assert_eq!(m.action_name(Gesture::SwipeUp), "Previous track");
        m.settings.hold_key = HoldKey::RightAlt;
        assert_eq!(m.row_text(Control::FreezePointer).1, "While you hold Right Alt");
        m.touchpad = false;
        assert_eq!((m.gesture_name(Gesture::Tap), m.gesture_name(Gesture::TwoFingerTap)), ("Click", "Right-click"));
    }

    #[test]
    fn the_hint_never_runs_into_the_status() {
        let mut v = view();
        assert!(v.shows_hint(&Ruler));
        v.model.result = Some("Next track: a very long title that goes on and on by somebody".into());
        assert!(!v.shows_hint(&Ruler));
        v.model.result = None;
        v.model.held = true;
        assert!(!v.shows_hint(&Ruler));
    }

    // ---- Screen readers -------------------------------------------------------------------

    #[test]
    fn everything_has_a_name_and_a_place() {
        for mut v in many_views() {
            v.activate(Control::Gesture(Gesture::Tap), true);
            v.arrange(&Ruler);
            let nodes = v.nodes();
            for n in &nodes {
                let d = v.describe(*n);
                assert!(!d.name.is_empty(), "{n:?}");
                assert!(d.rect.w > 0.0 && d.rect.h > 0.0, "{n:?}");
                assert_eq!(d.action.is_empty(), matches!(d.role, Role::Text | Role::Slider), "{n:?}");
                assert_eq!(d.value.is_empty(), !matches!(d.role, Role::DropDown | Role::Slider), "{n:?}");
            }
            assert!(nodes.contains(&v.focused_node()));
            let chosen = nodes.iter().filter(|n| matches!(n, Node::MenuItem(_)) && v.describe(**n).checked).count();
            assert_eq!(chosen, 1);
        }
    }

    #[test]
    fn descriptions_read_well() {
        let v = view();
        let d = v.describe(Node::Control(Control::Gesture(Gesture::SwipeUp)));
        assert_eq!((d.name.as_str(), d.value.as_str()), ("Swipe up", "Volume up"));
        let d = v.describe(Node::Control(Control::Sensitivity));
        assert_eq!(d.value, "Medium, 5 of 10");
        assert!(v.describe(Node::Control(Control::Power)).checked);
        assert_eq!(v.focused_node(), Node::Control(Control::Power));
    }
}
