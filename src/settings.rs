//! Everything the user can change, and the text file it is stored in.
//! Platform independent, so it is unit tested on any OS with `cargo test`.

/// The key that turns the touchpad into media controls while it is held.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HoldKey {
    CapsLock,
    RightCtrl,
    RightAlt,
    RightShift,
    LeftCtrl,
    LeftAlt,
}

impl HoldKey {
    pub const ALL: [HoldKey; 6] =
        [HoldKey::CapsLock, HoldKey::RightCtrl, HoldKey::RightAlt, HoldKey::RightShift, HoldKey::LeftCtrl, HoldKey::LeftAlt];

    /// Windows virtual-key code.
    pub fn vk(self) -> u32 {
        match self {
            HoldKey::CapsLock => 0x14,
            HoldKey::RightCtrl => 0xA3,
            HoldKey::RightAlt => 0xA5,
            HoldKey::RightShift => 0xA1,
            HoldKey::LeftCtrl => 0xA2,
            HoldKey::LeftAlt => 0xA4,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            HoldKey::CapsLock => "Caps Lock",
            HoldKey::RightCtrl => "Right Ctrl",
            HoldKey::RightAlt => "Right Alt",
            HoldKey::RightShift => "Right Shift",
            HoldKey::LeftCtrl => "Left Ctrl",
            HoldKey::LeftAlt => "Left Alt",
        }
    }
    fn id(self) -> &'static str {
        match self {
            HoldKey::CapsLock => "capslock",
            HoldKey::RightCtrl => "rctrl",
            HoldKey::RightAlt => "ralt",
            HoldKey::RightShift => "rshift",
            HoldKey::LeftCtrl => "lctrl",
            HoldKey::LeftAlt => "lalt",
        }
    }
    /// Caps Lock is swallowed while held (and re-sent if it was just tapped),
    /// so holding it never flips the Caps Lock light.
    pub fn swallow(self) -> bool {
        self == HoldKey::CapsLock
    }
    pub fn is_alt(self) -> bool {
        matches!(self, HoldKey::RightAlt | HoldKey::LeftAlt)
    }
}

/// What swiping along one axis of the touchpad does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SwipeAction {
    Tracks,
    Volume,
    Nothing,
}

impl SwipeAction {
    pub const ALL: [SwipeAction; 3] = [SwipeAction::Tracks, SwipeAction::Volume, SwipeAction::Nothing];
    fn id(self) -> &'static str {
        match self {
            SwipeAction::Tracks => "tracks",
            SwipeAction::Volume => "volume",
            SwipeAction::Nothing => "nothing",
        }
    }
}

/// What a tap (or click) does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TapAction {
    PlayPause,
    Mute,
    Next,
    Previous,
    Nothing,
}

impl TapAction {
    pub const ALL: [TapAction; 5] = [TapAction::PlayPause, TapAction::Mute, TapAction::Next, TapAction::Previous, TapAction::Nothing];
    fn id(self) -> &'static str {
        match self {
            TapAction::PlayPause => "play_pause",
            TapAction::Mute => "mute",
            TapAction::Next => "next",
            TapAction::Previous => "previous",
            TapAction::Nothing => "nothing",
        }
    }
}

pub const SENSITIVITY_MIN: u8 = 1;
pub const SENSITIVITY_MAX: u8 = 10;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Settings {
    pub enabled: bool,
    pub hold_key: HoldKey,
    /// 1 (needs long swipes) ..= 10 (very short swipes)
    pub sensitivity: u8,
    /// Swipe left / right.
    pub swipe_x: SwipeAction,
    /// Swipe up / down, and the scroll wheel.
    pub swipe_y: SwipeAction,
    pub tap: TapAction,
    /// Two-finger tap, or a right-click with a mouse.
    pub two_finger_tap: TapAction,
    /// Swap which way is next and which is previous.
    pub swap_tracks: bool,
    pub freeze_pointer: bool,
    pub show_feedback: bool,
    /// The "still running in the tray" hint has been shown once.
    pub tray_hint_seen: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            enabled: true,
            hold_key: HoldKey::CapsLock,
            sensitivity: 5,
            swipe_x: SwipeAction::Tracks,
            swipe_y: SwipeAction::Volume,
            tap: TapAction::PlayPause,
            two_finger_tap: TapAction::Mute,
            swap_tracks: false,
            freeze_pointer: true,
            show_feedback: true,
            tray_hint_seen: false,
        }
    }
}

fn parse_bool(v: &str) -> Option<bool> {
    match v.to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

/// Finds the option whose file id matches `v`.
fn pick<T: Copy>(all: &[T], id: fn(T) -> &'static str, v: &str) -> Option<T> {
    all.iter().copied().find(|&x| id(x).eq_ignore_ascii_case(v))
}

impl Settings {
    /// The defaults, but keeping what "Reset to defaults" should not touch.
    pub fn reset(&self) -> Settings {
        Settings { enabled: self.enabled, tray_hint_seen: self.tray_hint_seen, ..Settings::default() }
    }

    /// Reads the settings file. Unknown keys and bad values are ignored, so a
    /// damaged file never stops VoidPad from starting.
    pub fn parse(text: &str) -> Settings {
        let mut s = Settings::default();
        let mut old_volume_gesture = None;
        let mut swipe_y = None;
        for line in text.trim_start_matches('\u{feff}').lines() {
            let line = line.trim();
            if line.starts_with(';') || line.starts_with('#') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else { continue };
            let (k, v) = (k.trim(), v.trim());
            let b = |old: bool| parse_bool(v).unwrap_or(old);
            match k {
                "enabled" => s.enabled = b(s.enabled),
                "hold_key" => s.hold_key = pick(&HoldKey::ALL, HoldKey::id, v).unwrap_or(s.hold_key),
                "sensitivity" => {
                    if let Ok(n) = v.parse::<i64>() {
                        s.sensitivity = n.clamp(SENSITIVITY_MIN as i64, SENSITIVITY_MAX as i64) as u8;
                    }
                }
                "swipe_left_right" => s.swipe_x = pick(&SwipeAction::ALL, SwipeAction::id, v).unwrap_or(s.swipe_x),
                "swipe_up_down" => swipe_y = pick(&SwipeAction::ALL, SwipeAction::id, v).or(swipe_y),
                "tap" => s.tap = pick(&TapAction::ALL, TapAction::id, v).unwrap_or(s.tap),
                "two_finger_tap" => s.two_finger_tap = pick(&TapAction::ALL, TapAction::id, v).unwrap_or(s.two_finger_tap),
                "reverse_swipe" => s.swap_tracks = b(s.swap_tracks),
                "freeze_pointer" => s.freeze_pointer = b(s.freeze_pointer),
                "show_feedback" => s.show_feedback = b(s.show_feedback),
                "tray_hint_seen" => s.tray_hint_seen = b(s.tray_hint_seen),
                // VoidPad 1.0 only had an on/off switch for the volume swipe.
                "volume_gesture" => old_volume_gesture = parse_bool(v),
                _ => {}
            }
        }
        s.swipe_y = swipe_y.unwrap_or(if old_volume_gesture == Some(false) { SwipeAction::Nothing } else { s.swipe_y });
        s
    }

    pub fn to_ini(self) -> String {
        let b = |x: bool| if x { "1" } else { "0" };
        [
            ("enabled", b(self.enabled)),
            ("hold_key", self.hold_key.id()),
            ("sensitivity", &self.sensitivity.to_string()),
            ("swipe_left_right", self.swipe_x.id()),
            ("swipe_up_down", self.swipe_y.id()),
            ("tap", self.tap.id()),
            ("two_finger_tap", self.two_finger_tap.id()),
            ("reverse_swipe", b(self.swap_tracks)),
            ("freeze_pointer", b(self.freeze_pointer)),
            ("show_feedback", b(self.show_feedback)),
            ("tray_hint_seen", b(self.tray_hint_seen)),
        ]
        .iter()
        .fold(String::from("; VoidPad settings\n"), |out, (k, v)| out + k + "=" + v + "\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_setting_survives_a_round_trip() {
        let mut all = vec![Settings::default()];
        for hold_key in HoldKey::ALL {
            all.push(Settings { hold_key, ..Default::default() });
        }
        for a in SwipeAction::ALL {
            all.push(Settings { swipe_x: a, ..Default::default() });
            all.push(Settings { swipe_y: a, ..Default::default() });
        }
        for a in TapAction::ALL {
            all.push(Settings { tap: a, ..Default::default() });
            all.push(Settings { two_finger_tap: a, ..Default::default() });
        }
        for sensitivity in SENSITIVITY_MIN..=SENSITIVITY_MAX {
            all.push(Settings { sensitivity, ..Default::default() });
        }
        all.push(Settings {
            enabled: false,
            swap_tracks: true,
            freeze_pointer: false,
            show_feedback: false,
            tray_hint_seen: true,
            ..Default::default()
        });
        for s in all {
            assert_eq!(Settings::parse(&s.to_ini()), s, "{}", s.to_ini());
        }
    }

    #[test]
    fn reads_a_version_1_0_file() {
        // Exactly what VoidPad 1.0.0 wrote.
        let old = "; VoidPad settings\nenabled=1\nhold_key=rctrl\nsensitivity=8\nvolume_gesture=0\nreverse_swipe=1\nfreeze_pointer=0\nshow_feedback=1\n";
        let s = Settings::parse(old);
        assert_eq!(s.hold_key, HoldKey::RightCtrl);
        assert_eq!(s.sensitivity, 8);
        assert_eq!(s.swipe_y, SwipeAction::Nothing, "volume switched off in 1.0 stays off");
        assert!(s.swap_tracks && !s.freeze_pointer && s.show_feedback && s.enabled);
        // The gestures that 1.0 did not have start at their defaults.
        assert_eq!((s.swipe_x, s.tap, s.two_finger_tap), (SwipeAction::Tracks, TapAction::PlayPause, TapAction::Mute));

        let on = Settings::parse("volume_gesture=1\n");
        assert_eq!(on.swipe_y, SwipeAction::Volume);
    }

    #[test]
    fn a_new_choice_wins_over_the_old_volume_switch_in_any_order() {
        for text in ["volume_gesture=0\nswipe_up_down=tracks\n", "swipe_up_down=tracks\nvolume_gesture=0\n"] {
            assert_eq!(Settings::parse(text).swipe_y, SwipeAction::Tracks);
        }
    }

    #[test]
    fn bad_values_fall_back_to_the_defaults() {
        let text = "enabled=maybe\nhold_key=banana\nsensitivity=lots\nswipe_left_right=\nswipe_up_down=??\ntap=7\ntwo_finger_tap=x\nreverse_swipe=2\nfreeze_pointer=\nnonsense\n=\nunknown=1\n[section]\n";
        assert_eq!(Settings::parse(text), Settings::default());
        assert_eq!(Settings::parse(""), Settings::default());
        assert_eq!(Settings::parse("\0\0\0\0"), Settings::default());
    }

    #[test]
    fn sensitivity_is_kept_in_range() {
        assert_eq!(Settings::parse("sensitivity=0").sensitivity, 1);
        assert_eq!(Settings::parse("sensitivity=-4").sensitivity, 1);
        assert_eq!(Settings::parse("sensitivity=11").sensitivity, 10);
        assert_eq!(Settings::parse("sensitivity=99999").sensitivity, 10);
    }

    #[test]
    fn reads_files_edited_by_hand() {
        // Notepad may add a byte-order mark and CRLF line ends.
        let s = Settings::parse("\u{feff}enabled = Off\r\n  hold_key = RALT  \r\n; hold_key=lalt\r\n# tap=mute\r\ntap = Mute\r\n");
        assert!(!s.enabled);
        assert_eq!(s.hold_key, HoldKey::RightAlt);
        assert_eq!(s.tap, TapAction::Mute);
    }

    #[test]
    fn reset_keeps_the_switch_and_the_hint() {
        let s = Settings { enabled: false, tray_hint_seen: true, sensitivity: 9, tap: TapAction::Next, hold_key: HoldKey::LeftAlt, ..Default::default() };
        let r = s.reset();
        assert_eq!(r, Settings { enabled: false, tray_hint_seen: true, ..Default::default() });
        assert_eq!(r.reset(), r);
    }
}
