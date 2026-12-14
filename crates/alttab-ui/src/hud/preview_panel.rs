//! Floating full-resolution selected-window preview panel sitting one z-level below TilesPanel (#6113).

use std::cell::{Cell, RefCell};

use alttab_core::types::{Point, Rect, Size};
use alttab_macos::capture::CapturedImage;
use alttab_macos::screens::cg_rect_to_cocoa;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool};
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSFloatingWindowLevel, NSPanel, NSView, NSWindowOrderingMode,
    NSWindowStyleMask,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_quartz_core::{CALayer, kCAGravityResizeAspect};

#[derive(Default)]
pub struct PreviewIvars {
    current_wid: Cell<Option<u32>>,
    image_layer: RefCell<Option<Retained<CALayer>>>,
    border_layer: RefCell<Option<Retained<CALayer>>>,
}

define_class!(
    #[unsafe(super(NSPanel))]
    #[thread_kind = MainThreadOnly]
    #[ivars = PreviewIvars]
    pub struct PreviewPanel;

    impl PreviewPanel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key_window(&self) -> Bool {
            Bool::NO
        }

        #[unsafe(method(constrainFrameRect:toScreen:))]
        fn constrain_frame_rect(
            &self,
            frame_rect: CGRect,
            _screen: Option<&objc2_app_kit::NSScreen>,
        ) -> CGRect {
            frame_rect
        }
    }
);

impl PreviewPanel {
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let style = NSWindowStyleMask::NonactivatingPanel
            | NSWindowStyleMask::Titled
            | NSWindowStyleMask::FullSizeContentView;
        let alloc = Self::alloc(mtm).set_ivars(PreviewIvars::default());
        let panel: Retained<Self> = unsafe {
            msg_send![
                super(alloc),
                initWithContentRect: CGRect::ZERO,
                styleMask: style,
                backing: NSBackingStoreType::Buffered,
                defer: false
            ]
        };
        panel.setTitlebarAppearsTransparent(true);
        panel.setOpaque(false);
        panel.setBackgroundColor(Some(&NSColor::clearColor()));
        panel.setHasShadow(true);
        panel.setLevel(NSFloatingWindowLevel);

        let root = NSView::initWithFrame(NSView::alloc(mtm), CGRect::ZERO);
        root.setWantsLayer(true);
        let img_layer = CALayer::layer();
        unsafe { img_layer.setContentsGravity(kCAGravityResizeAspect) };
        let border_layer = CALayer::layer();
        border_layer.setCornerRadius(10.0);
        border_layer.setBorderWidth(2.0);
        border_layer.setBorderColor(Some(&NSColor::controlAccentColor().CGColor()));

        if let Some(root_layer) = root.layer() {
            root_layer.addSublayer(&img_layer);
            root_layer.addSublayer(&border_layer);
        }
        *panel.ivars().image_layer.borrow_mut() = Some(img_layer);
        *panel.ivars().border_layer.borrow_mut() = Some(border_layer);
        panel.setContentView(Some(&root));
        panel
    }

    pub fn show(
        &self,
        wid: u32,
        image: &CapturedImage,
        area_cg: Rect,
        tiles_panel_window_num: isize,
        tiles_panel_level: isize,
        fade_in: bool,
    ) {
        let cocoa_origin = cg_rect_to_cocoa(
            Point::new(area_cg.origin.x, area_cg.origin.y),
            Size::new(area_cg.size.width, area_cg.size.height),
        );
        let frame = CGRect::new(
            CGPoint::new(cocoa_origin.x, cocoa_origin.y),
            CGSize::new(area_cg.size.width, area_cg.size.height),
        );
        self.setFrame_display(frame, true);
        let bounds = CGRect::new(CGPoint::ZERO, frame.size);
        if let Some(ref layer) = *self.ivars().image_layer.borrow() {
            layer.setFrame(bounds);
            let cg_ptr: *const AnyObject = (&*image.0 as *const objc2_core_graphics::CGImage).cast();
            unsafe { layer.setContents(Some(&*cg_ptr)) };
        }
        if let Some(ref border) = *self.ivars().border_layer.borrow() {
            border.setFrame(bounds);
        }

        let changed = self.ivars().current_wid.get() != Some(wid) || !self.isVisible();
        if changed {
            if fade_in {
                self.setAlphaValue(0.0);
                let anim: &Self = unsafe { msg_send![self, animator] };
                anim.setAlphaValue(1.0);
            } else {
                self.setAlphaValue(1.0);
            }
            self.ivars().current_wid.set(Some(wid));
            self.orderWindow_relativeTo(NSWindowOrderingMode::Below, tiles_panel_window_num);
            self.setLevel(tiles_panel_level - 1);
        }
    }

    pub fn hide(&self) {
        if self.isVisible() {
            self.orderOut(None);
        }
        if self.ivars().current_wid.take().is_some()
            && let Some(ref layer) = *self.ivars().image_layer.borrow()
        {
            unsafe { layer.setContents(None) };
        }
    }

    pub fn clear_if_showing(&self, wid: u32) {
        if self.ivars().current_wid.get() == Some(wid)
            && let Some(ref layer) = *self.ivars().image_layer.borrow()
        {
            unsafe { layer.setContents(None) };
        }
    }
}
