//! Tells screen readers what is in the settings window (UI Automation).
//!
//! UI Automation may call in on any thread, so nothing here touches the window
//! itself: the window publishes a `Snapshot`, these objects answer from it, and
//! what the user wants done is posted back to the window as a message.
#![allow(non_snake_case, non_upper_case_globals)]

use std::sync::{Arc, RwLock};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Ole::{SafeArrayCreateVector, SafeArrayPutElement};
use windows::Win32::System::Variant::{VARIANT, VT_I4};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::{OBJID_CLIENT, PostMessageW};
use windows::core::{BOOL, BSTR, Error, HRESULT, IUnknown, IUnknownImpl, PCWSTR, Result, implement};

/// "The element is gone": what providers must answer after the window was destroyed.
const UIA_E_ELEMENTNOTAVAILABLE: HRESULT = HRESULT(0x8004_0201_u32 as i32);
const E_INVALIDARG: HRESULT = HRESULT(0x8007_0057_u32 as i32);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// On/off switch.
    Switch { on: bool },
    Slider { value: f64, min: f64, max: f64, step: f64, text: String },
    /// Button that opens a menu; `value` is the current choice.
    Menu { value: String, open: bool },
    /// One line of the open menu.
    MenuItem { chosen: bool },
    Button,
    /// Text that is read out when it changes.
    Status,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// Stable, non-zero and unique in the window (never the list position if that can change).
    pub id: i32,
    pub name: String,
    pub help: String,
    pub kind: Kind,
    /// SCREEN pixels.
    pub rect: Rect,
    pub enabled: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub title: String,
    pub rect: Rect,
    pub items: Vec<Item>,
    /// Id of the control with the keyboard focus, `None` if the window itself is not focused.
    pub focus: Option<i32>,
}

/// Actions a screen reader asked for; delivered to the window as `action_msg`
/// (wparam = id | code << 32, lparam = value).
pub const ACT_FOCUS: usize = 1;
pub const ACT_PRESS: usize = 2;
/// lparam = `f64::to_bits` of the new value.
pub const ACT_SET_VALUE: usize = 3;
pub const ACT_OPEN: usize = 4;
pub const ACT_CLOSE: usize = 5;

struct Shared {
    /// HWND as an integer so that `Shared` is Send + Sync.
    hwnd: isize,
    action_msg: u32,
    /// `None` once the window is gone.
    snap: RwLock<Option<Snapshot>>,
}

impl Shared {
    fn hwnd(&self) -> HWND {
        HWND(self.hwnd as _)
    }
    fn read<T>(&self, f: impl FnOnce(&Snapshot) -> Result<T>) -> Result<T> {
        // Never call UIA, SendMessage or drop COM objects inside `f`.
        let guard = self.snap.read().unwrap_or_else(|e| e.into_inner());
        f(guard.as_ref().ok_or(Error::from_hresult(UIA_E_ELEMENTNOTAVAILABLE))?)
    }
    fn act(&self, id: i32, code: usize, value: i64) -> Result<()> {
        unsafe { PostMessageW(Some(self.hwnd()), self.action_msg, WPARAM(id as u32 as usize | code << 32), LPARAM(value as isize)) }
    }
}

fn runtime_id(id: i32) -> *mut SAFEARRAY {
    unsafe {
        let array = SafeArrayCreateVector(VT_I4, 0, 2);
        if !array.is_null() {
            for (i, v) in [UiaAppendRuntimeId as i32, id].iter().enumerate() {
                let _ = SafeArrayPutElement(array, &(i as i32), v as *const i32 as _);
            }
        }
        array
    }
}

// ---------------------------------------------------------------- the window

#[implement(IRawElementProviderSimple, IRawElementProviderFragment, IRawElementProviderFragmentRoot)]
struct Root {
    s: Arc<Shared>,
}

impl IRawElementProviderSimple_Impl for Root_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider)
    }
    fn GetPatternProvider(&self, _: UIA_PATTERN_ID) -> Result<IUnknown> {
        Err(Error::empty()) // S_OK + NULL = "not supported"
    }
    fn GetPropertyValue(&self, id: UIA_PROPERTY_ID) -> Result<VARIANT> {
        self.s.read(|w| {
            Ok(match id {
                UIA_ControlTypePropertyId => UIA_WindowControlTypeId.0.into(),
                UIA_NamePropertyId => w.title.as_str().into(),
                UIA_IsControlElementPropertyId | UIA_IsContentElementPropertyId => true.into(),
                _ => VARIANT::default(), // VT_EMPTY = "ask the host window"
            })
        })
    }
    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        unsafe { UiaHostProviderFromHwnd(self.s.hwnd()) }
    }
}

impl IRawElementProviderFragment_Impl for Root_Impl {
    fn Navigate(&self, direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
        let id = self.s.read(|w| {
            Ok(match direction {
                NavigateDirection_FirstChild => w.items.first().map(|i| i.id),
                NavigateDirection_LastChild => w.items.last().map(|i| i.id),
                _ => None, // parent and siblings of the root belong to the host window
            })
        })?;
        id.map(|id| element(&self.s, id)).ok_or(Error::empty())
    }
    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        Ok(std::ptr::null_mut()) // the host window supplies it
    }
    fn BoundingRectangle(&self) -> Result<UiaRect> {
        self.s.read(|w| Ok(uia_rect(w.rect)))
    }
    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Ok(std::ptr::null_mut())
    }
    fn SetFocus(&self) -> Result<()> {
        Ok(())
    }
    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(self.to_interface())
    }
}

impl IRawElementProviderFragmentRoot_Impl for Root_Impl {
    fn ElementProviderFromPoint(&self, x: f64, y: f64) -> Result<IRawElementProviderFragment> {
        let id = self.s.read(|w| {
            // The menu is on top of the rest and comes last.
            Ok(w.items.iter().rev().find(|i| x >= i.rect.x && x < i.rect.x + i.rect.w && y >= i.rect.y && y < i.rect.y + i.rect.h).map(|i| i.id))
        })?;
        id.map(|id| element(&self.s, id)).ok_or(Error::empty())
    }
    fn GetFocus(&self) -> Result<IRawElementProviderFragment> {
        let id = self.s.read(|w| Ok(w.focus))?;
        id.map(|id| element(&self.s, id)).ok_or(Error::empty())
    }
}

// ---------------------------------------------------------------- one control

#[implement(
    IRawElementProviderSimple,
    IRawElementProviderFragment,
    IInvokeProvider,
    IToggleProvider,
    IRangeValueProvider,
    IValueProvider,
    IExpandCollapseProvider
)]
struct Element {
    s: Arc<Shared>,
    id: i32,
}

fn element(s: &Arc<Shared>, id: i32) -> IRawElementProviderFragment {
    Element { s: s.clone(), id }.into()
}

fn uia_rect(r: Rect) -> UiaRect {
    UiaRect { left: r.x, top: r.y, width: r.w, height: r.h }
}

impl Element {
    fn item<T>(&self, f: impl FnOnce(&Item, &Snapshot) -> Result<T>) -> Result<T> {
        self.s.read(|w| {
            let i = w.items.iter().find(|i| i.id == self.id).ok_or(Error::from_hresult(UIA_E_ELEMENTNOTAVAILABLE))?;
            f(i, w)
        })
    }
    fn act(&self, code: usize, value: i64) -> Result<()> {
        if !self.item(|i, _| Ok(i.enabled))? {
            return Err(Error::from_hresult(HRESULT(0x8004_0200_u32 as i32))); // UIA_E_ELEMENTNOTENABLED
        }
        self.s.act(self.id, code, value)
    }
}

impl IRawElementProviderSimple_Impl for Element_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider)
    }
    fn GetPatternProvider(&self, id: UIA_PATTERN_ID) -> Result<IUnknown> {
        let kind = self.item(|i, _| Ok(i.kind.clone()))?;
        // `match` on constants instead of a bare identifier: a typo here would become a catch-all.
        Ok(match (id, kind) {
            (UIA_InvokePatternId, Kind::Button | Kind::MenuItem { .. }) => self.to_interface::<IInvokeProvider>().into(),
            (UIA_TogglePatternId, Kind::Switch { .. } | Kind::MenuItem { .. }) => self.to_interface::<IToggleProvider>().into(),
            (UIA_RangeValuePatternId, Kind::Slider { .. }) => self.to_interface::<IRangeValueProvider>().into(),
            (UIA_ExpandCollapsePatternId, Kind::Menu { .. }) => self.to_interface::<IExpandCollapseProvider>().into(),
            (UIA_ValuePatternId, Kind::Menu { .. } | Kind::Slider { .. }) => self.to_interface::<IValueProvider>().into(),
            _ => return Err(Error::empty()),
        })
    }
    fn GetPropertyValue(&self, id: UIA_PROPERTY_ID) -> Result<VARIANT> {
        self.item(|i, w| {
            Ok(match id {
                UIA_NamePropertyId => i.name.as_str().into(),
                UIA_HelpTextPropertyId if !i.help.is_empty() => i.help.as_str().into(),
                UIA_ControlTypePropertyId => match i.kind {
                    Kind::Slider { .. } => UIA_SliderControlTypeId.0.into(),
                    Kind::MenuItem { .. } => UIA_MenuItemControlTypeId.0.into(),
                    Kind::Status => UIA_TextControlTypeId.0.into(),
                    // A combo box needs a List child; a menu button is a Button that can expand.
                    _ => UIA_ButtonControlTypeId.0.into(),
                },
                UIA_LocalizedControlTypePropertyId if matches!(i.kind, Kind::Switch { .. }) => "toggle switch".into(),
                UIA_LiveSettingPropertyId if i.kind == Kind::Status => Polite.0.into(),
                UIA_AutomationIdPropertyId => i.id.to_string().as_str().into(),
                UIA_IsControlElementPropertyId | UIA_IsContentElementPropertyId => true.into(),
                UIA_IsKeyboardFocusablePropertyId => (i.enabled && i.kind != Kind::Status).into(),
                UIA_IsEnabledPropertyId => i.enabled.into(),
                UIA_HasKeyboardFocusPropertyId => (w.focus == Some(i.id)).into(),
                UIA_IsOffscreenPropertyId => {
                    let (a, b) = (i.rect, w.rect);
                    (a.x + a.w <= b.x || a.y + a.h <= b.y || a.x >= b.x + b.w || a.y >= b.y + b.h).into()
                }
                _ => VARIANT::default(),
            })
        })
    }
    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        Err(Error::empty()) // only the root is hosted in a window
    }
}

impl IRawElementProviderFragment_Impl for Element_Impl {
    fn Navigate(&self, direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
        if direction == NavigateDirection_Parent {
            return Ok(Root { s: self.s.clone() }.into());
        }
        let id = self.s.read(|w| {
            let pos = w.items.iter().position(|i| i.id == self.id).ok_or(Error::from_hresult(UIA_E_ELEMENTNOTAVAILABLE))?;
            Ok(match direction {
                NavigateDirection_NextSibling => w.items.get(pos + 1).map(|i| i.id),
                NavigateDirection_PreviousSibling => pos.checked_sub(1).map(|p| w.items[p].id),
                _ => None,
            })
        })?;
        id.map(|id| element(&self.s, id)).ok_or(Error::empty())
    }
    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        Ok(runtime_id(self.id))
    }
    fn BoundingRectangle(&self) -> Result<UiaRect> {
        self.item(|i, _| Ok(uia_rect(i.rect)))
    }
    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Ok(std::ptr::null_mut())
    }
    fn SetFocus(&self) -> Result<()> {
        self.act(ACT_FOCUS, 0)
    }
    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(Root { s: self.s.clone() }.into())
    }
}

impl IInvokeProvider_Impl for Element_Impl {
    fn Invoke(&self) -> Result<()> {
        self.act(ACT_PRESS, 0)
    }
}

impl IToggleProvider_Impl for Element_Impl {
    fn Toggle(&self) -> Result<()> {
        self.act(ACT_PRESS, 0)
    }
    fn ToggleState(&self) -> Result<ToggleState> {
        self.item(|i, _| Ok(if matches!(i.kind, Kind::Switch { on: true } | Kind::MenuItem { chosen: true }) { ToggleState_On } else { ToggleState_Off }))
    }
}

impl IRangeValueProvider_Impl for Element_Impl {
    fn SetValue(&self, val: f64) -> Result<()> {
        let (lo, hi) = (self.Minimum()?, self.Maximum()?);
        if !(val >= lo && val <= hi) {
            return Err(Error::from_hresult(E_INVALIDARG)); // also catches NaN
        }
        self.act(ACT_SET_VALUE, val.to_bits() as i64)
    }
    fn Value(&self) -> Result<f64> {
        self.item(|i, _| Ok(if let Kind::Slider { value, .. } = i.kind { value } else { 0.0 }))
    }
    fn IsReadOnly(&self) -> Result<BOOL> {
        self.item(|i, _| Ok((!i.enabled).into()))
    }
    fn Maximum(&self) -> Result<f64> {
        self.item(|i, _| Ok(if let Kind::Slider { max, .. } = i.kind { max } else { 0.0 }))
    }
    fn Minimum(&self) -> Result<f64> {
        self.item(|i, _| Ok(if let Kind::Slider { min, .. } = i.kind { min } else { 0.0 }))
    }
    fn LargeChange(&self) -> Result<f64> {
        self.item(|i, _| Ok(if let Kind::Slider { step, .. } = i.kind { step * 5.0 } else { 0.0 }))
    }
    fn SmallChange(&self) -> Result<f64> {
        self.item(|i, _| Ok(if let Kind::Slider { step, .. } = i.kind { step } else { 0.0 }))
    }
}

impl IValueProvider_Impl for Element_Impl {
    fn SetValue(&self, _: &PCWSTR) -> Result<()> {
        Err(Error::from_hresult(HRESULT(0x8013_1509_u32 as i32))) // UIA_E_INVALIDOPERATION: read-only
    }
    fn Value(&self) -> Result<BSTR> {
        self.item(|i, _| {
            Ok(match &i.kind {
                Kind::Menu { value, .. } => value.as_str().into(),
                Kind::Slider { text, .. } => text.as_str().into(),
                _ => BSTR::new(),
            })
        })
    }
    fn IsReadOnly(&self) -> Result<BOOL> {
        Ok(true.into())
    }
}

impl IExpandCollapseProvider_Impl for Element_Impl {
    fn Expand(&self) -> Result<()> {
        self.act(ACT_OPEN, 0)
    }
    fn Collapse(&self) -> Result<()> {
        self.act(ACT_CLOSE, 0)
    }
    fn ExpandCollapseState(&self) -> Result<ExpandCollapseState> {
        self.item(|i, _| Ok(if matches!(i.kind, Kind::Menu { open: true, .. }) { ExpandCollapseState_Expanded } else { ExpandCollapseState_Collapsed }))
    }
}

// ---------------------------------------------------------------- what the window procedure uses

/// Lives in the window's own state, UI thread only.
pub struct Accessible {
    s: Arc<Shared>,
    root: IRawElementProviderSimple,
}

impl Accessible {
    /// Call it from WM_CREATE (or right after CreateWindowExW), NOT from WM_GETOBJECT.
    pub fn new(hwnd: HWND, action_msg: u32, first: Snapshot) -> Self {
        // Cheap call that makes UIAutomationCore initialise now instead of inside WM_GETOBJECT.
        unsafe { UiaLookupId(AutomationIdentifierType_Property, &Name_Property_GUID) };
        let s = Arc::new(Shared { hwnd: hwnd.0 as isize, action_msg, snap: RwLock::new(Some(first)) });
        let root = Root { s: s.clone() }.into();
        Self { s, root }
    }

    /// WM_GETOBJECT. `None` = give the message to DefWindowProcW.
    ///
    /// Do NOT answer only `UiaRootObjectId`: UIA also asks with positive ids while it delivers
    /// events, and with OBJID_CLIENT for MSAA clients.
    ///
    /// Returns a closure so that the caller can end its borrow of the window state first:
    /// UiaReturnRawElementProvider may send a nested WM_GETOBJECT to this window.
    pub fn on_get_object(&self, hwnd: HWND, wparam: WPARAM, lparam: LPARAM) -> Option<impl FnOnce() -> LRESULT + use<>> {
        let objid = lparam.0 as i32; // the sender may or may not have sign-extended it
        if objid < 0 && objid != UiaRootObjectId && objid != OBJID_CLIENT.0 {
            return None;
        }
        let root = self.root.clone();
        Some(move || unsafe { UiaReturnRawElementProvider(hwnd, wparam, lparam, &root) })
    }

    /// Publish the new state after every change, move, scroll or focus change, THEN raise events.
    /// Call `.raise()` on the result once the borrow of the window state has ended.
    pub fn update(&self, next: Snapshot) -> Events {
        let mut out = Events { s: self.s.clone(), root: self.root.clone(), list: Vec::new() };
        let old = {
            let mut guard = self.s.snap.write().unwrap_or_else(|e| e.into_inner());
            guard.replace(next.clone())
        };
        let Some(old) = old else { return out };
        if !unsafe { UiaClientsAreListening() }.as_bool() {
            return out;
        }
        for new in &next.items {
            let Some(prev) = old.items.iter().find(|i| i.id == new.id) else { continue };
            if new.kind == Kind::Status && prev.name != new.name {
                out.list.push(Event::Spoken(new.id));
            }
            let mut prop = |id, a: VARIANT, b: VARIANT| out.list.push(Event::Property(new.id, id, a, b));
            match (&prev.kind, &new.kind) {
                (Kind::Switch { on: a }, Kind::Switch { on: b }) if a != b => {
                    prop(UIA_ToggleToggleStatePropertyId, (*a as i32).into(), (*b as i32).into())
                }
                (Kind::Slider { value: a, .. }, Kind::Slider { value: b, .. }) if a != b => {
                    prop(UIA_RangeValueValuePropertyId, (*a).into(), (*b).into())
                }
                (Kind::Menu { value: a, open: ao }, Kind::Menu { value: b, open: bo }) => {
                    if a != b {
                        prop(UIA_ValueValuePropertyId, a.as_str().into(), b.as_str().into());
                    }
                    if ao != bo {
                        prop(UIA_ExpandCollapseExpandCollapseStatePropertyId, (*ao as i32).into(), (*bo as i32).into());
                    }
                }
                _ => {}
            }
            if prev.name != new.name {
                prop(UIA_NamePropertyId, prev.name.as_str().into(), new.name.as_str().into());
            }
            if prev.enabled != new.enabled {
                prop(UIA_IsEnabledPropertyId, prev.enabled.into(), new.enabled.into());
            }
        }
        if !old.items.iter().map(|i| i.id).eq(next.items.iter().map(|i| i.id)) {
            out.list.push(Event::Structure);
        }
        if next.focus != old.focus
            && let Some(id) = next.focus
        {
            out.list.push(Event::Focus(id));
        }
        out
    }

    /// WM_DESTROY.
    pub fn destroy(self) {
        // 1. Every provider a client still holds now answers UIA_E_ELEMENTNOTAVAILABLE.
        *self.s.snap.write().unwrap_or_else(|e| e.into_inner()) = None;
        unsafe {
            // 2. Drop UIA's raised-event map for this window (returns 0).
            UiaReturnRawElementProvider(self.s.hwnd(), WPARAM(0), LPARAM(0), None::<&IRawElementProviderSimple>);
            // 3. Cut the clients off. Fails with RPC_E_CANTCALLOUT_ININPUTSYNCCALL if WM_DESTROY was
            //    caused by a cross-process SendMessage; that is harmless here.
            let _ = UiaDisconnectProvider(&self.root);
        }
    }
}

enum Event {
    Focus(i32),
    Spoken(i32),
    Property(i32, UIA_PROPERTY_ID, VARIANT, VARIANT),
    Structure,
}

/// Owns everything it needs, so no borrow of the window state is held while UIA calls back.
#[must_use = "call .raise() after the borrow of the window state has ended"]
pub struct Events {
    s: Arc<Shared>,
    root: IRawElementProviderSimple,
    list: Vec<Event>,
}

impl Events {
    /// May send WM_GETOBJECT to the window before it returns.
    pub fn raise(self) {
        let simple = |id| -> IRawElementProviderSimple { Element { s: self.s.clone(), id }.into() };
        for e in self.list {
            unsafe {
                let _ = match e {
                    Event::Spoken(id) => UiaRaiseAutomationEvent(&simple(id), UIA_LiveRegionChangedEventId),
                    Event::Focus(id) => UiaRaiseAutomationEvent(&simple(id), UIA_AutomationFocusChangedEventId),
                    Event::Property(id, prop, a, b) => UiaRaiseAutomationPropertyChangedEvent(&simple(id), prop, &a, &b),
                    Event::Structure => {
                        UiaRaiseStructureChangedEvent(&self.root, StructureChangeType_ChildrenInvalidated, std::ptr::null_mut(), 0)
                    }
                };
            }
        }
    }
}
