//! Private SkyLight / CoreGraphics WindowServer SPI bindings and C-ABI wrappers.

use std::ffi::c_void;
use std::sync::OnceLock;

use objc2_core_foundation::{CFArray, CFData, CGRect, CFString, CFType};
use objc2_core_graphics::CGError;

pub type CgsConnectionId = u32;
pub type CgsSpaceId = u64;
pub type CgWindowId = u32;

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ProcessSerialNumber {
    pub high_long_of_psn: u32,
    pub low_long_of_psn: u32,
}

#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlpsMode {
    AllWindows = 0x100,
    UserGenerated = 0x200,
    NoWindows = 0x400,
}

#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CgsSpaceMask {
    Current = 5,
    Other = 6,
    All = 7,
}

pub mod capture_options {
    pub const IGNORE_GLOBAL_CLIP_SHAPE: u32 = 1 << 11;
    pub const BEST_RESOLUTION: u32 = 1 << 8;
    pub const FULL_SIZE: u32 = 1 << 19;
}

pub mod copy_windows_options {
    pub const INVISIBLE_1: isize = 1 << 0;
    pub const SCREEN_SAVER_LEVEL_1000: isize = 1 << 1;
    pub const INVISIBLE_2: isize = 1 << 2;
}

pub const SLS_WINDOW_QUERY_TITLES: i32 = 1 << 0;

pub type CgsConnectionNotifyProc = unsafe extern "C" fn(
    event: u32,
    data: *mut c_void,
    data_length: isize,
    context: *mut c_void,
    cid: CgsConnectionId,
);

unsafe extern "C" {
    pub fn CGSMainConnectionID() -> CgsConnectionId;
    pub fn CGSHWCaptureWindowList(
        cid: CgsConnectionId,
        window_list: *mut CgWindowId,
        window_count: u32,
        options: u32,
    ) -> *const CFArray;
    pub fn CGSCopyManagedDisplaySpaces(cid: CgsConnectionId) -> *const CFArray;
    pub fn CGSCopyWindowsWithOptionsAndTags(
        cid: CgsConnectionId,
        owner: isize,
        spaces: *const CFArray,
        options: isize,
        set_tags: *mut isize,
        clear_tags: *mut isize,
    ) -> *const CFArray;
    pub fn CGSManagedDisplayGetCurrentSpace(
        cid: CgsConnectionId,
        display_uuid: *const CFString,
    ) -> CgsSpaceId;
    pub fn CGSCopyWindowProperty(
        cid: CgsConnectionId,
        wid: CgWindowId,
        property: *const CFString,
        value: *mut *const CFType,
    ) -> CGError;
    pub fn CGSCopySpacesForWindows(
        cid: CgsConnectionId,
        mask: u32,
        wids: *const CFArray,
    ) -> *const CFArray;
    pub fn CGSSetSymbolicHotKeyEnabled(hot_key: i32, is_enabled: bool) -> CGError;
    pub fn CGSCopyActiveMenuBarDisplayIdentifier(cid: CgsConnectionId) -> *const CFString;

    pub fn _SLPSSetFrontProcessWithOptions(
        psn: *mut ProcessSerialNumber,
        wid: CgWindowId,
        mode: u32,
    ) -> CGError;
    pub fn SLSSpaceSetFrontPSN(
        cid: CgsConnectionId,
        sid: CgsSpaceId,
        psn: ProcessSerialNumber,
    ) -> CGError;
    pub fn SLPSPostEventRecordTo(
        psn: *mut ProcessSerialNumber,
        bytes: *mut u8,
    ) -> CGError;

    pub fn SLSRegisterConnectionNotifyProc(
        cid: CgsConnectionId,
        proc_cb: CgsConnectionNotifyProc,
        event: u32,
        context: *mut c_void,
    ) -> CGError;
    pub fn SLSRequestNotificationsForWindows(
        cid: CgsConnectionId,
        window_list: *mut CgWindowId,
        window_count: i32,
    ) -> CGError;

    pub fn SLSWindowQueryWindows(
        cid: CgsConnectionId,
        windows: *const CFArray,
        options: i32,
    ) -> *const c_void;
    pub fn SLSWindowQueryResultCopyWindows(query: *const c_void) -> *const c_void;
    pub fn SLSWindowIteratorAdvance(iterator: *const c_void) -> bool;
    pub fn SLSWindowIteratorGetWindowID(iterator: *const c_void) -> CgWindowId;
    pub fn SLSWindowIteratorGetParentID(iterator: *const c_void) -> CgWindowId;
    pub fn SLSWindowIteratorGetAlpha(iterator: *const c_void) -> f32;
    pub fn SLSWindowIteratorGetPID(iterator: *const c_void) -> libc::pid_t;
    pub fn SLSWindowIteratorGetAttributes(iterator: *const c_void) -> u64;
    pub fn SLSWindowIteratorGetLevel(iterator: *const c_void) -> i32;
    pub fn SLSWindowIteratorGetSpaceTypeMask(iterator: *const c_void) -> u64;
    pub fn SLSWindowIteratorGetTags(iterator: *const c_void) -> u64;
    pub fn SLSWindowIteratorCopyTitle(iterator: *const c_void) -> *const CFString;

    pub fn CFRelease(cf: *const c_void);
    pub fn CFRetain(cf: *const c_void) -> *const c_void;
}

pub fn cgs_connection() -> CgsConnectionId {
    static CONN: OnceLock<CgsConnectionId> = OnceLock::new();
    *CONN.get_or_init(|| unsafe { CGSMainConnectionID() })
}

/// Bind `SLSWindowIteratorGetBounds` dynamically as a C-ABI function returning `CGRect` by value,
/// ensuring both `arm64` SIMD return registers and `x86_64` hidden `sret` ABI work without crash (#5819).
pub fn sls_window_iterator_get_bounds(iterator: *const c_void) -> CGRect {
    type GetBoundsFn = unsafe extern "C" fn(*const c_void) -> CGRect;
    static FN: OnceLock<Option<GetBoundsFn>> = OnceLock::new();
    let func = FN.get_or_init(|| unsafe {
        let sym = libc::dlsym(libc::RTLD_DEFAULT, c"SLSWindowIteratorGetBounds".as_ptr());
        if sym.is_null() {
            None
        } else {
            Some(std::mem::transmute::<*mut c_void, GetBoundsFn>(sym))
        }
    });
    match func {
        Some(f) => unsafe { f(iterator) },
        None => CGRect::ZERO,
    }
}

/// Post synthetic key-focus CGSEventRecord (`0x100` bytes with out-of-content click coordinates) to make `wid` key (#5381, #5900).
pub fn make_key_window(psn: &mut ProcessSerialNumber, wid: CgWindowId) {
    let mut bytes = [0u8; 0x100];
    bytes[0x04] = 0xF8;
    bytes[0x3A] = 0x10;
    let point = objc2_core_foundation::CGPoint::new(300_000.0, 300_000.0);
    let point_bytes = unsafe {
        std::slice::from_raw_parts(
            (&point as *const objc2_core_foundation::CGPoint).cast::<u8>(),
            std::mem::size_of::<objc2_core_foundation::CGPoint>(),
        )
    };
    bytes[0x10..0x10 + point_bytes.len()].copy_from_slice(point_bytes);
    bytes[0x20..0x20 + point_bytes.len()].copy_from_slice(point_bytes);
    let wid_bytes = wid.to_ne_bytes();
    bytes[0x3C..0x40].copy_from_slice(&wid_bytes);

    unsafe {
        bytes[0x08] = 0x01;
        SLPSPostEventRecordTo(psn, bytes.as_mut_ptr());
        bytes[0x08] = 0x02;
        SLPSPostEventRecordTo(psn, bytes.as_mut_ptr());
    }
}

pub fn set_native_command_tab_enabled(enabled: bool, hotkeys: &[alttab_core::types::SymbolicHotKey]) {
    for &hk in hotkeys {
        unsafe {
            CGSSetSymbolicHotKeyEnabled(hk as i32, enabled);
        }
    }
}

/// Unused import guard when `CFData` isn't referenced directly here.
pub fn _cfdata_marker(_: *const CFData) {}
