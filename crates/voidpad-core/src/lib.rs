//! VoidPad without its window: recognises gestures on the touchpad while a key
//! is held, and presses the media keys. The VoidPad app uses it, and other
//! programs can build it in as an extension.
//!
//! ```no_run
//! # #[cfg(windows)] {
//! use voidpad_core::{Event, Options, Role, Settings, start};
//!
//! let listener = start(Options::new(Role::Extension, Settings::default()), |event| {
//!     // Runs on VoidPad's threads, so only pass it on, for example with PostMessage.
//!     if let Event::Fired { action, .. } = event {
//!         println!("{}", action.label());
//!     }
//! });
//! // Dropping the listener stops it.
//! # drop(listener); }
//! ```
//!
//! Only one program at a time reacts to gestures. The VoidPad app goes first:
//! an extension steps aside while the app runs and carries on when it closes.
//!
//! It registers the touchpad for Raw Input, which Windows allows once per
//! process, so the host cannot do that itself.

pub mod gesture;
pub mod hold;
pub mod settings;
#[cfg(windows)]
mod win;

pub use gesture::{Action, Gesture, PadFrame};
pub use settings::{HoldKey, Settings};

#[cfg(windows)]
#[doc(hidden)]
pub use win::util;
#[cfg(all(windows, feature = "media"))]
pub use win::{NowPlaying, now_playing};
#[cfg(windows)]
pub use win::{Listener, start, touchpad_present};

/// Who is asking to handle the gestures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// VoidPad itself. Extensions make room for it.
    App,
    /// Part of another program.
    Extension,
}

#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub role: Role,
    pub settings: Settings,
    /// Press the media keys and change the volume. If false, gestures are only
    /// reported and the host does the rest.
    pub act: bool,
    /// Listen to the keyboard with a hook of its own. If false, the host has one
    /// already and passes every key to [`Listener::key`].
    pub keyboard_hook: bool,
}

impl Options {
    pub fn new(role: Role, settings: Settings) -> Options {
        Options { role, settings, act: true, keyboard_hook: true }
    }
}

/// What the listener tells its host.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    /// Whether gestures are handled here now, or by another program.
    Active(bool),
    /// The key went down or up.
    Hold(bool),
    /// A gesture was made. `steps` is the change in percent for the volume, and
    /// 1 for everything else. `id` comes back in `Playing`; it is 0 if nothing will.
    Fired { gesture: Gesture, action: Action, steps: u32, id: u32 },
    /// There is a new picture of the pad for [`Listener::fingers`]. Only after `watch(true)`.
    Fingers,
    /// A precision touchpad is connected, or not any more.
    Touchpad(bool),
    /// Whether the keyboard hook works. Never sent without one.
    Listening(bool),
    /// The volume in percent, if it is known. `moved` is false if only mute was switched.
    #[cfg(feature = "media")]
    Volume { level: Option<u32>, muted: bool, moved: bool },
    /// `now_playing` has the song after the gesture with this id.
    #[cfg(feature = "media")]
    Playing { id: u32 },
}

/// A key event as a low-level keyboard hook gets it, in `KBDLLHOOKSTRUCT`.
#[derive(Clone, Copy, Debug, Default)]
pub struct KeyEvent {
    pub vk: u32,
    pub scan: u32,
    pub flags: u32,
    pub time: u32,
    pub extra: usize,
}
