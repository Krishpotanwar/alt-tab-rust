//! Carbon EventHotKey / CGEventTap FFI bindings and Cocoa<->Carbon modifier conversion.

use std::ffi::c_void;

use alttab_core::types::carbon_mods;
use objc2_core_foundation::{CFMachPort, CFRetained, CFRunLoop, kCFRunLoopCommonModes};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventMask, CGEventTapLocation, CGEventTapOptions,
    CGEventTapPlacement, CGEventTapProxy, CGEventType,
};

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct EventHotKeyId {
    pub signature: u32,
    pub id: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct EventTypeSpec {
    pub event_class: u32,
    pub event_kind: u32,
}

pub type EventHotKeyRef = *mut c_void;
pub type EventHandlerRef = *mut c_void;
pub type EventHandlerCallRef = *mut c_void;
pub type EventRef = *mut c_void;
pub type EventTargetRef = *mut c_void;
pub type EventHandlerUPP = unsafe extern "C" fn(
    in_handler_call_ref: EventHandlerCallRef,
    in_event: EventRef,
    in_user_data: *mut c_void,
) -> i32;

pub const K_EVENT_CLASS_KEYBOARD: u32 = u32::from_be_bytes(*b"keyb");
pub const K_EVENT_HOT_KEY_PRESSED: u32 = 5;
pub const K_EVENT_HOT_KEY_RELEASED: u32 = 6;
pub const K_EVENT_PARAM_DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");
pub const TYPE_EVENT_HOT_KEY_ID: u32 = u32::from_be_bytes(*b"hkid");

pub const ALT_TAB_SIGNATURE: u32 = u32::from_be_bytes(*b"altt");

unsafe extern "C" {
    pub fn GetEventDispatcherTarget() -> EventTargetRef;
    pub fn RegisterEventHotKey(
        in_hot_key_code: u32,
        in_hot_key_modifiers: u32,
        in_hot_key_id: EventHotKeyId,
        in_target: EventTargetRef,
        in_options: u32,
        out_ref: *mut EventHotKeyRef,
    ) -> i32;
    pub fn UnregisterEventHotKey(in_hot_key: EventHotKeyRef) -> i32;
    pub fn InstallEventHandler(
        in_target: EventTargetRef,
        in_handler: EventHandlerUPP,
        in_num_types: usize,
        in_list: *const EventTypeSpec,
        in_user_data: *mut c_void,
        out_ref: *mut EventHandlerRef,
    ) -> i32;
    pub fn RemoveEventHandler(in_handler_ref: EventHandlerRef) -> i32;
    pub fn GetEventParameter(
        in_event: EventRef,
        in_name: u32,
        in_desired_type: u32,
        out_actual_type: *mut u32,
        in_buffer_size: usize,
        out_actual_size: *mut usize,
        out_data: *mut c_void,
    ) -> i32;

    pub fn CGEventTapEnable(tap: &CFMachPort, enable: bool);
    pub fn CGEventTapIsEnabled(tap: &CFMachPort) -> bool;
}

/// Convert `CGEventFlags` / `NSEventModifierFlags` bitmask (upper device-independent bits) to Carbon modifier bitmask.
pub fn cg_flags_to_carbon(flags: u64) -> u32 {
    let mut mods = 0u32;
    if (flags & CGEventFlags::MaskCommand.0) != 0 {
        mods |= carbon_mods::CMD_KEY;
    }
    if (flags & CGEventFlags::MaskShift.0) != 0 {
        mods |= carbon_mods::SHIFT_KEY;
    }
    if (flags & CGEventFlags::MaskAlternate.0) != 0 {
        mods |= carbon_mods::OPTION_KEY;
    }
    if (flags & CGEventFlags::MaskControl.0) != 0 {
        mods |= carbon_mods::CONTROL_KEY;
    }
    if (flags & CGEventFlags::MaskAlphaShift.0) != 0 {
        mods |= carbon_mods::ALPHA_LOCK;
    }
    mods
}

pub fn carbon_to_cocoa_flags(mods: u32) -> u64 {
    let mut flags = 0u64;
    if (mods & carbon_mods::CMD_KEY) != 0 {
        flags |= CGEventFlags::MaskCommand.0;
    }
    if (mods & carbon_mods::SHIFT_KEY) != 0 {
        flags |= CGEventFlags::MaskShift.0;
    }
    if (mods & carbon_mods::OPTION_KEY) != 0 {
        flags |= CGEventFlags::MaskAlternate.0;
    }
    if (mods & carbon_mods::CONTROL_KEY) != 0 {
        flags |= CGEventFlags::MaskControl.0;
    }
    flags
}

pub type TapCallback = unsafe extern "C-unwind" fn(
    proxy: CGEventTapProxy,
    event_type: CGEventType,
    event: std::ptr::NonNull<CGEvent>,
    user_info: *mut c_void,
) -> *mut CGEvent;

pub fn create_event_tap(
    tap: CGEventTapLocation,
    place: CGEventTapPlacement,
    options: CGEventTapOptions,
    mask: CGEventMask,
    callback: TapCallback,
    run_loop: &CFRunLoop,
) -> Option<CFRetained<CFMachPort>> {
    let port = unsafe {
        CGEvent::tap_create(
            tap,
            place,
            options,
            mask,
            Some(callback),
            std::ptr::null_mut(),
        )
    }?;
    let source = CFMachPort::new_run_loop_source(None, Some(&port), 0)?;
    unsafe {
        if let Some(common_modes) = kCFRunLoopCommonModes {
            CFRunLoop::add_source(run_loop, Some(&source), Some(common_modes));
        }
    }
    Some(port)
}

pub fn re_enable_tap_if_needed(port: &CFMachPort, wanted: bool) -> bool {
    let currently_enabled = CGEvent::tap_is_enabled(port);
    if wanted && !currently_enabled {
        CGEvent::tap_enable(port, true);
        true
    } else {
        false
    }
}

pub fn tap_enable(port: &CFMachPort, enable: bool) {
    CGEvent::tap_enable(port, enable);
}

pub fn event_keycode(event: &CGEvent) -> u32 {
    CGEvent::integer_value_field(Some(event), CGEventField::KeyboardEventKeycode) as u32
}

pub fn event_is_autorepeat(event: &CGEvent) -> bool {
    CGEvent::integer_value_field(Some(event), CGEventField::KeyboardEventAutorepeat) != 0
}
