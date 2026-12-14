//! Shared AppKit layout for settings pages and their native controls.

use alttab_core::preferences::{NUM_SHORTCUT_SLOTS, PreferencesState, ShortcutBinding};
use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAccessibility, NSAutoresizingMaskOptions, NSBezelStyle, NSBox, NSBoxType, NSButton, NSColor,
    NSControlStateValueOff, NSControlStateValueOn, NSFont, NSFontWeightSemibold, NSPopUpButton,
    NSScrollView, NSScrollerStyle, NSSlider, NSSwitch, NSTextField, NSTitlePosition, NSView,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::NSString;

use super::SettingsTarget;

pub(super) const WIDTH: f64 = 648.0;
const INSET: f64 = 24.0;
const ROW_HEIGHT: f64 = 41.0;

pub(super) type Refresh = Box<dyn Fn(&PreferencesState, usize)>;

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    pub(super) struct SettingsDocument;

    impl SettingsDocument {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }
    }
);

pub(super) fn rect(x: f64, y: f64, width: f64, height: f64) -> CGRect {
    CGRect::new(CGPoint::new(x, y), CGSize::new(width, height))
}

fn document_view(mtm: MainThreadMarker, width: f64) -> Retained<NSView> {
    let document: Retained<SettingsDocument> = unsafe {
        msg_send![SettingsDocument::alloc(mtm), initWithFrame: rect(0.0, 0.0, width, 0.0)]
    };
    Retained::into_super(document)
}

pub(super) fn label(
    mtm: MainThreadMarker,
    title: &str,
    frame: CGRect,
    size: f64,
    heading: bool,
) -> Retained<NSTextField> {
    let field = NSTextField::labelWithString(&NSString::from_str(title), mtm);
    let font = if heading {
        NSFont::systemFontOfSize_weight(size, unsafe { NSFontWeightSemibold })
    } else {
        NSFont::systemFontOfSize(size)
    };
    field.setFont(Some(&font));
    field.setFrame(frame);
    field
}

pub(super) fn card(mtm: MainThreadMarker, frame: CGRect, fill: &NSColor) -> Retained<NSBox> {
    let box_view = NSBox::initWithFrame(NSBox::alloc(mtm), frame);
    box_view.setBoxType(NSBoxType::Custom);
    box_view.setTitlePosition(NSTitlePosition::NoTitle);
    box_view.setContentViewMargins(CGSize::ZERO);
    box_view.setCornerRadius(11.0);
    box_view.setBorderWidth(1.0);
    box_view.setBorderColor(&NSColor::separatorColor());
    box_view.setFillColor(fill);
    box_view
}

pub(super) struct Page<'a> {
    document: Retained<NSView>,
    mtm: MainThreadMarker,
    target: &'a SettingsTarget,
    refresh: &'a mut Vec<Refresh>,
    y: f64,
}

impl<'a> Page<'a> {
    pub(super) fn new(
        mtm: MainThreadMarker,
        target: &'a SettingsTarget,
        refresh: &'a mut Vec<Refresh>,
    ) -> Self {
        let document = document_view(mtm, WIDTH);
        Self {
            document,
            mtm,
            target,
            refresh,
            y: 4.0,
        }
    }

    pub(super) fn group(&mut self, title: &str, build: impl FnOnce(&mut Group<'_>)) {
        let width = WIDTH - 2.0 * INSET;
        self.document.addSubview(&label(
            self.mtm,
            title,
            rect(INSET, self.y, width, 22.0),
            13.0,
            true,
        ));
        self.y += 25.0;

        let content = document_view(self.mtm, width);
        let mut group = Group {
            content: &content,
            mtm: self.mtm,
            target: self.target,
            refresh: self.refresh,
            width,
            y: 5.0,
        };
        build(&mut group);
        let height = group.y + 5.0;
        let background = card(
            self.mtm,
            rect(INSET, self.y, width, height),
            &NSColor::controlBackgroundColor(),
        );
        self.document.addSubview(&background);
        content.setFrame(rect(INSET, self.y, width, height));
        self.document.addSubview(&content);
        self.y += height + 20.0;
    }

    pub(super) fn note(&mut self, note: &str) {
        let field = NSTextField::wrappingLabelWithString(&NSString::from_str(note), self.mtm);
        field.setFont(Some(&NSFont::systemFontOfSize(12.0)));
        field.setTextColor(Some(&NSColor::secondaryLabelColor()));
        field.setFrame(rect(INSET, self.y, WIDTH - 2.0 * INSET, 34.0));
        self.document.addSubview(&field);
        self.y += 42.0;
    }

    pub(super) fn finish(self, frame: CGRect) -> Retained<NSScrollView> {
        scroll(self.mtm, frame, &self.into_document())
    }

    pub(super) fn into_document(self) -> Retained<NSView> {
        self.document.setFrameSize(CGSize::new(WIDTH, self.y));
        self.document
    }
}

pub(super) fn scroll(
    mtm: MainThreadMarker,
    frame: CGRect,
    document: &NSView,
) -> Retained<NSScrollView> {
    let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), frame);
    scroll.setDrawsBackground(false);
    scroll.setScrollerStyle(NSScrollerStyle::Overlay);
    scroll.setHasVerticalScroller(true);
    scroll.setAutohidesScrollers(true);
    scroll.setDocumentView(Some(document));
    scroll.setAutoresizingMask(NSAutoresizingMaskOptions::ViewHeightSizable);
    scroll
}

pub(super) struct Group<'a> {
    content: &'a NSView,
    mtm: MainThreadMarker,
    target: &'a SettingsTarget,
    refresh: &'a mut Vec<Refresh>,
    width: f64,
    y: f64,
}

impl Group<'_> {
    pub(super) fn custom(
        &mut self,
        height: f64,
        build: impl FnOnce(MainThreadMarker, CGRect) -> Retained<NSView>,
    ) {
        self.content
            .addSubview(&build(self.mtm, rect(0.0, self.y, self.width, height)));
        self.y += height;
    }

    pub(super) fn bind(&mut self, update: Refresh) {
        self.refresh.push(update);
    }

    fn separator(&self) {
        let y = self.y;
        if y > 5.0 {
            let separator = NSBox::initWithFrame(
                NSBox::alloc(self.mtm),
                rect(14.0, y, self.width - 28.0, 1.0),
            );
            separator.setBoxType(NSBoxType::Separator);
            self.content.addSubview(&separator);
        }
    }

    fn row(&mut self, title: &str) -> f64 {
        self.separator();
        let y = self.y;
        self.content.addSubview(&label(
            self.mtm,
            title,
            rect(15.0, y + 12.0, self.width - 274.0, 20.0),
            13.0,
            false,
        ));
        self.y += ROW_HEIGHT;
        y
    }

    pub(super) fn detail(&mut self, title: &str, subtitle: &str) {
        self.separator();
        let width = self.width - 30.0;
        self.content.addSubview(&label(
            self.mtm,
            title,
            rect(15.0, self.y + 7.0, width, 20.0),
            13.0,
            true,
        ));
        let detail = label(
            self.mtm,
            subtitle,
            rect(15.0, self.y + 28.0, width, 18.0),
            12.0,
            false,
        );
        detail.setTextColor(Some(&NSColor::secondaryLabelColor()));
        self.content.addSubview(&detail);
        self.y += 53.0;
    }

    pub(super) fn toggle(&mut self, title: &str, tag: isize, value: fn(&PreferencesState) -> bool) {
        let y = self.row(title);
        let toggle = NSSwitch::new(self.mtm);
        let size = toggle.intrinsicContentSize();
        toggle.setFrame(rect(
            self.width - 14.0 - size.width,
            y + (ROW_HEIGHT - size.height) / 2.0,
            size.width,
            size.height,
        ));
        toggle.setTag(tag);
        toggle.setAccessibilityLabel(Some(&NSString::from_str(title)));
        unsafe {
            toggle.setTarget(Some(self.target));
            toggle.setAction(Some(sel!(togglePrefChanged:)));
        }
        self.content.addSubview(&toggle);
        self.bind(Box::new(move |prefs, _| {
            toggle.setState(if value(prefs) {
                NSControlStateValueOn
            } else {
                NSControlStateValueOff
            });
        }));
    }

    pub(super) fn popup(
        &mut self,
        title: &str,
        items: &[&str],
        tag: isize,
        index: fn(&PreferencesState, usize) -> usize,
    ) {
        let y = self.row(title);
        let popup = NSPopUpButton::initWithFrame_pullsDown(
            NSPopUpButton::alloc(self.mtm),
            rect(self.width - 249.0, y + 8.0, 235.0, 27.0),
            false,
        );
        for item in items {
            popup.addItemWithTitle(&NSString::from_str(item));
        }
        popup.setTag(tag);
        popup.setAccessibilityLabel(Some(&NSString::from_str(title)));
        unsafe {
            popup.setTarget(Some(self.target));
            popup.setAction(Some(sel!(popupPrefChanged:)));
        }
        self.content.addSubview(&popup);
        self.bind(Box::new(move |prefs, slot| {
            popup.selectItemAtIndex(index(prefs, slot) as isize)
        }));
    }

    pub(super) fn shortcut(
        &mut self,
        title: &str,
        tag: isize,
        slot_specific: bool,
        value: fn(&PreferencesState, usize) -> Option<&ShortcutBinding>,
    ) {
        let y = self.row(title);
        let field = NSTextField::initWithFrame(
            NSTextField::alloc(self.mtm),
            rect(self.width - 164.0, y + 9.0, 150.0, 24.0),
        );
        field.setPlaceholderString(Some(&NSString::from_str("Unassigned")));
        field.setTag(tag);
        field.setAccessibilityLabel(Some(&NSString::from_str(title)));
        unsafe {
            field.setTarget(Some(self.target));
            field.setAction(Some(sel!(shortcutEdited:)));
        }
        if let Some(cell) = field.cell() {
            cell.setSendsActionOnEndEditing(true);
        }
        self.content.addSubview(&field);
        self.bind(Box::new(move |prefs, slot| {
            field.setEnabled(!slot_specific || slot < NUM_SHORTCUT_SLOTS - 1);
            field.setStringValue(&NSString::from_str(
                value(prefs, slot).map_or("", |binding| &binding.readable),
            ));
        }));
    }

    pub(super) fn action(&mut self, title: &str, button_title: &str, action: Sel) {
        let y = self.row(title);
        let button = unsafe {
            NSButton::buttonWithTitle_target_action(
                &NSString::from_str(button_title),
                Some(self.target),
                Some(action),
                self.mtm,
            )
        };
        button.setBezelStyle(NSBezelStyle::Push);
        button.sizeToFit();
        let width = button.frame().size.width + 12.0;
        button.setFrame(rect(self.width - width - 14.0, y + 6.0, width, 29.0));
        self.content.addSubview(&button);
    }

    pub(super) fn delay(&mut self) {
        let y = self.row("Window display delay");
        let slider = unsafe {
            NSSlider::sliderWithValue_minValue_maxValue_target_action(
                0.0,
                0.0,
                2000.0,
                Some(self.target),
                Some(sel!(delaySliderChanged:)),
                self.mtm,
            )
        };
        slider.setAccessibilityLabel(Some(&NSString::from_str(
            "Window display delay in milliseconds",
        )));
        slider.setFrame(rect(self.width - 251.0, y + 10.0, 158.0, 24.0));
        self.content.addSubview(&slider);
        let value = label(
            self.mtm,
            "",
            rect(self.width - 82.0, y + 12.0, 68.0, 20.0),
            12.0,
            false,
        );
        self.content.addSubview(&value);
        self.bind(Box::new(move |prefs, _| {
            slider.setDoubleValue(prefs.window_display_delay_ms as f64);
            value.setStringValue(&NSString::from_str(&format!(
                "{} ms",
                prefs.window_display_delay_ms
            )));
        }));
    }
}
