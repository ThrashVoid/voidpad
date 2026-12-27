//! Everything that comes from the keyboard, the touchpad and the mouse, on a
//! thread of its own. That thread never paints, reads files or waits for other
//! programs, because Windows waits for it with every key and every mouse move.
//!
//! The hooks can run inside `SendInput`, so nothing is sent while the state is
//! borrowed.

use super::turn::Turn;
use super::util::{event_ms, instance, now_ms, post, wide};
use super::{emit, ptp, set_sink};
#[cfg(feature = "media")]
use super::{audio, media};
use crate::gesture::{Action, Button, Fired, Finger, GestureEngine, PadFrame};
use crate::hold::{Do, HoldTracker};
use crate::settings::Settings;
use crate::{Event, KeyEvent, Options, Role};
use std::cell::RefCell;
use std::os::windows::io::AsRawHandle;
use std::ptr::{null, null_mut};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering::*};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromPoint};
use windows_sys::Win32::System::RemoteDesktop::*;
use windows_sys::Win32::System::Threading::{GetCurrentThread, INFINITE, SetThreadPriority, THREAD_PRIORITY_HIGHEST, WaitForSingleObject};
use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Marks input VoidPad sends itself, so its own hooks let it through.
const MAGIC: usize = 0x564F_4944; // "VOID"

const IN_CONFIGURE: u32 = WM_APP + 1;
const IN_PERFORM: u32 = WM_APP + 2;
const IN_HOLD: u32 = WM_APP + 3;
const IN_REHOOK: u32 = WM_APP + 4;
const IN_QUIT: u32 = WM_APP + 5;
#[cfg(feature = "devtools")]
const IN_TOUCH: u32 = WM_APP + 6;

const IN_KEY: u32 = WM_APP + 7;

const TIMER_HOLD: usize = 1;
const TIMER_DEVICES: usize = 2;
/// The mouse hook stays this long after a hold, for late clicks and scrolling
/// that belong to a gesture.
const TAIL_MS: u64 = 2200;
/// A click this long after a touch came from the touchpad.
const PAD_CLICK_MS: u64 = 600;
/// Letting go of Alt this soon opens the menu bar, as usual.
const ALT_PRESS_MS: u64 = 400;
/// A key no program uses. Pressed while Alt is down, it keeps the menu bar shut.
const VK_UNUSED: u16 = 0xE8;

/// The host's hook may not wait longer than this for an answer.
const KEY_ANSWER_MS: u32 = 200;

static WINDOW: AtomicIsize = AtomicIsize::new(0);
static SETTINGS: Mutex<Option<Settings>> = Mutex::new(None);
static LIVE: Mutex<Option<PadFrame>> = Mutex::new(None);
/// Someone looks at the picture of the pad.
static WATCHED: AtomicBool = AtomicBool::new(false);
static MEDIA_ID: AtomicU32 = AtomicU32::new(0);
/// Windows allows one touchpad registration per process, so one listener as well.
static RUNNING: AtomicBool = AtomicBool::new(false);
static STOPPING: AtomicBool = AtomicBool::new(false);
// What the host's keyboard hook has to know, so that most keys need no answer.
static ACTIVE: AtomicBool = AtomicBool::new(false);
static HELD: AtomicBool = AtomicBool::new(false);
static HOLD_VK: AtomicU32 = AtomicU32::new(0);

struct Input {
    hwnd: HWND,
    act: bool,
    own_hook: bool,
    /// Gestures are handled here now, not by another program.
    active: bool,
    settings: Settings,
    engine: GestureEngine,
    hold: HoldTracker,
    hold_started: u64,
    hold_ended: u64,
    pad: ptp::Reader,
    touchpad: bool,
    keyboard_hook: HHOOK,
    mouse_hook: HHOOK,
    /// Mouse buttons whose press was swallowed, so the release is too.
    buttons: u32,
    dpi_scale: f32,
    /// Alt was used for a gesture and the menu bar is already kept shut.
    alt_masked: bool,
    /// Gestures from the mouse hook, waiting for the message loop.
    waiting: Vec<Fired>,
}

thread_local! {
    static INPUT: RefCell<Option<Input>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Input) -> R) -> Option<R> {
    INPUT.try_with(|i| i.try_borrow_mut().ok().and_then(|mut i| i.as_mut().map(f))).ok().flatten()
}

// ---- For the other threads ----------------------------------------------------

/// Listens until it is dropped.
pub struct Listener {
    thread: std::thread::JoinHandle<()>,
}

/// Starts listening. Returns None if this program already has a listener.
///
/// `on_event` is called on VoidPad's own threads, sometimes from a hook that
/// Windows waits for. It must return at once and may not call [`Listener::key`].
pub fn start(options: Options, on_event: impl Fn(Event) + Send + Sync + 'static) -> Option<Listener> {
    if RUNNING.swap(true, AcqRel) {
        return None;
    }
    STOPPING.store(false, Release);
    WATCHED.store(false, Release);
    *SETTINGS.lock().unwrap_or_else(|e| e.into_inner()) = None;
    set_sink(Some(Arc::new(on_event)));
    #[cfg(feature = "media")]
    if options.act {
        // These two stay for good; without work they only sleep.
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            audio::start(volume_keys);
            media::start();
        });
    }
    let thread = std::thread::spawn(move || {
        run(options);
        ACTIVE.store(false, Release);
        set_sink(None);
        RUNNING.store(false, Release);
    });
    Some(Listener { thread })
}

fn tell(msg: u32) {
    post(WINDOW.load(Acquire) as HWND, msg, 0, 0);
}

impl Listener {
    pub fn configure(&self, s: Settings) {
        *SETTINGS.lock().unwrap_or_else(|e| e.into_inner()) = Some(s);
        tell(IN_CONFIGURE);
    }

    /// Windows quietly drops a hook that was too slow, so set it anew now and then.
    pub fn refresh_hooks(&self) {
        tell(IN_REHOOK);
    }

    /// Send `Event::Fingers` while the key is held, because someone looks at the pad.
    pub fn watch(&self, on: bool) {
        WATCHED.store(on, Release);
    }

    /// The newest picture of the pad, once.
    pub fn fingers(&self) -> Option<PadFrame> {
        LIVE.lock().unwrap_or_else(|e| e.into_inner()).take()
    }

    /// For a host with a low-level keyboard hook of its own: pass every key on
    /// from there. If this returns true, keep the key from other programs.
    /// Keys that cannot matter return at once.
    pub fn key(&self, k: KeyEvent) -> bool {
        let known = k.vk == HOLD_VK.load(Acquire) || k.vk == VK_CAPITAL as u32 || HELD.load(Acquire);
        if !known || !ACTIVE.load(Acquire) || k.vk > 0xFF || !counts(&k) {
            return false;
        }
        // Packed instead of a pointer, because the answer may come too late.
        let packed = k.vk as usize | ((k.scan & 0xFF) as usize) << 8 | ((k.flags & 0xFF) as usize) << 16;
        let mut answer = 0;
        let hwnd = WINDOW.load(Acquire) as HWND;
        let ok = unsafe { SendMessageTimeoutW(hwnd, IN_KEY, packed, k.time as isize, SMTO_NORMAL, KEY_ANSWER_MS, &mut answer) };
        ok != 0 && answer == 1
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        STOPPING.store(true, Release);
        tell(IN_QUIT);
        unsafe { WaitForSingleObject(self.thread.as_raw_handle() as HANDLE, 1000) };
    }
}

/// Presses the volume keys, for when the speaker cannot be reached directly.
/// Each press is two percent.
fn volume_keys(percent: i32, mute: bool) {
    let vk = if percent > 0 { VK_VOLUME_UP } else { VK_VOLUME_DOWN };
    for _ in 0..(percent.abs() + 1) / 2 {
        press(vk);
    }
    if mute {
        press(VK_VOLUME_MUTE);
    }
}

// ---- Sending keys ----------------------------------------------------------------

fn key(vk: u16, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    let ki = KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: MAGIC };
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki } }
}

fn send(keys: &[INPUT]) {
    unsafe { SendInput(keys.len() as u32, keys.as_ptr(), size_of::<INPUT>() as i32) };
}

/// A media key.
fn press(vk: u16) {
    send(&[key(vk, 0, KEYEVENTF_EXTENDEDKEY), key(vk, 0, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP)]);
}

fn mask_alt() {
    send(&[key(VK_UNUSED, 0, 0), key(VK_UNUSED, 0, KEYEVENTF_KEYUP)]);
}

fn again(k: &KeyEvent) -> INPUT {
    let extended = if k.flags & LLKHF_EXTENDED != 0 { KEYEVENTF_EXTENDEDKEY } else { 0 };
    key(k.vk as u16, (k.scan & 0xFF) as u16, extended)
}

// ---- The keyboard -----------------------------------------------------------------

impl Input {
    fn start_hold(&mut self, t: u64) {
        HELD.store(true, Release);
        self.engine.hold_start(t);
        self.hold_started = t;
        self.alt_masked = false;
        post(self.hwnd, IN_HOLD, 1, 0);
    }

    fn end_hold(&mut self, t: u64) {
        HELD.store(false, Release);
        self.engine.hold_end(t);
        self.hold_ended = t;
        post(self.hwnd, IN_HOLD, 0, 0);
    }

    /// The keyboard went away. Whatever is held now is forgotten.
    fn abandon(&mut self) {
        self.buttons = 0;
        if self.hold.abandon() {
            self.end_hold(now_ms());
        }
    }
}

unsafe extern "system" fn keyboard_proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let swallow = code == HC_ACTION as i32 && {
        let k = unsafe { *(lp as *const KBDLLHOOKSTRUCT) };
        let k = KeyEvent { vk: k.vkCode, scan: k.scanCode, flags: k.flags, time: k.time, extra: k.dwExtraInfo };
        counts(&k) && handle_key(&k)
    };
    if swallow { 1 } else { unsafe { CallNextHookEx(null_mut(), code, wp, lp) } }
}

/// Did a person press this key?
fn counts(k: &KeyEvent) -> bool {
    // On keyboards with AltGr, Windows adds a Left Ctrl nobody pressed.
    let made_up = k.vk == VK_LCONTROL as u32 && k.scan & 0x200 != 0;
    k.extra != MAGIC && !made_up
}

/// Returns true if no other program may see this key.
fn handle_key(k: &KeyEvent) -> bool {
    let down = k.flags & LLKHF_UP == 0;
    let done = with(|i| {
        let t = event_ms(k.time);
        let used = i.engine.had_activity();
        let reply = i.hold.key(t, k.vk, down, used);
        let mut mask = false;
        for d in &reply.tasks {
            match d {
                Do::Start => i.start_hold(t),
                Do::End => {
                    let plain = !used && t.saturating_sub(i.hold_started) < ALT_PRESS_MS;
                    mask = i.settings.hold_key.is_alt() && k.vk == i.settings.hold_key.vk() && !plain && !i.alt_masked;
                    i.end_hold(t);
                }
                _ => {}
            }
        }
        (reply, mask)
    });
    let Some((reply, mask)) = done else { return false };
    if mask {
        mask_alt();
    }
    let mut keys = vec![];
    for d in &reply.tasks {
        match d {
            Do::PressCapsLock => keys.extend([key(VK_CAPITAL, 0x3A, 0), key(VK_CAPITAL, 0x3A, KEYEVENTF_KEYUP)]),
            Do::Resend => keys.push(again(k)),
            _ => {}
        }
    }
    if !keys.is_empty() {
        send(&keys);
    }
    reply.swallow
}

// ---- The mouse ---------------------------------------------------------------------

unsafe extern "system" fn mouse_proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let swallow = code == HC_ACTION as i32 && {
        let m = unsafe { *(lp as *const MSLLHOOKSTRUCT) };
        m.dwExtraInfo != MAGIC && with(|i| i.mouse(wp as u32, &m)).unwrap_or(false)
    };
    if swallow { 1 } else { unsafe { CallNextHookEx(null_mut(), code, wp, lp) } }
}

impl Input {
    /// Returns true if no other program may see this event.
    fn mouse(&mut self, msg: u32, m: &MSLLHOOKSTRUCT) -> bool {
        let t = event_ms(m.time);
        let high = (m.mouseData >> 16) as u16;
        // (bit, button, pressed)
        let click = match msg {
            WM_LBUTTONDOWN | WM_LBUTTONUP => Some((1, Some(Button::Left), msg == WM_LBUTTONDOWN)),
            WM_RBUTTONDOWN | WM_RBUTTONUP => Some((2, Some(Button::Right), msg == WM_RBUTTONDOWN)),
            WM_MBUTTONDOWN | WM_MBUTTONUP => Some((4, Some(Button::Middle), msg == WM_MBUTTONDOWN)),
            // Back and forward do nothing, but they should not leave the page either.
            WM_XBUTTONDOWN | WM_XBUTTONUP => Some((8 << high, None, msg == WM_XBUTTONDOWN)),
            _ => None,
        };
        if let Some((bit, _, false)) = click {
            let ours = self.buttons & bit != 0;
            self.buttons &= !bit;
            return ours;
        }
        // Ctrl+click and Shift+scroll with a mouse stay what they are. Only the
        // touchpad makes gestures while such a key is held, if there is one.
        let others = self.touchpad && !self.settings.hold_key.swallow();
        if others && !self.engine.touched_within(t, PAD_CLICK_MS) {
            return false;
        }
        let holding = self.hold.held();
        let mut fired = vec![];
        let ours = match (msg, click) {
            (_, Some((bit, button, _))) => {
                let ours = match button {
                    Some(b) if holding => {
                        self.engine.click(t, b, &mut fired);
                        true
                    }
                    Some(_) => self.engine.owns_click(t),
                    None => holding,
                };
                if ours {
                    self.buttons |= bit;
                } else {
                    self.buttons &= !bit; // a release got lost earlier
                }
                ours
            }
            (WM_MOUSEMOVE, _) if holding => {
                // The position is where the pointer would go from where it is now.
                let mut from = m.pt;
                unsafe { GetCursorPos(&mut from) };
                self.engine.pointer_move(t, m.pt.x - from.x, m.pt.y - from.y, self.dpi_scale, &mut fired);
                self.show_live(None);
                self.settings.freeze_pointer
            }
            (WM_MOUSEWHEEL | WM_MOUSEHWHEEL, _) => {
                if holding {
                    self.engine.wheel(t, high as i16 as i32, msg == WM_MOUSEHWHEEL, &mut fired);
                }
                holding || self.engine.owns_wheel(t)
            }
            _ => false,
        };
        if !fired.is_empty() {
            self.waiting.extend(fired);
            post(self.hwnd, IN_PERFORM, 0, 0);
        }
        ours
    }

    fn show_live(&self, pad: Option<(&[Finger], f32)>) {
        if !WATCHED.load(Acquire) {
            return;
        }
        let mut f = PadFrame { leaning: self.engine.leaning(), ..Default::default() };
        if let Some((fingers, aspect)) = pad {
            f.count = fingers.len().min(f.fingers.len());
            for (to, from) in f.fingers.iter_mut().zip(fingers) {
                *to = (from.x, from.y / aspect);
            }
        }
        let old = LIVE.lock().unwrap_or_else(|e| e.into_inner()).replace(f);
        if old.is_none() {
            emit(Event::Fingers);
        }
    }

    // ---- The touchpad ---------------------------------------------------------------

    fn frames(&mut self, t: u64, frames: &[ptp::Frame]) -> Vec<Fired> {
        let mut fired = vec![];
        for f in frames {
            self.engine.touch(t, &f.fingers, f.palm, &mut fired);
        }
        if let Some(f) = frames.last().filter(|_| self.hold.held()) {
            self.show_live(Some((&f.fingers, f.aspect)));
        }
        fired
    }

    // ---- Hooks ------------------------------------------------------------------------

    /// Sets the keyboard hook again, in front of everyone else's.
    fn hook_keyboard(&mut self) {
        if self.hold.held() || !self.active || !self.own_hook {
            return;
        }
        let new = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), instance(), 0) };
        if !new.is_null() {
            let old = std::mem::replace(&mut self.keyboard_hook, new);
            if !old.is_null() {
                unsafe { UnhookWindowsHookEx(old) };
            }
        }
        emit(Event::Listening(!self.keyboard_hook.is_null()));
    }

    fn unhook_keyboard(&mut self) {
        let hook = std::mem::replace(&mut self.keyboard_hook, null_mut());
        if !hook.is_null() {
            unsafe { UnhookWindowsHookEx(hook) };
        }
    }

    // ---- Taking turns -------------------------------------------------------------------

    fn activate(&mut self) {
        self.active = true;
        ACTIVE.store(true, Release);
        self.pad.reset();
        ptp::register(self.hwnd);
        self.hook_keyboard();
        emit(Event::Active(true));
    }

    fn deactivate(&mut self) {
        if !std::mem::take(&mut self.active) {
            return;
        }
        ACTIVE.store(false, Release);
        self.abandon();
        self.waiting.clear();
        self.unhook_keyboard();
        self.unhook_mouse();
        ptp::unregister();
        unsafe { KillTimer(self.hwnd, TIMER_HOLD) };
        emit(Event::Active(false));
    }

    fn hook_mouse(&mut self) {
        if self.mouse_hook.is_null() {
            self.mouse_hook = unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), instance(), 0) };
        }
        let mut at = POINT { x: 0, y: 0 };
        let (mut x, mut y) = (96u32, 96u32);
        unsafe {
            GetCursorPos(&mut at);
            GetDpiForMonitor(MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST), MDT_EFFECTIVE_DPI, &mut x, &mut y);
        }
        self.dpi_scale = x.max(48) as f32 / 96.0;
    }

    fn unhook_mouse(&mut self) {
        let hook = std::mem::replace(&mut self.mouse_hook, null_mut());
        if !hook.is_null() {
            unsafe { UnhookWindowsHookEx(hook) };
        }
    }

    /// Every 50 ms from the start of a hold until its tail is over.
    fn tick(&mut self) {
        let t = now_ms();
        self.engine.tick(t);
        if self.hold.held() {
            let down = unsafe { GetAsyncKeyState(self.settings.hold_key.vk() as i32) } < 0;
            if self.hold.tick(t, down, self.engine.last_use()) {
                self.end_hold(t);
            }
        } else if self.buttons == 0 && t.saturating_sub(self.hold_ended) > TAIL_MS {
            self.unhook_mouse();
            unsafe { KillTimer(self.hwnd, TIMER_HOLD) };
        }
    }
}

// ---- Doing it ------------------------------------------------------------------------

/// Never called from a hook.
fn perform(fired: Vec<Fired>) {
    let Some((act, mask)) = with(|i| {
        let mask = !fired.is_empty() && i.hold.held() && i.settings.hold_key.is_alt() && !std::mem::replace(&mut i.alt_masked, true);
        (i.act, mask)
    }) else {
        return;
    };
    if mask {
        mask_alt();
    }
    for Fired { gesture, action, steps } in fired {
        let asks = act && matches!(action, Action::PlayPause | Action::Next | Action::Previous);
        let id = if asks && cfg!(feature = "media") { MEDIA_ID.fetch_add(1, Relaxed).wrapping_add(1) } else { 0 };
        if act {
            perform_one(action, steps as i32, id);
        }
        emit(Event::Fired { gesture, action, steps, id });
    }
}

#[cfg(feature = "media")]
fn perform_one(action: Action, steps: i32, id: u32) {
    match action {
        Action::VolumeUp => audio::change(steps),
        Action::VolumeDown => audio::change(-steps),
        Action::Mute => audio::toggle_mute(),
        Action::PlayPause => {
            press(VK_MEDIA_PLAY_PAUSE);
            media::ask(media::Ask::PlayPause, id);
        }
        Action::Next | Action::Previous => {
            press(if action == Action::Next { VK_MEDIA_NEXT_TRACK } else { VK_MEDIA_PREV_TRACK });
            media::ask(media::Ask::Track, id);
        }
    }
}

#[cfg(not(feature = "media"))]
fn perform_one(action: Action, steps: i32, _: u32) {
    match action {
        Action::VolumeUp => volume_keys(steps, false),
        Action::VolumeDown => volume_keys(-steps, false),
        Action::Mute => volume_keys(0, true),
        Action::PlayPause => press(VK_MEDIA_PLAY_PAUSE),
        Action::Next => press(VK_MEDIA_NEXT_TRACK),
        Action::Previous => press(VK_MEDIA_PREV_TRACK),
    }
}

fn touchpad_changed() {
    let here = ptp::present();
    with(|i| {
        i.pad.reset();
        i.touchpad = here;
    });
    emit(Event::Touchpad(here));
}

unsafe extern "system" fn desktop_switched(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    // For example to the "Do you want to allow this app" screen.
    with(|i| i.abandon());
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_INPUT => {
                let t = event_ms(GetMessageTime() as u32);
                let fired = with(|i| {
                    let frames = i.pad.read(t, lp as _);
                    i.frames(t, &frames)
                });
                perform(fired.unwrap_or_default());
            }
            WM_INPUT_DEVICE_CHANGE => {
                // Let a burst of changes settle first.
                SetTimer(hwnd, TIMER_DEVICES, 500, None);
                return 0;
            }
            WM_TIMER if wp == TIMER_HOLD => {
                with(|i| i.tick());
                return 0;
            }
            WM_TIMER if wp == TIMER_DEVICES => {
                KillTimer(hwnd, TIMER_DEVICES);
                touchpad_changed();
                return 0;
            }
            IN_CONFIGURE => {
                let new = SETTINGS.lock().unwrap_or_else(|e| e.into_inner()).take();
                if let Some(s) = new {
                    with(|i| {
                        i.settings = s;
                        HOLD_VK.store(s.hold_key.vk(), Release);
                        i.engine.configure(s);
                        if !i.hold.configure(s.enabled, s.hold_key).is_empty() {
                            i.end_hold(now_ms());
                        }
                    });
                }
                return 0;
            }
            IN_PERFORM => {
                perform(with(|i| std::mem::take(&mut i.waiting)).unwrap_or_default());
                return 0;
            }
            IN_HOLD => {
                let on = with(|i| {
                    let on = wp == 1 && i.active;
                    if on {
                        i.hook_mouse();
                    }
                    on.then_some(i.act)
                });
                if let Some(Some(_act)) = on {
                    SetTimer(hwnd, TIMER_HOLD, 50, None);
                    #[cfg(feature = "media")]
                    if _act {
                        media::ask(media::Ask::Before, 0);
                    }
                }
                emit(Event::Hold(wp == 1));
                return 0;
            }
            IN_KEY => {
                let part = |shift: u32| (wp >> shift & 0xFF) as u32;
                let k = KeyEvent { vk: part(0), scan: part(8), flags: part(16), time: lp as u32, extra: 0 };
                return handle_key(&k) as LRESULT;
            }
            IN_REHOOK => {
                with(|i| i.hook_keyboard());
                return 0;
            }
            #[cfg(feature = "devtools")]
            IN_TOUCH => {
                // wparam: fingers | palm << 8, lparam: x | y << 16, in 1/10000 of the pad
                let (x, y) = ((lp & 0xFFFF) as f32 / 10000.0, ((lp >> 16) & 0xFFFF) as f32 / 10000.0);
                let finger = |id| Finger { id, x: x + id as f32 * 0.16, y: y * 0.62 };
                let frame = ptp::Frame { fingers: (0..wp as u32 & 0xFF).map(finger).collect(), palm: wp >> 8 != 0, aspect: 0.62 };
                let fired = with(|i| i.frames(now_ms(), &[frame]));
                perform(fired.unwrap_or_default());
                return 0;
            }
            WM_WTSSESSION_CHANGE => {
                match wp as u32 {
                    WTS_SESSION_LOCK | WTS_CONSOLE_DISCONNECT | WTS_REMOTE_DISCONNECT => drop(with(|i| i.abandon())),
                    WTS_SESSION_UNLOCK | WTS_CONSOLE_CONNECT | WTS_REMOTE_CONNECT => tell(IN_REHOOK),
                    _ => {}
                }
                return 0;
            }
            WM_POWERBROADCAST => {
                if wp as u32 == PBT_APMRESUMEAUTOMATIC {
                    with(|i| i.abandon());
                    tell(IN_REHOOK);
                    SetTimer(hwnd, TIMER_DEVICES, 500, None);
                }
                return 1;
            }
            IN_QUIT => {
                PostQuitMessage(0);
                return 0;
            }
            _ => {}
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}

fn run(Options { role, settings, act, keyboard_hook: own_hook }: Options) {
    unsafe {
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
        let class = wide("VoidPadInput");
        let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance(), lpszClassName: class.as_ptr(), ..std::mem::zeroed() };
        RegisterClassW(&wc);
        // A hidden window, but not a message-only one: those miss power and session news.
        let name = wide("VoidPad input");
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class.as_ptr(),
            name.as_ptr(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            instance(),
            null(),
        );
        if hwnd.is_null() {
            emit(Event::Listening(false));
            return;
        }
        INPUT.set(Some(Input {
            hwnd,
            act,
            own_hook,
            active: false,
            settings,
            engine: GestureEngine::new(settings),
            hold: HoldTracker::new(settings.enabled, settings.hold_key),
            hold_started: 0,
            hold_ended: 0,
            pad: ptp::Reader::default(),
            touchpad: false,
            keyboard_hook: null_mut(),
            mouse_hook: null_mut(),
            buttons: 0,
            dpi_scale: 1.0,
            alt_masked: false,
            waiting: vec![],
        }));
        HOLD_VK.store(settings.hold_key.vk(), Release);
        HELD.store(false, Release);
        WINDOW.store(hwnd as isize, Release);
        touchpad_changed();
        WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION);
        let (event, flags) = (EVENT_SYSTEM_DESKTOPSWITCH, WINEVENT_OUTOFCONTEXT);
        let switches = SetWinEventHook(event, event, null_mut(), Some(desktop_switched), 0, 0, flags);
        // Settings may have changed before the window was there.
        tell(IN_CONFIGURE);

        listen(role);

        WINDOW.store(0, Release);
        with(|i| i.deactivate());
        UnhookWinEvent(switches);
        WTSUnRegisterSessionNotification(hwnd);
        DestroyWindow(hwnd);
    }
}

/// Handles messages until `IN_QUIT`, and takes turns with other programs meanwhile.
unsafe fn listen(role: Role) {
    let mut turn = Turn::new(role);
    if turn.is_none() {
        with(|i| i.activate()); // nobody to agree with
    }
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    while !STOPPING.load(Acquire) {
        while unsafe { PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) } != 0 {
            if msg.message == WM_QUIT {
                return;
            }
            unsafe { DispatchMessageW(&msg) };
        }
        let handle = turn.as_ref().and_then(|t| t.handle());
        let handles = handle.as_slice();
        let (count, wake) = (handles.len() as u32, QS_ALLINPUT);
        let got = unsafe { MsgWaitForMultipleObjectsEx(count, handles.as_ptr(), INFINITE, wake, MWMO_INPUTAVAILABLE) };
        // The mutex counts as ours too if its last owner crashed.
        if let Some(t) = turn.as_mut().filter(|_| count == 1 && matches!(got, WAIT_OBJECT_0 | WAIT_ABANDONED_0)) {
            if t.mine() {
                with(|i| i.deactivate()); // before the other program starts
            }
            t.next();
            if t.mine() {
                with(|i| i.activate());
            }
        }
    }
}
