//! Gesture engine. Platform independent: it only sees timestamps, touchpad
//! frames, pointer deltas, wheel deltas and clicks, and turns them into media
//! actions. Unit tested on any OS with `cargo test`.
//!
//! Distances on the touchpad are in pad widths, for x and y alike, so a
//! diagonal is a true diagonal on pads of any shape.

use crate::settings::{SENSITIVITY_MAX, SENSITIVITY_MIN, Settings, SwipeAction, TapAction};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Previous,
    Next,
    PlayPause,
    Mute,
    VolumeUp,
    VolumeDown,
}

impl Action {
    pub fn label(self) -> &'static str {
        match self {
            Action::Previous => "Previous track",
            Action::Next => "Next track",
            Action::PlayPause => "Play / pause",
            Action::Mute => "Mute",
            Action::VolumeUp => "Volume up",
            Action::VolumeDown => "Volume down",
        }
    }
}

/// Everything a hand can do on the pad while the key is held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gesture {
    SwipeLeft,
    SwipeRight,
    SwipeUp,
    SwipeDown,
    Tap,
    TwoFingerTap,
}

impl Gesture {
    pub const ALL: [Gesture; 6] =
        [Gesture::SwipeLeft, Gesture::SwipeRight, Gesture::SwipeUp, Gesture::SwipeDown, Gesture::Tap, Gesture::TwoFingerTap];

    /// What this gesture does with these settings.
    pub fn action(self, s: &Settings) -> Option<Action> {
        let swipe = |kind: SwipeAction, forward: bool| match kind {
            SwipeAction::Tracks => Some(if forward != s.swap_tracks { Action::Next } else { Action::Previous }),
            SwipeAction::Volume => Some(if forward { Action::VolumeUp } else { Action::VolumeDown }),
            SwipeAction::Nothing => None,
        };
        let tap = |kind: TapAction| match kind {
            TapAction::PlayPause => Some(Action::PlayPause),
            TapAction::Mute => Some(Action::Mute),
            TapAction::Next => Some(Action::Next),
            TapAction::Previous => Some(Action::Previous),
            TapAction::Nothing => None,
        };
        match self {
            Gesture::SwipeLeft => swipe(s.swipe_x, false),
            Gesture::SwipeRight => swipe(s.swipe_x, true),
            Gesture::SwipeUp => swipe(s.swipe_y, true),
            Gesture::SwipeDown => swipe(s.swipe_y, false),
            Gesture::Tap => tap(s.tap),
            Gesture::TwoFingerTap => tap(s.two_finger_tap),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
}

/// A gesture that was recognised, and what it should do now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fired {
    pub gesture: Gesture,
    pub action: Action,
    /// For volume: how many percent to go. 1 for everything else.
    pub steps: u32,
}

/// One finger (or thumb) on the touchpad.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Finger {
    /// Stays the same for as long as the finger touches.
    pub id: u32,
    pub x: f32,
    pub y: f32,
}

/// A picture of the pad to draw: positions are 0..=1 across and down the touchpad.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PadFrame {
    pub fingers: [(f32, f32); 5],
    pub count: usize,
    /// The track change that is coming up, and how close it is.
    pub leaning: Option<(Gesture, f32)>,
}

impl PadFrame {
    pub fn points(&self) -> &[(f32, f32)] {
        &self.fingers[..self.count.min(5)]
    }
}

const TAP_MAX_MS: u64 = 300;
/// Two fingers rarely land and lift together, so they get a little longer.
const TWO_FINGER_TAP_MAX_MS: u64 = 350;
/// A tap may roll this far, in pad widths.
const TAP_MAX_REACH: f32 = 0.04;
/// A finger that was already on the pad this long before the key went down is
/// resting there. Lifting it is not a tap.
const REST_BEFORE_HOLD_MS: u64 = 150;
/// The key may come up this much before the finger and the tap still counts.
const RELEASE_GRACE_MS: u64 = 150;
/// A finger that comes back this soon never really left (the sensor blinked).
const BLINK_MS: u64 = 40;
/// Windows' own tap-to-click arrives up to this long after the finger lifts.
const CLICK_AFTER_TAP_MS: u64 = 500;
/// The mouse needs a moment between two track changes. Fingers do not: each swipe is one.
const MOUSE_TRACK_DEBOUNCE_MS: u64 = 200;
const CLICK_DEBOUNCE_MS: u64 = 300;
/// Smaller movement than this is a resting finger or a nudged mouse, not a gesture.
const STILL_REACH: f32 = 0.02;
const NOTICE_PIXELS: f32 = 24.0;
/// A finger that has not moved for this long is only resting. The others make the gestures.
const REST_MS: u64 = 300;

const AXIS_DEADZONE: f32 = 0.025;
/// Below twice the dead zone, only a clear direction decides the axis.
const AXIS_CLEAR_RATIO: f32 = 1.5;
/// A quick flick counts at half the usual distance.
const FLICK_SPEED: f32 = 1.0; // pad widths per second
const FLICK_MIN: f32 = 0.06;
/// No touchpad frame for this long: the lift got lost.
const STROKE_TIMEOUT_MS: u64 = 250;

/// Pointer or wheel input this soon after a touchpad frame came from the pad.
const TOUCH_OWNS_POINTER_MS: u64 = 150;
/// After a two-finger scroll the wheel keeps turning on its own for a while.
const INERTIA_GAP_MS: u64 = 120;
/// It may take this long to start.
const INERTIA_START_MS: u64 = 400;
const INERTIA_MAX_MS: u64 = 2000;

const MOUSE_AXIS_DEADZONE: f32 = 12.0;
const MOUSE_IDLE_RESET_MS: u64 = 250;
const WHEEL_IDLE_RESET_MS: u64 = 400;
/// After changing track, a pause this long is needed before the next one.
const REARM_MS: u64 = 120;
const WHEEL_PER_VOLUME_STEP: i32 = 60; // half a notch, so one notch is 2 %
const WHEEL_NOTCH: i32 = 120;
const WHEEL_SIDEWAYS_TRACK: i32 = 240;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Axis {
    X,
    Y,
}

/// Which way is this heading? `None` until it is clear enough.
fn pick_axis(dx: f32, dy: f32, deadzone: f32, s: &Settings) -> Option<Axis> {
    // A direction that does nothing should not catch sloppy swipes meant for the other.
    let weight = |a: SwipeAction| if a == SwipeAction::Nothing { 0.5 } else { 1.0 };
    let (ax, ay, d) = (dx.abs() * weight(s.swipe_x), dy.abs() * weight(s.swipe_y), dx.hypot(dy));
    let clear = ax.max(ay) >= ax.min(ay) * AXIS_CLEAR_RATIO;
    if d <= deadzone || (!clear && d <= deadzone * 2.0) {
        return None;
    }
    Some(if ax >= ay { Axis::X } else { Axis::Y })
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// What is known about one finger.
#[derive(Clone, Copy, Debug)]
struct Contact {
    id: u32,
    at: (f32, f32),
    /// Movement since the last frame.
    step: (f32, f32),
    /// Smoothed, in pad widths per second.
    speed: f32,
    landed: u64,
    /// Where it was when it last stood still, and since when.
    rest: (f32, f32),
    still_since: u64,
    /// It lies on the pad and takes no part in the gesture.
    resting: bool,
}

/// The fingers that make a gesture, from landing to lifting.
#[derive(Clone, Copy, Debug)]
struct Stroke {
    start: u64,
    last: u64,
    contacts: u32,
    max_contacts: u32,
    /// The finger that leads the movement, and how far it has gone.
    lead: u32,
    moved: (f32, f32),
    /// Furthest it has been from where it started.
    reach: f32,
    axis: Option<Axis>,
    /// Smoothed speed along the axis, in pad widths per second.
    speed: f32,
    /// Where the last volume step was made, along the axis.
    volume_at: f32,
    /// It changed the track or the volume.
    swiped: bool,
    /// The pad was pressed down until it clicked.
    pressed: bool,
    can_tap: bool,
}

impl Stroke {
    /// It already did something, so lifting is not a tap as well.
    fn used(&self) -> bool {
        self.swiped || self.pressed
    }
    /// Distance along an axis. Right and up are positive.
    fn along(&self, axis: Axis) -> f32 {
        if axis == Axis::X { self.moved.0 } else { -self.moved.1 }
    }
}

/// Pointer or wheel movement that did not come from a precision touchpad.
#[derive(Clone, Copy, Debug, Default)]
struct Mouse {
    moved: (f32, f32),
    axis: Option<Axis>,
    volume_at: f32,
    last: Option<u64>,
    fired: bool,
}

#[derive(Clone, Copy, Debug, Default)]
struct Wheel {
    sum: i32,
    last: Option<u64>,
    fired: bool,
}

#[derive(Debug)]
pub struct GestureEngine {
    settings: Settings,
    holding: bool,
    hold_started: u64,
    hold_ended: Option<u64>,
    activity: bool,

    // Touchpad
    contacts: Vec<Contact>,
    last_touch: Option<u64>,
    /// Last frame of the latest touch, if that touch belongs to a hold.
    last_held_touch: Option<u64>,
    stroke: Option<Stroke>,
    /// The stroke before this one: when it ended, and whether it did something.
    previous: Option<(u64, bool)>,
    /// Windows will send a click for a tap that was already handled.
    owed_click: Option<u64>,
    last_track: Option<u64>,
    last_pad_wheel: Option<u64>,
    /// When two fingers, which may have scrolled, lifted.
    scroll_ended: Option<u64>,

    // Mouse
    last_click: Option<u64>,
    nudged: (f32, f32),
    mouse: Mouse,
    wheel_x: Wheel,
    wheel_y: Wheel,
}

impl Default for GestureEngine {
    fn default() -> Self {
        Self::new(Settings::default())
    }
}

fn within(t: u64, since: Option<u64>, ms: u64) -> bool {
    since.is_some_and(|s| t.saturating_sub(s) < ms)
}

impl GestureEngine {
    pub fn new(settings: Settings) -> Self {
        Self {
            settings,
            holding: false,
            hold_started: 0,
            hold_ended: None,
            activity: false,
            contacts: Vec::new(),
            last_touch: None,
            last_held_touch: None,
            stroke: None,
            previous: None,
            owed_click: None,
            last_track: None,
            last_pad_wheel: None,
            scroll_ended: None,
            last_click: None,
            nudged: (0.0, 0.0),
            mouse: Mouse::default(),
            wheel_x: Wheel::default(),
            wheel_y: Wheel::default(),
        }
    }

    pub fn configure(&mut self, s: Settings) {
        self.settings = s;
    }

    /// Was the touchpad or mouse used during the current or last hold? A finger
    /// that was there before, or a nudged mouse, does not count until it does something.
    pub fn had_activity(&self) -> bool {
        self.activity
    }

    pub fn hold_start(&mut self, t: u64) {
        self.holding = true;
        self.hold_started = t;
        self.hold_ended = None;
        self.activity = false;
        self.nudged = (0.0, 0.0);
        self.stroke = None;
        self.mouse = Mouse::default();
        self.wheel_x = Wheel::default();
        self.wheel_y = Wheel::default();
    }

    pub fn hold_end(&mut self, t: u64) {
        self.holding = false;
        self.hold_ended = Some(t);
        // The key often comes up a moment before the finger, so a tap or a
        // swipe that is still on its way may finish.
        if self.stroke.is_some_and(|s| s.used()) {
            self.close_stroke();
        }
    }

    /// May a stroke still act? While holding, and for a moment after.
    fn in_time(&self, t: u64) -> bool {
        self.holding || within(t, self.hold_ended, RELEASE_GRACE_MS)
    }

    // ---- Precision touchpad ------------------------------------------------

    /// One complete touchpad frame: every finger on the pad. `x` and `y` are both
    /// in pad widths; y grows downwards. `palm` says that a touch turned out to be
    /// a palm; it is no longer among the fingers.
    ///
    /// Frames must keep coming between holds too, so that fingers that were
    /// already there can be told from new ones.
    pub fn touch(&mut self, t: u64, fingers: &[Finger], palm: bool, out: &mut Vec<Fired>) {
        if fingers.iter().any(|f| !(f.x.is_finite() && f.y.is_finite())) {
            return;
        }
        if !within(t, self.last_touch, STROKE_TIMEOUT_MS) {
            // Nothing heard for a while: a lift got lost, or a finger lay still.
            self.stroke_timed_out();
        }
        self.last_touch = Some(t);
        let landed = self.follow(t, fingers);
        if let (true, Some(s)) = (palm, &mut self.stroke) {
            s.can_tap = false;
        }
        if !self.holding && (landed || !self.in_time(t)) {
            // This touch is ordinary touchpad use.
            self.close_stroke();
            if !fingers.is_empty() {
                self.last_held_touch = None;
            }
        }
        if !self.holding && self.stroke.is_none() {
            return;
        }
        if landed {
            self.settle(t);
        }
        let live = self.contacts.iter().filter(|c| !c.resting).count() as u32;
        if live == 0 {
            self.lift(t, out);
            return;
        }
        self.last_held_touch = Some(t);
        match self.stroke {
            None => self.land(t, live),
            Some(s) => {
                let s = self.track(s, t, live, out);
                self.stroke = Some(s);
            }
        }
    }

    /// Updates the contacts. Returns true if a finger landed.
    fn follow(&mut self, t: u64, fingers: &[Finger]) -> bool {
        let mut landed = false;
        let old = std::mem::take(&mut self.contacts);
        for f in fingers {
            let at = (f.x, f.y);
            let known = old.iter().find(|c| c.id == f.id);
            // An id is used again once its finger is gone, and the lift may have got lost.
            let known = known.filter(|c| !c.resting || (at.0 - c.at.0).hypot(at.1 - c.at.1) < TAP_MAX_REACH * 2.0);
            let Some(mut c) = known.copied() else {
                landed = true;
                self.contacts.push(Contact {
                    id: f.id,
                    at,
                    step: (0.0, 0.0),
                    speed: 0.0,
                    landed: t,
                    rest: at,
                    still_since: t,
                    resting: false,
                });
                continue;
            };
            c.step = (at.0 - c.at.0, at.1 - c.at.1);
            c.at = at;
            if (at.0 - c.rest.0).hypot(at.1 - c.rest.1) > STILL_REACH {
                c.rest = at;
                c.still_since = t;
                c.resting = false;
            }
            self.contacts.push(c);
        }
        landed
    }

    /// A finger landed next to others. Those that lie still are only resting,
    /// like a thumb at the edge, and the new one starts a gesture of its own.
    fn settle(&mut self, t: u64) {
        for c in &mut self.contacts {
            c.resting |= t.saturating_sub(c.still_since) >= REST_MS;
        }
        let gone = |s: Stroke| !self.contacts.iter().any(|c| !c.resting && c.landed != t && s.start <= c.landed);
        if self.stroke.is_some_and(gone) && self.contacts.iter().any(|c| c.resting) {
            self.stroke = None;
        }
    }

    /// The live finger that moves the most.
    fn fastest(&self) -> Option<&Contact> {
        self.contacts.iter().filter(|c| !c.resting).max_by(|a, b| a.speed.total_cmp(&b.speed))
    }

    fn land(&mut self, t: u64, live: u32) {
        let fingers = || self.contacts.iter().filter(|c| !c.resting);
        let since = fingers().map(|c| c.landed).min().unwrap_or(t);
        let new = fingers().all(|c| c.landed == t);
        let blink = self.previous.filter(|&(end, _)| new && t.saturating_sub(end) < BLINK_MS);
        let with_key = self.hold_started.saturating_sub(since) <= REST_BEFORE_HOLD_MS;
        // A finger that had been resting and now moves is not tapping either.
        let fresh = fingers().all(|c| c.still_since == c.landed);
        let lead = self.fastest().map_or(0, |c| c.id);
        self.activity |= with_key;
        self.stroke = Some(Stroke {
            start: since,
            last: t,
            contacts: live,
            max_contacts: live,
            lead,
            moved: (0.0, 0.0),
            reach: 0.0,
            axis: None,
            speed: 0.0,
            volume_at: 0.0,
            swiped: blink.is_some_and(|(_, used)| used),
            pressed: false,
            can_tap: with_key && fresh && blink.is_none(),
        });
    }

    fn track(&mut self, mut s: Stroke, t: u64, live: u32, out: &mut Vec<Fired>) -> Stroke {
        let dt = t.saturating_sub(s.last).max(1) as f32 / 1000.0;
        let blend = (dt / 0.03).min(1.0);
        s.last = t;
        for c in &mut self.contacts {
            c.speed += (c.step.0.hypot(c.step.1) / dt - c.speed) * blend;
        }
        // Follow one finger, and change over only when another clearly moves more.
        let lead = self.contacts.iter().find(|c| c.id == s.lead && !c.resting);
        let best = self.fastest();
        if lead.is_none() && self.contacts.iter().all(|c| c.landed == t) {
            s.can_tap = false; // the sensor mixed up its fingers
        }
        let Some(lead) = lead.filter(|l| best.is_none_or(|b| b.speed <= l.speed * 1.5)).or(best) else { return s };
        s.lead = lead.id;
        let step = lead.step;
        s.moved = (s.moved.0 + step.0, s.moved.1 + step.1);
        s.contacts = live;
        s.max_contacts = s.max_contacts.max(live);
        let d = s.moved;
        s.reach = s.reach.max(d.0.hypot(d.1));
        // Swipes with three or more fingers belong to Windows. After a press the
        // finger drags, which is not a swipe either.
        if s.max_contacts > 2 || s.pressed {
            return s;
        }
        if !s.swiped {
            // Until something happened, a clearly different direction may take over.
            let deadzone = if s.axis.is_some() { AXIS_DEADZONE * 2.0 } else { AXIS_DEADZONE };
            let axis = pick_axis(d.0, d.1, deadzone, &self.settings);
            if axis.is_some() && axis != s.axis {
                s.axis = axis;
                s.speed = 0.0;
                // Volume starts to follow from here, without a jump.
                s.volume_at = axis.map_or(0.0, |a| s.along(a));
            }
        }
        let Some(axis) = s.axis else { return s };
        let (dist, moved) = (s.along(axis), if axis == Axis::X { step.0 } else { -step.1 });
        s.speed += (moved / dt - s.speed) * blend;
        match self.swipe(axis) {
            SwipeAction::Tracks => {
                if !s.swiped && dist.abs() >= self.swipe_threshold() {
                    s.swiped = true;
                    self.fire(Self::swipe_gesture(axis, dist > 0.0), 1, out);
                }
            }
            SwipeAction::Volume if self.holding => {
                let step = self.volume_step();
                let n = ((dist - s.volume_at) / step).trunc();
                if n != 0.0 {
                    s.volume_at += n * step;
                    s.swiped = true;
                    self.volume(axis, n as i32, out);
                }
            }
            _ => {}
        }
        s
    }

    fn lift(&mut self, t: u64, out: &mut Vec<Fired>) {
        let Some(mut s) = self.stroke.take() else { return };
        if s.max_contacts >= 2 {
            self.scroll_ended = Some(t);
        }
        if !s.used() && self.in_time(t) {
            let took = t.saturating_sub(s.start);
            if let Some((axis, forward)) = self.flick(&s) {
                s.swiped = true;
                self.fire(Self::swipe_gesture(axis, forward), 1, out);
            } else if s.can_tap && s.reach < TAP_MAX_REACH {
                let tap = match s.max_contacts {
                    1 if took <= TAP_MAX_MS => Some(Gesture::Tap),
                    2 if took <= TWO_FINGER_TAP_MAX_MS => Some(Gesture::TwoFingerTap),
                    _ => None,
                };
                if let Some(tap) = tap {
                    s.pressed = true;
                    self.owed_click = Some(t);
                    self.fire(tap, 1, out);
                }
            }
        }
        self.previous = Some((t, s.used()));
    }

    /// A short but quick swipe changes the track too.
    fn flick(&self, s: &Stroke) -> Option<(Axis, bool)> {
        let axis = s.axis.filter(|&a| s.max_contacts <= 2 && self.swipe(a) == SwipeAction::Tracks)?;
        let d = s.along(axis);
        let far = d.abs() >= (self.swipe_threshold() * 0.5).max(FLICK_MIN);
        let fast = s.speed.abs() >= FLICK_SPEED && (s.speed > 0.0) == (d > 0.0);
        (far && fast).then_some((axis, d > 0.0))
    }

    fn close_stroke(&mut self) {
        if let Some(s) = self.stroke.take() {
            self.previous = Some((s.last, s.used()));
            if s.max_contacts >= 2 {
                self.scroll_ended = Some(s.last);
            }
        }
    }

    /// The pad went silent. If its fingers are still there, they are resting.
    fn stroke_timed_out(&mut self) {
        self.close_stroke();
        for c in &mut self.contacts {
            c.resting = true;
        }
    }

    /// Call every ~50 ms while holding, so a stroke whose last frame never
    /// arrived still ends.
    pub fn tick(&mut self, t: u64) {
        if self.stroke.is_some() && !within(t, self.last_touch, STROKE_TIMEOUT_MS) {
            self.stroke_timed_out();
        }
    }

    /// When a finger last touched the pad, or the mouse last moved, in this hold.
    pub fn last_use(&self) -> u64 {
        self.last_held_touch.max(self.mouse.last).max(self.wheel_x.last).max(self.wheel_y.last).unwrap_or(0)
    }

    // ---- Mouse, or a touchpad that only acts as one --------------------------

    fn touch_is_recent(&self, t: u64) -> bool {
        self.stroke.is_some() || within(t, self.last_touch, TOUCH_OWNS_POINTER_MS)
    }

    /// Was there a finger on the touchpad during the last `ms`?
    pub fn touched_within(&self, t: u64, ms: u64) -> bool {
        self.stroke.is_some() || within(t, self.last_touch, ms)
    }

    /// Pointer movement in physical pixels. `dpi_scale` is monitor DPI / 96.
    pub fn pointer_move(&mut self, t: u64, dx: i32, dy: i32, dpi_scale: f32, out: &mut Vec<Fired>) {
        if !self.holding || self.touch_is_recent(t) {
            return;
        }
        let scale = if dpi_scale > 0.0 { dpi_scale } else { 1.0 };
        let (dx, dy) = (dx as f32 / scale, dy as f32 / scale);
        self.nudged = (self.nudged.0 + dx, self.nudged.1 + dy);
        self.activity |= self.nudged.0.hypot(self.nudged.1) >= NOTICE_PIXELS;
        let mut m = self.mouse;
        let rest = if m.fired { REARM_MS } else { MOUSE_IDLE_RESET_MS };
        if !within(t, m.last, rest) {
            m = Mouse::default();
        }
        m.last = Some(t);
        if !m.fired {
            m.moved.0 += dx;
            m.moved.1 -= dy;
            if m.axis.is_none() {
                m.axis = pick_axis(m.moved.0, m.moved.1, MOUSE_AXIS_DEADZONE, &self.settings);
                m.volume_at = if m.axis == Some(Axis::Y) { m.moved.1 } else { m.moved.0 };
            }
            if let Some(axis) = m.axis {
                let dist = if axis == Axis::X { m.moved.0 } else { m.moved.1 };
                match self.swipe(axis) {
                    SwipeAction::Tracks => {
                        if dist.abs() >= self.mouse_threshold() {
                            m.fired = true;
                            self.mouse_track(t, axis, dist > 0.0, out);
                        }
                    }
                    SwipeAction::Volume => {
                        let step = self.mouse_volume_step();
                        let n = ((dist - m.volume_at) / step).trunc();
                        m.volume_at += n * step;
                        self.volume(axis, n as i32, out);
                    }
                    SwipeAction::Nothing => {}
                }
            }
        }
        self.mouse = m;
    }

    /// Wheel movement in WHEEL_DELTA units, 120 per notch. Up and right are positive.
    pub fn wheel(&mut self, t: u64, delta: i32, sideways: bool, out: &mut Vec<Fired>) {
        if !self.holding {
            return;
        }
        self.activity = true;
        if self.pad_wheel(t) {
            return;
        }
        let axis = if sideways { Axis::X } else { Axis::Y };
        let mut w = if sideways { self.wheel_x } else { self.wheel_y };
        let rest = if w.fired { REARM_MS } else { WHEEL_IDLE_RESET_MS };
        if !within(t, w.last, rest) || (w.sum != 0 && (w.sum > 0) != (delta > 0)) {
            w = Wheel { fired: w.fired && within(t, w.last, REARM_MS), ..Wheel::default() };
        }
        w.last = Some(t);
        w.sum = w.sum.saturating_add(delta);
        match self.swipe(axis) {
            SwipeAction::Tracks => {
                let need = if sideways { WHEEL_SIDEWAYS_TRACK } else { WHEEL_NOTCH };
                if w.fired {
                    w.sum = 0;
                } else if w.sum.abs() >= need {
                    let forward = w.sum > 0;
                    w.sum = 0;
                    w.fired = true;
                    self.mouse_track(t, axis, forward, out);
                }
            }
            SwipeAction::Volume => {
                let n = w.sum / WHEEL_PER_VOLUME_STEP;
                w.sum %= WHEEL_PER_VOLUME_STEP;
                self.volume(axis, n, out);
            }
            SwipeAction::Nothing => {}
        }
        if sideways {
            self.wheel_x = w;
        } else {
            self.wheel_y = w;
        }
    }

    /// Did this wheel movement start on the touchpad? Two-finger scrolling
    /// turns the wheel, and keeps turning it for a moment after the lift.
    fn pad_wheel(&mut self, t: u64) -> bool {
        let gliding = within(t, self.last_pad_wheel, INERTIA_GAP_MS) && within(t, self.last_touch, INERTIA_MAX_MS);
        // The glide may start late, but only after two fingers were there.
        let starting = within(t, self.scroll_ended, INERTIA_START_MS) && self.last_pad_wheel <= self.scroll_ended;
        let from_pad = self.touch_is_recent(t) || gliding || starting;
        if from_pad {
            self.last_pad_wheel = Some(t);
        }
        from_pad
    }

    /// A mouse button went down. Tapping or pressing the touchpad does this too;
    /// Windows reports two fingers, or the lower right corner, as the right button.
    pub fn click(&mut self, t: u64, button: Button, out: &mut Vec<Fired>) {
        if !self.holding {
            return;
        }
        self.activity = true;
        if self.take_owed_click(t) {
            return;
        }
        let on_pad = if let Some(s) = &mut self.stroke {
            // Pressing down during a swipe is not meant as a click.
            if s.swiped || s.reach >= TAP_MAX_REACH {
                return;
            }
            s.pressed = true;
            true
        } else if let Some((end, used)) = self.previous.filter(|p| within(t, Some(p.0), CLICK_AFTER_TAP_MS)) {
            // Windows saw a tap where this engine did not.
            if used {
                return;
            }
            self.previous = Some((end, true));
            true
        } else {
            false
        };
        if within(t, self.last_click, CLICK_DEBOUNCE_MS) {
            return;
        }
        self.last_click = Some(t);
        match button {
            Button::Left => self.fire(Gesture::Tap, 1, out),
            Button::Right => self.fire(Gesture::TwoFingerTap, 1, out),
            // On a touchpad this is a three-finger tap, which belongs to Windows.
            Button::Middle if !on_pad => self.fire(Gesture::Tap, 1, out),
            Button::Middle => {}
        }
    }

    fn take_owed_click(&mut self, t: u64) -> bool {
        within(t, self.owed_click.take(), CLICK_AFTER_TAP_MS)
    }

    /// Does this click belong to a gesture, even though the key was just
    /// released? If so it must not reach the app under the pointer.
    pub fn owns_click(&mut self, t: u64) -> bool {
        self.holding
            || self.take_owed_click(t)
            || (self.contacts.is_empty()
                && within(t, self.hold_ended, CLICK_AFTER_TAP_MS)
                && within(t, self.last_held_touch, CLICK_AFTER_TAP_MS))
    }

    /// Is this the tail of a scroll made during the hold? It must not scroll
    /// the page under the pointer once the key is released.
    pub fn owns_wheel(&mut self, t: u64) -> bool {
        // Fingers still on the pad after the release are scrolling the page now.
        self.holding || (self.contacts.is_empty() && self.last_held_touch.is_some() && self.pad_wheel(t))
    }

    // ---- Results -------------------------------------------------------------

    fn swipe(&self, axis: Axis) -> SwipeAction {
        if axis == Axis::X { self.settings.swipe_x } else { self.settings.swipe_y }
    }

    fn swipe_gesture(axis: Axis, forward: bool) -> Gesture {
        match (axis, forward) {
            (Axis::X, true) => Gesture::SwipeRight,
            (Axis::X, false) => Gesture::SwipeLeft,
            (Axis::Y, true) => Gesture::SwipeUp,
            (Axis::Y, false) => Gesture::SwipeDown,
        }
    }

    fn fire(&mut self, gesture: Gesture, steps: u32, out: &mut Vec<Fired>) {
        self.activity = true;
        out.extend(gesture.action(&self.settings).map(|action| Fired { gesture, action, steps }));
    }

    fn mouse_track(&mut self, t: u64, axis: Axis, forward: bool, out: &mut Vec<Fired>) {
        if !within(t, self.last_track, MOUSE_TRACK_DEBOUNCE_MS) {
            self.last_track = Some(t);
            self.fire(Self::swipe_gesture(axis, forward), 1, out);
        }
    }

    fn volume(&mut self, axis: Axis, steps: i32, out: &mut Vec<Fired>) {
        if steps != 0 {
            self.fire(Self::swipe_gesture(axis, steps > 0), steps.unsigned_abs().min(100), out);
        }
    }

    /// The track change that the current swipe is heading for, and how close it is (0..=1).
    pub fn leaning(&self) -> Option<(Gesture, f32)> {
        let (axis, dist, need) = if let Some(s) = self.stroke.filter(|s| s.max_contacts <= 2) {
            let axis = s.axis?;
            (axis, s.along(axis), self.swipe_threshold())
        } else {
            let axis = self.mouse.axis.filter(|_| self.holding)?;
            (axis, if axis == Axis::X { self.mouse.moved.0 } else { self.mouse.moved.1 }, self.mouse_threshold())
        };
        let tracks = self.swipe(axis) == SwipeAction::Tracks;
        tracks.then(|| (Self::swipe_gesture(axis, dist > 0.0), (dist.abs() / need).min(1.0)))
    }

    // ---- Distances -----------------------------------------------------------

    fn sensitivity(&self) -> f32 {
        let s = self.settings.sensitivity.clamp(SENSITIVITY_MIN, SENSITIVITY_MAX);
        (s - SENSITIVITY_MIN) as f32 / (SENSITIVITY_MAX - SENSITIVITY_MIN) as f32
    }
    /// How far a swipe must go to change track, in pad widths.
    pub fn swipe_threshold(&self) -> f32 {
        lerp(0.32, 0.08, self.sensitivity())
    }
    /// How far a swipe goes per percent of volume, in pad widths.
    pub fn volume_step(&self) -> f32 {
        lerp(0.026, 0.008, self.sensitivity())
    }
    /// Mouse movement needed to change track, in 96-DPI pixels.
    pub fn mouse_threshold(&self) -> f32 {
        lerp(320.0, 70.0, self.sensitivity())
    }
    pub fn mouse_volume_step(&self) -> f32 {
        lerp(35.0, 10.0, self.sensitivity())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Gesture::*;

    fn finger(id: u32, x: f32, y: f32) -> Finger {
        Finger { id, x, y }
    }

    /// A hand on a touchpad (or mouse), with a clock.
    struct Hand {
        e: GestureEngine,
        t: u64,
        out: Vec<Fired>,
    }

    impl Hand {
        fn new(s: Settings) -> Hand {
            Hand { e: GestureEngine::new(s), t: 10_000, out: vec![] }
        }
        /// Default settings, with the key already held for a while.
        fn holding() -> Hand {
            let mut h = Hand::new(Settings::default());
            h.press();
            h.wait(400);
            h
        }
        fn wait(&mut self, ms: u64) -> &mut Self {
            self.t += ms;
            self
        }
        fn press(&mut self) -> &mut Self {
            self.e.hold_start(self.t);
            self
        }
        fn release(&mut self) -> &mut Self {
            self.e.hold_end(self.t);
            self
        }
        /// One frame with fingers that keep their distance, then 8 ms pass.
        fn frame(&mut self, fingers: u32, x: f32, y: f32) -> &mut Self {
            let f: Vec<_> = (0..fingers).map(|id| Finger { id, x: x + id as f32 * 0.15, y }).collect();
            self.fingers(&f)
        }
        fn fingers(&mut self, f: &[Finger]) -> &mut Self {
            self.e.touch(self.t, f, false, &mut self.out);
            self.wait(8)
        }
        fn stay(&mut self, f: &[Finger], ms: u64) -> &mut Self {
            for _ in 0..ms / 8 {
                self.fingers(f);
            }
            self
        }
        fn lift(&mut self) -> &mut Self {
            self.frame(0, 0.0, 0.0)
        }
        fn rest(&mut self, fingers: u32, x: f32, y: f32, ms: u64) -> &mut Self {
            for _ in 0..ms / 8 {
                self.frame(fingers, x, y);
            }
            self
        }
        fn slide(&mut self, fingers: u32, from: (f32, f32), to: (f32, f32), ms: u64) -> &mut Self {
            let n = (ms / 8).max(1);
            for i in 0..=n {
                let k = i as f32 / n as f32;
                self.frame(fingers, lerp(from.0, to.0, k), lerp(from.1, to.1, k));
            }
            self
        }
        fn tap(&mut self, fingers: u32) -> &mut Self {
            self.rest(fingers, 0.5, 0.3, 80).lift()
        }
        fn click(&mut self, b: Button) -> &mut Self {
            self.e.click(self.t, b, &mut self.out);
            self
        }
        /// Moves the mouse in 10 px steps, 8 ms apart.
        fn mouse(&mut self, dx: i32, dy: i32) -> &mut Self {
            let n = (dx.abs().max(dy.abs()) / 10).max(1);
            for _ in 0..n {
                self.e.pointer_move(self.t, dx / n, dy / n, 1.0, &mut self.out);
                self.wait(8);
            }
            self
        }
        fn wheel(&mut self, delta: i32, sideways: bool) -> &mut Self {
            self.e.wheel(self.t, delta, sideways, &mut self.out);
            self
        }
        /// What happened since the last call.
        fn did(&mut self) -> Vec<Gesture> {
            std::mem::take(&mut self.out).iter().map(|f| f.gesture).collect()
        }
        /// Net volume change in percent since the last call.
        fn volume(&mut self) -> i32 {
            let sign = |f: &Fired| match f.action {
                Action::VolumeUp => f.steps as i32,
                Action::VolumeDown => -(f.steps as i32),
                other => panic!("expected only volume, got {other:?}"),
            };
            std::mem::take(&mut self.out).iter().map(sign).sum()
        }
    }

    // ---- What gestures do ------------------------------------------------------

    #[test]
    fn default_actions() {
        let s = Settings::default();
        let all: Vec<_> = Gesture::ALL.iter().map(|g| g.action(&s).unwrap()).collect();
        assert_eq!(
            all,
            [Action::Previous, Action::Next, Action::VolumeUp, Action::VolumeDown, Action::PlayPause, Action::Mute]
        );
    }

    #[test]
    fn actions_follow_the_settings() {
        let s = Settings {
            swipe_x: SwipeAction::Volume,
            swipe_y: SwipeAction::Tracks,
            tap: TapAction::Next,
            two_finger_tap: TapAction::Nothing,
            ..Default::default()
        };
        assert_eq!(SwipeRight.action(&s), Some(Action::VolumeUp));
        assert_eq!(SwipeLeft.action(&s), Some(Action::VolumeDown));
        assert_eq!(SwipeUp.action(&s), Some(Action::Next));
        assert_eq!(SwipeDown.action(&s), Some(Action::Previous));
        assert_eq!(Tap.action(&s), Some(Action::Next));
        assert_eq!(TwoFingerTap.action(&s), None);
        // Swapping turns the tracks around, never the volume.
        let s = Settings { swap_tracks: true, ..s };
        assert_eq!(SwipeUp.action(&s), Some(Action::Previous));
        assert_eq!(SwipeRight.action(&s), Some(Action::VolumeUp));
    }

    // ---- Swipes ------------------------------------------------------------------

    #[test]
    fn a_swipe_changes_track_once_however_long_it_is() {
        for fingers in [1, 2] {
            let mut h = Hand::holding();
            h.slide(fingers, (0.1, 0.3), (0.9, 0.32), 240).lift();
            assert_eq!(h.did(), [SwipeRight]);
            h.wait(300).slide(fingers, (0.8, 0.3), (0.3, 0.3), 160).lift();
            assert_eq!(h.did(), [SwipeLeft]);
        }
    }

    #[test]
    fn swiping_back_without_lifting_does_not_undo() {
        let mut h = Hand::holding();
        h.slide(1, (0.3, 0.3), (0.8, 0.3), 200).slide(1, (0.8, 0.3), (0.2, 0.3), 200).lift();
        assert_eq!(h.did(), [SwipeRight]);
    }

    #[test]
    fn a_short_slow_swipe_does_nothing() {
        let mut h = Hand::holding();
        h.slide(1, (0.4, 0.3), (0.55, 0.3), 400).lift();
        assert!(h.did().is_empty());
    }

    #[test]
    fn a_short_quick_flick_counts() {
        let mut h = Hand::holding();
        h.slide(1, (0.4, 0.3), (0.55, 0.3), 80).lift();
        assert_eq!(h.did(), [SwipeRight]);
        // But not when the finger stops before lifting.
        h.wait(300).slide(1, (0.4, 0.3), (0.55, 0.3), 80).rest(1, 0.55, 0.3, 120).lift();
        assert!(h.did().is_empty());
    }

    #[test]
    fn swipes_work_from_a_finger_that_was_already_moving() {
        let mut h = Hand::new(Settings::default());
        h.slide(1, (0.1, 0.3), (0.3, 0.3), 160).press().slide(1, (0.3, 0.3), (0.7, 0.3), 200);
        assert_eq!(h.did(), [SwipeRight]);
    }

    #[test]
    fn a_diagonal_goes_to_the_stronger_direction() {
        let mut h = Hand::holding();
        h.slide(1, (0.2, 0.2), (0.7, 0.45), 240).lift();
        assert_eq!(h.did(), [SwipeRight]);
        h.wait(300).slide(1, (0.4, 0.5), (0.52, 0.1), 240).lift();
        assert!(h.volume() > 5);
    }

    #[test]
    fn an_unused_direction_does_not_catch_sloppy_swipes() {
        let mut h = Hand::new(Settings { swipe_y: SwipeAction::Nothing, ..Default::default() });
        // More vertical than horizontal, but only horizontal does anything.
        h.press().slide(1, (0.2, 0.1), (0.55, 0.5), 240).lift();
        assert_eq!(h.did(), [SwipeRight]);
        h.wait(300).slide(1, (0.5, 0.1), (0.52, 0.6), 240).lift();
        assert!(h.did().is_empty());
    }

    #[test]
    fn three_or_more_fingers_belong_to_windows() {
        for fingers in 3..=5 {
            let mut h = Hand::holding();
            h.slide(fingers, (0.2, 0.3), (0.8, 0.3), 200).lift().tap(fingers);
            assert!(h.did().is_empty());
            // Fingers rarely land or lift all at once.
            h.wait(300).frame(1, 0.3, 0.3).frame(fingers, 0.4, 0.3).slide(fingers, (0.4, 0.3), (0.8, 0.3), 200);
            h.slide(2, (0.7, 0.3), (0.3, 0.3), 100).lift();
            assert!(h.did().is_empty());
        }
    }

    #[test]
    fn a_finger_landing_or_lifting_is_not_a_swipe() {
        let mut h = Hand::holding();
        let (a, b) = (finger(0, 0.2, 0.3), finger(1, 0.8, 0.3));
        h.stay(&[a], 24).stay(&[a, b], 400).stay(&[b], 24).lift();
        assert!(h.did().is_empty());
        // One finger goes and another comes in the very same frame.
        h.wait(300).stay(&[a], 320).stay(&[b], 40).lift().wait(300).stay(&[a], 80).stay(&[b], 40).lift();
        assert!(h.did().is_empty());
    }

    #[test]
    fn a_swipe_survives_a_finger_joining_it() {
        let mut h = Hand::holding();
        h.slide(1, (0.2, 0.3), (0.32, 0.3), 80).slide(2, (0.5, 0.3), (0.62, 0.3), 80).lift();
        assert_eq!(h.did(), [SwipeRight]);
    }

    #[test]
    fn a_blinking_sensor_does_not_double_the_action() {
        let mut h = Hand::holding();
        h.slide(1, (0.2, 0.3), (0.6, 0.3), 200).lift().slide(1, (0.6, 0.3), (0.95, 0.3), 250).lift();
        assert_eq!(h.did(), [SwipeRight]);
        h.wait(300).tap(1).tap(1);
        assert_eq!(h.did(), [Tap], "8 ms apart is one tap");
    }

    #[test]
    fn every_flick_counts() {
        let mut h = Hand::holding();
        for _ in 0..3 {
            h.slide(1, (0.2, 0.3), (0.5, 0.3), 80).lift().wait(60);
        }
        assert_eq!(h.did(), [SwipeRight, SwipeRight, SwipeRight]);
    }

    #[test]
    fn a_thumb_resting_on_the_pad_is_ignored() {
        let thumb = finger(7, 0.45, 0.55);
        for landed_before in [0, 1000] {
            let mut h = Hand::new(Settings::default());
            h.stay(&[thumb], landed_before).press().stay(&[thumb], 400);
            assert!(!h.e.had_activity() || landed_before == 0);
            // A relaxed swipe with the index finger.
            for i in 0..=50 {
                h.fingers(&[thumb, finger(1, 0.3 + 0.3 * i as f32 / 50.0, 0.2)]);
            }
            h.stay(&[thumb], 80);
            assert_eq!(h.did(), [SwipeRight]);
            h.stay(&[thumb, finger(2, 0.6, 0.3)], 80).stay(&[thumb], 200);
            assert_eq!(h.did(), [Tap]);
            h.stay(&[thumb, finger(2, 0.6, 0.3), finger(3, 0.75, 0.3)], 80).stay(&[thumb], 200).lift();
            assert_eq!(h.did(), [TwoFingerTap]);
        }
        // Landing together works as well.
        let mut h = Hand::holding();
        for i in 0..=50 {
            h.fingers(&[thumb, finger(1, 0.3 + 0.3 * i as f32 / 50.0, 0.2)]);
        }
        h.lift();
        assert_eq!(h.did(), [SwipeRight]);
    }

    #[test]
    fn a_resting_finger_that_moves_makes_a_swipe() {
        let mut h = Hand::holding();
        h.rest(1, 0.2, 0.3, 600).slide(1, (0.2, 0.3), (0.6, 0.3), 200).lift();
        assert_eq!(h.did(), [SwipeRight]);
        let mut h = Hand::new(Settings::default());
        h.rest(1, 0.2, 0.3, 600).press().rest(1, 0.2, 0.3, 300).slide(1, (0.2, 0.3), (0.6, 0.3), 200).lift();
        assert_eq!(h.did(), [SwipeRight]);
    }

    #[test]
    fn a_wobble_at_the_start_does_not_spoil_a_swipe() {
        let mut h = Hand::holding();
        h.slide(1, (0.2, 0.28), (0.2, 0.31), 32).slide(1, (0.2, 0.31), (0.75, 0.32), 160).lift();
        assert_eq!(h.did(), [SwipeRight]);
        h.wait(300).slide(1, (0.2, 0.3), (0.23, 0.3), 32).slide(1, (0.23, 0.3), (0.24, 0.05), 160).lift();
        assert!(h.volume() > 5);
    }

    #[test]
    fn a_palm_does_nothing() {
        let mut h = Hand::holding();
        h.rest(1, 0.1, 0.5, 40);
        h.e.touch(h.t, &[], true, &mut h.out);
        assert!(h.did().is_empty());
        // Next to it, a finger can still swipe.
        h.wait(300).stay(&[finger(0, 0.1, 0.5), finger(1, 0.4, 0.3)], 24);
        h.e.touch(h.t, &[finger(1, 0.4, 0.3)], true, &mut h.out);
        for i in 0..20 {
            h.fingers(&[finger(1, 0.4 + 0.02 * i as f32, 0.3)]);
        }
        h.lift();
        assert_eq!(h.did(), [SwipeRight]);
    }

    // ---- Volume ------------------------------------------------------------------

    #[test]
    fn volume_follows_the_finger_both_ways() {
        let mut h = Hand::holding();
        let step = h.e.volume_step();
        let top = 0.5 - AXIS_DEADZONE - step * 10.5;
        h.slide(1, (0.5, 0.5), (0.5, top), 400);
        let up = h.volume();
        assert!((9..=11).contains(&up), "{up}");
        // Turning around may first use up the rest of a step.
        h.slide(1, (0.5, top), (0.5, top + step * 11.0), 400);
        let down = h.volume();
        assert!((-11..=-10).contains(&down), "{down}");
        h.lift();
        assert!(h.did().is_empty(), "lifting after a swipe is not a tap");
    }

    #[test]
    fn volume_starts_without_a_jump() {
        let mut h = Hand::holding();
        h.frame(1, 0.5, 0.5).frame(1, 0.5, 0.5 - AXIS_DEADZONE * 1.5);
        assert_eq!(h.volume(), 0);
    }

    #[test]
    fn a_whole_swipe_is_a_useful_amount_of_volume() {
        // About half of a typical pad, at medium sensitivity.
        let mut h = Hand::holding();
        h.slide(1, (0.5, 0.5), (0.5, 0.2), 300);
        let v = h.volume();
        assert!((12..=22).contains(&v), "{v}");
    }

    #[test]
    fn volume_never_asks_for_more_than_everything() {
        let mut h = Hand::new(Settings { sensitivity: 10, ..Default::default() });
        h.press().frame(1, 0.5, 0.9).frame(1, 0.5, 0.8).frame(1, 0.5, -40.0);
        assert_eq!(h.volume(), 100);
    }

    // ---- Taps --------------------------------------------------------------------

    #[test]
    fn taps_with_one_and_two_fingers() {
        let mut h = Hand::holding();
        h.tap(1);
        assert_eq!(h.did(), [Tap]);
        h.wait(300).tap(2);
        assert_eq!(h.did(), [TwoFingerTap]);
        // The second finger lands late and one lifts early.
        let (a, b) = (finger(0, 0.4, 0.3), finger(1, 0.6, 0.3));
        h.wait(300).stay(&[a], 40).stay(&[a, b], 80).stay(&[b], 24).lift();
        assert_eq!(h.did(), [TwoFingerTap]);
    }

    #[test]
    fn two_taps_are_two_actions() {
        let mut h = Hand::holding();
        h.tap(1).wait(120).tap(1);
        assert_eq!(h.did(), [Tap, Tap]);
    }

    #[test]
    fn a_tap_and_the_click_windows_makes_of_it_count_once() {
        for delay in [0, 40, 200, 450] {
            let mut h = Hand::holding();
            h.tap(1).wait(delay).click(Button::Left);
            assert_eq!(h.did(), [Tap], "click after {delay} ms");
            h.wait(600).click(Button::Left);
            assert_eq!(h.did(), [Tap], "a later click is its own");
        }
        let mut h = Hand::holding();
        h.tap(2).wait(30).click(Button::Right);
        assert_eq!(h.did(), [TwoFingerTap]);
        // Both clicks of a double tap arrive late.
        h.wait(600).tap(1).wait(60).tap(1).click(Button::Left).wait(60).click(Button::Left);
        assert_eq!(h.did(), [Tap, Tap]);
    }

    #[test]
    fn a_tap_that_only_windows_noticed_still_counts() {
        let mut h = Hand::holding();
        // Too long for this engine, but Windows sends a click.
        h.rest(1, 0.5, 0.3, 360).lift();
        assert!(h.did().is_empty());
        h.wait(20).click(Button::Left).wait(400).click(Button::Left);
        assert_eq!(h.did(), [Tap]);
    }

    #[test]
    fn a_resting_finger_is_not_a_tap() {
        let mut h = Hand::holding();
        h.rest(1, 0.5, 0.3, 640).lift();
        assert!(h.did().is_empty());
        // It was already resting before the key went down.
        let mut h = Hand::new(Settings::default());
        h.rest(1, 0.5, 0.3, 400).press().rest(1, 0.5, 0.3, 80).lift();
        assert!(h.did().is_empty());
    }

    #[test]
    fn a_tap_may_start_just_before_the_key() {
        let mut h = Hand::new(Settings::default());
        h.rest(1, 0.5, 0.3, 80).press().rest(1, 0.5, 0.3, 80).lift();
        assert_eq!(h.did(), [Tap]);
        assert!(h.e.had_activity(), "so Caps Lock is not switched as well");
    }

    #[test]
    fn a_tap_may_end_just_after_the_key() {
        let mut h = Hand::holding();
        h.rest(1, 0.5, 0.3, 80).release().rest(1, 0.5, 0.3, 40).lift();
        assert_eq!(h.did(), [Tap]);
        // Later than that, it is an ordinary touch.
        let mut h = Hand::holding();
        h.rest(1, 0.5, 0.3, 40).release().rest(1, 0.5, 0.3, 200).lift();
        assert!(h.did().is_empty());
    }

    #[test]
    fn a_swipe_may_end_just_after_the_key() {
        let mut h = Hand::holding();
        h.slide(1, (0.2, 0.3), (0.35, 0.3), 80).release().slide(1, (0.35, 0.3), (0.6, 0.3), 80).lift();
        assert_eq!(h.did(), [SwipeRight]);
        // The volume stops at once, so letting go is exact.
        let mut h = Hand::holding();
        h.slide(1, (0.5, 0.5), (0.5, 0.4), 80).release();
        h.volume();
        h.slide(1, (0.5, 0.4), (0.5, 0.1), 80).lift();
        assert_eq!(h.volume(), 0);
    }

    #[test]
    fn a_rolling_finger_can_still_tap() {
        let mut h = Hand::holding();
        h.slide(1, (0.5, 0.3), (0.515, 0.31), 100).lift();
        assert_eq!(h.did(), [Tap]);
        h.wait(300).slide(1, (0.5, 0.3), (0.55, 0.3), 200).lift();
        assert!(h.did().is_empty(), "this one slid too far");
    }

    #[test]
    fn a_lost_lift_ends_the_stroke_without_an_action() {
        let mut h = Hand::holding();
        h.rest(1, 0.5, 0.3, 40).wait(300);
        h.e.tick(h.t);
        assert!(h.did().is_empty());
        // It may only have lain still, with nothing to report.
        h.wait(300).rest(1, 0.5, 0.3, 16).lift();
        assert!(h.did().is_empty());
        // The next touch starts afresh.
        h.slide(1, (0.9, 0.3), (0.5, 0.3), 160).lift();
        assert_eq!(h.did(), [SwipeLeft]);
    }

    // ---- Clicks --------------------------------------------------------------------

    #[test]
    fn pressing_the_pad_down_counts_once() {
        let mut h = Hand::holding();
        h.rest(1, 0.5, 0.3, 60).click(Button::Left);
        assert_eq!(h.did(), [Tap], "at the press, not at the lift");
        h.rest(1, 0.5, 0.3, 60).lift();
        assert!(h.did().is_empty());
        h.wait(600).rest(2, 0.5, 0.3, 60).click(Button::Right).rest(2, 0.5, 0.3, 60).lift();
        assert_eq!(h.did(), [TwoFingerTap]);
    }

    #[test]
    fn pressing_down_at_the_end_of_a_swipe_adds_nothing() {
        let mut h = Hand::holding();
        h.slide(1, (0.2, 0.3), (0.7, 0.3), 200).click(Button::Left).lift().wait(100).click(Button::Left);
        assert_eq!(h.did(), [SwipeRight]);
        // The press may also come half way.
        let mut h = Hand::holding();
        h.slide(1, (0.2, 0.3), (0.3, 0.3), 40).click(Button::Left).slide(1, (0.3, 0.3), (0.7, 0.3), 160).lift();
        assert_eq!(h.did(), [SwipeRight]);
        // Press first, then drag: only the press counts.
        let mut h = Hand::holding();
        h.rest(1, 0.2, 0.3, 40).click(Button::Left).slide(1, (0.2, 0.3), (0.7, 0.3), 200).lift();
        assert_eq!(h.did(), [Tap]);
    }

    #[test]
    fn mouse_buttons() {
        let mut h = Hand::holding();
        h.click(Button::Left).wait(400).click(Button::Right).wait(400).click(Button::Middle);
        assert_eq!(h.did(), [Tap, TwoFingerTap, Tap]);
        h.wait(400).click(Button::Left).wait(120).click(Button::Left);
        assert_eq!(h.did(), [Tap], "a double click is one action");
        // On a touchpad the middle button is a three-finger tap.
        h.wait(600).rest(3, 0.5, 0.3, 60).lift().click(Button::Middle);
        assert!(h.did().is_empty());
    }

    // ---- Mouse movement and wheel ----------------------------------------------------

    #[test]
    fn a_mouse_can_swipe() {
        let mut h = Hand::holding();
        h.mouse(400, 20);
        assert_eq!(h.did(), [SwipeRight]);
        h.wait(200).mouse(-300, 0);
        assert_eq!(h.did(), [SwipeLeft]);
        h.wait(400).mouse(0, -200);
        assert!((5..=10).contains(&h.volume()));
    }

    #[test]
    fn one_long_mouse_movement_changes_track_once() {
        let mut h = Hand::holding();
        h.mouse(2000, 0);
        assert_eq!(h.did(), [SwipeRight]);
        h.wait(REARM_MS).mouse(400, 0);
        assert_eq!(h.did(), [SwipeRight], "after a short pause it may again");
    }

    #[test]
    fn mouse_distance_follows_the_display_scale() {
        let mut h = Hand::holding();
        let need = h.e.mouse_threshold();
        h.e.pointer_move(h.t, (need * 1.2) as i32, 0, 2.0, &mut h.out);
        assert!(h.did().is_empty());
        h.e.pointer_move(h.t + 8, need as i32, 0, 2.0, &mut h.out);
        assert_eq!(h.did(), [SwipeRight]);
    }

    #[test]
    fn pointer_and_wheel_from_the_touchpad_do_not_count_twice() {
        let mut h = Hand::holding();
        for i in 0..40 {
            h.frame(2, 0.2 + i as f32 * 0.002, 0.3);
            h.e.pointer_move(h.t, 30, 0, 1.0, &mut h.out);
            h.wheel(120, false).wheel(120, true);
        }
        h.lift();
        // The wheel glides on after the fingers lifted.
        for _ in 0..100 {
            h.wheel(60, false).wait(16);
        }
        assert!(h.did().is_empty());
        // It may also start late.
        for _ in 0..2 {
            h.wait(300).slide(2, (0.5, 0.5), (0.5, 0.3), 160).lift();
            assert!(h.volume() > 0);
            h.wait(170);
            for _ in 0..60 {
                h.wheel(-60, false).wait(16);
            }
            assert_eq!(h.volume(), 0);
        }
        // A real wheel works again once the glide is over.
        h.wait(300).wheel(120, false);
        assert_eq!(h.volume(), 2);
    }

    #[test]
    fn the_wheel_changes_the_volume() {
        let mut h = Hand::holding();
        h.wheel(120, false);
        assert_eq!(h.volume(), 2);
        h.wheel(-240, false);
        assert_eq!(h.volume(), -4);
        // Smooth wheels send small pieces.
        for _ in 0..8 {
            h.wheel(15, false).wait(10);
        }
        assert_eq!(h.volume(), 2);
    }

    #[test]
    fn tilting_the_wheel_changes_track_once_per_push() {
        let mut h = Hand::holding();
        for _ in 0..12 {
            h.wheel(120, true).wait(40);
        }
        assert_eq!(h.did(), [SwipeRight]);
        h.wait(200).wheel(-240, true);
        assert_eq!(h.did(), [SwipeLeft]);
    }

    #[test]
    fn a_wheel_set_to_tracks_steps_once_per_spin() {
        let mut h = Hand::new(Settings { swipe_y: SwipeAction::Tracks, ..Default::default() });
        h.press().wheel(120, false).wait(30).wheel(120, false).wait(30).wheel(120, false);
        assert_eq!(h.did(), [SwipeUp]);
        h.wait(300).wheel(-120, false);
        assert_eq!(h.did(), [SwipeDown]);
    }

    // ---- The key ---------------------------------------------------------------------

    #[test]
    fn nothing_happens_without_the_key() {
        let mut h = Hand::new(Settings::default());
        h.slide(1, (0.1, 0.3), (0.9, 0.3), 240).lift().tap(1).tap(2);
        h.click(Button::Left).mouse(1000, 0).wheel(1200, false).wheel(1200, true);
        assert!(h.did().is_empty());
        assert!(!h.e.owns_click(h.t) && !h.e.owns_wheel(h.t));
        // Nor after it was released.
        h.press().wait(300).release().wait(200);
        h.slide(1, (0.1, 0.3), (0.9, 0.3), 240).lift().tap(1).click(Button::Left).mouse(1000, 0).wheel(1200, false);
        assert!(h.did().is_empty());
    }

    #[test]
    fn using_the_pad_is_noticed_and_resting_on_it_is_not() {
        let mut h = Hand::new(Settings::default());
        h.press().wait(100).release();
        assert!(!h.e.had_activity(), "a plain key press");
        h.press().frame(1, 0.5, 0.3);
        assert!(h.e.had_activity(), "a finger landed");
        h.lift().release().wait(300);
        // A thumb that lies on the pad while typing must not block Caps Lock.
        h.rest(1, 0.5, 0.5, 400).press().rest(1, 0.503, 0.502, 120).release();
        assert!(!h.e.had_activity());
        // Nor must a finger that still moves the pointer.
        h.press().slide(1, (0.5, 0.5), (0.55, 0.5), 80).release();
        assert!(!h.e.had_activity());
        h.press().slide(1, (0.55, 0.5), (0.9, 0.5), 160).release();
        assert!(h.e.had_activity(), "it did something");
        h.lift().wait(300).press();
        for i in 0..40 {
            h.e.pointer_move(h.t, if i % 2 == 0 { 2 } else { -2 }, 1 - i % 3, 1.0, &mut h.out);
        }
        assert!(!h.e.had_activity(), "a nudged mouse");
        h.mouse(40, 0);
        assert!(h.e.had_activity());
        for f in [
            |h: &mut Hand| {
                h.click(Button::Left);
            },
            |h: &mut Hand| {
                h.wheel(30, false);
            },
        ] {
            h.release().wait(1000).press();
            f(&mut h);
            assert!(h.e.had_activity());
        }
    }

    #[test]
    fn late_clicks_stay_with_the_gesture_after_the_key_is_up() {
        let mut h = Hand::holding();
        h.tap(1).release().wait(100);
        assert!(h.e.owns_click(h.t), "the click Windows makes of the tap");
        h.wait(500);
        assert!(!h.e.owns_click(h.t));
        // Too long for a tap here, yet Windows may still send a click.
        h.press().rest(1, 0.5, 0.3, 360).lift().release().wait(100);
        assert!(h.e.owns_click(h.t));
        // A new touch after the release is an ordinary click.
        h.press().slide(1, (0.2, 0.3), (0.7, 0.3), 200).lift().release().wait(100).tap(1);
        assert!(!h.e.owns_click(h.t));
        // So is a click with a mouse.
        h.wait(1000).press().wait(300).release().wait(50);
        assert!(!h.e.owns_click(h.t));
    }

    #[test]
    fn a_scroll_does_not_glide_on_into_the_page() {
        let mut h = Hand::holding();
        for i in 0..20 {
            h.wheel(30, false).frame(2, 0.5, 0.4 - i as f32 * 0.01);
        }
        h.lift().release();
        for _ in 0..30 {
            h.wait(16);
            assert!(h.e.owns_wheel(h.t));
        }
        h.wait(200);
        assert!(!h.e.owns_wheel(h.t), "the wheel paused, so this is new");
    }

    #[test]
    fn scrolling_on_after_the_key_is_up_scrolls_the_page() {
        let mut h = Hand::holding();
        h.wheel(30, false).slide(2, (0.5, 0.5), (0.5, 0.4), 100).release().slide(2, (0.5, 0.4), (0.5, 0.2), 300);
        assert!(!h.e.owns_wheel(h.t));
        h.lift();
        assert!(!h.e.owns_wheel(h.t), "and so does its glide");
    }

    // ---- Settings and the live preview -------------------------------------------------

    #[test]
    fn sensitivity_shortens_every_distance() {
        let at = |sensitivity| GestureEngine::new(Settings { sensitivity, ..Default::default() });
        for s in SENSITIVITY_MIN..SENSITIVITY_MAX {
            let (a, b) = (at(s), at(s + 1));
            assert!(a.swipe_threshold() > b.swipe_threshold());
            assert!(a.volume_step() > b.volume_step());
            assert!(a.mouse_threshold() > b.mouse_threshold());
            assert!(a.mouse_volume_step() > b.mouse_volume_step());
        }
        // Even the shortest swipe is longer than a rolling tap.
        assert!(at(10).swipe_threshold() > TAP_MAX_REACH * 1.5);
    }

    #[test]
    fn settings_apply_in_the_middle_of_a_hold() {
        let mut h = Hand::holding();
        h.e.configure(Settings { swipe_x: SwipeAction::Volume, ..Default::default() });
        h.slide(1, (0.2, 0.3), (0.6, 0.3), 200);
        assert!(h.volume() > 5);
    }

    #[test]
    fn leaning_shows_where_a_swipe_is_going() {
        let mut h = Hand::holding();
        assert_eq!(h.e.leaning(), None);
        let need = h.e.swipe_threshold();
        h.slide(1, (0.5, 0.3), (0.5 - need * 0.5, 0.3), 200);
        let (g, k) = h.e.leaning().unwrap();
        assert_eq!(g, SwipeLeft);
        assert!((k - 0.5).abs() < 0.02, "{k}");
        h.slide(1, (0.5 - need * 0.5, 0.3), (0.1, 0.3), 200);
        assert_eq!(h.e.leaning(), Some((SwipeLeft, 1.0)));
        h.lift();
        assert_eq!(h.e.leaning(), None);
        h.wait(300).slide(1, (0.5, 0.5), (0.5, 0.4), 200);
        assert_eq!(h.e.leaning(), None, "volume has no distance to reach");
    }

    // ---- Anything goes -----------------------------------------------------------------

    /// Small, repeatable random numbers.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self, n: u64) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0 % n
        }
        fn unit(&mut self) -> f32 {
            self.next(1_000_000) as f32 / 1_000_000.0
        }
    }

    #[test]
    fn random_input_never_breaks_the_rules() {
        for seed in 1..=300u64 {
            let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
            let mut s = Settings::default();
            let mut h = Hand::new(s);
            let (mut held, mut released_at, mut done, mut last_frame) = (false, None::<u64>, 0, 0);
            let (mut x, mut y, mut fingers) = (0.5f32, 0.3f32, 0u32);
            for _ in 0..600 {
                h.wait(r.next(20));
                let from_touch = match r.next(20) {
                    0 => {
                        held = !held;
                        if held { h.press() } else { h.release() };
                        done = 0;
                        released_at = (!held).then_some(h.t);
                        false
                    }
                    1 => {
                        s.sensitivity = 1 + r.next(10) as u8;
                        s.swipe_x = SwipeAction::ALL[r.next(3) as usize];
                        s.swipe_y = SwipeAction::ALL[r.next(3) as usize];
                        s.tap = TapAction::ALL[r.next(5) as usize];
                        s.two_finger_tap = TapAction::ALL[r.next(5) as usize];
                        s.swap_tracks = r.next(2) == 0;
                        h.e.configure(s);
                        false
                    }
                    2 => {
                        h.click([Button::Left, Button::Right, Button::Middle][r.next(3) as usize]);
                        false
                    }
                    3 => {
                        h.wheel(r.next(600) as i32 - 300, r.next(2) == 0);
                        false
                    }
                    4 => {
                        h.e.pointer_move(h.t, r.next(200) as i32 - 100, r.next(200) as i32 - 100, 1.0 + r.unit(), &mut h.out);
                        false
                    }
                    5 => {
                        h.wait(r.next(400));
                        let t = h.t;
                        h.e.tick(t);
                        h.e.owns_click(t);
                        h.e.owns_wheel(t);
                        false
                    }
                    n => {
                        if n < 8 {
                            fingers = r.next(5) as u32;
                            done = 0;
                        }
                        if h.t - last_frame >= STROKE_TIMEOUT_MS {
                            done = 0;
                        }
                        last_frame = h.t;
                        x = (x + (r.unit() - 0.5) * 0.15).clamp(0.0, 1.0);
                        y = (y + (r.unit() - 0.5) * 0.15).clamp(0.0, 0.7);
                        h.frame(fingers, x, y);
                        true
                    }
                };
                let now = h.t;
                for f in std::mem::take(&mut h.out) {
                    let late = released_at.is_some_and(|t| now - t <= RELEASE_GRACE_MS + 8);
                    assert!(held || (late && from_touch), "seed {seed}: {f:?} without the key");
                    assert_eq!(f.gesture.action(&s), Some(f.action), "seed {seed}: {f:?}");
                    assert!((1..=100).contains(&f.steps), "seed {seed}: {f:?}");
                    let volume = matches!(f.action, Action::VolumeUp | Action::VolumeDown);
                    assert!(volume || f.steps == 1, "seed {seed}: {f:?}");
                    if from_touch && !volume {
                        done += 1;
                        assert!(done <= 1, "seed {seed}: two actions from one touch");
                    }
                }
                if let Some((_, k)) = h.e.leaning() {
                    assert!((0.0..=1.0).contains(&k));
                }
            }
        }
    }

    #[test]
    fn broken_numbers_are_ignored() {
        let mut h = Hand::holding();
        h.frame(1, f32::NAN, 0.3).frame(1, f32::INFINITY, 0.3).frame(1, 0.5, 0.3).frame(1, 0.5, f32::NEG_INFINITY);
        h.e.pointer_move(h.t, i32::MAX, i32::MIN, 0.0, &mut h.out);
        h.e.wheel(h.t, i32::MAX, false, &mut h.out);
        h.lift();
        assert_eq!(h.did(), [Tap]);
    }
}
