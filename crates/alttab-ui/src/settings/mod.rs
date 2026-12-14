//! Native AppKit settings, with shared preferences for the switcher and menu bar.

mod layout;
mod preview;

use std::cell::Cell;
use std::sync::OnceLock;

use alttab_core::preferences::{
    ExceptionHidePreference, ExceptionIgnorePreference, LanguagePreference, NUM_SHORTCUT_SLOTS,
    PreferencesState, ShortcutStylePreference,
};
use alttab_macos::input_devices::InputDevices;
use alttab_macos::login_item::LoginItem;
use alttab_macos::preferences_store::{PreferencesStore, parse_shortcut_string};
use alttab_macos::updater::{AppUpdater, UpdateCheckResult};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAlert, NSApplication, NSAutoresizingMaskOptions, NSBackingStoreType, NSButton, NSButtonType,
    NSCellImagePosition, NSColor, NSControlStateValueOff, NSControlStateValueOn, NSFont,
    NSFontWeightSemibold, NSImage, NSImageScaling, NSImageView, NSPopUpButton, NSScrollView,
    NSSlider, NSSwitch, NSText, NSTextAlignment, NSTextField, NSView, NSVisualEffectBlendingMode,
    NSVisualEffectMaterial, NSVisualEffectView, NSWindow, NSWindowStyleMask, NSWorkspace,
};
use objc2_core_foundation::CGSize;
use objc2_foundation::{NSObjectProtocol, NSString, NSURL};

use crate::l10n::{L10n, load_app_icon};
use crate::menubar::MenubarController;

use layout::{Page, Refresh, WIDTH, label, rect};
use preview::AppearancePreview;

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
        fn tab_changed(&self, sender: &NSButton) {
            if let Some(mtm) = MainThreadMarker::new() {
                SettingsWindow::shared(mtm).select_tab(sender.tag() as usize);
            }
        }

        #[unsafe(method(togglePrefChanged:))]
        fn toggle_pref_changed(&self, sender: &NSSwitch) {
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
                12 => "previewFocusedWindow",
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
            if tag == 8 && let Some(mtm) = MainThreadMarker::new() {
                MenubarController::shared(mtm).refresh_permission_callout();
            }
            if matches!(tag, 8 | 12) && let Some(mtm) = MainThreadMarker::new() {
                SettingsWindow::shared(mtm).refresh_all();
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
                    let slot_index = self.ivars().selected_slot.get();
                    let store = PreferencesStore::shared();
                    let prefs = store.snapshot();
                    let slot = prefs.slot(slot_index);
                    if slot_index < NUM_SHORTCUT_SLOTS - 1
                        && idx == ShortcutStylePreference::FocusOnRelease as usize
                        && slot.hold_shortcut.is_none()
                        && slot.next_window_shortcut.is_some()
                    {
                        if let Some(mtm) = MainThreadMarker::new() {
                            show_shortcut_error(mtm, "Set a hold modifier before choosing Focus selected window.");
                        }
                        return;
                    }
                    let key = if slot.shortcut_style_override.is_some() {
                        "shortcutStyleOverride"
                    } else {
                        "shortcutStyle"
                    };
                    store.set(&PreferencesState::index_to_name(key, slot_index), &val, true);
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
                    if let Some(mtm) = MainThreadMarker::new() {
                        let settings = SettingsWindow::shared(mtm);
                        settings.end_field_editing();
                        self.ivars().selected_slot.set(idx);
                        settings.refresh_all();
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
            if matches!(tag, 22..=24 | 27) && let Some(mtm) = MainThreadMarker::new() {
                SettingsWindow::shared(mtm).refresh_all();
            }
        }

        #[unsafe(method(delaySliderChanged:))]
        fn delay_slider_changed(&self, sender: &NSSlider) {
            let ms = sender.intValue().max(0);
            PreferencesStore::shared().set("windowDisplayDelay", &ms.to_string(), true);
            if let Some(mtm) = MainThreadMarker::new() {
                SettingsWindow::shared(mtm).refresh_all();
            }
        }

        #[unsafe(method(shortcutEdited:))]
        fn shortcut_edited(&self, sender: &NSTextField) {
            let slot_index = self.ivars().selected_slot.get();
            let raw = sender.stringValue().to_string();
            let store = PreferencesStore::shared();
            let prefs = store.snapshot();
            let slot = prefs.slot(slot_index);
            let tag = sender.tag();
            let (key, current) = match tag {
                40 => (PreferencesState::index_to_name("holdShortcut", slot_index), slot.hold_shortcut.as_ref()),
                41 => (PreferencesState::index_to_name("nextWindowShortcut", slot_index), slot.next_window_shortcut.as_ref()),
                42 => ("focusWindowShortcut".into(), prefs.focus_window_shortcut.as_ref()),
                43 => ("previousWindowShortcut".into(), prefs.previous_window_shortcut.as_ref()),
                44 => ("cancelShortcut".into(), prefs.cancel_shortcut.as_ref()),
                45 => ("closeWindowShortcut".into(), prefs.close_window_shortcut.as_ref()),
                46 => ("minDeminWindowShortcut".into(), prefs.min_demin_window_shortcut.as_ref()),
                47 => ("toggleFullscreenWindowShortcut".into(), prefs.toggle_fullscreen_window_shortcut.as_ref()),
                48 => ("quitAppShortcut".into(), prefs.quit_app_shortcut.as_ref()),
                49 => ("hideShowAppShortcut".into(), prefs.hide_show_app_shortcut.as_ref()),
                50 => ("searchShortcut".into(), prefs.search_shortcut.as_ref()),
                _ => return,
            };
            let raw = raw.trim();
            if raw == current.map_or("", |binding| binding.readable.as_str()) {
                return;
            }
            let Some(mtm) = MainThreadMarker::new() else { return };
            if matches!(tag, 40 | 41)
                && prefs.effective_shortcut_style(slot_index) == ShortcutStylePreference::FocusOnRelease
                && ((tag == 40 && raw.is_empty() && slot.next_window_shortcut.is_some())
                    || (tag == 41 && !raw.is_empty() && slot.hold_shortcut.is_none()))
            {
                show_shortcut_error(mtm, "A shortcut that focuses on release needs a hold modifier.");
                return;
            }
            let parsed = parse_shortcut_string(raw);
            let valid = raw.is_empty() || match tag {
                40 => parsed.key_code.is_none() && parsed.modifiers != 0
                    && raw.split('+').map(str::trim).all(is_modifier),
                41 => parsed.key_code.is_some(),
                43 => parsed.key_code.is_some() || (parsed.modifiers != 0
                    && raw.split('+').map(str::trim).all(is_modifier)),
                _ => parsed.key_code.is_some(),
            };
            if !valid {
                show_shortcut_error(mtm, match tag {
                    40 => "Enter modifier keys such as Option or Control+Shift.",
                    _ => "Enter a supported key such as Tab, F5, or Control+Shift+K.",
                });
                return;
            }
            store.set(&key, raw, true);
            sender.setStringValue(&NSString::from_str(&parsed.readable));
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
                let settings = SettingsWindow::shared(mtm);
                settings.refresh_all();
                settings.refresh_exceptions();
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
            let Some(mtm) = MainThreadMarker::new() else { return };
            let confirm = NSAlert::new(mtm);
            confirm.setMessageText(&NSString::from_str("Reset AltTab Rust settings?"));
            confirm.setInformativeText(&NSString::from_str("This restores the original shortcuts, appearance, and exception rules."));
            let cancel = confirm.addButtonWithTitle(&NSString::from_str("Cancel"));
            cancel.setKeyEquivalent(&NSString::from_str("\u{1b}"));
            let reset = confirm.addButtonWithTitle(&NSString::from_str("Reset Settings"));
            reset.setHasDestructiveAction(true);
            if confirm.runModal() != objc2_app_kit::NSAlertSecondButtonReturn {
                return;
            }
            PreferencesStore::shared().reset_all_to_defaults();
            InputDevices::shared().reload_shortcuts(&PreferencesStore::shared().snapshot());
            LoginItem::apply_current_preference();
            MenubarController::shared(mtm).apply_preferences();
            MenubarController::shared(mtm).refresh_permission_callout();
            let settings = SettingsWindow::shared(mtm);
            settings.refresh_all();
            settings.refresh_exceptions();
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

const SIDEBAR_WIDTH: f64 = 178.0;
const WINDOW_WIDTH: f64 = SIDEBAR_WIDTH + WIDTH;
const WINDOW_HEIGHT: f64 = 600.0;

const PAGES: [(&str, &str, &str); 5] = [
    (
        "General",
        "gearshape",
        "Startup, menu bar, language, and migration",
    ),
    (
        "Controls",
        "keyboard",
        "Keyboard profiles, trackpad gestures, and switcher actions",
    ),
    (
        "Appearance",
        "rectangle.on.rectangle",
        "Switcher layout, display, and animation",
    ),
    (
        "Exceptions",
        "line.3.horizontal.decrease.circle",
        "App rules for listing windows and handling shortcuts",
    ),
    ("About", "info.circle", "Version, source code, and updates"),
];

fn is_modifier(text: &str) -> bool {
    let word = text.trim().to_ascii_lowercase();
    matches!(
        word.as_str(),
        "cmd" | "command" | "opt" | "option" | "alt" | "ctrl" | "control" | "shift"
    ) || (!word.is_empty() && word.chars().all(|c| "⌘⌥⌃⇧".contains(c)))
}

fn show_shortcut_error(mtm: MainThreadMarker, message: &str) {
    SettingsWindow::shared(mtm).refresh_all();
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str("Shortcut could not be saved"));
    alert.setInformativeText(&NSString::from_str(message));
    alert.runModal();
}

pub struct SettingsWindow {
    mtm: MainThreadMarker,
    window: Retained<NSWindow>,
    target: Retained<SettingsTarget>,
    nav: Vec<Retained<NSButton>>,
    highlights: Vec<Retained<NSView>>,
    title: Retained<NSTextField>,
    subtitle: Retained<NSTextField>,
    pages: Vec<Retained<NSScrollView>>,
    refresh: Vec<Refresh>,
}

static SHARED_SETTINGS_WIN: OnceLock<usize> = OnceLock::new();

impl SettingsWindow {
    pub fn shared(mtm: MainThreadMarker) -> &'static Self {
        let ptr =
            *SHARED_SETTINGS_WIN.get_or_init(|| Box::into_raw(Box::new(Self::build(mtm))) as usize);
        unsafe { &*(ptr as *const SettingsWindow) }
    }

    fn build(mtm: MainThreadMarker) -> Self {
        let style = NSWindowStyleMask::Titled
            | NSWindowStyleMask::Closable
            | NSWindowStyleMask::Miniaturizable
            | NSWindowStyleMask::Resizable;
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                rect(140.0, 140.0, WINDOW_WIDTH, WINDOW_HEIGHT),
                style,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        window.setTitle(&NSString::from_str("AltTab Rust Settings"));
        window.setContentMinSize(CGSize::new(WINDOW_WIDTH, 440.0));
        window.setContentMaxSize(CGSize::new(WINDOW_WIDTH, 1200.0));
        window.setAutorecalculatesKeyViewLoop(true);
        unsafe { window.setReleasedWhenClosed(false) };

        let target: Retained<SettingsTarget> = unsafe {
            let alloc = SettingsTarget::alloc(mtm).set_ivars(SettingsTargetIvars::default());
            msg_send![super(alloc), init]
        };
        let root = NSView::initWithFrame(
            NSView::alloc(mtm),
            rect(0.0, 0.0, WINDOW_WIDTH, WINDOW_HEIGHT),
        );
        let sidebar = NSVisualEffectView::initWithFrame(
            NSVisualEffectView::alloc(mtm),
            rect(0.0, 0.0, SIDEBAR_WIDTH, WINDOW_HEIGHT),
        );
        sidebar.setMaterial(NSVisualEffectMaterial::Sidebar);
        sidebar.setBlendingMode(NSVisualEffectBlendingMode::WithinWindow);
        sidebar.setAutoresizingMask(NSAutoresizingMaskOptions::ViewHeightSizable);
        root.addSubview(&sidebar);

        let icon_view = NSImageView::initWithFrame(
            NSImageView::alloc(mtm),
            rect(15.0, WINDOW_HEIGHT - 60.0, 34.0, 34.0),
        );
        icon_view.setImageScaling(NSImageScaling::ScaleProportionallyUpOrDown);
        icon_view.setImage(load_app_icon().as_deref());
        icon_view.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinYMargin);
        sidebar.addSubview(&icon_view);
        let brand = label(
            mtm,
            "AltTab Rust",
            rect(54.0, WINDOW_HEIGHT - 53.0, 108.0, 20.0),
            14.0,
            true,
        );
        brand.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinYMargin);
        sidebar.addSubview(&brand);

        let mut nav = Vec::new();
        let mut highlights = Vec::new();
        for (index, (title, symbol, _)) in PAGES.iter().enumerate() {
            let y = WINDOW_HEIGHT - 108.0 - 40.0 * index as f64;
            let accent = NSColor::controlAccentColor().colorWithAlphaComponent(0.15);
            let selection = layout::card(mtm, rect(12.0, y, SIDEBAR_WIDTH - 24.0, 35.0), &accent);
            selection.setBorderWidth(0.0);
            selection.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinYMargin);
            sidebar.addSubview(&selection);
            highlights.push(Retained::into_super(selection));

            let button = unsafe {
                NSButton::buttonWithTitle_target_action(
                    &NSString::from_str(&L10n::tr(title)),
                    Some(&target),
                    Some(sel!(tabChanged:)),
                    mtm,
                )
            };
            button.setButtonType(NSButtonType::OnOff);
            button.setBordered(false);
            button.setAlignment(NSTextAlignment::Left);
            button.setImagePosition(NSCellImagePosition::ImageLeading);
            button.setImageHugsTitle(true);
            let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(
                &NSString::from_str(symbol),
                None,
            );
            button.setImage(image.as_deref());
            button.setTag(index as isize);
            button.setFrame(rect(22.0, y + 1.0, SIDEBAR_WIDTH - 44.0, 33.0));
            button.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinYMargin);
            sidebar.addSubview(&button);
            nav.push(button);
        }

        let title = label(
            mtm,
            "",
            rect(
                SIDEBAR_WIDTH + 24.0,
                WINDOW_HEIGHT - 51.0,
                WIDTH - 48.0,
                32.0,
            ),
            27.0,
            true,
        );
        let subtitle = label(
            mtm,
            "",
            rect(
                SIDEBAR_WIDTH + 24.0,
                WINDOW_HEIGHT - 77.0,
                WIDTH - 48.0,
                20.0,
            ),
            13.0,
            false,
        );
        subtitle.setTextColor(Some(&NSColor::secondaryLabelColor()));
        for field in [&title, &subtitle] {
            field.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinYMargin);
            root.addSubview(field);
        }

        let frame = rect(SIDEBAR_WIDTH, 0.0, WIDTH, WINDOW_HEIGHT - 93.0);
        let mut refresh = Vec::new();
        let mut general = Page::new(mtm, &target, &mut refresh);
        build_general(&mut general);
        let general = general.finish(frame);
        let mut controls = Page::new(mtm, &target, &mut refresh);
        build_controls(&mut controls);
        let controls = controls.finish(frame);
        let mut appearance = Page::new(mtm, &target, &mut refresh);
        build_appearance(&mut appearance);
        let appearance = appearance.finish(frame);
        let exceptions = layout::scroll(mtm, frame, &NSView::new(mtm));
        let mut about = Page::new(mtm, &target, &mut refresh);
        build_about(&mut about);
        let about = about.finish(frame);

        let settings = Self {
            mtm,
            window,
            target,
            nav,
            highlights,
            title,
            subtitle,
            pages: vec![general, controls, appearance, exceptions, about],
            refresh,
        };
        for page in &settings.pages {
            root.addSubview(page);
        }
        settings.window.setContentView(Some(&root));
        settings.refresh_all();
        settings.select_tab(0);
        settings
    }

    pub fn select_tab(&self, index: usize) {
        self.end_field_editing();
        let index = index.min(PAGES.len() - 1);
        let (title, _, subtitle) = PAGES[index];
        self.title
            .setStringValue(&NSString::from_str(&L10n::tr(title)));
        self.subtitle.setStringValue(&NSString::from_str(subtitle));
        for (i, ((page, button), highlight)) in self
            .pages
            .iter()
            .zip(&self.nav)
            .zip(&self.highlights)
            .enumerate()
        {
            let selected = i == index;
            page.setHidden(!selected);
            highlight.setHidden(!selected);
            button.setState(if selected {
                NSControlStateValueOn
            } else {
                NSControlStateValueOff
            });
            let font = if selected {
                NSFont::systemFontOfSize_weight(13.0, unsafe { NSFontWeightSemibold })
            } else {
                NSFont::systemFontOfSize(13.0)
            };
            button.setFont(Some(&font));
            let tint = if selected {
                NSColor::labelColor()
            } else {
                NSColor::secondaryLabelColor()
            };
            button.setContentTintColor(Some(&tint));
        }
        self.window.recalculateKeyViewLoop();
    }

    pub fn refresh_all(&self) {
        let prefs = PreferencesStore::shared().snapshot();
        let slot = self.target.ivars().selected_slot.get();
        for update in &self.refresh {
            update(&prefs, slot);
        }
        for ((name, _, _), button) in PAGES.iter().zip(&self.nav) {
            button.setTitle(&NSString::from_str(&L10n::tr(name)));
        }
        if let Some((name, _, _)) = PAGES
            .iter()
            .zip(&self.nav)
            .find_map(|(page, button)| (button.state() == NSControlStateValueOn).then_some(page))
        {
            self.title
                .setStringValue(&NSString::from_str(&L10n::tr(name)));
        }
    }

    fn end_field_editing(&self) {
        if self
            .window
            .firstResponder()
            .and_then(|responder| responder.downcast::<NSText>().ok())
            .is_some_and(|text| text.isFieldEditor())
        {
            self.window.makeFirstResponder(None);
        }
    }

    fn refresh_exceptions(&self) {
        let prefs = PreferencesStore::shared().snapshot();
        let mut refresh = Vec::new();
        let mut page = Page::new(self.mtm, &self.target, &mut refresh);
        if prefs.exceptions.is_empty() {
            page.note("There are no exception rules.");
        } else {
            page.group("App rules", |list| {
                for rule in &prefs.exceptions {
                    let hide = match rule.hide {
                        ExceptionHidePreference::None => "Show in switcher",
                        ExceptionHidePreference::Always => "Always hide",
                        ExceptionHidePreference::WhenNoOpenWindow => "Hide when no window is open",
                        ExceptionHidePreference::WindowTitleContains => {
                            "Hide matching window titles"
                        }
                        ExceptionHidePreference::WindowTitleDoesNotContain => {
                            "Hide non-matching window titles"
                        }
                    };
                    let ignore = match rule.ignore {
                        ExceptionIgnorePreference::None => "Shortcuts allowed",
                        ExceptionIgnorePreference::Always => "Ignore shortcuts",
                        ExceptionIgnorePreference::WhenFullscreen => {
                            "Ignore shortcuts in full screen"
                        }
                    };
                    list.detail(&rule.bundle_identifier, &format!("{hide}  ·  {ignore}"));
                }
            });
        }
        page.note("Import exception rules from AltTab in General.");
        self.pages[3].setDocumentView(Some(&page.into_document()));
    }

    pub fn show(&self) {
        self.refresh_all();
        self.refresh_exceptions();
        if !self.window.isVisible() {
            self.window.center();
        }
        #[allow(deprecated)]
        NSApplication::sharedApplication(self.mtm).activateIgnoringOtherApps(true);
        self.window.makeKeyAndOrderFront(None);
    }
}

fn build_general(page: &mut Page<'_>) {
    page.group("Startup", |group| {
        group.toggle("Launch at login", 1, |p| p.start_at_login);
    });
    page.group("Menu bar", |group| {
        group.toggle("Show menu bar icon", 2, |p| p.menubar_icon_shown);
        group.popup(
            "Icon style",
            &[
                "Outlined",
                "Filled",
                "Colored",
                "Legacy Outlined",
                "Legacy Filled",
                "Legacy Colored",
            ],
            20,
            |p, _| p.menubar_icon as usize,
        );
    });
    page.group("Language", |group| {
        let languages: Vec<_> = LanguagePreference::ALL
            .iter()
            .map(|language| language.display_name())
            .collect();
        group.popup("App language", &languages, 21, |p, _| p.language as usize);
    });
    page.group("Preferences", |group| {
        group.action(
            "Import preferences and exceptions from AltTab",
            "Import…",
            sel!(importUpstreamClicked:),
        );
        group.action(
            "Restore default preferences",
            "Reset…",
            sel!(resetPrefsClicked:),
        );
    });
}

fn build_controls(page: &mut Page<'_>) {
    page.group("Shortcut profile", |group| {
        let names: Vec<_> = (0..NUM_SHORTCUT_SLOTS)
            .map(|i| {
                if i == NUM_SHORTCUT_SLOTS - 1 {
                    "Trackpad gesture".to_string()
                } else {
                    format!("Shortcut {}", i + 1)
                }
            })
            .collect();
        let names: Vec<_> = names.iter().map(String::as_str).collect();
        group.popup("Edit profile", &names, 37, |_, slot| slot);
        group.shortcut("Hold modifiers", 40, true, |p, slot| {
            p.slot(slot).hold_shortcut.as_ref()
        });
        group.shortcut("Next window key", 41, true, |p, slot| {
            p.slot(slot).next_window_shortcut.as_ref()
        });
        group.popup(
            "When you release the shortcut",
            &[
                "Focus selected window",
                "Leave switcher open",
                "Open search",
            ],
            31,
            |p, slot| p.effective_shortcut_style(slot) as usize,
        );
    });
    page.note("Enter key names such as Option or Shift+Tab, then press Return. A blank field clears the binding.");
    page.group("Windows in this profile", |group| {
        group.popup(
            "Apps to show",
            &[
                "All apps",
                "Active app",
                "Other apps",
                "Window under pointer",
                "App under pointer",
            ],
            32,
            |p, slot| p.slot(slot).apps_to_show as usize,
        );
        group.popup(
            "Spaces to show",
            &["All Spaces", "Visible Spaces", "Non-visible Spaces"],
            33,
            |p, slot| p.slot(slot).spaces_to_show as usize,
        );
        group.popup(
            "Minimized windows",
            &["Show", "Hide", "Show at the end"],
            34,
            |p, slot| p.slot(slot).show_minimized_windows as usize,
        );
        group.popup(
            "Hidden windows",
            &["Show", "Hide", "Show at the end"],
            35,
            |p, slot| p.slot(slot).show_hidden_windows as usize,
        );
        group.popup(
            "Window order",
            &[
                "Recently focused",
                "Recently created",
                "Alphabetical",
                "Space",
            ],
            36,
            |p, slot| p.slot(slot).window_order as usize,
        );
    });
    page.group("Navigation", |group| {
        group.popup(
            "Trackpad gesture",
            &[
                "Off",
                "3 fingers, horizontal",
                "3 fingers, vertical",
                "4 fingers, horizontal",
                "4 fingers, vertical",
            ],
            28,
            |p, _| p.next_window_gesture as usize,
        );
        group.toggle("Trackpad haptic feedback", 7, |p| {
            p.trackpad_haptic_feedback_enabled
        });
        group.toggle("Navigate with arrow keys", 3, |p| p.arrow_keys_enabled);
        group.toggle("Navigate with Vim keys (HJKL)", 4, |p| p.vim_keys_enabled);
        group.toggle("Select windows on pointer hover", 5, |p| {
            p.mouse_hover_enabled
        });
        group.popup(
            "Move pointer to focused window",
            &["Never", "Always", "On a different screen"],
            29,
            |p, _| p.cursor_follow_focus as usize,
        );
        group.toggle("Show search hint", 6, |p| p.show_search_hint);
    });
    page.group("Keys while the switcher is open", |group| {
        group.shortcut("Focus selected window", 42, false, |p, _| {
            p.focus_window_shortcut.as_ref()
        });
        group.shortcut("Previous window", 43, false, |p, _| {
            p.previous_window_shortcut.as_ref()
        });
        group.shortcut("Cancel", 44, false, |p, _| p.cancel_shortcut.as_ref());
        group.shortcut("Close window", 45, false, |p, _| {
            p.close_window_shortcut.as_ref()
        });
        group.shortcut("Toggle minimize", 46, false, |p, _| {
            p.min_demin_window_shortcut.as_ref()
        });
        group.shortcut("Toggle full screen", 47, false, |p, _| {
            p.toggle_fullscreen_window_shortcut.as_ref()
        });
        group.shortcut("Quit app", 48, false, |p, _| p.quit_app_shortcut.as_ref());
        group.shortcut("Toggle app visibility", 49, false, |p, _| {
            p.hide_show_app_shortcut.as_ref()
        });
        group.shortcut("Search", 50, false, |p, _| p.search_shortcut.as_ref());
    });
}

fn build_appearance(page: &mut Page<'_>) {
    page.group("Switcher preview", |group| {
        let mut preview = None;
        group.custom(140.0, |mtm, frame| {
            let sample = AppearancePreview::new(mtm, frame);
            let view = sample.view().retain();
            preview = Some(sample);
            view
        });
        if let Some(preview) = preview {
            group.bind(Box::new(move |prefs, _| preview.update(prefs)));
        }
        group.popup(
            "Layout",
            &["Thumbnails", "App icons", "Titles"],
            22,
            |p, _| p.appearance_style as usize,
        );
        group.popup("Size", &["Small", "Medium", "Large", "Auto"], 23, |p, _| {
            p.appearance_size as usize
        });
        group.popup("Theme", &["Light", "Dark", "System"], 24, |p, _| {
            p.appearance_theme as usize
        });
    });
    page.group("Window details", |group| {
        group.popup(
            "Show on display",
            &[
                "Active display",
                "Display under pointer",
                "Menu bar display",
            ],
            25,
            |p, _| p.show_on_screen as usize,
        );
        group.popup(
            "Title content",
            &["Window title", "App name", "App and window title"],
            27,
            |p, _| p.show_titles as usize,
        );
        group.popup(
            "Truncate titles at",
            &["Start", "Middle", "End"],
            26,
            |p, _| p.title_truncation as usize,
        );
        group.toggle("Hide thumbnails", 8, |p| p.hide_thumbnails);
        group.toggle("Hide Space numbers", 9, |p| p.hide_space_number_labels);
        group.toggle("Hide status icons", 10, |p| p.hide_status_icons);
        group.toggle("Hide window control buttons", 11, |p| {
            p.hide_colored_circles
        });
        group.toggle("Preview selected window", 12, |p| p.preview_selected_window);
    });
    page.group("Timing", |group| {
        group.delay();
        group.toggle("Fade out switcher", 13, |p| p.fade_out_animation);
        group.toggle("Fade in window preview", 14, |p| {
            p.preview_fade_in_animation
        });
    });
}

fn build_about(page: &mut Page<'_>) {
    page.group("AltTab Rust", |group| {
        group.detail(
            &format!("Version {}", env!("CARGO_PKG_VERSION")),
            "A native window switcher for macOS, licensed under GPL-3.0.",
        );
        group.action(
            "Source code and contributions",
            "View on GitHub",
            sel!(openGithubClicked:),
        );
    });
    page.group("Updates", |group| {
        group.popup(
            "When an update is available",
            &["Check manually", "Check automatically", "Prompt to install"],
            30,
            |p, _| p.update_policy as usize,
        );
        group.action(
            "Get the latest release information",
            "Check for Updates…",
            sel!(checkUpdatesClicked:),
        );
    });
}
