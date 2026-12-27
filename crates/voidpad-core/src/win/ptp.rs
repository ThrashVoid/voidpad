//! Reads Windows Precision Touchpads through Raw Input (HID usage page 0x0D
//! "Digitizer", usage 0x05 "Touch Pad") and turns their reports into frames:
//! every finger, with its id and position.

use crate::gesture::Finger;
use std::collections::HashMap;
use std::mem::{size_of, zeroed};
use std::ptr::{addr_of, null_mut};
use windows_sys::Win32::Devices::HumanInterfaceDevice::*;
use windows_sys::Win32::Foundation::{HANDLE, HWND};
use windows_sys::Win32::UI::Input::*;

const PAGE_DIGITIZER: u16 = 0x0D;
const PAGE_GENERIC: u16 = 0x01;
const USAGE_TOUCHPAD: u16 = 0x05;
const USAGE_X: u16 = 0x30;
const USAGE_Y: u16 = 0x31;
const USAGE_TIP: u16 = 0x42;
const USAGE_CONFIDENCE: u16 = 0x47;
const USAGE_CONTACT_ID: u16 = 0x51;
const USAGE_CONTACT_COUNT: u16 = 0x54;

/// Height of a pad in widths, when it does not say.
const USUAL_ASPECT: f32 = 0.62;
/// Another touchpad has to wait this long after the last touch on the first.
const DEVICE_SWITCH_MS: u64 = 250;

#[derive(Clone, Copy, Debug, Default)]
struct Range {
    min: i32,
    max: i32,
    /// Physical size, in any unit that is the same for x and y. 0 if unknown.
    size: f32,
}

impl Range {
    fn of(c: &HIDP_VALUE_CAPS) -> Range {
        // The exponent is a signed 4-bit number.
        let exp = (c.UnitsExp & 0xF) as i32;
        let exp = if exp > 7 { exp - 16 } else { exp };
        let known = c.Units != 0 && c.PhysicalMax > c.PhysicalMin;
        let size = if known { (c.PhysicalMax - c.PhysicalMin) as f32 * 10f32.powi(exp) } else { 0.0 };
        Range { min: c.LogicalMin, max: c.LogicalMax, size }
    }
    fn part(&self, v: u32) -> f32 {
        ((v as f32 - self.min as f32) / (self.max as f32 - self.min as f32).max(1.0)).clamp(0.0, 1.0)
    }
}

/// The place of one finger in a report.
#[derive(Clone, Copy, Debug)]
struct Slot {
    link: u16,
    x: Range,
    y: Range,
    has_confidence: bool,
}

struct Device {
    preparsed: Vec<u64>, // u64 for alignment
    slots: Vec<Slot>,
    count_link: Option<u16>,
    aspect: f32,
    // One frame may span several reports.
    expected: usize,
    got: usize,
    fingers: Vec<Finger>,
    palm: bool,
    /// Ids that were fingers in the last frame.
    known: Vec<u32>,
}

/// Every finger on the pad. Positions are in pad widths, y grows downwards.
pub struct Frame {
    pub fingers: Vec<Finger>,
    /// A finger turned out to be a palm.
    pub palm: bool,
    /// Height of the pad in widths.
    pub aspect: f32,
}

#[derive(Default)]
pub struct Reader {
    devices: HashMap<usize, Device>,
    buf: Vec<u64>,
    /// The pad in use, and when it last reported a finger.
    in_use: Option<(usize, u64)>,
}

fn usages(range: bool, r: (u16, u16), single: u16) -> (u16, u16) {
    if range { r } else { (single, single) }
}

fn value_usages(c: &HIDP_VALUE_CAPS) -> (u16, u16) {
    unsafe { usages(c.IsRange != 0, (c.Anonymous.Range.UsageMin, c.Anonymous.Range.UsageMax), c.Anonymous.NotRange.Usage) }
}

fn button_usages(c: &HIDP_BUTTON_CAPS) -> (u16, u16) {
    unsafe { usages(c.IsRange != 0, (c.Anonymous.Range.UsageMin, c.Anonymous.Range.UsageMax), c.Anonymous.NotRange.Usage) }
}

pub fn unregister() {
    let (page, usage) = (PAGE_DIGITIZER, USAGE_TOUCHPAD);
    let rid = RAWINPUTDEVICE { usUsagePage: page, usUsage: usage, dwFlags: RIDEV_REMOVE, hwndTarget: null_mut() };
    unsafe { RegisterRawInputDevices(&rid, 1, size_of::<RAWINPUTDEVICE>() as u32) };
}

pub fn register(hwnd: HWND) -> bool {
    let rid = RAWINPUTDEVICE {
        usUsagePage: PAGE_DIGITIZER,
        usUsage: USAGE_TOUCHPAD,
        dwFlags: RIDEV_INPUTSINK | RIDEV_DEVNOTIFY,
        hwndTarget: hwnd,
    };
    unsafe { RegisterRawInputDevices(&rid, 1, size_of::<RAWINPUTDEVICE>() as u32) != 0 }
}

/// Is a precision touchpad connected right now?
pub fn present() -> bool {
    unsafe {
        let mut n = 0u32;
        let item = size_of::<RAWINPUTDEVICELIST>() as u32;
        if GetRawInputDeviceList(null_mut(), &mut n, item) != 0 || n == 0 {
            return false;
        }
        n += 8; // some may be plugged in meanwhile
        let mut list: Vec<RAWINPUTDEVICELIST> = vec![zeroed(); n as usize];
        let got = GetRawInputDeviceList(list.as_mut_ptr(), &mut n, item);
        if got == u32::MAX {
            return false;
        }
        list.iter().take(got as usize).filter(|d| d.dwType == RIM_TYPEHID).any(|d| {
            let mut info: RID_DEVICE_INFO = zeroed();
            info.cbSize = size_of::<RID_DEVICE_INFO>() as u32;
            let mut size = info.cbSize;
            if GetRawInputDeviceInfoW(d.hDevice, RIDI_DEVICEINFO, &mut info as *mut _ as _, &mut size) == u32::MAX {
                return false;
            }
            let hid = info.Anonymous.hid;
            hid.usUsagePage == PAGE_DIGITIZER && hid.usUsage == USAGE_TOUCHPAD
        })
    }
}

impl Device {
    fn load(handle: HANDLE) -> Option<Device> {
        unsafe {
            let mut size = 0u32;
            GetRawInputDeviceInfoW(handle, RIDI_PREPARSEDDATA, null_mut(), &mut size);
            if size == 0 {
                return None;
            }
            let mut preparsed = vec![0u64; (size as usize).div_ceil(8)];
            if GetRawInputDeviceInfoW(handle, RIDI_PREPARSEDDATA, preparsed.as_mut_ptr() as _, &mut size) == u32::MAX {
                return None;
            }
            let pp = preparsed.as_ptr() as PHIDP_PREPARSED_DATA;
            let mut caps: HIDP_CAPS = zeroed();
            if HidP_GetCaps(pp, &mut caps) != HIDP_STATUS_SUCCESS {
                return None;
            }
            let mut n = caps.NumberInputValueCaps;
            let mut values: Vec<HIDP_VALUE_CAPS> = vec![zeroed(); n as usize];
            if n == 0 || HidP_GetValueCaps(HidP_Input, values.as_mut_ptr(), &mut n, pp) != HIDP_STATUS_SUCCESS {
                return None;
            }
            values.truncate(n as usize);
            let mut n = caps.NumberInputButtonCaps;
            let mut buttons: Vec<HIDP_BUTTON_CAPS> = vec![zeroed(); n as usize];
            if n > 0 && HidP_GetButtonCaps(HidP_Input, buttons.as_mut_ptr(), &mut n, pp) != HIDP_STATUS_SUCCESS {
                n = 0;
            }
            buttons.truncate(n as usize);

            let find = |page: u16, usage: u16, link: Option<u16>| {
                values.iter().find(|c| {
                    let (lo, hi) = value_usages(c);
                    c.UsagePage == page && (lo..=hi).contains(&usage) && link.is_none_or(|l| l == c.LinkCollection)
                })
            };
            let mut links: Vec<u16> = values.iter().map(|c| c.LinkCollection).collect();
            links.sort_unstable();
            links.dedup();
            let slot = |link: u16| {
                Some(Slot {
                    link,
                    x: Range::of(find(PAGE_GENERIC, USAGE_X, Some(link))?),
                    y: Range::of(find(PAGE_GENERIC, USAGE_Y, Some(link))?),
                    has_confidence: buttons.iter().any(|b| {
                        let (lo, hi) = button_usages(b);
                        b.LinkCollection == link && b.UsagePage == PAGE_DIGITIZER && (lo..=hi).contains(&USAGE_CONFIDENCE)
                    }),
                })
            };
            let slots: Vec<Slot> = links.into_iter().filter_map(slot).collect();
            let first = slots.first()?;
            let aspect = if first.x.size > 0.0 && first.y.size > 0.0 { first.y.size / first.x.size } else { USUAL_ASPECT };
            let count_link = find(PAGE_DIGITIZER, USAGE_CONTACT_COUNT, None).map(|c| c.LinkCollection);
            Some(Device {
                aspect: if (0.2..=2.0).contains(&aspect) { aspect } else { USUAL_ASPECT },
                count_link,
                slots,
                preparsed,
                expected: 0,
                got: 0,
                fingers: vec![],
                palm: false,
                known: vec![],
            })
        }
    }

    fn value(&self, page: u16, link: u16, usage: u16, report: &[u8]) -> Option<u32> {
        let mut v = 0u32;
        let pp = self.preparsed.as_ptr() as PHIDP_PREPARSED_DATA;
        let status = unsafe { HidP_GetUsageValue(HidP_Input, page, link, usage, &mut v, pp, report.as_ptr(), report.len() as u32) };
        (status == HIDP_STATUS_SUCCESS).then_some(v)
    }

    /// Reads one report. Returns a frame once all of its reports are in.
    fn report(&mut self, report: &[u8]) -> Option<Frame> {
        let count = match self.count_link {
            Some(link) => self.value(PAGE_DIGITIZER, link, USAGE_CONTACT_COUNT, report)? as usize,
            None => self.slots.len(),
        };
        if count > 0 || self.got >= self.expected {
            // Only the first report of a frame has a count.
            self.expected = count;
            self.got = 0;
            self.fingers.clear();
            self.palm = false;
        }
        let here = (self.expected - self.got).min(self.slots.len());
        for i in 0..here {
            self.contact(self.slots[i], i as u32, report);
        }
        self.got += here;
        if self.got < self.expected {
            return None;
        }
        self.expected = 0;
        self.got = 0;
        self.known = self.fingers.iter().map(|f| f.id).collect();
        Some(Frame { fingers: std::mem::take(&mut self.fingers), palm: self.palm, aspect: self.aspect })
    }

    fn contact(&mut self, s: Slot, index: u32, report: &[u8]) {
        let pp = self.preparsed.as_ptr() as PHIDP_PREPARSED_DATA;
        let mut on = [0u16; 16];
        let mut n = on.len() as u32;
        // The function does not write to the report, despite its type.
        let (data, len) = (report.as_ptr() as *mut u8, report.len() as u32);
        let status = unsafe { HidP_GetUsages(HidP_Input, PAGE_DIGITIZER, s.link, on.as_mut_ptr(), &mut n, pp, data, len) };
        let on = if status == HIDP_STATUS_SUCCESS { &on[..(n as usize).min(16)] } else { &[] };
        if !on.contains(&USAGE_TIP) {
            return;
        }
        let id = self.value(PAGE_DIGITIZER, s.link, USAGE_CONTACT_ID, report).unwrap_or(index);
        if s.has_confidence && !on.contains(&USAGE_CONFIDENCE) {
            self.palm |= self.known.contains(&id);
            return;
        }
        let x = self.value(PAGE_GENERIC, s.link, USAGE_X, report);
        let y = self.value(PAGE_GENERIC, s.link, USAGE_Y, report);
        if let (Some(x), Some(y)) = (x, y) {
            self.fingers.push(Finger { id, x: s.x.part(x), y: s.y.part(y) * self.aspect });
        }
    }
}

impl Reader {
    /// Forget the layouts of all devices (one was added or removed).
    pub fn reset(&mut self) {
        self.devices.clear();
        self.in_use = None;
    }

    /// Handles WM_INPUT. Returns every complete frame in the message.
    pub fn read(&mut self, t: u64, input: HRAWINPUT) -> Vec<Frame> {
        let mut frames = vec![];
        let key;
        unsafe {
            let header = size_of::<RAWINPUTHEADER>() as u32;
            let mut size = 0u32;
            if GetRawInputData(input, RID_INPUT, null_mut(), &mut size, header) != 0 || size < header {
                return frames;
            }
            self.buf.resize((size as usize).div_ceil(8).max(size_of::<RAWINPUT>().div_ceil(8)), 0);
            let got = GetRawInputData(input, RID_INPUT, self.buf.as_mut_ptr() as _, &mut size, header);
            if got == u32::MAX || got < header {
                return frames;
            }
            let raw = self.buf.as_ptr() as *const RAWINPUT;
            let RAWINPUTHEADER { dwType, hDevice, .. } = (*raw).header;
            if dwType != RIM_TYPEHID {
                return frames;
            }
            key = hDevice as usize;
            if self.in_use.is_some_and(|(k, at)| k != key && t.saturating_sub(at) < DEVICE_SWITCH_MS) {
                return frames;
            }
            let device = match self.devices.entry(key) {
                std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::hash_map::Entry::Vacant(e) => match Device::load(hDevice) {
                    Some(d) => e.insert(d),
                    None => return frames,
                },
            };
            let (each, count) = ((*raw).data.hid.dwSizeHid as usize, (*raw).data.hid.dwCount as usize);
            let start = addr_of!((*raw).data.hid.bRawData) as usize - raw as usize;
            // Only what GetRawInputData really returned.
            let bytes = std::slice::from_raw_parts(raw as *const u8, got as usize);
            let reports = bytes.get(start..).unwrap_or(&[]);
            if each > 0 {
                frames.extend(reports.chunks_exact(each).take(count).filter_map(|r| device.report(r)));
            }
        }
        if frames.iter().any(|f| !f.fingers.is_empty()) {
            self.in_use = Some((key, t));
        }
        frames
    }
}
