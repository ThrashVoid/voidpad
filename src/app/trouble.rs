//! VoidPad has no console and often no window, so without this a failed start
//! would look like nothing at all. A crash is noted in %APPDATA%\VoidPad\error.txt,
//! and a second VoidPad.exe shows it, because the first can no longer be trusted.

use super::store;
use super::util::{exe_path, instance, wide};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use windows_sys::Win32::System::Diagnostics::Debug::{EXCEPTION_POINTERS, SetUnhandledExceptionFilter};
use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONWARNING, MB_SETFOREGROUND, MessageBoxW};

/// Shows a message and waits until it is closed.
pub fn say(text: &str) {
    unsafe { MessageBoxW(null_mut(), wide(text).as_ptr(), wide("VoidPad").as_ptr(), MB_ICONWARNING | MB_SETFOREGROUND) };
}

/// From now on, crashes are noted and shown.
pub fn watch() {
    std::panic::set_hook(Box::new(|info| crashed(&info.to_string())));
    unsafe { SetUnhandledExceptionFilter(Some(exception)) };
}

unsafe extern "system" fn exception(e: *const EXCEPTION_POINTERS) -> i32 {
    unsafe {
        let r = &*(*e).ExceptionRecord;
        // Where in VoidPad.exe, if it was there.
        let at = (r.ExceptionAddress as usize).wrapping_sub(instance() as usize);
        crashed(&format!("Exception 0x{:08X} at 0x{:X} (0x{at:X} in VoidPad.exe)", r.ExceptionCode, r.ExceptionAddress as usize));
    }
    0 // Windows notes it in the event log too
}

fn crashed(what: &str) {
    static ONCE: AtomicBool = AtomicBool::new(false);
    if ONCE.swap(true, SeqCst) {
        return; // a crash while dealing with a crash
    }
    if let Some(file) = store::error_file() {
        let _ = file.parent().map(std::fs::create_dir_all);
        let _ = std::fs::write(file, format!("VoidPad {}\r\n{what}\r\n", env!("CARGO_PKG_VERSION")));
    }
    let _ = std::process::Command::new(exe_path()).arg("--crashed").spawn();
}

/// The second VoidPad.exe.
pub fn show_crash() {
    let Some(file) = store::error_file() else { return };
    let what = std::fs::read_to_string(&file).unwrap_or_default();
    say(&format!("VoidPad had to close because of an error. You can start it again.\n\n{what}\nThis is also in {}", file.display()));
}
