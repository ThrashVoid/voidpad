//! The Windows side: one thread that listens and, with the `media` feature, two
//! that wait for the speaker and the music player.

#[cfg(feature = "media")]
mod audio;
mod input;
#[cfg(feature = "media")]
mod media;
mod ptp;
mod turn;
pub mod util;

pub use input::{Listener, start};
#[cfg(feature = "media")]
pub use media::NowPlaying;
pub use ptp::present as touchpad_present;

use crate::Event;
use std::sync::{Arc, Mutex};

/// The last song that `Event::Playing` was about.
#[cfg(feature = "media")]
pub fn now_playing() -> Option<NowPlaying> {
    media::answer()
}

type Sink = Arc<dyn Fn(Event) + Send + Sync>;
static SINK: Mutex<Option<Sink>> = Mutex::new(None);

fn set_sink(sink: Option<Sink>) {
    *SINK.lock().unwrap_or_else(|e| e.into_inner()) = sink;
}

fn emit(event: Event) {
    // Not while locked: the host may take a moment.
    let sink = SINK.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if let Some(sink) = sink {
        sink(event);
    }
}
