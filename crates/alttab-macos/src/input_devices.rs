//! Global & local keyboard hotkeys, passive session & HID Esc taps, type-13 WindowAttention tap,
//! indirect trackpad gesture trigger + navigation swipes, scrollwheel tap, cursor & hover taps, and screen lock events.

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use alttab_core::attention::DirectedAttentionKind;
use alttab_core::input::{
    Chord, GestureFrame, GestureTouch, GestureTriggerKernel, GestureTriggerOutcome,
    HoverMovement, ModifierReleaseLog, NativeHotkeyResolver, NavigationSwipeDetector,
    ShortcutSnapshot,
};
use alttab_core::preferences::{NUM_SHORTCUT_SLOTS, PreferencesState};
use alttab_core::types::{carbon_mods, key_codes, Direction, Pid, Point, WindowId};
use block2::RcBlock;
use objc2::msg_send;
use objc2::runtime::AnyObject;
use objc2_app_kit::{NSEvent, NSEventType, NSWorkspace};
use objc2_core_foundation::{CFMachPort, CFRetained, CFRunLoop};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventMask, CGEventTapLocation, CGEventTapOptions,
    CGEventTapPlacement, CGEventTapProxy, CGEventType,
};
use objc2_foundation::{
    NSDistributedNotificationCenter, NSNotification, NSNotificationCenter, NSString,
};

use crate::capture::set_screen_locked;
use crate::ffi::carbon::{
    cg_flags_to_carbon, create_event_tap, event_is_autorepeat, event_keycode,
    re_enable_tap_if_needed, tap_enable, ALT_TAB_SIGNATURE, EventHandlerCallRef, EventHandlerRef,
    EventHotKeyRef, EventRef, EventTypeSpec, GetEventDispatcherTarget, GetEventParameter,
    InstallEventHandler, RegisterEventHotKey, UnregisterEventHotKey, K_EVENT_CLASS_KEYBOARD,
    K_EVENT_HOT_KEY_PRESSED, K_EVENT_HOT_KEY_RELEASED, K_EVENT_PARAM_DIRECT_OBJECT,
    TYPE_EVENT_HOT_KEY_ID,
};
use crate::ffi::skylight::set_native_command_tab_enabled;
use crate::preferences_store::PreferencesStore;
use crate::schedulers::{dispatch_main_async, uptime_ns, BackgroundWork};
use crate::screens::cg_point_to_cocoa;
use crate::window_discovery::WindowTracker;

#[derive(Debug, Clone)]
pub enum InputAction {
    SummonOrCycle {
        shortcut_index: usize,
        backwards: bool,
        hold_already_released: bool,
    },
    HoldModifiersChanged {
        modifiers_carbon: u32,
        sequence: u64,
        timestamp_ns: u64,
    },
    KeyDownInSession {
        key_code: u32,
        modifiers_carbon: u32,
        is_repeat: bool,
        timestamp_ns: u64,
    },
    GestureTriggered {
        shortcut_index: usize,
    },
    GestureNavigate {
        direction: Direction,
    },
    GestureReleased,
    HoverMoved {
        screen_point_cocoa: Point,
    },
    MouseDownInsideUi {
        screen_point_cocoa: Point,
    },
    MouseUpInsideUi {
        screen_point_cocoa: Point,
    },
    RightClickAt {
        screen_point_cocoa: Point,
    },
    MiddleClickAt {
        screen_point_cocoa: Point,
    },
}

pub type InputActionSink = Box<dyn Fn(InputAction) + Send + Sync>;

pub struct InputDevices {
    action_sink: Mutex<Option<InputActionSink>>,
    release_log: Mutex<ModifierReleaseLog>,
    session_active: AtomicBool,
    any_shortcut_uses_escape: AtomicBool,
    global_shortcuts_disabled: AtomicBool,

    hotkey_refs: Mutex<HashMap<u32, usize>>,
    hotkey_slot_map: Mutex<HashMap<u32, usize>>,
    handlers: Mutex<(Option<usize>, Option<usize>)>,

    keyboard_tap: Mutex<Option<CFRetained<CFMachPort>>>,
    escape_tap: Mutex<Option<CFRetained<CFMachPort>>>,
    attention_tap: Mutex<Option<CFRetained<CFMachPort>>>,
    trackpad_detect_tap: Mutex<Option<CFRetained<CFMachPort>>>,
    trackpad_absorb_tap: Mutex<Option<CFRetained<CFMachPort>>>,
    scroll_tap: Mutex<Option<CFRetained<CFMachPort>>>,
    mouse_click_tap: Mutex<Option<CFRetained<CFMachPort>>>,
    mouse_move_tap: Mutex<Option<CFRetained<CFMachPort>>>,

    trigger_kernel: Mutex<GestureTriggerKernel>,
    nav_swipe: Mutex<NavigationSwipeDetector>,
    hover: Mutex<HoverMovement>,
    absorb_gestures: AtomicBool,
    trackpad_wanted: AtomicBool,
    scroll_wanted: AtomicBool,
    mouse_wanted: AtomicBool,
    saw_left_mouse_down: AtomicBool,
}

unsafe impl Send for InputDevices {}
unsafe impl Sync for InputDevices {}

impl InputDevices {
    pub fn shared() -> &'static Self {
        static INST: OnceLock<InputDevices> = OnceLock::new();
        INST.get_or_init(|| Self {
            action_sink: Mutex::new(None),
            release_log: Mutex::new(ModifierReleaseLog::new()),
            session_active: AtomicBool::new(false),
            any_shortcut_uses_escape: AtomicBool::new(false),
            global_shortcuts_disabled: AtomicBool::new(false),
            hotkey_refs: Mutex::new(HashMap::new()),
            hotkey_slot_map: Mutex::new(HashMap::new()),
            handlers: Mutex::new((None, None)),
            keyboard_tap: Mutex::new(None),
            escape_tap: Mutex::new(None),
            attention_tap: Mutex::new(None),
            trackpad_detect_tap: Mutex::new(None),
            trackpad_absorb_tap: Mutex::new(None),
            scroll_tap: Mutex::new(None),
            mouse_click_tap: Mutex::new(None),
            mouse_move_tap: Mutex::new(None),
            trigger_kernel: Mutex::new(GestureTriggerKernel::new()),
            nav_swipe: Mutex::new(NavigationSwipeDetector::default()),
            hover: Mutex::new(HoverMovement::default()),
            absorb_gestures: AtomicBool::new(false),
            trackpad_wanted: AtomicBool::new(false),
            scroll_wanted: AtomicBool::new(false),
            mouse_wanted: AtomicBool::new(false),
            saw_left_mouse_down: AtomicBool::new(false),
        })
    }

    pub fn start(&self, sink: impl Fn(InputAction) + Send + Sync + 'static) {
        *self.action_sink.lock().expect("sink lock") = Some(Box::new(sink));
        self.install_carbon_hotkey_handlers();
        self.install_cg_taps();
        self.install_workspace_and_lock_observers();
        self.reload_shortcuts(&PreferencesStore::shared().snapshot());
    }

    pub fn reload_shortcuts(&self, prefs: &PreferencesState) {
        for (_, ref_ptr) in self.hotkey_refs.lock().expect("hk lock").drain() {
            unsafe {
                UnregisterEventHotKey(ref_ptr as EventHotKeyRef);
            }
        }
        let mut slot_map = self.hotkey_slot_map.lock().expect("slot map");
        slot_map.clear();

        let mut snapshots = Vec::new();
        let mut hold_mods = Vec::new();
        let mut switching_chords = HashSet::new();
        let mut uses_escape = false;

        let target = unsafe { GetEventDispatcherTarget() };
        for (idx, slot) in prefs.slots.iter().enumerate() {
            if let Some(hold) = &slot.hold_shortcut
                && hold.modifiers != 0
            {
                hold_mods.push(hold.modifiers);
            }
            if idx < NUM_SHORTCUT_SLOTS - 1
                && let Some(next) = &slot.next_window_shortcut
                && let Some(kc) = next.key_code
            {
                if kc == key_codes::ESCAPE {
                    uses_escape = true;
                }
                let effective_mods = next.modifiers
                    | slot.hold_shortcut.as_ref().map_or(0, |h| h.modifiers);
                snapshots.push(ShortcutSnapshot {
                    modifiers: effective_mods,
                    key_code: kc,
                });
                switching_chords.insert(Chord::new(kc, effective_mods));
                if !self.global_shortcuts_disabled.load(Ordering::Acquire) {
                    let hotkey_id_num = (idx as u32) + 1;
                    let hk_id = crate::ffi::carbon::EventHotKeyId {
                        signature: ALT_TAB_SIGNATURE,
                        id: hotkey_id_num,
                    };
                    let mut hk_ref: EventHotKeyRef = std::ptr::null_mut();
                    let status = unsafe {
                        RegisterEventHotKey(kc, effective_mods, hk_id, target, 0, &mut hk_ref)
                    };
                    if status == 0 && !hk_ref.is_null() {
                        self.hotkey_refs
                            .lock()
                            .expect("hk lock")
                            .insert(hotkey_id_num, hk_ref as usize);
                        slot_map.insert(hotkey_id_num, idx);
                    }
                }
            }
        }
        for b in [
            prefs.cancel_shortcut.as_ref(),
            prefs.close_window_shortcut.as_ref(),
        ]
        .into_iter()
        .flatten()
        {
            if b.key_code == Some(key_codes::ESCAPE) {
                uses_escape = true;
            }
        }
        self.any_shortcut_uses_escape
            .store(uses_escape, Ordering::Release);
        self.release_log
            .lock()
            .expect("rel log")
            .set_switching_chords(switching_chords);

        let res = NativeHotkeyResolver::resolve(&snapshots, &hold_mods);
        let enable_vec: Vec<_> = res.enable.into_iter().collect();
        let disable_vec: Vec<_> = res.disable.into_iter().collect();
        set_native_command_tab_enabled(true, &enable_vec);
        set_native_command_tab_enabled(false, &disable_vec);

        let trackpad_enabled = prefs.next_window_gesture
            != alttab_core::preferences::GesturePreference::Disabled;
        self.set_trackpad_enabled(trackpad_enabled);
    }

    pub fn toggle_global_shortcuts(&self, disable: bool) {
        if self.global_shortcuts_disabled.swap(disable, Ordering::AcqRel) != disable {
            self.reload_shortcuts(&PreferencesStore::shared().snapshot());
            self.release_log.lock().expect("rel log").reset();
        }
    }

    pub fn set_session_active(&self, active: bool) {
        self.session_active.store(active, Ordering::Release);
        if active {
            self.saw_left_mouse_down.store(false, Ordering::Release);
            self.hover.lock().expect("hover lock").reset(Some(uptime_ns()));
            self.set_mouse_enabled(true);
            self.set_scroll_enabled(true);
            self.update_escape_absorption_tap();
            self.update_trackpad_absorb_tap(true);
        } else {
            self.set_mouse_enabled(false);
            self.set_scroll_enabled(false);
            self.update_escape_absorption_tap();
            self.hover.lock().expect("hover lock").reset(None);
            self.trigger_kernel.lock().expect("trig lock").reset();
            self.nav_swipe.lock().expect("nav lock").reset();
            self.update_trackpad_absorb_tap(false);
        }
    }

    pub fn reset_hover_deadzone(&self) {
        if self.session_active.load(Ordering::Acquire) {
            self.hover.lock().expect("hover lock").reset(Some(uptime_ns()));
        }
    }

    pub fn reenable_taps_if_needed(&self) {
        if let Some(p) = self.keyboard_tap.lock().expect("k tap").as_ref() {
            re_enable_tap_if_needed(p, true);
        }
        self.update_escape_absorption_tap();
        if let Some(p) = self.attention_tap.lock().expect("a tap").as_ref() {
            re_enable_tap_if_needed(p, true);
        }
        let tp = self.trackpad_wanted.load(Ordering::Acquire);
        if let Some(p) = self.trackpad_detect_tap.lock().expect("td tap").as_ref() {
            re_enable_tap_if_needed(p, tp);
        }
        let sc = self.scroll_wanted.load(Ordering::Acquire);
        if let Some(p) = self.scroll_tap.lock().expect("sc tap").as_ref() {
            re_enable_tap_if_needed(p, sc);
        }
        let ms = self.mouse_wanted.load(Ordering::Acquire);
        if let Some(p) = self.mouse_click_tap.lock().expect("mc tap").as_ref() {
            re_enable_tap_if_needed(p, ms);
        }
        if let Some(p) = self.mouse_move_tap.lock().expect("mm tap").as_ref() {
            re_enable_tap_if_needed(p, ms);
        }
    }

    pub fn restore_native_hotkeys_for_shutdown(&self) {
        set_native_command_tab_enabled(true, &alttab_core::types::SymbolicHotKey::ALL);
    }

    fn emit(&self, action: InputAction) {
        if let Some(sink) = self.action_sink.lock().expect("sink lock").as_ref() {
            sink(action);
        }
    }

    fn set_trackpad_enabled(&self, enabled: bool) {
        self.trackpad_wanted.store(enabled, Ordering::Release);
        if let Some(p) = self.trackpad_detect_tap.lock().expect("td tap").as_ref() {
            tap_enable(p, enabled);
        }
        if !enabled {
            self.update_trackpad_absorb_tap(false);
        }
    }

    fn update_trackpad_absorb_tap(&self, enabled: bool) {
        self.absorb_gestures.store(enabled, Ordering::Release);
        if let Some(p) = self.trackpad_absorb_tap.lock().expect("ta tap").as_ref() {
            tap_enable(p, enabled);
        }
    }

    fn set_scroll_enabled(&self, enabled: bool) {
        self.scroll_wanted.store(enabled, Ordering::Release);
        if let Some(p) = self.scroll_tap.lock().expect("sc tap").as_ref() {
            tap_enable(p, enabled);
        }
    }

    fn set_mouse_enabled(&self, enabled: bool) {
        self.mouse_wanted.store(enabled, Ordering::Release);
        if let Some(p) = self.mouse_click_tap.lock().expect("mc tap").as_ref() {
            tap_enable(p, enabled);
        }
        if let Some(p) = self.mouse_move_tap.lock().expect("mm tap").as_ref() {
            tap_enable(p, enabled);
        }
    }

    fn update_escape_absorption_tap(&self) {
        let should_enable = self.any_shortcut_uses_escape.load(Ordering::Acquire)
            && self.session_active.load(Ordering::Acquire);
        if let Some(p) = self.escape_tap.lock().expect("esc tap").as_ref() {
            tap_enable(p, should_enable);
        }
    }

    fn install_carbon_hotkey_handlers(&self) {
        let target = unsafe { GetEventDispatcherTarget() };
        let pressed_spec = EventTypeSpec {
            event_class: K_EVENT_CLASS_KEYBOARD,
            event_kind: K_EVENT_HOT_KEY_PRESSED,
        };
        let released_spec = EventTypeSpec {
            event_class: K_EVENT_CLASS_KEYBOARD,
            event_kind: K_EVENT_HOT_KEY_RELEASED,
        };
        let mut p_ref: EventHandlerRef = std::ptr::null_mut();
        let mut r_ref: EventHandlerRef = std::ptr::null_mut();
        unsafe {
            InstallEventHandler(
                target,
                carbon_hotkey_pressed_cb,
                1,
                &pressed_spec,
                std::ptr::null_mut(),
                &mut p_ref,
            );
            InstallEventHandler(
                target,
                carbon_hotkey_released_cb,
                1,
                &released_spec,
                std::ptr::null_mut(),
                &mut r_ref,
            );
        }
        *self.handlers.lock().expect("handlers lock") = (
            (!p_ref.is_null()).then_some(p_ref as usize),
            (!r_ref.is_null()).then_some(r_ref as usize),
        );
    }

    fn install_cg_taps(&self) {
        let input_rl = BackgroundWork::shared().input_thread.run_loop();
        let main_rl = CFRunLoop::main().expect("main runloop");

        let kbd_mask: CGEventMask =
            (1u64 << CGEventType::FlagsChanged.0) | (1u64 << CGEventType::KeyDown.0);
        *self.keyboard_tap.lock().expect("k tap") = create_event_tap(
            CGEventTapLocation::SessionEventTap,
            CGEventTapPlacement::HeadInsertEventTap,
            CGEventTapOptions::ListenOnly,
            kbd_mask,
            keyboard_passive_cb,
            input_rl,
        );

        let esc_mask: CGEventMask = 1u64 << CGEventType::KeyDown.0;
        let esc_tap = create_event_tap(
            CGEventTapLocation::HIDEventTap,
            CGEventTapPlacement::HeadInsertEventTap,
            CGEventTapOptions::Default,
            esc_mask,
            escape_active_cb,
            input_rl,
        );
        if let Some(ref p) = esc_tap {
            tap_enable(p, false);
        }
        *self.escape_tap.lock().expect("esc tap") = esc_tap;

        let attn_mask: CGEventMask = 1u64 << 13;
        *self.attention_tap.lock().expect("attn tap") = create_event_tap(
            CGEventTapLocation::AnnotatedSessionEventTap,
            CGEventTapPlacement::HeadInsertEventTap,
            CGEventTapOptions::ListenOnly,
            attn_mask,
            attention_tap_cb,
            input_rl,
        );

        let gesture_mask: CGEventMask = 1u64 << (NSEventType::Gesture.0 as u64);
        let tp_abs = create_event_tap(
            CGEventTapLocation::HIDEventTap,
            CGEventTapPlacement::HeadInsertEventTap,
            CGEventTapOptions::Default,
            gesture_mask,
            trackpad_absorb_cb,
            input_rl,
        );
        if let Some(ref p) = tp_abs {
            tap_enable(p, false);
        }
        *self.trackpad_absorb_tap.lock().expect("ta tap") = tp_abs;
        *self.trackpad_detect_tap.lock().expect("td tap") = create_event_tap(
            CGEventTapLocation::HIDEventTap,
            CGEventTapPlacement::HeadInsertEventTap,
            CGEventTapOptions::ListenOnly,
            gesture_mask,
            trackpad_detect_cb,
            input_rl,
        );

        let scroll_mask: CGEventMask = 1u64 << CGEventType::ScrollWheel.0;
        let sc = create_event_tap(
            CGEventTapLocation::HIDEventTap,
            CGEventTapPlacement::HeadInsertEventTap,
            CGEventTapOptions::Default,
            scroll_mask,
            scrollwheel_cb,
            input_rl,
        );
        if let Some(ref p) = sc {
            tap_enable(p, false);
        }
        *self.scroll_tap.lock().expect("sc tap") = sc;

        let click_mask: CGEventMask = (1u64 << CGEventType::LeftMouseDown.0)
            | (1u64 << CGEventType::LeftMouseUp.0)
            | (1u64 << CGEventType::RightMouseDown.0)
            | (1u64 << CGEventType::RightMouseUp.0)
            | (1u64 << CGEventType::OtherMouseDown.0)
            | (1u64 << CGEventType::OtherMouseUp.0);
        let mc = create_event_tap(
            CGEventTapLocation::SessionEventTap,
            CGEventTapPlacement::HeadInsertEventTap,
            CGEventTapOptions::Default,
            click_mask,
            cursor_click_cb,
            &main_rl,
        );
        if let Some(ref p) = mc {
            tap_enable(p, false);
        }
        *self.mouse_click_tap.lock().expect("mc tap") = mc;

        let move_mask: CGEventMask = 1u64 << CGEventType::MouseMoved.0;
        let mm = create_event_tap(
            CGEventTapLocation::SessionEventTap,
            CGEventTapPlacement::HeadInsertEventTap,
            CGEventTapOptions::ListenOnly,
            move_mask,
            cursor_move_cb,
            input_rl,
        );
        if let Some(ref p) = mm {
            tap_enable(p, false);
        }
        *self.mouse_move_tap.lock().expect("mm tap") = mm;
    }

    fn install_workspace_and_lock_observers(&self) {
        let ws_center = NSWorkspace::sharedWorkspace().notificationCenter();

        let b_act = RcBlock::new(|note: std::ptr::NonNull<NSNotification>| {
            if let Some(pid) = running_app_pid_from_note(unsafe { note.as_ref() }) {
                dispatch_main_async(move || WindowTracker::shared().handle_app_activated(pid));
            }
        });
        register_ws_observer(&ws_center, "NSWorkspaceDidActivateApplicationNotification", &b_act);
        std::mem::forget(b_act);

        let b_hide = RcBlock::new(|note: std::ptr::NonNull<NSNotification>| {
            if let Some(pid) = running_app_pid_from_note(unsafe { note.as_ref() }) {
                dispatch_main_async(move || WindowTracker::shared().handle_app_hidden(pid, true));
            }
        });
        register_ws_observer(&ws_center, "NSWorkspaceDidHideApplicationNotification", &b_hide);
        std::mem::forget(b_hide);

        let b_unhide = RcBlock::new(|note: std::ptr::NonNull<NSNotification>| {
            if let Some(pid) = running_app_pid_from_note(unsafe { note.as_ref() }) {
                dispatch_main_async(move || WindowTracker::shared().handle_app_hidden(pid, false));
            }
        });
        register_ws_observer(&ws_center, "NSWorkspaceDidUnhideApplicationNotification", &b_unhide);
        std::mem::forget(b_unhide);

        let b_term = RcBlock::new(|note: std::ptr::NonNull<NSNotification>| {
            if let Some(pid) = running_app_pid_from_note(unsafe { note.as_ref() }) {
                dispatch_main_async(move || WindowTracker::shared().handle_app_terminated(pid));
            }
        });
        register_ws_observer(&ws_center, "NSWorkspaceDidTerminateApplicationNotification", &b_term);
        std::mem::forget(b_term);

        let b_space = RcBlock::new(|_note: std::ptr::NonNull<NSNotification>| {
            let tracker = WindowTracker::shared();
            tracker.mark_space_transition(0.8);
            tracker.refresh_spaces_and_inventory();
        });
        register_ws_observer(&ws_center, "NSWorkspaceActiveSpaceDidChangeNotification", &b_space);
        std::mem::forget(b_space);

        let dist = NSDistributedNotificationCenter::defaultCenter();
        let b_lock = RcBlock::new(|_note: std::ptr::NonNull<NSNotification>| {
            set_screen_locked(true);
        });
        unsafe {
            let _: *mut AnyObject = msg_send![
                &*dist,
                addObserverForName: &*NSString::from_str("com.apple.screenIsLocked"),
                object: std::ptr::null::<AnyObject>(),
                queue: std::ptr::null::<AnyObject>(),
                usingBlock: &*b_lock
            ];
        }
        std::mem::forget(b_lock);

        let b_unlock = RcBlock::new(|_note: std::ptr::NonNull<NSNotification>| {
            set_screen_locked(false);
        });
        unsafe {
            let _: *mut AnyObject = msg_send![
                &*dist,
                addObserverForName: &*NSString::from_str("com.apple.screenIsUnlocked"),
                object: std::ptr::null::<AnyObject>(),
                queue: std::ptr::null::<AnyObject>(),
                usingBlock: &*b_unlock
            ];
        }
        std::mem::forget(b_unlock);
    }
}

fn register_ws_observer(
    center: &NSNotificationCenter,
    name: &str,
    block: &RcBlock<dyn Fn(std::ptr::NonNull<NSNotification>)>,
) {
    unsafe {
        let _: *mut AnyObject = msg_send![
            center,
            addObserverForName: &*NSString::from_str(name),
            object: std::ptr::null::<AnyObject>(),
            queue: std::ptr::null::<AnyObject>(),
            usingBlock: &**block
        ];
    }
}

fn running_app_pid_from_note(note: &NSNotification) -> Option<Pid> {
    let info = note.userInfo()?;
    let key = NSString::from_str("NSWorkspaceApplicationKey");
    let obj = info.objectForKey(&key)?;
    let pid: Pid = unsafe { msg_send![&*obj, processIdentifier] };
    (pid > 0).then_some(pid)
}

unsafe extern "C" fn carbon_hotkey_pressed_cb(
    _call_ref: EventHandlerCallRef,
    event: EventRef,
    _user_data: *mut c_void,
) -> i32 {
    let mut id = crate::ffi::carbon::EventHotKeyId::default();
    unsafe {
        GetEventParameter(
            event,
            K_EVENT_PARAM_DIRECT_OBJECT,
            TYPE_EVENT_HOT_KEY_ID,
            std::ptr::null_mut(),
            std::mem::size_of::<crate::ffi::carbon::EventHotKeyId>(),
            std::ptr::null_mut(),
            (&mut id as *mut crate::ffi::carbon::EventHotKeyId).cast(),
        );
    }
    let devices = InputDevices::shared();
    let shortcut_idx = devices
        .hotkey_slot_map
        .lock()
        .expect("slot map")
        .get(&id.id)
        .copied()
        .unwrap_or(0);
    let prefs = PreferencesStore::shared().snapshot();
    let hold_mods = prefs
        .slot(shortcut_idx)
        .hold_shortcut
        .as_ref()
        .map_or(0, |h| h.modifiers);
    let next = prefs.slot(shortcut_idx).next_window_shortcut.as_ref();
    let chord = Chord::new(
        next.and_then(|n| n.key_code).unwrap_or(key_codes::TAB),
        next.map_or(0, |n| n.modifiers) | hold_mods,
    );
    let hold_already_released = devices
        .release_log
        .lock()
        .expect("rel log")
        .claim_press(chord, hold_mods)
        .is_some_and(|p| p.hold_released);

    devices.emit(InputAction::SummonOrCycle {
        shortcut_index: shortcut_idx,
        backwards: false,
        hold_already_released,
    });
    0
}

unsafe extern "C" fn carbon_hotkey_released_cb(
    _call_ref: EventHandlerCallRef,
    _event: EventRef,
    _user_data: *mut c_void,
) -> i32 {
    0
}

unsafe extern "C-unwind" fn keyboard_passive_cb(
    _proxy: CGEventTapProxy,
    event_type: CGEventType,
    event_ptr: std::ptr::NonNull<CGEvent>,
    _info: *mut c_void,
) -> *mut CGEvent {
    let devices = InputDevices::shared();
    if event_type == CGEventType::TapDisabledByTimeout
        || event_type == CGEventType::TapDisabledByUserInput
    {
        devices.reenable_taps_if_needed();
        return event_ptr.as_ptr();
    }
    let event = unsafe { event_ptr.as_ref() };
    let flags = CGEvent::flags(Some(event)).0;
    let mods = cg_flags_to_carbon(flags);
    let ts = CGEvent::timestamp(Some(event));

    if event_type == CGEventType::FlagsChanged {
        let change = devices.release_log.lock().expect("rel log").record_flags(mods, ts);
        dispatch_main_async(move || {
            InputDevices::shared().emit(InputAction::HoldModifiersChanged {
                modifiers_carbon: mods,
                sequence: change.sequence,
                timestamp_ns: change.timestamp_ns,
            });
        });
    } else if event_type == CGEventType::KeyDown {
        let kc = event_keycode(event);
        let repeat = event_is_autorepeat(event);
        devices
            .release_log
            .lock()
            .expect("rel log")
            .record_key_down(kc, mods, repeat, ts);
        if devices.session_active.load(Ordering::Acquire) {
            dispatch_main_async(move || {
                InputDevices::shared().emit(InputAction::KeyDownInSession {
                    key_code: kc,
                    modifiers_carbon: mods,
                    is_repeat: repeat,
                    timestamp_ns: ts,
                });
            });
        }
    }
    event_ptr.as_ptr()
}

unsafe extern "C-unwind" fn escape_active_cb(
    _proxy: CGEventTapProxy,
    event_type: CGEventType,
    event_ptr: std::ptr::NonNull<CGEvent>,
    _info: *mut c_void,
) -> *mut CGEvent {
    let devices = InputDevices::shared();
    if event_type == CGEventType::TapDisabledByTimeout
        || event_type == CGEventType::TapDisabledByUserInput
    {
        devices.update_escape_absorption_tap();
        return event_ptr.as_ptr();
    }
    let event = unsafe { event_ptr.as_ref() };
    if event_type != CGEventType::KeyDown
        || event_keycode(event) != key_codes::ESCAPE
        || !devices.any_shortcut_uses_escape.load(Ordering::Acquire)
        || !devices.session_active.load(Ordering::Acquire)
    {
        return event_ptr.as_ptr();
    }
    let mods = cg_flags_to_carbon(CGEvent::flags(Some(event)).0);
    let repeat = event_is_autorepeat(event);
    let ts = CGEvent::timestamp(Some(event));
    if !repeat {
        devices
            .release_log
            .lock()
            .expect("rel log")
            .record_absorbed_command(key_codes::ESCAPE, mods, ts);
    }
    dispatch_main_async(move || {
        InputDevices::shared().emit(InputAction::KeyDownInSession {
            key_code: key_codes::ESCAPE,
            modifiers_carbon: mods,
            is_repeat: repeat,
            timestamp_ns: ts,
        });
    });
    std::ptr::null_mut()
}

unsafe extern "C-unwind" fn attention_tap_cb(
    _proxy: CGEventTapProxy,
    event_type: CGEventType,
    event_ptr: std::ptr::NonNull<CGEvent>,
    _info: *mut c_void,
) -> *mut CGEvent {
    let devices = InputDevices::shared();
    if event_type == CGEventType::TapDisabledByTimeout
        || event_type == CGEventType::TapDisabledByUserInput
    {
        devices.reenable_taps_if_needed();
        return event_ptr.as_ptr();
    }
    if event_type.0 != 13 {
        return event_ptr.as_ptr();
    }
    let event = unsafe { event_ptr.as_ref() };
    let length = CGEvent::integer_value_field(Some(event), CGEventField(50));
    if length != 248 {
        return event_ptr.as_ptr();
    }
    let subtype = CGEvent::integer_value_field(Some(event), CGEventField(83));
    let wid = CGEvent::integer_value_field(Some(event), CGEventField(51)) as WindowId;
    let pid = CGEvent::integer_value_field(Some(event), CGEventField(40)) as Pid;
    if wid == 0 || pid <= 0 || pid == unsafe { libc::getpid() } {
        return event_ptr.as_ptr();
    }
    let kind = match subtype {
        9 | 18 => DirectedAttentionKind::ClickActivation,
        19 => DirectedAttentionKind::CommandBacktick,
        _ => return event_ptr.as_ptr(),
    };
    dispatch_main_async(move || {
        WindowTracker::shared().handle_directed_attention(kind, pid, wid);
    });
    event_ptr.as_ptr()
}

unsafe extern "C-unwind" fn trackpad_absorb_cb(
    _proxy: CGEventTapProxy,
    event_type: CGEventType,
    event_ptr: std::ptr::NonNull<CGEvent>,
    _info: *mut c_void,
) -> *mut CGEvent {
    let devices = InputDevices::shared();
    if event_type == CGEventType::TapDisabledByTimeout
        || event_type == CGEventType::TapDisabledByUserInput
    {
        let en = devices.absorb_gestures.load(Ordering::Acquire);
        devices.update_trackpad_absorb_tap(en);
        return event_ptr.as_ptr();
    }
    if event_type.0 == (NSEventType::Gesture.0 as u32)
        && devices.absorb_gestures.load(Ordering::Acquire)
    {
        return std::ptr::null_mut();
    }
    event_ptr.as_ptr()
}

unsafe extern "C-unwind" fn trackpad_detect_cb(
    _proxy: CGEventTapProxy,
    event_type: CGEventType,
    event_ptr: std::ptr::NonNull<CGEvent>,
    _info: *mut c_void,
) -> *mut CGEvent {
    let devices = InputDevices::shared();
    if event_type == CGEventType::TapDisabledByTimeout
        || event_type == CGEventType::TapDisabledByUserInput
    {
        devices.reenable_taps_if_needed();
        return event_ptr.as_ptr();
    }
    if event_type.0 != (NSEventType::Gesture.0 as u32) {
        return event_ptr.as_ptr();
    }
    let Some(ns_event) = NSEvent::eventWithCGEvent(unsafe { event_ptr.as_ref() }) else {
        return event_ptr.as_ptr();
    };
    let prefs = PreferencesStore::shared().snapshot();
    let req_fingers = prefs.next_window_gesture.required_fingers();
    if req_fingers == 0 {
        return event_ptr.as_ptr();
    }
    let (touches_down_ids, active_touches, fingers_down) = extract_indirect_touches(&ns_event);
    let session_open = devices.session_active.load(Ordering::Acquire);
    devices.update_trackpad_absorb_tap(session_open || fingers_down >= req_fingers);

    if session_open {
        let max_down = devices
            .trigger_kernel
            .lock()
            .expect("trig lock")
            .max_fingers_down_during_trigger;
        if fingers_down <= max_down.saturating_sub(req_fingers) {
            dispatch_main_async(|| InputDevices::shared().emit(InputAction::GestureReleased));
        } else if active_touches.len() > 1
            && let Some(dir) = devices
                .nav_swipe
                .lock()
                .expect("nav lock")
                .detect(&active_touches, &touches_down_ids)
        {
            dispatch_main_async(move || {
                InputDevices::shared().emit(InputAction::GestureNavigate { direction: dir });
            });
        }
        return event_ptr.as_ptr();
    }

    let frame = GestureFrame {
        fingers_down,
        active_touches,
        touches_down_ids,
        required_fingers: req_fingers,
        horizontal: prefs.next_window_gesture.is_horizontal(),
    };
    let outcome = devices.trigger_kernel.lock().expect("trig lock").handle(&frame);
    if outcome == GestureTriggerOutcome::Trigger {
        devices.absorb_gestures.store(true, Ordering::Release);
        dispatch_main_async(|| {
            InputDevices::shared().emit(InputAction::GestureTriggered {
                shortcut_index: alttab_core::preferences::GESTURE_SHORTCUT_INDEX,
            });
        });
    }
    event_ptr.as_ptr()
}

fn extract_indirect_touches(ns_event: &NSEvent) -> (HashSet<String>, Vec<GestureTouch>, usize) {
    let mut down_ids = HashSet::new();
    let mut active = Vec::new();
    let mut down_count = 0usize;
    unsafe {
        let touches: *mut objc2_foundation::NSSet<AnyObject> = msg_send![ns_event, allTouches];
        if touches.is_null() {
            return (down_ids, active, 0);
        }
        let arr: *mut objc2_foundation::NSArray<AnyObject> = msg_send![touches, allObjects];
        if arr.is_null() {
            return (down_ids, active, 0);
        }
        let count = (&*arr).count();
        for i in 0..count {
            let touch = (&*arr).objectAtIndex(i);
            let t_type: usize = msg_send![&*touch, type];
            if t_type != 1 {
                continue;
            }
            let phase: usize = msg_send![&*touch, phase];
            let is_down = phase == 1 || phase == 2 || phase == 4;
            if is_down {
                down_count += 1;
                let ident: *mut AnyObject = msg_send![&*touch, identity];
                let id_str = if !ident.is_null() {
                    let desc: objc2::rc::Retained<NSString> = msg_send![ident, description];
                    desc.to_string()
                } else {
                    format!("touch-{i}")
                };
                down_ids.insert(id_str.clone());
                if phase == 1 || phase == 2 {
                    let pos: objc2_core_foundation::CGPoint = msg_send![&*touch, normalizedPosition];
                    active.push(GestureTouch {
                        id: id_str,
                        position: Some(Point::new(pos.x, pos.y)),
                        is_began: phase == 1,
                    });
                }
            }
        }
    }
    (down_ids, active, down_count)
}

unsafe extern "C-unwind" fn scrollwheel_cb(
    _proxy: CGEventTapProxy,
    event_type: CGEventType,
    event_ptr: std::ptr::NonNull<CGEvent>,
    _info: *mut c_void,
) -> *mut CGEvent {
    let devices = InputDevices::shared();
    if event_type == CGEventType::TapDisabledByTimeout
        || event_type == CGEventType::TapDisabledByUserInput
    {
        devices.reenable_taps_if_needed();
        return event_ptr.as_ptr();
    }
    if event_type == CGEventType::ScrollWheel {
        let ev = unsafe { event_ptr.as_ref() };
        if CGEvent::integer_value_field(Some(ev), CGEventField::ScrollWheelEventIsContinuous) != 0 {
            return std::ptr::null_mut();
        }
    }
    event_ptr.as_ptr()
}

unsafe extern "C-unwind" fn cursor_click_cb(
    _proxy: CGEventTapProxy,
    event_type: CGEventType,
    event_ptr: std::ptr::NonNull<CGEvent>,
    _info: *mut c_void,
) -> *mut CGEvent {
    let devices = InputDevices::shared();
    if event_type == CGEventType::TapDisabledByTimeout
        || event_type == CGEventType::TapDisabledByUserInput
    {
        devices.reenable_taps_if_needed();
        return event_ptr.as_ptr();
    }
    if !devices.session_active.load(Ordering::Acquire) {
        return event_ptr.as_ptr();
    }
    let loc = CGEvent::location(Some(unsafe { event_ptr.as_ref() }));
    let cocoa = cg_point_to_cocoa(Point::new(loc.x, loc.y));
    match event_type {
        CGEventType::LeftMouseDown => {
            devices.saw_left_mouse_down.store(true, Ordering::Release);
            devices.emit(InputAction::MouseDownInsideUi {
                screen_point_cocoa: cocoa,
            });
        }
        CGEventType::LeftMouseUp => {
            if !devices.saw_left_mouse_down.load(Ordering::Acquire) {
                return event_ptr.as_ptr();
            }
            devices.emit(InputAction::MouseUpInsideUi {
                screen_point_cocoa: cocoa,
            });
        }
        CGEventType::RightMouseUp => {
            devices.emit(InputAction::RightClickAt {
                screen_point_cocoa: cocoa,
            });
        }
        CGEventType::OtherMouseUp => {
            devices.emit(InputAction::MiddleClickAt {
                screen_point_cocoa: cocoa,
            });
        }
        _ => {}
    }
    event_ptr.as_ptr()
}

unsafe extern "C-unwind" fn cursor_move_cb(
    _proxy: CGEventTapProxy,
    event_type: CGEventType,
    event_ptr: std::ptr::NonNull<CGEvent>,
    _info: *mut c_void,
) -> *mut CGEvent {
    let devices = InputDevices::shared();
    if event_type == CGEventType::TapDisabledByTimeout
        || event_type == CGEventType::TapDisabledByUserInput
    {
        devices.reenable_taps_if_needed();
        return event_ptr.as_ptr();
    }
    if event_type != CGEventType::MouseMoved || !devices.session_active.load(Ordering::Acquire) {
        return event_ptr.as_ptr();
    }
    let ev = unsafe { event_ptr.as_ref() };
    let loc = CGEvent::location(Some(ev));
    let cocoa = cg_point_to_cocoa(Point::new(loc.x, loc.y));
    let should_wake = devices
        .hover
        .lock()
        .expect("hover lock")
        .record(cocoa, CGEvent::timestamp(Some(ev)));
    if should_wake {
        dispatch_main_async(|| {
            if let Some(pt) = InputDevices::shared().hover.lock().expect("hover lock").take_pending() {
                InputDevices::shared().emit(InputAction::HoverMoved {
                    screen_point_cocoa: pt,
                });
            }
        });
    }
    event_ptr.as_ptr()
}

fn _unused_markers() {
    let _ = carbon_mods::clean(0);
}
