//! The moving parts of the window: fingers on the picture of the touchpad, the
//! trail they leave, the glow when something happens, and sliding switches.
//! Only times and numbers here; `app::paint` draws them.

use crate::gesture::Gesture;
use crate::view::Control;
use std::collections::VecDeque;

const TRAIL_MS: u64 = 260;
const FINGER_FADE_MS: u64 = 160;
const GLOW_HOLD_MS: u64 = 160;
const GLOW_FADE_MS: u64 = 480;
const RING_MS: u64 = 420;
const MEASURE_MS: u64 = 1200;
/// Without news for this long, the fingers are gone.
const STALE_MS: u64 = 400;

/// A value that glides to where it should be.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glide {
    from: f32,
    to: f32,
    start: u64,
    ms: u64,
}

impl Glide {
    pub fn at(v: f32) -> Glide {
        Glide { from: v, to: v, start: 0, ms: 0 }
    }
    pub fn go(&mut self, now: u64, to: f32, ms: u64) {
        if to != self.to {
            *self = Glide { from: self.get(now), to, start: now, ms };
        }
    }
    pub fn get(&self, now: u64) -> f32 {
        let gone = now.saturating_sub(self.start);
        if gone >= self.ms {
            return self.to;
        }
        let left = 1.0 - gone as f32 / self.ms as f32;
        self.to + (self.from - self.to) * left * left * left
    }
    fn moving(&self, now: u64) -> bool {
        now.saturating_sub(self.start) < self.ms
    }
}

/// What the input thread reports about the pad: positions are 0..=1 across
/// and down the touchpad.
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
    fn center(&self) -> Option<(f32, f32)> {
        let p = self.points();
        let n = p.len() as f32;
        (!p.is_empty()).then(|| (p.iter().map(|q| q.0).sum::<f32>() / n, p.iter().map(|q| q.1).sum::<f32>() / n))
    }
}

#[derive(Debug)]
pub struct Live {
    /// False when the user switched animations off in Windows.
    pub motion: bool,
    frame: PadFrame,
    frame_at: u64,
    lifted_at: Option<u64>,
    trail: VecDeque<(u64, f32, f32)>,
    fired: Option<(Gesture, u64)>,
    /// How much the middle of the pad steps back: 0 not at all, 1 fully.
    busy: Glide,
    switches: [Glide; 5],
    measuring_until: u64,
}

fn slot(c: Control) -> Option<usize> {
    match c {
        Control::Power => Some(4),
        row => Control::ROWS.iter().position(|&r| r == row),
    }
}

impl Live {
    pub fn new(motion: bool) -> Live {
        Live {
            motion,
            frame: PadFrame::default(),
            frame_at: 0,
            lifted_at: None,
            trail: VecDeque::new(),
            fired: None,
            busy: Glide::at(0.0),
            switches: [Glide::at(0.0); 5],
            measuring_until: 0,
        }
    }

    fn ms(&self, ms: u64) -> u64 {
        if self.motion { ms } else { 0 }
    }

    pub fn frame(&mut self, now: u64, f: PadFrame) {
        if now.saturating_sub(self.frame_at) > STALE_MS {
            self.trail.clear();
        }
        self.frame_at = now;
        if f.count > 0 {
            if self.lifted_at.take().is_some() || f.count != self.frame.count {
                self.trail.clear(); // the centre jumps when a finger joins or leaves
            }
            self.frame = f;
            if let (true, Some((x, y))) = (self.motion, f.center()) {
                self.trail.push_back((now, x, y));
            }
        } else {
            self.lifted_at.get_or_insert(now);
            self.frame.leaning = f.leaning;
        }
        self.busy.go(now, if f.count > 0 { 1.0 } else { 0.0 }, self.ms(150));
    }

    /// The key was released, so nothing on the pad counts any more.
    pub fn release(&mut self, now: u64) {
        self.lifted_at.get_or_insert(now);
        self.frame.leaning = None;
        self.busy.go(now, 0.0, self.ms(200));
    }

    pub fn fired(&mut self, now: u64, g: Gesture) {
        self.fired = Some((g, now));
    }

    /// Slides a switch to where it belongs. At once if `jump`.
    pub fn switch(&mut self, now: u64, c: Control, on: bool, jump: bool) {
        let ms = if jump { 0 } else { self.ms(140) };
        if let Some(i) = slot(c) {
            self.switches[i].go(now, if on { 1.0 } else { 0.0 }, ms);
        }
    }

    pub fn switch_at(&self, now: u64, c: Control) -> f32 {
        slot(c).map_or(0.0, |i| self.switches[i].get(now))
    }

    /// Shows the length of a swipe for a moment.
    pub fn measure(&mut self, now: u64) {
        self.measuring_until = now + MEASURE_MS;
    }
    pub fn measuring(&self, now: u64) -> bool {
        now < self.measuring_until
    }

    pub fn fingers(&self, now: u64) -> (&[(f32, f32)], f32) {
        let gone = match self.lifted_at {
            Some(t) => now.saturating_sub(t) as f32 / self.ms(FINGER_FADE_MS).max(1) as f32,
            None if now.saturating_sub(self.frame_at) > STALE_MS => 1.0,
            None => 0.0,
        };
        (self.frame.points(), (1.0 - gone).clamp(0.0, 1.0))
    }

    /// Where the fingers have just been, oldest first, with a strength of 0..=1.
    pub fn trail(&self, now: u64) -> impl Iterator<Item = (f32, f32, f32)> + '_ {
        self.trail.iter().map(move |&(t, x, y)| (x, y, 1.0 - (now.saturating_sub(t) as f32 / TRAIL_MS as f32).min(1.0)))
    }

    /// The edge that lights up, 0..=1.
    pub fn glow(&self, now: u64) -> Option<(Gesture, f32)> {
        let swipe = |g: &Gesture| !matches!(g, Gesture::Tap | Gesture::TwoFingerTap);
        let fired = self.fired.filter(|(g, _)| swipe(g)).and_then(|(g, t)| {
            let gone = now.saturating_sub(t).saturating_sub(GLOW_HOLD_MS);
            let left = 1.0 - gone as f32 / GLOW_FADE_MS as f32;
            (left > 0.0).then_some((g, if self.motion { left * left } else { 1.0 }))
        });
        let coming = self.frame.leaning.filter(|_| self.lifted_at.is_none()).map(|(g, k)| (g, k * 0.45));
        match (fired, coming) {
            (Some(f), Some(c)) if f.0 == c.0 && c.1 > f.1 => Some(c),
            (Some(f), _) => Some(f),
            (None, c) => c,
        }
    }

    /// The ring that spreads from a tap: how far it is, 0..=1.
    pub fn ring(&self, now: u64) -> Option<(Gesture, f32)> {
        let (g, t) = self.fired.filter(|(g, _)| matches!(g, Gesture::Tap | Gesture::TwoFingerTap))?;
        let k = now.saturating_sub(t) as f32 / RING_MS as f32;
        (k < 1.0).then_some((g, if self.motion { 1.0 - (1.0 - k) * (1.0 - k) } else { 0.5 }))
    }

    pub fn busy(&self, now: u64) -> f32 {
        self.busy.get(now)
    }

    /// Is a switch sliding?
    pub fn switching(&self, now: u64) -> bool {
        self.switches.iter().any(|s| s.moving(now))
    }

    /// Is there anything left to animate? If not, the window can sleep.
    pub fn moving(&mut self, now: u64) -> bool {
        while self.trail.front().is_some_and(|f| now.saturating_sub(f.0) > TRAIL_MS) {
            self.trail.pop_front();
        }
        if self.fired.is_some_and(|(_, t)| now.saturating_sub(t) > GLOW_HOLD_MS + GLOW_FADE_MS) {
            self.fired = None;
        }
        let measuring = self.measuring(now);
        let finger = self.fingers(now).1 > 0.0 && self.frame.count > 0;
        if !finger {
            self.frame = PadFrame::default();
        }
        finger
            || measuring
            || self.fired.is_some()
            || !self.trail.is_empty()
            || self.busy.moving(now)
            || self.switching(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(x: f32, y: f32) -> PadFrame {
        PadFrame { fingers: [(x, y); 5], count: 1, leaning: None }
    }

    #[test]
    fn a_glide_starts_and_ends_exactly() {
        let mut g = Glide::at(0.0);
        g.go(100, 1.0, 100);
        assert_eq!(g.get(100), 0.0);
        assert!(g.get(150) > 0.5 && g.get(150) < 1.0);
        assert_eq!(g.get(200), 1.0);
        // Turning around half way does not jump.
        g.go(1000, 0.0, 100);
        let half = g.get(1030);
        g.go(1030, 1.0, 100);
        assert!((g.get(1030) - half).abs() < 1e-6);
    }

    #[test]
    fn everything_comes_to_rest() {
        let mut l = Live::new(true);
        assert!(!l.moving(0));
        for i in 0..20 {
            l.frame(1000 + i * 8, one(0.2 + i as f32 * 0.02, 0.5));
        }
        l.fired(1160, Gesture::SwipeRight);
        l.switch(1160, Control::Power, true, false);
        l.measure(1160);
        assert!(l.moving(1160));
        assert_eq!(l.trail(1160).count(), 20);
        l.frame(1168, PadFrame::default());
        l.release(1200);
        assert!(l.moving(1300));
        assert!(!l.moving(3000));
        assert_eq!((l.glow(3000), l.ring(3000), l.busy(3000)), (None, None, 0.0));
        assert_eq!(l.fingers(3000).0.len(), 0);
    }

    #[test]
    fn fingers_do_not_stay_when_news_stops() {
        let mut l = Live::new(true);
        l.frame(1000, one(0.5, 0.5));
        assert!(l.moving(1100));
        assert!(!l.moving(5000));
    }

    #[test]
    fn the_glow_grows_then_flashes_then_fades() {
        let mut l = Live::new(true);
        l.frame(0, PadFrame { leaning: Some((Gesture::SwipeRight, 0.5)), ..one(0.4, 0.5) });
        let coming = l.glow(0).unwrap().1;
        l.fired(100, Gesture::SwipeRight);
        assert!(coming < 0.3 && l.glow(100) == Some((Gesture::SwipeRight, 1.0)));
        l.frame(110, PadFrame::default());
        assert!(l.glow(500).unwrap().1 < 0.5);
        assert_eq!(l.glow(900), None);
    }

    #[test]
    fn taps_make_a_ring_not_a_glow() {
        let mut l = Live::new(true);
        l.fired(0, Gesture::Tap);
        assert_eq!(l.glow(10), None);
        assert!(l.ring(10).is_some());
        assert_eq!(l.ring(1000), None);
    }

    #[test]
    fn without_animations_nothing_slides() {
        let mut l = Live::new(false);
        l.switch(1000, Control::Feedback, true, false);
        assert_eq!(l.switch_at(1000, Control::Feedback), 1.0);
        l.frame(1000, one(0.5, 0.5));
        assert_eq!((l.busy(1000), l.trail(1000).count()), (1.0, 0));
        l.fired(1000, Gesture::SwipeUp);
        assert_eq!(l.glow(1400), Some((Gesture::SwipeUp, 1.0)));
        assert_eq!(l.glow(1700), None);
    }
}
