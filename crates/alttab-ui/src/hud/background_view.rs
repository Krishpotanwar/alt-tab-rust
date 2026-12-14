//! Switcher backdrop view: Liquid Glass (`NSGlassEffectView` with private `set_variant:` = 3 on
//! macOS 26+ for AppIcons) and frosted `NSVisualEffectView` with smooth rounded corners on older macOS.

use std::ffi::c_void;
use std::sync::OnceLock;

use alttab_core::appearance::LegacyMaterial;
use alttab_core::preferences::AppearanceStylePreference;
use alttab_macos::screens::is_macos_26_or_newer;
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Sel};
use objc2::{msg_send, sel, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSBezierPath, NSColor, NSImage, NSImageResizingMode, NSView, NSVisualEffectBlendingMode,
    NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView,
};
use objc2_core_foundation::{CGRect, CGSize};
use objc2_foundation::NSEdgeInsets;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EffectViewKind {
    Frosted,
    LiquidGlassRegular,
    LiquidGlassClear,
}

unsafe extern "C" {
    fn class_getInstanceMethod(cls: *const AnyClass, name: Sel) -> *const c_void;
    fn method_getImplementation(m: *const c_void) -> *const c_void;
    fn object_getClass(obj: *const AnyObject) -> *const AnyClass;
}

pub struct LiquidGlass;

impl LiquidGlass {
    pub fn can_use_private_look() -> bool {
        static CAN: OnceLock<bool> = OnceLock::new();
        *CAN.get_or_init(|| {
            if !is_macos_26_or_newer() {
                return false;
            }
            let Some(cls) = AnyClass::get(c"NSGlassEffectView") else {
                return false;
            };
            unsafe { !class_getInstanceMethod(cls, sel!(set_variant:)).is_null() }
        })
    }

    pub fn required_kind(style: AppearanceStylePreference) -> EffectViewKind {
        if is_macos_26_or_newer() && AnyClass::get(c"NSGlassEffectView").is_some() {
            if style == AppearanceStylePreference::AppIcons && Self::can_use_private_look() {
                EffectViewKind::LiquidGlassClear
            } else {
                EffectViewKind::LiquidGlassRegular
            }
        } else {
            EffectViewKind::Frosted
        }
    }

    fn apply_clear_variant(view: &AnyObject) {
        type SetVariantFn = unsafe extern "C" fn(*const AnyObject, Sel, isize);
        unsafe {
            let cls = object_getClass(view as *const AnyObject);
            let m = class_getInstanceMethod(cls, sel!(set_variant:));
            if m.is_null() {
                return;
            }
            let f: SetVariantFn = std::mem::transmute(method_getImplementation(m));
            f(view as *const AnyObject, sel!(set_variant:), 3);
        }
    }
}

pub enum PanelBackdrop {
    Frosted(Retained<NSVisualEffectView>),
    Glass {
        view: Retained<NSView>,
        content_host: Retained<NSView>,
    },
}

impl PanelBackdrop {
    pub fn new(kind: EffectViewKind, mtm: MainThreadMarker) -> Self {
        match kind {
            EffectViewKind::Frosted => {
                let alloc = NSVisualEffectView::alloc(mtm);
                let v = NSVisualEffectView::initWithFrame(alloc, CGRect::ZERO);
                v.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
                v.setState(NSVisualEffectState::Active);
                v.setWantsLayer(true);
                Self::Frosted(v)
            }
            EffectViewKind::LiquidGlassRegular | EffectViewKind::LiquidGlassClear => {
                let cls = AnyClass::get(c"NSGlassEffectView").expect("checked macOS 26+");
                unsafe {
                    let alloc: *mut AnyObject = msg_send![cls, alloc];
                    let glass: *mut AnyObject = msg_send![alloc, initWithFrame: CGRect::ZERO];
                    let _: () = msg_send![glass, setWantsLayer: true];
                    let host_ptr: *mut NSView = msg_send![glass, contentView];
                    if host_ptr.is_null() {
                        let fresh_host = NSView::initWithFrame(NSView::alloc(mtm), CGRect::ZERO);
                        let _: () = msg_send![glass, setContentView: &*fresh_host];
                    }
                    if kind == EffectViewKind::LiquidGlassClear {
                        LiquidGlass::apply_clear_variant(&*glass);
                    } else {
                        // NSGlassEffectStyleRegular = 0
                        let _: () = msg_send![glass, setStyle: 0isize];
                    }
                    let view = Retained::from_raw(glass.cast::<NSView>()).expect("glass view");
                    let host_raw: *mut NSView = msg_send![&*view, contentView];
                    let content_host = Retained::retain(host_raw).expect("content host");
                    Self::Glass { view, content_host }
                }
            }
        }
    }

    pub fn root_view(&self) -> &NSView {
        match self {
            Self::Frosted(v) => v,
            Self::Glass { view, .. } => view,
        }
    }

    pub fn host_view(&self) -> &NSView {
        match self {
            Self::Frosted(v) => v,
            Self::Glass { content_host, .. } => content_host,
        }
    }

    pub fn update_appearance(&self, corner_radius: f64, material: LegacyMaterial) {
        match self {
            Self::Frosted(v) => {
                #[allow(deprecated)]
                let ns_mat = match material {
                    LegacyMaterial::Dark => NSVisualEffectMaterial::Dark,
                    LegacyMaterial::Light => NSVisualEffectMaterial::Light,
                    LegacyMaterial::MediumLight => NSVisualEffectMaterial::MediumLight,
                    LegacyMaterial::UltraDark => NSVisualEffectMaterial::UltraDark,
                };
                v.setMaterial(ns_mat);
                v.setMaskImage(make_rounded_mask(corner_radius).as_deref());
            }
            Self::Glass { view, .. } => unsafe {
                let _: () = msg_send![&**view, setCornerRadius: corner_radius];
                if let Some(layer) = view.layer() {
                    layer.setCornerRadius(corner_radius);
                }
            },
        }
    }
}

fn make_rounded_mask(corner_radius: f64) -> Option<Retained<NSImage>> {
    if corner_radius <= 0.0 {
        return None;
    }
    let edge = 2.0 * corner_radius + 1.0;
    let size = CGSize::new(edge, edge);
    let draw = RcBlock::new(move |rect: CGRect| {
        let path = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(
            rect,
            corner_radius,
            corner_radius,
        );
        NSColor::blackColor().set();
        path.fill();
        objc2::runtime::Bool::YES
    });
    let img = NSImage::imageWithSize_flipped_drawingHandler(size, false, &draw);
    img.setCapInsets(NSEdgeInsets {
        top: corner_radius,
        left: corner_radius,
        bottom: corner_radius,
        right: corner_radius,
    });
    img.setResizingMode(NSImageResizingMode::Stretch);
    Some(img)
}
