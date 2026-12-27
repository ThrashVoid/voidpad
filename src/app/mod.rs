//! VoidPad for Windows. This thread owns the tray icon, the settings window and
//! the pill. `voidpad_core` listens to the keyboard and the touchpad and presses
//! the media keys on threads of its own.

mod a11y;
mod gfx;
mod osd;
mod paint;
#[cfg(feature = "devtools")]
mod snapshot;
mod store;
mod system;
mod trouble;
mod ui;
mod util;

use crate::gesture::{Action, Gesture};
use crate::settings::Settings;
use crate::view::{Change, Model};
use paint::Symbol;
use std::cell::RefCell;
use std::ptr::{null, null_mut};
use std::time::Duration;
use util::{instance, now_ms, post, wide};
use voidpad_core::{Event, Listener, Options, Role};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const MAIN_CLASS: &str = "VoidPadMain";
const WM_TRAY: u32 = WM_APP + 1;
// These two are also sent by other versions of VoidPad, so they must not change.
const WM_VP_SHOW: u32 = WM_APP + 4;
const WM_VP_QUIT: u32 = WM_APP + 5;

// What the listener tells, see `pass_on`.
const WM_HOLD: u32 = WM_APP + 20; // wparam: 1 held, 0 released
const WM_FIRED: u32 = WM_APP + 21; // wparam: index in Gesture::ALL, lparam: media id
const WM_FINGERS: u32 = WM_APP + 22;
const WM_TOUCHPAD: u32 = WM_APP + 23; // wparam: 1 connected
const WM_LISTENING: u32 = WM_APP + 24; // wparam: 1 the keyboard hook works
const WM_VOLUME: u32 = WM_APP + 30; // wparam: percent or UNKNOWN, lparam: 1 muted, 2 moved
const WM_MEDIA: u32 = WM_APP + 31; // wparam: media id
/// The speaker did not tell its volume.
const UNKNOWN: usize = 1000;

const TIMER_RESULT: usize = 1;
const TIMER_SAVE: usize = 2;
const TIMER_TRAY: usize = 3;
/// How long the window says what the last gesture did.
const RESULT_MS: u32 = 4000;

const NIN_KEYSELECT: u32 = NIN_SELECT | 1;
const MENU_OPEN: usize = 1;
const MENU_SWITCH: usize = 2;
const MENU_QUIT: usize = 3;

struct Core {
    hwnd: HWND,
    settings: Settings,
    startup: bool,
    touchpad: bool,
    listening: bool,
    held: bool,
    result: Option<String>,
    /// The last track change or play/pause, waiting for the title.
    asked: Option<(u32, Action, u64)>,
    icons: [HICON; 2],
    taskbar_created: u32,
    unsaved: bool,
    /// The settings file could not be read. Only replace it if the user changes something.
    unreadable: bool,
    quitting: bool,
}

thread_local! {
    static CORE: RefCell<Option<Core>> = const { RefCell::new(None) };
    static LISTENER: RefCell<Option<Listener>> = const { RefCell::new(None) };
}

/// Only for a moment: nothing in Windows that can call back may run inside `f`.
fn with<R>(f: impl FnOnce(&mut Core) -> R) -> Option<R> {
    CORE.try_with(|c| c.try_borrow_mut().ok().and_then(|mut c| c.as_mut().map(f))).ok().flatten()
}

fn listener<R>(f: impl FnOnce(&Listener) -> R) -> Option<R> {
    LISTENER.with_borrow(|l| l.as_ref().map(f))
}

/// Hands an event from the listener's threads to this one.
fn pass_on(hwnd: isize, event: Event) {
    let (msg, wp, lp) = match event {
        Event::Active(_) => return, // the app goes first, so it always is
        Event::Hold(held) => (WM_HOLD, held as usize, 0),
        Event::Fired { gesture, id, .. } => {
            (WM_FIRED, Gesture::ALL.iter().position(|&g| g == gesture).unwrap_or(0), id as isize)
        }
        Event::Fingers => (WM_FINGERS, 0, 0),
        Event::Touchpad(here) => (WM_TOUCHPAD, here as usize, 0),
        Event::Listening(works) => (WM_LISTENING, works as usize, 0),
        Event::Volume { level, muted, moved } => {
            (WM_VOLUME, level.map_or(UNKNOWN, |l| l as usize), muted as isize | (moved as isize) << 1)
        }
        Event::Playing { id } => (WM_MEDIA, id as usize, 0),
    };
    post(hwnd as HWND, msg, wp, lp);
}

impl Core {
    fn model(&self) -> Model {
        Model {
            settings: self.settings,
            startup: self.startup,
            touchpad: self.touchpad,
            listening: self.listening,
            held: self.held,
            result: self.result.clone(),
        }
    }
}

// ---- Start -------------------------------------------------------------------

/// Finds the VoidPad that is already running. It may have only just started.
fn find_running() -> Option<HWND> {
    for _ in 0..20 {
        let hwnd = unsafe { FindWindowW(wide(MAIN_CLASS).as_ptr(), null()) };
        if !hwnd.is_null() {
            return Some(hwnd);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    None
}

/// Asks a running VoidPad to open its window or to quit.
fn tell_running(quit: bool, quiet: bool) {
    let Some(hwnd) = find_running() else {
        if !quit && !quiet {
            trouble::say(NO_ANSWER);
        }
        return;
    };
    unsafe {
        if quit {
            post(hwnd, WM_VP_QUIT, 0, 0);
            // The installer wants to replace the file, so wait until it is free.
            for _ in 0..50 {
                if IsWindow(hwnd) == 0 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        } else if !quiet {
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            AllowSetForegroundWindow(pid);
            // Posting always seems to work, even if nobody reads the message.
            let answers = SendMessageTimeoutW(hwnd, WM_NULL, 0, 0, SMTO_ABORTIFHUNG, 3000, null_mut()) != 0;
            if !post(hwnd, WM_VP_SHOW, 0, 0) || !answers {
                trouble::say(NO_ANSWER);
            }
        }
    }
}

const NO_ANSWER: &str = "VoidPad is already running, but it doesn't answer.\n\n\
    Press Ctrl+Shift+Esc, choose VoidPad in the list, then \"End task\", and start VoidPad again.";

pub fn run() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |a: &str| args.iter().any(|x| x.eq_ignore_ascii_case(a));
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        #[cfg(feature = "devtools")]
        if let Some(i) = args.iter().position(|a| a == "--snapshot") {
            let token = gfx::startup();
            snapshot::run(args.get(i + 1).map_or(".", |s| s));
            return gfx::shutdown(token);
        }

        if has("--crashed") {
            return trouble::show_crash();
        }
        trouble::watch();

        // One VoidPad per user is enough.
        let mutex = CreateMutexW(null(), 0, wide(r"Local\VoidPad.SingleInstance").as_ptr());
        let error = GetLastError();
        if error == ERROR_ALREADY_EXISTS || (mutex.is_null() && error == ERROR_ACCESS_DENIED) {
            return tell_running(has("--quit"), has("--tray"));
        }
        if has("--quit") {
            return;
        }

        CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
        let gdiplus = gfx::startup();
        let class = wide(MAIN_CLASS);
        let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance(), lpszClassName: class.as_ptr(), ..std::mem::zeroed() };
        RegisterClassW(&wc);
        let taskbar_created = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
        // Hidden; it owns the tray icon and hears about changes in Windows.
        let name = wide("VoidPad");
        let (ex, style) = (WS_EX_TOOLWINDOW, WS_OVERLAPPED);
        let hwnd = CreateWindowExW(ex, class.as_ptr(), name.as_ptr(), style, 0, 0, 0, 0, null_mut(), null_mut(), instance(), null());

        if hwnd.is_null() {
            return trouble::say("VoidPad could not start, because Windows did not give it a window. Restarting the PC may help.");
        }
        // A VoidPad that runs as administrator still listens to one that does not.
        for m in [WM_VP_SHOW, WM_VP_QUIT, WM_NULL] {
            ChangeWindowMessageFilterEx(hwnd, m, MSGFLT_ALLOW, null_mut());
        }

        #[cfg(feature = "devtools")]
        match args.iter().position(|a| a == "--crash").and_then(|i| args.get(i + 1)).map(|s| s.as_str()) {
            Some("panic") => panic!("a test"),
            Some(_) => std::ptr::write_volatile(8 as *mut u32, 1),
            None => {}
        }

        let loaded = store::load();
        let settings = loaded.settings;
        CORE.set(Some(Core {
            hwnd,
            settings,
            startup: store::starts_with_windows(),
            touchpad: voidpad_core::touchpad_present(),
            listening: true,
            held: false,
            result: None,
            asked: None,
            icons: load_icons(),
            taskbar_created,
            unsaved: loaded.first_run,
            unreadable: loaded.unreadable,
            quitting: false,
        }));
        let main = hwnd as isize;
        LISTENER.set(voidpad_core::start(Options::new(Role::App, settings), move |e| pass_on(main, e)));
        add_tray_icon();
        save();
        if loaded.first_run || !has("--tray") {
            open_window();
        }

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        save();
        drop(LISTENER.take());
        osd::close();
        tray(NIM_DELETE);
        gfx::shutdown(gdiplus);
        DestroyWindow(hwnd);
        CloseHandle(mutex);
        // The other threads may be waiting for a player or a speaker.
        std::process::exit(0);
    }
}

// ---- The settings window ---------------------------------------------------------

fn open_window() {
    listener(|l| l.watch(true));
    if let Some(m) = with(|c| c.model()) {
        ui::open(m);
    }
}

fn refresh_window() {
    if ui::is_open()
        && let Some(m) = with(|c| c.model())
    {
        ui::set(m);
    }
}

/// The user changed something in the window or the tray menu.
fn changed(change: Change) {
    match change {
        Change::Settings(s) => {
            let hwnd = with(|c| {
                c.settings = s;
                c.unreadable = false;
                let waiting = std::mem::replace(&mut c.unsaved, true);
                (!waiting).then_some(c.hwnd)
            });
            listener(|l| l.configure(s));
            tray(NIM_MODIFY);
            // Dragging the slider changes a lot in a short time.
            if let Some(hwnd) = hwnd.flatten() {
                unsafe { SetTimer(hwnd, TIMER_SAVE, 300, None) };
            }
        }
        Change::Startup(on) => {
            let real = store::set_starts_with_windows(on);
            with(|c| c.startup = real);
        }
        Change::Close => {}
    }
    refresh_window();
}

fn save() {
    let Some(s) = with(|c| std::mem::take(&mut c.unsaved).then_some(c.settings)).flatten() else { return };
    if store::save(&s) {
        return;
    }
    // Perhaps a virus scanner or a backup has the file open. Try again soon.
    let hwnd = with(|c| {
        c.unsaved = true;
        c.hwnd
    });
    if let Some(hwnd) = hwnd {
        unsafe { SetTimer(hwnd, TIMER_SAVE, 5000, None) };
    }
}

/// The window came to the front.
fn window_active() {
    // The user may have switched it off in Task Manager meanwhile.
    let startup = store::starts_with_windows();
    let changed = with(|c| std::mem::replace(&mut c.startup, startup) != startup);
    listener(|l| l.refresh_hooks());
    if changed == Some(true) {
        refresh_window();
    }
}

/// The window was closed. The first time, tell where VoidPad went.
fn window_closed() {
    listener(|l| l.watch(false));
    let first = with(|c| {
        let first = !c.quitting && !c.settings.tray_hint_seen;
        if first {
            c.settings.tray_hint_seen = true;
            c.unsaved |= !c.unreadable;
        }
        first
    });
    save();
    if first == Some(true) {
        osd::show(osd::Message {
            id: 0,
            symbol: Symbol::Tray,
            title: "VoidPad is still on".into(),
            detail: "Open it from the tray, next to the clock".into(),
            level: None,
            stay_ms: 6000,
        });
    }
}

// ---- What gestures did ---------------------------------------------------------------

/// Says it in the window and in the pill.
fn report(result: String, message: osd::Message) {
    let Some((hwnd, show)) = with(|c| {
        c.result = Some(result);
        (c.hwnd, c.settings.show_feedback)
    }) else {
        return;
    };
    unsafe { SetTimer(hwnd, TIMER_RESULT, RESULT_MS, None) };
    if show {
        osd::show(message);
    }
    refresh_window();
}

fn fired(gesture: usize, id: u32) {
    let Some(&g) = Gesture::ALL.get(gesture) else { return };
    ui::fired(g);
    let Some(action) = with(|c| {
        let action = g.action(&c.settings)?;
        c.asked = (id != 0).then_some((id, action, now_ms()));
        Some(action)
    })
    .flatten() else {
        return;
    };
    // The volume says something itself, once it knows the new level.
    if id != 0 {
        let title = action.label().to_string();
        let symbol = Symbol::of(Some(action));
        let message = osd::Message { id, symbol, title: title.clone(), detail: String::new(), level: None, stay_ms: 1700 };
        report(title, message);
    }
}

fn volume(level: usize, flags: isize) {
    let (muted, moved) = (flags & 1 != 0, flags & 2 != 0);
    let known = level != UNKNOWN;
    let result = match (known, muted) {
        (true, true) if moved => format!("Volume {level}%, muted"),
        (true, true) => "Muted".into(),
        (true, false) => format!("Volume {level}%"),
        (false, _) if moved => "Volume changed".into(),
        (false, _) => "Mute switched".into(),
    };
    let symbol = if muted { Symbol::Muted } else { Symbol::Speaker };
    let level = known.then_some(level as f32 / 100.0);
    report(result.clone(), osd::Message { id: 0, symbol, title: result, detail: String::new(), level, stay_ms: 1400 });
}

fn playing(id: u32) {
    let action = with(|c| c.asked.filter(|a| a.0 == id && now_ms().saturating_sub(a.2) < 3000)).flatten().map(|a| a.1);
    let (Some(action), Some(now)) = (action, voidpad_core::now_playing()) else { return };
    let song = now.title;
    let by = if now.artist.is_empty() { String::new() } else { format!(" by {}", now.artist) };
    let (symbol, title, detail, result) = if action == Action::PlayPause {
        let (symbol, word) = if now.playing { (Symbol::Play, "Playing") } else { (Symbol::Pause, "Paused") };
        let result = if song.is_empty() { word.to_string() } else { format!("{word}: {song}{by}") };
        (symbol, word.to_string(), song, result)
    } else if song.is_empty() {
        return;
    } else {
        let result = format!("{}: {song}{by}", action.label());
        (Symbol::of(Some(action)), song, now.artist, result)
    };
    report(result, osd::Message { id, symbol, title, detail, level: None, stay_ms: 1700 });
}

// ---- The tray icon ------------------------------------------------------------------------

/// In the size the taskbar shows them.
fn load_icons() -> [HICON; 2] {
    unsafe {
        let taskbar = FindWindowW(wide("Shell_TrayWnd").as_ptr(), null());
        let dpi = if taskbar.is_null() { GetDpiForSystem() } else { GetDpiForWindow(taskbar) };
        let size = GetSystemMetricsForDpi(SM_CXSMICON, dpi.max(96));
        [1usize, 2].map(|id| LoadImageW(instance(), id as _, IMAGE_ICON, size, size, 0) as HICON)
    }
}

fn tray(what: NOTIFY_ICON_MESSAGE) -> bool {
    let Some((hwnd, icon, tip)) = with(|c| {
        let s = &c.settings;
        let tip = if s.enabled { format!("VoidPad: hold {} and swipe", s.hold_key.label()) } else { "VoidPad: gestures are off".into() };
        (c.hwnd, c.icons[!s.enabled as usize], tip)
    }) else {
        return false;
    };
    unsafe {
        let mut n: NOTIFYICONDATAW = std::mem::zeroed();
        n.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        n.hWnd = hwnd;
        n.uID = 1;
        n.uCallbackMessage = WM_TRAY;
        n.hIcon = icon;
        n.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        if matches!(what, NIM_ADD | NIM_MODIFY) {
            n.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
            for (to, from) in n.szTip.iter_mut().zip(tip.encode_utf16().take(127)) {
                *to = from;
            }
        }
        Shell_NotifyIconW(what, &n) != 0
    }
}

/// While Windows starts, the taskbar may not be ready yet.
fn add_tray_icon() {
    let there = tray(NIM_ADD) || tray(NIM_MODIFY);
    if there {
        tray(NIM_SETVERSION);
    }
    if let Some(hwnd) = with(|c| c.hwnd) {
        unsafe {
            if there {
                KillTimer(hwnd, TIMER_TRAY);
            } else {
                SetTimer(hwnd, TIMER_TRAY, 2000, None);
            }
        }
    }
}

fn reload_icons() {
    let new = load_icons();
    let old = with(|c| std::mem::replace(&mut c.icons, new));
    tray(NIM_MODIFY);
    for icon in old.into_iter().flatten() {
        unsafe { DestroyIcon(icon) };
    }
}

fn tray_menu(x: i32, y: i32) {
    let Some((hwnd, on)) = with(|c| (c.hwnd, c.settings.enabled)) else { return };
    let picked = unsafe {
        let menu = CreatePopupMenu();
        let add = |id, text: &str| AppendMenuW(menu, MF_STRING, id, wide(text).as_ptr());
        add(MENU_OPEN, "Open VoidPad");
        add(MENU_SWITCH, if on { "Turn off gestures" } else { "Turn on gestures" });
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        add(MENU_QUIT, "Quit VoidPad");
        SetMenuDefaultItem(menu, MENU_OPEN as u32, 0);
        // Without this, the menu would stay open when the user clicks elsewhere.
        SetForegroundWindow(hwnd);
        let side = if GetSystemMetrics(SM_MENUDROPALIGNMENT) != 0 { TPM_RIGHTALIGN } else { TPM_LEFTALIGN };
        let picked = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN | side, x, y, 0, hwnd, null());
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);
        picked as usize
    };
    match picked {
        MENU_OPEN => open_window(),
        MENU_SWITCH => {
            // It may have changed while the menu was open.
            if let Some(s) = with(|c| Settings { enabled: !on, ..c.settings }) {
                changed(Change::Settings(s));
            }
        }
        MENU_QUIT => quit(),
        _ => {
            tray(NIM_SETFOCUS);
        }
    }
}

fn quit() {
    with(|c| c.quitting = true);
    ui::close();
    unsafe { PostQuitMessage(0) };
}

// ---- Messages ------------------------------------------------------------------------------

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_HOLD => {
            let held = wp == 1;
            with(|c| {
                c.held = held;
                if held {
                    c.result = None;
                }
            });
            if !held {
                ui::released();
            }
            refresh_window();
        }
        WM_FIRED => fired(wp, lp as u32),
        WM_FINGERS => {
            if let Some(f) = listener(|l| l.fingers()).flatten() {
                ui::frame(f);
            }
        }
        WM_TOUCHPAD => {
            with(|c| c.touchpad = wp == 1);
            refresh_window();
        }
        WM_LISTENING => {
            if with(|c| std::mem::replace(&mut c.listening, wp == 1) != (wp == 1)) == Some(true) {
                refresh_window();
            }
        }
        WM_VOLUME => volume(wp, lp),
        WM_MEDIA => playing(wp as u32),
        WM_VP_SHOW => open_window(),
        WM_VP_QUIT => quit(),
        WM_TIMER => {
            unsafe { KillTimer(hwnd, wp) };
            match wp {
                TIMER_RESULT => {
                    with(|c| c.result = None);
                    refresh_window();
                }
                TIMER_SAVE => save(),
                TIMER_TRAY => add_tray_icon(),
                _ => {}
            }
        }
        WM_TRAY => {
            let (x, y) = ((wp & 0xFFFF) as i16 as i32, ((wp >> 16) & 0xFFFF) as i16 as i32);
            match (lp & 0xFFFF) as u32 {
                WM_CONTEXTMENU => tray_menu(x, y),
                NIN_SELECT | NIN_KEYSELECT => open_window(),
                _ => {}
            }
        }
        WM_ENDSESSION if wp != 0 => {
            save();
            tray(NIM_DELETE);
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED => reload_icons(),
        _ => {
            // Explorer restarted and forgot the icon.
            if msg != 0 && with(|c| c.taskbar_created) == Some(msg) {
                reload_icons();
                add_tray_icon();
            } else {
                return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
            }
        }
    }
    0
}
