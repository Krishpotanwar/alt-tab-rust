//! WindowServer tap, batched SkyLight queries, Spaces topology, per-app AX observers,
//! Mission Control detection, and async window focus/close/minimize/fullscreen actions.

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock, RwLock};
use std::time::Duration;

use alttab_core::admission::{
    PhysicalSurface, SemanticSurface, WindowAdmissionEvidence, WindowAdmissionResolver,
};
use alttab_core::attention::{
    AttentionDriver, AttentionDriverContext, AttentionOutcome, AxProcessObserverHealth,
    DirectedAttentionKind,
};
use alttab_core::filter::{WindowFilterFlags, WindowFilterResolver};
use alttab_core::order::{OrderSortType, OrderWindow, WindowOrderResolver};
use alttab_core::preferences::{
    AppsToShowPreference, PreferencesState, ScreensToShowPreference, ShowHowPreference,
    SpacesToShowPreference,
};
use alttab_core::search::SearchEngine;
use alttab_core::selection::{
    FocusIntentPolicy, FocusOutcomePolicy, WindowSurface,
};
use alttab_core::tab_groups::{AxUiElementId, InactiveTabScanPolicy};
use alttab_core::types::{
    Pid, Point, ProcessGeneration, Rect, Size, SpaceId, WindowId,
};
use alttab_core::window_state::{
    ApplicationState, ReducerEffect, ReducerInput, SpaceMembershipObservation,
    TabGroupObservation, TrackedWindow, TrackedWindowState, WsWindowSnapshot,
};
use alttab_core::ws::{
    mission_control::{detect_gesture, MissionControlGesture, OverlaySurface},
    WsEventIngress, WsIngressEvent, WsNotification, WsRawWindow, WsWindowState,
};
use objc2::rc::Retained;
use objc2_app_kit::{NSApplicationActivationPolicy, NSImage, NSRunningApplication, NSWorkspace};
use objc2_core_foundation::{CFNumber, CFRetained, CFRunLoop, CFString, CGRect, kCFRunLoopCommonModes};
use objc2_core_graphics::{
    CGDisplayBounds, CGMainDisplayID, CGWindowID, CGWindowListCopyWindowInfo, CGWindowListOption,
};

use crate::capture::{capture_window_async, CaptureSpec, CapturedImage};
use crate::ffi::hiservices::{
    AxElement, AxObserverRef, AxUiElementRef, AXObserverAddNotification, AXObserverCreate,
    AXObserverGetRunLoopSource, CFArrayCreate, CFArrayGetCount, CFArrayGetValueAtIndex, CFRelease,
    K_AX_ERROR_INVALID_UI_ELEMENT, K_AX_ERROR_NOTIFICATION_ALREADY_REGISTERED,
    K_AX_ERROR_NOTIFICATION_UNSUPPORTED, K_AX_ERROR_NOT_IMPLEMENTED, K_AX_ERROR_SUCCESS,
    kCFAllocatorDefault, kCFTypeArrayCallBacks, process_serial_number,
};
use crate::ffi::skylight::{
    cgs_connection, copy_windows_options, make_key_window, sls_window_iterator_get_bounds,
    CGSCopyManagedDisplaySpaces, CGSCopySpacesForWindows, CGSCopyWindowsWithOptionsAndTags,
    CGSManagedDisplayGetCurrentSpace, CgsSpaceMask, SlpsMode, SLSRegisterConnectionNotifyProc,
    SLSRequestNotificationsForWindows, SLSWindowIteratorAdvance, SLSWindowIteratorCopyTitle,
    SLSWindowIteratorGetAlpha, SLSWindowIteratorGetAttributes, SLSWindowIteratorGetLevel,
    SLSWindowIteratorGetPID, SLSWindowIteratorGetParentID, SLSWindowIteratorGetSpaceTypeMask,
    SLSWindowIteratorGetTags, SLSWindowIteratorGetWindowID, SLSWindowQueryResultCopyWindows,
    SLSWindowQueryWindows, SLSSpaceSetFrontPSN, SLS_WINDOW_QUERY_TITLES,
    _SLPSSetFrontProcessWithOptions,
};
use crate::schedulers::{dispatch_main_async, system_uptime_secs, BackgroundWork};

unsafe extern "C" {
    fn CFDictionaryGetValue(the_dict: *const c_void, key: *const c_void) -> *const c_void;
    fn CFNumberGetValue(number: *const c_void, the_type: isize, value_ptr: *mut c_void) -> bool;
    static kCGWindowNumber: *const CFString;
    static kCGWindowOwnerPID: *const CFString;
    static kCGWindowOwnerName: *const CFString;
    static kCGWindowLayer: *const CFString;
    static kCGWindowBounds: *const CFString;
    static kCGWindowAlpha: *const CFString;
    fn CGRectMakeWithDictionaryRepresentation(dict: *const c_void, rect: *mut CGRect) -> bool;
}

const CF_NUMBER_SINT64_TYPE: isize = 4;
const CF_NUMBER_DOUBLE_TYPE: isize = 6;

#[derive(Clone)]
pub struct SendImage(pub Retained<NSImage>);
unsafe impl Send for SendImage {}
unsafe impl Sync for SendImage {}

#[derive(Clone)]
pub struct TrackedAppMeta {
    pub pid: Pid,
    pub localized_name: Option<String>,
    pub bundle_identifier: Option<String>,
    pub is_hidden: bool,
    pub is_active: bool,
    pub icon: Option<SendImage>,
}

#[derive(Default)]
pub struct WindowRuntimeCache {
    pub ax_elements: HashMap<WindowId, AxElement>,
    pub thumbnails: HashMap<WindowId, std::sync::Arc<CapturedImage>>,
    pub app_meta: HashMap<Pid, TrackedAppMeta>,
}

pub struct WindowTracker {
    state: Mutex<TrackedWindowState>,
    attention_driver: Mutex<AttentionDriver>,
    process_generations: Mutex<HashMap<Pid, ProcessGeneration>>,
    next_gen_seq: Mutex<u64>,
    ax_health: Mutex<HashMap<Pid, AxProcessObserverHealth>>,
    ax_observers: Mutex<HashMap<Pid, usize>>,
    ws_ingress: Mutex<WsEventIngress>,
    ingress_drain_scheduled: AtomicBool,
    ws_subscribed: Mutex<HashSet<WindowId>>,
    space_transition_until: RwLock<f64>,
    runtime: RwLock<WindowRuntimeCache>,
    focus_intents: Mutex<FocusIntentPolicy>,
    tab_scan_cursors: Mutex<HashMap<Pid, AxUiElementId>>,
    ui_refresh_cb: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
    pending_focus_reads: Mutex<HashSet<Pid>>,
    selection_state: Mutex<(u64, bool)>,
}

impl WindowTracker {
    pub fn shared() -> &'static Self {
        static INST: OnceLock<WindowTracker> = OnceLock::new();
        INST.get_or_init(|| Self {
            state: Mutex::new(TrackedWindowState::default()),
            attention_driver: Mutex::new(AttentionDriver::default()),
            process_generations: Mutex::new(HashMap::new()),
            next_gen_seq: Mutex::new(1),
            ax_health: Mutex::new(HashMap::new()),
            ax_observers: Mutex::new(HashMap::new()),
            ws_ingress: Mutex::new(WsEventIngress::default()),
            ingress_drain_scheduled: AtomicBool::new(false),
            ws_subscribed: Mutex::new(HashSet::new()),
            space_transition_until: RwLock::new(0.0),
            runtime: RwLock::new(WindowRuntimeCache::default()),
            focus_intents: Mutex::new(FocusIntentPolicy::new()),
            tab_scan_cursors: Mutex::new(HashMap::new()),
            ui_refresh_cb: Mutex::new(None),
            pending_focus_reads: Mutex::new(HashSet::new()),
            selection_state: Mutex::new((0, false)),
        })
    }

    pub fn set_ui_refresh_callback(&self, cb: impl Fn() + Send + Sync + 'static) {
        *self.ui_refresh_cb.lock().expect("ui cb lock") = Some(Box::new(cb));
    }

    pub fn set_switcher_open(&self, open: bool) {
        let mut g = self.selection_state.lock().expect("sel lock");
        g.0 = g.0.wrapping_add(1);
        g.1 = open;
    }

    pub fn start(&self) {
        Self::install_ws_notifications();
        Self::sync_running_applications();
        self.refresh_spaces_and_inventory();
    }

    pub fn in_space_transition(&self) -> bool {
        system_uptime_secs() < *self.space_transition_until.read().expect("space transition lock")
    }

    pub fn mark_space_transition(&self, duration_secs: f64) {
        let mut g = self.space_transition_until.write().expect("space transition lock");
        *g = g.max(system_uptime_secs() + duration_secs);
    }

    pub fn mission_control_gesture(&self) -> MissionControlGesture {
        let surfaces = collect_mission_control_surfaces();
        let main_bounds = CGDisplayBounds(CGMainDisplayID());
        detect_gesture(
            &surfaces,
            &[Size::new(main_bounds.size.width, main_bounds.size.height)],
        )
    }

    pub fn handle_app_activated(&self, pid: Pid) {
        Self::ensure_app_meta(pid);
        self.apply_reducer_input(ReducerInput::AppActivated {
            pid,
            now: system_uptime_secs(),
        });
        let outcome = {
            let input = ReducerInput::AppActivated {
                pid,
                now: system_uptime_secs(),
            };
            self.run_attention_decide(&input)
        };
        self.handle_attention_outcome(outcome);
        self.ensure_ax_observer(pid);
    }

    pub fn handle_app_hidden(&self, pid: Pid, hidden: bool) {
        {
            let mut rt = self.runtime.write().expect("rt lock");
            if let Some(meta) = rt.app_meta.get_mut(&pid) {
                meta.is_hidden = hidden;
            }
        }
        let mut s = self.state.lock().expect("state lock");
        if let Some(app) = s.apps.get_mut(&pid) {
            app.state.is_hidden = hidden;
        }
        drop(s);
        self.notify_ui_refresh();
    }

    pub fn handle_app_terminated(&self, pid: Pid) {
        self.unsubscribe_observer(pid);
        self.tab_scan_cursors.lock().expect("cursor lock").remove(&pid);
        self.ax_health.lock().expect("health lock").remove(&pid);
        self.process_generations.lock().expect("pgen lock").remove(&pid);
        self.pending_focus_reads.lock().expect("pfr lock").remove(&pid);

        let removed_wids: Vec<WindowId> = {
            let mut s = self.state.lock().expect("state lock");
            let wids: Vec<WindowId> = s
                .windows
                .iter()
                .filter(|w| w.pid == pid)
                .filter_map(|w| w.wid)
                .collect();
            s.windows.retain(|w| w.pid != pid);
            s.apps.remove(&pid);
            for w in &wids {
                s.remove_from_group(*w, "appTerminated");
            }
            wids
        };
        {
            let mut rt = self.runtime.write().expect("rt lock");
            rt.app_meta.remove(&pid);
            for w in removed_wids {
                rt.ax_elements.remove(&w);
                rt.thumbnails.remove(&w);
            }
        }
        self.sync_ws_subscriptions();
        self.notify_ui_refresh();
    }

    pub fn handle_directed_attention(
        &self,
        _kind: DirectedAttentionKind,
        pid: Pid,
        wid: WindowId,
    ) {
        let outcome = self.run_attention_directed(pid, wid);
        self.handle_attention_outcome(outcome);
    }

    pub fn apply_reducer_input(&self, input: ReducerInput) {
        let effects = {
            let mut s = self.state.lock().expect("state lock");
            s.now = system_uptime_secs();
            alttab_core::reducer::WindowEventReducer::reduce(&mut s, input)
        };
        self.execute_reducer_effects(effects);
    }

    pub fn refresh_spaces_and_inventory(&self) {
        BackgroundWork::shared().cgs_calls.spawn(move || {
            let tracker = WindowTracker::shared();
            let space_map = read_managed_display_spaces();
            let all_spaces: Vec<SpaceId> = space_map.all_space_ids.clone();
            if all_spaces.is_empty() {
                return;
            }
            let z_wids = copy_windows_in_spaces(&all_spaces);
            let snapshots = query_ws_windows(&z_wids);
            let snapshot_wids: Vec<WindowId> = snapshots.iter().map(|s| s.wid).collect();
            let wid_to_spaces = copy_spaces_for_windows(&snapshot_wids);

            let ws_snaps: Vec<WsWindowSnapshot> = snapshots
                .iter()
                .map(|raw| WsWindowSnapshot {
                    wid: raw.wid,
                    position: raw.bounds.origin,
                    size: raw.bounds.size,
                    is_fullscreen: WsWindowState::is_fullscreen(raw),
                    is_visible: WsWindowState::is_visible(raw),
                    is_minimized: WsWindowState::is_minimized(raw),
                    alpha: raw.alpha,
                })
                .collect();

            let queried_set: HashSet<WindowId> = snapshot_wids.iter().copied().collect();
            let mut space_index_map = HashMap::new();
            for (wid, sids) in &wid_to_spaces {
                let mut idxs: Vec<usize> = sids
                    .iter()
                    .filter_map(|sid| space_map.space_to_index.get(sid).copied())
                    .collect();
                idxs.sort_unstable();
                idxs.dedup();
                space_index_map.insert(*wid, idxs);
            }

            let effects = {
                let mut s = tracker.state.lock().expect("state lock");
                s.now = system_uptime_secs();
                s.current_space_id = space_map.active_space_id.unwrap_or(0);
                s.space_index_by_id = space_map.space_to_index.clone();
                let mut effs = alttab_core::reducer::WindowEventReducer::reduce(
                    &mut s,
                    ReducerInput::WindowServerStateRead { snapshots: ws_snaps },
                );
                let answer_set: HashSet<WindowId> = wid_to_spaces.keys().copied().collect();
                effs.extend(alttab_core::reducer::WindowEventReducer::reduce(
                    &mut s,
                    ReducerInput::SpacesSynced {
                        window_to_spaces: wid_to_spaces.clone(),
                        queried: queried_set.clone(),
                        answered: answer_set,
                        placed_by_window_server: queried_set,
                        topology_changed: false,
                    },
                ));
                effs.extend(alttab_core::reducer::WindowEventReducer::reduce(
                    &mut s,
                    ReducerInput::ZOrderRead {
                        wids_top_first: z_wids.clone(),
                    },
                ));
                for w in &mut s.windows {
                    if let Some(wid) = w.wid
                        && let Some(idxs) = space_index_map.get(&wid)
                    {
                        w.space_indexes = idxs.clone();
                    }
                }
                effs
            };
            tracker.execute_reducer_effects(effects);

            for raw in &snapshots {
                let phys = PhysicalSurface {
                    wid: raw.wid,
                    parent_wid: raw.parent_wid,
                    level: raw.level,
                    alpha: raw.alpha,
                    bounds: raw.bounds,
                    is_visible: WsWindowState::is_visible(raw),
                    is_minimized: WsWindowState::is_minimized(raw),
                    is_fullscreen: WsWindowState::is_fullscreen(raw),
                    pid: raw.pid,
                };
                if raw.pid > 0 && WindowAdmissionResolver::should_acquire_semantics(&phys) {
                    let already_known = tracker
                        .state
                        .lock()
                        .expect("state lock")
                        .window(raw.wid)
                        .is_some();
                    if !already_known {
                        tracker.discover_window(raw.wid);
                    }
                }
            }
        });
    }

    pub fn discover_window(&self, wid: WindowId) {
        BackgroundWork::shared().ax_first_try.spawn(move || {
            let tracker = WindowTracker::shared();
            let snaps = query_ws_windows(&[wid]);
            let Some(raw) = snaps.into_iter().find(|r| r.wid == wid) else {
                return;
            };
            let pid = raw.pid;
            if pid <= 0 {
                return;
            }
            Self::ensure_app_meta(pid);

            let is_minimized_raw = WsWindowState::is_minimized(&raw);
            let is_fullscreen_raw = WsWindowState::is_fullscreen(&raw);
            let is_ordered_in_raw = WsWindowState::is_visible(&raw);
            let is_on_all_spaces_raw = WsWindowState::is_on_all_spaces(&raw);

            let mut ax_role: Option<String> = None;
            let mut ax_subrole: Option<String> = None;
            let mut ax_title: Option<String> = None;
            let mut ax_minimized = is_minimized_raw;
            let mut ax_fullscreen = is_fullscreen_raw;
            let mut ax_main = false;
            let mut ax_pos = Some(raw.bounds.origin);
            let mut ax_size = Some(raw.bounds.size);
            let mut found_el: Option<AxElement> = None;
            let mut tab_group = TabGroupObservation::Unknown;

            if let Some(app_el) = AxElement::application(pid)
                && let Ok(candidates) = app_el.windows_including_key_and_main(pid)
            {
                for el in candidates {
                    if el.cg_window_id(pid).ok() == Some(wid) {
                        found_el = Some(el);
                        break;
                    }
                }
            }
            if found_el.is_none() {
                let mut set = HashSet::new();
                set.insert(wid);
                let mut map =
                    crate::ffi::hiservices::windows_by_brute_force(pid, &set, 120.0);
                found_el = map.remove(&wid);
            }

            if let Some(ref el) = found_el {
                if let Ok(attrs) = el.attributes(
                    &[
                        "AXRole",
                        "AXSubrole",
                        "AXTitle",
                        "AXMinimized",
                        "AXFullScreen",
                        "AXMain",
                        "AXPosition",
                        "AXSize",
                    ],
                    pid,
                ) {
                    ax_role = attrs.role;
                    ax_subrole = attrs.subrole;
                    ax_title = attrs.title;
                    ax_minimized = attrs.is_minimized.unwrap_or(ax_minimized);
                    ax_fullscreen = attrs.is_fullscreen.unwrap_or(ax_fullscreen);
                    ax_main = attrs.is_main.unwrap_or(false);
                    ax_pos = attrs.position.or(ax_pos);
                    ax_size = attrs.size.or(ax_size);
                }
                if !ax_fullscreen {
                    tab_group = el.tab_group_observation(pid);
                }
                tracker
                    .runtime
                    .write()
                    .expect("rt lock")
                    .ax_elements
                    .insert(wid, el.clone());
            }

            let title = ax_title
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| raw.title.clone());
            let phys = PhysicalSurface {
                wid,
                pid,
                parent_wid: raw.parent_wid,
                level: raw.level,
                alpha: raw.alpha,
                bounds: raw.bounds,
                is_visible: is_ordered_in_raw,
                is_minimized: ax_minimized,
                is_fullscreen: ax_fullscreen,
            };
            let sem = SemanticSurface {
                role: ax_role,
                subrole: ax_subrole,
                title: Some(title.clone()),
                is_main: Some(ax_main),
            };
            let decision = WindowAdmissionResolver::resolve(
                &phys,
                Some(&sem),
                WindowAdmissionEvidence::Discovery,
                &[],
            );
            let accepted = decision.is_destination() && Self::app_is_regular(pid);
            if !accepted {
                return;
            }

            let sp_map = copy_spaces_for_windows(&[wid]);
            let space_obs = match sp_map.get(&wid) {
                Some(v) if !v.is_empty() => SpaceMembershipObservation::Known(v.clone()),
                _ => SpaceMembershipObservation::Unavailable,
            };

            let now = system_uptime_secs();
            let mut win = TrackedWindow::new(Some(wid), pid);
            win.title = title;
            win.size = ax_size;
            win.position = ax_pos;
            win.is_minimized = ax_minimized;
            win.is_fullscreen = ax_fullscreen;
            win.is_main_window = ax_main;
            win.is_ordered_in = is_ordered_in_raw;
            win.is_on_all_spaces = is_on_all_spaces_raw;
            win.alpha = raw.alpha;
            win.tab_group_observation = tab_group.clone();
            win.space_membership_observation = space_obs.clone();
            win.focused_at = now;
            if let SpaceMembershipObservation::Known(ref ids) = space_obs {
                win.space_ids = ids.clone();
            }

            let effects = {
                let mut s = tracker.state.lock().expect("state lock");
                s.now = now;
                let existing = s.window(wid).is_some();
                if let Some(idx) = s.window_index(wid) {
                    s.windows[idx].title = win.title.clone();
                    s.windows[idx].size = win.size;
                    s.windows[idx].position = win.position;
                    s.windows[idx].is_minimized = win.is_minimized;
                    s.windows[idx].is_fullscreen = win.is_fullscreen;
                    s.windows[idx].is_ordered_in = win.is_ordered_in;
                    s.windows[idx].alpha = win.alpha;
                } else {
                    s.windows.push(win);
                }
                alttab_core::reducer::WindowEventReducer::reduce(
                    &mut s,
                    ReducerInput::DiscoveryLanded {
                        wid,
                        accepted: true,
                        newly_tracked: !existing,
                        adopted_as_inactive_tab: false,
                        space_membership: space_obs,
                        is_ordered_in: is_ordered_in_raw,
                        tab_group,
                    },
                )
            };
            tracker.execute_reducer_effects(effects);
            tracker.ensure_ax_observer(pid);
            tracker.sync_ws_subscriptions();
            tracker.request_thumbnail_capture(wid);
            tracker.notify_ui_refresh();
        });
    }

    pub fn request_thumbnail_capture(&self, wid: WindowId) {
        let info = {
            let s = self.state.lock().expect("state lock");
            s.window(wid).map(|w| (w.size, w.is_fullscreen))
        };
        let Some((Some(size), is_fullscreen)) = info else {
            return;
        };
        capture_window_async(
            CaptureSpec {
                wid,
                size,
                scale_factor: 2.0,
                is_fullscreen,
                full_res: false,
            },
            move |img| {
                if let Some(image) = img {
                    let tracker = WindowTracker::shared();
                    tracker
                        .runtime
                        .write()
                        .expect("rt lock")
                        .thumbnails
                        .insert(wid, std::sync::Arc::new(image));
                    if let Ok(mut s) = tracker.state.lock()
                        && let Some(idx) = s.window_index(wid)
                    {
                        s.windows[idx].has_thumbnail = true;
                    }
                    tracker.notify_ui_refresh();
                }
            },
        );
    }

    pub fn focus_window(&self, wid: Option<WindowId>, pid: Pid) {
        let Some(wid) = wid else {
            self.focus_intents.lock().expect("focus intent lock").supersede();
            dispatch_main_async(move || {
                if let Some(app) = NSRunningApplication::runningApplicationWithProcessIdentifier(pid) {
                    #[allow(deprecated)]
                    {
                        app.activateWithOptions(
                            objc2_app_kit::NSApplicationActivationOptions::ActivateAllWindows,
                        );
                    }
                }
            });
            return;
        };

        let generation = self
            .focus_intents
            .lock()
            .expect("focus intent lock")
            .request(wid, pid, system_uptime_secs());

        BackgroundWork::shared().ax_commands.spawn(move || {
            let tracker = WindowTracker::shared();
            if !tracker
                .focus_intents
                .lock()
                .expect("focus intent lock")
                .may_proceed(generation)
            {
                return;
            }
            let Some(mut psn) = process_serial_number(pid) else {
                return;
            };
            let current_space = read_managed_display_spaces().active_space_id;
            let on_current_space = {
                let s = tracker.state.lock().expect("state lock");
                s.window(wid).is_some_and(|w| {
                    w.is_on_all_spaces
                        || current_space.is_some_and(|cs| w.space_ids.contains(&cs))
                })
            };

            if on_current_space && let Some(cs) = current_space {
                unsafe {
                    SLSSpaceSetFrontPSN(cgs_connection(), cs, psn);
                }
            }
            unsafe {
                _SLPSSetFrontProcessWithOptions(&mut psn, wid, SlpsMode::UserGenerated as u32);
            }
            make_key_window(&mut psn, wid);

            tracker
                .focus_intents
                .lock()
                .expect("focus intent lock")
                .note_reordered(generation, system_uptime_secs());

            if let Some(ax_el) = tracker
                .runtime
                .read()
                .expect("rt lock")
                .ax_elements
                .get(&wid)
                .cloned()
            {
                let err = ax_el.raise_window();
                if err == K_AX_ERROR_INVALID_UI_ELEMENT {
                    let mut set = HashSet::new();
                    set.insert(wid);
                    if let Some(fresh) =
                        crate::ffi::hiservices::windows_by_brute_force(pid, &set, 80.0).remove(&wid)
                    {
                        fresh.raise_window();
                        tracker
                            .runtime
                            .write()
                            .expect("rt lock")
                            .ax_elements
                            .insert(wid, fresh);
                    }
                }
            }

            let repair = tracker
                .focus_intents
                .lock()
                .expect("focus intent lock")
                .finish(generation, wid, system_uptime_secs());
            if let Some(winner) = repair {
                tracker.focus_window(Some(winner.wid), winner.pid);
                return;
            }

            std::thread::sleep(Duration::from_millis(80));
            let surfaces = snapshot_surfaces_for_focus_outcome();
            let front_pid = tracker.state.lock().expect("state lock").frontmost_pid;
            let current = tracker
                .focus_intents
                .lock()
                .expect("focus intent lock")
                .may_proceed(generation);
            if FocusOutcomePolicy::needs_raise(wid, pid, front_pid, current, &surfaces)
                && let Some(ax_el) = tracker
                    .runtime
                    .read()
                    .expect("rt lock")
                    .ax_elements
                    .get(&wid)
                    .cloned()
            {
                ax_el.raise_window();
            }
        });
    }

    pub fn close_window(&self, wid: WindowId, pid: Pid) {
        let Some(ax_el) = self.runtime.read().expect("rt lock").ax_elements.get(&wid).cloned() else {
            return;
        };
        BackgroundWork::shared().ax_commands.spawn(move || {
            if let Ok(attrs) = ax_el.attributes(&["AXCloseButton"], pid)
                && let Some(btn) = attrs.close_button
            {
                let _ = btn.perform_action("AXPress");
            }
        });
    }

    pub fn toggle_minimize_window(&self, wid: WindowId) {
        let Some(ax_el) = self.runtime.read().expect("rt lock").ax_elements.get(&wid).cloned() else {
            return;
        };
        let is_min = self
            .state
            .lock()
            .expect("state lock")
            .window(wid)
            .is_some_and(|w| w.is_minimized);
        BackgroundWork::shared().ax_commands.spawn(move || {
            let _ = ax_el.set_bool_attribute("AXMinimized", !is_min);
        });
    }

    pub fn toggle_fullscreen_window(&self, wid: WindowId) {
        let Some(ax_el) = self.runtime.read().expect("rt lock").ax_elements.get(&wid).cloned() else {
            return;
        };
        let is_fs = self
            .state
            .lock()
            .expect("state lock")
            .window(wid)
            .is_some_and(|w| w.is_fullscreen);
        BackgroundWork::shared().ax_commands.spawn(move || {
            let _ = ax_el.set_bool_attribute("AXFullScreen", !is_fs);
        });
    }

    pub fn hide_or_show_app(&self, pid: Pid) {
        let hidden = self
            .runtime
            .read()
            .expect("rt lock")
            .app_meta
            .get(&pid)
            .is_some_and(|m| m.is_hidden);
        dispatch_main_async(move || {
            if let Some(app) = NSRunningApplication::runningApplicationWithProcessIdentifier(pid) {
                if hidden {
                    app.unhide();
                } else {
                    app.hide();
                }
            }
        });
    }

    pub fn quit_app(&self, pid: Pid) {
        dispatch_main_async(move || {
            if let Some(app) = NSRunningApplication::runningApplicationWithProcessIdentifier(pid) {
                app.terminate();
            }
        });
    }

    pub fn filtered_and_sorted_windows(
        &self,
        shortcut_index: usize,
        query: &str,
        preferred_screen_bounds: Option<Rect>,
        prefs: &PreferencesState,
    ) -> Vec<TrackedWindowView> {
        let s = self.state.lock().expect("state lock");
        let rt = self.runtime.read().expect("rt lock");
        let active_space = s.current_space_id;
        let frontmost = s.frontmost_pid;
        let slot = prefs.slot(shortcut_index);
        let visible_spaces: Vec<SpaceId> = (active_space != 0).then_some(active_space).into_iter().collect();

        let flags = WindowFilterFlags {
            only_frontmost_app: slot.apps_to_show == AppsToShowPreference::Active,
            exclude_frontmost_app: slot.apps_to_show == AppsToShowPreference::NonActive,
            only_under_cursor: slot.apps_to_show == AppsToShowPreference::UnderCursor,
            only_app_under_cursor: slot.apps_to_show == AppsToShowPreference::AppUnderCursor,
            hide_hidden: slot.show_hidden_windows == ShowHowPreference::Hide,
            hide_windowless: slot.show_windowless_apps == ShowHowPreference::Hide,
            hide_fullscreen: slot.show_fullscreen_windows == ShowHowPreference::Hide,
            hide_minimized: slot.show_minimized_windows == ShowHowPreference::Hide,
            only_visible_spaces: slot.spaces_to_show == SpacesToShowPreference::Visible,
            only_non_visible_spaces: slot.spaces_to_show == SpacesToShowPreference::NonVisible,
            only_preferred_screen: slot.screens_to_show == ScreensToShowPreference::ShowingAltTab,
            separate_tabs: slot.group_tabs == alttab_core::preferences::GroupTabsPreference::SeparateWindows,
            frontmost_pid: frontmost,
            pid_under_cursor: None,
            visible_space_ids: &visible_spaces,
            exceptions: &prefs.exceptions,
        };

        let sort_type = match prefs.effective_window_order(shortcut_index) {
            alttab_core::preferences::WindowOrderPreference::RecentlyFocused => {
                OrderSortType::RecentlyFocused
            }
            alttab_core::preferences::WindowOrderPreference::RecentlyCreated => {
                OrderSortType::RecentlyCreated
            }
            alttab_core::preferences::WindowOrderPreference::Alphabetical => {
                OrderSortType::Alphabetical
            }
            alttab_core::preferences::WindowOrderPreference::Space => OrderSortType::Space,
        };
        let query_empty = SearchEngine::normalized_query(query).is_empty();

        let mut items: Vec<(OrderWindow, TrackedWindowView)> = Vec::new();
        for w in &s.windows {
            let meta = rt.app_meta.get(&w.pid);
            let app_state = s
                .apps
                .get(&w.pid)
                .map(|a| a.state.clone())
                .unwrap_or_else(|| ApplicationState {
                    pid: w.pid,
                    bundle_identifier: meta.and_then(|m| m.bundle_identifier.clone()),
                    localized_name: meta.and_then(|m| m.localized_name.clone()),
                    is_hidden: meta.is_some_and(|m| m.is_hidden),
                });
            let mut win_state = w.stored_window_state();
            win_state.is_tabbed = s.is_tabbed(w);
            win_state.is_phantom = s.is_phantom(w);
            win_state.is_held_visible_for_tab = w.wid.is_some_and(|id| s.held.contains(&id));

            let on_pref_screen = match (preferred_screen_bounds, w.position, w.size) {
                (Some(scr), Some(pos), Some(sz)) => Rect::new(pos.x, pos.y, sz.width, sz.height).intersects(&scr),
                _ => true,
            };
            let visible = WindowFilterResolver::should_show(
                &win_state,
                &app_state,
                &flags,
                || on_pref_screen,
                || true,
            );
            let app_name = app_state.localized_name.as_deref().unwrap_or("");
            let (relevance, app_span, title_span) = if query_empty {
                (0.0, None, None)
            } else {
                SearchEngine::score_window(query, app_name, &w.title)
            };
            let matches_query = query_empty || relevance > 0.0;
            if !visible || (!query_empty && !matches_query) {
                continue;
            }
            let thumb = w.wid.and_then(|id| rt.thumbnails.get(&id).cloned());
            let icon = meta.and_then(|m| m.icon.clone());
            let view = TrackedWindowView {
                id: w.id.clone(),
                wid: w.wid,
                pid: w.pid,
                title: if w.title.is_empty() {
                    app_name.to_string()
                } else {
                    w.title.clone()
                },
                app_name: app_name.to_string(),
                app_bundle_id: app_state.bundle_identifier.clone(),
                size: w.size,
                position: w.position,
                space_indexes: w.space_indexes.clone(),
                is_minimized: w.is_minimized,
                is_fullscreen: w.is_fullscreen,
                is_hidden: app_state.is_hidden,
                is_windowless_app: w.is_windowless_app,
                is_on_all_spaces: w.is_on_all_spaces,
                is_tabbed: win_state.is_tabbed,
                last_focus_order: w.last_focus_order,
                creation_order: w.creation_order,
                thumbnail: thumb,
                icon,
                app_match_span: app_span,
                title_match_span: title_span,
            };
            items.push((
                OrderWindow {
                    state: win_state,
                    app: app_state,
                    search_matches: matches_query,
                    search_relevance: relevance,
                },
                view,
            ));
        }

        let windowless_at_end =
            prefs.effective_show_windowless_apps(shortcut_index) == ShowHowPreference::ShowAtTheEnd;
        let hidden_at_end =
            prefs.effective_show_hidden_windows(shortcut_index) == ShowHowPreference::ShowAtTheEnd;
        let minimized_at_end =
            prefs.effective_show_minimized_windows(shortcut_index) == ShowHowPreference::ShowAtTheEnd;

        items.sort_by(|(a, _), (b, _)| {
            WindowOrderResolver::compare(
                a,
                b,
                !query_empty,
                windowless_at_end,
                hidden_at_end,
                minimized_at_end,
                sort_type,
            )
        });
        items.into_iter().map(|(_, v)| v).collect()
    }

    pub fn cli_list_json(&self, detailed: bool) -> String {
        let s = self.state.lock().expect("state lock");
        let rt = self.runtime.read().expect("rt lock");
        if detailed {
            let list = crate::cli::JsonWindowFullList {
                windows: s
                    .windows
                    .iter()
                    .filter(|w| !w.is_windowless_app)
                    .map(|w| {
                        let meta = rt.app_meta.get(&w.pid);
                        crate::cli::JsonWindowFull {
                            id: w.wid,
                            title: w.title.clone(),
                            app_name: meta.and_then(|m| m.localized_name.clone()),
                            app_bundle_id: meta.and_then(|m| m.bundle_identifier.clone()),
                            space_indexes: w.space_indexes.clone(),
                            last_focus_order: w.last_focus_order,
                            creation_order: w.creation_order,
                            is_tabbed: s.is_tabbed(w),
                            is_hidden: meta.is_some_and(|m| m.is_hidden),
                            is_fullscreen: w.is_fullscreen,
                            is_minimized: w.is_minimized,
                            is_on_all_spaces: w.is_on_all_spaces,
                            position: w.position,
                            size: w.size,
                        }
                    })
                    .collect(),
            };
            serde_json::to_string(&list).unwrap_or_else(|_| "{}".into())
        } else {
            let list = crate::cli::JsonWindowList {
                windows: s
                    .windows
                    .iter()
                    .filter(|w| !w.is_windowless_app)
                    .map(|w| crate::cli::JsonWindow {
                        id: w.wid,
                        title: w.title.clone(),
                    })
                    .collect(),
            };
            serde_json::to_string(&list).unwrap_or_else(|_| "{}".into())
        }
    }

    pub fn focus_by_wid_for_cli(&self, wid: WindowId) -> bool {
        let pid = self.state.lock().expect("state lock").window(wid).map(|w| w.pid);
        if let Some(pid) = pid {
            self.focus_window(Some(wid), pid);
            true
        } else {
            false
        }
    }

    pub fn focus_by_last_focus_order_for_cli(&self, n: usize) -> bool {
        let target = {
            let s = self.state.lock().expect("state lock");
            let mut list: Vec<_> = s.windows.iter().filter(|w| !w.is_windowless_app).collect();
            list.sort_by_key(|w| w.last_focus_order);
            list.get(n).map(|w| (w.wid, w.pid))
        };
        if let Some((wid, pid)) = target {
            self.focus_window(wid, pid);
            true
        } else {
            false
        }
    }

    fn process_generation(&self, pid: Pid) -> Option<ProcessGeneration> {
        let mut gens = self.process_generations.lock().expect("pgen lock");
        if let Some(&g) = gens.get(&pid) {
            return Some(g);
        }
        let mut seq = self.next_gen_seq.lock().expect("seq lock");
        let generation = *seq;
        *seq += 1;
        let pg = ProcessGeneration { pid, generation };
        gens.insert(pid, pg);
        Some(pg)
    }

    fn run_attention_decide(&self, input: &ReducerInput) -> AttentionOutcome {
        let mut drv = self.attention_driver.lock().expect("attn lock");
        let s = self.state.lock().expect("state lock");
        let pending_reads = self.pending_focus_reads.lock().expect("pfr lock");
        let sel = *self.selection_state.lock().expect("sel lock");
        let active_space = s.current_space_id;
        let ctx = AttentionDriverContext {
            generation: &|pid| self.process_generation(pid),
            representative_of: &|wid| {
                s.groups
                    .group_id(wid)
                    .and_then(|gid| s.groups.representative_by_group.get(&gid).copied())
            },
            frontmost_pid: &|| s.frontmost_pid,
            answer_pending: &|pid| pending_reads.contains(&pid),
            selection_snapshot: &|| sel,
            on_other_space: &|wid| {
                s.window(wid).is_some_and(|w| {
                    !w.is_on_all_spaces
                        && !w.space_ids.is_empty()
                        && active_space != 0
                        && !w.space_ids.contains(&active_space)
                })
            },
        };
        drv.decide(input, &ctx)
    }

    fn run_attention_directed(&self, pid: Pid, wid: WindowId) -> AttentionOutcome {
        let mut drv = self.attention_driver.lock().expect("attn lock");
        let s = self.state.lock().expect("state lock");
        let pending_reads = self.pending_focus_reads.lock().expect("pfr lock");
        let sel = *self.selection_state.lock().expect("sel lock");
        let active_space = s.current_space_id;
        let ctx = AttentionDriverContext {
            generation: &|p| self.process_generation(p),
            representative_of: &|w| {
                s.groups
                    .group_id(w)
                    .and_then(|gid| s.groups.representative_by_group.get(&gid).copied())
            },
            frontmost_pid: &|| s.frontmost_pid,
            answer_pending: &|p| pending_reads.contains(&p),
            selection_snapshot: &|| sel,
            on_other_space: &|w| {
                s.window(w).is_some_and(|win| {
                    !win.is_on_all_spaces
                        && !win.space_ids.is_empty()
                        && active_space != 0
                        && !win.space_ids.contains(&active_space)
                })
            },
        };
        drv.decide_directed(pid, wid, &ctx)
    }

    fn handle_attention_outcome(&self, outcome: AttentionOutcome) {
        if let Some(wid) = outcome.wid {
            self.apply_reducer_input(ReducerInput::AttentionCommitted {
                wid,
                observed: outcome.observed_wid.unwrap_or(wid),
                at: system_uptime_secs(),
            });
        }
        if let Some(pid) = outcome.read_pid {
            self.read_focused_window_async(pid, 0);
        }
    }

    fn execute_reducer_effects(&self, effects: Vec<ReducerEffect>) {
        let mut need_resub = false;
        let mut need_refresh = false;
        for effect in effects {
            match effect {
                ReducerEffect::DiscoverWindow { wid } => self.discover_window(wid),
                ReducerEffect::RemoveWindow(wid) | ReducerEffect::RetireSurface(wid) => {
                    self.runtime.write().expect("rt lock").ax_elements.remove(&wid);
                    self.runtime.write().expect("rt lock").thumbnails.remove(&wid);
                    need_resub = true;
                    need_refresh = true;
                }
                ReducerEffect::QueryWindowServerState { wids } => {
                    BackgroundWork::shared().cgs_calls.spawn(move || {
                        let out: Vec<WsWindowSnapshot> = query_ws_windows(&wids)
                            .into_iter()
                            .map(|raw| WsWindowSnapshot {
                                wid: raw.wid,
                                position: raw.bounds.origin,
                                size: raw.bounds.size,
                                is_fullscreen: WsWindowState::is_fullscreen(&raw),
                                is_visible: WsWindowState::is_visible(&raw),
                                is_minimized: WsWindowState::is_minimized(&raw),
                                alpha: raw.alpha,
                            })
                            .collect();
                        WindowTracker::shared()
                            .apply_reducer_input(ReducerInput::WindowServerStateRead { snapshots: out });
                    });
                }
                ReducerEffect::ReadTitleAndTabs { wid, read_tabs } => {
                    self.read_title_and_tabs_async(wid, read_tabs);
                }
                ReducerEffect::DiscoverInactiveTabs { requester_wid } => {
                    let info = {
                        let s = self.state.lock().expect("state lock");
                        s.window(requester_wid).map(|w| (w.pid, w.untracked_tab_titles.clone()))
                    };
                    if let Some((pid, titles)) = info {
                        self.scan_inactive_tabs_async(pid, titles);
                    }
                }
                ReducerEffect::RefreshUi { .. } | ReducerEffect::RefreshUiImmediately { .. } => {
                    need_refresh = true;
                }
                ReducerEffect::DeferCaptureUntilRestoreEnds { wid } => {
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_millis(550));
                        WindowTracker::shared().request_thumbnail_capture(wid);
                    });
                }
                _ => {}
            }
        }
        if need_resub {
            self.sync_ws_subscriptions();
        }
        if need_refresh {
            self.notify_ui_refresh();
        }
    }

    fn read_focused_window_async(&self, pid: Pid, attempt: usize) {
        self.pending_focus_reads.lock().expect("pfr lock").insert(pid);
        BackgroundWork::shared().ax_first_try.spawn(move || {
            let tracker = WindowTracker::shared();
            let focused_wid = AxElement::application(pid)
                .and_then(|el| el.attributes(&["AXFocusedWindow"], pid).ok())
                .and_then(|a| a.focused_window)
                .and_then(|fw| fw.cg_window_id(pid).ok());

            let too_early = tracker
                .focus_intents
                .lock()
                .expect("focus intent lock")
                .answered_too_early(pid, focused_wid, attempt, system_uptime_secs());
            if too_early {
                std::thread::sleep(Duration::from_millis(100));
                tracker.read_focused_window_async(pid, attempt + 1);
                return;
            }
            tracker.pending_focus_reads.lock().expect("pfr lock").remove(&pid);
            tracker
                .focus_intents
                .lock()
                .expect("focus intent lock")
                .heard_back(pid);
            if let Some(wid) = focused_wid {
                let outcome = tracker.run_attention_directed(pid, wid);
                tracker.handle_attention_outcome(outcome);
            }
        });
    }

    fn read_title_and_tabs_async(&self, wid: WindowId, reconcile_tabs: bool) {
        let Some(ax_el) = self.runtime.read().expect("rt lock").ax_elements.get(&wid).cloned() else {
            return;
        };
        let Some(pid) = self.state.lock().expect("state lock").window(wid).map(|w| w.pid) else {
            return;
        };
        BackgroundWork::shared().ax_first_try.spawn(move || {
            let title = ax_el.attributes(&["AXTitle"], pid).ok().and_then(|a| a.title);
            let tab_group = if reconcile_tabs {
                ax_el.tab_group_observation(pid)
            } else {
                TabGroupObservation::Unknown
            };
            let mut changed = false;
            let tracker = WindowTracker::shared();
            if let Some(t) = title {
                let mut s = tracker.state.lock().expect("state lock");
                if let Some(idx) = s.window_index(wid)
                    && s.windows[idx].title != t
                {
                    s.windows[idx].title = t;
                    changed = true;
                }
            }
            tracker.apply_reducer_input(ReducerInput::TitleAndTabsRead {
                wid,
                tab_group,
                reconcile_tabs,
                changed_so_far: changed,
            });
        });
    }

    fn scan_inactive_tabs_async(&self, pid: Pid, titles: Vec<String>) {
        if titles.is_empty() {
            return;
        }
        BackgroundWork::shared().ax_scan.spawn(move || {
            let tracker = WindowTracker::shared();
            let excluding: HashSet<WindowId> = tracker
                .state
                .lock()
                .expect("state lock")
                .windows
                .iter()
                .filter_map(|w| w.wid)
                .collect();
            let start_id = tracker
                .tab_scan_cursors
                .lock()
                .expect("cursor lock")
                .get(&pid)
                .copied()
                .unwrap_or(0);
            let (adopted, next_id) = crate::ffi::hiservices::discover_inactive_tabs(
                pid,
                &excluding,
                &titles,
                start_id,
                InactiveTabScanPolicy::BUDGET_MS,
                |wid, ax_el, title| {
                    tracker
                        .runtime
                        .write()
                        .expect("rt lock")
                        .ax_elements
                        .insert(wid, ax_el);
                    let mut s = tracker.state.lock().expect("state lock");
                    if s.window(wid).is_none() {
                        let mut w = TrackedWindow::new(Some(wid), pid);
                        w.title = title;
                        w.focused_at = system_uptime_secs();
                        s.windows.push(w);
                    }
                    true
                },
            );
            tracker
                .tab_scan_cursors
                .lock()
                .expect("cursor lock")
                .insert(pid, next_id);
            if adopted > 0 {
                tracker.notify_ui_refresh();
            }
        });
    }

    fn sync_ws_subscriptions(&self) {
        let desired: HashSet<WindowId> = self
            .state
            .lock()
            .expect("state lock")
            .windows
            .iter()
            .filter_map(|w| w.wid)
            .collect();
        let mut sub = self.ws_subscribed.lock().expect("sub lock");
        if *sub == desired {
            return;
        }
        *sub = desired.clone();
        drop(sub);
        let mut list: Vec<CGWindowID> = desired.into_iter().collect();
        if !list.is_empty() {
            unsafe {
                SLSRequestNotificationsForWindows(
                    cgs_connection(),
                    list.as_mut_ptr(),
                    list.len() as i32,
                );
            }
        }
    }

    fn notify_ui_refresh(&self) {
        if let Some(cb) = self.ui_refresh_cb.lock().expect("ui cb lock").as_ref() {
            cb();
        }
    }

    fn install_ws_notifications() {
        for &notif in &WsNotification::ALL {
            unsafe {
                SLSRegisterConnectionNotifyProc(
                    cgs_connection(),
                    ws_notify_proc,
                    notif as u32,
                    std::ptr::null_mut(),
                );
            }
        }
    }

    fn sync_running_applications() {
        let apps = NSWorkspace::sharedWorkspace().runningApplications();
        for i in 0..apps.count() {
            let app = apps.objectAtIndex(i);
            let pid = app.processIdentifier();
            if pid > 0 {
                Self::store_app_meta(pid, &app);
            }
        }
    }

    fn ensure_app_meta(pid: Pid) {
        let exists = Self::shared()
            .runtime
            .read()
            .expect("rt lock")
            .app_meta
            .contains_key(&pid);
        if !exists
            && let Some(app) = NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
        {
            Self::store_app_meta(pid, &app);
        }
    }

    fn store_app_meta(pid: Pid, app: &NSRunningApplication) {
        let name = app.localizedName().map(|s| s.to_string());
        let bundle = app.bundleIdentifier().map(|s| s.to_string());
        let is_hidden = app.isHidden();
        let is_active = app.isActive();
        let icon = app.icon().map(SendImage);
        Self::shared().runtime.write().expect("rt lock").app_meta.insert(
            pid,
            TrackedAppMeta {
                pid,
                localized_name: name.clone(),
                bundle_identifier: bundle.clone(),
                is_hidden,
                is_active,
                icon,
            },
        );
        let mut s = Self::shared().state.lock().expect("state lock");
        s.apps
            .entry(pid)
            .and_modify(|a| {
                a.state.localized_name = name.clone();
                a.state.bundle_identifier = bundle.clone();
                a.state.is_hidden = is_hidden;
                a.is_active = is_active;
            })
            .or_insert_with(|| alttab_core::window_state::TrackedApp {
                state: ApplicationState {
                    pid,
                    bundle_identifier: bundle,
                    localized_name: name,
                    is_hidden,
                },
                is_active,
            });
    }

    fn app_is_regular(pid: Pid) -> bool {
        NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
            .is_some_and(|a| a.activationPolicy() == NSApplicationActivationPolicy::Regular)
    }

    fn ensure_ax_observer(&self, pid: Pid) {
        if self.ax_observers.lock().expect("obs lock").contains_key(&pid) {
            return;
        }
        let Some(app_el) = AxElement::application(pid) else {
            return;
        };
        let mut obs: AxObserverRef = std::ptr::null();
        let err = unsafe { AXObserverCreate(pid, ax_observer_callback, &mut obs) };
        if err != K_AX_ERROR_SUCCESS || obs.is_null() {
            return;
        }
        let notifications = [
            "AXFocusedWindowChanged",
            "AXWindowMiniaturized",
            "AXWindowDeminiaturized",
            "AXTitleChanged",
            "AXUIElementDestroyed",
            "AXApplicationShown",
            "AXApplicationHidden",
        ];
        let mut healthy = false;
        for notif in notifications {
            let cf_n = CFString::from_str(notif);
            let res = unsafe {
                AXObserverAddNotification(obs, app_el.as_raw(), &*cf_n, (pid as isize) as *mut c_void)
            };
            if matches!(
                res,
                K_AX_ERROR_SUCCESS
                    | K_AX_ERROR_NOTIFICATION_ALREADY_REGISTERED
                    | K_AX_ERROR_NOTIFICATION_UNSUPPORTED
                    | K_AX_ERROR_NOT_IMPLEMENTED
            ) {
                healthy = true;
            }
        }
        if !healthy {
            unsafe { CFRelease(obs) };
            return;
        }
        let source = unsafe { AXObserverGetRunLoopSource(obs) };
        if !source.is_null() {
            let rl = BackgroundWork::shared().ax_semantics_thread.run_loop();
            unsafe {
                if let Some(modes) = kCFRunLoopCommonModes {
                    CFRunLoop::add_source(
                        rl,
                        Some(&*(source.cast::<objc2_core_foundation::CFRunLoopSource>())),
                        Some(modes),
                    );
                }
            }
        }
        self.ax_observers
            .lock()
            .expect("obs lock")
            .insert(pid, obs as usize);
        if let Some(pg) = self.process_generation(pid) {
            self.ax_health
                .lock()
                .expect("health lock")
                .entry(pid)
                .or_insert_with(|| AxProcessObserverHealth::new(pg));
        }
    }

    fn unsubscribe_observer(&self, pid: Pid) {
        if let Some(ptr) = self.ax_observers.lock().expect("obs lock").remove(&pid) {
            unsafe { CFRelease(ptr as *const c_void) };
        }
    }
}

#[derive(Clone)]
pub struct TrackedWindowView {
    pub id: String,
    pub wid: Option<WindowId>,
    pub pid: Pid,
    pub title: String,
    pub app_name: String,
    pub app_bundle_id: Option<String>,
    pub size: Option<Size>,
    pub position: Option<Point>,
    pub space_indexes: Vec<usize>,
    pub is_minimized: bool,
    pub is_fullscreen: bool,
    pub is_hidden: bool,
    pub is_windowless_app: bool,
    pub is_on_all_spaces: bool,
    pub is_tabbed: bool,
    pub last_focus_order: usize,
    pub creation_order: usize,
    pub thumbnail: Option<std::sync::Arc<CapturedImage>>,
    pub icon: Option<SendImage>,
    pub app_match_span: Option<std::ops::Range<usize>>,
    pub title_match_span: Option<std::ops::Range<usize>>,
}

unsafe extern "C" fn ws_notify_proc(
    event: u32,
    data: *mut c_void,
    data_length: isize,
    _context: *mut c_void,
    _cid: u32,
) {
    let at = system_uptime_secs();
    let Some(notif) = WsNotification::from_raw(event) else {
        return;
    };
    let mut w0: u32 = 0;
    let mut s0: u64 = 0;
    let mut w8: u32 = 0;
    unsafe {
        if !data.is_null() {
            if data_length >= 4 {
                std::ptr::copy_nonoverlapping(data.cast::<u8>(), (&mut w0 as *mut u32).cast::<u8>(), 4);
            }
            if data_length >= 8 {
                std::ptr::copy_nonoverlapping(data.cast::<u8>(), (&mut s0 as *mut u64).cast::<u8>(), 8);
            }
            if data_length >= 12 {
                std::ptr::copy_nonoverlapping(data.cast::<u8>().add(8), (&mut w8 as *mut u32).cast::<u8>(), 4);
            }
        }
    }
    let tracker = WindowTracker::shared();
    {
        let mut ingress = tracker.ws_ingress.lock().expect("ws ingress lock");
        ingress.append(WsIngressEvent {
            notification: notif,
            w0,
            space: s0,
            wid_in_space: w8,
            at,
        });
    }
    if !tracker.ingress_drain_scheduled.swap(true, Ordering::AcqRel) {
        dispatch_main_async(|| {
            let tracker = WindowTracker::shared();
            tracker.ingress_drain_scheduled.store(false, Ordering::Release);
            let drain = tracker.ws_ingress.lock().expect("ws ingress lock").drain();
            let in_transition = tracker.in_space_transition();
            for ev in drain.events {
                match ev.notification {
                    WsNotification::WindowCreated => tracker.discover_window(ev.w0),
                    WsNotification::WindowDestroyed => {
                        tracker.apply_reducer_input(ReducerInput::WindowDestroyed { wid: ev.w0 });
                    }
                    WsNotification::WindowMoved => {
                        tracker.apply_reducer_input(ReducerInput::WindowMovedOrResized {
                            wid: ev.w0,
                            resized: false,
                            in_space_transition: in_transition,
                        });
                    }
                    WsNotification::WindowResized => {
                        tracker.apply_reducer_input(ReducerInput::WindowMovedOrResized {
                            wid: ev.w0,
                            resized: true,
                            in_space_transition: in_transition,
                        });
                    }
                    WsNotification::WindowOrderedIn => {
                        tracker.apply_reducer_input(ReducerInput::WindowOrderedIn {
                            wid: ev.w0,
                            now: ev.at,
                            in_space_transition: in_transition,
                        });
                    }
                    WsNotification::WindowOrderedOut => {
                        tracker.apply_reducer_input(ReducerInput::WindowOrderedOut {
                            wid: ev.w0,
                            in_space_transition: in_transition,
                        });
                    }
                    WsNotification::SpaceCurrentChanged | WsNotification::ActiveSpaceChanged => {
                        tracker.mark_space_transition(0.8);
                        tracker.refresh_spaces_and_inventory();
                    }
                    WsNotification::WindowAddedToSpace => {
                        tracker.apply_reducer_input(ReducerInput::SpaceMembershipChanged {
                            wid: ev.wid_in_space,
                            space_id: ev.space,
                            added: true,
                            now: ev.at,
                            in_space_transition: in_transition,
                        });
                    }
                    WsNotification::WindowRemovedFromSpace => {
                        tracker.apply_reducer_input(ReducerInput::SpaceMembershipChanged {
                            wid: ev.wid_in_space,
                            space_id: ev.space,
                            added: false,
                            now: ev.at,
                            in_space_transition: in_transition,
                        });
                    }
                    WsNotification::WindowFocused => {
                        let pid = tracker
                            .state
                            .lock()
                            .expect("state lock")
                            .window(ev.w0)
                            .map(|w| w.pid)
                            .unwrap_or(0);
                        if pid > 0 {
                            tracker.handle_directed_attention(
                                DirectedAttentionKind::ClickActivation,
                                pid,
                                ev.w0,
                            );
                        }
                    }
                }
            }
        });
    }
}

unsafe extern "C" fn ax_observer_callback(
    _observer: AxObserverRef,
    element: AxUiElementRef,
    notification: *const CFString,
    refcon: *mut c_void,
) {
    if notification.is_null() {
        return;
    }
    let notif = unsafe { &*notification }.to_string();
    let pid = (refcon as isize) as Pid;
    let Some(el) = (unsafe { AxElement::from_unretained(element) }) else {
        return;
    };
    let tracker = WindowTracker::shared();
    match notif.as_str() {
        "AXFocusedWindowChanged" => {
            if let Ok(wid) = el.cg_window_id(pid) {
                tracker.handle_directed_attention(DirectedAttentionKind::ClickActivation, pid, wid);
            }
        }
        "AXTitleChanged" => {
            if let Ok(wid) = el.cg_window_id(pid) {
                tracker.read_title_and_tabs_async(wid, true);
            }
        }
        "AXWindowMiniaturized" | "AXWindowDeminiaturized" => {
            if let Ok(wid) = el.cg_window_id(pid) {
                tracker.apply_reducer_input(ReducerInput::WindowOrderedIn {
                    wid,
                    now: system_uptime_secs(),
                    in_space_transition: tracker.in_space_transition(),
                });
            }
        }
        "AXUIElementDestroyed" => {
            if let Ok(wid) = el.cg_window_id(pid) {
                tracker.apply_reducer_input(ReducerInput::AxElementEnded { wid });
            }
        }
        "AXApplicationHidden" => tracker.handle_app_hidden(pid, true),
        "AXApplicationShown" => tracker.handle_app_hidden(pid, false),
        _ => {}
    }
}

struct ManagedSpacesMap {
    all_space_ids: Vec<SpaceId>,
    space_to_index: HashMap<SpaceId, usize>,
    active_space_id: Option<SpaceId>,
}

fn read_managed_display_spaces() -> ManagedSpacesMap {
    let mut map = ManagedSpacesMap {
        all_space_ids: Vec::new(),
        space_to_index: HashMap::new(),
        active_space_id: None,
    };
    let cid = cgs_connection();
    let arr = unsafe { CGSCopyManagedDisplaySpaces(cid) };
    if arr.is_null() {
        return map;
    }
    let count = unsafe { CFArrayGetCount(arr) };
    let mut next_idx = 1usize;
    let spaces_key = CFString::from_str("Spaces");
    let id64_key = CFString::from_str("id64");
    let uuid_key = CFString::from_str("Display Identifier");

    for d in 0..count {
        let dict = unsafe { CFArrayGetValueAtIndex(arr, d) };
        if dict.is_null() {
            continue;
        }
        if map.active_space_id.is_none() {
            let uid_val =
                unsafe { CFDictionaryGetValue(dict, (&*uuid_key as *const CFString).cast()) };
            if !uid_val.is_null() {
                let sid = unsafe { CGSManagedDisplayGetCurrentSpace(cid, uid_val.cast()) };
                if sid != 0 {
                    map.active_space_id = Some(sid);
                }
            }
        }
        let spaces_val =
            unsafe { CFDictionaryGetValue(dict, (&*spaces_key as *const CFString).cast()) };
        if spaces_val.is_null() {
            continue;
        }
        let spaces_arr: *const objc2_core_foundation::CFArray = spaces_val.cast();
        let sc = unsafe { CFArrayGetCount(spaces_arr) };
        for s in 0..sc {
            let sp = unsafe { CFArrayGetValueAtIndex(spaces_arr, s) };
            if sp.is_null() {
                continue;
            }
            let id_val =
                unsafe { CFDictionaryGetValue(sp, (&*id64_key as *const CFString).cast()) };
            if id_val.is_null() {
                continue;
            }
            let mut id64: i64 = 0;
            if unsafe {
                CFNumberGetValue(
                    id_val,
                    CF_NUMBER_SINT64_TYPE,
                    (&mut id64 as *mut i64).cast(),
                )
            } && id64 > 0
            {
                let sid = id64 as SpaceId;
                map.all_space_ids.push(sid);
                map.space_to_index.entry(sid).or_insert_with(|| {
                    let cur = next_idx;
                    next_idx += 1;
                    cur
                });
            }
        }
    }
    unsafe { CFRelease(arr.cast()) };
    map
}

fn copy_windows_in_spaces(space_ids: &[SpaceId]) -> Vec<WindowId> {
    if space_ids.is_empty() {
        return vec![];
    }
    let nums: Vec<CFRetained<CFNumber>> =
        space_ids.iter().map(|&s| CFNumber::new_i64(s as i64)).collect();
    let ptrs: Vec<*const c_void> = nums
        .iter()
        .map(|n| (&**n as *const CFNumber).cast())
        .collect();
    let arr = unsafe {
        CFArrayCreate(
            kCFAllocatorDefault,
            ptrs.as_ptr(),
            ptrs.len() as isize,
            &kCFTypeArrayCallBacks,
        )
    };
    if arr.is_null() {
        return vec![];
    }
    let mut set_tags: isize = 0;
    let mut clear_tags: isize = 0;
    let opts = copy_windows_options::INVISIBLE_1
        | copy_windows_options::SCREEN_SAVER_LEVEL_1000
        | copy_windows_options::INVISIBLE_2;
    let res = unsafe {
        CGSCopyWindowsWithOptionsAndTags(
            cgs_connection(),
            0,
            arr,
            opts,
            &mut set_tags,
            &mut clear_tags,
        )
    };
    unsafe { CFRelease(arr.cast()) };
    if res.is_null() {
        return vec![];
    }
    let count = unsafe { CFArrayGetCount(res) };
    let mut wids = Vec::with_capacity(count as usize);
    for i in 0..count {
        let item = unsafe { CFArrayGetValueAtIndex(res, i) };
        if !item.is_null() {
            let mut val: i64 = 0;
            if unsafe {
                CFNumberGetValue(
                    item,
                    CF_NUMBER_SINT64_TYPE,
                    (&mut val as *mut i64).cast(),
                )
            } && val > 0
            {
                wids.push(val as WindowId);
            }
        }
    }
    unsafe { CFRelease(res.cast()) };
    wids
}

fn copy_spaces_for_windows(wids: &[WindowId]) -> HashMap<WindowId, Vec<SpaceId>> {
    let mut out = HashMap::new();
    for &wid in wids {
        let num = CFNumber::new_i64(wid as i64);
        let ptr: *const c_void = (&*num as *const CFNumber).cast();
        let arr = unsafe { CFArrayCreate(kCFAllocatorDefault, &ptr, 1, &kCFTypeArrayCallBacks) };
        if arr.is_null() {
            continue;
        }
        let sp_arr = unsafe { CGSCopySpacesForWindows(cgs_connection(), CgsSpaceMask::All as u32, arr) };
        unsafe { CFRelease(arr.cast()) };
        if sp_arr.is_null() {
            continue;
        }
        let sc = unsafe { CFArrayGetCount(sp_arr) };
        let mut sids = Vec::with_capacity(sc as usize);
        for i in 0..sc {
            let item = unsafe { CFArrayGetValueAtIndex(sp_arr, i) };
            let mut sid: i64 = 0;
            if !item.is_null()
                && unsafe {
                    CFNumberGetValue(
                        item,
                        CF_NUMBER_SINT64_TYPE,
                        (&mut sid as *mut i64).cast(),
                    )
                }
                && sid > 0
            {
                sids.push(sid as SpaceId);
            }
        }
        unsafe { CFRelease(sp_arr.cast()) };
        if !sids.is_empty() {
            out.insert(wid, sids);
        }
    }
    out
}

pub fn query_ws_windows(wids: &[WindowId]) -> Vec<WsRawWindow> {
    if wids.is_empty() {
        return vec![];
    }
    let nums: Vec<CFRetained<CFNumber>> = wids.iter().map(|&w| CFNumber::new_i64(w as i64)).collect();
    let ptrs: Vec<*const c_void> = nums
        .iter()
        .map(|n| (&**n as *const CFNumber).cast())
        .collect();
    let arr = unsafe {
        CFArrayCreate(
            kCFAllocatorDefault,
            ptrs.as_ptr(),
            ptrs.len() as isize,
            &kCFTypeArrayCallBacks,
        )
    };
    if arr.is_null() {
        return vec![];
    }
    let query = unsafe { SLSWindowQueryWindows(cgs_connection(), arr, SLS_WINDOW_QUERY_TITLES) };
    unsafe { CFRelease(arr.cast()) };
    if query.is_null() {
        return vec![];
    }
    let iter = unsafe { SLSWindowQueryResultCopyWindows(query) };
    unsafe { CFRelease(query) };
    if iter.is_null() {
        return vec![];
    }
    let mut rows = Vec::new();
    while unsafe { SLSWindowIteratorAdvance(iter) } {
        let wid = unsafe { SLSWindowIteratorGetWindowID(iter) };
        let parent_wid = unsafe { SLSWindowIteratorGetParentID(iter) };
        let pid = unsafe { SLSWindowIteratorGetPID(iter) };
        let level = unsafe { SLSWindowIteratorGetLevel(iter) };
        let alpha = unsafe { SLSWindowIteratorGetAlpha(iter) };
        let attributes = unsafe { SLSWindowIteratorGetAttributes(iter) };
        let tags = unsafe { SLSWindowIteratorGetTags(iter) };
        let space_type_mask = unsafe { SLSWindowIteratorGetSpaceTypeMask(iter) };
        let cg_rect = sls_window_iterator_get_bounds(iter);
        let bounds = Rect::new(
            cg_rect.origin.x,
            cg_rect.origin.y,
            cg_rect.size.width,
            cg_rect.size.height,
        );
        let title = unsafe {
            let t = SLSWindowIteratorCopyTitle(iter);
            if t.is_null() {
                String::new()
            } else {
                let s = (&*t).to_string();
                CFRelease(t.cast());
                s
            }
        };
        rows.push(WsRawWindow {
            wid,
            parent_wid,
            pid,
            level,
            alpha,
            attributes,
            tags,
            space_type_mask,
            bounds,
            title,
        });
    }
    unsafe { CFRelease(iter) };
    rows
}

fn collect_mission_control_surfaces() -> Vec<OverlaySurface> {
    let mut out = Vec::new();
    let Some(list) = CGWindowListCopyWindowInfo(CGWindowListOption::OptionOnScreenOnly, 0) else {
        return out;
    };
    let arr: *const objc2_core_foundation::CFArray = &*list;
    let count = unsafe { CFArrayGetCount(arr) };
    for i in 0..count {
        let d = unsafe { CFArrayGetValueAtIndex(arr, i) };
        if d.is_null() {
            continue;
        }
        let owner_val = unsafe { CFDictionaryGetValue(d, kCGWindowOwnerName.cast()) };
        let owner_name = (!owner_val.is_null())
            .then(|| unsafe { &*(owner_val.cast::<CFString>()) }.to_string());
        let layer_val = unsafe { CFDictionaryGetValue(d, kCGWindowLayer.cast()) };
        let mut layer_val_i64: i64 = 0;
        let layer = (!layer_val.is_null()
            && unsafe {
                CFNumberGetValue(
                    layer_val,
                    CF_NUMBER_SINT64_TYPE,
                    (&mut layer_val_i64 as *mut i64).cast(),
                )
            })
        .then_some(layer_val_i64);
        let bounds_val = unsafe { CFDictionaryGetValue(d, kCGWindowBounds.cast()) };
        let mut cg_r = CGRect::ZERO;
        let bounds = (!bounds_val.is_null()
            && unsafe { CGRectMakeWithDictionaryRepresentation(bounds_val, &mut cg_r) })
        .then(|| Rect::new(cg_r.origin.x, cg_r.origin.y, cg_r.size.width, cg_r.size.height));
        out.push(OverlaySurface {
            owner_name,
            layer,
            bounds,
        });
    }
    out
}

fn snapshot_surfaces_for_focus_outcome() -> Vec<WindowSurface> {
    let mut out = Vec::new();
    let Some(list) = CGWindowListCopyWindowInfo(CGWindowListOption::OptionOnScreenOnly, 0) else {
        return out;
    };
    let arr: *const objc2_core_foundation::CFArray = &*list;
    let count = unsafe { CFArrayGetCount(arr) };
    for i in 0..count {
        let d = unsafe { CFArrayGetValueAtIndex(arr, i) };
        if d.is_null() {
            continue;
        }
        let num_val = unsafe { CFDictionaryGetValue(d, kCGWindowNumber.cast()) };
        let pid_val = unsafe { CFDictionaryGetValue(d, kCGWindowOwnerPID.cast()) };
        let layer_val = unsafe { CFDictionaryGetValue(d, kCGWindowLayer.cast()) };
        let alpha_val = unsafe { CFDictionaryGetValue(d, kCGWindowAlpha.cast()) };
        let bounds_val = unsafe { CFDictionaryGetValue(d, kCGWindowBounds.cast()) };
        let mut wid_i: i64 = 0;
        let mut pid_i: i64 = 0;
        let mut layer_i: i64 = 0;
        let mut alpha_d: f64 = 1.0;
        let mut cg_r = CGRect::ZERO;
        unsafe {
            if num_val.is_null()
                || !CFNumberGetValue(num_val, CF_NUMBER_SINT64_TYPE, (&mut wid_i as *mut i64).cast())
            {
                continue;
            }
            if pid_val.is_null()
                || !CFNumberGetValue(pid_val, CF_NUMBER_SINT64_TYPE, (&mut pid_i as *mut i64).cast())
            {
                continue;
            }
            if !layer_val.is_null() {
                CFNumberGetValue(layer_val, CF_NUMBER_SINT64_TYPE, (&mut layer_i as *mut i64).cast());
            }
            if !alpha_val.is_null() {
                CFNumberGetValue(alpha_val, CF_NUMBER_DOUBLE_TYPE, (&mut alpha_d as *mut f64).cast());
            }
            if bounds_val.is_null() || !CGRectMakeWithDictionaryRepresentation(bounds_val, &mut cg_r) {
                continue;
            }
        }
        out.push(WindowSurface {
            wid: wid_i as WindowId,
            pid: pid_i as Pid,
            layer: layer_i as i32,
            bounds: Rect::new(cg_r.origin.x, cg_r.origin.y, cg_r.size.width, cg_r.size.height),
            alpha: alpha_d,
        });
    }
    out
}
