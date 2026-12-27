//! Runs the real VoidPad.exe on Windows and uses it like a person would: holds
//! the key, moves the mouse, clicks, and reads the window like a screen reader.
//!
//! It takes over the mouse and the keyboard for a few seconds, so it only runs
//! when asked: `cargo test --test windows -- --ignored --nocapture`
#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::ptr::{null, null_mut};
use std::sync::{Mutex, RwLock};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::time::{Duration, Instant};
use voidpad_core::{Action, Event, KeyEvent, Listener, Options, Role, Settings};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows::Win32::UI::Accessibility::*;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// The VoidPad to test: the one just built, or the one VOIDPAD_EXE names.
fn exe() -> String {
    std::env::var("VOIDPAD_EXE").unwrap_or_else(|_| env!("CARGO_BIN_EXE_voidpad").into())
}

const MAGIC: usize = 0x564F_4944;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn ms(n: u64) {
    std::thread::sleep(Duration::from_millis(n));
}

fn wait_for(what: &str, mut ready: impl FnMut() -> bool) {
    let start = Instant::now();
    while !ready() {
        assert!(start.elapsed() < Duration::from_secs(10), "waited 10 s for: {what}");
        ms(20);
    }
}

// ---- Watching what VoidPad does ----------------------------------------------

/// Keys VoidPad pressed.
static PRESSED: Mutex<Vec<u32>> = Mutex::new(vec![]);
/// VoidPad inside this program, getting its keys from the hook below.
static HOSTED: RwLock<Option<Listener>> = RwLock::new(None);
/// Mouse buttons that reached the window under the pointer.
static CLICKS: AtomicUsize = AtomicUsize::new(0);

unsafe extern "system" fn listen(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let k = unsafe { *(lp as *const KBDLLHOOKSTRUCT) };
    if code == 0 && k.dwExtraInfo == MAGIC && wp as u32 == WM_KEYDOWN {
        PRESSED.lock().unwrap().push(k.vkCode);
    }
    if code == 0 && k.dwExtraInfo != MAGIC {
        let k = KeyEvent { vk: k.vkCode, scan: k.scanCode, flags: k.flags, time: k.time, extra: k.dwExtraInfo };
        if HOSTED.read().unwrap().as_ref().is_some_and(|l| l.key(k)) {
            return 1;
        }
    }
    unsafe { CallNextHookEx(null_mut(), code, wp, lp) }
}

unsafe extern "system" fn target(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if matches!(msg, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MOUSEWHEEL) {
        CLICKS.fetch_add(1, SeqCst);
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

/// A plain window in the middle of the screen, and a hook that sees what VoidPad sends.
struct Watcher(u32, Option<std::thread::JoinHandle<()>>);

impl Watcher {
    fn new() -> Watcher {
        let (tx, rx) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || unsafe {
            let class = wide("VoidPadTestTarget");
            let instance = GetModuleHandleW(null());
            let wc = WNDCLASSW { lpfnWndProc: Some(target), hInstance: instance, lpszClassName: class.as_ptr(), ..std::mem::zeroed() };
            RegisterClassW(&wc);
            let style = WS_POPUP | WS_VISIBLE;
            CreateWindowExW(WS_EX_TOPMOST, class.as_ptr(), null(), style, 100, 100, 700, 500, null_mut(), null_mut(), instance, null());
            let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(listen), instance, 0);
            assert!(!hook.is_null());
            tx.send(GetCurrentThreadId()).unwrap();
            let mut m: MSG = std::mem::zeroed();
            while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
                DispatchMessageW(&m);
            }
            UnhookWindowsHookEx(hook);
        });
        Watcher(rx.recv().unwrap(), Some(thread))
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        unsafe { PostThreadMessageW(self.0, WM_QUIT, 0, 0) };
        let _ = self.1.take().unwrap().join();
    }
}

// ---- Hands ---------------------------------------------------------------------

fn key(vk: u16, down: bool) {
    let flags = if down { 0 } else { KEYEVENTF_KEYUP };
    let scan = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) } as u16;
    let ki = KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 };
    let i = INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki } };
    assert_eq!(unsafe { SendInput(1, &i, size_of::<INPUT>() as i32) }, 1, "SendInput: {}", unsafe { GetLastError() });
}

fn mouse(flags: u32, dx: i32, dy: i32, data: i32) {
    let mi = MOUSEINPUT { dx, dy, mouseData: data as u32, dwFlags: flags, time: 0, dwExtraInfo: 0 };
    let i = INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi } };
    assert_eq!(unsafe { SendInput(1, &i, size_of::<INPUT>() as i32) }, 1);
}

/// Does something while Caps Lock is held; returns the keys VoidPad pressed.
fn hold(f: impl FnOnce()) -> Vec<u32> {
    ms(350); // two gestures in a row are not one
    PRESSED.lock().unwrap().clear();
    key(VK_CAPITAL, true);
    ms(120);
    f();
    ms(60);
    key(VK_CAPITAL, false);
    ms(250);
    std::mem::take(&mut PRESSED.lock().unwrap())
}

fn swipe(dx: i32, dy: i32) {
    for _ in 0..25 {
        mouse(MOUSEEVENTF_MOVE, dx, dy, 0);
        ms(8);
    }
}

fn click(down: u32, up: u32) {
    mouse(down, 0, 0, 0);
    ms(30);
    mouse(up, 0, 0, 0);
}

fn caps_lock_on() -> bool {
    unsafe { GetKeyState(VK_CAPITAL as i32) & 1 != 0 }
}

fn cursor() -> (i32, i32) {
    let mut p = POINT { x: 0, y: 0 };
    unsafe { GetCursorPos(&mut p) };
    (p.x, p.y)
}

// ---- VoidPad --------------------------------------------------------------------

struct App {
    child: Child,
    folder: PathBuf,
}

impl App {
    /// With its settings in a folder of its own, so yours stay as they are.
    fn start(folder: &Path, args: &[&str]) -> App {
        let child = Command::new(exe()).args(args).env("APPDATA", folder).spawn().unwrap();
        wait_for("VoidPad to start", || !find("VoidPadMain").is_null() && !find("VoidPadInput").is_null());
        ms(500);
        App { child, folder: folder.into() }
    }
    fn settings(&self) -> String {
        std::fs::read_to_string(self.folder.join("VoidPad").join("settings.ini")).unwrap_or_default()
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn find(class: &str) -> HWND {
    unsafe { FindWindowW(wide(class).as_ptr(), null()) }
}

/// Saves what is on the screen inside this window as a BMP, if VOIDPAD_SHOTS names a folder.
fn shoot(name: &str, hwnd: HWND) {
    let Some(folder) = std::env::var_os("VOIDPAD_SHOTS") else { return };
    unsafe {
        let mut r: RECT = std::mem::zeroed();
        GetWindowRect(hwnd, &mut r);
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let screen = GetDC(null_mut());
        let dc = CreateCompatibleDC(screen);
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader.biSize = 40;
        (info.bmiHeader.biWidth, info.bmiHeader.biHeight) = (w, -h);
        (info.bmiHeader.biPlanes, info.bmiHeader.biBitCount) = (1, 32);
        let mut bits = null_mut();
        let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        SelectObject(dc, bitmap);
        BitBlt(dc, 0, 0, w, h, screen, r.left, r.top, SRCCOPY | CAPTUREBLT);
        GdiFlush();
        let len = (w * h * 4) as usize;
        let mut file = Vec::with_capacity(54 + len);
        file.extend(b"BM");
        file.extend((54 + len as u32).to_le_bytes());
        file.extend([0, 0, 0, 0, 54, 0, 0, 0]);
        file.extend(std::slice::from_raw_parts(&info.bmiHeader as *const _ as *const u8, 40));
        file.extend(std::slice::from_raw_parts(bits as *const u8, len));
        std::fs::write(Path::new(&folder).join(format!("{name}.bmp")), file).unwrap();
        DeleteDC(dc);
        DeleteObject(bitmap);
        ReleaseDC(null_mut(), screen);
    }
}

fn scratch(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("voidpad-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

/// There is one mouse, so one test at a time.
static TURN: Mutex<()> = Mutex::new(());

#[test]
#[ignore = "uses the real mouse and keyboard"]
fn gestures() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let folder = scratch("gestures");
    std::fs::create_dir_all(folder.join("VoidPad")).unwrap();
    std::fs::write(folder.join("VoidPad").join("settings.ini"), "sensitivity=5\r\n").unwrap();
    let mut app = App::start(&folder, &["--tray"]);
    assert!(find("VoidPadSettings").is_null(), "--tray must not open the window");
    let _watcher = Watcher::new();
    unsafe { SetCursorPos(450, 350) };
    ms(200);
    let start = cursor();

    assert_eq!(hold(|| swipe(14, 0)), [VK_MEDIA_NEXT_TRACK as u32], "right");
    assert_eq!(hold(|| swipe(-14, 0)), [VK_MEDIA_PREV_TRACK as u32], "left");
    assert_eq!(hold(|| click(MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP)), [VK_MEDIA_PLAY_PAUSE as u32], "click");
    assert_eq!(cursor(), start, "the pointer stays where it was");
    shoot("pill-play", find("VoidPadFeedback"));
    // With a speaker the volume changes directly; without one, by key.
    for keys in [hold(|| swipe(0, -10)), hold(|| mouse(MOUSEEVENTF_WHEEL, 0, 0, 240))] {
        assert!(keys.iter().all(|&k| k == VK_VOLUME_UP as u32), "volume: {keys:?}");
        println!("volume: {} key presses", keys.len());
    }
    shoot("pill-volume", find("VoidPadFeedback"));
    let keys = hold(|| click(MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP));
    assert!(keys.iter().all(|&k| k == VK_VOLUME_MUTE as u32), "mute: {keys:?}");
    hold(|| click(MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP)); // and back
    assert_eq!(CLICKS.load(SeqCst), 0, "nothing may reach the window below");

    // Without the key, everything is as usual.
    click(MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP);
    ms(200);
    assert_eq!(CLICKS.load(SeqCst), 1, "a normal click arrives");
    PRESSED.lock().unwrap().clear();
    let before = caps_lock_on();
    assert_eq!(hold(|| ()), [VK_CAPITAL as u32], "a quick press is still Caps Lock");
    let toggled = caps_lock_on() != before;
    hold(|| ());
    println!("caps lock toggled: {toggled}");
    assert_eq!(hold(|| ms(900)), [], "a long press alone does nothing");

    let quit = Command::new(exe()).arg("--quit").env("APPDATA", &folder).status().unwrap();
    assert!(quit.success());
    wait_for("VoidPad to quit", || app.child.try_wait().unwrap().is_some());
    assert!(app.child.wait().unwrap().success(), "a clean exit");
}

#[test]
#[ignore = "uses the real mouse and keyboard"]
fn screen_reader() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let app = App::start(&scratch("reader"), &["--tray"]);
    wait_for("the window on the first start", || !find("VoidPadSettings").is_null());
    ms(700);
    let hwnd = find("VoidPadSettings");
    shoot("window", hwnd);
    assert!(app.settings().contains("hold_key="), "the settings file is written: {}", app.settings());

    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let uia: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).unwrap();
        let window = uia.ElementFromHandle(windows::Win32::Foundation::HWND(hwnd as _)).unwrap();
        let list = |what: &str| {
            let all = window.FindAll(TreeScope_Descendants, &uia.CreateTrueCondition().unwrap()).unwrap();
            println!("--- {what}");
            (0..all.Length().unwrap())
                .map(|i| {
                    let e = all.GetElement(i).unwrap();
                    let name = String::from_utf16_lossy(&e.CurrentName().unwrap());
                    let help = String::from_utf16_lossy(&e.CurrentHelpText().unwrap());
                    println!("{} | {name} | {help}", e.CurrentControlType().unwrap().0);
                    (name, e)
                })
                .collect::<Vec<_>>()
        };
        let first = list("the window");
        let get = |all: &[(String, IUIAutomationElement)], name: &str| {
            all.iter().find(|e| e.0.contains(name)).unwrap_or_else(|| panic!("no {name}")).1.clone()
        };
        let freeze: IUIAutomationTogglePattern = get(&first, "Keep the pointer still").GetCurrentPatternAs(UIA_TogglePatternId).unwrap();
        assert_eq!(freeze.CurrentToggleState().unwrap(), ToggleState_On);
        freeze.Toggle().unwrap();
        wait_for("the switch to be saved", || app.settings().contains("freeze_pointer=0"));
        assert_eq!(freeze.CurrentToggleState().unwrap(), ToggleState_Off);

        let slider: IUIAutomationRangeValuePattern = get(&first, "Sensitivity").GetCurrentPatternAs(UIA_RangeValuePatternId).unwrap();
        slider.SetValue(8.0).unwrap();
        wait_for("the slider to be saved", || app.settings().contains("sensitivity=8"));

        let hold_key: IUIAutomationExpandCollapsePattern =
            get(&first, "Key to hold").GetCurrentPatternAs(UIA_ExpandCollapsePatternId).unwrap();
        hold_key.Expand().unwrap();
        ms(400);
        shoot("menu", hwnd);
        let open = list("with the menu open");
        let item: IUIAutomationInvokePattern = get(&open, "Right Ctrl").GetCurrentPatternAs(UIA_InvokePatternId).unwrap();
        item.Invoke().unwrap();
        wait_for("the key to be saved", || app.settings().contains("hold_key=rctrl"));
        ms(400);
        shoot("changed", hwnd);
        assert!(list("after choosing").iter().all(|e| e.0 != "Left Alt"), "the menu is closed");

        PostMessageW(hwnd, WM_CLOSE, 0, 0);
        wait_for("the window to close", || find("VoidPadSettings").is_null());
    }
    ms(400);
    shoot("pill-tray", find("VoidPadFeedback"));
    // A second start only brings the window back.
    assert!(Command::new(exe()).env("APPDATA", &app.folder).status().unwrap().success());
    wait_for("the window to open again", || !find("VoidPadSettings").is_null());
}

// ---- VoidPad inside another program ------------------------------------------------

/// What the extension told, without the news about the hook and the touchpad.
static TOLD: Mutex<Vec<Event>> = Mutex::new(vec![]);

fn note(e: Event) {
    if matches!(e, Event::Active(_) | Event::Fired { .. }) {
        TOLD.lock().unwrap().push(e);
    }
}

fn told() -> Vec<Event> {
    std::mem::take(&mut TOLD.lock().unwrap())
}

fn wait_told(e: Event) {
    wait_for(&format!("{e:?}"), || TOLD.lock().unwrap().contains(&e));
    ms(300); // and nothing after it
    assert_eq!(told(), [e]);
}

const NEXT: u32 = VK_MEDIA_NEXT_TRACK as u32;

fn next_track() -> Vec<u32> {
    hold(|| swipe(14, 0))
}

#[test]
#[ignore = "uses the real mouse and keyboard"]
fn an_extension_makes_room_for_the_app() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let folder = scratch("turns");
    let _watcher = Watcher::new();
    unsafe { SetCursorPos(450, 350) };
    told();
    let extension = voidpad_core::start(Options::new(Role::Extension, Settings::default()), note).unwrap();
    assert!(voidpad_core::start(Options::new(Role::Extension, Settings::default()), |_| ()).is_none(), "one per program");
    wait_told(Event::Active(true));
    assert_eq!(next_track(), [NEXT], "the extension alone");
    told();

    // The app takes over, and one gesture still counts once.
    let mut app = App::start(&folder, &["--tray"]);
    wait_told(Event::Active(false));
    assert_eq!(next_track(), [NEXT], "the app and the extension");
    assert_eq!(told(), [], "the extension stays out of it");
    assert!(Command::new(exe()).arg("--quit").env("APPDATA", &folder).status().unwrap().success());
    app.child.wait().unwrap();
    wait_told(Event::Active(true));
    assert_eq!(next_track(), [NEXT], "the extension again");
    told();

    // The same when the app crashes.
    let mut app = App::start(&folder, &["--tray"]);
    wait_told(Event::Active(false));
    app.child.kill().unwrap();
    wait_told(Event::Active(true));
    assert_eq!(next_track(), [NEXT], "after a crash");

    // An extension that starts later waits as well, and can be stopped while it does.
    drop(extension);
    told();
    assert_eq!(next_track(), [], "nobody listens");
    let _app = App::start(&folder, &["--tray"]);
    let late = voidpad_core::start(Options::new(Role::Extension, Settings::default()), note).unwrap();
    ms(500);
    assert_eq!(told(), []);
    assert_eq!(next_track(), [NEXT], "only the app");
    let start = Instant::now();
    drop(late);
    assert!(start.elapsed() < Duration::from_millis(500), "stops at once");
}

#[test]
#[ignore = "uses the real mouse and keyboard"]
fn a_host_can_bring_its_own_hook_and_actions() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let _watcher = Watcher::new();
    unsafe { SetCursorPos(450, 350) };
    told();
    let options = Options { act: false, keyboard_hook: false, ..Options::new(Role::Extension, Settings::default()) };
    *HOSTED.write().unwrap() = voidpad_core::start(options, note);
    wait_told(Event::Active(true));
    let caps = caps_lock_on();
    assert_eq!(next_track(), [], "it presses nothing itself");
    assert!(matches!(told()[..], [Event::Fired { action: Action::Next, steps: 1, id: 0, .. }]));
    assert_eq!(caps_lock_on(), caps, "Caps Lock was kept from Windows");
    assert_eq!(hold(|| ()), [VK_CAPITAL as u32], "a quick press is still Caps Lock");
    hold(|| ()); // and back
    let extension = HOSTED.write().unwrap().take();
    drop(extension);
}
