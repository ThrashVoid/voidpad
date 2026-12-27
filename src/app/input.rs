//! Everything that comes from the keyboard, the touchpad and the mouse, on a
//! thread of its own. That thread never paints, reads files or waits for other
//! programs, because Windows waits for it with every key and every mouse move.
//!
//! The hooks can run inside `SendInput`, so nothing is sent while the state is
//! borrowed.

use super::util::{event_ms, instance, now_ms, post, wide};
use super::{audio, media, ptp};
use crate::gesture::{Action, Button, Fired, Finger, GestureEngine};
use crate::hold::{Do, HoldTracker};
use crate::live::PadFrame;
use crate::settings::Settings;
use std::cell::RefCell;
use std::ptr::{null, null_mut};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering::*};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromPoint};
use windows_sys::Win32::System::RemoteDesktop::*;
use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST};
use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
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

// Messages to the main window.
pub const UI_HOLD: u32 = WM_APP + 20; // wparam: 1 held, 0 released
pub const UI_FIRED: u32 = WM_APP + 21; // wparam: index in Gesture::ALL, lparam: media id
pub const UI_LIVE: u32 = WM_APP + 22;
pub const UI_TOUCHPAD: u32 = WM_APP + 23; // wparam: 1 connected
pub const UI_LISTENING: u32 = WM_APP + 24; // wparam: 1 the keyboard hook works

static WINDOW: AtomicIsize = AtomicIsize::new(0);
static SETTINGS: Mutex<Option<Settings>> = Mutex::new(None);
static LIVE: Mutex<Option<PadFrame>> = Mutex::new(None);
/// Someone looks at the picture of the pad.
static WATCHED: AtomicBool = AtomicBool::new(false);
static MEDIA_ID: AtomicU32 = AtomicU32::new(0);

struct Input {
    hwnd: HWND,
    main: HWND,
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

pub fn start(main: isize, settings: Settings) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || run(main as HWND, settings))
}

fn tell(msg: u32) {
    post(WINDOW.load(Acquire) as HWND, msg, 0, 0);
}

pub fn configure(s: Settings) {
    *SETTINGS.lock().unwrap_or_else(|e| e.into_inner()) = Some(s);
    tell(IN_CONFIGURE);
}

/// Windows quietly drops a hook that was too slow, so set it anew now and then.
pub fn refresh_hooks() {
    tell(IN_REHOOK);
}

pub fn stop() {
    tell(IN_QUIT);
}

pub fn watch(on: bool) {
    WATCHED.store(on, Release);
}

pub fn live_frame() -> Option<PadFrame> {
    LIVE.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// Presses the volume keys, for when the speaker cannot be reached directly.
/// Each press is two percent.
pub fn volume_keys(percent: i32, mute: bool) {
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

fn again(k: &KBDLLHOOKSTRUCT) -> INPUT {
    let extended = if k.flags & LLKHF_EXTENDED != 0 { KEYEVENTF_EXTENDEDKEY } else { 0 };
    key(k.vkCode as u16, (k.scanCode & 0xFF) as u16, extended)
}

// ---- The keyboard -----------------------------------------------------------------

impl Input {
    fn start_hold(&mut self, t: u64) {
        self.engine.hold_start(t);
        self.hold_started = t;
        self.alt_masked = false;
        post(self.hwnd, IN_HOLD, 1, 0);
    }

    fn end_hold(&mut self, t: u64) {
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
    let pass = || unsafe { CallNextHookEx(null_mut(), code, wp, lp) };
    if code != HC_ACTION as i32 {
        return pass();
    }
    let k = unsafe { *(lp as *const KBDLLHOOKSTRUCT) };
    // On keyboards with AltGr, Windows adds a Left Ctrl nobody pressed.
    let made_up = k.vkCode == VK_LCONTROL as u32 && k.scanCode & 0x200 != 0;
    if k.dwExtraInfo == MAGIC || made_up {
        return pass();
    }
    let down = matches!(wp as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
    let done = with(|i| {
        let t = event_ms(k.time);
        let used = i.engine.had_activity();
        let reply = i.hold.key(t, k.vkCode, down, used);
        let mut mask = false;
        for d in &reply.tasks {
            match d {
                Do::Start => i.start_hold(t),
                Do::End => {
                    let plain = !used && t.saturating_sub(i.hold_started) < ALT_PRESS_MS;
                    mask = i.settings.hold_key.is_alt() && k.vkCode == i.settings.hold_key.vk() && !plain && !i.alt_masked;
                    i.end_hold(t);
                }
                _ => {}
            }
        }
        (reply, mask)
    });
    let Some((reply, mask)) = done else { return pass() };
    if mask {
        mask_alt();
    }
    let mut keys = vec![];
    for d in &reply.tasks {
        match d {
            Do::PressCapsLock => keys.extend([key(VK_CAPITAL, 0x3A, 0), key(VK_CAPITAL, 0x3A, KEYEVENTF_KEYUP)]),
            Do::Resend => keys.push(again(&k)),
            _ => {}
        }
    }
    if !keys.is_empty() {
        send(&keys);
    }
    if reply.swallow { 1 } else { pass() }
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
            post(self.main, UI_LIVE, 0, 0);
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
        if self.hold.held() {
            return;
        }
        let new = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), instance(), 0) };
        if !new.is_null() {
            let old = std::mem::replace(&mut self.keyboard_hook, new);
            if !old.is_null() {
                unsafe { UnhookWindowsHookEx(old) };
            }
        }
        post(self.main, UI_LISTENING, !self.keyboard_hook.is_null() as usize, 0);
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
    let Some((main, mask)) = with(|i| {
        let mask = !fired.is_empty() && i.hold.held() && i.settings.hold_key.is_alt() && !std::mem::replace(&mut i.alt_masked, true);
        (i.main, mask)
    }) else {
        return;
    };
    if mask {
        mask_alt();
    }
    for f in fired {
        let next_id = || MEDIA_ID.fetch_add(1, Relaxed).wrapping_add(1);
        let mut id = 0;
        match f.action {
            Action::VolumeUp => audio::change(f.steps as i32),
            Action::VolumeDown => audio::change(-(f.steps as i32)),
            Action::Mute => audio::toggle_mute(),
            Action::PlayPause => {
                id = next_id();
                press(VK_MEDIA_PLAY_PAUSE);
                media::ask(media::Ask::PlayPause, id);
            }
            Action::Next | Action::Previous => {
                id = next_id();
                press(if f.action == Action::Next { VK_MEDIA_NEXT_TRACK } else { VK_MEDIA_PREV_TRACK });
                media::ask(media::Ask::Track, id);
            }
        }
        let gesture = crate::gesture::Gesture::ALL.iter().position(|&g| g == f.gesture).unwrap_or(0);
        post(main, UI_FIRED, gesture, id as isize);
    }
}

fn touchpad_changed() {
    let here = ptp::present();
    let main = with(|i| {
        i.pad.reset();
        i.touchpad = here;
        i.main
    });
    if let Some(main) = main {
        post(main, UI_TOUCHPAD, here as usize, 0);
    }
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
                let main = with(|i| {
                    if wp == 1 {
                        i.hook_mouse();
                    }
                    i.main
                });
                if wp == 1 {
                    SetTimer(hwnd, TIMER_HOLD, 50, None);
                    media::ask(media::Ask::Before, 0);
                }
                if let Some(main) = main {
                    post(main, UI_HOLD, wp, 0);
                }
                return 0;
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

fn run(main: HWND, settings: Settings) {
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
            post(main, UI_LISTENING, 0, 0);
            return;
        }
        INPUT.set(Some(Input {
            hwnd,
            main,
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
        WINDOW.store(hwnd as isize, Release);
        ptp::register(hwnd);
        touchpad_changed();
        WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION);
        let (event, flags) = (EVENT_SYSTEM_DESKTOPSWITCH, WINEVENT_OUTOFCONTEXT);
        SetWinEventHook(event, event, null_mut(), Some(desktop_switched), 0, 0, flags);
        with(|i| i.hook_keyboard());
        // Settings may have changed before the window was there.
        tell(IN_CONFIGURE);

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            DispatchMessageW(&msg);
        }
        WINDOW.store(0, Release);
        with(|i| {
            i.unhook_mouse();
            UnhookWindowsHookEx(i.keyboard_hook);
        });
        DestroyWindow(hwnd);
    }
}
