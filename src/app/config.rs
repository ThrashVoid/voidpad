//! Settings, stored as a small key=value file in %APPDATA%\VoidPad, and the
//! "start with Windows" entry under HKCU\...\Run.

use super::util::{exe_path, wide};
use crate::gesture::EngineSettings;
use std::path::PathBuf;
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;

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
    pub const ALL: [HoldKey; 6] = [
        HoldKey::CapsLock,
        HoldKey::RightCtrl,
        HoldKey::RightAlt,
        HoldKey::RightShift,
        HoldKey::LeftCtrl,
        HoldKey::LeftAlt,
    ];
    pub fn vk(self) -> u32 {
        (match self {
            HoldKey::CapsLock => VK_CAPITAL,
            HoldKey::RightCtrl => VK_RCONTROL,
            HoldKey::RightAlt => VK_RMENU,
            HoldKey::RightShift => VK_RSHIFT,
            HoldKey::LeftCtrl => VK_LCONTROL,
            HoldKey::LeftAlt => VK_LMENU,
        }) as u32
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
    fn from_id(s: &str) -> Option<HoldKey> {
        HoldKey::ALL.iter().copied().find(|k| k.id() == s)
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

#[derive(Clone, Debug)]
pub struct Config {
    pub enabled: bool,
    pub hold_key: HoldKey,
    pub sensitivity: u8,
    pub volume_gesture: bool,
    pub invert: bool,
    pub freeze_pointer: bool,
    pub show_osd: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            enabled: true,
            hold_key: HoldKey::CapsLock,
            sensitivity: 5,
            volume_gesture: true,
            invert: false,
            freeze_pointer: true,
            show_osd: true,
        }
    }
}

fn dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join("VoidPad")
}

fn file() -> PathBuf {
    dir().join("settings.ini")
}

impl Config {
    pub fn engine(&self) -> EngineSettings {
        EngineSettings { sensitivity: self.sensitivity, volume_gesture: self.volume_gesture, invert: self.invert }
    }

    /// Returns the settings and whether a settings file existed (first run).
    pub fn load() -> (Config, bool) {
        let mut c = Config::default();
        let Ok(text) = std::fs::read_to_string(file()) else {
            return (c, false);
        };
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let (k, v) = (k.trim(), v.trim());
            let b = v == "1" || v.eq_ignore_ascii_case("true");
            match k {
                "enabled" => c.enabled = b,
                "hold_key" => c.hold_key = HoldKey::from_id(v).unwrap_or(c.hold_key),
                "sensitivity" => c.sensitivity = v.parse::<u8>().unwrap_or(5).clamp(1, 10),
                "volume_gesture" => c.volume_gesture = b,
                "reverse_swipe" => c.invert = b,
                "freeze_pointer" => c.freeze_pointer = b,
                "show_feedback" => c.show_osd = b,
                _ => {}
            }
        }
        (c, true)
    }

    pub fn save(&self) {
        let b = |x: bool| if x { "1" } else { "0" };
        let text = format!(
            "; VoidPad settings\nenabled={}\nhold_key={}\nsensitivity={}\nvolume_gesture={}\nreverse_swipe={}\nfreeze_pointer={}\nshow_feedback={}\n",
            b(self.enabled),
            self.hold_key.id(),
            self.sensitivity,
            b(self.volume_gesture),
            b(self.invert),
            b(self.freeze_pointer),
            b(self.show_osd),
        );
        let _ = std::fs::create_dir_all(dir());
        let _ = std::fs::write(file(), text);
    }
}

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE: &str = "VoidPad";

pub fn start_with_windows() -> bool {
    let key = wide(RUN_KEY);
    let val = wide(RUN_VALUE);
    let mut size = 0u32;
    unsafe {
        RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), val.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), std::ptr::null_mut(), &mut size)
            == ERROR_SUCCESS
    }
}

pub fn set_start_with_windows(on: bool) {
    let key = wide(RUN_KEY);
    let val = wide(RUN_VALUE);
    unsafe {
        if on {
            let cmd = wide(&format!("\"{}\" --tray", exe_path()));
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                val.as_ptr(),
                REG_SZ,
                cmd.as_ptr() as *const _,
                (cmd.len() * 2) as u32,
            );
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), val.as_ptr());
        }
    }
}
