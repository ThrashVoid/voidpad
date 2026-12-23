//! VoidPad for Windows: tray app, keyboard/mouse hooks, touchpad input and
//! media keys. Everything runs on one thread; the hooks only record input and
//! post messages, so they stay fast.

mod audio;
mod config;
mod gfx;
mod osd;
mod ptp;
mod ui;
mod util;

use crate::gesture::{Action, GestureEngine};
use config::Config;
use std::cell::Cell;
use util::{now_ms, wide};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::RemoteDesktop::*;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Input::HRAWINPUT;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const MAIN_CLASS: &str = "VoidPadMain";
const WM_TRAY: u32 = WM_APP + 1;
const WM_VP_ACTION: u32 = WM_APP + 2;
const WM_VP_CAPS: u32 = WM_APP + 3;
const WM_VP_SHOW: u32 = WM_APP + 4;
const WM_VP_QUIT: u32 = WM_APP + 5;
const WM_VP_HOLD: u32 = WM_APP + 6;
const TIMER_HOLD: usize = 1;
const TIMER_DEVICES: usize = 2;
/// Marks input VoidPad sends itself, so its own hooks let it through.
const MAGIC: usize = 0x564F_4944; // "VOID"
const CAPS_TAP_MS: u64 = 1000;
const CAPS_WATCHDOG_MS: u64 = 3000;

const NIN_KEYSELECT: u32 = NIN_SELECT | 1;
const MENU_SETTINGS: usize = 1;
const MENU_ENABLED: usize = 2;
const MENU_QUIT: usize = 3;

pub struct Hold {
    pub held: bool,
    pub start: u64,
    last_down: u64,
    other_key: bool,
    anchor: POINT,
    dpi_scale: f32,
    /// Mouse buttons whose "down" we swallowed; their "up" is swallowed too.
    blocked_buttons: u8,
}

pub struct App {
    pub hinst: HINSTANCE,
    hwnd: HWND,
    pub cfg: Config,
    engine: GestureEngine,
    pub hold: Hold,
    ptp: ptp::PtpReader,
    pub touchpad_present: bool,
    osd: &'static mut osd::Osd,
    pub ui: Option<ui::Ui>,
    pub last_action: Option<(Action, u64)>,
    kb_hook: HHOOK,
    mouse_hook: HHOOK,
    taskbar_created: u32,
    icon_on: HICON,
    icon_off: HICON,
    actions: Vec<Action>,
    frames: Vec<ptp::Frame>,
}

thread_local! {
    static APP: Cell<*mut App> = const { Cell::new(std::ptr::null_mut()) };
}

/// The single App, owned by the UI thread for the life of the process.
pub fn state() -> Option<&'static mut App> {
    let p = APP.with(|c| c.get());
    if p.is_null() { None } else { Some(unsafe { &mut *p }) }
}

pub fn apply_config(app: &mut App) {
    app.engine.configure(app.cfg.engine());
    app.cfg.save();
    if !app.cfg.enabled && app.hold.held {
        end_hold(app, now_ms());
    }
    update_tray(app, NIM_MODIFY);
    ui::refresh(app);
}

pub fn run() {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let args: Vec<String> = std::env::args().skip(1).collect();
        let has = |a: &str| args.iter().any(|x| x.eq_ignore_ascii_case(a));

        // One instance only. A second launch opens the first one's settings,
        // or asks it to quit (the installer uses --quit).
        let mutex_name = wide("Local\\VoidPad.SingleInstance");
        let _mutex = CreateMutexW(std::ptr::null(), 0, mutex_name.as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let other = FindWindowW(wide(MAIN_CLASS).as_ptr(), std::ptr::null());
            if !other.is_null() {
                if has("--quit") {
                    PostMessageW(other, WM_VP_QUIT, 0, 0);
                } else if !has("--tray") {
                    PostMessageW(other, WM_VP_SHOW, 0, 0);
                }
            }
            return;
        }
        if has("--quit") {
            return;
        }

        CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        let gdip = gfx::startup();
        let hinst = GetModuleHandleW(std::ptr::null()) as HINSTANCE;

        let cls = wide(MAIN_CLASS);
        let wc = WNDCLASSW { lpfnWndProc: Some(main_proc), hInstance: hinst, lpszClassName: cls.as_ptr(), ..std::mem::zeroed() };
        RegisterClassW(&wc);
        ui::register(hinst);

        let (cfg, existed) = Config::load();
        let mut engine = GestureEngine::default();
        engine.configure(cfg.engine());

        let osd = osd::install(Box::new(osd::Osd::new(hinst)));
        let app = Box::new(App {
            hinst,
            hwnd: std::ptr::null_mut(),
            cfg,
            engine,
            hold: Hold { held: false, start: 0, last_down: 0, other_key: false, anchor: POINT { x: 0, y: 0 }, dpi_scale: 1.0, blocked_buttons: 0 },
            ptp: ptp::PtpReader::default(),
            touchpad_present: ptp::PtpReader::present(),
            osd,
            ui: None,
            last_action: None,
            kb_hook: std::ptr::null_mut(),
            mouse_hook: std::ptr::null_mut(),
            taskbar_created: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
            icon_on: load_icon(hinst, 1),
            icon_off: load_icon(hinst, 2),
            actions: Vec::with_capacity(8),
            frames: Vec::with_capacity(8),
        });
        let app: &'static mut App = Box::leak(app);
        APP.with(|c| c.set(app as *mut App));

        // A hidden top-level window: tray owner and Raw Input target.
        app.hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            cls.as_ptr(),
            wide("VoidPad").as_ptr(),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinst,
            std::ptr::null(),
        );
        ptp::PtpReader::register(app.hwnd);
        WTSRegisterSessionNotification(app.hwnd, NOTIFY_FOR_THIS_SESSION);
        app.kb_hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(kb_proc), hinst, 0);
        app.mouse_hook = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), hinst, 0);
        update_tray(app, NIM_ADD);

        if !existed {
            app.cfg.save();
        }
        if !has("--tray") || !existed {
            ui::open(app);
        }

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        UnhookWindowsHookEx(app.kb_hook);
        UnhookWindowsHookEx(app.mouse_hook);
        update_tray(app, NIM_DELETE);
        gfx::shutdown(gdip);
    }
}

fn load_icon(hinst: HINSTANCE, id: u16) -> HICON {
    unsafe {
        let cx = GetSystemMetrics(SM_CXSMICON);
        let cy = GetSystemMetrics(SM_CYSMICON);
        LoadImageW(hinst, id as usize as *const u16, IMAGE_ICON, cx, cy, 0) as HICON
    }
}

fn copy_wide(dst: &mut [u16], s: &str) {
    let w: Vec<u16> = s.encode_utf16().take(dst.len() - 1).collect();
    dst[..w.len()].copy_from_slice(&w);
    dst[w.len()] = 0;
}

fn update_tray(app: &App, op: NOTIFY_ICON_MESSAGE) {
    unsafe {
        let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = app.hwnd;
        nid.uID = 1;
        if op != NIM_DELETE {
            nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
            nid.uCallbackMessage = WM_TRAY;
            nid.hIcon = if app.cfg.enabled { app.icon_on } else { app.icon_off };
            let tip = if app.cfg.enabled {
                format!("VoidPad: hold {} and swipe", app.cfg.hold_key.label())
            } else {
                "VoidPad (paused)".to_string()
            };
            copy_wide(&mut nid.szTip, &tip);
        }
        Shell_NotifyIconW(op, &nid);
        if op == NIM_ADD {
            nid.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            Shell_NotifyIconW(NIM_SETVERSION, &nid);
        }
    }
}

fn tray_menu(app: &mut App, x: i32, y: i32) {
    unsafe {
        let m = CreatePopupMenu();
        AppendMenuW(m, MF_STRING, MENU_SETTINGS, wide("Open VoidPad").as_ptr());
        AppendMenuW(m, MF_STRING | if app.cfg.enabled { MF_CHECKED } else { MF_UNCHECKED }, MENU_ENABLED, wide("Enabled").as_ptr());
        AppendMenuW(m, MF_SEPARATOR, 0, std::ptr::null());
        AppendMenuW(m, MF_STRING, MENU_QUIT, wide("Quit VoidPad").as_ptr());
        SetMenuDefaultItem(m, MENU_SETTINGS as u32, 0);
        SetForegroundWindow(app.hwnd);
        let cmd = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN, x, y, 0, app.hwnd, std::ptr::null());
        DestroyMenu(m);
        match cmd as usize {
            MENU_SETTINGS => ui::open(app),
            MENU_ENABLED => {
                app.cfg.enabled = !app.cfg.enabled;
                apply_config(app);
            }
            MENU_QUIT => quit(app),
            _ => {}
        }
    }
}

fn quit(app: &mut App) {
    unsafe {
        if let Some(ui) = &app.ui {
            DestroyWindow(ui.hwnd);
        }
        PostQuitMessage(0);
    }
}

// ---------------------------------------------------------------------------
// Hold key

fn start_hold(app: &mut App, t: u64) {
    let h = &mut app.hold;
    h.held = true;
    h.start = t;
    h.last_down = t;
    h.other_key = false;
    unsafe {
        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        h.anchor = pt;
        let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let (mut dx, mut dy) = (96u32, 96u32);
        if GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) < 0 {
            dx = 96;
        }
        h.dpi_scale = dx as f32 / 96.0;
        SetTimer(app.hwnd, TIMER_HOLD, 50, None);
        PostMessageW(app.hwnd, WM_VP_HOLD, 0, 0);
    }
    app.engine.hold_start(t);
}

fn end_hold(app: &mut App, t: u64) {
    if !app.hold.held {
        return;
    }
    app.hold.held = false;
    app.engine.hold_end(t);
    unsafe {
        KillTimer(app.hwnd, TIMER_HOLD);
        // A plain tap of Caps Lock still toggles Caps Lock.
        if app.cfg.hold_key.swallow()
            && !app.engine.had_activity()
            && !app.hold.other_key
            && t.saturating_sub(app.hold.start) < CAPS_TAP_MS
        {
            PostMessageW(app.hwnd, WM_VP_CAPS, 0, 0);
        }
        PostMessageW(app.hwnd, WM_VP_HOLD, 0, 0);
    }
}

fn post_actions(app: &mut App) {
    for a in app.actions.drain(..) {
        unsafe { PostMessageW(app.hwnd, WM_VP_ACTION, a as usize, 0) };
    }
}

fn action_from(i: usize) -> Option<Action> {
    [Action::Prev, Action::Next, Action::PlayPause, Action::VolUp, Action::VolDown].get(i).copied()
}

fn key_input(vk: u16, up: bool) -> INPUT {
    let mut i: INPUT = unsafe { std::mem::zeroed() };
    i.r#type = INPUT_KEYBOARD;
    i.Anonymous.ki = KEYBDINPUT {
        wVk: vk,
        wScan: 0,
        dwFlags: KEYEVENTF_EXTENDEDKEY | if up { KEYEVENTF_KEYUP } else { 0 },
        time: 0,
        dwExtraInfo: MAGIC,
    };
    i
}

fn tap_key(vk: u16, extended: bool) {
    let mut down = key_input(vk, false);
    let mut up = key_input(vk, true);
    if !extended {
        unsafe {
            down.Anonymous.ki.dwFlags &= !KEYEVENTF_EXTENDEDKEY;
            up.Anonymous.ki.dwFlags &= !KEYEVENTF_EXTENDEDKEY;
        }
    }
    let inputs = [down, up];
    unsafe { SendInput(2, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32) };
}

fn perform(app: &mut App, a: Action) {
    // Releasing Alt after using it alone would open an app's menu bar;
    // an unused key in between stops that.
    if app.hold.held && app.cfg.hold_key.is_alt() {
        tap_key(0xE8, false);
    }
    let vk = match a {
        Action::Prev => VK_MEDIA_PREV_TRACK,
        Action::Next => VK_MEDIA_NEXT_TRACK,
        Action::PlayPause => VK_MEDIA_PLAY_PAUSE,
        Action::VolUp => VK_VOLUME_UP,
        Action::VolDown => VK_VOLUME_DOWN,
    };
    tap_key(vk, true);
    app.last_action = Some((a, now_ms()));
    if app.cfg.show_osd {
        app.osd.show(a);
    }
    ui::refresh(app);
}

// ---------------------------------------------------------------------------
// Hooks

unsafe extern "system" fn kb_proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if code == HC_ACTION as i32 {
            if let Some(app) = state() {
                let k = &*(lp as *const KBDLLHOOKSTRUCT);
                if k.dwExtraInfo != MAGIC && app.cfg.enabled {
                    let msg = wp as u32;
                    let down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
                    let up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
                    let hk = app.cfg.hold_key;
                    if k.vkCode == hk.vk() {
                        let t = now_ms();
                        if down {
                            if app.hold.held {
                                app.hold.last_down = t; // auto-repeat
                            } else {
                                start_hold(app, t);
                            }
                        } else if up {
                            end_hold(app, t);
                        }
                        if hk.swallow() {
                            return 1;
                        }
                    } else if app.hold.held && down {
                        app.hold.other_key = true;
                    }
                }
            }
        }
        CallNextHookEx(std::ptr::null_mut(), code, wp, lp)
    }
}

unsafe extern "system" fn mouse_proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if code == HC_ACTION as i32 {
            if let Some(app) = state() {
                let m = &*(lp as *const MSLLHOOKSTRUCT);
                let msg = wp as u32;
                if m.flags & LLMHF_INJECTED == 0 {
                    // Swallow the matching "up" of any button press we swallowed.
                    let up_bit = match msg {
                        WM_LBUTTONUP => 1,
                        WM_RBUTTONUP => 2,
                        WM_MBUTTONUP => 4,
                        _ => 0,
                    };
                    if up_bit != 0 && app.hold.blocked_buttons & up_bit != 0 {
                        app.hold.blocked_buttons &= !up_bit;
                        return 1;
                    }
                    if app.hold.held && app.cfg.enabled {
                        let t = now_ms();
                        let mut swallow = false;
                        match msg {
                            WM_MOUSEMOVE => {
                                let dx = m.pt.x - app.hold.anchor.x;
                                let dy = m.pt.y - app.hold.anchor.y;
                                if app.cfg.freeze_pointer {
                                    swallow = true; // the cursor stays at the anchor
                                } else {
                                    app.hold.anchor = m.pt;
                                }
                                app.engine.pointer_move(t, dx, dy, app.hold.dpi_scale, &mut app.actions);
                            }
                            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
                                app.hold.blocked_buttons |= match msg {
                                    WM_LBUTTONDOWN => 1,
                                    WM_RBUTTONDOWN => 2,
                                    _ => 4,
                                };
                                app.engine.click(t, &mut app.actions);
                                swallow = true;
                            }
                            WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
                                let delta = ((m.mouseData >> 16) & 0xFFFF) as u16 as i16 as i32;
                                app.engine.wheel(t, delta, msg == WM_MOUSEHWHEEL, &mut app.actions);
                                swallow = true;
                            }
                            _ => {}
                        }
                        post_actions(app);
                        if swallow {
                            return 1;
                        }
                    }
                }
            }
        }
        CallNextHookEx(std::ptr::null_mut(), code, wp, lp)
    }
}

// ---------------------------------------------------------------------------
// Main window

unsafe extern "system" fn main_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        let Some(app) = state() else { return DefWindowProcW(hwnd, msg, wp, lp) };
        match msg {
            WM_INPUT => {
                app.ptp.handle(lp as HRAWINPUT, &mut app.frames);
                if !app.frames.is_empty() {
                    let t = now_ms();
                    for f in app.frames.drain(..) {
                        app.engine.touch_frame(t, f.contacts, f.x, f.y, &mut app.actions);
                    }
                    let acts: Vec<Action> = app.actions.drain(..).collect();
                    for a in acts {
                        perform(app, a);
                    }
                }
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_INPUT_DEVICE_CHANGE => {
                // Let a burst of device changes settle before re-checking.
                SetTimer(hwnd, TIMER_DEVICES, 500, None);
                0
            }
            WM_TIMER => {
                if wp == TIMER_HOLD {
                    let t = now_ms();
                    app.engine.tick(t, &mut app.actions);
                    let acts: Vec<Action> = app.actions.drain(..).collect();
                    for a in acts {
                        perform(app, a);
                    }
                    // Watchdog: never stay "held" if the key-up was missed
                    // (for example when the secure desktop took the keyboard).
                    let hk = app.cfg.hold_key;
                    let released = if hk.swallow() {
                        t.saturating_sub(app.hold.last_down) > CAPS_WATCHDOG_MS
                    } else {
                        (GetAsyncKeyState(hk.vk() as i32) as u16 & 0x8000) == 0
                    };
                    if app.hold.held && released {
                        app.hold.other_key = true; // never re-send Caps Lock here
                        end_hold(app, t);
                    }
                } else if wp == TIMER_DEVICES {
                    KillTimer(hwnd, TIMER_DEVICES);
                    app.ptp.reset();
                    app.touchpad_present = ptp::PtpReader::present();
                    ui::refresh(app);
                }
                0
            }
            WM_VP_ACTION => {
                if let Some(a) = action_from(wp) {
                    perform(app, a);
                }
                0
            }
            WM_VP_CAPS => {
                tap_key(VK_CAPITAL, false);
                0
            }
            WM_VP_HOLD => {
                ui::refresh(app);
                0
            }
            WM_VP_SHOW => {
                ui::open(app);
                0
            }
            WM_VP_QUIT => {
                quit(app);
                0
            }
            WM_TRAY => {
                let event = (lp & 0xFFFF) as u32;
                let x = (wp & 0xFFFF) as i16 as i32;
                let y = ((wp >> 16) & 0xFFFF) as i16 as i32;
                match event {
                    WM_CONTEXTMENU => tray_menu(app, x, y),
                    NIN_SELECT | NIN_KEYSELECT => ui::open(app),
                    WM_LBUTTONDBLCLK => ui::open(app),
                    _ => {}
                }
                0
            }
            WM_WTSSESSION_CHANGE => {
                if wp as u32 == WTS_SESSION_LOCK {
                    app.hold.other_key = true;
                    end_hold(app, now_ms());
                }
                0
            }
            WM_ENDSESSION => {
                if wp != 0 {
                    update_tray(app, NIM_DELETE);
                }
                0
            }
            _ if msg == app.taskbar_created && msg != 0 => {
                // Explorer restarted: put the tray icon back.
                update_tray(app, NIM_ADD);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}
