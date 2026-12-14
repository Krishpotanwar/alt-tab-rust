//! Native macOS menubar status item, Screen Recording callout, and action dispatch.

use std::cell::RefCell;
use std::sync::OnceLock;

use alttab_core::onboarding::{DependentFeatures, PermissionCalloutResolver, PermissionStatus};
use alttab_core::preferences::AppearanceStylePreference;
use alttab_macos::permissions::SystemPermissions;
use alttab_macos::preferences_store::PreferencesStore;
use alttab_macos::updater::{AppUpdater, UpdateCheckResult};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, sel, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAlert, NSApplication, NSBezelStyle, NSButton, NSColor, NSImage, NSMenu, NSMenuItem,
    NSSquareStatusItemLength, NSStatusBar, NSStatusItem, NSTextField, NSView,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSObjectProtocol, NSString};

use crate::hud::tiles_panel::SwitcherController;
use crate::l10n::{load_menubar_icon, L10n};
use crate::secondary::debug_logs_window::DebugLogsWindow;
use crate::secondary::permissions_window::PermissionsWindow;
use crate::settings::SettingsWindow;

#[derive(Default)]
pub struct MenubarTargetIvars;

define_class!(
    #[unsafe(super(objc2_foundation::NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = MenubarTargetIvars]
    pub struct MenubarTarget;

    unsafe impl NSObjectProtocol for MenubarTarget {}

    impl MenubarTarget {
        #[unsafe(method(showSwitcher:))]
        fn show_switcher(&self, _sender: Option<&AnyObject>) {
            if let Some(mtm) = MainThreadMarker::new() {
                SwitcherController::shared(mtm).summon_or_cycle(0, false, false, true);
            }
        }

        #[unsafe(method(openSettings:))]
        fn open_settings(&self, _sender: Option<&AnyObject>) {
            if let Some(mtm) = MainThreadMarker::new() {
                SettingsWindow::shared(mtm).show();
            }
        }

        #[unsafe(method(checkForUpdates:))]
        fn check_for_updates(&self, _sender: Option<&AnyObject>) {
            AppUpdater::check_now(|res| {
                let Some(mtm) = MainThreadMarker::new() else {
                    return;
                };
                let alert = NSAlert::new(mtm);
                match res {
                    UpdateCheckResult::UpToDate { current } => {
                        alert.setMessageText(&NSString::from_str(&L10n::tr("Up to date")));
                        alert.setInformativeText(&NSString::from_str(&format!(
                            "AltTab Rust {current} is the newest version available."
                        )));
                        alert.runModal();
                    }
                    UpdateCheckResult::UpdateAvailable { latest, url } => {
                        alert.setMessageText(&NSString::from_str(&format!(
                            "AltTab Rust {latest} is available"
                        )));
                        alert.setInformativeText(&NSString::from_str(
                            "Click OK to open the GitHub Release page in your browser.",
                        ));
                        alert.addButtonWithTitle(&NSString::from_str("Open Release"));
                        alert.addButtonWithTitle(&NSString::from_str("Later"));
                        let resp = alert.runModal();
                        if resp == objc2_app_kit::NSAlertFirstButtonReturn {
                            AppUpdater::open_releases_page(Some(&url));
                        }
                    }
                    UpdateCheckResult::Failed(err) => {
                        alert.setMessageText(&NSString::from_str("Update check failed"));
                        alert.setInformativeText(&NSString::from_str(&err));
                        alert.runModal();
                    }
                }
            });
        }

        #[unsafe(method(checkPermissions:))]
        fn check_permissions(&self, _sender: Option<&AnyObject>) {
            if let Some(mtm) = MainThreadMarker::new() {
                SystemPermissions::trigger_recheck();
                PermissionsWindow::shared(mtm).show();
            }
        }

        #[unsafe(method(grantScreenRecording:))]
        fn grant_screen_recording(&self, _sender: Option<&AnyObject>) {
            if let Some(mtm) = MainThreadMarker::new() {
                PermissionsWindow::shared(mtm).show();
                SystemPermissions::request_screen_recording();
                SystemPermissions::unwaive_screen_recording();
            }
        }

        #[unsafe(method(showAbout:))]
        fn show_about(&self, _sender: Option<&AnyObject>) {
            if let Some(mtm) = MainThreadMarker::new() {
                let w = SettingsWindow::shared(mtm);
                w.select_tab(4);
                w.show();
            }
        }

        #[unsafe(method(showDebugLogs:))]
        fn show_debug_logs(&self, _sender: Option<&AnyObject>) {
            if let Some(mtm) = MainThreadMarker::new() {
                DebugLogsWindow::shared(mtm).show();
            }
        }

        #[unsafe(method(quitApp:))]
        fn quit_app(&self, _sender: Option<&AnyObject>) {
            if let Some(mtm) = MainThreadMarker::new() {
                NSApplication::sharedApplication(mtm).terminate(None);
            }
        }
    }
);

pub struct MenubarController {
    mtm: MainThreadMarker,
    target: Retained<MenubarTarget>,
    menu: Retained<NSMenu>,
    status_item: RefCell<Option<Retained<NSStatusItem>>>,
    callout_item: Retained<NSMenuItem>,
    callout_sep: Retained<NSMenuItem>,
    callout_label: Retained<NSTextField>,
}

static SHARED_MENUBAR: OnceLock<usize> = OnceLock::new();

impl MenubarController {
    pub fn shared(mtm: MainThreadMarker) -> &'static Self {
        let ptr = *SHARED_MENUBAR.get_or_init(|| {
            let b = Box::new(Self::build(mtm));
            Box::into_raw(b) as usize
        });
        unsafe { &*(ptr as *const MenubarController) }
    }

    pub fn refresh_permission_callout_if_created(mtm: MainThreadMarker) {
        if let Some(&ptr) = SHARED_MENUBAR.get() {
            let _ = mtm;
            let inst = unsafe { &*(ptr as *const MenubarController) };
            inst.refresh_permission_callout();
        }
    }

    fn build(mtm: MainThreadMarker) -> Self {
        let target: Retained<MenubarTarget> = unsafe {
            let alloc = MenubarTarget::alloc(mtm).set_ivars(MenubarTargetIvars);
            msg_send![super(alloc), init]
        };

        let menu = NSMenu::new(mtm);
        menu.setTitle(&NSString::from_str("AltTab Rust"));

        let (callout_item, callout_sep, callout_label) = make_permission_callout(mtm, &target);
        menu.addItem(&callout_item);
        menu.addItem(&callout_sep);

        add_item(&menu, &L10n::tr("Show"), sel!(showSwitcher:), "", &target, mtm);
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        add_item(&menu, &L10n::tr("Settings…"), sel!(openSettings:), ",", &target, mtm);
        add_item(
            &menu,
            &L10n::tr("Check for updates…"),
            sel!(checkForUpdates:),
            "",
            &target,
            mtm,
        );
        add_item(
            &menu,
            &L10n::tr("Check permissions…"),
            sel!(checkPermissions:),
            "",
            &target,
            mtm,
        );
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        add_item(&menu, "About AltTab Rust", sel!(showAbout:), "", &target, mtm);
        add_item(&menu, "Debug Logs", sel!(showDebugLogs:), "", &target, mtm);
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        add_item(&menu, "Quit AltTab Rust", sel!(quitApp:), "q", &target, mtm);

        let ctrl = Self {
            mtm,
            target,
            menu,
            status_item: RefCell::new(None),
            callout_item,
            callout_sep,
            callout_label,
        };
        ctrl.apply_preferences();
        ctrl.refresh_permission_callout();
        ctrl
    }

    pub fn apply_preferences(&self) {
        let prefs = PreferencesStore::shared().snapshot();
        if !prefs.menubar_icon_shown {
            if let Some(item) = self.status_item.borrow_mut().take() {
                NSStatusBar::systemStatusBar().removeStatusItem(&item);
            }
            return;
        }
        let mut slot = self.status_item.borrow_mut();
        if slot.is_none() {
            let item = NSStatusBar::systemStatusBar()
                .statusItemWithLength(NSSquareStatusItemLength);
            item.setMenu(Some(&self.menu));
            *slot = Some(item);
        }
        if let Some(ref item) = *slot
            && let Some(btn) = item.button(self.mtm)
        {
            if let Some(img) = load_menubar_icon(prefs.menubar_icon) {
                btn.setImage(Some(&img));
            } else {
                btn.setTitle(&NSString::from_str("⌥⇥"));
            }
        }
    }

    pub fn refresh_permission_callout(&self) {
        let prefs = PreferencesStore::shared().snapshot();
        let sr_granted = SystemPermissions::screen_recording_status() == PermissionStatus::Granted;
        let uses_thumbnails = (0..prefs.shortcut_count)
            .any(|i| prefs.effective_appearance_style(i) == AppearanceStylePreference::Thumbnails);
        let uses_previews = prefs.any_shortcut_uses_preview();
        let dep = PermissionCalloutResolver::dependent_features(uses_thumbnails, uses_previews);
        let show = PermissionCalloutResolver::should_show_callout(sr_granted, dep);

        self.callout_item.setHidden(!show);
        self.callout_sep.setHidden(!show);
        if show {
            let copy = match dep {
                DependentFeatures::Both => {
                    "Screen Recording is disabled: Thumbnails and Window Previews are unavailable."
                }
                DependentFeatures::Thumbnails => {
                    "Screen Recording is disabled: Window Thumbnails are unavailable."
                }
                DependentFeatures::Previews => {
                    "Screen Recording is disabled: Window Previews are unavailable."
                }
                DependentFeatures::None => "",
            };
            self.callout_label.setStringValue(&NSString::from_str(copy));
        }
    }

    pub fn open_debug_logs(&self) {
        DebugLogsWindow::shared(self.mtm).show();
    }

    pub fn unused_ref(&self) -> &Retained<MenubarTarget> {
        &self.target
    }
}

fn add_item(
    menu: &NSMenu,
    title: &str,
    action: objc2::runtime::Sel,
    key: &str,
    target: &MenubarTarget,
    mtm: MainThreadMarker,
) {
    let item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(title),
            Some(action),
            &NSString::from_str(key),
        )
    };
    unsafe { item.setTarget(Some(target)) };
    menu.addItem(&item);
}

fn make_permission_callout(
    mtm: MainThreadMarker,
    target: &MenubarTarget,
) -> (Retained<NSMenuItem>, Retained<NSMenuItem>, Retained<NSTextField>) {
    let item = NSMenuItem::new(mtm);
    let container = NSView::initWithFrame(
        NSView::alloc(mtm),
        CGRect::new(CGPoint::ZERO, CGSize::new(260.0, 68.0)),
    );
    let lbl = NSTextField::wrappingLabelWithString(&NSString::from_str(""), mtm);
    lbl.setTextColor(Some(&NSColor::secondaryLabelColor()));
    lbl.setFrame(CGRect::new(
        CGPoint::new(14.0, 30.0),
        CGSize::new(232.0, 32.0),
    ));

    let btn = unsafe {
        NSButton::buttonWithTitle_target_action(
            &NSString::from_str(&L10n::tr("Grant permission")),
            Some(target),
            Some(sel!(grantScreenRecording:)),
            mtm,
        )
    };
    btn.setBezelStyle(NSBezelStyle::Push);
    btn.setFrame(CGRect::new(
        CGPoint::new(14.0, 4.0),
        CGSize::new(150.0, 24.0),
    ));

    container.addSubview(&lbl);
    container.addSubview(&btn);
    item.setView(Some(&container));
    let sep = NSMenuItem::separatorItem(mtm);
    (item, sep, lbl)
}

fn _keep_nsimage(_: Option<Retained<NSImage>>) {}
