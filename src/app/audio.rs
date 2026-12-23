//! Reads the default speaker's volume through IAudioEndpointVolume, by
//! calling the COM vtables directly (keeps the binary tiny).

use std::ffi::c_void;
use windows_sys::Win32::System::Com::CoCreateInstance;
use windows_sys::core::GUID;

const CLSID_MM_DEVICE_ENUMERATOR: GUID = GUID::from_u128(0xBCDE0395_E52F_467C_8E3D_C4579291692E);
const IID_IMM_DEVICE_ENUMERATOR: GUID = GUID::from_u128(0xA95664D2_9614_4F35_A746_DE8DB63617E6);
const IID_IAUDIO_ENDPOINT_VOLUME: GUID = GUID::from_u128(0x5CDF2C82_841E_4546_9722_0CF74078229A);
const CLSCTX_ALL: u32 = 0x17;

type Release = unsafe extern "system" fn(*mut c_void) -> u32;
type GetDefaultAudioEndpoint = unsafe extern "system" fn(*mut c_void, i32, i32, *mut *mut c_void) -> i32;
type Activate = unsafe extern "system" fn(*mut c_void, *const GUID, u32, *const c_void, *mut *mut c_void) -> i32;
type GetScalar = unsafe extern "system" fn(*mut c_void, *mut f32) -> i32;
type GetMute = unsafe extern "system" fn(*mut c_void, *mut i32) -> i32;

unsafe fn vtbl(obj: *mut c_void, index: usize) -> *const c_void {
    unsafe {
        let table = *(obj as *const *const *const c_void);
        *table.add(index)
    }
}

unsafe fn release(obj: *mut c_void) {
    unsafe {
        if !obj.is_null() {
            let f: Release = std::mem::transmute(vtbl(obj, 2));
            f(obj);
        }
    }
}

/// Returns (level 0..1, muted) for the default playback device.
pub fn level() -> Option<(f32, bool)> {
    unsafe {
        let mut enumerator: *mut c_void = std::ptr::null_mut();
        if CoCreateInstance(&CLSID_MM_DEVICE_ENUMERATOR, std::ptr::null_mut(), CLSCTX_ALL, &IID_IMM_DEVICE_ENUMERATOR, &mut enumerator) < 0
            || enumerator.is_null()
        {
            return None;
        }
        let mut device: *mut c_void = std::ptr::null_mut();
        let get_default: GetDefaultAudioEndpoint = std::mem::transmute(vtbl(enumerator, 4));
        // eRender = 0, eMultimedia = 1
        let hr = get_default(enumerator, 0, 1, &mut device);
        release(enumerator);
        if hr < 0 || device.is_null() {
            return None;
        }
        let mut vol: *mut c_void = std::ptr::null_mut();
        let activate: Activate = std::mem::transmute(vtbl(device, 3));
        let hr = activate(device, &IID_IAUDIO_ENDPOINT_VOLUME, CLSCTX_ALL, std::ptr::null(), &mut vol);
        release(device);
        if hr < 0 || vol.is_null() {
            return None;
        }
        let mut lvl = 0f32;
        let mut mute = 0i32;
        let get_scalar: GetScalar = std::mem::transmute(vtbl(vol, 9));
        let get_mute: GetMute = std::mem::transmute(vtbl(vol, 15));
        let ok = get_scalar(vol, &mut lvl) >= 0;
        get_mute(vol, &mut mute);
        release(vol);
        ok.then_some((lvl, mute != 0))
    }
}
