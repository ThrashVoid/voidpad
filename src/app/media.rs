//! Asks Windows what is playing, on a thread of its own because players can
//! take a while to answer. Needs Windows 10 1809; without it there is no title.

use super::util::post;
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSessionManager as Manager, GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::core::Result;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NowPlaying {
    pub title: String,
    pub artist: String,
    pub playing: bool,
}

/// What just happened, so the thread knows what to wait for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// The key went down: note what is playing before anything changes.
    Before,
    Track,
    PlayPause,
}

static ASK: Mutex<Option<(Ask, u32)>> = Mutex::new(None);
static WAKE: Condvar = Condvar::new();
static ANSWER: Mutex<Option<NowPlaying>> = Mutex::new(None);

/// `id` comes back with the answer, so that late answers can be told apart.
pub fn ask(what: Ask, id: u32) {
    let mut a = ASK.lock().unwrap_or_else(|e| e.into_inner());
    if what == Ask::Before && a.is_some() {
        return; // still busy with the last key press
    }
    *a = Some((what, id));
    drop(a);
    WAKE.notify_one();
}

pub fn answer() -> Option<NowPlaying> {
    ANSWER.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn read(manager: &Manager) -> Result<Option<NowPlaying>> {
    // "Nothing" arrives as an error with a success code.
    let session = match manager.GetCurrentSession() {
        Ok(s) => s,
        Err(e) if e.code().is_ok() => return Ok(None),
        Err(e) => return Err(e),
    };
    let playing = session.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()).is_ok_and(|s| s == Status::Playing);
    let p = match session.TryGetMediaPropertiesAsync()?.join() {
        Ok(p) => p,
        Err(e) if e.code().is_ok() => return Ok(Some(NowPlaying { playing, ..Default::default() })),
        Err(e) => return Err(e),
    };
    let text = |s: windows::core::HSTRING| s.to_string_lossy().trim().to_string();
    Ok(Some(NowPlaying { title: text(p.Title()?), artist: text(p.Artist()?), playing }))
}

/// How long after a key press to look. Players need a moment, some need long.
const LOOK_AT_MS: [u64; 5] = [120, 300, 600, 1000, 1600];

/// Starts the thread. It posts `msg` with the id in wparam for each answer.
pub fn start(hwnd: isize, msg: u32) {
    std::thread::spawn(move || {
        if windows::core::init_mta().is_err() {
            return;
        }
        // One manager for good: a new one each time leaks threads in Windows.
        let mut manager: Option<Manager> = None;
        let mut before: Option<NowPlaying> = None;
        let mut look = || {
            if manager.is_none() {
                manager = Manager::RequestAsync().and_then(|op| op.join()).ok();
            }
            let now = manager.as_ref().map(read);
            if matches!(now, Some(Err(_))) {
                manager = None; // the media service restarted, so ask again next time
            }
            now.and_then(|n| n.ok()).flatten()
        };
        loop {
            let (what, id) = {
                let mut a = ASK.lock().unwrap_or_else(|e| e.into_inner());
                loop {
                    if let Some(a) = a.take() {
                        break a;
                    }
                    a = WAKE.wait(a).unwrap_or_else(|e| e.into_inner());
                }
            };
            if what == Ask::Before {
                before = look();
                continue;
            }
            let start = Instant::now();
            let mut told = None;
            for (i, ms) in LOOK_AT_MS.into_iter().enumerate() {
                // Sleep, but wake up early if something newer happens.
                let a = ASK.lock().unwrap_or_else(|e| e.into_inner());
                let left = Duration::from_millis(ms).saturating_sub(start.elapsed());
                let newer = |a: &mut Option<(Ask, u32)>| !matches!(a, Some((Ask::Track | Ask::PlayPause, _)));
                let (a, _) = WAKE.wait_timeout_while(a, left, newer).unwrap_or_else(|e| e.into_inner());
                if matches!(*a, Some((Ask::Track | Ask::PlayPause, _))) {
                    break;
                }
                drop(a);
                let now = look();
                let changed = match (&before, &now) {
                    (Some(b), Some(n)) if what == Ask::Track => b.title != n.title || b.artist != n.artist,
                    (Some(b), Some(n)) => b.playing != n.playing,
                    (None, Some(_)) => true,
                    _ => false,
                };
                // Some players show the old title for a moment, so keep looking.
                // The same song can start again, so at the end take what is there.
                let last = i + 1 == LOOK_AT_MS.len();
                if now.is_some() && now != told && (changed || last) {
                    *ANSWER.lock().unwrap_or_else(|e| e.into_inner()) = now.clone();
                    told = now;
                    post(hwnd as _, msg, id as usize, 0);
                }
            }
            before = told.or(before);
        }
    });
}
