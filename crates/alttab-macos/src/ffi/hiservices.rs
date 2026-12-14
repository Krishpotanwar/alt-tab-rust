//! ApplicationServices / HIServices AXUIElement & legacy ProcessSerialNumber FFI helpers.

use std::ffi::c_void;
use std::ptr::null;
use std::time::Instant;

use alttab_core::tab_groups::{AxChildrenTraversal, MissingTabTitles};
use alttab_core::types::{AxError, Point, Size};
use alttab_core::window_state::{BruteForceWindowMatch, TabGroupObservation};
use objc2_core_foundation::{
    CFArray, CFBoolean, CFData, CFDictionary, CFGetTypeID, CFRetained, CFRunLoop, CFString,
    CFType, CFTypeID, CFURL, CGPoint, CGSize,
};

use super::skylight::{CgWindowId, ProcessSerialNumber};

pub type AxUiElementRef = *const c_void;
pub type AxObserverRef = *const c_void;
pub type AxValueRef = *const c_void;
pub type RawAxError = i32;
pub type AxUiElementId = u64;

pub const K_AX_ERROR_SUCCESS: RawAxError = 0;
pub const K_AX_ERROR_FAILURE: RawAxError = -25200;
pub const K_AX_ERROR_INVALID_UI_ELEMENT: RawAxError = -25202;
pub const K_AX_ERROR_CANNOT_COMPLETE: RawAxError = -25204;
pub const K_AX_ERROR_ATTRIBUTE_UNSUPPORTED: RawAxError = -25205;
pub const K_AX_ERROR_ACTION_UNSUPPORTED: RawAxError = -25206;
pub const K_AX_ERROR_NOTIFICATION_UNSUPPORTED: RawAxError = -25207;
pub const K_AX_ERROR_NOT_IMPLEMENTED: RawAxError = -25208;
pub const K_AX_ERROR_NOTIFICATION_ALREADY_REGISTERED: RawAxError = -25209;
pub const K_AX_ERROR_NO_VALUE: RawAxError = -25212;

pub const K_AX_VALUE_CGPOINT_TYPE: u32 = 1;
pub const K_AX_VALUE_CGSIZE_TYPE: u32 = 2;
pub const K_AX_VALUE_AXERROR_TYPE: u32 = 5;

pub type AxObserverCallback = unsafe extern "C" fn(
    observer: AxObserverRef,
    element: AxUiElementRef,
    notification: *const CFString,
    refcon: *mut c_void,
);

unsafe extern "C" {
    pub fn AXIsProcessTrustedWithOptions(options: *const CFDictionary) -> bool;
    pub fn AXUIElementCreateApplication(pid: libc::pid_t) -> AxUiElementRef;
    pub fn AXUIElementCreateSystemWide() -> AxUiElementRef;
    pub fn AXUIElementGetPid(element: AxUiElementRef, pid: *mut libc::pid_t) -> RawAxError;
    pub fn AXUIElementSetMessagingTimeout(
        element: AxUiElementRef,
        timeout_in_seconds: f32,
    ) -> RawAxError;
    pub fn AXUIElementCopyAttributeValue(
        element: AxUiElementRef,
        attribute: *const CFString,
        value: *mut *const CFType,
    ) -> RawAxError;
    pub fn AXUIElementCopyMultipleAttributeValues(
        element: AxUiElementRef,
        attributes: *const CFArray,
        options: u32,
        values: *mut *const CFArray,
    ) -> RawAxError;
    pub fn AXUIElementGetAttributeValueCount(
        element: AxUiElementRef,
        attribute: *const CFString,
        count: *mut isize,
    ) -> RawAxError;
    pub fn AXUIElementCopyAttributeValues(
        element: AxUiElementRef,
        attribute: *const CFString,
        index: isize,
        max_values: isize,
        values: *mut *const CFArray,
    ) -> RawAxError;
    pub fn AXUIElementSetAttributeValue(
        element: AxUiElementRef,
        attribute: *const CFString,
        value: *const CFType,
    ) -> RawAxError;
    pub fn AXUIElementPerformAction(
        element: AxUiElementRef,
        action: *const CFString,
    ) -> RawAxError;
    pub fn AXObserverCreate(
        application: libc::pid_t,
        callback: AxObserverCallback,
        out_observer: *mut AxObserverRef,
    ) -> RawAxError;
    pub fn AXObserverGetRunLoopSource(observer: AxObserverRef) -> *const c_void;
    pub fn AXObserverAddNotification(
        observer: AxObserverRef,
        element: AxUiElementRef,
        notification: *const CFString,
        refcon: *mut c_void,
    ) -> RawAxError;
    pub fn AXObserverRemoveNotification(
        observer: AxObserverRef,
        element: AxUiElementRef,
        notification: *const CFString,
    ) -> RawAxError;
    pub fn AXValueGetTypeID() -> CFTypeID;
    pub fn AXValueGetType(value: AxValueRef) -> u32;
    pub fn AXValueGetValue(value: AxValueRef, the_type: u32, value_ptr: *mut c_void) -> bool;
    pub fn AXUIElementGetTypeID() -> CFTypeID;

    pub fn _AXUIElementGetWindow(element: AxUiElementRef, wid: *mut CgWindowId) -> RawAxError;
    pub fn _AXUIElementCreateWithRemoteToken(data: *const CFData) -> AxUiElementRef;
    pub fn GetProcessForPID(pid: libc::pid_t, psn: *mut ProcessSerialNumber) -> i32;

    pub fn CFDataCreateMutable(allocator: *const c_void, capacity: isize) -> *mut c_void;
    pub fn CFDataSetLength(the_data: *mut c_void, length: isize);
    pub fn CFDataGetMutableBytePtr(the_data: *mut c_void) -> *mut u8;
    pub fn CFArrayCreate(
        allocator: *const c_void,
        values: *const *const c_void,
        num_values: isize,
        callbacks: *const c_void,
    ) -> *const CFArray;
    pub fn CFArrayGetCount(the_array: *const CFArray) -> isize;
    pub fn CFArrayGetValueAtIndex(the_array: *const CFArray, idx: isize) -> *const c_void;
    pub fn CFBooleanGetValue(boolean: *const CFBoolean) -> bool;
    pub fn CFDataGetLength(the_data: *const CFData) -> isize;
    pub fn CFDataGetBytePtr(the_data: *const CFData) -> *const u8;
    pub fn CFStringGetTypeID() -> CFTypeID;
    pub fn CFBooleanGetTypeID() -> CFTypeID;
    pub fn CFDataGetTypeID() -> CFTypeID;
    pub fn CFURLGetTypeID() -> CFTypeID;
    pub fn CFArrayGetTypeID() -> CFTypeID;
    pub fn CFRelease(cf: *const c_void);
    pub fn CFRetain(cf: *const c_void) -> *const c_void;
    pub static kCFTypeArrayCallBacks: c_void;
    pub static kCFTypeDictionaryKeyCallBacks: c_void;
    pub static kCFTypeDictionaryValueCallBacks: c_void;
    pub static kCFAllocatorDefault: *const c_void;
}

/// Owned, reference-counted wrapper around a raw `AXUIElementRef`.
#[derive(Debug)]
pub struct AxElement {
    raw: AxUiElementRef,
}

unsafe impl Send for AxElement {}
unsafe impl Sync for AxElement {}

impl Clone for AxElement {
    fn clone(&self) -> Self {
        unsafe { CFRetain(self.raw) };
        Self { raw: self.raw }
    }
}

impl Drop for AxElement {
    fn drop(&mut self) {
        if !self.raw.is_null() {
            unsafe { CFRelease(self.raw) };
        }
    }
}

impl PartialEq for AxElement {
    fn eq(&self, other: &Self) -> bool {
        self.raw == other.raw
    }
}

#[derive(Debug, Default, Clone)]
pub struct AxAttributes {
    pub title: Option<String>,
    pub role: Option<String>,
    pub subrole: Option<String>,
    pub status_label: Option<String>,
    pub is_minimized: Option<bool>,
    pub is_fullscreen: Option<bool>,
    pub is_main: Option<bool>,
    pub app_is_running: Option<bool>,
    pub url: Option<String>,
    pub focused_window: Option<AxElement>,
    pub main_window: Option<AxElement>,
    pub close_button: Option<AxElement>,
    pub children: Option<Vec<AxElement>>,
    pub windows: Option<Vec<AxElement>>,
    pub position: Option<Point>,
    pub size: Option<Size>,
}

pub fn set_global_ax_timeout(seconds: f32) {
    unsafe {
        let sys = AXUIElementCreateSystemWide();
        if !sys.is_null() {
            AXUIElementSetMessagingTimeout(sys, seconds);
            CFRelease(sys);
        }
    }
}

pub fn run_on_correct_thread<T, F>(pid: libc::pid_t, f: F) -> T
where
    F: FnOnce() -> T + Send,
    T: Send,
{
    let own_pid = unsafe { libc::getpid() };
    let is_main = match (CFRunLoop::current(), CFRunLoop::main()) {
        (Some(c), Some(m)) => std::ptr::eq(&*c, &*m),
        _ => false,
    };
    if pid == own_pid && !is_main {
        let slot = std::sync::Mutex::new(None);
        dispatch2::DispatchQueue::main().exec_sync(|| {
            *slot.lock().expect("ax sync slot") = Some(f());
        });
        slot.into_inner().expect("ax sync slot").expect("closure ran")
    } else {
        f()
    }
}

impl AxElement {
    /// # Safety
    /// Caller transfers ownership of one CoreFoundation retain count.
    pub unsafe fn from_retained(raw: AxUiElementRef) -> Option<Self> {
        (!raw.is_null()).then_some(Self { raw })
    }

    /// # Safety
    /// `raw` must be null or a valid non-dangling `AXUIElementRef`.
    pub unsafe fn from_unretained(raw: AxUiElementRef) -> Option<Self> {
        if raw.is_null() {
            None
        } else {
            unsafe { CFRetain(raw) };
            Some(Self { raw })
        }
    }

    pub fn application(pid: libc::pid_t) -> Option<Self> {
        let raw = unsafe { AXUIElementCreateApplication(pid) };
        unsafe { Self::from_retained(raw) }
    }

    pub fn as_raw(&self) -> AxUiElementRef {
        self.raw
    }

    pub fn cg_window_id(&self, pid: libc::pid_t) -> Result<CgWindowId, AxError> {
        run_on_correct_thread(pid, || {
            let mut wid: CgWindowId = 0;
            let err = unsafe { _AXUIElementGetWindow(self.raw, &mut wid) };
            ax_err_result(err).map(|()| wid)
        })
    }

    pub fn liveness(&self, pid: libc::pid_t) -> RawAxError {
        run_on_correct_thread(pid, || {
            let key = CFString::from_str("AXRole");
            let mut value: *const CFType = null();
            let err = unsafe { AXUIElementCopyAttributeValue(self.raw, &*key, &mut value) };
            if !value.is_null() {
                unsafe { CFRelease(value.cast()) };
            }
            err
        })
    }

    pub fn raise_window(&self) -> RawAxError {
        let action = CFString::from_str("AXRaise");
        unsafe { AXUIElementPerformAction(self.raw, &*action) }
    }

    pub fn perform_action(&self, action: &str) -> Result<(), AxError> {
        let cf_action = CFString::from_str(action);
        let err = unsafe { AXUIElementPerformAction(self.raw, &*cf_action) };
        ax_err_result(err)
    }

    pub fn set_bool_attribute(&self, key: &str, val: bool) -> Result<(), AxError> {
        let cf_key = CFString::from_str(key);
        let cf_val = CFBoolean::new(val);
        let err = unsafe {
            AXUIElementSetAttributeValue(self.raw, &*cf_key, (cf_val as *const CFBoolean).cast())
        };
        ax_err_result(err)
    }

    pub fn element_id(&self) -> Option<AxUiElementId> {
        unsafe {
            let data_ptr = *(self.raw.cast::<u8>().add(0x20).cast::<*const CFData>());
            if data_ptr.is_null()
                || CFGetTypeID(Some(&*(data_ptr.cast::<CFType>()))) != CFDataGetTypeID()
            {
                return None;
            }
            let len = CFDataGetLength(data_ptr);
            if len < 8 {
                return None;
            }
            let bytes = CFDataGetBytePtr(data_ptr);
            if bytes.is_null() {
                return None;
            }
            let mut id: AxUiElementId = 0;
            std::ptr::copy_nonoverlapping(bytes, (&mut id as *mut AxUiElementId).cast::<u8>(), 8);
            Some(id)
        }
    }

    pub fn attributes(&self, keys: &[&str], pid: libc::pid_t) -> Result<AxAttributes, AxError> {
        run_on_correct_thread(pid, || self.attributes_inline(keys))
    }

    fn attributes_inline(&self, keys: &[&str]) -> Result<AxAttributes, AxError> {
        let cf_keys: Vec<CFRetained<CFString>> = keys.iter().map(|k| CFString::from_str(k)).collect();
        let ptrs: Vec<*const c_void> = cf_keys.iter().map(|s| (&**s as *const CFString).cast()).collect();
        let arr = unsafe {
            CFArrayCreate(
                kCFAllocatorDefault,
                ptrs.as_ptr(),
                ptrs.len() as isize,
                &kCFTypeArrayCallBacks,
            )
        };
        if arr.is_null() {
            return Err(AxError::NoAnswer);
        }
        let mut values: *const CFArray = null();
        let err = unsafe { AXUIElementCopyMultipleAttributeValues(self.raw, arr, 0, &mut values) };
        unsafe { CFRelease(arr.cast()) };
        ax_err_result(err)?;
        if values.is_null() {
            return Ok(AxAttributes::default());
        }
        let count = unsafe { CFArrayGetCount(values) } as usize;
        let mut result = AxAttributes::default();
        for (i, &key) in keys.iter().enumerate() {
            if i >= count {
                break;
            }
            let raw_val = unsafe { CFArrayGetValueAtIndex(values, i as isize) };
            if raw_val.is_null() {
                continue;
            }
            let val: *const CFType = raw_val.cast();
            if is_ax_error_value(val) {
                continue;
            }
            match key {
                "AXTitle" => result.title = read_cf_string(val),
                "AXRole" => result.role = read_cf_string(val),
                "AXSubrole" => result.subrole = read_cf_string(val),
                "AXStatusLabel" => result.status_label = read_cf_string(val),
                "AXMinimized" => result.is_minimized = read_cf_bool(val),
                "AXFullScreen" => result.is_fullscreen = read_cf_bool(val),
                "AXMain" => result.is_main = read_cf_bool(val),
                "AXIsApplicationRunning" => result.app_is_running = read_cf_bool(val),
                "AXURL" => result.url = read_cf_url_string(val),
                "AXFocusedWindow" => result.focused_window = read_ax_element(val),
                "AXMainWindow" => result.main_window = read_ax_element(val),
                "AXCloseButton" => result.close_button = read_ax_element(val),
                "AXChildren" => result.children = read_ax_element_array(val),
                "AXWindows" => result.windows = read_ax_element_array(val),
                "AXPosition" => result.position = read_ax_point(val),
                "AXSize" => result.size = read_ax_size(val),
                _ => {}
            }
        }
        unsafe { CFRelease(values.cast()) };
        Ok(result)
    }

    pub fn windows_including_key_and_main(&self, pid: libc::pid_t) -> Result<Vec<AxElement>, AxError> {
        let attrs = self.attributes(&["AXWindows", "AXFocusedWindow", "AXMainWindow"], pid)?;
        let mut list = attrs.windows.unwrap_or_default();
        let mut push_unique = |cand: Option<AxElement>| {
            if let Some(el) = cand
                && !list.iter().any(|existing| existing == &el)
            {
                list.push(el);
            }
        };
        push_unique(attrs.focused_window);
        push_unique(attrs.main_window);
        Ok(list)
    }

    pub fn tab_group_observation(&self, pid: libc::pid_t) -> TabGroupObservation {
        let start = Instant::now();
        let may_read = || start.elapsed().as_secs_f64() * 1000.0 < 250.0;
        let mut observation = TabGroupObservation::Unknown;
        let mut complete = true;

        let res = self.walk_children(64, pid, &may_read, |child| {
            let Ok(attrs) = child.attributes(&["AXRole"], pid) else {
                complete = false;
                return Some(false);
            };
            if attrs.role.as_deref() != Some("AXTabGroup") {
                return Some(false);
            }
            let mut titles = Vec::new();
            let tabs = child.walk_children(128, pid, &may_read, |tab| {
                let Ok(ta) = tab.attributes(&["AXSubrole", "AXTitle"], pid) else {
                    return None;
                };
                if ta.subrole.as_deref() == Some("AXTabButton") {
                    titles.push(ta.title.unwrap_or_default());
                }
                Some(false)
            });
            if tabs == AxChildrenTraversal::COMPLETE {
                observation = if titles.len() >= 2 {
                    TabGroupObservation::Group {
                        titles,
                        token: child.element_id(),
                    }
                } else {
                    TabGroupObservation::Standalone
                };
            }
            Some(true)
        });

        if res == AxChildrenTraversal::COMPLETE && complete && observation == TabGroupObservation::Unknown {
            TabGroupObservation::Standalone
        } else {
            observation
        }
    }

    fn walk_children<F, M>(
        &self,
        page_size: usize,
        pid: libc::pid_t,
        may_read: &M,
        mut visit: F,
    ) -> AxChildrenTraversal
    where
        F: FnMut(&AxElement) -> Option<bool>,
        M: Fn() -> bool,
    {
        if !may_read() {
            return AxChildrenTraversal::BUDGET_EXCEEDED;
        }
        let count_opt = run_on_correct_thread(pid, || {
            let key = CFString::from_str("AXChildren");
            let mut count: isize = 0;
            let err = unsafe { AXUIElementGetAttributeValueCount(self.raw, &*key, &mut count) };
            (err == K_AX_ERROR_SUCCESS && count >= 0).then_some(count as usize)
        });
        let Some(total) = count_opt else {
            return AxChildrenTraversal::READ_FAILED;
        };
        let mut offset = 0usize;
        while offset < total {
            if !may_read() {
                return AxChildrenTraversal::BUDGET_EXCEEDED;
            }
            let page = run_on_correct_thread(pid, || {
                let key = CFString::from_str("AXChildren");
                let mut arr: *const CFArray = null();
                let err = unsafe {
                    AXUIElementCopyAttributeValues(
                        self.raw,
                        &*key,
                        offset as isize,
                        page_size as isize,
                        &mut arr,
                    )
                };
                if err != K_AX_ERROR_SUCCESS || arr.is_null() {
                    return None;
                }
                let els = read_ax_element_array(arr.cast());
                unsafe { CFRelease(arr.cast()) };
                els
            });
            let Some(elements) = page else {
                return AxChildrenTraversal::READ_FAILED;
            };
            let fetched = elements.len();
            if fetched == 0 {
                break;
            }
            for el in &elements {
                match visit(el) {
                    Some(true) => return AxChildrenTraversal::STOPPED,
                    Some(false) => {}
                    None => return AxChildrenTraversal::READ_FAILED,
                }
            }
            offset += fetched;
        }
        AxChildrenTraversal::COMPLETE
    }
}

pub fn windows_by_brute_force(
    pid: libc::pid_t,
    wids: &std::collections::HashSet<CgWindowId>,
    budget_ms: f64,
) -> std::collections::HashMap<CgWindowId, AxElement> {
    let mut found = std::collections::HashMap::new();
    if wids.is_empty() {
        return found;
    }
    let mut remaining = wids.clone();
    brute_force_elements(pid, 0, budget_ms, |cand, may_ipc| {
        if !may_ipc() {
            return false;
        }
        let Ok(wid) = cand.cg_window_id(pid) else {
            return false;
        };
        if !remaining.contains(&wid) || !may_ipc() {
            return false;
        }
        let role = cand
            .attributes(&["AXRole"], pid)
            .ok()
            .and_then(|a| a.role);
        if !BruteForceWindowMatch::is_target_window_root(Some(wid), role.as_deref(), wid) {
            return false;
        }
        found.insert(wid, cand.clone());
        remaining.remove(&wid);
        remaining.is_empty()
    });
    found
}

pub fn discover_inactive_tabs<F>(
    pid: libc::pid_t,
    excluding: &std::collections::HashSet<CgWindowId>,
    titles: &[String],
    start_id: AxUiElementId,
    budget_ms: f64,
    mut adopt: F,
) -> (usize, AxUiElementId)
where
    F: FnMut(CgWindowId, AxElement, String) -> bool,
{
    let mut seen = std::collections::HashSet::new();
    let mut missing = MissingTabTitles::new(titles.to_vec());
    let next_id = brute_force_elements(pid, start_id, budget_ms, |element, may_ipc| {
        if !may_ipc() {
            return false;
        }
        let Ok(wid) = element.cg_window_id(pid) else {
            return false;
        };
        if wid == 0 || excluding.contains(&wid) || !seen.insert(wid) || !may_ipc() {
            return false;
        }
        let Ok(a) = element.attributes(&["AXSubrole", "AXTitle"], pid) else {
            return false;
        };
        if a.subrole.as_deref() != Some("AXStandardWindow") {
            return false;
        }
        let Some(title) = a.title else {
            return false;
        };
        missing.consider(&title, || may_ipc() && adopt(wid, element.clone(), title.clone()))
    });
    (missing.adopted, next_id)
}

fn brute_force_elements<F>(
    pid: libc::pid_t,
    start_id: AxUiElementId,
    budget_ms: f64,
    mut inspect: F,
) -> AxUiElementId
where
    F: FnMut(&AxElement, &dyn Fn() -> bool) -> bool,
{
    unsafe {
        let token = CFDataCreateMutable(kCFAllocatorDefault, 20);
        if token.is_null() {
            return start_id;
        }
        CFDataSetLength(token, 20);
        let bytes = CFDataGetMutableBytePtr(token);
        if bytes.is_null() {
            CFRelease(token);
            return start_id;
        }
        std::ptr::write_bytes(bytes, 0, 20);
        std::ptr::copy_nonoverlapping(pid.to_ne_bytes().as_ptr(), bytes, 4);
        let magic: i32 = 0x636f_636f;
        std::ptr::copy_nonoverlapping(magic.to_ne_bytes().as_ptr(), bytes.add(8), 4);

        let started = Instant::now();
        let may_ipc = || started.elapsed().as_secs_f64() * 1000.0 < budget_ms;
        let mut id = start_id;
        while may_ipc() {
            std::ptr::copy_nonoverlapping(id.to_ne_bytes().as_ptr(), bytes.add(12), 8);
            let raw = _AXUIElementCreateWithRemoteToken(token.cast());
            if let Some(el) = AxElement::from_retained(raw)
                && inspect(&el, &may_ipc)
            {
                id = id.wrapping_add(1);
                break;
            }
            id = id.wrapping_add(1);
        }
        CFRelease(token);
        id
    }
}

fn ax_err_result(err: RawAxError) -> Result<(), AxError> {
    if err == K_AX_ERROR_SUCCESS {
        Ok(())
    } else if err == K_AX_ERROR_CANNOT_COMPLETE {
        Err(AxError::AppUnresponsive)
    } else {
        Err(AxError::NoAnswer)
    }
}

fn is_ax_error_value(val: *const CFType) -> bool {
    unsafe {
        CFGetTypeID(Some(&*val)) == AXValueGetTypeID()
            && AXValueGetType(val.cast()) == K_AX_VALUE_AXERROR_TYPE
    }
}

fn read_cf_string(val: *const CFType) -> Option<String> {
    unsafe {
        if CFGetTypeID(Some(&*val)) != CFStringGetTypeID() {
            return None;
        }
        Some((&*(val.cast::<CFString>())).to_string())
    }
}

fn read_cf_bool(val: *const CFType) -> Option<bool> {
    unsafe {
        if CFGetTypeID(Some(&*val)) != CFBooleanGetTypeID() {
            return None;
        }
        Some(CFBooleanGetValue(val.cast::<CFBoolean>()))
    }
}

fn read_cf_url_string(val: *const CFType) -> Option<String> {
    unsafe {
        if CFGetTypeID(Some(&*val)) != CFURLGetTypeID() {
            return None;
        }
        let url = &*(val.cast::<CFURL>());
        Some(url.string().to_string())
    }
}

fn read_ax_element(val: *const CFType) -> Option<AxElement> {
    unsafe {
        if CFGetTypeID(Some(&*val)) != AXUIElementGetTypeID() {
            return None;
        }
        AxElement::from_unretained(val.cast())
    }
}

fn read_ax_element_array(val: *const CFType) -> Option<Vec<AxElement>> {
    unsafe {
        if CFGetTypeID(Some(&*val)) != CFArrayGetTypeID() {
            return None;
        }
        let arr: *const CFArray = val.cast();
        let count = CFArrayGetCount(arr) as usize;
        let mut out = Vec::with_capacity(count);
        for i in 0..count {
            let item = CFArrayGetValueAtIndex(arr, i as isize);
            if !item.is_null()
                && CFGetTypeID(Some(&*(item.cast::<CFType>()))) == AXUIElementGetTypeID()
                && let Some(el) = AxElement::from_unretained(item)
            {
                out.push(el);
            }
        }
        Some(out)
    }
}

fn read_ax_point(val: *const CFType) -> Option<Point> {
    unsafe {
        if CFGetTypeID(Some(&*val)) != AXValueGetTypeID()
            || AXValueGetType(val.cast()) != K_AX_VALUE_CGPOINT_TYPE
        {
            return None;
        }
        let mut pt = CGPoint::ZERO;
        if AXValueGetValue(val.cast(), K_AX_VALUE_CGPOINT_TYPE, (&mut pt as *mut CGPoint).cast()) {
            Some(Point::new(pt.x, pt.y))
        } else {
            None
        }
    }
}

fn read_ax_size(val: *const CFType) -> Option<Size> {
    unsafe {
        if CFGetTypeID(Some(&*val)) != AXValueGetTypeID()
            || AXValueGetType(val.cast()) != K_AX_VALUE_CGSIZE_TYPE
        {
            return None;
        }
        let mut sz = CGSize::ZERO;
        if AXValueGetValue(val.cast(), K_AX_VALUE_CGSIZE_TYPE, (&mut sz as *mut CGSize).cast()) {
            Some(Size::new(sz.width, sz.height))
        } else {
            None
        }
    }
}

pub fn process_serial_number(pid: libc::pid_t) -> Option<ProcessSerialNumber> {
    let mut psn = ProcessSerialNumber::default();
    let status = unsafe { GetProcessForPID(pid, &mut psn) };
    (status == 0).then_some(psn)
}
