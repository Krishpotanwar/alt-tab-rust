//! Window thumbnail & full-res Preview capture via ScreenCaptureKit (dynamic runtime bridge
//! supporting macOS 12.3–26+ without hard dyld links) and `CGSHWCaptureWindowList` fallback.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

use alttab_core::types::{Size, WindowId};
use block2::RcBlock;
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::CGImage;
use objc2_foundation::NSError;

use crate::ffi::hiservices::{CFArrayGetCount, CFArrayGetValueAtIndex};
use crate::ffi::skylight::{
    capture_options, cgs_connection, CFRelease, CFRetain, CGSHWCaptureWindowList,
};
use crate::permissions::cached_sc_window;
use crate::schedulers::{ActiveWindowCaptures, BackgroundWork};
use crate::screens::{is_macos_14_or_newer, is_macos_26_or_newer};

static SCREEN_LOCKED: AtomicBool = AtomicBool::new(false);

pub fn set_screen_locked(locked: bool) {
    SCREEN_LOCKED.store(locked, Ordering::Release);
}

pub fn is_screen_locked() -> bool {
    SCREEN_LOCKED.load(Ordering::Acquire)
}

#[derive(Debug, Clone)]
pub struct CaptureSpec {
    pub wid: WindowId,
    pub size: Size,
    pub scale_factor: f64,
    pub is_fullscreen: bool,
    pub full_res: bool,
}

pub struct CapturedImage(pub CFRetained<CGImage>);

unsafe impl Send for CapturedImage {}
unsafe impl Sync for CapturedImage {}

#[derive(Clone, Copy)]
struct SendScWinPtr(usize);

pub fn capture_window_async<F>(spec: CaptureSpec, on_image: F)
where
    F: FnOnce(Option<CapturedImage>) + Send + 'static,
{
    if ActiveWindowCaptures::shared().is_terminating() || is_screen_locked() {
        return;
    }
    BackgroundWork::shared().screenshots.spawn(move || {
        if ActiveWindowCaptures::shared().is_terminating() || is_screen_locked() {
            return;
        }
        if is_macos_26_or_newer()
            && !spec.is_fullscreen
            && let Some(sc_win) = cached_sc_window(spec.wid)
        {
            let ptr = Retained::into_raw(sc_win) as usize;
            capture_with_sck_26(SendScWinPtr(ptr), spec, on_image);
            return;
        }
        if is_macos_14_or_newer()
            && let Some(sc_win) = cached_sc_window(spec.wid)
        {
            let ptr = Retained::into_raw(sc_win) as usize;
            capture_with_sck_image(SendScWinPtr(ptr), spec, on_image);
            return;
        }
        let img = capture_with_cgs(spec.wid);
        on_image(img);
    });
}

pub fn capture_with_cgs(wid: WindowId) -> Option<CapturedImage> {
    if ActiveWindowCaptures::shared().is_terminating() || is_screen_locked() {
        return None;
    }
    ActiveWindowCaptures::shared().run_sync(|| {
        if ActiveWindowCaptures::shared().is_terminating() || is_screen_locked() {
            return None;
        }
        let mut target = wid;
        let opts = capture_options::IGNORE_GLOBAL_CLIP_SHAPE
            | capture_options::BEST_RESOLUTION
            | capture_options::FULL_SIZE;
        let arr = unsafe { CGSHWCaptureWindowList(cgs_connection(), &mut target, 1, opts) };
        if arr.is_null() {
            return None;
        }
        let count = unsafe { CFArrayGetCount(arr) };
        let img = if count > 0 {
            let ptr = unsafe { CFArrayGetValueAtIndex(arr, 0) };
            if !ptr.is_null() {
                unsafe {
                    CFRetain(ptr);
                    Some(CapturedImage(CFRetained::from_raw(
                        std::ptr::NonNull::new_unchecked(ptr as *mut CGImage),
                    )))
                }
            } else {
                None
            }
        } else {
            None
        };
        unsafe { CFRelease(arr.cast()) };
        img
    })?
}

fn sc_screenshot_manager_class() -> Option<&'static AnyClass> {
    static CLASS: OnceLock<Option<&'static AnyClass>> = OnceLock::new();
    *CLASS.get_or_init(|| unsafe {
        let _ = libc::dlopen(
            c"/System/Library/Frameworks/ScreenCaptureKit.framework/ScreenCaptureKit".as_ptr(),
            libc::RTLD_LAZY,
        );
        AnyClass::get(c"SCScreenshotManager")
    })
}

fn capture_with_sck_26<F>(sc_win: SendScWinPtr, spec: CaptureSpec, on_image: F)
where
    F: FnOnce(Option<CapturedImage>) + Send + 'static,
{
    let Some(mgr_cls) = sc_screenshot_manager_class() else {
        on_image(capture_with_cgs(spec.wid));
        return;
    };
    let Some(filter_cls) = AnyClass::get(c"SCContentFilter") else {
        on_image(capture_with_cgs(spec.wid));
        return;
    };
    let Some(cfg_cls) = AnyClass::get(c"SCScreenshotConfiguration") else {
        capture_with_sck_image(sc_win, spec, on_image);
        return;
    };

    let (pw, ph) = compute_pixel_size(spec.size, spec.scale_factor, spec.full_res);
    let wid_fallback = spec.wid;
    let cb_slot = std::sync::Arc::new(std::sync::Mutex::new(Some(on_image)));
    ActiveWindowCaptures::shared().run(move |gate| {
        if ActiveWindowCaptures::shared().is_terminating() || is_screen_locked() {
            unsafe {
                let _ = Retained::from_raw(sc_win.0 as *mut AnyObject);
            }
            gate.finish();
            return;
        }
        unsafe {
            let retained_win = Retained::from_raw(sc_win.0 as *mut AnyObject).expect("sc win");
            let filter_alloc: *mut AnyObject = msg_send![filter_cls, alloc];
            let filter: *mut AnyObject =
                msg_send![filter_alloc, initWithDesktopIndependentWindow: &*retained_win];
            let config: *mut AnyObject = msg_send![cfg_cls, new];
            let _: () = msg_send![config, setWidth: pw as isize];
            let _: () = msg_send![config, setHeight: ph as isize];
            let _: () = msg_send![config, setShowsCursor: Bool::NO];

            let cb_inner = std::sync::Arc::clone(&cb_slot);
            let block = RcBlock::new(move |output: *mut AnyObject, err: *mut NSError| {
                gate.finish();
                let img = if err.is_null() && !output.is_null() {
                    let sdr: *mut c_void = msg_send![output, sdrImage];
                    if !sdr.is_null() {
                        CFRetain(sdr);
                        Some(CapturedImage(CFRetained::from_raw(
                            std::ptr::NonNull::new_unchecked(sdr as *mut CGImage),
                        )))
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Some(cb) = cb_inner.lock().expect("cb lock").take() {
                    cb(img.or_else(|| capture_with_cgs(wid_fallback)));
                }
            });
            let _: () = msg_send![
                mgr_cls,
                captureScreenshotWithFilter: filter,
                configuration: config,
                completionHandler: &*block
            ];
            let _: () = msg_send![filter, release];
            let _: () = msg_send![config, release];
            std::mem::forget(block);
        }
    });
}

fn capture_with_sck_image<F>(sc_win: SendScWinPtr, spec: CaptureSpec, on_image: F)
where
    F: FnOnce(Option<CapturedImage>) + Send + 'static,
{
    let Some(mgr_cls) = sc_screenshot_manager_class() else {
        on_image(capture_with_cgs(spec.wid));
        return;
    };
    let Some(filter_cls) = AnyClass::get(c"SCContentFilter") else {
        on_image(capture_with_cgs(spec.wid));
        return;
    };
    let Some(cfg_cls) = AnyClass::get(c"SCStreamConfiguration") else {
        on_image(capture_with_cgs(spec.wid));
        return;
    };

    let (pw, ph) = compute_pixel_size(spec.size, spec.scale_factor, spec.full_res);
    let wid_fallback = spec.wid;
    let cb_slot = std::sync::Arc::new(std::sync::Mutex::new(Some(on_image)));
    ActiveWindowCaptures::shared().run(move |gate| {
        if ActiveWindowCaptures::shared().is_terminating() || is_screen_locked() {
            unsafe {
                let _ = Retained::from_raw(sc_win.0 as *mut AnyObject);
            }
            gate.finish();
            return;
        }
        unsafe {
            let retained_win = Retained::from_raw(sc_win.0 as *mut AnyObject).expect("sc win");
            let filter_alloc: *mut AnyObject = msg_send![filter_cls, alloc];
            let filter: *mut AnyObject =
                msg_send![filter_alloc, initWithDesktopIndependentWindow: &*retained_win];
            let config: *mut AnyObject = msg_send![cfg_cls, new];
            let _: () = msg_send![config, setWidth: pw as usize];
            let _: () = msg_send![config, setHeight: ph as usize];
            let _: () = msg_send![config, setPixelFormat: u32::from_be_bytes(*b"BGRA")];
            let _: () = msg_send![config, setShowsCursor: Bool::NO];

            let cb_inner = std::sync::Arc::clone(&cb_slot);
            let block = RcBlock::new(move |cg_img: *mut c_void, err: *mut NSError| {
                gate.finish();
                let img = if err.is_null() && !cg_img.is_null() {
                    CFRetain(cg_img);
                    Some(CapturedImage(CFRetained::from_raw(
                        std::ptr::NonNull::new_unchecked(cg_img as *mut CGImage),
                    )))
                } else {
                    None
                };
                if let Some(cb) = cb_inner.lock().expect("cb lock").take() {
                    cb(img.or_else(|| capture_with_cgs(wid_fallback)));
                }
            });
            let _: () = msg_send![
                mgr_cls,
                captureImageWithFilter: filter,
                configuration: config,
                completionHandler: &*block
            ];
            let _: () = msg_send![filter, release];
            let _: () = msg_send![config, release];
            std::mem::forget(block);
        }
    });
}

fn compute_pixel_size(size: Size, scale_factor: f64, full_res: bool) -> (u32, u32) {
    let scale = if full_res {
        scale_factor.max(1.0)
    } else {
        (scale_factor.max(1.0) * 0.5).max(1.0)
    };
    let w = (size.width * scale).round().clamp(16.0, 7680.0) as u32;
    let h = (size.height * scale).round().clamp(16.0, 4320.0) as u32;
    (w, h)
}
