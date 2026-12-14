//! Pooled native tile cell view rendering thumbnail, app icon, attributed search-highlighted
//! title, Space/status badges, and hover traffic-light controls (close/minimize/fullscreen).

use std::cell::{Cell, RefCell};
use std::ops::Range;

use alttab_core::appearance::{AppearanceSpec, ResolvedTheme};
use alttab_core::preferences::{AppearanceStylePreference, ShowTitlesPreference, TitleTruncationPreference};
use alttab_macos::window_discovery::TrackedWindowView;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSColor, NSFont, NSFontWeightMedium, NSFontWeightSemibold, NSImageScaling, NSImageView,
    NSLineBreakMode, NSTextAlignment, NSTextField, NSView,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSAttributedStringKey, NSMutableAttributedString, NSRange, NSString};
use objc2_quartz_core::{CALayer, kCAGravityResizeAspect};
use unicode_segmentation::UnicodeSegmentation;

unsafe extern "C" {
    static NSForegroundColorAttributeName: &'static NSAttributedStringKey;
    static NSBackgroundColorAttributeName: &'static NSAttributedStringKey;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TileActionHit {
    Tile,
    Close,
    Minimize,
    Fullscreen,
}

pub struct TileUpdateParams<'a> {
    pub item: &'a TrackedWindowView,
    pub frame: CGRect,
    pub thumb_size: CGSize,
    pub spec: &'a AppearanceSpec,
    pub show_titles: ShowTitlesPreference,
    pub truncation: TitleTruncationPreference,
    pub hide_space: bool,
    pub hide_status: bool,
    pub hide_circles: bool,
    pub selected: bool,
    pub hovered: bool,
}

#[derive(Default)]
pub struct TileViewIvars {
    window_id_str: RefCell<String>,
    thumb_layer: RefCell<Option<Retained<CALayer>>>,
    icon_view: RefCell<Option<Retained<NSImageView>>>,
    title_label: RefCell<Option<Retained<NSTextField>>>,
    status_label: RefCell<Option<Retained<NSTextField>>>,
    close_dot: RefCell<Option<Retained<CALayer>>>,
    min_dot: RefCell<Option<Retained<CALayer>>>,
    fs_dot: RefCell<Option<Retained<CALayer>>>,
    selected: Cell<bool>,
    hovered: Cell<bool>,
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = TileViewIvars]
    pub struct TileView;

    impl TileView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }
    }
);

impl TileView {
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let alloc = Self::alloc(mtm).set_ivars(TileViewIvars::default());
        let view: Retained<Self> = unsafe { msg_send![super(alloc), initWithFrame: CGRect::ZERO] };
        view.setWantsLayer(true);

        let thumb_layer = CALayer::layer();
        thumb_layer.setMasksToBounds(true);
        unsafe { thumb_layer.setContentsGravity(kCAGravityResizeAspect) };

        let icon_view = NSImageView::initWithFrame(NSImageView::alloc(mtm), CGRect::ZERO);
        icon_view.setImageScaling(NSImageScaling::ScaleProportionallyUpOrDown);

        let title_label = NSTextField::labelWithString(&NSString::from_str(""), mtm);
        title_label.setBezeled(false);
        title_label.setDrawsBackground(false);
        title_label.setEditable(false);
        title_label.setSelectable(false);

        let status_label = NSTextField::labelWithString(&NSString::from_str(""), mtm);
        status_label.setBezeled(false);
        status_label.setDrawsBackground(false);
        status_label.setEditable(false);
        status_label.setSelectable(false);
        status_label.setAlignment(NSTextAlignment::Right);

        let close_dot = make_traffic_dot(NSColor::systemRedColor());
        let min_dot = make_traffic_dot(NSColor::systemYellowColor());
        let fs_dot = make_traffic_dot(NSColor::systemGreenColor());

        if let Some(root) = view.layer() {
            root.setMasksToBounds(true);
            root.addSublayer(&thumb_layer);
            root.addSublayer(&close_dot);
            root.addSublayer(&min_dot);
            root.addSublayer(&fs_dot);
        }
        view.addSubview(&icon_view);
        view.addSubview(&title_label);
        view.addSubview(&status_label);

        *view.ivars().thumb_layer.borrow_mut() = Some(thumb_layer);
        *view.ivars().icon_view.borrow_mut() = Some(icon_view);
        *view.ivars().title_label.borrow_mut() = Some(title_label);
        *view.ivars().status_label.borrow_mut() = Some(status_label);
        *view.ivars().close_dot.borrow_mut() = Some(close_dot);
        *view.ivars().min_dot.borrow_mut() = Some(min_dot);
        *view.ivars().fs_dot.borrow_mut() = Some(fs_dot);

        view
    }

    pub fn update(&self, p: &TileUpdateParams<'_>) {
        let item = p.item;
        let frame = p.frame;
        let thumb_size = p.thumb_size;
        let spec = p.spec;
        let show_titles = p.show_titles;
        let truncation = p.truncation;
        let hide_space = p.hide_space;
        let hide_status = p.hide_status;
        let hide_circles = p.hide_circles;
        let selected = p.selected;
        let hovered = p.hovered;
        self.setFrame(frame);
        *self.ivars().window_id_str.borrow_mut() = item.id.clone();
        self.ivars().selected.set(selected);
        self.ivars().hovered.set(hovered);

        if let Some(layer) = self.layer() {
            layer.setCornerRadius(spec.cell_corner_radius);
            let accent = NSColor::controlAccentColor();
            if selected {
                let bg = accent.colorWithAlphaComponent(0.22);
                layer.setBackgroundColor(Some(&bg.CGColor()));
                layer.setBorderColor(Some(&accent.CGColor()));
                layer.setBorderWidth(spec.highlight_border_width);
            } else if hovered {
                let bg = accent.colorWithAlphaComponent(0.11);
                let border = accent.colorWithAlphaComponent(0.7);
                layer.setBackgroundColor(Some(&bg.CGColor()));
                layer.setBorderColor(Some(&border.CGColor()));
                layer.setBorderWidth(spec.highlight_border_width);
            } else {
                layer.setBackgroundColor(Some(&NSColor::clearColor().CGColor()));
                layer.setBorderWidth(0.0);
            }
        }

        let inset = spec.edge_insets_size;
        let show_thumb = !spec.hide_thumbnails && !item.is_windowless_app;

        if let Some(ref iv) = *self.ivars().icon_view.borrow() {
            iv.setImage(item.icon.as_ref().map(|si| &*si.0));
            let icon_sz = spec.icon_size;
            if spec.style == AppearanceStylePreference::AppIcons {
                let x = ((frame.size.width - icon_sz) / 2.0).max(inset);
                iv.setFrame(CGRect::new(
                    CGPoint::new(x, inset),
                    CGSize::new(icon_sz, icon_sz),
                ));
            } else {
                iv.setFrame(CGRect::new(
                    CGPoint::new(inset, inset),
                    CGSize::new(icon_sz, icon_sz),
                ));
            }
        }

        if let Some(ref tl) = *self.ivars().thumb_layer.borrow() {
            if show_thumb {
                tl.setHidden(false);
                tl.setCornerRadius((spec.cell_corner_radius - 4.0).max(2.0));
                let y = inset + spec.icon_size + spec.intra_cell_padding;
                let w = thumb_size.width.max(1.0);
                let h = thumb_size.height.max(1.0);
                let x = ((frame.size.width - w) / 2.0).max(inset);
                tl.setFrame(CGRect::new(CGPoint::new(x, y), CGSize::new(w, h)));
                if let Some(ref captured) = item.thumbnail {
                    let cg_ptr: *const AnyObject =
                        (&*captured.0 as *const objc2_core_graphics::CGImage).cast();
                    unsafe { tl.setContents(Some(&*cg_ptr)) };
                } else {
                    unsafe { tl.setContents(None) };
                }
            } else {
                tl.setHidden(true);
                unsafe { tl.setContents(None) };
            }
        }

        let (display_text, highlight_spans): (String, Vec<Range<usize>>) = match show_titles {
            ShowTitlesPreference::AppName => (
                item.app_name.clone(),
                item.app_match_span.iter().cloned().collect(),
            ),
            ShowTitlesPreference::WindowTitle => (
                item.title.clone(),
                item.title_match_span.iter().cloned().collect(),
            ),
            ShowTitlesPreference::AppNameAndWindowTitle => {
                if item.app_name.is_empty() {
                    (
                        item.title.clone(),
                        item.title_match_span.iter().cloned().collect(),
                    )
                } else if item.title.is_empty() || item.app_name == item.title {
                    (
                        item.app_name.clone(),
                        item.app_match_span.iter().cloned().collect(),
                    )
                } else {
                    let prefix = format!("{} - ", item.app_name);
                    let offset = prefix.graphemes(true).count();
                    let mut spans: Vec<Range<usize>> =
                        item.app_match_span.iter().cloned().collect();
                    if let Some(ref ts) = item.title_match_span {
                        spans.push((ts.start + offset)..(ts.end + offset));
                    }
                    (format!("{prefix}{}", item.title), spans)
                }
            }
        };

        if let Some(ref lbl) = *self.ivars().title_label.borrow() {
            let line_break = match truncation {
                TitleTruncationPreference::Start => NSLineBreakMode::ByTruncatingHead,
                TitleTruncationPreference::Middle => NSLineBreakMode::ByTruncatingMiddle,
                TitleTruncationPreference::End => NSLineBreakMode::ByTruncatingTail,
            };
            lbl.setLineBreakMode(line_break);
            let font_color = if spec.theme == ResolvedTheme::Dark {
                NSColor::whiteColor().colorWithAlphaComponent(0.88)
            } else {
                NSColor::blackColor().colorWithAlphaComponent(0.85)
            };
            let font = if spec.font_semibold {
                NSFont::systemFontOfSize_weight(spec.font_height, unsafe { NSFontWeightSemibold })
            } else {
                NSFont::systemFontOfSize_weight(spec.font_height, unsafe { NSFontWeightMedium })
            };
            let attr_str = build_highlighted_string(
                &display_text,
                &highlight_spans,
                &font,
                &font_color,
            );
            lbl.setAttributedStringValue(&attr_str);

            if spec.style == AppearanceStylePreference::AppIcons {
                lbl.setHidden(!selected && !hovered);
                lbl.setAlignment(NSTextAlignment::Center);
                lbl.setFrame(CGRect::new(
                    CGPoint::new(4.0, inset + spec.icon_size + 4.0),
                    CGSize::new((frame.size.width - 8.0).max(20.0), spec.font_height + 6.0),
                ));
            } else {
                lbl.setHidden(false);
                lbl.setAlignment(NSTextAlignment::Left);
                let label_x = inset + spec.icon_size + spec.app_icon_label_spacing + 4.0;
                let right_reserve = if !hide_space || !hide_status { 44.0 } else { 0.0 };
                let label_w = (frame.size.width - label_x - inset - right_reserve).max(20.0);
                let label_y = inset + ((spec.icon_size - (spec.font_height + 4.0)) / 2.0).max(0.0);
                lbl.setFrame(CGRect::new(
                    CGPoint::new(label_x, label_y),
                    CGSize::new(label_w, spec.font_height + 5.0),
                ));
            }
        }

        if let Some(ref st) = *self.ivars().status_label.borrow() {
            let mut badges = String::new();
            if !hide_status {
                if item.is_hidden {
                    badges.push('H');
                }
                if item.is_minimized {
                    badges.push('M');
                }
                if item.is_fullscreen {
                    badges.push('F');
                }
            }
            if !hide_space && !item.is_on_all_spaces && let Some(&sp) = item.space_indexes.first() {
                if !badges.is_empty() {
                    badges.push(' ');
                }
                badges.push_str(&format!("#{sp}"));
            }
            if badges.is_empty() {
                st.setHidden(true);
            } else {
                st.setHidden(false);
                st.setStringValue(&NSString::from_str(&badges));
                st.setTextColor(Some(&NSColor::secondaryLabelColor()));
                st.setFrame(CGRect::new(
                    CGPoint::new((frame.size.width - inset - 42.0).max(0.0), inset + 2.0),
                    CGSize::new(40.0, 16.0),
                ));
            }
        }

        let show_dots = hovered && !hide_circles && !item.is_windowless_app;
        let dot_y = inset + 2.0;
        let dot_start_x = (frame.size.width - inset - 44.0).max(inset);
        for (idx, dot_ref) in [
            &self.ivars().close_dot,
            &self.ivars().min_dot,
            &self.ivars().fs_dot,
        ]
        .into_iter()
        .enumerate()
        {
            if let Some(ref dot) = *dot_ref.borrow() {
                dot.setHidden(!show_dots);
                dot.setFrame(CGRect::new(
                    CGPoint::new(dot_start_x + (idx as f64) * 15.0, dot_y),
                    CGSize::new(11.0, 11.0),
                ));
            }
        }
    }

    pub fn hit_test_action(&self, local_pt: CGPoint, hide_circles: bool) -> TileActionHit {
        if !hide_circles && self.ivars().hovered.get() {
            for (dot_ref, action) in [
                (&self.ivars().close_dot, TileActionHit::Close),
                (&self.ivars().min_dot, TileActionHit::Minimize),
                (&self.ivars().fs_dot, TileActionHit::Fullscreen),
            ] {
                if let Some(ref dot) = *dot_ref.borrow()
                    && !dot.isHidden()
                {
                    let f = dot.frame();
                    if local_pt.x >= f.origin.x - 2.0
                        && local_pt.x <= f.origin.x + f.size.width + 2.0
                        && local_pt.y >= f.origin.y - 2.0
                        && local_pt.y <= f.origin.y + f.size.height + 2.0
                    {
                        return action;
                    }
                }
            }
        }
        TileActionHit::Tile
    }
}

fn make_traffic_dot(color: Retained<NSColor>) -> Retained<CALayer> {
    let layer = CALayer::layer();
    layer.setCornerRadius(5.5);
    layer.setBackgroundColor(Some(&color.CGColor()));
    layer.setHidden(true);
    layer
}

fn build_highlighted_string(
    text: &str,
    match_spans: &[Range<usize>],
    font: &NSFont,
    fg_color: &NSColor,
) -> Retained<NSMutableAttributedString> {
    let ns_text = NSString::from_str(text);
    let len_utf16 = ns_text.length();
    let alloc = NSMutableAttributedString::alloc();
    let attr = NSMutableAttributedString::initWithString(alloc, &ns_text);
    let full_range = NSRange::new(0, len_utf16);
    unsafe {
        let fg_key = NSForegroundColorAttributeName;
        let bg_key = NSBackgroundColorAttributeName;
        let font_key = NSString::from_str("NSFont");
        attr.addAttribute_value_range(fg_key, fg_color, full_range);
        attr.addAttribute_value_range(&font_key, font, full_range);
        let hl_bg = NSColor::systemYellowColor().colorWithAlphaComponent(0.5);
        let hl_fg = NSColor::colorWithCalibratedWhite_alpha(0.12, 1.0);
        for span in match_spans {
            let utf16_range = grapheme_range_to_utf16(text, span);
            if utf16_range.length > 0 && utf16_range.location + utf16_range.length <= len_utf16 {
                attr.addAttribute_value_range(bg_key, &hl_bg, utf16_range);
                attr.addAttribute_value_range(fg_key, &hl_fg, utf16_range);
            }
        }
    }
    attr
}

fn grapheme_range_to_utf16(text: &str, grapheme_span: &Range<usize>) -> NSRange {
    let mut utf16_pos = 0usize;
    let mut start_utf16 = 0usize;
    let mut end_utf16 = 0usize;
    let mut found_start = false;
    for (idx, g) in text.graphemes(true).enumerate() {
        let units: usize = g.chars().map(char::len_utf16).sum();
        if idx == grapheme_span.start {
            start_utf16 = utf16_pos;
            found_start = true;
        }
        utf16_pos += units;
        if idx + 1 == grapheme_span.end {
            end_utf16 = utf16_pos;
            break;
        }
    }
    if !found_start || end_utf16 <= start_utf16 {
        NSRange::new(0, 0)
    } else {
        NSRange::new(start_utf16, end_utf16 - start_utf16)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grapheme_range_handles_ascii_combining_and_surrogate_pairs() {
        // ASCII
        assert_eq!(grapheme_range_to_utf16("AltTab", &(3..6)), NSRange::new(3, 3));

        // Combining acute accent ("e\u{0301}" is 1 grapheme, 2 UTF-16 code units)
        let combining = "Cafe\u{0301} App";
        assert_eq!(grapheme_range_to_utf16(combining, &(3..5)), NSRange::new(3, 3));

        // 4-byte emoji ("🎉" is 1 grapheme, 2 UTF-16 code units)
        let emoji = "A🎉B";
        assert_eq!(grapheme_range_to_utf16(emoji, &(1..2)), NSRange::new(1, 2));
        assert_eq!(grapheme_range_to_utf16(emoji, &(2..3)), NSRange::new(3, 1));

        // Out-of-bounds / empty spans
        assert_eq!(grapheme_range_to_utf16("abc", &(2..2)), NSRange::new(0, 0));
        assert_eq!(grapheme_range_to_utf16("abc", &(5..7)), NSRange::new(0, 0));
    }
}
