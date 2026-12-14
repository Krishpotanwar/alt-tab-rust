//! Appearance sizing, Liquid Glass vs LegacyMaterial theming, and thumbnail geometry helpers.

use crate::preferences::{
    AppearanceSizePreference, AppearanceStylePreference, AppearanceThemePreference,
    ShortcutStylePreference,
};
use crate::types::Size;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LegacyMaterial {
    Dark,
    Light,
    MediumLight,
    UltraDark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolvedTheme {
    Dark,
    Light,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AppearanceSpec {
    pub resolved_size: AppearanceSizePreference,
    pub style: AppearanceStylePreference,
    pub theme: ResolvedTheme,
    pub hide_thumbnails: bool,
    pub window_padding: f64,
    pub window_corner_radius: f64,
    pub cell_corner_radius: f64,
    pub edge_insets_size: f64,
    pub max_width_on_screen: f64,
    pub max_height_on_screen: f64,
    pub rows_count: f64,
    pub icon_size: f64,
    pub font_height: f64,
    pub font_semibold: bool,
    pub window_min_width_in_row: f64,
    pub window_max_width_in_row: f64,
    pub inter_cell_padding: f64,
    pub intra_cell_padding: f64,
    pub app_icon_label_spacing: f64,
    pub highlight_border_width: f64,
    pub enable_panel_shadow: bool,
    pub material: LegacyMaterial,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScreenMetrics {
    pub frame_width: f64,
    pub frame_height: f64,
    pub physical_width_mm: Option<f64>,
    pub is_horizontal: bool,
}

pub struct AppearanceModel;

impl AppearanceModel {
    pub const MAX_HEIGHT_ON_SCREEN: f64 = 0.8;
    pub const INTER_CELL_PADDING: f64 = 1.0;
    pub const INTRA_CELL_PADDING: f64 = 5.0;
    pub const APP_ICON_LABEL_SPACING: f64 = 2.0;

    /// Comfortable fraction of physical screen width (~60cm field of view clamped to [0.45, 0.90]).
    pub fn comfortable_width(physical_width_mm: Option<f64>) -> f64 {
        match physical_width_mm {
            Some(w) => (600.0 / w).clamp(0.45, 0.9),
            None => 0.9,
        }
    }

    pub fn good_values_for_thumbnails_width_min_max(
        aspect_ratio: f64,
        rows_count: f64,
    ) -> (f64, f64) {
        let (min_ratio, max_ratio) = if aspect_ratio >= 1.0 {
            (
                0.7 / (aspect_ratio * rows_count),
                1.5 / (aspect_ratio * rows_count),
            )
        } else {
            (1.3 / rows_count, 2.1 / rows_count)
        };
        (min_ratio.max(0.09), max_ratio.min(0.30))
    }

    pub fn compute(
        style: AppearanceStylePreference,
        requested_size: AppearanceSizePreference,
        theme_pref: AppearanceThemePreference,
        system_dark: bool,
        screen: ScreenMetrics,
        macos_26_or_newer: bool,
        can_use_liquid_glass_private_look: bool,
    ) -> AppearanceSpec {
        let resolved_size = if requested_size == AppearanceSizePreference::Auto {
            AppearanceSizePreference::Large
        } else {
            requested_size
        };
        Self::compute_concrete(
            style,
            resolved_size,
            theme_pref,
            system_dark,
            screen,
            macos_26_or_newer,
            can_use_liquid_glass_private_look,
        )
    }

    pub fn compute_concrete(
        style: AppearanceStylePreference,
        size: AppearanceSizePreference,
        theme_pref: AppearanceThemePreference,
        system_dark: bool,
        screen: ScreenMetrics,
        macos_26_or_newer: bool,
        can_use_liquid_glass_private_look: bool,
    ) -> AppearanceSpec {
        let max_width_on_screen = Self::comfortable_width(screen.physical_width_mm);
        let theme = match theme_pref {
            AppearanceThemePreference::Dark => ResolvedTheme::Dark,
            AppearanceThemePreference::Light => ResolvedTheme::Light,
            AppearanceThemePreference::System => {
                if system_dark {
                    ResolvedTheme::Dark
                } else {
                    ResolvedTheme::Light
                }
            }
        };
        let highlight_border_width = if style == AppearanceStylePreference::Titles {
            2.0
        } else {
            3.0
        };
        let enable_panel_shadow = !(macos_26_or_newer
            && style == AppearanceStylePreference::AppIcons
            && can_use_liquid_glass_private_look);
        let material = match theme {
            ResolvedTheme::Dark => LegacyMaterial::Dark,
            ResolvedTheme::Light => LegacyMaterial::MediumLight,
        };

        let mut spec = AppearanceSpec {
            resolved_size: size,
            style,
            theme,
            hide_thumbnails: false,
            window_padding: 18.0,
            window_corner_radius: 23.0,
            cell_corner_radius: 10.0,
            edge_insets_size: 12.0,
            max_width_on_screen,
            max_height_on_screen: Self::MAX_HEIGHT_ON_SCREEN,
            rows_count: 1.0,
            icon_size: 26.0,
            font_height: 14.0,
            font_semibold: macos_26_or_newer && style == AppearanceStylePreference::AppIcons,
            window_min_width_in_row: 0.09,
            window_max_width_in_row: 0.3,
            inter_cell_padding: Self::INTER_CELL_PADDING,
            intra_cell_padding: Self::INTRA_CELL_PADDING,
            app_icon_label_spacing: Self::APP_ICON_LABEL_SPACING,
            highlight_border_width,
            enable_panel_shadow,
            material,
        };

        match style {
            AppearanceStylePreference::Thumbnails => {
                spec.hide_thumbnails = false;
                if macos_26_or_newer {
                    spec.window_padding = 28.0;
                    spec.window_corner_radius = 43.0;
                    spec.cell_corner_radius = 18.0;
                }
                match size {
                    AppearanceSizePreference::Small => {
                        spec.rows_count = if screen.is_horizontal { 5.0 } else { 8.0 };
                        spec.icon_size = 16.0;
                        spec.font_height = 13.0;
                    }
                    AppearanceSizePreference::Medium => {
                        spec.rows_count = if screen.is_horizontal { 4.0 } else { 7.0 };
                        spec.icon_size = 26.0;
                        spec.font_height = 14.0;
                    }
                    AppearanceSizePreference::Large | AppearanceSizePreference::Auto => {
                        spec.rows_count = if screen.is_horizontal { 3.0 } else { 6.0 };
                        spec.icon_size = 28.0;
                        spec.font_height = 16.0;
                    }
                }
                let ratio = (screen.frame_width * max_width_on_screen)
                    / (screen.frame_height * Self::MAX_HEIGHT_ON_SCREEN);
                let (min_w, max_w) =
                    Self::good_values_for_thumbnails_width_min_max(ratio, spec.rows_count);
                spec.window_min_width_in_row = min_w;
                spec.window_max_width_in_row = max_w;
            }
            AppearanceStylePreference::AppIcons => {
                spec.hide_thumbnails = true;
                spec.window_padding = 25.0;
                spec.window_corner_radius = 23.0;
                spec.cell_corner_radius = 10.0;
                spec.edge_insets_size = if macos_26_or_newer { 6.0 } else { 5.0 };
                spec.window_min_width_in_row = 0.04;
                spec.window_max_width_in_row = 0.3;
                spec.rows_count = 1.0;
                match size {
                    AppearanceSizePreference::Small => {
                        spec.icon_size = 70.0;
                        spec.font_height = 13.0;
                        if macos_26_or_newer {
                            spec.window_corner_radius = 50.0;
                            spec.cell_corner_radius = 24.0;
                        }
                    }
                    AppearanceSizePreference::Medium => {
                        spec.icon_size = 110.0;
                        spec.font_height = 14.0;
                        if macos_26_or_newer {
                            spec.window_corner_radius = 55.0;
                            spec.cell_corner_radius = 35.0;
                        }
                    }
                    AppearanceSizePreference::Large | AppearanceSizePreference::Auto => {
                        spec.window_padding = 28.0;
                        spec.icon_size = 150.0;
                        spec.font_height = 16.0;
                        if macos_26_or_newer {
                            spec.window_corner_radius = 75.0;
                            spec.cell_corner_radius = 45.0;
                        }
                    }
                }
            }
            AppearanceStylePreference::Titles => {
                spec.hide_thumbnails = true;
                spec.window_padding = 18.0;
                spec.window_corner_radius = 23.0;
                spec.cell_corner_radius = 10.0;
                spec.edge_insets_size = 7.0;
                spec.window_min_width_in_row = 0.6;
                spec.window_max_width_in_row = 0.9;
                spec.rows_count = 1.0;
                match size {
                    AppearanceSizePreference::Small => {
                        spec.icon_size = 18.0;
                        spec.font_height = 13.0;
                    }
                    AppearanceSizePreference::Medium => {
                        spec.icon_size = 24.0;
                        spec.font_height = 14.0;
                    }
                    AppearanceSizePreference::Large | AppearanceSizePreference::Auto => {
                        spec.icon_size = 30.0;
                        spec.font_height = 16.0;
                    }
                }
            }
        }
        spec
    }

    pub fn effective_search_on_release_size(
        requested: AppearanceSizePreference,
        shortcut_style: ShortcutStylePreference,
    ) -> AppearanceSizePreference {
        if shortcut_style == ShortcutStylePreference::SearchOnRelease
            && requested == AppearanceSizePreference::Auto
        {
            AppearanceSizePreference::Medium
        } else {
            requested
        }
    }
}

pub struct ThumbnailPlaceholderLayout;

impl ThumbnailPlaceholderLayout {
    pub fn reserves_window_geometry(
        window_size: Option<Size>,
        screen_recording_granted: bool,
    ) -> bool {
        if !screen_recording_granted {
            return false;
        }
        let Some(size) = window_size else {
            return false;
        };
        size.width > 0.0 && size.height > 0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type ScreenFixture<'a> = (
        &'a str,
        (f64, f64),
        (f64, f64),
        (f64, f64),
        &'a [(usize, f64, f64)],
    );

    const SCREENS: &[ScreenFixture<'static>] = &[
        ("MacBook Air 11", (1366.0, 768.0), (255.7, 178.6), (0.90, 0.90), &[(3, 0.12, 0.25), (4, 0.09, 0.19), (5, 0.09, 0.15)]),
        ("MacBook Air 13", (1440.0, 900.0), (304.1, 197.8), (0.90, 0.90), &[(3, 0.13, 0.28), (4, 0.10, 0.21), (5, 0.09, 0.17)]),
        ("MacBook Pro 14", (3024.0, 1964.0), (311.0, 221.1), (0.90, 0.90), &[(3, 0.13, 0.29), (4, 0.10, 0.22), (5, 0.09, 0.17)]),
        ("MacBook Pro 15", (2880.0, 1800.0), (344.4, 233.0), (0.90, 0.90), &[(3, 0.13, 0.28), (4, 0.10, 0.21), (5, 0.09, 0.17)]),
        ("MacBook Pro 16", (3456.0, 2234.0), (358.4, 245.9), (0.90, 0.90), &[(3, 0.13, 0.29), (4, 0.10, 0.22), (5, 0.09, 0.17)]),
        ("Apple Studio 19", (1440.0, 900.0), (403.0, 236.0), (0.90, 0.90), &[(3, 0.13, 0.28), (4, 0.10, 0.21), (5, 0.09, 0.17)]),
        ("Apple Cinema 20", (1680.0, 1050.0), (440.0, 268.0), (0.90, 0.90), &[(3, 0.13, 0.28), (4, 0.10, 0.21), (5, 0.09, 0.17)]),
        ("LG 21 UltraWide", (2560.0, 1080.0), (470.0, 290.0), (0.90, 0.90), &[(3, 0.09, 0.19), (4, 0.09, 0.14), (5, 0.09, 0.11)]),
        ("ASUS 22 FHD", (1920.0, 1080.0), (485.0, 290.0), (0.90, 0.90), &[(3, 0.12, 0.25), (4, 0.09, 0.19), (5, 0.09, 0.15)]),
        ("Dell 24 FHD", (1920.0, 1080.0), (531.3, 298.6), (0.90, 0.90), &[(3, 0.12, 0.25), (4, 0.09, 0.19), (5, 0.09, 0.15)]),
        ("LG 27 4K", (3840.0, 2160.0), (596.8, 336.4), (0.90, 0.90), &[(3, 0.12, 0.25), (4, 0.09, 0.19), (5, 0.09, 0.15)]),
        ("BenQ 30 4K", (3840.0, 2160.0), (657.5, 376.3), (0.90, 0.90), &[(3, 0.12, 0.25), (4, 0.09, 0.19), (5, 0.09, 0.15)]),
        ("BenQ 32 4K", (3840.0, 2160.0), (711.5, 398.9), (0.84, 0.90), &[(3, 0.12, 0.27), (4, 0.09, 0.20), (5, 0.09, 0.16)]),
        ("LG 34 UWHD", (2560.0, 1080.0), (798.5, 336.5), (0.75, 0.90), &[(3, 0.10, 0.22), (4, 0.09, 0.17), (5, 0.09, 0.14)]),
        ("LG 34 UWQHD", (3440.0, 1440.0), (799.8, 334.8), (0.75, 0.90), &[(3, 0.10, 0.22), (4, 0.09, 0.17), (5, 0.09, 0.13)]),
        ("Samsung 32 TV", (1920.0, 1080.0), (715.0, 406.0), (0.83, 0.90), &[(3, 0.13, 0.27), (4, 0.09, 0.20), (5, 0.09, 0.16)]),
        ("Samsung 40 TV", (3840.0, 2160.0), (889.0, 510.0), (0.67, 0.90), &[(3, 0.16, 0.30), (4, 0.12, 0.25), (5, 0.09, 0.20)]),
        ("LG 43 TV", (3840.0, 2160.0), (956.0, 551.0), (0.62, 0.90), &[(3, 0.17, 0.30), (4, 0.13, 0.27), (5, 0.10, 0.22)]),
        ("Samsung 50 TV", (3840.0, 2160.0), (1110.0, 630.0), (0.54, 0.90), &[(3, 0.19, 0.30), (4, 0.15, 0.30), (5, 0.12, 0.25)]),
        ("LG 55 OLED", (3840.0, 2160.0), (1210.0, 715.0), (0.49, 0.83), &[(3, 0.21, 0.30), (4, 0.16, 0.30), (5, 0.13, 0.28)]),
        ("Vizio 60 TV", (3840.0, 2160.0), (1320.0, 750.0), (0.45, 0.80), &[(3, 0.23, 0.30), (4, 0.17, 0.30), (5, 0.14, 0.30)]),
    ];

    #[test]
    fn twenty_one_screen_width_min_max_and_comfortable_width_regressions() {
        assert_eq!(AppearanceModel::comfortable_width(None), 0.9);
        for &(model, (pw, ph), (phys_w, phys_h), (exp_h, exp_v), rows) in SCREENS {
            assert!(
                (AppearanceModel::comfortable_width(Some(phys_w)) - exp_h).abs() <= 0.01,
                "{model} horizontal comfortable width"
            );
            assert!(
                (AppearanceModel::comfortable_width(Some(phys_h)) - exp_v).abs() <= 0.01,
                "{model} vertical comfortable width"
            );
            for &(row_count, exp_min, exp_max) in rows {
                let ratio = (pw * exp_h) / (ph * 0.8);
                let (lo, hi) =
                    AppearanceModel::good_values_for_thumbnails_width_min_max(ratio, row_count as f64);
                assert!((lo - exp_min).abs() <= 0.01, "{model} row {row_count} min {lo} != {exp_min}");
                assert!((hi - exp_max).abs() <= 0.01, "{model} row {row_count} max {hi} != {exp_max}");
            }
        }
    }

    #[test]
    fn portrait_and_placeholder_geometry_rules() {
        let (lo, hi) = AppearanceModel::good_values_for_thumbnails_width_min_max(0.5, 4.0);
        assert!((lo - 0.325).abs() <= 0.001);
        assert!((hi - 0.30).abs() <= 0.001);
        assert!(ThumbnailPlaceholderLayout::reserves_window_geometry(
            Some(Size::new(1200.0, 800.0)),
            true
        ));
        assert!(!ThumbnailPlaceholderLayout::reserves_window_geometry(
            Some(Size::new(1200.0, 800.0)),
            false
        ));
        assert!(!ThumbnailPlaceholderLayout::reserves_window_geometry(
            None, true
        ));
    }
}
