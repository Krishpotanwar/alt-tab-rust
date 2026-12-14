//! macOS Accessibility & Screen Recording permissions detection, TCC prompts, and live change notifications.

use std::ffi::{c_char, c_void};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use alttab_core::onboarding::{PermissionFlow, PermissionStatus};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2::msg_send;
use objc2_core_foundation::{CFBoolean, CFDictionary, CFString};
use objc2_core_graphics::{
    CGMainDisplayID, CGPreflightScreenCaptureAccess, CGRequestScreenCaptureAccess, CGWindowID,
    CGWindowListCopyWindowInfo, CGWindowListOption,
};
use objc2_foundation::{NSArray, NSError, NSString, NSURL};

use crate::ffi::hiservices::{
    CFArrayGetCount, CFArrayGetValueAtIndex, CFRelease, AXIsProcessTrustedWithOptions,
};
use crate::preferences_store::PreferencesStore;
use crate::schedulers::{dispatch_main_async, BackgroundWork};

const NOTIFY_TOKEN_INVALID: i32 = -1;

unsafe extern "C" {
    fn CFDictionaryGetValue(the_dict: *const c_void, key: *const c_void) -> *const c_void;
    fn CFNumberGetValue(number: *const c_void, the_type: isize, value_ptr: *mut c_void) -> bool;
    fn CFDictionaryCreate(
        allocator: *const c_void,
        keys: *const *const c_void,
        values: *const *const c_void,
        num_values: isize,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> *const CFDictionary;

    fn task_info(
        target_task: u32,
        flavor: i32,
        task_info_out: *mut i32,
        task_info_out_cnt: *mut u32,
    ) -> i32;
    static mach_task_self_: u32;

    fn notify_register_dispatch(
        name: *const c_char,
        out_token: *mut i32,
        queue: *const c_void,
        handler: &block2::Block<dyn Fn(i32)>,
    ) -> u32;

    static kCFAllocatorDefault: *const c_void;
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;
    static kAXTrustedCheckOptionPrompt: *const CFString;
    static kCGWindowOwnerPID: *const CFString;
    static kCGWindowLayer: *const CFString;
    static kCGWindowName: *const CFString;
}

const TASK_AUDIT_TOKEN: i32 = 15;
const K_CF_NUMBER_SINT64_TYPE: isize = 4;

type TccAccessPreflightFn = unsafe extern "C" fn(*const CFString, *const CFDictionary) -> i32;
type TccAccessCheckAuditTokenFn =
    unsafe extern "C" fn(*const CFString, [u32; 8], *const CFDictionary) -> bool;

fn tcc_handle() -> *mut c_void {
    static HANDLE: OnceLock<usize> = OnceLock::new();
    let ptr = *HANDLE.get_or_init(|| unsafe {
        libc::dlopen(
            c"/System/Library/PrivateFrameworks/TCC.framework/TCC".as_ptr(),
            libc::RTLD_LAZY,
        ) as usize
    });
    ptr as *mut c_void
}

fn tcc_access_preflight() -> Option<TccAccessPreflightFn> {
    static FN: OnceLock<Option<TccAccessPreflightFn>> = OnceLock::new();
    *FN.get_or_init(|| unsafe {
        let h = tcc_handle();
        if h.is_null() {
            return None;
        }
        let sym = libc::dlsym(h, c"TCCAccessPreflight".as_ptr());
        if sym.is_null() {
            None
        } else {
            Some(std::mem::transmute::<*mut c_void, TccAccessPreflightFn>(sym))
        }
    })
}

fn tcc_access_check_audit_token() -> Option<TccAccessCheckAuditTokenFn> {
    static FN: OnceLock<Option<TccAccessCheckAuditTokenFn>> = OnceLock::new();
    *FN.get_or_init(|| unsafe {
        let h = tcc_handle();
        if h.is_null() {
            return None;
        }
        let sym = libc::dlsym(h, c"TCCAccessCheckAuditToken".as_ptr());
        if sym.is_null() {
            None
        } else {
            Some(std::mem::transmute::<*mut c_void, TccAccessCheckAuditTokenFn>(sym))
        }
    })
}

fn own_audit_token() -> [u32; 8] {
    let mut token = [0i32; 8];
    let mut count = 8u32;
    unsafe {
        task_info(
            mach_task_self_,
            TASK_AUDIT_TOKEN,
            token.as_mut_ptr(),
            &mut count,
        );
        std::mem::transmute::<[i32; 8], [u32; 8]>(token)
    }
}

pub fn has_no_tcc_entry(service: &str) -> Option<bool> {
    let func = tcc_access_preflight()?;
    let cf_service = CFString::from_str(service);
    let code = unsafe { func(&*cf_service, std::ptr::null()) };
    Some(code == 2)
}

type PermissionCallbacks = (Box<dyn Fn() + Send + Sync>, Box<dyn Fn() + Send + Sync>);

static PRE_STARTUP_PASSED: AtomicBool = AtomicBool::new(false);
static ACCESSIBILITY_STATUS: Mutex<PermissionStatus> = Mutex::new(PermissionStatus::NotGranted);
static SCREEN_RECORDING_STATUS: Mutex<PermissionStatus> = Mutex::new(PermissionStatus::NotGranted);
static CHECK_PENDING: AtomicBool = AtomicBool::new(false);
static RETRY_GENERATION: AtomicU64 = AtomicU64::new(0);
static NOTIFY_TOKEN: Mutex<i32> = Mutex::new(NOTIFY_TOKEN_INVALID);
static STATUS_CHANGED_CB: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

pub struct SystemPermissions;

impl SystemPermissions {
    pub fn pre_startup_passed() -> bool {
        PRE_STARTUP_PASSED.load(Ordering::Acquire)
    }

    pub fn accessibility_status() -> PermissionStatus {
        *ACCESSIBILITY_STATUS.lock().expect("ax perm lock")
    }

    pub fn screen_recording_status() -> PermissionStatus {
        *SCREEN_RECORDING_STATUS.lock().expect("sr perm lock")
    }

    pub fn ensure_permissions_granted<F, S>(on_granted: F, show_window: S)
    where
        F: Fn() + Send + Sync + 'static,
        S: Fn() + Send + Sync + 'static,
    {
        static CALLBACKS: OnceLock<PermissionCallbacks> = OnceLock::new();
        let _ = CALLBACKS.set((Box::new(on_granted), Box::new(show_window)));

        static NOTIFY_REGISTERED: AtomicBool = AtomicBool::new(false);
        if !NOTIFY_REGISTERED.swap(true, Ordering::AcqRel) {
            let block = RcBlock::new(|_token: i32| {
                Self::check_permissions_soon(CALLBACKS.get());
            });
            let mut tok = NOTIFY_TOKEN_INVALID;
            let main_q = dispatch2::DispatchQueue::main();
            let q_ptr = (main_q as *const dispatch2::DispatchQueue).cast::<c_void>();
            unsafe {
                notify_register_dispatch(
                    c"com.apple.tcc.access.changed".as_ptr(),
                    &mut tok,
                    q_ptr,
                    &block,
                );
            }
            *NOTIFY_TOKEN.lock().expect("notify token") = tok;
            std::mem::forget(block);
        }
        Self::check_permissions_soon(CALLBACKS.get());
    }

    pub fn trigger_recheck() {
        Self::check_permissions_soon(None);
    }

    pub fn set_status_changed_callback<F>(cb: F)
    where
        F: Fn() + Send + Sync + 'static,
    {
        let _ = STATUS_CHANGED_CB.set(Box::new(cb));
    }

    pub fn waive_screen_recording() {
        PreferencesStore::shared().set("screenRecordingPermissionSkipped", "true", true);
        *SCREEN_RECORDING_STATUS.lock().expect("sr perm lock") = PermissionStatus::Skipped;
        Self::trigger_recheck();
    }

    pub fn unwaive_screen_recording() {
        PreferencesStore::shared().remove("screenRecordingPermissionSkipped");
        Self::trigger_recheck();
    }

    pub fn request_accessibility() {
        prompt_or_open_pane(
            "kTCCServiceAccessibility",
            "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility",
            || unsafe {
                let k = kAXTrustedCheckOptionPrompt.cast::<c_void>();
                let v = (CFBoolean::new(true) as *const CFBoolean).cast::<c_void>();
                let dict = CFDictionaryCreate(
                    kCFAllocatorDefault,
                    &k,
                    &v,
                    1,
                    &kCFTypeDictionaryKeyCallBacks,
                    &kCFTypeDictionaryValueCallBacks,
                );
                if !dict.is_null() {
                    AXIsProcessTrustedWithOptions(dict);
                    CFRelease(dict.cast());
                }
            },
        );
    }

    pub fn request_screen_recording() {
        prompt_or_open_pane(
            "kTCCServiceScreenCapture",
            "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture",
            || {
                CGRequestScreenCaptureAccess();
            },
        );
    }

    fn check_permissions_soon(callbacks: Option<&'static PermissionCallbacks>) {
        if CHECK_PENDING.swap(true, Ordering::AcqRel) {
            return;
        }
        BackgroundWork::shared().permissions_check.spawn(move || {
            CHECK_PENDING.store(false, Ordering::Release);
            let gen_id = RETRY_GENERATION.fetch_add(1, Ordering::AcqRel) + 1;
            Self::run_check(callbacks, gen_id, 0);
        });
    }

    fn run_check(
        callbacks: Option<&'static PermissionCallbacks>,
        generation: u64,
        attempt: usize,
    ) {
        let ax = detect_accessibility();
        *ACCESSIBILITY_STATUS.lock().expect("ax perm lock") = ax;

        let sr_opt = detect_screen_recording();
        if let Some(sr) = sr_opt {
            *SCREEN_RECORDING_STATUS.lock().expect("sr perm lock") = sr;
        }

        if sr_opt.is_none() && attempt < 3 {
            let delay = Duration::from_millis(500 * (attempt as u64 + 1));
            std::thread::spawn(move || {
                std::thread::sleep(delay);
                BackgroundWork::shared().permissions_check.spawn(move || {
                    if RETRY_GENERATION.load(Ordering::Acquire) == generation {
                        Self::run_check(callbacks, generation, attempt + 1);
                    }
                });
            });
        }

        let current_sr = Self::screen_recording_status();
        let complete = PermissionFlow::is_complete(ax, current_sr);
        if !PRE_STARTUP_PASSED.load(Ordering::Acquire) {
            if complete {
                PRE_STARTUP_PASSED.store(true, Ordering::Release);
                if let Some((on_granted, _)) = callbacks {
                    dispatch_main_async(on_granted);
                }
            } else if let Some((_, show_window)) = callbacks {
                dispatch_main_async(show_window);
            }
        }
        if let Some(cb) = STATUS_CHANGED_CB.get() {
            dispatch_main_async(cb);
        }
    }
}

fn prompt_or_open_pane(
    service: &'static str,
    pane_url: &'static str,
    prompt_fn: fn(),
) {
    BackgroundWork::shared().permissions_check.spawn(move || {
        let never_asked = has_no_tcc_entry(service).unwrap_or(true);
        dispatch_main_async(move || {
            if never_asked {
                prompt_fn();
            } else if let Some(url) = NSURL::URLWithString(&NSString::from_str(pane_url)) {
                objc2_app_kit::NSWorkspace::sharedWorkspace().openURL(&url);
            }
        });
    });
}

pub fn detect_accessibility() -> PermissionStatus {
    if let Some(check) = tcc_access_check_audit_token() {
        let cf_service = CFString::from_str("kTCCServiceAccessibility");
        let granted = unsafe { check(&*cf_service, own_audit_token(), std::ptr::null()) };
        return if granted {
            PermissionStatus::Granted
        } else {
            PermissionStatus::NotGranted
        };
    }
    let trusted = unsafe { AXIsProcessTrustedWithOptions(std::ptr::null()) };
    if trusted {
        PermissionStatus::Granted
    } else {
        PermissionStatus::NotGranted
    }
}

pub fn detect_screen_recording() -> Option<PermissionStatus> {
    if other_apps_window_titles_are_visible() {
        return Some(PermissionStatus::Granted);
    }
    if PreferencesStore::shared()
        .snapshot()
        .screen_recording_permission_skipped
    {
        return Some(if CGPreflightScreenCaptureAccess() {
            PermissionStatus::Granted
        } else {
            PermissionStatus::Skipped
        });
    }
    if has_no_tcc_entry("kTCCServiceScreenCapture") == Some(true) {
        return Some(PermissionStatus::NotGranted);
    }
    is_screen_capture_granted().map(|ok| {
        if ok {
            PermissionStatus::Granted
        } else {
            PermissionStatus::NotGranted
        }
    })
}

fn other_apps_window_titles_are_visible() -> bool {
    let own_pid = unsafe { libc::getpid() };
    let Some(list) = CGWindowListCopyWindowInfo(CGWindowListOption::OptionOnScreenOnly, 0) else {
        return false;
    };
    let arr_ptr = (&*list as *const objc2_core_foundation::CFArray).cast();
    let count = unsafe { CFArrayGetCount(arr_ptr) };
    for i in 0..count {
        let item = unsafe { CFArrayGetValueAtIndex(arr_ptr, i) };
        if item.is_null() {
            continue;
        }
        let pid_val = unsafe { CFDictionaryGetValue(item, kCGWindowOwnerPID.cast()) };
        let mut owner_pid: i64 = 0;
        if pid_val.is_null()
            || !unsafe {
                CFNumberGetValue(
                    pid_val,
                    K_CF_NUMBER_SINT64_TYPE,
                    (&mut owner_pid as *mut i64).cast(),
                )
            }
            || owner_pid as libc::pid_t == own_pid
        {
            continue;
        }
        let layer_val = unsafe { CFDictionaryGetValue(item, kCGWindowLayer.cast()) };
        let mut layer: i64 = -1;
        if layer_val.is_null()
            || !unsafe {
                CFNumberGetValue(
                    layer_val,
                    K_CF_NUMBER_SINT64_TYPE,
                    (&mut layer as *mut i64).cast(),
                )
            }
            || layer != 0
        {
            continue;
        }
        let name_val = unsafe { CFDictionaryGetValue(item, kCGWindowName.cast()) };
        if !name_val.is_null() {
            let cf_str = unsafe { &*(name_val.cast::<CFString>()) };
            if !cf_str.to_string().is_empty() {
                return true;
            }
        }
    }
    false
}

fn is_screen_capture_granted() -> Option<bool> {
    if let Some(sc_class) = screen_capture_content_class() {
        return run_with_timeout(Duration::from_secs(6), move |done| {
            let done_clone = done.clone();
            let block = RcBlock::new(move |content: *mut AnyObject, err: *mut NSError| {
                let ok = err.is_null() && !content.is_null();
                if ok {
                    unsafe { cache_sc_windows_from_content(content) };
                }
                done_clone(ok);
            });
            unsafe {
                let _: () = msg_send![
                    sc_class,
                    getShareableContentExcludingDesktopWindows: Bool::YES,
                    onScreenWindowsOnly: Bool::NO,
                    completionHandler: &*block
                ];
            }
        });
    }

    let main_id = CGMainDisplayID();
    Some(check_display_stream(main_id) == Some(true))
}

fn check_display_stream(display_id: u32) -> Option<bool> {
    unsafe extern "C" {
        fn CGDisplayStreamCreateWithDispatchQueue(
            display: u32,
            output_width: usize,
            output_height: usize,
            pixel_format: i32,
            properties: *const CFDictionary,
            queue: *const c_void,
            handler: *const c_void,
        ) -> *const c_void;
    }
    run_with_timeout(Duration::from_secs(6), move |done| {
        let q = dispatch2::DispatchQueue::global_queue(
            dispatch2::GlobalQueueIdentifier::QualityOfService(dispatch2::DispatchQoS::Default),
        );
        let q_ptr = (&*q as *const dispatch2::DispatchQueue).cast::<c_void>();
        let stream = unsafe {
            CGDisplayStreamCreateWithDispatchQueue(
                display_id,
                1,
                1,
                u32::from_be_bytes(*b"BGRA") as i32,
                std::ptr::null(),
                q_ptr,
                std::ptr::null(),
            )
        };
        let ok = !stream.is_null();
        if ok {
            unsafe { CFRelease(stream) };
        }
        done(ok);
    })
}

pub fn screen_capture_content_class() -> Option<&'static AnyClass> {
    static CLASS: OnceLock<Option<&'static AnyClass>> = OnceLock::new();
    *CLASS.get_or_init(|| unsafe {
        let h = libc::dlopen(
            c"/System/Library/Frameworks/ScreenCaptureKit.framework/ScreenCaptureKit".as_ptr(),
            libc::RTLD_LAZY,
        );
        if h.is_null() {
            return None;
        }
        AnyClass::get(c"SCShareableContent")
    })
}

#[derive(Clone)]
struct CachedScWin(Retained<AnyObject>);

unsafe impl Send for CachedScWin {}
unsafe impl Sync for CachedScWin {}

static CACHED_SC_WINDOWS: Mutex<Vec<CachedScWin>> = Mutex::new(Vec::new());

/// # Safety
/// `content` must be null or a valid `SCShareableContent *`.
pub unsafe fn cache_sc_windows_from_content(content: *mut AnyObject) {
    if content.is_null() {
        return;
    }
    unsafe {
        let windows: *mut NSArray<AnyObject> = msg_send![content, windows];
        if windows.is_null() {
            return;
        }
        let arr = &*windows;
        let mut list = Vec::with_capacity(arr.count());
        for i in 0..arr.count() {
            let item = arr.objectAtIndex(i);
            let raw = (&*item as *const AnyObject).cast_mut();
            if let Some(r) = Retained::retain(raw) {
                list.push(CachedScWin(r));
            }
        }
        *CACHED_SC_WINDOWS.lock().expect("sc cache lock") = list;
    }
}

pub fn cached_sc_window(wid: CGWindowID) -> Option<Retained<AnyObject>> {
    let guard = CACHED_SC_WINDOWS.lock().expect("sc cache lock");
    for w in guard.iter() {
        let w_id: CGWindowID = unsafe { msg_send![&*w.0, windowID] };
        if w_id == wid {
            return Some(w.0.clone());
        }
    }
    None
}

fn run_with_timeout<F>(timeout: Duration, op: F) -> Option<bool>
where
    F: FnOnce(std::sync::Arc<dyn Fn(bool) + Send + Sync>) + Send + 'static,
{
    let pair = std::sync::Arc::new((Mutex::new(None::<bool>), std::sync::Condvar::new()));
    let pair_cb = std::sync::Arc::clone(&pair);
    let done: std::sync::Arc<dyn Fn(bool) + Send + Sync> =
        std::sync::Arc::new(move |val: bool| {
            let (lock, cv) = &*pair_cb;
            let mut g = lock.lock().expect("timeout lock");
            *g = Some(val);
            cv.notify_all();
        });
    BackgroundWork::shared().permissions_system_calls.spawn(move || {
        op(done);
    });
    let (lock, cv) = &*pair;
    let mut g = lock.lock().expect("timeout lock");
    let deadline = std::time::Instant::now() + timeout;
    while g.is_none() {
        let rem = deadline.checked_duration_since(std::time::Instant::now())?;
        let res = cv.wait_timeout(g, rem).expect("timeout lock");
        g = res.0;
        if res.1.timed_out() && g.is_none() {
            return None;
        }
    }
    *g
}
