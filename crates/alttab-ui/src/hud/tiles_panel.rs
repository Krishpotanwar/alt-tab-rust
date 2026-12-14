//! Switcher HUD panel (`TilesPanel`), pooled grid layout controller, `NSSearchField` live
//! filtering, keyboard/gesture/cursor action dispatch, and `DragAndDropResolver` URL drops.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{OnceLock, atomic::{AtomicBool, Ordering}};
use std::time::Duration;

use alttab_core::appearance::{AppearanceModel, ResolvedTheme};
use alttab_core::input::{DragAndDropResolver, SearchMode, SearchModeResolver};
use alttab_core::layout::{GridCell, GridMetrics, LayoutPlan, SwitcherGridNavigation, TilePool, TileSource};
use alttab_core::preferences::{
    AppearanceStylePreference, CursorFollowFocus, ShortcutBinding, ShortcutStylePreference,
};
use alttab_core::selection::{SelectionDecision, SelectionInputs, SelectionResolver, SelectionWindow};
use alttab_core::types::{carbon_mods, key_codes, Direction, Point, Rect, Size};
use alttab_core::ws::mission_control::MissionControlGesture;
use alttab_macos::input_devices::{InputAction, InputDevices};
use alttab_macos::permissions::SystemPermissions;
use alttab_macos::preferences_store::PreferencesStore;
use alttab_macos::schedulers::dispatch_main_async;
use alttab_macos::screens::{is_macos_26_or_newer, preferred_screen, ScreenInfo};
use alttab_macos::window_discovery::{TrackedWindowView, WindowTracker};
use objc2::rc::Retained;
use objc2::runtime::{Bool, ProtocolObject};
use objc2::{define_class, msg_send, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameVibrantDark,
    NSAppearanceNameVibrantLight, NSBackingStoreType, NSColor, NSControlTextEditingDelegate,
    NSDragOperation, NSDraggingDestination, NSDraggingInfo, NSEvent, NSPanel, NSPasteboard,
    NSPasteboardTypeFileURL, NSPasteboardTypeURL, NSPopUpMenuWindowLevel, NSRunningApplication,
    NSScrollView, NSSearchField, NSSearchFieldDelegate, NSTextField, NSTextFieldDelegate,
    NSURLNSPasteboardSupport, NSView, NSWindowCollectionBehavior, NSWindowStyleMask, NSWorkspace,
    NSWorkspaceOpenConfiguration,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSArray, NSNotification, NSObjectProtocol, NSString, NSURL};

use super::background_view::{EffectViewKind, LiquidGlass, PanelBackdrop};
use super::preview_panel::PreviewPanel;
use super::tile_view::{TileActionHit, TileUpdateParams, TileView};
use crate::l10n::L10n;
use crate::menubar::MenubarController;
use crate::secondary::permissions_window::PermissionsWindow;

#[derive(Default)]
pub struct TilesPanelIvars;

define_class!(
    #[unsafe(super(NSPanel))]
    #[thread_kind = MainThreadOnly]
    #[ivars = TilesPanelIvars]
    pub struct TilesPanel;

    impl TilesPanel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key_window(&self) -> Bool {
            Bool::YES
        }
    }
);

#[derive(Default)]
pub struct FlippedDocViewIvars;

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = FlippedDocViewIvars]
    pub struct FlippedDocumentView;

    impl FlippedDocumentView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }
    }

    unsafe impl NSObjectProtocol for FlippedDocumentView {}

    unsafe impl NSDraggingDestination for FlippedDocumentView {
        #[unsafe(method(draggingEntered:))]
        fn dragging_entered(&self, sender: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            if let Some(mtm) = MainThreadMarker::new() {
                SwitcherController::shared(mtm).handle_drag_hover(
                    sender.draggingLocation(),
                    &sender.draggingPasteboard(),
                )
            } else {
                NSDragOperation::None
            }
        }

        #[unsafe(method(draggingUpdated:))]
        fn dragging_updated(&self, sender: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            if let Some(mtm) = MainThreadMarker::new() {
                SwitcherController::shared(mtm).handle_drag_hover(
                    sender.draggingLocation(),
                    &sender.draggingPasteboard(),
                )
            } else {
                NSDragOperation::None
            }
        }

        #[unsafe(method(draggingExited:))]
        fn dragging_exited(&self, _sender: Option<&ProtocolObject<dyn NSDraggingInfo>>) {
            if let Some(mtm) = MainThreadMarker::new() {
                SwitcherController::shared(mtm).clear_drag_hover();
            }
        }

        #[unsafe(method(prepareForDragOperation:))]
        fn prepare_for_drag_operation(&self, _sender: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
            true
        }

        #[unsafe(method(performDragOperation:))]
        fn perform_drag_operation(&self, sender: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
            if let Some(mtm) = MainThreadMarker::new() {
                SwitcherController::shared(mtm).perform_drag_drop(
                    sender.draggingLocation(),
                    &sender.draggingPasteboard(),
                )
            } else {
                false
            }
        }
    }
);

#[derive(Default)]
pub struct SearchFieldDelegateIvars;

define_class!(
    #[unsafe(super(objc2_foundation::NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = SearchFieldDelegateIvars]
    pub struct SearchFieldDelegate;

    unsafe impl NSObjectProtocol for SearchFieldDelegate {}

    unsafe impl NSControlTextEditingDelegate for SearchFieldDelegate {
        #[unsafe(method(controlTextDidChange:))]
        fn control_text_did_change(&self, _obj: &NSNotification) {
            if let Some(mtm) = MainThreadMarker::new() {
                SwitcherController::shared(mtm).on_search_field_text_changed();
            }
        }
    }

    unsafe impl NSTextFieldDelegate for SearchFieldDelegate {}

    unsafe impl NSSearchFieldDelegate for SearchFieldDelegate {}
);

struct SessionState {
    active: bool,
    shortcut_index: usize,
    force_do_nothing_on_release: bool,
    search_mode: SearchMode,
    search_query: String,
    items: Vec<TrackedWindowView>,
    selected_index: usize,
    selected_target: Option<String>,
    hovered_index: Option<usize>,
    user_picked_selection: bool,
    visible_count_at_summon: usize,
    restore_default_on_search_clear: bool,
    best_match_on_search_change: bool,
    grid_nav: SwitcherGridNavigation,
    show_generation: u64,
    high_water_height: f64,
    frozen_top_center: Option<Point>,
}

impl Default for SessionState {
    fn default() -> Self {
        Self {
            active: false,
            shortcut_index: 0,
            force_do_nothing_on_release: false,
            search_mode: SearchMode::Off,
            search_query: String::new(),
            items: Vec::new(),
            selected_index: 0,
            selected_target: None,
            hovered_index: None,
            user_picked_selection: false,
            visible_count_at_summon: 0,
            restore_default_on_search_clear: false,
            best_match_on_search_change: false,
            grid_nav: SwitcherGridNavigation::default(),
            show_generation: 0,
            high_water_height: 0.0,
            frozen_top_center: None,
        }
    }
}

/// Main-thread owner of the Switcher HUD panel, tile pool, preview panel, and session state machine.
pub struct SwitcherController {
    mtm: MainThreadMarker,
    panel: Retained<TilesPanel>,
    preview: Retained<PreviewPanel>,
    scroll_view: Retained<NSScrollView>,
    doc_view: Retained<FlippedDocumentView>,
    search_field: Retained<NSSearchField>,
    _search_delegate: Retained<SearchFieldDelegate>,
    empty_label: Retained<NSTextField>,
    backdrops: RefCell<HashMap<EffectViewKind, PanelBackdrop>>,
    active_kind: RefCell<EffectViewKind>,
    tile_pool: RefCell<Vec<Retained<TileView>>>,
    session: RefCell<SessionState>,
    delayed_show_armed: AtomicBool,
}

static SHARED_INIT: OnceLock<usize> = OnceLock::new();

impl SwitcherController {
    pub fn shared(mtm: MainThreadMarker) -> &'static Self {
        let ptr = *SHARED_INIT.get_or_init(|| {
            let boxed = Box::new(Self::build(mtm));
            Box::into_raw(boxed) as usize
        });
        unsafe { &*(ptr as *const SwitcherController) }
    }

    fn build(mtm: MainThreadMarker) -> Self {
        let panel_alloc = TilesPanel::alloc(mtm).set_ivars(TilesPanelIvars);
        let panel: Retained<TilesPanel> = unsafe {
            msg_send![
                super(panel_alloc),
                initWithContentRect: CGRect::ZERO,
                styleMask: NSWindowStyleMask::NonactivatingPanel,
                backing: NSBackingStoreType::Buffered,
                defer: false
            ]
        };
        panel.setLevel(NSPopUpMenuWindowLevel);
        panel.setOpaque(false);
        panel.setBackgroundColor(Some(&NSColor::clearColor()));
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary,
        );
        panel.setHidesOnDeactivate(false);

        let kind = LiquidGlass::required_kind(
            PreferencesStore::shared()
                .snapshot()
                .effective_appearance_style(0),
        );
        let backdrop = PanelBackdrop::new(kind, mtm);
        let scroll_view = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), CGRect::ZERO);
        scroll_view.setDrawsBackground(false);
        scroll_view.setHasVerticalScroller(true);
        scroll_view.setHasHorizontalScroller(false);
        scroll_view.setAutohidesScrollers(true);

        let doc_alloc = FlippedDocumentView::alloc(mtm).set_ivars(FlippedDocViewIvars);
        let doc_view: Retained<FlippedDocumentView> =
            unsafe { msg_send![super(doc_alloc), initWithFrame: CGRect::ZERO] };
        doc_view.registerForDraggedTypes(&NSArray::from_slice(&[
            unsafe { NSPasteboardTypeFileURL },
            unsafe { NSPasteboardTypeURL },
        ]));
        scroll_view.setDocumentView(Some(&doc_view));

        let search_field = NSSearchField::initWithFrame(
            NSSearchField::alloc(mtm),
            CGRect::new(CGPoint::ZERO, CGSize::new(320.0, 28.0)),
        );
        let search_delegate = unsafe {
            let alloc = SearchFieldDelegate::alloc(mtm).set_ivars(SearchFieldDelegateIvars);
            let del: Retained<SearchFieldDelegate> = msg_send![super(alloc), init];
            del
        };
        unsafe {
            search_field.setDelegate(Some(objc2::runtime::ProtocolObject::from_ref(&*search_delegate)));
        }
        search_field.setPlaceholderString(Some(&NSString::from_str(&L10n::tr("Search"))));
        search_field.setHidden(true);
        search_field.setEditable(false);

        let empty_label =
            NSTextField::labelWithString(&NSString::from_str(&L10n::tr("No Window")), mtm);
        empty_label.setHidden(true);

        backdrop.host_view().addSubview(&scroll_view);
        backdrop.host_view().addSubview(&search_field);
        backdrop.host_view().addSubview(&empty_label);
        panel.setContentView(Some(backdrop.root_view()));

        let mut backdrops = HashMap::new();
        backdrops.insert(kind, backdrop);

        let preview = PreviewPanel::new(mtm);

        Self {
            mtm,
            panel,
            preview,
            scroll_view,
            doc_view,
            search_field,
            _search_delegate: search_delegate,
            empty_label,
            backdrops: RefCell::new(backdrops),
            active_kind: RefCell::new(kind),
            tile_pool: RefCell::new(Vec::new()),
            session: RefCell::new(SessionState::default()),
            delayed_show_armed: AtomicBool::new(false),
        }
    }

    pub fn install_input_and_tracker_hooks(&'static self) {
        WindowTracker::shared().set_ui_refresh_callback(|| {
            dispatch_main_async(|| {
                if let Some(mtm) = MainThreadMarker::new() {
                    let ctrl = SwitcherController::shared(mtm);
                    if ctrl.is_active() {
                        ctrl.refresh_open_ui(false);
                    }
                }
            });
        });

        InputDevices::shared().start(|action| {
            dispatch_main_async(move || {
                if let Some(mtm) = MainThreadMarker::new() {
                    SwitcherController::shared(mtm).handle_input_action(action);
                }
            });
        });

        SystemPermissions::set_status_changed_callback(|| {
            if let Some(mtm) = MainThreadMarker::new() {
                PermissionsWindow::refresh_if_created(mtm);
                MenubarController::refresh_permission_callout_if_created(mtm);
            }
        });
    }

    pub fn is_active(&self) -> bool {
        self.session.borrow().active
    }

    pub fn handle_cli_command(&self, raw: &str) -> String {
        if raw == "--list" {
            return WindowTracker::shared().cli_list_json(false);
        }
        if raw == "--detailed-list" {
            return WindowTracker::shared().cli_list_json(true);
        }
        if raw == "--hide" {
            self.hide_ui(false);
            return "\"noOutput\"".to_string();
        }
        if let Some(idx_str) = raw.strip_prefix("--show=") {
            if let Ok(idx) = idx_str.parse::<usize>() {
                self.summon_or_cycle(idx, false, false, true);
                return "\"noOutput\"".to_string();
            }
            return "\"error\"".to_string();
        }
        if let Some(wid_str) = raw.strip_prefix("--focus=") {
            if let Ok(wid) = wid_str.parse::<u32>()
                && WindowTracker::shared().focus_by_wid_for_cli(wid)
            {
                return "\"noOutput\"".to_string();
            }
            return "\"error\"".to_string();
        }
        if let Some(n_str) = raw.strip_prefix("--focusUsingLastFocusOrder=") {
            if let Ok(n) = n_str.parse::<usize>()
                && WindowTracker::shared().focus_by_last_focus_order_for_cli(n)
            {
                return "\"noOutput\"".to_string();
            }
            return "\"error\"".to_string();
        }
        "\"error\"".to_string()
    }

    pub fn handle_input_action(&self, action: InputAction) {
        match action {
            InputAction::SummonOrCycle {
                shortcut_index,
                backwards,
                hold_already_released,
            } => {
                self.summon_or_cycle(shortcut_index, backwards, hold_already_released, false);
            }
            InputAction::HoldModifiersChanged {
                modifiers_carbon, ..
            } => {
                self.on_modifiers_changed(modifiers_carbon);
            }
            InputAction::KeyDownInSession {
                key_code,
                modifiers_carbon,
                ..
            } => {
                self.on_key_down_in_session(key_code, modifiers_carbon);
            }
            InputAction::GestureTriggered { shortcut_index } => {
                self.summon_or_cycle(shortcut_index, false, false, false);
            }
            InputAction::GestureNavigate { direction } => {
                self.cycle_selection(direction, false);
            }
            InputAction::GestureReleased => {
                let s = self.session.borrow();
                if s.active
                    && !s.force_do_nothing_on_release
                    && PreferencesStore::shared()
                        .snapshot()
                        .effective_shortcut_style(s.shortcut_index)
                        == ShortcutStylePreference::FocusOnRelease
                {
                    drop(s);
                    self.focus_selected_and_hide();
                }
            }
            InputAction::HoverMoved {
                screen_point_cocoa,
            } => {
                if self.is_active() && PreferencesStore::shared().snapshot().mouse_hover_enabled {
                    self.update_hover_at_screen_point(screen_point_cocoa);
                }
            }
            InputAction::MouseDownInsideUi {
                screen_point_cocoa,
            } => {
                if self.is_active() {
                    self.update_hover_at_screen_point(screen_point_cocoa);
                }
            }
            InputAction::MouseUpInsideUi {
                screen_point_cocoa,
            } => {
                self.on_mouse_up(screen_point_cocoa);
            }
            InputAction::RightClickAt {
                screen_point_cocoa,
            } => {
                self.on_right_click(screen_point_cocoa);
            }
            InputAction::MiddleClickAt {
                screen_point_cocoa,
            } => {
                self.on_middle_click(screen_point_cocoa);
            }
        }
    }

    pub fn summon_or_cycle(
        &self,
        shortcut_index: usize,
        backwards: bool,
        hold_already_released: bool,
        force_stay_open: bool,
    ) {
        if WindowTracker::shared().mission_control_gesture() == MissionControlGesture::MissionControl
            || WindowTracker::shared().mission_control_gesture() == MissionControlGesture::AppExpose
        {
            return;
        }
        let already_active = self.session.borrow().active;
        if already_active {
            let dir = if backwards {
                Direction::Leading
            } else {
                Direction::Trailing
            };
            self.cycle_selection(dir, true);
            return;
        }

        let prefs = PreferencesStore::shared().snapshot();
        let style = prefs.effective_shortcut_style(shortcut_index);
        let start_search = style == ShortcutStylePreference::SearchOnRelease;
        let mouse_pt = NSEvent::mouseLocation();
        let screen = preferred_screen(
            self.mtm,
            prefs.show_on_screen,
            Some(Point::new(mouse_pt.x, mouse_pt.y)),
        );
        let screen_bounds = screen.as_ref().map(|s| s.frame);
        let items = WindowTracker::shared().filtered_and_sorted_windows(
            shortcut_index,
            "",
            screen_bounds,
            &prefs,
        );
        if items.is_empty() && !start_search {
            return;
        }

        {
            let mut s = self.session.borrow_mut();
            s.active = true;
            s.shortcut_index = shortcut_index;
            s.force_do_nothing_on_release = force_stay_open;
            s.search_mode = SearchModeResolver::start_mode(start_search);
            s.search_query.clear();
            s.items = items;
            s.visible_count_at_summon = s.items.len();
            s.user_picked_selection = false;
            s.hovered_index = None;
            s.selected_target = None;
            s.frozen_top_center = None;
            s.high_water_height = 0.0;
            s.show_generation = s.show_generation.wrapping_add(1);
        }

        InputDevices::shared().set_session_active(true);
        WindowTracker::shared().set_switcher_open(true);
        self.reconcile_selection();

        if hold_already_released
            && !force_stay_open
            && style == ShortcutStylePreference::FocusOnRelease
        {
            self.focus_selected_and_hide();
            return;
        }

        let delay_ms = if force_stay_open || start_search {
            0
        } else {
            prefs.window_display_delay_ms
        };
        if delay_ms == 0 {
            self.present_panel(screen.as_ref());
        } else {
            let gen_id = self.session.borrow().show_generation;
            self.delayed_show_armed.store(true, Ordering::Release);
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(delay_ms));
                dispatch_main_async(move || {
                    if let Some(mtm) = MainThreadMarker::new() {
                        let ctrl = SwitcherController::shared(mtm);
                        if ctrl.session.borrow().active
                            && ctrl.session.borrow().show_generation == gen_id
                        {
                            let p = PreferencesStore::shared().snapshot();
                            let pt = NSEvent::mouseLocation();
                            let scr = preferred_screen(mtm, p.show_on_screen, Some(Point::new(pt.x, pt.y)));
                            ctrl.present_panel(scr.as_ref());
                        }
                    }
                });
            });
        }
    }

    pub fn refresh_open_ui(&self, best_match_on_search: bool) {
        let (shortcut_index, query) = {
            let s = self.session.borrow();
            if !s.active {
                return;
            }
            (s.shortcut_index, s.search_query.clone())
        };
        let prefs = PreferencesStore::shared().snapshot();
        let mouse_pt = NSEvent::mouseLocation();
        let screen = preferred_screen(
            self.mtm,
            prefs.show_on_screen,
            Some(Point::new(mouse_pt.x, mouse_pt.y)),
        );
        let items = WindowTracker::shared().filtered_and_sorted_windows(
            shortcut_index,
            &query,
            screen.as_ref().map(|sc| sc.frame),
            &prefs,
        );
        {
            let mut s = self.session.borrow_mut();
            s.items = items;
            s.best_match_on_search_change = best_match_on_search;
        }
        self.reconcile_selection();
        if self.panel.isVisible() {
            self.present_panel(screen.as_ref());
        }
    }

    fn present_panel(&self, screen_opt: Option<&ScreenInfo>) {
        self.delayed_show_armed.store(false, Ordering::Release);
        let prefs = PreferencesStore::shared().snapshot();
        let shortcut_idx = self.session.borrow().shortcut_index;
        let style = prefs.effective_appearance_style(shortcut_idx);
        let size_pref = AppearanceModel::effective_search_on_release_size(
            prefs.effective_appearance_size(shortcut_idx),
            prefs.effective_shortcut_style(shortcut_idx),
        );
        let theme_pref = prefs.effective_appearance_theme(shortcut_idx);
        let system_dark = is_system_dark(self.mtm);
        let screen_metrics = screen_opt
            .map(|s| s.metrics())
            .unwrap_or(alttab_core::appearance::ScreenMetrics {
                frame_width: 1512.0,
                frame_height: 982.0,
                physical_width_mm: Some(311.0),
                is_horizontal: true,
            });
        let mut spec = AppearanceModel::compute(
            style,
            size_pref,
            theme_pref,
            system_dark,
            screen_metrics,
            is_macos_26_or_newer(),
            LiquidGlass::can_use_private_look(),
        );
        spec.hide_thumbnails |= prefs.hide_thumbnails;

        let kind = LiquidGlass::required_kind(style);
        self.ensure_backdrop_kind(kind, &spec);
        self.panel.setHasShadow(spec.enable_panel_shadow);
        let ns_app_name = if spec.theme == ResolvedTheme::Dark {
            unsafe { NSAppearanceNameVibrantDark }
        } else {
            unsafe { NSAppearanceNameVibrantLight }
        };
        self.panel
            .setAppearance(NSAppearance::appearanceNamed(ns_app_name).as_deref());

        let (items_len, search_mode, sel_idx, hov_idx) = {
            let s = self.session.borrow();
            (s.items.len(), s.search_mode, s.selected_index, s.hovered_index)
        };

        let mut pool = self.tile_pool.borrow_mut();
        let to_add = TilePool::tiles_to_add(pool.len(), items_len, true);
        for _ in 0..to_add {
            let tv = TileView::new(self.mtm);
            self.doc_view.addSubview(&tv);
            pool.push(tv);
        }

        let scr_w = screen_metrics.frame_width;
        let scr_h = screen_metrics.frame_height;
        let width_max = (scr_w * spec.max_width_on_screen).round();
        let height_max = (scr_h * spec.max_height_on_screen).round();
        let row_h = (height_max / spec.rows_count).round();
        let min_tile_w = (scr_w * spec.window_min_width_in_row).round();
        let max_tile_w = (scr_w * spec.window_max_width_in_row).round();

        let (sources, grid_metrics) = {
            let s = self.session.borrow();
            let thumb_limit_h = (row_h - spec.edge_insets_size * 2.0 - spec.icon_size - spec.intra_cell_padding).max(24.0);
            let thumb_limit_w = (max_tile_w - spec.edge_insets_size * 2.0).max(24.0);
            let tile_height = if spec.hide_thumbnails {
                if style == AppearanceStylePreference::AppIcons {
                    spec.icon_size + spec.edge_insets_size * 2.0 + spec.font_height + 10.0
                } else {
                    spec.icon_size.max(spec.font_height + 4.0) + spec.edge_insets_size * 2.0
                }
            } else {
                row_h.max(60.0)
            };
            let sources: Vec<TileSource> = s
                .items
                .iter()
                .map(|w| TileSource {
                    size: if spec.hide_thumbnails {
                        Some(Size::new(spec.icon_size, spec.icon_size))
                    } else {
                        w.size.or(Some(Size::new(160.0, 100.0)))
                    },
                    is_icon: spec.hide_thumbnails || w.is_windowless_app,
                })
                .collect();
            let metrics = GridMetrics {
                thumbnail_limit: Size::new(thumb_limit_w, thumb_limit_h),
                min_tile_width: min_tile_w.min(max_tile_w),
                fixed_content_width: if style == AppearanceStylePreference::Titles {
                    Some(max_tile_w - spec.edge_insets_size * 2.0)
                } else if style == AppearanceStylePreference::AppIcons {
                    Some(spec.icon_size + 24.0)
                } else {
                    None
                },
                horizontal_insets: spec.edge_insets_size * 2.0,
                tile_height,
                width_max,
                padding: spec.inter_cell_padding,
                is_left_to_right: L10n::is_left_to_right(),
                search_visible: SearchModeResolver::is_field_editable(search_mode),
            };
            (sources, metrics)
        };

        let plan = LayoutPlan::new(sources, grid_metrics);
        let search_extra_h = if SearchModeResolver::is_field_editable(search_mode) {
            38.0
        } else {
            0.0
        };

        let content_h = plan.layout.max_y.min(height_max);
        let panel_w = plan.viewport_width + spec.window_padding * 2.0;
        let panel_h = content_h + spec.window_padding * 2.0 + search_extra_h;

        let doc_rect = CGRect::new(
            CGPoint::ZERO,
            CGSize::new(plan.viewport_width, plan.layout.max_y),
        );
        self.doc_view.setFrame(doc_rect);
        self.scroll_view.setFrame(CGRect::new(
            CGPoint::new(spec.window_padding, spec.window_padding + search_extra_h),
            CGSize::new(plan.viewport_width, content_h),
        ));

        if SearchModeResolver::is_field_editable(search_mode) {
            self.search_field.setHidden(false);
            self.search_field.setEditable(true);
            self.search_field.setFrame(CGRect::new(
                CGPoint::new(spec.window_padding, spec.window_padding),
                CGSize::new(plan.viewport_width.max(180.0), 28.0),
            ));
        } else {
            self.search_field.setHidden(true);
        }

        let s = self.session.borrow();
        let mut grid_rows = Vec::with_capacity(plan.layout.rows.len());
        for row in &plan.layout.rows {
            let mut cells = Vec::with_capacity(row.len());
            for &idx in row {
                let w = &s.items[idx];
                let min_x = plan.layout.origins[idx].x;
                let max_x = min_x + plan.widths[idx];
                cells.push(GridCell {
                    id: w.id.clone(),
                    min_x,
                    max_x,
                });
            }
            grid_rows.push(cells);
        }

        for (i, item) in s.items.iter().enumerate() {
            let tv = &pool[i];
            tv.setHidden(false);
            let origin = plan.layout.origins[i];
            let tile_w = plan.widths[i];
            let tile_frame = CGRect::new(
                CGPoint::new(origin.x, origin.y),
                CGSize::new(tile_w, plan.metrics.tile_height),
            );
            let ts = plan.thumbnail_sizes[i];
            tv.update(&TileUpdateParams {
                item,
                frame: tile_frame,
                thumb_size: CGSize::new(ts.width, ts.height),
                spec: &spec,
                show_titles: prefs.show_titles,
                truncation: prefs.title_truncation,
                hide_space: prefs.hide_space_number_labels,
                hide_status: prefs.hide_status_icons,
                hide_circles: prefs.hide_colored_circles,
                selected: i == sel_idx,
                hovered: hov_idx == Some(i),
            });
        }
        if sel_idx < s.items.len() {
            let origin = plan.layout.origins[sel_idx];
            let tile_w = plan.widths[sel_idx];
            self.doc_view.scrollRectToVisible(CGRect::new(
                CGPoint::new(origin.x, origin.y),
                CGSize::new(tile_w, plan.metrics.tile_height),
            ));
        }
        for tv in pool.iter().skip(s.items.len()) {
            tv.setHidden(true);
        }
        self.empty_label.setHidden(!s.items.is_empty());
        if s.items.is_empty() {
            self.empty_label.setFrame(CGRect::new(
                CGPoint::new(spec.window_padding + 12.0, spec.window_padding + search_extra_h + 12.0),
                CGSize::new((panel_w - spec.window_padding * 2.0).max(120.0), 22.0),
            ));
        }
        drop(s);
        {
            let mut s = self.session.borrow_mut();
            s.grid_nav = SwitcherGridNavigation {
                rows: grid_rows,
                middle_x: plan.viewport_width / 2.0,
                left_to_right: L10n::is_left_to_right(),
            };
        }

        let vis_frame = screen_opt.map_or(
            Rect::new(0.0, 0.0, scr_w, scr_h),
            |sc| sc.visible_frame,
        );
        let origin = {
            let mut s = self.session.borrow_mut();
            if SearchModeResolver::is_field_editable(search_mode) {
                if panel_h > s.high_water_height {
                    s.high_water_height = panel_h;
                    let orig = Point::new(
                        vis_frame.origin.x + (vis_frame.size.width - panel_w) / 2.0,
                        vis_frame.origin.y + (vis_frame.size.height - panel_h) / 2.0,
                    );
                    s.frozen_top_center = Some(Point::new(orig.x + panel_w * 0.5, orig.y + panel_h));
                    orig
                } else if let Some(tc) = s.frozen_top_center {
                    Point::new(tc.x - panel_w * 0.5, tc.y - panel_h)
                } else {
                    Point::new(
                        vis_frame.origin.x + (vis_frame.size.width - panel_w) / 2.0,
                        vis_frame.origin.y + (vis_frame.size.height - panel_h) / 2.0,
                    )
                }
            } else {
                Point::new(
                    vis_frame.origin.x + (vis_frame.size.width - panel_w) / 2.0,
                    vis_frame.origin.y + (vis_frame.size.height - panel_h) / 2.0,
                )
            }
        };

        self.panel.setAlphaValue(1.0);
        self.panel.setFrame_display(
            CGRect::new(
                CGPoint::new(origin.x, origin.y),
                CGSize::new(panel_w, panel_h),
            ),
            true,
        );
        if let Some(root) = self.panel.contentView() {
            root.setFrame(CGRect::new(CGPoint::ZERO, CGSize::new(panel_w, panel_h)));
        }
        self.panel.makeKeyAndOrderFront(None);
        if SearchModeResolver::is_field_editable(search_mode) {
            self.panel.makeFirstResponder(Some(&self.search_field));
        }

        // Preview panel for currently selected window
        if prefs.effective_preview_selected_window(shortcut_idx) {
            let s = self.session.borrow();
            if let Some(win) = s.items.get(s.selected_index)
                && let (Some(wid), Some(thumb), Some(pos), Some(sz)) =
                    (win.wid, &win.thumbnail, win.position, win.size)
            {
                let area = Rect::new(pos.x, pos.y, sz.width, sz.height);
                let num = self.panel.windowNumber();
                let lvl = self.panel.level();
                self.preview.show(wid, thumb, area, num, lvl, prefs.preview_fade_in_animation);
            } else {
                self.preview.hide();
            }
        } else {
            self.preview.hide();
        }
    }

    pub fn hide_ui(&self, focus_selected: bool) {
        let was_active = self.session.borrow().active;
        if !was_active {
            return;
        }
        let target = {
            let mut s = self.session.borrow_mut();
            s.active = false;
            s.show_generation = s.show_generation.wrapping_add(1);
            let chosen = SelectionResolver::selected_window(
                &s.items,
                s.selected_index,
                s.selected_target.as_deref(),
                |w| w.id.as_str(),
            )
            .map(|w| (w.wid, w.pid));
            s.search_mode = SearchMode::Off;
            s.search_query.clear();
            s.frozen_top_center = None;
            s.high_water_height = 0.0;
            chosen
        };
        InputDevices::shared().set_session_active(false);
        WindowTracker::shared().set_switcher_open(false);
        self.preview.hide();

        let fade_out = PreferencesStore::shared().snapshot().fade_out_animation;
        if fade_out && self.panel.isVisible() {
            let anim: &TilesPanel = unsafe { msg_send![&*self.panel, animator] };
            anim.setAlphaValue(0.0);
        }
        self.panel.orderOut(None);

        // Defer NSSearchField caret teardown so IME XPC never stalls UI dismissal (#5981).
        dispatch_main_async(|| {
            if let Some(mtm) = MainThreadMarker::new() {
                let ctrl = SwitcherController::shared(mtm);
                if !ctrl.is_active() {
                    ctrl.search_field.setStringValue(&NSString::from_str(""));
                    ctrl.search_field.setEditable(false);
                    ctrl.search_field.setHidden(true);
                }
            }
        });

        if focus_selected && let Some((wid, pid)) = target {
            let prefs = PreferencesStore::shared().snapshot();
            if prefs.cursor_follow_focus == CursorFollowFocus::Always {
                let s = self.session.borrow();
                if let Some(w) = s.items.get(s.selected_index)
                    && let (Some(pos), Some(sz)) = (w.position, w.size)
                {
                    objc2_core_graphics::CGWarpMouseCursorPosition(CGPoint::new(
                        pos.x + sz.width / 2.0,
                        pos.y + sz.height / 2.0,
                    ));
                }
            }
            WindowTracker::shared().focus_window(wid, pid);
        }
    }

    pub fn focus_selected_and_hide(&self) {
        self.hide_ui(true);
    }

    fn cycle_selection(&self, dir: Direction, allow_wrap: bool) {
        let prefs = PreferencesStore::shared().snapshot();
        {
            let mut s = self.session.borrow_mut();
            if s.items.is_empty() {
                return;
            }
            s.user_picked_selection = true;
            if matches!(dir, Direction::Up | Direction::Down) {
                let step = if dir == Direction::Down { 1 } else { -1 };
                let current_id = s.items.get(s.selected_index).map(|w| w.id.clone());
                let cur_row = s
                    .grid_nav
                    .rows
                    .iter()
                    .position(|r| r.iter().any(|c| Some(&c.id) == current_id.as_ref()))
                    .unwrap_or(0);
                if let Some(id) = current_id.as_deref()
                    && let Some(next_id) = s.grid_nav.neighbour(id, cur_row, step, allow_wrap)
                    && let Some(idx) = s.items.iter().position(|w| w.id == next_id)
                {
                    s.selected_index = idx;
                    s.selected_target = Some(s.items[idx].id.clone());
                }
            } else {
                let step = if matches!(dir, Direction::Trailing | Direction::Right) {
                    1
                } else {
                    -1
                };
                let sel_wins: Vec<SelectionWindow> = s
                    .items
                    .iter()
                    .map(|w| SelectionWindow {
                        id: w.id.clone(),
                        cg_window_id: w.wid,
                        visible: true,
                        row_index: s
                            .grid_nav
                            .rows
                            .iter()
                            .position(|r| r.iter().any(|c| c.id == w.id)),
                        last_focus_order: w.last_focus_order,
                        is_minimized: w.is_minimized,
                        is_windowless_app: w.is_windowless_app,
                        appeared_after_summon: false,
                    })
                    .collect();
                if let Some(next_idx) = SelectionResolver::cycle_selected_window_index(
                    &sel_wins,
                    s.selected_index,
                    step,
                    allow_wrap,
                    false,
                ) {
                    s.selected_index = next_idx;
                    s.selected_target = Some(s.items[next_idx].id.clone());
                }
            }
        }
        InputDevices::shared().reset_hover_deadzone();
        if self.panel.isVisible() {
            let pt = NSEvent::mouseLocation();
            let scr = preferred_screen(self.mtm, prefs.show_on_screen, Some(Point::new(pt.x, pt.y)));
            self.present_panel(scr.as_ref());
        }
    }

    fn reconcile_selection(&self) {
        let mut s = self.session.borrow_mut();
        let sel_list: Vec<SelectionWindow> = s
            .items
            .iter()
            .map(|w| SelectionWindow {
                id: w.id.clone(),
                cg_window_id: w.wid,
                visible: true,
                row_index: None,
                last_focus_order: w.last_focus_order,
                is_minimized: w.is_minimized,
                is_windowless_app: w.is_windowless_app,
                appeared_after_summon: false,
            })
            .collect();
        let decision = SelectionResolver::decide(&SelectionInputs {
            list: &sel_list,
            selected_index: s.selected_index,
            selected_target: s.selected_target.as_deref(),
            use_last_focused_rule: false,
            visible_count_at_summon: s.visible_count_at_summon,
            user_picked_selection: s.user_picked_selection,
            restore_default_on_search_clear: s.restore_default_on_search_clear,
            best_match_on_search_change: s.best_match_on_search_change,
            current_window_is_drawn: true,
            previous_window_while_confirming: None,
            removal_fallback: None,
        });
        s.restore_default_on_search_clear = false;
        s.best_match_on_search_change = false;
        match decision {
            SelectionDecision::ClearTargetAndHover => {
                s.selected_target = None;
                s.hovered_index = None;
            }
            SelectionDecision::ResetThenSelect(idx) => {
                s.hovered_index = None;
                s.selected_index = idx;
                s.selected_target = s.items.get(idx).map(|w| w.id.clone());
            }
            SelectionDecision::ResetWithoutSelection => {
                s.hovered_index = None;
                s.selected_target = None;
            }
            SelectionDecision::SelectAt(idx) => {
                s.selected_index = idx;
                s.selected_target = s.items.get(idx).map(|w| w.id.clone());
            }
        }
    }

    fn on_modifiers_changed(&self, modifiers_carbon: u32) {
        let prefs = PreferencesStore::shared().snapshot();
        let (active, idx, force_do_nothing) = {
            let s = self.session.borrow();
            (s.active, s.shortcut_index, s.force_do_nothing_on_release)
        };
        if !active || force_do_nothing {
            return;
        }
        if prefs.effective_shortcut_style(idx) != ShortcutStylePreference::FocusOnRelease {
            return;
        }
        let hold_mods = prefs
            .slot(idx)
            .hold_shortcut
            .as_ref()
            .map_or(0, |h| carbon_mods::clean(h.modifiers));
        if hold_mods != 0 && (modifiers_carbon & hold_mods) != hold_mods {
            self.focus_selected_and_hide();
        }
    }

    fn on_key_down_in_session(&self, key_code: u32, modifiers_carbon: u32) {
        let prefs = PreferencesStore::shared().snapshot();
        let (idx, search_mode) = {
            let s = self.session.borrow();
            (s.shortcut_index, s.search_mode)
        };
        let hold_mods = prefs
            .slot(idx)
            .hold_shortcut
            .as_ref()
            .map_or(0, |h| carbon_mods::clean(h.modifiers));
        let cleaned_mods = carbon_mods::clean(modifiers_carbon) & !carbon_mods::ALPHA_LOCK;

        let is_editing = search_mode == SearchMode::Editing;
        if is_editing && key_code == key_codes::ESCAPE {
            self.hide_ui(false);
            return;
        }
        if is_editing {
            let arrow = match key_code {
                key_codes::LEFT_ARROW => Some(Direction::Left),
                key_codes::RIGHT_ARROW => Some(Direction::Right),
                key_codes::UP_ARROW => Some(Direction::Up),
                key_codes::DOWN_ARROW => Some(Direction::Down),
                _ => None,
            };
            if let Some(dir) = arrow {
                self.cycle_selection(dir, true);
                return;
            }
        }

        if prefs.arrow_keys_enabled {
            match key_code {
                key_codes::LEFT_ARROW => {
                    self.cycle_selection(Direction::Left, true);
                    return;
                }
                key_codes::RIGHT_ARROW => {
                    self.cycle_selection(Direction::Right, true);
                    return;
                }
                key_codes::UP_ARROW => {
                    self.cycle_selection(Direction::Up, true);
                    return;
                }
                key_codes::DOWN_ARROW => {
                    self.cycle_selection(Direction::Down, true);
                    return;
                }
                _ => {}
            }
        }

        let match_binding = |b: &Option<ShortcutBinding>| -> bool {
            let Some(b) = b else { return false };
            b.key_code == Some(key_code)
                && (cleaned_mods == b.modifiers || cleaned_mods == (b.modifiers | hold_mods))
        };

        if match_binding(&prefs.cancel_shortcut) {
            self.hide_ui(false);
        } else if match_binding(&prefs.focus_window_shortcut) {
            self.focus_selected_and_hide();
        } else if match_binding(&prefs.previous_window_shortcut) {
            self.cycle_selection(Direction::Leading, true);
        } else if match_binding(&prefs.search_shortcut) {
            self.toggle_search_mode();
        } else if match_binding(&prefs.close_window_shortcut) {
            if let Some((Some(wid), pid)) = self.selected_wid_pid() {
                WindowTracker::shared().close_window(wid, pid);
            }
        } else if match_binding(&prefs.min_demin_window_shortcut) {
            if let Some((Some(wid), _)) = self.selected_wid_pid() {
                WindowTracker::shared().toggle_minimize_window(wid);
            }
        } else if match_binding(&prefs.toggle_fullscreen_window_shortcut) {
            if let Some((Some(wid), _)) = self.selected_wid_pid() {
                WindowTracker::shared().toggle_fullscreen_window(wid);
            }
        } else if match_binding(&prefs.hide_show_app_shortcut) {
            if let Some((_, pid)) = self.selected_wid_pid() {
                WindowTracker::shared().hide_or_show_app(pid);
            }
        } else if match_binding(&prefs.quit_app_shortcut)
            && let Some((_, pid)) = self.selected_wid_pid()
        {
            WindowTracker::shared().quit_app(pid);
        }
    }

    fn toggle_search_mode(&self) {
        let mode = self.session.borrow().search_mode;
        match SearchModeResolver::toggle(mode) {
            alttab_core::input::SearchToggleRoute::EnterEditing => {
                self.session.borrow_mut().search_mode = SearchMode::Editing;
                self.refresh_open_ui(false);
            }
            alttab_core::input::SearchToggleRoute::Disable => {
                {
                    let mut s = self.session.borrow_mut();
                    s.search_mode = SearchMode::Off;
                    s.search_query.clear();
                    s.restore_default_on_search_clear = true;
                    s.frozen_top_center = None;
                    s.high_water_height = 0.0;
                }
                self.search_field.setStringValue(&NSString::from_str(""));
                self.refresh_open_ui(false);
            }
        }
    }

    fn on_search_field_text_changed(&self) {
        let query = self.search_field.stringValue().to_string();
        let cleared = query.is_empty();
        {
            let mut s = self.session.borrow_mut();
            s.search_query = query;
            if cleared {
                s.restore_default_on_search_clear = true;
            } else {
                s.best_match_on_search_change = true;
            }
        }
        self.refresh_open_ui(!cleared);
    }

    fn selected_wid_pid(&self) -> Option<(Option<u32>, i32)> {
        let s = self.session.borrow();
        SelectionResolver::selected_window(&s.items, s.selected_index, s.selected_target.as_deref(), |w| w.id.as_str())
            .map(|w| (w.wid, w.pid))
    }

    fn update_hover_at_screen_point(&self, screen_pt: Point) {
        let hit = self.hit_test_tile(screen_pt);
        let changed = {
            let mut s = self.session.borrow_mut();
            let prev = s.hovered_index;
            s.hovered_index = hit.map(|(i, _)| i);
            if let Some((i, _)) = hit {
                s.selected_index = i;
                s.selected_target = s.items.get(i).map(|w| w.id.clone());
                s.user_picked_selection = true;
            }
            prev != s.hovered_index
        };
        if changed && self.panel.isVisible() {
            let p = PreferencesStore::shared().snapshot();
            let scr = preferred_screen(self.mtm, p.show_on_screen, Some(screen_pt));
            self.present_panel(scr.as_ref());
        }
    }

    fn on_mouse_up(&self, screen_pt: Point) {
        if !self.is_active() {
            return;
        }
        if let Some((idx, act)) = self.hit_test_tile(screen_pt) {
            let (wid, pid) = {
                let mut s = self.session.borrow_mut();
                s.selected_index = idx;
                s.selected_target = s.items.get(idx).map(|w| w.id.clone());
                s.user_picked_selection = true;
                (s.items[idx].wid, s.items[idx].pid)
            };
            match act {
                TileActionHit::Close => {
                    if let Some(w) = wid {
                        WindowTracker::shared().close_window(w, pid);
                    }
                }
                TileActionHit::Minimize => {
                    if let Some(w) = wid {
                        WindowTracker::shared().toggle_minimize_window(w);
                    }
                }
                TileActionHit::Fullscreen => {
                    if let Some(w) = wid {
                        WindowTracker::shared().toggle_fullscreen_window(w);
                    }
                }
                TileActionHit::Tile => self.focus_selected_and_hide(),
            }
        } else if !self.point_inside_panel(screen_pt) {
            self.hide_ui(false);
        }
    }

    fn on_right_click(&self, screen_pt: Point) {
        if let Some((idx, _)) = self.hit_test_tile(screen_pt) {
            self.session.borrow_mut().selected_index = idx;
        }
    }

    fn on_middle_click(&self, screen_pt: Point) {
        if let Some((idx, _)) = self.hit_test_tile(screen_pt) {
            let s = self.session.borrow();
            if let Some(w) = s.items.get(idx)
                && let Some(wid) = w.wid
            {
                WindowTracker::shared().close_window(wid, w.pid);
            }
        }
    }

    fn point_inside_panel(&self, screen_pt: Point) -> bool {
        let f = self.panel.frame();
        screen_pt.x >= f.origin.x
            && screen_pt.x <= f.origin.x + f.size.width
            && screen_pt.y >= f.origin.y
            && screen_pt.y <= f.origin.y + f.size.height
    }

    fn handle_drag_hover(&self, win_pt: CGPoint, pb: &NSPasteboard) -> NSDragOperation {
        let scr_origin = self
            .panel
            .convertRectToScreen(CGRect::new(win_pt, CGSize::ZERO))
            .origin;
        let screen_pt = Point::new(scr_origin.x, scr_origin.y);
        self.update_hover_at_screen_point(screen_pt);
        let urls = pasteboard_urls(pb);
        let can_drop = self.drag_target_bundle_url().is_some()
            && !urls.is_empty();
        if can_drop {
            NSDragOperation::Copy
        } else {
            NSDragOperation::None
        }
    }

    fn clear_drag_hover(&self) {
        let mut s = self.session.borrow_mut();
        s.hovered_index = None;
    }

    fn perform_drag_drop(&self, win_pt: CGPoint, pb: &NSPasteboard) -> bool {
        let scr_origin = self
            .panel
            .convertRectToScreen(CGRect::new(win_pt, CGSize::ZERO))
            .origin;
        let screen_pt = Point::new(scr_origin.x, scr_origin.y);
        self.update_hover_at_screen_point(screen_pt);
        let urls = pasteboard_urls(pb);
        let target = {
            let s = self.session.borrow();
            s.items
                .get(s.selected_index)
                .map(|w| (w.wid, w.pid))
        };
        let app_url = target.and_then(|(_, pid)| {
            NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
                .and_then(|app| app.bundleURL())
        });
        let allowed = DragAndDropResolver::can_drop(
            target.is_some(),
            target.and_then(|(w, _)| w).is_some(),
            app_url.is_some(),
            urls.len(),
        );
        if !allowed {
            return false;
        }
        let Some((wid, pid)) = target else {
            return false;
        };
        let Some(bundle_url) = app_url else {
            return false;
        };
        let url_refs: Vec<&NSURL> = urls.iter().map(Retained::as_ref).collect();
        let ns_urls = NSArray::from_slice(&url_refs);
        let cfg = NSWorkspaceOpenConfiguration::new();
        NSWorkspace::sharedWorkspace().openURLs_withApplicationAtURL_configuration_completionHandler(
            &ns_urls,
            &bundle_url,
            &cfg,
            None,
        );
        self.hide_ui(false);
        WindowTracker::shared().focus_window(wid, pid);
        true
    }

    fn drag_target_bundle_url(&self) -> Option<Retained<NSURL>> {
        let s = self.session.borrow();
        let item = s.items.get(s.selected_index)?;
        item.wid?;
        NSRunningApplication::runningApplicationWithProcessIdentifier(item.pid)?.bundleURL()
    }

    fn hit_test_tile(&self, screen_pt: Point) -> Option<(usize, TileActionHit)> {
        let win_pt = self
            .panel
            .convertPointFromScreen(CGPoint::new(screen_pt.x, screen_pt.y));
        let doc_pt = self.doc_view.convertPoint_fromView(win_pt, None);
        let pool = self.tile_pool.borrow();
        let s = self.session.borrow();
        let hide_circles = PreferencesStore::shared().snapshot().hide_colored_circles;
        for (i, _) in s.items.iter().enumerate() {
            let tv = &pool[i];
            if tv.isHidden() {
                continue;
            }
            let f = tv.frame();
            if doc_pt.x >= f.origin.x - 1.0
                && doc_pt.x <= f.origin.x + f.size.width + 1.0
                && doc_pt.y >= f.origin.y - 1.0
                && doc_pt.y <= f.origin.y + f.size.height + 1.0
            {
                let local = CGPoint::new(doc_pt.x - f.origin.x, doc_pt.y - f.origin.y);
                return Some((i, tv.hit_test_action(local, hide_circles)));
            }
        }
        None
    }

    fn ensure_backdrop_kind(&self, kind: EffectViewKind, spec: &alttab_core::appearance::AppearanceSpec) {
        let mut cur_kind = self.active_kind.borrow_mut();
        let mut map = self.backdrops.borrow_mut();
        if *cur_kind != kind {
            self.scroll_view.removeFromSuperview();
            self.search_field.removeFromSuperview();
            self.empty_label.removeFromSuperview();
            let bd = map.entry(kind).or_insert_with(|| PanelBackdrop::new(kind, self.mtm));
            bd.host_view().addSubview(&self.scroll_view);
            bd.host_view().addSubview(&self.search_field);
            bd.host_view().addSubview(&self.empty_label);
            self.panel.setContentView(Some(bd.root_view()));
            *cur_kind = kind;
        }
        if let Some(bd) = map.get(&kind) {
            bd.update_appearance(spec.window_corner_radius, spec.material);
        }
    }
}

fn is_system_dark(mtm: MainThreadMarker) -> bool {
    let app = objc2_app_kit::NSApplication::sharedApplication(mtm);
    let eff = app.effectiveAppearance();
    let best = eff.bestMatchFromAppearancesWithNames(&NSArray::from_slice(&[
        unsafe { NSAppearanceNameVibrantDark },
        unsafe { NSAppearanceNameVibrantLight },
    ]));
    best.is_some_and(|b| b.to_string().contains("Dark"))
}

fn pasteboard_urls(pb: &NSPasteboard) -> Vec<Retained<NSURL>> {
    let mut urls = Vec::new();
    if let Some(items) = pb.pasteboardItems() {
        for item in items {
            if let Some(raw) = item
                .stringForType(unsafe { NSPasteboardTypeFileURL })
                .or_else(|| item.stringForType(unsafe { NSPasteboardTypeURL }))
                && let Some(url) = NSURL::URLWithString(&raw)
            {
                urls.push(url);
            }
        }
    }
    if urls.is_empty()
        && let Some(single) = NSURL::URLFromPasteboard(pb)
    {
        urls.push(single);
    }
    urls
}
