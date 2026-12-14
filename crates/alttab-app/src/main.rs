//! AltTab Rust native macOS application entrypoint.
//! Handles pre-AppKit CLI commands, App Nap suppression, signal-safe cleanup, single-instance
//! checks, permissions onboarding gate, background trackers, and native Cocoa run loop.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::Duration;

use alttab_core::types::SymbolicHotKey;
use alttab_macos::cli::{start_cli_server, stop_cli_server, try_run_cli_client};
use alttab_macos::ffi::hiservices::set_global_ax_timeout;
use alttab_macos::ffi::skylight::set_native_command_tab_enabled;
use alttab_macos::input_devices::InputDevices;
use alttab_macos::login_item::LoginItem;
use alttab_macos::permissions::SystemPermissions;
use alttab_macos::schedulers::ActiveWindowCaptures;
use alttab_macos::updater::AppUpdater;
use alttab_macos::window_discovery::WindowTracker;
use alttab_ui::hud::tiles_panel::SwitcherController;
use alttab_ui::log_buffer::LogBuffer;
use alttab_ui::menubar::MenubarController;
use alttab_ui::secondary::permissions_window::PermissionsWindow;
use alttab_ui::settings::SettingsWindow;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate,
    NSApplicationTerminateReply, NSRunningApplication,
};
use objc2_foundation::{
    NSActivityOptions, NSBundle, NSNotification, NSObject, NSObjectProtocol, NSProcessInfo,
    NSString,
};

const APP_BUNDLE_ID: &str = "io.github.krishpotanwar.alttab-rust";
static CLEANED_UP: AtomicBool = AtomicBool::new(false);
static RUNTIME_STARTED: AtomicBool = AtomicBool::new(false);
static APP_NAP_ACTIVITY: OnceLock<usize> = OnceLock::new();

#[derive(Default)]
struct AppDelegateIvars;

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = AppDelegateIvars]
    struct AppDelegate;

    unsafe impl NSObjectProtocol for AppDelegate {}

    unsafe impl NSApplicationDelegate for AppDelegate {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn application_did_finish_launching(&self, _notification: &NSNotification) {
            let Some(mtm) = MainThreadMarker::new() else {
                return;
            };
            tracing::info!("AltTab Rust v{} launching", env!("CARGO_PKG_VERSION"));
            set_global_ax_timeout(1.0);

            MenubarController::shared(mtm).apply_preferences();
            let _ = SwitcherController::shared(mtm);

            SystemPermissions::ensure_permissions_granted(
                || {
                    start_granted_runtime();
                },
                || {
                    if let Some(mtm) = MainThreadMarker::new() {
                        PermissionsWindow::shared(mtm).show();
                        MenubarController::shared(mtm).refresh_permission_callout();
                    }
                },
            );
        }

        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn application_should_handle_reopen_has_visible_windows(
            &self,
            _sender: &NSApplication,
            _has_visible_windows: bool,
        ) -> bool {
            if let Some(mtm) = MainThreadMarker::new() {
                SettingsWindow::shared(mtm).show();
            }
            false
        }

        #[unsafe(method(applicationShouldTerminateAfterLastWindowClosed:))]
        fn application_should_terminate_after_last_window_closed(
            &self,
            _sender: &NSApplication,
        ) -> bool {
            false
        }

        #[unsafe(method(applicationDidChangeScreenParameters:))]
        fn application_did_change_screen_parameters(&self, _notification: &NSNotification) {
            if let Some(mtm) = MainThreadMarker::new() {
                let ctrl = SwitcherController::shared(mtm);
                if ctrl.is_active() {
                    ctrl.hide_ui(false);
                }
                MenubarController::shared(mtm).apply_preferences();
            }
        }

        #[unsafe(method(applicationShouldTerminate:))]
        fn application_should_terminate(
            &self,
            _sender: &NSApplication,
        ) -> NSApplicationTerminateReply {
            shutdown_cleanup();
            NSApplicationTerminateReply::TerminateNow
        }

        #[unsafe(method(applicationWillTerminate:))]
        fn application_will_terminate(&self, _notification: &NSNotification) {
            shutdown_cleanup();
        }
    }
);

fn start_granted_runtime() {
    if RUNTIME_STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    PermissionsWindow::close_if_created(mtm);

    let ctrl = SwitcherController::shared(mtm);
    ctrl.install_input_and_tracker_hooks();

    WindowTracker::shared().start();
    start_cli_server(|cmd| {
        if let Some(mtm) = MainThreadMarker::new() {
            SwitcherController::shared(mtm).handle_cli_command(cmd)
        } else {
            r#"{"error":"not on main thread"}"#.to_string()
        }
    });
    LoginItem::apply_current_preference();
    AppUpdater::start_background_schedule();
    MenubarController::shared(mtm).refresh_permission_callout();

    tracing::info!("AltTab Rust background runtime active");
}

fn shutdown_cleanup() {
    if CLEANED_UP.swap(true, Ordering::AcqRel) {
        return;
    }
    tracing::info!("Shutting down AltTab Rust cleanly");
    InputDevices::shared().restore_native_hotkeys_for_shutdown();
    set_native_command_tab_enabled(true, &SymbolicHotKey::ALL);
    stop_cli_server();
    ActiveWindowCaptures::shared().drain(Duration::from_secs(5));
}

fn install_signal_handler() {
    unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, libc::SIGTERM);
        libc::sigaddset(&mut set, libc::SIGINT);
        libc::sigaddset(&mut set, libc::SIGHUP);
        libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());

        let _ = std::thread::Builder::new()
            .name("alttab-signal-waiter".to_string())
            .spawn(move || {
                let mut sig: libc::c_int = 0;
                loop {
                    if libc::sigwait(&set, &mut sig) == 0 {
                        tracing::info!("Received signal {sig}, cleaning up before exit");
                        shutdown_cleanup();
                        libc::_exit(0);
                    }
                }
            });
    }
}

fn another_bundled_instance_running() -> bool {
    let Some(bundle_id) = NSBundle::mainBundle().bundleIdentifier() else {
        return false;
    };
    let bid_str = bundle_id.to_string();
    if bid_str != APP_BUNDLE_ID {
        return false;
    }
    let self_pid = std::process::id() as i32;
    let apps = NSRunningApplication::runningApplicationsWithBundleIdentifier(&bundle_id);
    apps.iter().any(|app| app.processIdentifier() != self_pid)
}

fn prevent_app_nap() {
    let info = NSProcessInfo::processInfo();
    let token = info.beginActivityWithOptions_reason(
        NSActivityOptions::UserInitiatedAllowingIdleSystemSleep,
        &NSString::from_str("Maintain hotkey responsiveness and window switcher inventory"),
    );
    let _ = APP_NAP_ACTIVITY.set(Retained::into_raw(token) as usize);
}

fn main() {
    if let Some(exit_code) = try_run_cli_client() {
        std::process::exit(exit_code);
    }

    LogBuffer::install_global_subscriber();
    install_signal_handler();

    if another_bundled_instance_running() {
        tracing::info!("Another instance of {APP_BUNDLE_ID} is already running; exiting");
        return;
    }

    prevent_app_nap();

    let mtm = MainThreadMarker::new().expect("AltTab Rust must launch on main thread");
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);

    let delegate: Retained<AppDelegate> = unsafe {
        let alloc = AppDelegate::alloc(mtm).set_ivars(AppDelegateIvars);
        msg_send![super(alloc), init]
    };
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));

    app.run();
}
