//! First-run macOS permission onboarding window driven by `PermissionFlow`.

use std::cell::RefCell;
use std::sync::OnceLock;

use alttab_core::onboarding::{PermissionFlow, PermissionPrimaryAction, PermissionStatus, PermissionStep};
use alttab_macos::permissions::SystemPermissions;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, sel, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSBackingStoreType, NSBezelStyle, NSButton, NSColor, NSFont, NSFontWeightBold,
    NSFontWeightSemibold, NSTextField, NSView, NSWindow, NSWindowStyleMask,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSObjectProtocol, NSString};

use crate::l10n::{load_illustration_scene_names, L10n};

#[derive(Default)]
pub struct PermissionsTargetIvars;

define_class!(
    #[unsafe(super(objc2_foundation::NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = PermissionsTargetIvars]
    pub struct PermissionsTarget;

    unsafe impl NSObjectProtocol for PermissionsTarget {}

    impl PermissionsTarget {
        #[unsafe(method(primaryClicked:))]
        fn primary_clicked(&self, _sender: Option<&AnyObject>) {
            let ax = SystemPermissions::accessibility_status();
            let sr = SystemPermissions::screen_recording_status();
            match PermissionFlow::primary_action(ax, sr) {
                PermissionPrimaryAction::Close => {
                    if let Some(mtm) = MainThreadMarker::new() {
                        PermissionsWindow::shared(mtm).close();
                    }
                }
                PermissionPrimaryAction::Grant => {
                    match PermissionFlow::live_step(ax, sr) {
                        Some(PermissionStep::Accessibility) => {
                            SystemPermissions::request_accessibility();
                        }
                        Some(PermissionStep::ScreenRecording) => {
                            SystemPermissions::request_screen_recording();
                        }
                        None => {}
                    }
                }
            }
        }

        #[unsafe(method(waiveClicked:))]
        fn waive_clicked(&self, _sender: Option<&AnyObject>) {
            SystemPermissions::waive_screen_recording();
            if let Some(mtm) = MainThreadMarker::new() {
                PermissionsWindow::shared(mtm).refresh();
            }
        }

        #[unsafe(method(grantSkippedSr:))]
        fn grant_skipped_sr(&self, _sender: Option<&AnyObject>) {
            SystemPermissions::request_screen_recording();
            SystemPermissions::unwaive_screen_recording();
        }

        #[unsafe(method(recheckClicked:))]
        fn recheck_clicked(&self, _sender: Option<&AnyObject>) {
            SystemPermissions::trigger_recheck();
            if let Some(mtm) = MainThreadMarker::new() {
                PermissionsWindow::shared(mtm).refresh();
            }
        }

        #[unsafe(method(quitClicked:))]
        fn quit_clicked(&self, _sender: Option<&AnyObject>) {
            if let Some(mtm) = MainThreadMarker::new() {
                NSApplication::sharedApplication(mtm).terminate(None);
            }
        }
    }
);

pub struct PermissionsWindow {
    mtm: MainThreadMarker,
    window: Retained<NSWindow>,
    _target: Retained<PermissionsTarget>,
    ax_card: CardWidgets,
    sr_card: CardWidgets,
    primary_btn: Retained<NSButton>,
    waive_btn: Retained<NSButton>,
    quit_btn: Retained<NSButton>,
}

struct CardWidgets {
    box_view: Retained<NSView>,
    status_lbl: Retained<NSTextField>,
    desc_lbl: Retained<NSTextField>,
    grant_after_skip_btn: Option<Retained<NSButton>>,
    expanded_height: RefCell<f64>,
}

static SHARED_PERM_WIN: OnceLock<usize> = OnceLock::new();

impl PermissionsWindow {
    pub fn shared(mtm: MainThreadMarker) -> &'static Self {
        let ptr = *SHARED_PERM_WIN.get_or_init(|| {
            let b = Box::new(Self::build(mtm));
            Box::into_raw(b) as usize
        });
        unsafe { &*(ptr as *const PermissionsWindow) }
    }

    pub fn refresh_if_created(mtm: MainThreadMarker) {
        if let Some(&ptr) = SHARED_PERM_WIN.get() {
            let _ = mtm;
            let inst = unsafe { &*(ptr as *const PermissionsWindow) };
            inst.refresh();
        }
    }

    pub fn close_if_created(mtm: MainThreadMarker) {
        if let Some(&ptr) = SHARED_PERM_WIN.get() {
            let _ = mtm;
            let inst = unsafe { &*(ptr as *const PermissionsWindow) };
            inst.close();
        }
    }

    fn build(mtm: MainThreadMarker) -> Self {
        let style = NSWindowStyleMask::Titled | NSWindowStyleMask::FullSizeContentView;
        let win = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                CGRect::new(CGPoint::new(200.0, 200.0), CGSize::new(500.0, 440.0)),
                style,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        win.setTitle(&NSString::from_str(&L10n::tr(
            "AltTab requires some permissions",
        )));
        win.setMovableByWindowBackground(true);
        unsafe {
            win.setReleasedWhenClosed(false);
        }

        let target: Retained<PermissionsTarget> = unsafe {
            let alloc = PermissionsTarget::alloc(mtm).set_ivars(PermissionsTargetIvars);
            msg_send![super(alloc), init]
        };

        let root = NSView::initWithFrame(
            NSView::alloc(mtm),
            CGRect::new(CGPoint::ZERO, CGSize::new(500.0, 440.0)),
        );

        let scenes = load_illustration_scene_names();
        let scene_note = if scenes.is_empty() {
            String::new()
        } else {
            format!(" ({} onboarding scenes ready)", scenes.len())
        };

        let header = NSTextField::labelWithString(
            &NSString::from_str(&format!("AltTab Rust Permissions{scene_note}")),
            mtm,
        );
        header.setFont(Some(&NSFont::systemFontOfSize_weight(17.0, unsafe {
            NSFontWeightBold
        })));
        header.setFrame(CGRect::new(
            CGPoint::new(24.0, 396.0),
            CGSize::new(452.0, 24.0),
        ));
        root.addSubview(&header);

        let ax_card = build_card(
            mtm,
            &target,
            "1. Accessibility (Required)",
            "Allows AltTab Rust to observe window focus events, read titles, and switch or close windows.",
            CGRect::new(CGPoint::new(24.0, 240.0), CGSize::new(452.0, 140.0)),
            false,
        );
        let sr_card = build_card(
            mtm,
            &target,
            "2. Screen Recording (Optional)",
            "Allows AltTab Rust to capture sharp live window thumbnails and full-resolution Previews.",
            CGRect::new(CGPoint::new(24.0, 80.0), CGSize::new(452.0, 140.0)),
            true,
        );
        root.addSubview(&ax_card.box_view);
        root.addSubview(&sr_card.box_view);

        let quit_btn = unsafe {
            NSButton::buttonWithTitle_target_action(
                &NSString::from_str(&L10n::tr("Quit")),
                Some(&target),
                Some(sel!(quitClicked:)),
                mtm,
            )
        };
        quit_btn.setBezelStyle(NSBezelStyle::Push);
        quit_btn.setFrame(CGRect::new(
            CGPoint::new(24.0, 20.0),
            CGSize::new(80.0, 30.0),
        ));

        let waive_btn = unsafe {
            NSButton::buttonWithTitle_target_action(
                &NSString::from_str("Continue without thumbnails"),
                Some(&target),
                Some(sel!(waiveClicked:)),
                mtm,
            )
        };
        waive_btn.setBezelStyle(NSBezelStyle::Push);
        waive_btn.setFrame(CGRect::new(
            CGPoint::new(116.0, 20.0),
            CGSize::new(210.0, 30.0),
        ));

        let recheck_btn = unsafe {
            NSButton::buttonWithTitle_target_action(
                &NSString::from_str("Re-check"),
                Some(&target),
                Some(sel!(recheckClicked:)),
                mtm,
            )
        };
        recheck_btn.setBezelStyle(NSBezelStyle::Push);
        recheck_btn.setFrame(CGRect::new(
            CGPoint::new(330.0, 20.0),
            CGSize::new(72.0, 30.0),
        ));

        let primary_btn = unsafe {
            NSButton::buttonWithTitle_target_action(
                &NSString::from_str(&L10n::tr("Grant permission")),
                Some(&target),
                Some(sel!(primaryClicked:)),
                mtm,
            )
        };
        primary_btn.setBezelStyle(NSBezelStyle::Push);
        primary_btn.setFrame(CGRect::new(
            CGPoint::new(406.0, 20.0),
            CGSize::new(78.0, 30.0),
        ));

        root.addSubview(&quit_btn);
        root.addSubview(&waive_btn);
        root.addSubview(&recheck_btn);
        root.addSubview(&primary_btn);

        win.setContentView(Some(&root));

        let inst = Self {
            mtm,
            window: win,
            _target: target,
            ax_card,
            sr_card,
            primary_btn,
            waive_btn,
            quit_btn,
        };
        inst.refresh();
        inst
    }

    pub fn show(&self) {
        self.refresh();
        self.window.center();
        #[allow(deprecated)]
        NSApplication::sharedApplication(self.mtm).activateIgnoringOtherApps(true);
        self.window.makeKeyAndOrderFront(None);
    }

    pub fn close(&self) {
        self.window.orderOut(None);
    }

    pub fn refresh(&self) {
        let ax = SystemPermissions::accessibility_status();
        let sr = SystemPermissions::screen_recording_status();
        update_card_status(&self.ax_card, PermissionStep::Accessibility, ax, sr);
        update_card_status(&self.sr_card, PermissionStep::ScreenRecording, ax, sr);

        let show_waive = PermissionFlow::shows_waive_option(ax, sr);
        self.waive_btn.setHidden(!show_waive);
        self.quit_btn
            .setHidden(PermissionFlow::is_complete(ax, sr));

        let primary_title = match PermissionFlow::primary_action(ax, sr) {
            PermissionPrimaryAction::Grant => "Grant",
            PermissionPrimaryAction::Close => "Close",
        };
        self.primary_btn
            .setTitle(&NSString::from_str(primary_title));
    }
}

fn build_card(
    mtm: MainThreadMarker,
    target: &PermissionsTarget,
    title: &str,
    description: &str,
    frame: CGRect,
    with_grant_after_skip: bool,
) -> CardWidgets {
    let box_view = NSView::initWithFrame(NSView::alloc(mtm), frame);
    box_view.setWantsLayer(true);
    if let Some(layer) = box_view.layer() {
        layer.setCornerRadius(10.0);
        layer.setBorderWidth(1.0);
        layer.setBorderColor(Some(&NSColor::separatorColor().CGColor()));
        layer.setBackgroundColor(Some(
            &NSColor::controlBackgroundColor()
                .colorWithAlphaComponent(0.6)
                .CGColor(),
        ));
    }
    let title_lbl = NSTextField::labelWithString(&NSString::from_str(title), mtm);
    title_lbl.setFont(Some(&NSFont::systemFontOfSize_weight(14.0, unsafe {
        NSFontWeightSemibold
    })));
    title_lbl.setFrame(CGRect::new(
        CGPoint::new(14.0, frame.size.height - 32.0),
        CGSize::new(280.0, 20.0),
    ));

    let status_lbl = NSTextField::labelWithString(&NSString::from_str(""), mtm);
    status_lbl.setAlignment(objc2_app_kit::NSTextAlignment::Right);
    status_lbl.setFrame(CGRect::new(
        CGPoint::new(frame.size.width - 150.0, frame.size.height - 32.0),
        CGSize::new(136.0, 20.0),
    ));

    let desc_lbl = NSTextField::wrappingLabelWithString(&NSString::from_str(description), mtm);
    desc_lbl.setTextColor(Some(&NSColor::secondaryLabelColor()));
    desc_lbl.setFrame(CGRect::new(
        CGPoint::new(14.0, 14.0),
        CGSize::new(frame.size.width - 28.0, frame.size.height - 54.0),
    ));

    box_view.addSubview(&title_lbl);
    box_view.addSubview(&status_lbl);
    box_view.addSubview(&desc_lbl);

    let grant_after_skip_btn = if with_grant_after_skip {
        let btn = unsafe {
            NSButton::buttonWithTitle_target_action(
                &NSString::from_str("Grant after all"),
                Some(target),
                Some(sel!(grantSkippedSr:)),
                mtm,
            )
        };
        btn.setBezelStyle(NSBezelStyle::Push);
        btn.setFrame(CGRect::new(
            CGPoint::new(14.0, 10.0),
            CGSize::new(130.0, 24.0),
        ));
        btn.setHidden(true);
        box_view.addSubview(&btn);
        Some(btn)
    } else {
        None
    };

    CardWidgets {
        box_view,
        status_lbl,
        desc_lbl,
        grant_after_skip_btn,
        expanded_height: RefCell::new(frame.size.height),
    }
}

fn update_card_status(
    card: &CardWidgets,
    step: PermissionStep,
    ax: PermissionStatus,
    sr: PermissionStatus,
) {
    let status = match step {
        PermissionStep::Accessibility => ax,
        PermissionStep::ScreenRecording => sr,
    };
    let (badge, color) = match status {
        PermissionStatus::Granted => ("Granted", NSColor::systemGreenColor()),
        PermissionStatus::NotGranted => ("Required", NSColor::systemOrangeColor()),
        PermissionStatus::Skipped => ("Skipped", NSColor::secondaryLabelColor()),
    };
    card.status_lbl.setStringValue(&NSString::from_str(badge));
    card.status_lbl.setTextColor(Some(&color));

    let state = PermissionFlow::state(step, ax, sr);
    let is_live = state == alttab_core::onboarding::PermissionStepState::Live;
    card.desc_lbl.setHidden(!is_live);
    if let Some(ref btn) = card.grant_after_skip_btn {
        btn.setHidden(!PermissionFlow::offers_grant_after_skip(step, ax, sr));
    }
    if let Some(layer) = card.box_view.layer() {
        let bw = if is_live { 2.0 } else { 1.0 };
        let bc = if is_live {
            NSColor::controlAccentColor()
        } else {
            NSColor::separatorColor()
        };
        layer.setBorderWidth(bw);
        layer.setBorderColor(Some(&bc.CGColor()));
    }
    let _ = card.expanded_height.borrow();
}
