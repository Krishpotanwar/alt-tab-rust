//! Screen geometry, UUID mapping, physical display width (mm), and Cocoa/CG coordinate conversions.

use alttab_core::appearance::ScreenMetrics;
use alttab_core::preferences::ShowOnScreenPreference;
use alttab_core::types::{Point, Rect, Size};
use objc2::MainThreadMarker;
use objc2_app_kit::NSScreen;
use objc2_core_foundation::{CFString, CFUUID};
use objc2_core_graphics::{CGDisplayBounds, CGDisplayScreenSize, CGMainDisplayID};
use objc2_foundation::{NSNumber, NSProcessInfo, NSString};

use crate::ffi::hiservices::CFRelease;
use crate::ffi::skylight::{cgs_connection, CGSCopyActiveMenuBarDisplayIdentifier};

unsafe extern "C" {
    fn CGDisplayCreateUUIDFromDisplayID(display: u32) -> *const CFUUID;
    fn CFUUIDCreateString(alloc: *const std::ffi::c_void, uuid: *const CFUUID) -> *const CFString;
}

#[derive(Debug, Clone)]
pub struct ScreenInfo {
    pub display_id: u32,
    pub uuid: String,
    pub frame: Rect,
    pub visible_frame: Rect,
    pub scale_factor: f64,
    pub physical_width_mm: Option<f64>,
    pub is_horizontal: bool,
}

impl ScreenInfo {
    pub fn metrics(&self) -> ScreenMetrics {
        ScreenMetrics {
            frame_width: self.frame.size.width,
            frame_height: self.frame.size.height,
            physical_width_mm: self.physical_width_mm,
            is_horizontal: self.is_horizontal,
        }
    }
}

pub fn all_screens(mtm: MainThreadMarker) -> Vec<ScreenInfo> {
    let screens = NSScreen::screens(mtm);
    let mut out = Vec::with_capacity(screens.count());
    for i in 0..screens.count() {
        let screen = screens.objectAtIndex(i);
        if let Some(info) = screen_info_from_ns(&screen) {
            out.push(info);
        }
    }
    out
}

pub fn screen_info_from_ns(screen: &NSScreen) -> Option<ScreenInfo> {
    let desc = screen.deviceDescription();
    let num_key = NSString::from_str("NSScreenNumber");
    let obj = desc.objectForKey(&num_key)?;
    let num = obj.downcast_ref::<NSNumber>()?;
    let display_id = num.unsignedIntValue();
    let uuid = display_uuid_string(display_id).unwrap_or_else(|| format!("display-{display_id}"));
    let ns_frame = screen.frame();
    let ns_vis = screen.visibleFrame();
    let phys = CGDisplayScreenSize(display_id);
    let physical_width_mm = if phys.width > 10.0 {
        Some(phys.width)
    } else {
        None
    };
    let scale_factor = screen.backingScaleFactor();
    Some(ScreenInfo {
        display_id,
        uuid,
        frame: Rect::new(
            ns_frame.origin.x,
            ns_frame.origin.y,
            ns_frame.size.width,
            ns_frame.size.height,
        ),
        visible_frame: Rect::new(
            ns_vis.origin.x,
            ns_vis.origin.y,
            ns_vis.size.width,
            ns_vis.size.height,
        ),
        scale_factor,
        physical_width_mm,
        is_horizontal: ns_frame.size.width >= ns_frame.size.height,
    })
}

pub fn display_uuid_string(display_id: u32) -> Option<String> {
    unsafe {
        let uuid = CGDisplayCreateUUIDFromDisplayID(display_id);
        if uuid.is_null() {
            return None;
        }
        let s = CFUUIDCreateString(std::ptr::null(), uuid);
        CFRelease(uuid.cast());
        if s.is_null() {
            return None;
        }
        let out = (&*s).to_string();
        CFRelease(s.cast());
        Some(out)
    }
}

pub fn active_menubar_display_uuid() -> Option<String> {
    let cf_str = unsafe { CGSCopyActiveMenuBarDisplayIdentifier(cgs_connection()) };
    if cf_str.is_null() {
        return None;
    }
    let s = unsafe { &*cf_str }.to_string();
    unsafe { CFRelease(cf_str.cast()) };
    Some(s)
}

pub fn preferred_screen(
    mtm: MainThreadMarker,
    pref: ShowOnScreenPreference,
    mouse_location_cocoa: Option<Point>,
) -> Option<ScreenInfo> {
    let screens = all_screens(mtm);
    if screens.is_empty() {
        return None;
    }
    match pref {
        ShowOnScreenPreference::Active => {
            if let Some(active_uuid) = active_menubar_display_uuid()
                && let Some(found) = screens.iter().find(|s| s.uuid == active_uuid)
            {
                return Some(found.clone());
            }
            screens.into_iter().next()
        }
        ShowOnScreenPreference::IncludingMouse => {
            if let Some(pt) = mouse_location_cocoa
                && let Some(found) = screens.iter().find(|s| point_in_rect(pt, s.frame))
            {
                return Some(found.clone());
            }
            screens.into_iter().next()
        }
        ShowOnScreenPreference::IncludingMenubar => {
            let main_id = CGMainDisplayID();
            screens
                .iter()
                .find(|s| s.display_id == main_id)
                .cloned()
                .or_else(|| screens.into_iter().next())
        }
    }
}

pub fn point_in_rect(p: Point, r: Rect) -> bool {
    p.x >= r.origin.x
        && p.x <= r.origin.x + r.size.width
        && p.y >= r.origin.y
        && p.y <= r.origin.y + r.size.height
}

pub fn main_screen_height() -> f64 {
    CGDisplayBounds(CGMainDisplayID()).size.height
}

pub fn cg_rect_to_cocoa(cg_pos: Point, size: Size) -> Point {
    let h = main_screen_height();
    Point::new(cg_pos.x, h - cg_pos.y - size.height)
}

pub fn cg_point_to_cocoa(cg_pt: Point) -> Point {
    Point::new(cg_pt.x, main_screen_height() - cg_pt.y)
}

pub fn is_macos_26_or_newer() -> bool {
    NSProcessInfo::processInfo()
        .operatingSystemVersion()
        .majorVersion
        >= 26
}

pub fn is_macos_14_or_newer() -> bool {
    NSProcessInfo::processInfo()
        .operatingSystemVersion()
        .majorVersion
        >= 14
}
