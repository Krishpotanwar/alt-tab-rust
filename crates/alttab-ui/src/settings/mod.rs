//! Native AppKit Settings window covering General (including upstream AltTab settings importer),
//! Controls (all 9 shortcut slots + gestures + actions), Appearance, Exceptions, and About/Updates.

use std::cell::{Cell, RefCell};
use std::sync::OnceLock;

use alttab_core::preferences::{LanguagePreference, NUM_SHORTCUT_SLOTS, PreferencesState};
use alttab_macos::input_devices::InputDevices;
use alttab_macos::login_item::LoginItem;
use alttab_macos::preferences_store::PreferencesStore;
use alttab_macos::updater::{AppUpdater, UpdateCheckResult};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAlert, NSApplication, NSBackingStoreType, NSBezelStyle, NSButton, NSColor,
    NSControlStateValueOff, NSControlStateValueOn, NSFont, NSFontWeightBold, NSFontWeightSemibold,
    NSImageScaling, NSImageView, NSPopUpButton, NSSegmentedControl, NSSlider, NSTextField,
    NSView, NSWindow, NSWindowStyleMask, NSWorkspace,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSObjectProtocol, NSString, NSURL};

use crate::l10n::{load_app_icon, L10n};
use crate::menubar::MenubarController;

#[derive(Default)]
pub struct SettingsTargetIvars {
    selected_slot: Cell<usize>,
}

define_class!(
    #[unsafe(super(objc2_foundation::NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = SettingsTargetIvars]
    pub struct SettingsTarget;

    unsafe impl NSObjectProtocol for SettingsTarget {}

    impl SettingsTarget {
        #[unsafe(method(tabChanged:))]
        fn tab_changed(&self, sender: &NSSegmentedControl) {
            if let Some(mtm) = MainThreadMarker::new() {
                SettingsWindow::shared(mtm).select_tab(sender.selectedSegment() as usize);
            }
        }

        #[unsafe(method(togglePrefChanged:))]
        fn toggle_pref_changed(&self, sender: &NSButton) {
            let tag = sender.tag();
            let on = sender.state() == NSControlStateValueOn;
            let val = if on { "true" } else { "false" };
            let key = match tag {
                1 => "startAtLogin",
                2 => "menubarIconShown",
                3 => "arrowKeysEnabled",
                4 => "vimKeysEnabled",
                5 => "mouseHoverEnabled",
                6 => "showSearchHint",
                7 => "trackpadHapticFeedbackEnabled",
                8 => "hideThumbnails",
                9 => "hideSpaceNumberLabels",
                10 => "hideStatusIcons",
                11 => "hideColoredCircles",
                12 => "previewSelectedWindow",
                13 => "fadeOutAnimation",
                14 => "previewFadeInAnimation",
                _ => return,
            };
            PreferencesStore::shared().set(key, val, true);
            if tag == 1 {
                LoginItem::apply_current_preference();
            } else if tag == 2 {
                if let Some(mtm) = MainThreadMarker::new() {
                    MenubarController::shared(mtm).apply_preferences();
                }
            } else if tag == 12
                && let Some(mtm) = MainThreadMarker::new()
            {
                MenubarController::shared(mtm).refresh_permission_callout();
            }
        }

        #[unsafe(method(popupPrefChanged:))]
        fn popup_pref_changed(&self, sender: &NSPopUpButton) {
            let tag = sender.tag();
            let idx = sender.indexOfSelectedItem().max(0) as usize;
            let val = idx.to_string();
            let key = match tag {
                20 => "menubarIcon",
                21 => "language",
                22 => "appearanceStyle",
                23 => "appearanceSize",
                24 => "appearanceTheme",
                25 => "showOnScreen",
                26 => "titleTruncation",
                27 => "showTitles",
                28 => "nextWindowGesture",
                29 => "cursorFollowFocus",
                30 => "updatePolicy",
                31 => {
                    let s_idx = self.ivars().selected_slot.get();
                    let k = PreferencesState::index_to_name("shortcutStyle", s_idx);
                    PreferencesStore::shared().set(&k, &val, true);
                    return;
                }
                32 => {
                    let s_idx = self.ivars().selected_slot.get();
                    let k = PreferencesState::index_to_name("appsToShow", s_idx);
                    PreferencesStore::shared().set(&k, &val, true);
                    return;
                }
                33 => {
                    let s_idx = self.ivars().selected_slot.get();
                    let k = PreferencesState::index_to_name("spacesToShow", s_idx);
                    PreferencesStore::shared().set(&k, &val, true);
                    return;
                }
                34 => {
                    let s_idx = self.ivars().selected_slot.get();
                    let k = PreferencesState::index_to_name("showMinimizedWindows", s_idx);
                    PreferencesStore::shared().set(&k, &val, true);
                    return;
                }
                35 => {
                    let s_idx = self.ivars().selected_slot.get();
                    let k = PreferencesState::index_to_name("showHiddenWindows", s_idx);
                    PreferencesStore::shared().set(&k, &val, true);
                    return;
                }
                36 => {
                    let s_idx = self.ivars().selected_slot.get();
                    let k = PreferencesState::index_to_name("windowOrder", s_idx);
                    PreferencesStore::shared().set(&k, &val, true);
                    return;
                }
                37 => {
                    self.ivars().selected_slot.set(idx);
                    if let Some(mtm) = MainThreadMarker::new() {
                        SettingsWindow::shared(mtm).refresh_all();
                    }
                    return;
                }
                _ => return,
            };
            PreferencesStore::shared().set(key, &val, true);
            if tag == 20 {
                if let Some(mtm) = MainThreadMarker::new() {
                    MenubarController::shared(mtm).apply_preferences();
                }
            } else if tag == 22 {
                if let Some(mtm) = MainThreadMarker::new() {
                    MenubarController::shared(mtm).refresh_permission_callout();
                }
            } else if tag == 28 {
                InputDevices::shared().reload_shortcuts(&PreferencesStore::shared().snapshot());
            }
        }

        #[unsafe(method(delaySliderChanged:))]
        fn delay_slider_changed(&self, sender: &NSSlider) {
            let ms = sender.intValue().max(0);
            PreferencesStore::shared().set("windowDisplayDelay", &ms.to_string(), true);
        }

        #[unsafe(method(shortcutEdited:))]
        fn shortcut_edited(&self, sender: &NSTextField) {
            let s_idx = self.ivars().selected_slot.get();
            let raw = sender.stringValue().to_string();
            let key = match sender.tag() {
                40 => PreferencesState::index_to_name("holdShortcut", s_idx),
                41 => PreferencesState::index_to_name("nextWindowShortcut", s_idx),
                42 => "focusWindowShortcut".to_string(),
                43 => "previousWindowShortcut".to_string(),
                44 => "cancelShortcut".to_string(),
                45 => "closeWindowShortcut".to_string(),
                46 => "minDeminWindowShortcut".to_string(),
                47 => "toggleFullscreenWindowShortcut".to_string(),
                48 => "quitAppShortcut".to_string(),
                49 => "hideShowAppShortcut".to_string(),
                50 => "searchShortcut".to_string(),
                _ => return,
            };
            PreferencesStore::shared().set(&key, &raw, true);
            InputDevices::shared().reload_shortcuts(&PreferencesStore::shared().snapshot());
        }

        #[unsafe(method(importUpstreamClicked:))]
        fn import_upstream_clicked(&self, _sender: Option<&AnyObject>) {
            let ok = PreferencesStore::import_from_upstream_alt_tab();
            InputDevices::shared().reload_shortcuts(&PreferencesStore::shared().snapshot());
            LoginItem::apply_current_preference();
            if let Some(mtm) = MainThreadMarker::new() {
                MenubarController::shared(mtm).apply_preferences();
                MenubarController::shared(mtm).refresh_permission_callout();
                SettingsWindow::shared(mtm).refresh_all();
                let alert = NSAlert::new(mtm);
                if ok {
                    alert.setMessageText(&NSString::from_str("Imported settings from AltTab"));
                    alert.setInformativeText(&NSString::from_str(
                        "Preferences and exceptions from com.lwouis.alt-tab-macos have been applied.",
                    ));
                } else {
                    alert.setMessageText(&NSString::from_str("No upstream AltTab settings found"));
                    alert.setInformativeText(&NSString::from_str(
                        "No saved preferences were found for com.lwouis.alt-tab-macos.",
                    ));
                }
                alert.runModal();
            }
        }

        #[unsafe(method(resetPrefsClicked:))]
        fn reset_prefs_clicked(&self, _sender: Option<&AnyObject>) {
            PreferencesStore::shared().reset_all_to_defaults();
            InputDevices::shared().reload_shortcuts(&PreferencesStore::shared().snapshot());
            LoginItem::apply_current_preference();
            if let Some(mtm) = MainThreadMarker::new() {
                MenubarController::shared(mtm).apply_preferences();
                MenubarController::shared(mtm).refresh_permission_callout();
                SettingsWindow::shared(mtm).refresh_all();
            }
        }

        #[unsafe(method(checkUpdatesClicked:))]
        fn check_updates_clicked(&self, _sender: Option<&AnyObject>) {
            AppUpdater::check_now(|res| {
                let Some(mtm) = MainThreadMarker::new() else {
                    return;
                };
                let alert = NSAlert::new(mtm);
                match res {
                    UpdateCheckResult::UpToDate { current } => {
                        alert.setMessageText(&NSString::from_str(&L10n::tr("Up to date")));
                        alert.setInformativeText(&NSString::from_str(&format!(
                            "AltTab Rust {current} is up to date."
                        )));
                        alert.runModal();
                    }
                    UpdateCheckResult::UpdateAvailable { latest, url } => {
                        alert.setMessageText(&NSString::from_str(&format!(
                            "Update available: {latest}"
                        )));
                        alert.addButtonWithTitle(&NSString::from_str("Open Release"));
                        alert.addButtonWithTitle(&NSString::from_str("Later"));
                        if alert.runModal() == objc2_app_kit::NSAlertFirstButtonReturn {
                            AppUpdater::open_releases_page(Some(&url));
                        }
                    }
                    UpdateCheckResult::Failed(e) => {
                        alert.setMessageText(&NSString::from_str("Update check failed"));
                        alert.setInformativeText(&NSString::from_str(&e));
                        alert.runModal();
                    }
                }
            });
        }

        #[unsafe(method(openGithubClicked:))]
        fn open_github_clicked(&self, _sender: Option<&AnyObject>) {
            if let Some(url) =
                NSURL::URLWithString(&NSString::from_str("https://github.com/Krishpotanwar/alt-tab-rust"))
            {
                NSWorkspace::sharedWorkspace().openURL(&url);
            }
        }
    }
);

pub struct SettingsWindow {
    mtm: MainThreadMarker,
    window: Retained<NSWindow>,
    target: Retained<SettingsTarget>,
    seg: Retained<NSSegmentedControl>,
    tab_views: Vec<Retained<NSView>>,
    exceptions_field: Retained<NSTextField>,
    slot_summary_lbl: RefCell<Option<Retained<NSTextField>>>,
}

static SHARED_SETTINGS_WIN: OnceLock<usize> = OnceLock::new();

impl SettingsWindow {
    pub fn shared(mtm: MainThreadMarker) -> &'static Self {
        let ptr = *SHARED_SETTINGS_WIN.get_or_init(|| {
            let b = Box::new(Self::build(mtm));
            Box::into_raw(b) as usize
        });
        unsafe { &*(ptr as *const SettingsWindow) }
    }

    fn build(mtm: MainThreadMarker) -> Self {
        let style = NSWindowStyleMask::Titled
            | NSWindowStyleMask::Closable
            | NSWindowStyleMask::Miniaturizable;
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                CGRect::new(CGPoint::new(140.0, 140.0), CGSize::new(680.0, 560.0)),
                style,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        window.setTitle(&NSString::from_str("AltTab Rust — Settings"));
        unsafe { window.setReleasedWhenClosed(false) };

        let target: Retained<SettingsTarget> = unsafe {
            let alloc = SettingsTarget::alloc(mtm).set_ivars(SettingsTargetIvars::default());
            msg_send![super(alloc), init]
        };

        let root = NSView::initWithFrame(
            NSView::alloc(mtm),
            CGRect::new(CGPoint::ZERO, CGSize::new(680.0, 560.0)),
        );

        let labels = [
            NSString::from_str("General"),
            NSString::from_str("Controls"),
            NSString::from_str("Appearance"),
            NSString::from_str("Exceptions"),
            NSString::from_str("About"),
        ];
        let seg_arr = objc2_foundation::NSArray::from_slice(&[
            &*labels[0],
            &*labels[1],
            &*labels[2],
            &*labels[3],
            &*labels[4],
        ]);
        let seg = unsafe {
            NSSegmentedControl::segmentedControlWithLabels_trackingMode_target_action(
                &seg_arr,
                objc2_app_kit::NSSegmentSwitchTracking::SelectOne,
                Some(&target),
                Some(sel!(tabChanged:)),
                mtm,
            )
        };
        seg.setSelectedSegment(0);
        seg.setFrame(CGRect::new(
            CGPoint::new(120.0, 514.0),
            CGSize::new(440.0, 32.0),
        ));
        root.addSubview(&seg);

        let pane_rect = CGRect::new(CGPoint::new(20.0, 16.0), CGSize::new(640.0, 486.0));
        let prefs = PreferencesStore::shared().snapshot();

        let general = build_general_pane(mtm, &target, &prefs, pane_rect);
        let (controls, slot_lbl) = build_controls_pane(mtm, &target, &prefs, pane_rect);
        let appearance = build_appearance_pane(mtm, &target, &prefs, pane_rect);
        let (exceptions, exceptions_field) = build_exceptions_pane(mtm, &prefs, pane_rect);
        let about = build_about_pane(mtm, &target, &prefs, pane_rect);

        let tab_views = vec![general, controls, appearance, exceptions, about];
        for (i, v) in tab_views.iter().enumerate() {
            v.setHidden(i != 0);
            root.addSubview(v);
        }
        window.setContentView(Some(&root));

        Self {
            mtm,
            window,
            target,
            seg,
            tab_views,
            exceptions_field,
            slot_summary_lbl: RefCell::new(Some(slot_lbl)),
        }
    }

    pub fn select_tab(&self, index: usize) {
        let clamped = index.min(self.tab_views.len().saturating_sub(1));
        self.seg.setSelectedSegment(clamped as isize);
        for (i, v) in self.tab_views.iter().enumerate() {
            v.setHidden(i != clamped);
        }
    }

    pub fn refresh_all(&self) {
        let prefs = PreferencesStore::shared().snapshot();
        let slot_idx = self.target.ivars().selected_slot.get();
        if let Some(ref lbl) = *self.slot_summary_lbl.borrow() {
            let slot = prefs.slot(slot_idx);
            let hold = slot
                .hold_shortcut
                .as_ref()
                .map_or("None", |h| h.readable.as_str());
            let next = slot
                .next_window_shortcut
                .as_ref()
                .map_or("None", |n| n.readable.as_str());
            lbl.setStringValue(&NSString::from_str(&format!(
                "Slot {}: Hold [{}] + Next [{}]",
                slot_idx + 1,
                hold,
                next
            )));
        }
        self.exceptions_field.setStringValue(&NSString::from_str(&format!(
            "{} active exception rules configured (all upstream features 100% unlocked)",
            prefs.exceptions.len()
        )));
    }

    pub fn show(&self) {
        self.refresh_all();
        self.window.center();
        #[allow(deprecated)]
        NSApplication::sharedApplication(self.mtm).activateIgnoringOtherApps(true);
        self.window.makeKeyAndOrderFront(None);
    }
}

struct ControlBuilder<'a> {
    parent: &'a NSView,
    mtm: MainThreadMarker,
    target: &'a SettingsTarget,
}

impl<'a> ControlBuilder<'a> {
    fn new(parent: &'a NSView, mtm: MainThreadMarker, target: &'a SettingsTarget) -> Self {
        Self { parent, mtm, target }
    }

    fn checkbox(&self, title: &str, checked: bool, tag: isize, x: f64, y: f64, w: f64) {
        let btn = unsafe {
            NSButton::checkboxWithTitle_target_action(
                &NSString::from_str(title),
                Some(self.target),
                Some(sel!(togglePrefChanged:)),
                self.mtm,
            )
        };
        btn.setTag(tag);
        btn.setState(if checked {
            NSControlStateValueOn
        } else {
            NSControlStateValueOff
        });
        btn.setFrame(CGRect::new(CGPoint::new(x, y), CGSize::new(w, 22.0)));
        self.parent.addSubview(&btn);
    }

    fn popup(&self, label: &str, items: &[&str], selected: usize, tag: isize, y: f64) {
        let lbl = NSTextField::labelWithString(&NSString::from_str(label), self.mtm);
        lbl.setFrame(CGRect::new(
            CGPoint::new(16.0, y + 3.0),
            CGSize::new(220.0, 20.0),
        ));
        let pop = NSPopUpButton::initWithFrame_pullsDown(
            NSPopUpButton::alloc(self.mtm),
            CGRect::new(CGPoint::new(244.0, y), CGSize::new(240.0, 26.0)),
            false,
        );
        for it in items {
            pop.addItemWithTitle(&NSString::from_str(it));
        }
        if selected < items.len() {
            pop.selectItemAtIndex(selected as isize);
        }
        pop.setTag(tag);
        unsafe {
            pop.setTarget(Some(self.target));
            pop.setAction(Some(sel!(popupPrefChanged:)));
        }
        self.parent.addSubview(&lbl);
        self.parent.addSubview(&pop);
    }
}

fn build_general_pane(
    mtm: MainThreadMarker,
    target: &SettingsTarget,
    prefs: &PreferencesState,
    frame: CGRect,
) -> Retained<NSView> {
    let v = NSView::initWithFrame(NSView::alloc(mtm), frame);
    let ui = ControlBuilder::new(&v, mtm, target);
    ui.checkbox("Start at login", prefs.start_at_login, 1, 16.0, 440.0, 320.0);
    ui.checkbox("Show menubar icon", prefs.menubar_icon_shown, 2, 16.0, 408.0, 320.0);

    let icons: Vec<&str> = vec![
        "Outlined",
        "Filled",
        "Colored",
        "Legacy Outlined",
        "Legacy Filled",
        "Legacy Colored",
    ];
    ui.popup("Menubar icon:", &icons, prefs.menubar_icon as usize, 20, 366.0);

    let langs: Vec<&str> = LanguagePreference::ALL
        .iter()
        .map(|l| l.display_name())
        .collect();
    ui.popup("Language:", &langs, prefs.language as usize, 21, 326.0);

    let import_btn = unsafe {
        NSButton::buttonWithTitle_target_action(
            &NSString::from_str("Import settings from AltTab (Swift)"),
            Some(target),
            Some(sel!(importUpstreamClicked:)),
            mtm,
        )
    };
    import_btn.setBezelStyle(NSBezelStyle::Push);
    import_btn.setFrame(CGRect::new(CGPoint::new(16.0, 260.0), CGSize::new(280.0, 30.0)));
    v.addSubview(&import_btn);

    let reset_btn = unsafe {
        NSButton::buttonWithTitle_target_action(
            &NSString::from_str("Reset preferences to defaults…"),
            Some(target),
            Some(sel!(resetPrefsClicked:)),
            mtm,
        )
    };
    reset_btn.setBezelStyle(NSBezelStyle::Push);
    reset_btn.setFrame(CGRect::new(CGPoint::new(310.0, 260.0), CGSize::new(240.0, 30.0)));
    v.addSubview(&reset_btn);

    let unlocked_note = NSTextField::labelWithString(
        &NSString::from_str("All AltTab features unlocked (no license or telemetry required)."),
        mtm,
    );
    unlocked_note.setTextColor(Some(&NSColor::systemGreenColor()));
    unlocked_note.setFrame(CGRect::new(CGPoint::new(16.0, 210.0), CGSize::new(560.0, 20.0)));
    v.addSubview(&unlocked_note);

    v
}

fn build_controls_pane(
    mtm: MainThreadMarker,
    target: &SettingsTarget,
    prefs: &PreferencesState,
    frame: CGRect,
) -> (Retained<NSView>, Retained<NSTextField>) {
    let v = NSView::initWithFrame(NSView::alloc(mtm), frame);
    let ui = ControlBuilder::new(&v, mtm, target);
    let slot_names: Vec<String> = (0..NUM_SHORTCUT_SLOTS)
        .map(|i| {
            if i == NUM_SHORTCUT_SLOTS - 1 {
                "Gesture".to_string()
            } else {
                format!("Shortcut {}", i + 1)
            }
        })
        .collect();
    let slot_refs: Vec<&str> = slot_names.iter().map(String::as_str).collect();
    ui.popup("Shortcut Slot:", &slot_refs, 0, 37, 446.0);

    let slot_summary = NSTextField::labelWithString(&NSString::from_str(""), mtm);
    slot_summary.setFont(Some(&NSFont::systemFontOfSize_weight(12.0, unsafe {
        NSFontWeightSemibold
    })));
    slot_summary.setFrame(CGRect::new(CGPoint::new(16.0, 418.0), CGSize::new(560.0, 20.0)));
    v.addSubview(&slot_summary);

    ui.popup(
        "Shortcut style:",
        &["Focus on release", "Do nothing on release", "Search on release"],
        prefs.slot(0).shortcut_style as usize,
        31,
        382.0,
    );
    ui.popup(
        "Apps to show:",
        &["All apps", "Active app", "Non-active apps", "Window under cursor", "App under cursor"],
        prefs.slot(0).apps_to_show as usize,
        32,
        348.0,
    );
    ui.popup(
        "Spaces to show:",
        &["All Spaces", "Visible Spaces", "Non-visible Spaces"],
        prefs.slot(0).spaces_to_show as usize,
        33,
        314.0,
    );
    ui.popup(
        "Minimized windows:",
        &["Show", "Hide", "Show at the end"],
        prefs.slot(0).show_minimized_windows as usize,
        34,
        280.0,
    );
    ui.popup(
        "Hidden windows:",
        &["Show", "Hide", "Show at the end"],
        prefs.slot(0).show_hidden_windows as usize,
        35,
        246.0,
    );
    ui.popup(
        "Window order:",
        &["Recently Focused", "Recently Created", "Alphabetical", "Space"],
        prefs.slot(0).window_order as usize,
        36,
        212.0,
    );
    ui.popup(
        "Trackpad gesture:",
        &[
            "Disabled",
            "3-finger Horizontal",
            "3-finger Vertical",
            "4-finger Horizontal",
            "4-finger Vertical",
        ],
        prefs.next_window_gesture as usize,
        28,
        178.0,
    );
    ui.popup(
        "Cursor follows focus:",
        &["Never", "Always", "Different screen"],
        prefs.cursor_follow_focus as usize,
        29,
        144.0,
    );

    ui.checkbox("Arrow keys navigation", prefs.arrow_keys_enabled, 3, 16.0, 108.0, 260.0);
    ui.checkbox("Vim keys (HJKL)", prefs.vim_keys_enabled, 4, 290.0, 108.0, 260.0);
    ui.checkbox("Mouse hover selection", prefs.mouse_hover_enabled, 5, 16.0, 80.0, 260.0);
    ui.checkbox("Show Search hint", prefs.show_search_hint, 6, 290.0, 80.0, 260.0);
    ui.checkbox("Trackpad haptic feedback", prefs.trackpad_haptic_feedback_enabled, 7, 16.0, 52.0, 260.0);

    (v, slot_summary)
}

fn build_appearance_pane(
    mtm: MainThreadMarker,
    target: &SettingsTarget,
    prefs: &PreferencesState,
    frame: CGRect,
) -> Retained<NSView> {
    let v = NSView::initWithFrame(NSView::alloc(mtm), frame);
    let ui = ControlBuilder::new(&v, mtm, target);
    ui.popup(
        "Style:",
        &["Thumbnails", "App Icons", "Titles"],
        prefs.appearance_style as usize,
        22,
        444.0,
    );
    ui.popup(
        "Size:",
        &["Auto", "Small", "Medium", "Large"],
        prefs.appearance_size as usize,
        23,
        408.0,
    );
    ui.popup(
        "Theme:",
        &["Light", "Dark", "System"],
        prefs.appearance_theme as usize,
        24,
        372.0,
    );
    ui.popup(
        "Show on screen:",
        &["Active screen", "Screen including mouse", "Menubar screen"],
        prefs.show_on_screen as usize,
        25,
        336.0,
    );
    ui.popup(
        "Title truncation:",
        &["Start", "Middle", "End"],
        prefs.title_truncation as usize,
        26,
        300.0,
    );
    ui.popup(
        "Show titles:",
        &["Window title", "App name", "App and window title"],
        prefs.show_titles as usize,
        27,
        264.0,
    );

    ui.checkbox("Hide thumbnails", prefs.hide_thumbnails, 8, 16.0, 224.0, 260.0);
    ui.checkbox("Hide Space number labels", prefs.hide_space_number_labels, 9, 290.0, 224.0, 260.0);
    ui.checkbox("Hide status icons", prefs.hide_status_icons, 10, 16.0, 194.0, 260.0);
    ui.checkbox("Hide window control dots", prefs.hide_colored_circles, 11, 290.0, 194.0, 260.0);
    ui.checkbox("Preview selected window", prefs.preview_selected_window, 12, 16.0, 164.0, 260.0);
    ui.checkbox("Fade out animation", prefs.fade_out_animation, 13, 290.0, 164.0, 260.0);
    ui.checkbox("Preview fade-in animation", prefs.preview_fade_in_animation, 14, 16.0, 134.0, 260.0);

    let delay_lbl = NSTextField::labelWithString(
        &NSString::from_str(&format!("Window display delay ({} ms):", prefs.window_display_delay_ms)),
        mtm,
    );
    delay_lbl.setFrame(CGRect::new(CGPoint::new(16.0, 96.0), CGSize::new(220.0, 20.0)));
    let slider = unsafe {
        NSSlider::sliderWithValue_minValue_maxValue_target_action(
            prefs.window_display_delay_ms as f64,
            0.0,
            2000.0,
            Some(target),
            Some(sel!(delaySliderChanged:)),
            mtm,
        )
    };
    slider.setFrame(CGRect::new(CGPoint::new(244.0, 94.0), CGSize::new(240.0, 24.0)));
    v.addSubview(&delay_lbl);
    v.addSubview(&slider);

    v
}

fn build_exceptions_pane(
    mtm: MainThreadMarker,
    prefs: &PreferencesState,
    frame: CGRect,
) -> (Retained<NSView>, Retained<NSTextField>) {
    let v = NSView::initWithFrame(NSView::alloc(mtm), frame);
    let summary = NSTextField::labelWithString(
        &NSString::from_str(&format!("{} active exception rules", prefs.exceptions.len())),
        mtm,
    );
    summary.setFont(Some(&NSFont::systemFontOfSize_weight(13.0, unsafe {
        NSFontWeightSemibold
    })));
    summary.setFrame(CGRect::new(CGPoint::new(16.0, 446.0), CGSize::new(580.0, 20.0)));
    v.addSubview(&summary);

    let mut lines = String::new();
    for ex in &prefs.exceptions {
        lines.push_str(&format!(
            "{}  [Hide: {:?}, Ignore shortcuts: {:?}]\n",
            ex.bundle_identifier, ex.hide, ex.ignore
        ));
    }
    let list_lbl = NSTextField::wrappingLabelWithString(&NSString::from_str(&lines), mtm);
    list_lbl.setTextColor(Some(&NSColor::secondaryLabelColor()));
    list_lbl.setFrame(CGRect::new(CGPoint::new(16.0, 60.0), CGSize::new(600.0, 374.0)));
    v.addSubview(&list_lbl);

    (v, summary)
}

fn build_about_pane(
    mtm: MainThreadMarker,
    target: &SettingsTarget,
    prefs: &PreferencesState,
    frame: CGRect,
) -> Retained<NSView> {
    let v = NSView::initWithFrame(NSView::alloc(mtm), frame);
    let iv = NSImageView::initWithFrame(
        NSImageView::alloc(mtm),
        CGRect::new(CGPoint::new(280.0, 374.0), CGSize::new(80.0, 80.0)),
    );
    iv.setImageScaling(NSImageScaling::ScaleProportionallyUpOrDown);
    if let Some(icon) = load_app_icon() {
        iv.setImage(Some(&icon));
    }
    v.addSubview(&iv);

    let title = NSTextField::labelWithString(
        &NSString::from_str(&format!(
            "AltTab Rust {}",
            env!("CARGO_PKG_VERSION")
        )),
        mtm,
    );
    title.setFont(Some(&NSFont::systemFontOfSize_weight(18.0, unsafe {
        NSFontWeightBold
    })));
    title.setAlignment(objc2_app_kit::NSTextAlignment::Center);
    title.setFrame(CGRect::new(CGPoint::new(40.0, 338.0), CGSize::new(560.0, 26.0)));
    v.addSubview(&title);

    let sub = NSTextField::wrappingLabelWithString(
        &NSString::from_str(
            "Pure Rust macOS window switcher forked from lwouis/alt-tab-macos under GPL-3.0.\n100% of features unlocked with zero crash telemetry.",
        ),
        mtm,
    );
    sub.setAlignment(objc2_app_kit::NSTextAlignment::Center);
    sub.setTextColor(Some(&NSColor::secondaryLabelColor()));
    sub.setFrame(CGRect::new(CGPoint::new(60.0, 286.0), CGSize::new(520.0, 44.0)));
    v.addSubview(&sub);

    ControlBuilder::new(&v, mtm, target).popup(
        "Update policy:",
        &["Manual", "Auto check & notify", "Auto install prompt"],
        prefs.update_policy as usize,
        30,
        220.0,
    );

    let upd_btn = unsafe {
        NSButton::buttonWithTitle_target_action(
            &NSString::from_str("Check for updates…"),
            Some(target),
            Some(sel!(checkUpdatesClicked:)),
            mtm,
        )
    };
    upd_btn.setBezelStyle(NSBezelStyle::Push);
    upd_btn.setFrame(CGRect::new(CGPoint::new(150.0, 150.0), CGSize::new(170.0, 30.0)));
    v.addSubview(&upd_btn);

    let gh_btn = unsafe {
        NSButton::buttonWithTitle_target_action(
            &NSString::from_str("Open GitHub Fork"),
            Some(target),
            Some(sel!(openGithubClicked:)),
            mtm,
        )
    };
    gh_btn.setBezelStyle(NSBezelStyle::Push);
    gh_btn.setFrame(CGRect::new(CGPoint::new(330.0, 150.0), CGSize::new(160.0, 30.0)));
    v.addSubview(&gh_btn);

    v
}
