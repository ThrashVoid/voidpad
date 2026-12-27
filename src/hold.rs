//! The key that is held: when a hold starts and ends, and which key events
//! must not reach other apps. Platform independent and unit tested.
//!
//! Caps Lock is kept from Windows while VoidPad uses it, so holding it never
//! switches Caps Lock. A short press on its own is given back as a real one.
//! The other keys always reach Windows, so shortcuts keep working.

use crate::settings::HoldKey;

/// A press this short, without any gesture, was meant as Caps Lock itself.
const CAPS_PRESS_MAX_MS: u64 = 500;
/// Key repeat stopped for this long: the release got lost.
const REPEAT_LOST_MS: u64 = 1500;
/// Without key repeat to go by, give up after this long without a gesture.
const IDLE_MAX_MS: u64 = 20_000;

/// Something the app has to do now.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Do {
    Start,
    End,
    /// Press and release Caps Lock.
    PressCapsLock,
    /// Send this key press again, after Caps Lock.
    Resend,
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Reply {
    /// Keep this event from other apps.
    pub swallow: bool,
    pub tasks: Vec<Do>,
}

fn reply(swallow: bool, tasks: &[Do]) -> Reply {
    Reply { swallow, tasks: tasks.to_vec() }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Held {
    start: u64,
    last_seen: u64,
    repeats: bool,
    /// Another key was pressed, so this is not a plain press of the hold key.
    other_key: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum State {
    #[default]
    Up,
    Held(Held),
    /// The key is still down, but it is being used for something else.
    Aside,
}

#[derive(Debug)]
pub struct HoldTracker {
    enabled: bool,
    key: HoldKey,
    state: State,
    /// Caps Lock went down without Windows knowing, so its release is hidden too.
    hidden: bool,
    /// Windows saw Caps Lock go down, so it must see the release.
    shown: bool,
}

/// Keys that change nothing by themselves, or belong to media and volume.
fn is_neutral(vk: u32) -> bool {
    matches!(vk, 0x10..=0x12 | 0x14 | 0x5B | 0x5C | 0xA0..=0xA5 | 0xAD..=0xB3 | 0x90 | 0x91 | 0xE8 | 0xFF)
}

impl HoldTracker {
    pub fn new(enabled: bool, key: HoldKey) -> HoldTracker {
        HoldTracker { enabled, key, state: State::Up, hidden: false, shown: false }
    }

    pub fn held(&self) -> bool {
        matches!(self.state, State::Held(_))
    }

    /// New settings. Ends a hold that no longer applies.
    pub fn configure(&mut self, enabled: bool, key: HoldKey) -> Vec<Do> {
        let ends = self.held() && (!enabled || key != self.key);
        if ends || !enabled {
            self.state = if self.state == State::Up { State::Up } else { State::Aside };
        }
        if key != self.key {
            self.state = State::Up;
        }
        (self.enabled, self.key) = (enabled, key);
        if ends { vec![Do::End] } else { vec![] }
    }

    /// A key went down or up. `used` says whether a gesture was made in this hold.
    pub fn key(&mut self, t: u64, vk: u32, down: bool, used: bool) -> Reply {
        let r = self.handle(t, vk, down, used);
        if vk == HoldKey::CapsLock.vk() {
            self.shown = down && !r.swallow;
        }
        r
    }

    fn handle(&mut self, t: u64, vk: u32, down: bool, used: bool) -> Reply {
        if vk == self.key.vk() {
            return if down { self.hold_key_down(t) } else { self.hold_key_up(t, used) };
        }
        if vk == HoldKey::CapsLock.vk() && self.hidden {
            // Another key was chosen while Caps Lock was down.
            self.hidden = down;
            return reply(true, &[]);
        }
        let State::Held(h) = &mut self.state else { return Reply::default() };
        if down {
            h.repeats = false; // the keyboard now repeats the other key
        }
        if !down || is_neutral(vk) {
            return Reply::default();
        }
        if self.key.swallow() {
            let typing = !used && !h.other_key && t.saturating_sub(h.start) < CAPS_PRESS_MAX_MS;
            h.other_key = true;
            if typing {
                // A fast typist presses the next key before Caps Lock is up.
                self.state = State::Aside;
                return reply(true, &[Do::End, Do::PressCapsLock, Do::Resend]);
            }
            Reply::default()
        } else {
            // A shortcut, such as Ctrl+C.
            self.state = State::Aside;
            reply(false, &[Do::End])
        }
    }

    fn hold_key_down(&mut self, t: u64) -> Reply {
        let mut tasks = vec![];
        match &mut self.state {
            State::Held(h) => {
                h.last_seen = t;
                h.repeats = true;
            }
            State::Aside => {}
            State::Up if self.enabled && !(self.key.swallow() && self.shown) => {
                self.state = State::Held(Held { start: t, last_seen: t, repeats: false, other_key: false });
                self.hidden |= self.key.swallow();
                tasks.push(Do::Start);
            }
            State::Up => {}
        }
        reply(self.hidden && self.key.swallow(), &tasks)
    }

    fn hold_key_up(&mut self, t: u64, used: bool) -> Reply {
        let hidden = self.key.swallow() && std::mem::take(&mut self.hidden);
        match std::mem::take(&mut self.state) {
            State::Held(h) => {
                let plain = !used && !h.other_key && t.saturating_sub(h.start) < CAPS_PRESS_MAX_MS;
                if hidden && plain { reply(true, &[Do::End, Do::PressCapsLock]) } else { reply(hidden, &[Do::End]) }
            }
            _ => reply(hidden, &[]),
        }
    }

    /// Call every ~50 ms while held. `down` is what Windows says about the key,
    /// `last_use` when the last gesture input came in. Returns true if the hold
    /// ended because the release was missed.
    pub fn tick(&mut self, t: u64, down: bool, last_use: u64) -> bool {
        let State::Held(h) = self.state else { return false };
        let lost = if self.key.swallow() {
            // Windows does not know that Caps Lock is down, so go by its repeats.
                    let quiet = t.saturating_sub(h.last_seen);
            if h.repeats { quiet > REPEAT_LOST_MS } else { quiet.min(t.saturating_sub(last_use)) > IDLE_MAX_MS }
        } else {
            !down && t.saturating_sub(h.start) > 100
        };
        if lost {
            self.abandon();
        }
        lost
    }

    /// The keyboard is gone, for example because Windows was locked.
    /// Returns true if that ended a hold.
    pub fn abandon(&mut self) -> bool {
        let held = self.held();
        self.state = State::Up;
        (self.hidden, self.shown) = (false, false);
        held
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const CAPS: u32 = 0x14;
    const A: u32 = 0x41;
    const SHIFT: u32 = 0xA0;

    fn caps() -> HoldTracker {
        HoldTracker::new(true, HoldKey::CapsLock)
    }
    fn right_ctrl() -> HoldTracker {
        HoldTracker::new(true, HoldKey::RightCtrl)
    }
    const RCTRL: u32 = 0xA3;

    #[test]
    fn a_short_press_is_given_back() {
        let mut h = caps();
        assert_eq!(h.key(0, CAPS, true, false), reply(true, &[Do::Start]));
        assert!(h.held());
        assert_eq!(h.key(120, CAPS, false, false), reply(true, &[Do::End, Do::PressCapsLock]));
        assert!(!h.held());
    }

    #[test]
    fn a_gesture_or_a_long_hold_is_not_a_press() {
        let mut h = caps();
        h.key(0, CAPS, true, false);
        assert_eq!(h.key(300, CAPS, false, true), reply(true, &[Do::End]));
        h.key(1000, CAPS, true, false);
        assert_eq!(h.key(1500, CAPS, true, false), reply(true, &[]), "repeat");
        assert_eq!(h.key(1600, CAPS, false, false), reply(true, &[Do::End]));
    }

    #[test]
    fn typing_on_before_caps_lock_is_up_keeps_the_order() {
        let mut h = caps();
        h.key(0, CAPS, true, false);
        assert_eq!(h.key(60, A, true, false), reply(true, &[Do::End, Do::PressCapsLock, Do::Resend]));
        assert_eq!(h.key(90, 0x42, true, false), reply(false, &[]), "the next letter just types");
        assert_eq!(h.key(95, CAPS, true, false), reply(true, &[]), "a repeat does not start a hold");
        assert_eq!(h.key(100, CAPS, false, false), reply(true, &[]), "and it is not pressed twice");
        assert_eq!(h.key(110, A, false, false), reply(false, &[]));
        assert_eq!(h.key(200, CAPS, true, false), reply(true, &[Do::Start]), "ready again");
    }

    #[test]
    fn keys_during_a_gesture_type_normally() {
        let mut h = caps();
        h.key(0, CAPS, true, false);
        assert_eq!(h.key(300, A, true, true), reply(false, &[]));
        assert!(h.held());
        assert_eq!(h.key(400, CAPS, false, true), reply(true, &[Do::End]));
    }

    #[test]
    fn modifiers_and_media_keys_do_not_disturb() {
        for vk in [SHIFT, 0x10, 0xA2, 0xA4, 0x5B, 0xB3, 0xAF, 0xAD] {
            let mut h = caps();
            h.key(0, CAPS, true, false);
            assert_eq!(h.key(50, vk, true, false), reply(false, &[]));
            assert!(h.held());
            assert_eq!(h.key(80, CAPS, false, false), reply(true, &[Do::End, Do::PressCapsLock]));
        }
    }

    #[test]
    fn shortcuts_with_the_hold_key_still_work() {
        let mut h = right_ctrl();
        assert_eq!(h.key(0, RCTRL, true, false), reply(false, &[Do::Start]));
        assert_eq!(h.key(80, 0x43, true, false), reply(false, &[Do::End]));
        assert_eq!(h.key(500, RCTRL, true, false), reply(false, &[]), "a repeat does not start over");
        assert_eq!(h.key(600, RCTRL, false, false), reply(false, &[]));
        assert_eq!(h.key(700, RCTRL, true, false), reply(false, &[Do::Start]));
        assert_eq!(h.key(800, RCTRL, false, false), reply(false, &[Do::End]), "no Caps Lock here");
    }

    #[test]
    fn switched_off_it_does_not_touch_anything() {
        let mut h = HoldTracker::new(false, HoldKey::CapsLock);
        for (vk, down) in [(CAPS, true), (CAPS, true), (A, true), (CAPS, false)] {
            assert_eq!(h.key(0, vk, down, false), reply(false, &[]));
        }
    }

    #[test]
    fn changing_settings_while_held() {
        let mut h = caps();
        h.key(0, CAPS, true, false);
        assert_eq!(h.configure(true, HoldKey::CapsLock), []);
        assert_eq!(h.configure(false, HoldKey::CapsLock), [Do::End]);
        assert_eq!(h.key(50, CAPS, true, false), reply(true, &[]));
        assert_eq!(h.key(90, CAPS, false, false), reply(true, &[]), "Windows never saw it go down");
        assert_eq!(h.key(200, CAPS, true, false), reply(false, &[]));

        let mut h = caps();
        h.key(0, CAPS, true, false);
        assert_eq!(h.configure(true, HoldKey::RightCtrl), [Do::End]);
        assert_eq!(h.key(20, RCTRL, true, false), reply(false, &[Do::Start]));
        assert_eq!(h.key(90, CAPS, false, false).swallow, true);
        assert_eq!(h.key(150, CAPS, true, false), reply(false, &[]), "an ordinary key now");
    }

    #[test]
    fn switching_on_in_the_middle_of_a_press_waits_for_the_next_one() {
        let mut h = HoldTracker::new(false, HoldKey::CapsLock);
        h.key(0, CAPS, true, false);
        h.configure(true, HoldKey::CapsLock);
        assert_eq!(h.key(50, CAPS, false, false), reply(false, &[]), "Windows gets the release it waits for");
    }

    #[test]
    fn a_missed_release_ends_the_hold() {
        // Caps Lock repeated, then went silent.
        let mut h = caps();
        h.key(0, CAPS, true, false);
        h.key(500, CAPS, true, false);
        assert!(!h.tick(1900, false, 0));
        assert!(h.tick(2100, false, 0));
        assert!(!h.held());
        // Another key takes over the repeats.
        let mut h = caps();
        h.key(0, CAPS, true, false);
        h.key(500, CAPS, true, false);
        h.key(600, SHIFT, true, false);
        assert!(!h.tick(5000, false, 0));
        // It never repeated, for example because repeat is switched off.
        let mut h = caps();
        h.key(0, CAPS, true, false);
        assert!(!h.tick(15_000, false, 0));
        assert!(!h.tick(25_000, false, 15_000), "still in use");
        assert!(h.tick(36_000, false, 15_000));
        // Other keys are known to Windows.
        let mut h = right_ctrl();
        h.key(0, RCTRL, true, false);
        assert!(!h.tick(50, false, 0), "it may not know yet");
        assert!(!h.tick(60_000, true, 0));
        assert!(h.tick(60_050, false, 0));
    }

    #[test]
    fn locking_windows_forgets_the_key() {
        let mut h = caps();
        h.key(0, CAPS, true, false);
        assert!(h.abandon() && !h.held());
        assert!(!h.abandon());
        assert_eq!(h.key(500, CAPS, true, false), reply(true, &[Do::Start]));
    }

    /// Whatever happens, Windows must see matching presses and releases of Caps Lock.
    #[test]
    fn caps_lock_never_gets_stuck() {
        let mut x = 0x2545_F491_4F6C_DD1Du64;
        let mut r = |n: u64| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x % n
        };
        for _ in 0..300 {
            let mut h = caps();
            let (mut t, mut caps_down, mut windows_thinks_down, mut held) = (0, false, false, false);
            for _ in 0..200 {
                t += r(400);
                let mut tasks = vec![];
                match r(8) {
                    0..=4 => {
                        // A repeat, a press or a release of Caps Lock.
                        let down = !caps_down || r(3) > 0;
                        let a = h.key(t, CAPS, down, r(3) == 0);
                        if !a.swallow {
                            windows_thinks_down = down;
                        }
                        caps_down = down;
                        tasks = a.tasks;
                    }
                    5 => tasks = h.key(t, A, r(2) == 0, r(3) == 0).tasks,
                    6 => {
                        let key = if r(3) == 0 { HoldKey::RightCtrl } else { HoldKey::CapsLock };
                        tasks = h.configure(r(3) > 0, key);
                    }
                    _ => {}
                }
                for d in tasks {
                    match d {
                        Do::Start => assert!(!std::mem::replace(&mut held, true)),
                        Do::End => assert!(std::mem::replace(&mut held, false)),
                        _ => {}
                    }
                }
                assert_eq!(held, h.held());
                if !caps_down {
                    assert!(!windows_thinks_down, "stuck");
                }
            }
        }
    }
}
