//! Live Debug Logs window backed by `LogBuffer`.

use std::sync::OnceLock;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, sel, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSBackingStoreType, NSBezelStyle, NSButton, NSFont, NSPasteboard,
    NSPasteboardTypeString, NSScrollView, NSTextView, NSView, NSWindow, NSWindowStyleMask,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSObjectProtocol, NSString};

use crate::log_buffer::LogBuffer;

#[derive(Default)]
pub struct DebugLogsTargetIvars;

define_class!(
    #[unsafe(super(objc2_foundation::NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = DebugLogsTargetIvars]
    pub struct DebugLogsTarget;

    unsafe impl NSObjectProtocol for DebugLogsTarget {}

    impl DebugLogsTarget {
        #[unsafe(method(refreshClicked:))]
        fn refresh_clicked(&self, _sender: Option<&AnyObject>) {
            if let Some(mtm) = MainThreadMarker::new() {
                DebugLogsWindow::shared(mtm).refresh_text();
            }
        }

        #[unsafe(method(copyClicked:))]
        fn copy_clicked(&self, _sender: Option<&AnyObject>) {
            let txt = LogBuffer::shared().snapshot_text();
            let pb = NSPasteboard::generalPasteboard();
            pb.clearContents();
            pb.setString_forType(&NSString::from_str(&txt), unsafe { NSPasteboardTypeString });
        }

        #[unsafe(method(clearClicked:))]
        fn clear_clicked(&self, _sender: Option<&AnyObject>) {
            LogBuffer::shared().clear();
            if let Some(mtm) = MainThreadMarker::new() {
                DebugLogsWindow::shared(mtm).refresh_text();
            }
        }
    }
);

pub struct DebugLogsWindow {
    mtm: MainThreadMarker,
    window: Retained<NSWindow>,
    text_view: Retained<NSTextView>,
    _target: Retained<DebugLogsTarget>,
}

static SHARED_LOGS_WIN: OnceLock<usize> = OnceLock::new();

impl DebugLogsWindow {
    pub fn shared(mtm: MainThreadMarker) -> &'static Self {
        let ptr = *SHARED_LOGS_WIN.get_or_init(|| {
            let b = Box::new(Self::build(mtm));
            Box::into_raw(b) as usize
        });
        unsafe { &*(ptr as *const DebugLogsWindow) }
    }

    fn build(mtm: MainThreadMarker) -> Self {
        let style = NSWindowStyleMask::Titled
            | NSWindowStyleMask::Closable
            | NSWindowStyleMask::Resizable;
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                CGRect::new(CGPoint::new(160.0, 160.0), CGSize::new(720.0, 460.0)),
                style,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        window.setTitle(&NSString::from_str("AltTab Rust — Debug Logs"));
        unsafe { window.setReleasedWhenClosed(false) };

        let target: Retained<DebugLogsTarget> = unsafe {
            let alloc = DebugLogsTarget::alloc(mtm).set_ivars(DebugLogsTargetIvars);
            msg_send![super(alloc), init]
        };

        let root = NSView::initWithFrame(
            NSView::alloc(mtm),
            CGRect::new(CGPoint::ZERO, CGSize::new(720.0, 460.0)),
        );

        let scroll = NSScrollView::initWithFrame(
            NSScrollView::alloc(mtm),
            CGRect::new(CGPoint::new(16.0, 52.0), CGSize::new(688.0, 392.0)),
        );
        scroll.setHasVerticalScroller(true);
        scroll.setHasHorizontalScroller(true);
        scroll.setAutoresizingMask(
            objc2_app_kit::NSAutoresizingMaskOptions::ViewWidthSizable
                | objc2_app_kit::NSAutoresizingMaskOptions::ViewHeightSizable,
        );

        let text_view = NSTextView::initWithFrame(
            NSTextView::alloc(mtm),
            CGRect::new(CGPoint::ZERO, CGSize::new(688.0, 392.0)),
        );
        text_view.setEditable(false);
        text_view.setFont(Some(&NSFont::monospacedSystemFontOfSize_weight(11.0, 0.0)));
        scroll.setDocumentView(Some(&text_view));
        root.addSubview(&scroll);

        let refresh_btn = unsafe {
            NSButton::buttonWithTitle_target_action(
                &NSString::from_str("Refresh"),
                Some(&target),
                Some(sel!(refreshClicked:)),
                mtm,
            )
        };
        refresh_btn.setBezelStyle(NSBezelStyle::Push);
        refresh_btn.setFrame(CGRect::new(CGPoint::new(16.0, 14.0), CGSize::new(90.0, 28.0)));

        let copy_btn = unsafe {
            NSButton::buttonWithTitle_target_action(
                &NSString::from_str("Copy"),
                Some(&target),
                Some(sel!(copyClicked:)),
                mtm,
            )
        };
        copy_btn.setBezelStyle(NSBezelStyle::Push);
        copy_btn.setFrame(CGRect::new(CGPoint::new(114.0, 14.0), CGSize::new(80.0, 28.0)));

        let clear_btn = unsafe {
            NSButton::buttonWithTitle_target_action(
                &NSString::from_str("Clear"),
                Some(&target),
                Some(sel!(clearClicked:)),
                mtm,
            )
        };
        clear_btn.setBezelStyle(NSBezelStyle::Push);
        clear_btn.setFrame(CGRect::new(CGPoint::new(202.0, 14.0), CGSize::new(80.0, 28.0)));

        root.addSubview(&refresh_btn);
        root.addSubview(&copy_btn);
        root.addSubview(&clear_btn);
        window.setContentView(Some(&root));

        let inst = Self {
            mtm,
            window,
            text_view,
            _target: target,
        };
        inst.refresh_text();
        inst
    }

    pub fn refresh_text(&self) {
        let txt = LogBuffer::shared().snapshot_text();
        self.text_view.setString(&NSString::from_str(&txt));
    }

    pub fn show(&self) {
        self.refresh_text();
        self.window.center();
        #[allow(deprecated)]
        NSApplication::sharedApplication(self.mtm).activateIgnoringOtherApps(true);
        self.window.makeKeyAndOrderFront(None);
    }
}
