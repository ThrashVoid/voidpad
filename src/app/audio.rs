//! Changes the volume of the default speaker on a thread of its own, one
//! percent at a time. Calls the COM vtables directly, which keeps VoidPad small.

use super::util::{now_ms, post};
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::{Condvar, Mutex};
use windows_sys::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows_sys::core::GUID;

const MM_DEVICE_ENUMERATOR: GUID = GUID::from_u128(0xBCDE0395_E52F_467C_8E3D_C4579291692E);
const IMM_DEVICE_ENUMERATOR: GUID = GUID::from_u128(0xA95664D2_9614_4F35_A746_DE8DB63617E6);
const IAUDIO_ENDPOINT_VOLUME: GUID = GUID::from_u128(0x5CDF2C82_841E_4546_9722_0CF74078229A);

/// A COM object that is released when it goes away.
struct Com(*mut c_void);

impl Drop for Com {
    fn drop(&mut self) {
        unsafe { self.call::<unsafe extern "system" fn(*mut c_void) -> u32>(2)(self.0) };
    }
}

impl Com {
    /// Runs something that hands out an object.
    fn get(f: impl FnOnce(*mut *mut c_void) -> i32) -> Option<Com> {
        let mut p = null_mut();
        let ok = f(&mut p) >= 0;
        if p.is_null() {
            return None;
        }
        let object = Com(p); // released right away if the call failed
        ok.then_some(object)
    }

    /// The method at this place in the vtable. `F` must be its exact type.
    unsafe fn call<F: Copy>(&self, index: usize) -> F {
        const { assert!(size_of::<F>() == size_of::<*const c_void>()) };
        unsafe {
            let table = *(self.0 as *const *const *const c_void);
            std::mem::transmute_copy(&*table.add(index))
        }
    }
}

struct Speaker(Com);

impl Speaker {
    fn open() -> Option<Speaker> {
        type GetDefault = unsafe extern "system" fn(*mut c_void, i32, i32, *mut *mut c_void) -> i32;
        type Activate = unsafe extern "system" fn(*mut c_void, *const GUID, u32, *const c_void, *mut *mut c_void) -> i32;
        unsafe {
            let all = Com::get(|p| CoCreateInstance(&MM_DEVICE_ENUMERATOR, null_mut(), CLSCTX_ALL, &IMM_DEVICE_ENUMERATOR, p))?;
            // eRender = 0, eMultimedia = 1
            let device = Com::get(|p| all.call::<GetDefault>(4)(all.0, 0, 1, p))?;
            Com::get(|p| device.call::<Activate>(3)(device.0, &IAUDIO_ENDPOINT_VOLUME, CLSCTX_ALL, null(), p)).map(Speaker)
        }
    }
    fn level(&self) -> Option<f32> {
        let mut v = 0f32;
        let ok = unsafe { self.0.call::<unsafe extern "system" fn(*mut c_void, *mut f32) -> i32>(9)(self.0.0, &mut v) } >= 0;
        ok.then_some(v)
    }
    fn set_level(&self, v: f32) -> bool {
        unsafe { self.0.call::<unsafe extern "system" fn(*mut c_void, f32, *const GUID) -> i32>(7)(self.0.0, v, null()) >= 0 }
    }
    fn muted(&self) -> Option<bool> {
        let mut m = 0i32;
        let ok = unsafe { self.0.call::<unsafe extern "system" fn(*mut c_void, *mut i32) -> i32>(15)(self.0.0, &mut m) } >= 0;
        ok.then_some(m != 0)
    }
    fn set_muted(&self, m: bool) -> bool {
        unsafe { self.0.call::<unsafe extern "system" fn(*mut c_void, i32, *const GUID) -> i32>(14)(self.0.0, m as i32, null()) >= 0 }
    }
}

/// What to do next. Requests that come in quickly are added up.
#[derive(Clone, Copy, Default, PartialEq)]
struct Todo {
    percent: i32,
    toggle_mute: bool,
}

static TODO: Mutex<Todo> = Mutex::new(Todo { percent: 0, toggle_mute: false });
static WAKE: Condvar = Condvar::new();

pub fn change(percent: i32) {
    ask(|t| t.percent = (t.percent + percent).clamp(-100, 100));
}

pub fn toggle_mute() {
    ask(|t| t.toggle_mute = !t.toggle_mute);
}

fn ask(f: impl FnOnce(&mut Todo)) {
    f(&mut TODO.lock().unwrap_or_else(|e| e.into_inner()));
    WAKE.notify_one();
}

/// Posted to the window after each change: wparam is the volume in percent
/// (or `UNKNOWN`), lparam is 1 if muted.
pub const UNKNOWN: usize = 1000;

/// Remembers the wanted volume, because some devices round it and the next
/// small step would never get past the rounding.
#[derive(Clone, Copy)]
struct Last {
    wanted: f32,
    read_back: f32,
    at: u64,
}

fn apply(todo: Todo, last: &mut Option<Last>) -> Option<(f32, bool)> {
    let speaker = Speaker::open()?;
    if todo.toggle_mute {
        speaker.set_muted(!speaker.muted()?);
    }
    let mut level = speaker.level()?;
    if let Some(l) = last.filter(|l| (l.read_back - level).abs() < 0.001 && now_ms().saturating_sub(l.at) < 5000) {
        level = l.wanted;
    }
    if todo.percent != 0 {
        let wanted = ((level * 100.0).round() + todo.percent as f32).clamp(0.0, 100.0) / 100.0;
        if todo.percent > 0 && speaker.muted()? {
            speaker.set_muted(false);
        }
        if !speaker.set_level(wanted) {
            return None;
        }
        level = wanted;
        *last = Some(Last { wanted, read_back: speaker.level()?, at: now_ms() });
    }
    Some((level, speaker.muted()?))
}

/// Starts the thread. `fallback` presses the volume keys instead, for when
/// there is no speaker to talk to.
pub fn start(hwnd: isize, msg: u32, fallback: fn(percent: i32, mute: bool)) {
    std::thread::spawn(move || {
        unsafe { CoInitializeEx(null(), COINIT_MULTITHREADED as u32) };
        let mut last = None;
        loop {
            let todo = {
                let mut t = TODO.lock().unwrap_or_else(|e| e.into_inner());
                while *t == Todo::default() {
                    t = WAKE.wait(t).unwrap_or_else(|e| e.into_inner());
                }
                std::mem::take(&mut *t)
            };
            let (level, muted) = match apply(todo, &mut last) {
                Some((level, muted)) => ((level * 100.0).round() as usize, muted),
                None => {
                    fallback(todo.percent, todo.toggle_mute);
                    (UNKNOWN, false)
                }
            };
            // The direction tells the pill what to say when the level is unknown.
            let way = if todo.percent == 0 { 0 } else { 2 };
            post(hwnd as _, msg, level, muted as isize | way);
        }
    });
}
