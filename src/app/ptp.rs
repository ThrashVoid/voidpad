//! Reads Windows Precision Touchpad contacts through Raw Input
//! (HID usage page 0x0D "Digitizer", usage 0x05 "Touch Pad") and turns the
//! HID reports into frames: how many fingers touch and where their centroid is.

use std::collections::HashMap;
use windows_sys::Win32::Devices::HumanInterfaceDevice::*;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Input::*;

const PAGE_DIGITIZER: u16 = 0x0D;
const PAGE_GENERIC: u16 = 0x01;
const USAGE_TOUCHPAD: u16 = 0x05;
const USAGE_X: u16 = 0x30;
const USAGE_Y: u16 = 0x31;
const USAGE_TIP: u16 = 0x42;
const USAGE_CONFIDENCE: u16 = 0x47;
const USAGE_CONTACT_COUNT: u16 = 0x54;

#[derive(Clone, Copy, Debug, Default)]
struct Slot {
    link: u16,
    x_min: i32,
    x_max: i32,
    y_min: i32,
    y_max: i32,
    has_confidence: bool,
}

#[derive(Default)]
struct Device {
    preparsed: Vec<u64>, // u64 for alignment
    slots: Vec<Slot>,
    contact_count_link: Option<u16>,
    ok: bool,
    // Hybrid-mode frame assembly: one frame may span several reports.
    expected: usize,
    got: usize,
    sum_x: f32,
    sum_y: f32,
    active: u32,
}

pub struct Frame {
    pub contacts: u32,
    pub x: f32,
    pub y: f32,
}

#[derive(Default)]
pub struct PtpReader {
    devices: HashMap<usize, Device>,
    buf: Vec<u64>,
}

fn value_usage(c: &HIDP_VALUE_CAPS) -> (u16, u16) {
    unsafe {
        if c.IsRange != 0 {
            (c.Anonymous.Range.UsageMin, c.Anonymous.Range.UsageMax)
        } else {
            (c.Anonymous.NotRange.Usage, c.Anonymous.NotRange.Usage)
        }
    }
}

fn button_usage(c: &HIDP_BUTTON_CAPS) -> (u16, u16) {
    unsafe {
        if c.IsRange != 0 {
            (c.Anonymous.Range.UsageMin, c.Anonymous.Range.UsageMax)
        } else {
            (c.Anonymous.NotRange.Usage, c.Anonymous.NotRange.Usage)
        }
    }
}

impl PtpReader {
    pub fn register(hwnd: HWND) -> bool {
        let rid = RAWINPUTDEVICE {
            usUsagePage: PAGE_DIGITIZER,
            usUsage: USAGE_TOUCHPAD,
            dwFlags: RIDEV_INPUTSINK | RIDEV_DEVNOTIFY,
            hwndTarget: hwnd,
        };
        unsafe { RegisterRawInputDevices(&rid, 1, std::mem::size_of::<RAWINPUTDEVICE>() as u32) != 0 }
    }

    /// Is a precision touchpad connected right now?
    pub fn present() -> bool {
        unsafe {
            let mut n = 0u32;
            let sz = std::mem::size_of::<RAWINPUTDEVICELIST>() as u32;
            if GetRawInputDeviceList(std::ptr::null_mut(), &mut n, sz) != 0 || n == 0 {
                return false;
            }
            let mut list: Vec<RAWINPUTDEVICELIST> = vec![std::mem::zeroed(); n as usize];
            let got = GetRawInputDeviceList(list.as_mut_ptr(), &mut n, sz);
            if got == u32::MAX {
                return false;
            }
            for d in &list[..got as usize] {
                if d.dwType != RIM_TYPEHID {
                    continue;
                }
                let mut info: RID_DEVICE_INFO = std::mem::zeroed();
                info.cbSize = std::mem::size_of::<RID_DEVICE_INFO>() as u32;
                let mut isz = info.cbSize;
                if GetRawInputDeviceInfoW(d.hDevice, RIDI_DEVICEINFO, &mut info as *mut _ as *mut _, &mut isz) == u32::MAX {
                    continue;
                }
                let hid = info.Anonymous.hid;
                if hid.usUsagePage == PAGE_DIGITIZER && hid.usUsage == USAGE_TOUCHPAD {
                    return true;
                }
            }
        }
        false
    }

    /// Forget cached device layouts (a device was added or removed).
    pub fn reset(&mut self) {
        self.devices.clear();
    }

    fn load_device(handle: *mut core::ffi::c_void) -> Device {
        let mut dev = Device::default();
        unsafe {
            let mut size = 0u32;
            GetRawInputDeviceInfoW(handle, RIDI_PREPARSEDDATA, std::ptr::null_mut(), &mut size);
            if size == 0 {
                return dev;
            }
            dev.preparsed = vec![0u64; (size as usize).div_ceil(8)];
            if GetRawInputDeviceInfoW(handle, RIDI_PREPARSEDDATA, dev.preparsed.as_mut_ptr() as *mut _, &mut size) == u32::MAX {
                return dev;
            }
            let pp = dev.preparsed.as_ptr() as PHIDP_PREPARSED_DATA;
            let mut caps: HIDP_CAPS = std::mem::zeroed();
            if HidP_GetCaps(pp, &mut caps) != HIDP_STATUS_SUCCESS {
                return dev;
            }

            let mut nv = caps.NumberInputValueCaps;
            let mut vcaps: Vec<HIDP_VALUE_CAPS> = vec![std::mem::zeroed(); nv as usize];
            if nv > 0 && HidP_GetValueCaps(HidP_Input, vcaps.as_mut_ptr(), &mut nv, pp) != HIDP_STATUS_SUCCESS {
                return dev;
            }
            vcaps.truncate(nv as usize);

            let mut nb = caps.NumberInputButtonCaps;
            let mut bcaps: Vec<HIDP_BUTTON_CAPS> = vec![std::mem::zeroed(); nb as usize];
            if nb > 0 && HidP_GetButtonCaps(HidP_Input, bcaps.as_mut_ptr(), &mut nb, pp) != HIDP_STATUS_SUCCESS {
                nb = 0;
            }
            bcaps.truncate(nb as usize);

            let mut slots: HashMap<u16, (Option<(i32, i32)>, Option<(i32, i32)>)> = HashMap::new();
            for c in &vcaps {
                let (lo, hi) = value_usage(c);
                let has = |u: u16| lo <= u && u <= hi;
                if c.UsagePage == PAGE_GENERIC && has(USAGE_X) {
                    slots.entry(c.LinkCollection).or_default().0 = Some((c.LogicalMin, c.LogicalMax));
                }
                if c.UsagePage == PAGE_GENERIC && has(USAGE_Y) {
                    slots.entry(c.LinkCollection).or_default().1 = Some((c.LogicalMin, c.LogicalMax));
                }
                if c.UsagePage == PAGE_DIGITIZER && has(USAGE_CONTACT_COUNT) {
                    dev.contact_count_link = Some(c.LinkCollection);
                }
            }
            let mut list: Vec<Slot> = slots
                .into_iter()
                .filter_map(|(link, (x, y))| {
                    let (x, y) = (x?, y?);
                    let has_confidence = bcaps.iter().any(|b| {
                        let (lo, hi) = button_usage(b);
                        b.LinkCollection == link && b.UsagePage == PAGE_DIGITIZER && lo <= USAGE_CONFIDENCE && USAGE_CONFIDENCE <= hi
                    });
                    Some(Slot { link, x_min: x.0, x_max: x.1, y_min: y.0, y_max: y.1, has_confidence })
                })
                .collect();
            list.sort_by_key(|s| s.link);
            dev.ok = !list.is_empty();
            dev.slots = list;
        }
        dev
    }

    /// Handle WM_INPUT. Returns every complete touchpad frame in the message.
    pub fn handle(&mut self, hraw: HRAWINPUT, frames: &mut Vec<Frame>) {
        unsafe {
            let hdr = std::mem::size_of::<RAWINPUTHEADER>() as u32;
            let mut size = 0u32;
            if GetRawInputData(hraw, RID_INPUT, std::ptr::null_mut(), &mut size, hdr) != 0 || size == 0 {
                return;
            }
            let words = (size as usize).div_ceil(8);
            if self.buf.len() < words {
                self.buf.resize(words, 0);
            }
            if GetRawInputData(hraw, RID_INPUT, self.buf.as_mut_ptr() as *mut _, &mut size, hdr) == u32::MAX {
                return;
            }
            let raw = &*(self.buf.as_ptr() as *const RAWINPUT);
            if raw.header.dwType != RIM_TYPEHID {
                return;
            }
            let key = raw.header.hDevice as usize;
            let dev = self.devices.entry(key).or_insert_with(|| Self::load_device(raw.header.hDevice));
            if !dev.ok {
                return;
            }
            let hid = &raw.data.hid;
            let report_size = hid.dwSizeHid as usize;
            let base = hid.bRawData.as_ptr();
            // Bound reads to what GetRawInputData actually returned.
            let data_off = base as usize - self.buf.as_ptr() as usize;
            let avail = (size as usize).saturating_sub(data_off);
            for i in 0..hid.dwCount as usize {
                if (i + 1) * report_size > avail {
                    break;
                }
                let report = base.add(i * report_size);
                if let Some(f) = Self::parse_report(dev, report, report_size as u32) {
                    frames.push(f);
                }
            }
        }
    }

    unsafe fn parse_report(dev: &mut Device, report: *const u8, len: u32) -> Option<Frame> {
        unsafe {
            let pp = dev.preparsed.as_ptr() as PHIDP_PREPARSED_DATA;
            let mut count: Option<usize> = None;
            if let Some(link) = dev.contact_count_link {
                let mut v = 0u32;
                if HidP_GetUsageValue(HidP_Input, PAGE_DIGITIZER, link, USAGE_CONTACT_COUNT, &mut v, pp, report, len) == HIDP_STATUS_SUCCESS {
                    count = Some(v as usize);
                }
            }
            let slots = dev.slots.len();
            let valid = match count {
                Some(c) if c > 0 => {
                    // First report of a new frame.
                    dev.expected = c;
                    dev.got = 0;
                    dev.sum_x = 0.0;
                    dev.sum_y = 0.0;
                    dev.active = 0;
                    c.min(slots)
                }
                Some(_) if dev.expected > dev.got => (dev.expected - dev.got).min(slots), // continuation
                Some(_) => {
                    // Zero contacts and no pending frame: everything lifted.
                    return Some(Frame { contacts: 0, x: 0.0, y: 0.0 });
                }
                None => {
                    dev.expected = slots;
                    dev.got = 0;
                    dev.sum_x = 0.0;
                    dev.sum_y = 0.0;
                    dev.active = 0;
                    slots
                }
            };

            let mut usages = [0u16; 16];
            for s in dev.slots.iter().take(valid) {
                let mut n = usages.len() as u32;
                let mut tip = false;
                let mut conf = !s.has_confidence;
                if HidP_GetUsages(HidP_Input, PAGE_DIGITIZER, s.link, usages.as_mut_ptr(), &mut n, pp, report as *mut u8, len) == HIDP_STATUS_SUCCESS {
                    for &u in &usages[..n as usize] {
                        if u == USAGE_TIP {
                            tip = true;
                        }
                        if u == USAGE_CONFIDENCE {
                            conf = true;
                        }
                    }
                }
                if tip && conf {
                    let (mut x, mut y) = (0u32, 0u32);
                    if HidP_GetUsageValue(HidP_Input, PAGE_GENERIC, s.link, USAGE_X, &mut x, pp, report, len) == HIDP_STATUS_SUCCESS
                        && HidP_GetUsageValue(HidP_Input, PAGE_GENERIC, s.link, USAGE_Y, &mut y, pp, report, len) == HIDP_STATUS_SUCCESS
                    {
                        let nx = (x as f32 - s.x_min as f32) / ((s.x_max - s.x_min).max(1) as f32);
                        let ny = (y as f32 - s.y_min as f32) / ((s.y_max - s.y_min).max(1) as f32);
                        dev.sum_x += nx.clamp(0.0, 1.0);
                        dev.sum_y += ny.clamp(0.0, 1.0);
                        dev.active += 1;
                    }
                }
            }
            dev.got += valid;
            if dev.got >= dev.expected {
                dev.expected = 0;
                dev.got = 0;
                let n = dev.active;
                let f = if n > 0 {
                    Frame { contacts: n, x: dev.sum_x / n as f32, y: dev.sum_y / n as f32 }
                } else {
                    Frame { contacts: 0, x: 0.0, y: 0.0 }
                };
                return Some(f);
            }
            None
        }
    }
}
