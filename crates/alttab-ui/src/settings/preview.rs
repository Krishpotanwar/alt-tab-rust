use alttab_core::preferences::{
    AppearanceStylePreference, AppearanceThemePreference, PreferencesState, ShowTitlesPreference,
};
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAccessibility, NSAccessibilityImageRole, NSAppearance, NSAppearanceCustomization,
    NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSBorderType, NSBox, NSBoxType, NSColor,
    NSFont, NSFontWeightMedium, NSImage, NSImageScaling, NSImageView, NSLineBreakMode,
    NSTextAlignment, NSTextField, NSTitlePosition, NSView,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::NSString;

struct SampleWindow {
    app: &'static str,
    title: &'static str,
    symbol: &'static str,
    tint: fn() -> Retained<NSColor>,
}

const SAMPLE_WINDOWS: [SampleWindow; 3] = [
    SampleWindow {
        app: "Files",
        title: "Projects",
        symbol: "folder.fill",
        tint: NSColor::systemBlueColor,
    },
    SampleWindow {
        app: "Browser",
        title: "Reading list",
        symbol: "globe",
        tint: NSColor::systemTealColor,
    },
    SampleWindow {
        app: "Notes",
        title: "Ideas",
        symbol: "note.text",
        tint: NSColor::systemOrangeColor,
    },
];

pub(super) struct AppearancePreview {
    root: Retained<NSBox>,
    layouts: [SampleLayout; 3],
}

impl AppearancePreview {
    pub(super) fn new(mtm: MainThreadMarker, frame: CGRect) -> Self {
        let root = rounded_box(
            mtm,
            frame,
            12.0,
            &NSColor::windowBackgroundColor(),
            Some(&NSColor::separatorColor()),
        );
        root.setAccessibilityElement(true);
        root.setAccessibilityRole(Some(unsafe { NSAccessibilityImageRole }));

        let host = NSView::initWithFrame(NSView::alloc(mtm), centered(frame.size, frame.size));
        root.setContentView(Some(&host));
        let layouts = [
            SampleLayout::new(mtm, frame.size, AppearanceStylePreference::Thumbnails),
            SampleLayout::new(mtm, frame.size, AppearanceStylePreference::AppIcons),
            SampleLayout::new(mtm, frame.size, AppearanceStylePreference::Titles),
        ];
        for layout in &layouts {
            host.addSubview(&layout.panel);
        }
        let preview = Self { root, layouts };
        preview.update(&PreferencesState::default());
        preview
    }

    pub(super) fn view(&self) -> &NSView {
        &self.root
    }

    pub(super) fn update(&self, prefs: &PreferencesState) {
        let (style, description) = match (prefs.appearance_style, prefs.hide_thumbnails) {
            (AppearanceStylePreference::Thumbnails, false) => {
                (AppearanceStylePreference::Thumbnails, "Window thumbnails")
            }
            (AppearanceStylePreference::Thumbnails, true) => (
                AppearanceStylePreference::AppIcons,
                "Window thumbnails hidden",
            ),
            (AppearanceStylePreference::AppIcons, _) => {
                (AppearanceStylePreference::AppIcons, "App icons")
            }
            (AppearanceStylePreference::Titles, _) => {
                (AppearanceStylePreference::Titles, "Window titles")
            }
        };
        self.root
            .setAccessibilityLabel(Some(&NSString::from_str(&format!(
                "Switcher preview: {description}"
            ))));

        let appearance = match prefs.appearance_theme {
            AppearanceThemePreference::Light => {
                NSAppearance::appearanceNamed(unsafe { NSAppearanceNameAqua })
            }
            AppearanceThemePreference::Dark => {
                NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua })
            }
            AppearanceThemePreference::System => None,
        };
        self.root.setAppearance(appearance.as_deref());

        for layout in &self.layouts {
            let visible = layout.style == style;
            layout.panel.setHidden(!visible);
            if visible {
                layout.update_titles(prefs.show_titles);
            }
        }
    }
}

struct SampleLayout {
    style: AppearanceStylePreference,
    panel: Retained<NSBox>,
    titles: [Retained<NSTextField>; SAMPLE_WINDOWS.len()],
}

impl SampleLayout {
    fn new(mtm: MainThreadMarker, available: CGSize, style: AppearanceStylePreference) -> Self {
        let thumbnail = style == AppearanceStylePreference::Thumbnails;
        let list = style == AppearanceStylePreference::Titles;
        let ideal_width: f64 = if thumbnail { 374.0 } else { 304.0 };
        let panel_size = CGSize::new(ideal_width.min(available.width - 24.0), 108.0);
        let panel = rounded_box(
            mtm,
            centered(available, panel_size),
            10.0,
            &NSColor::controlBackgroundColor(),
            Some(&NSColor::separatorColor()),
        );
        let host = NSView::initWithFrame(
            NSView::alloc(mtm),
            rect(0.0, 0.0, panel_size.width, panel_size.height),
        );
        panel.setContentView(Some(&host));

        let gap = 5.0;
        let row_width = panel_size.width - 24.0;
        let tile_width = if list {
            row_width
        } else {
            (row_width - 2.0 * gap) / 3.0
        };
        let titles = std::array::from_fn(|index| {
            let sample = &SAMPLE_WINDOWS[index];
            let tint = (sample.tint)();
            let (x, y, height) = if list {
                (12.0, 12.0 + (2 - index) as f64 * 29.0, 25.0)
            } else {
                (12.0 + index as f64 * (tile_width + gap), 12.0, 84.0)
            };

            let tile = NSView::initWithFrame(NSView::alloc(mtm), rect(x, y, tile_width, height));
            host.addSubview(&tile);
            if index == 0 {
                let accent = NSColor::controlAccentColor();
                tile.addSubview(&rounded_box(
                    mtm,
                    rect(0.0, 0.0, tile_width, height),
                    7.0,
                    &accent.colorWithAlphaComponent(0.12),
                    Some(&accent),
                ));
            }

            if thumbnail {
                add_window_thumbnail(mtm, &tile, tile_width, sample, &tint);
            } else {
                let frame = if list {
                    rect(7.0, 4.0, 17.0, 17.0)
                } else {
                    rect((tile_width - 40.0) / 2.0, 29.0, 40.0, 40.0)
                };
                add_symbol(mtm, &tile, frame, sample.symbol, &tint);
            }

            let label = NSTextField::labelWithString(&NSString::from_str(sample.title), mtm);
            label.setUsesSingleLineMode(true);
            label.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
            label.setFont(Some(&NSFont::systemFontOfSize_weight(11.0, unsafe {
                NSFontWeightMedium
            })));
            if list {
                label.setFrame(rect(32.0, 4.0, tile_width - 40.0, 16.0));
            } else {
                label.setFrame(rect(5.0, 6.0, tile_width - 10.0, 16.0));
                label.setAlignment(NSTextAlignment::Center);
            }
            tile.addSubview(&label);
            label
        });

        Self {
            style,
            panel,
            titles,
        }
    }

    fn update_titles(&self, mode: ShowTitlesPreference) {
        for (label, sample) in self.titles.iter().zip(&SAMPLE_WINDOWS) {
            let value = match mode {
                ShowTitlesPreference::WindowTitle => NSString::from_str(sample.title),
                ShowTitlesPreference::AppName => NSString::from_str(sample.app),
                ShowTitlesPreference::AppNameAndWindowTitle => {
                    NSString::from_str(&format!("{}: {}", sample.app, sample.title))
                }
            };
            label.setStringValue(&value);
        }
    }
}

fn add_window_thumbnail(
    mtm: MainThreadMarker,
    tile: &NSView,
    tile_width: f64,
    sample: &SampleWindow,
    tint: &NSColor,
) {
    let thumbnail = rect(6.0, 24.0, tile_width - 12.0, 53.0);
    let width = thumbnail.size.width;
    tile.addSubview(&rounded_box(
        mtm,
        thumbnail,
        5.0,
        &tint.colorWithAlphaComponent(0.14),
        Some(&tint.colorWithAlphaComponent(0.28)),
    ));
    for index in 0..3 {
        tile.addSubview(&rounded_box(
            mtm,
            rect(12.0 + index as f64 * 5.0, 69.0, 3.0, 3.0),
            1.5,
            &tint.colorWithAlphaComponent(0.65),
            None,
        ));
    }
    add_symbol(mtm, tile, rect(13.0, 38.0, 19.0, 19.0), sample.symbol, tint);
    let available = width - 42.0;
    for (y, fraction) in [(53.0, 1.0), (46.0, 0.76), (39.0, 0.89)] {
        tile.addSubview(&rounded_box(
            mtm,
            rect(39.0, y, available * fraction, 2.0),
            1.0,
            &tint.colorWithAlphaComponent(0.46),
            None,
        ));
    }
}

fn add_symbol(mtm: MainThreadMarker, parent: &NSView, frame: CGRect, name: &str, tint: &NSColor) {
    let tile = rounded_box(
        mtm,
        frame,
        frame.size.width / 5.0,
        &tint.colorWithAlphaComponent(0.16),
        None,
    );
    parent.addSubview(&tile);
    let Some(image) = NSImage::imageWithSystemSymbolName_accessibilityDescription(
        &NSString::from_str(name),
        None,
    ) else {
        return;
    };
    let image_size = frame.size.width * 0.58;
    let inset = (frame.size.width - image_size) / 2.0;
    let image_view = NSImageView::initWithFrame(
        NSImageView::alloc(mtm),
        rect(
            frame.origin.x + inset,
            frame.origin.y + inset,
            image_size,
            image_size,
        ),
    );
    image_view.setImageScaling(NSImageScaling::ScaleProportionallyUpOrDown);
    image_view.setImage(Some(&image));
    image_view.setContentTintColor(Some(tint));
    parent.addSubview(&image_view);
}

fn rounded_box(
    mtm: MainThreadMarker,
    frame: CGRect,
    radius: f64,
    fill: &NSColor,
    border: Option<&NSColor>,
) -> Retained<NSBox> {
    let area = NSBox::initWithFrame(NSBox::alloc(mtm), frame);
    area.setBoxType(NSBoxType::Custom);
    area.setTitlePosition(NSTitlePosition::NoTitle);
    #[allow(deprecated)]
    area.setBorderType(NSBorderType::LineBorder);
    area.setBorderWidth(if border.is_some() { 1.0 } else { 0.0 });
    if let Some(border) = border {
        area.setBorderColor(border);
    }
    area.setCornerRadius(radius);
    area.setFillColor(fill);
    area.setContentViewMargins(CGSize::ZERO);
    area
}

fn centered(available: CGSize, size: CGSize) -> CGRect {
    rect(
        ((available.width - size.width) / 2.0).round(),
        ((available.height - size.height) / 2.0).round(),
        size.width,
        size.height,
    )
}

fn rect(x: f64, y: f64, width: f64, height: f64) -> CGRect {
    CGRect::new(CGPoint::new(x, y), CGSize::new(width, height))
}
