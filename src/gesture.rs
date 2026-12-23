//! Gesture engine. Platform independent: it only sees timestamps, normalised
//! touchpad frames, pointer deltas, wheel deltas and clicks, and turns them
//! into media actions. Unit tested on any OS with `cargo test`.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Prev,
    Next,
    PlayPause,
    VolUp,
    VolDown,
}

impl Action {
    pub fn label(self) -> &'static str {
        match self {
            Action::Prev => "Previous track",
            Action::Next => "Next track",
            Action::PlayPause => "Play / Pause",
            Action::VolUp => "Volume up",
            Action::VolDown => "Volume down",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct EngineSettings {
    /// 1 (needs long swipes) ..= 10 (very light swipes)
    pub sensitivity: u8,
    /// Swipe up / down (and scroll) changes volume.
    pub volume_gesture: bool,
    /// Swap previous / next.
    pub invert: bool,
}

impl Default for EngineSettings {
    fn default() -> Self {
        Self { sensitivity: 5, volume_gesture: true, invert: false }
    }
}

const PLAY_PAUSE_DEBOUNCE_MS: u64 = 450;
const NAV_DEBOUNCE_MS: u64 = 300;
/// Pointer or wheel input this soon after a touchpad frame came from the pad.
const TOUCH_OWNS_POINTER_MS: u64 = 150;
const TAP_MAX_MS: u64 = 300;
const TAP_MAX_TRAVEL: f32 = 0.04;
const AXIS_DEADZONE: f32 = 0.025;
const STROKE_TIMEOUT_MS: u64 = 250;
const MOUSE_IDLE_RESET_MS: u64 = 250;
const MOUSE_AXIS_DEADZONE: f32 = 12.0;
const WHEEL_IDLE_RESET_MS: u64 = 400;
const WHEEL_NAV_DELTA: i32 = 240;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Axis {
    None,
    Horizontal,
    Vertical,
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[derive(Debug)]
pub struct GestureEngine {
    settings: EngineSettings,
    holding: bool,
    activity: bool,
    fired_any: bool,

    last_play_pause: Option<u64>,
    last_nav: Option<u64>,

    // Precision touchpad stroke
    touch_ever_seen: bool,
    last_touch: u64,
    stroke: bool,
    stroke_start: u64,
    stroke_last: u64,
    stroke_contacts: u32,
    origin: (f32, f32),
    last: (f32, f32),
    vol_anchor_y: f32,
    travel: f32,
    stroke_fired: bool,
    axis: Axis,

    // Mouse / non-precision fallback
    acc: (f32, f32),
    mouse_vol_anchor: f32,
    last_move: u64,
    mouse_axis: Axis,
    wheel_v: i32,
    wheel_h: i32,
    last_wheel_h: u64,
}

impl Default for GestureEngine {
    fn default() -> Self {
        Self::new(EngineSettings::default())
    }
}

impl GestureEngine {
    pub fn new(settings: EngineSettings) -> Self {
        Self {
            settings,
            holding: false,
            activity: false,
            fired_any: false,
            last_play_pause: None,
            last_nav: None,
            touch_ever_seen: false,
            last_touch: 0,
            stroke: false,
            stroke_start: 0,
            stroke_last: 0,
            stroke_contacts: 0,
            origin: (0.0, 0.0),
            last: (0.0, 0.0),
            vol_anchor_y: 0.0,
            travel: 0.0,
            stroke_fired: false,
            axis: Axis::None,
            acc: (0.0, 0.0),
            mouse_vol_anchor: 0.0,
            last_move: 0,
            mouse_axis: Axis::None,
            wheel_v: 0,
            wheel_h: 0,
            last_wheel_h: 0,
        }
    }

    pub fn configure(&mut self, s: EngineSettings) {
        self.settings = s;
    }

    fn sens_t(&self) -> f32 {
        (self.settings.sensitivity.clamp(1, 10) - 1) as f32 / 9.0
    }
    /// Swipe distance needed, as a fraction of the pad's width.
    pub fn swipe_threshold(&self) -> f32 {
        lerp(0.32, 0.08, self.sens_t())
    }
    /// Vertical distance per volume step, as a fraction of the pad's height.
    pub fn volume_step(&self) -> f32 {
        lerp(0.10, 0.035, self.sens_t())
    }
    /// Mouse movement needed for a swipe, in 96-DPI pixels.
    pub fn mouse_threshold(&self) -> f32 {
        lerp(320.0, 70.0, self.sens_t())
    }
    pub fn mouse_volume_step(&self) -> f32 {
        lerp(70.0, 20.0, self.sens_t())
    }

    #[allow(dead_code)]
    pub fn holding(&self) -> bool {
        self.holding
    }
    /// Any pointer or touch input during the current / last hold.
    pub fn had_activity(&self) -> bool {
        self.activity
    }
    #[allow(dead_code)]
    pub fn fired_any(&self) -> bool {
        self.fired_any
    }

    pub fn hold_start(&mut self, _t: u64) {
        self.holding = true;
        self.activity = false;
        self.fired_any = false;
        self.stroke = false;
        self.acc = (0.0, 0.0);
        self.mouse_vol_anchor = 0.0;
        self.mouse_axis = Axis::None;
        self.wheel_v = 0;
        self.wheel_h = 0;
    }

    pub fn hold_end(&mut self, _t: u64) {
        self.holding = false;
        self.stroke = false;
    }

    fn fire(&mut self, t: u64, a: Action, out: &mut Vec<Action>) {
        match a {
            Action::PlayPause => {
                if let Some(l) = self.last_play_pause {
                    if t.saturating_sub(l) < PLAY_PAUSE_DEBOUNCE_MS {
                        return;
                    }
                }
                self.last_play_pause = Some(t);
            }
            Action::Prev | Action::Next => {
                if let Some(l) = self.last_nav {
                    if t.saturating_sub(l) < NAV_DEBOUNCE_MS {
                        return;
                    }
                }
                self.last_nav = Some(t);
            }
            _ => {}
        }
        self.fired_any = true;
        out.push(a);
    }

    fn recent_touch(&self, t: u64) -> bool {
        self.stroke || (self.touch_ever_seen && t >= self.last_touch && t - self.last_touch < TOUCH_OWNS_POINTER_MS)
    }

    fn nav(&self, right: bool) -> Action {
        if right != self.settings.invert { Action::Next } else { Action::Prev }
    }

    /// One complete precision-touchpad frame: fingers touching and their
    /// centroid, normalised to 0..1 across the pad (y grows downwards).
    pub fn touch_frame(&mut self, t: u64, contacts: u32, x: f32, y: f32, out: &mut Vec<Action>) {
        self.last_touch = t;
        if contacts > 0 {
            self.touch_ever_seen = true;
        }
        if !self.holding {
            self.stroke = false;
            return;
        }
        if contacts > 0 {
            self.activity = true;
        }

        if contacts > 0 && !self.stroke {
            self.stroke = true;
            self.stroke_start = t;
            self.stroke_last = t;
            self.stroke_contacts = contacts;
            self.origin = (x, y);
            self.last = (x, y);
            self.vol_anchor_y = y;
            self.travel = 0.0;
            self.stroke_fired = false;
            self.axis = Axis::None;
            return;
        }

        if contacts > 0 {
            self.stroke_last = t;
            if contacts != self.stroke_contacts {
                // A finger was added or lifted, so the centroid jumps. Move the
                // reference points with it so the jump is not read as a swipe.
                let (jx, jy) = (x - self.last.0, y - self.last.1);
                self.origin.0 += jx;
                self.origin.1 += jy;
                self.vol_anchor_y += jy;
                self.stroke_contacts = contacts;
                self.last = (x, y);
                return;
            }
            self.travel += (x - self.last.0).hypot(y - self.last.1);
            self.last = (x, y);
            let (dx, dy) = (x - self.origin.0, y - self.origin.1);
            if self.axis == Axis::None && dx.hypot(dy) > AXIS_DEADZONE {
                self.axis = if dx.abs() >= dy.abs() { Axis::Horizontal } else { Axis::Vertical };
            }
            match self.axis {
                Axis::Horizontal => {
                    if !self.stroke_fired && dx.abs() >= self.swipe_threshold() {
                        self.stroke_fired = true;
                        let a = self.nav(dx > 0.0);
                        self.fire(t, a, out);
                    }
                }
                Axis::Vertical if self.settings.volume_gesture => {
                    let step = self.volume_step();
                    while self.vol_anchor_y - y >= step {
                        self.vol_anchor_y -= step;
                        self.stroke_fired = true;
                        self.fire(t, Action::VolUp, out);
                    }
                    while y - self.vol_anchor_y >= step {
                        self.vol_anchor_y += step;
                        self.stroke_fired = true;
                        self.fire(t, Action::VolDown, out);
                    }
                }
                _ => {}
            }
            return;
        }

        if self.stroke {
            self.end_stroke(t, out);
        }
    }

    fn end_stroke(&mut self, t_end: u64, out: &mut Vec<Action>) {
        let dur = t_end.saturating_sub(self.stroke_start);
        let tap = !self.stroke_fired && self.axis == Axis::None && self.travel < TAP_MAX_TRAVEL && dur <= TAP_MAX_MS;
        self.stroke = false;
        if tap {
            self.fire(t_end, Action::PlayPause, out);
        }
    }

    /// Call every ~50 ms while holding, so a stroke whose last frame never
    /// arrived still ends.
    pub fn tick(&mut self, t: u64, out: &mut Vec<Action>) {
        if self.stroke && t > self.last_touch && t - self.last_touch > STROKE_TIMEOUT_MS {
            let end = self.stroke_last;
            self.end_stroke(end, out);
        }
    }

    /// Pointer movement in physical pixels from a mouse, or a touchpad that is
    /// not a precision touchpad. `dpi_scale` = monitor DPI / 96.
    pub fn pointer_move(&mut self, t: u64, dx: i32, dy: i32, dpi_scale: f32, out: &mut Vec<Action>) {
        if !self.holding {
            return;
        }
        self.activity = true;
        if self.recent_touch(t) {
            return;
        }
        let s = if dpi_scale > 0.0 { dpi_scale } else { 1.0 };
        if t.saturating_sub(self.last_move) > MOUSE_IDLE_RESET_MS {
            self.acc = (0.0, 0.0);
            self.mouse_vol_anchor = 0.0;
            self.mouse_axis = Axis::None;
        }
        self.last_move = t;
        self.acc.0 += dx as f32 / s;
        self.acc.1 += dy as f32 / s;
        if self.mouse_axis == Axis::None && self.acc.0.hypot(self.acc.1) > MOUSE_AXIS_DEADZONE {
            self.mouse_axis = if self.acc.0.abs() >= self.acc.1.abs() { Axis::Horizontal } else { Axis::Vertical };
        }
        match self.mouse_axis {
            Axis::Horizontal => {
                if self.acc.0.abs() >= self.mouse_threshold() {
                    let a = self.nav(self.acc.0 > 0.0);
                    self.acc = (0.0, 0.0);
                    self.mouse_vol_anchor = 0.0;
                    self.mouse_axis = Axis::None;
                    self.fire(t, a, out);
                }
            }
            Axis::Vertical if self.settings.volume_gesture => {
                let step = self.mouse_volume_step();
                while self.mouse_vol_anchor - self.acc.1 >= step {
                    self.mouse_vol_anchor -= step;
                    self.fire(t, Action::VolUp, out);
                }
                while self.acc.1 - self.mouse_vol_anchor >= step {
                    self.mouse_vol_anchor += step;
                    self.fire(t, Action::VolDown, out);
                }
            }
            _ => {}
        }
    }

    /// Wheel delta in WHEEL_DELTA units (120 per notch).
    pub fn wheel(&mut self, t: u64, delta: i32, horizontal: bool, out: &mut Vec<Action>) {
        if !self.holding {
            return;
        }
        self.activity = true;
        if self.recent_touch(t) {
            return;
        }
        if !horizontal {
            if !self.settings.volume_gesture {
                return;
            }
            self.wheel_v += delta;
            while self.wheel_v >= 120 {
                self.wheel_v -= 120;
                self.fire(t, Action::VolUp, out);
            }
            while self.wheel_v <= -120 {
                self.wheel_v += 120;
                self.fire(t, Action::VolDown, out);
            }
        } else {
            if t.saturating_sub(self.last_wheel_h) > WHEEL_IDLE_RESET_MS {
                self.wheel_h = 0;
            }
            self.last_wheel_h = t;
            self.wheel_h += delta;
            if self.wheel_h.abs() >= WHEEL_NAV_DELTA {
                let a = self.nav(self.wheel_h > 0);
                self.wheel_h = 0;
                self.fire(t, a, out);
            }
        }
    }

    /// A mouse button went down (tap-to-click produces this too).
    pub fn click(&mut self, t: u64, out: &mut Vec<Action>) {
        if !self.holding {
            return;
        }
        self.activity = true;
        self.fire(t, Action::PlayPause, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eng() -> GestureEngine {
        GestureEngine::default()
    }

    /// Slide one finger from (x0,y0) to (x1,y1) in `steps` frames, 8 ms apart.
    fn slide(e: &mut GestureEngine, t: &mut u64, from: (f32, f32), to: (f32, f32), steps: u32, fingers: u32, out: &mut Vec<Action>) {
        for i in 0..=steps {
            let k = i as f32 / steps as f32;
            e.touch_frame(*t, fingers, from.0 + (to.0 - from.0) * k, from.1 + (to.1 - from.1) * k, out);
            *t += 8;
        }
    }

    #[test]
    fn swipe_right_is_next_once_per_stroke() {
        let mut e = eng();
        let mut out = vec![];
        let mut t = 1000;
        e.hold_start(t);
        slide(&mut e, &mut t, (0.2, 0.5), (0.9, 0.52), 30, 1, &mut out);
        e.touch_frame(t, 0, 0.0, 0.0, &mut out);
        assert_eq!(out, vec![Action::Next]);
    }

    #[test]
    fn swipe_left_is_previous_and_invert_swaps() {
        let mut e = eng();
        let mut out = vec![];
        let mut t = 1000;
        e.hold_start(t);
        slide(&mut e, &mut t, (0.8, 0.5), (0.3, 0.5), 20, 1, &mut out);
        e.touch_frame(t, 0, 0.0, 0.0, &mut out);
        assert_eq!(out, vec![Action::Prev]);

        let mut e = GestureEngine::new(EngineSettings { invert: true, ..Default::default() });
        let mut out = vec![];
        e.hold_start(t);
        slide(&mut e, &mut t, (0.8, 0.5), (0.3, 0.5), 20, 1, &mut out);
        assert_eq!(out, vec![Action::Next]);
    }

    #[test]
    fn short_swipe_does_nothing() {
        let mut e = eng();
        let mut out = vec![];
        let mut t = 1000;
        e.hold_start(t);
        slide(&mut e, &mut t, (0.5, 0.5), (0.6, 0.5), 30, 1, &mut out);
        t += 500;
        e.touch_frame(t, 0, 0.0, 0.0, &mut out);
        assert!(out.is_empty(), "{out:?}");
    }

    #[test]
    fn quick_tap_is_play_pause_and_click_after_it_is_debounced() {
        let mut e = eng();
        let mut out = vec![];
        let mut t = 1000;
        e.hold_start(t);
        for _ in 0..10 {
            e.touch_frame(t, 1, 0.5, 0.5, &mut out);
            t += 8;
        }
        e.touch_frame(t, 0, 0.0, 0.0, &mut out);
        // tap-to-click arrives right after
        e.click(t + 40, &mut out);
        assert_eq!(out, vec![Action::PlayPause]);
        // a deliberate second click a second later works
        e.click(t + 1000, &mut out);
        assert_eq!(out, vec![Action::PlayPause, Action::PlayPause]);
    }

    #[test]
    fn resting_finger_is_not_a_tap() {
        let mut e = eng();
        let mut out = vec![];
        let mut t = 1000;
        e.hold_start(t);
        for _ in 0..80 {
            e.touch_frame(t, 1, 0.5, 0.5, &mut out);
            t += 8;
        }
        e.touch_frame(t, 0, 0.0, 0.0, &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn vertical_swipe_steps_volume() {
        let mut e = eng();
        let mut out = vec![];
        let mut t = 1000;
        e.hold_start(t);
        let step = e.volume_step();
        slide(&mut e, &mut t, (0.5, 0.8), (0.5, 0.8 - step * 3.5), 40, 1, &mut out);
        assert_eq!(out, vec![Action::VolUp; 3]);
        out.clear();
        slide(&mut e, &mut t, (0.5, 0.8 - step * 3.5), (0.5, 0.8 + step * 1.1), 40, 1, &mut out);
        assert_eq!(out, vec![Action::VolDown; 4]);
    }

    #[test]
    fn volume_gesture_can_be_off() {
        let mut e = GestureEngine::new(EngineSettings { volume_gesture: false, ..Default::default() });
        let mut out = vec![];
        let mut t = 1000;
        e.hold_start(t);
        slide(&mut e, &mut t, (0.5, 0.9), (0.5, 0.1), 40, 1, &mut out);
        e.wheel(t + 500, 360, false, &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn adding_a_finger_is_not_a_swipe() {
        let mut e = eng();
        let mut out = vec![];
        let mut t = 1000;
        e.hold_start(t);
        e.touch_frame(t, 1, 0.2, 0.5, &mut out);
        t += 8;
        // second finger lands far right: centroid jumps by 0.3
        e.touch_frame(t, 2, 0.5, 0.5, &mut out);
        t += 8;
        e.touch_frame(t, 2, 0.51, 0.5, &mut out);
        assert!(out.is_empty(), "{out:?}");
    }

    #[test]
    fn nothing_happens_without_hold() {
        let mut e = eng();
        let mut out = vec![];
        let mut t = 1000;
        slide(&mut e, &mut t, (0.1, 0.5), (0.9, 0.5), 30, 1, &mut out);
        e.click(t, &mut out);
        e.pointer_move(t, 1000, 0, 1.0, &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn mouse_fallback_swipes_and_ignores_pointer_from_touchpad() {
        let mut e = eng();
        let mut out = vec![];
        let mut t = 1000;
        e.hold_start(t);
        for _ in 0..30 {
            e.pointer_move(t, 12, 1, 1.0, &mut out);
            t += 8;
        }
        assert_eq!(out, vec![Action::Next]);

        // Now a touchpad frame arrives; pointer moves right after it belong to the pad.
        out.clear();
        t += 1000;
        e.touch_frame(t, 1, 0.5, 0.5, &mut out);
        e.pointer_move(t + 5, -500, 0, 1.0, &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn mouse_threshold_scales_with_dpi() {
        let mut e = eng();
        let mut out = vec![];
        let t = 1000;
        e.hold_start(t);
        let need = e.mouse_threshold();
        // At 200% scaling the same physical distance is half the logical distance.
        e.pointer_move(t, (need * 1.2) as i32, 0, 2.0, &mut out);
        assert!(out.is_empty());
        e.pointer_move(t + 8, (need * 1.0) as i32, 0, 2.0, &mut out);
        assert_eq!(out, vec![Action::Next]);
    }

    #[test]
    fn wheel_controls_volume_and_horizontal_wheel_navigates() {
        let mut e = eng();
        let mut out = vec![];
        let t = 1000;
        e.hold_start(t);
        e.wheel(t, 120, false, &mut out);
        e.wheel(t + 10, -240, false, &mut out);
        e.wheel(t + 20, 130, true, &mut out);
        e.wheel(t + 30, 130, true, &mut out);
        assert_eq!(out, vec![Action::VolUp, Action::VolDown, Action::VolDown, Action::Next]);
    }

    #[test]
    fn lost_lift_frame_still_ends_stroke_via_tick() {
        let mut e = eng();
        let mut out = vec![];
        let mut t = 1000;
        e.hold_start(t);
        for _ in 0..5 {
            e.touch_frame(t, 1, 0.5, 0.5, &mut out);
            t += 8;
        }
        e.tick(t + 400, &mut out);
        assert_eq!(out, vec![Action::PlayPause]);
    }

    #[test]
    fn sensitivity_changes_thresholds() {
        let lo = GestureEngine::new(EngineSettings { sensitivity: 1, ..Default::default() });
        let hi = GestureEngine::new(EngineSettings { sensitivity: 10, ..Default::default() });
        assert!(lo.swipe_threshold() > hi.swipe_threshold());
        assert!((lo.swipe_threshold() - 0.32).abs() < 1e-6);
        assert!((hi.swipe_threshold() - 0.08).abs() < 1e-6);
    }

    #[test]
    fn activity_tracks_input_for_caps_lock_passthrough() {
        let mut e = eng();
        let mut out = vec![];
        e.hold_start(1);
        assert!(!e.had_activity());
        e.hold_end(2);
        e.hold_start(3);
        e.touch_frame(4, 1, 0.5, 0.5, &mut out);
        assert!(e.had_activity());
    }
}
