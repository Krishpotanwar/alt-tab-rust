use crate::types::{Direction, Pid};
use crate::window_state::{ApplicationState, WindowState};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const MIN_SHORTCUT_COUNT: usize = 1;
pub const MAX_SHORTCUT_COUNT: usize = 9;
pub const GESTURE_SHORTCUT_INDEX: usize = MAX_SHORTCUT_COUNT;
pub const NUM_SHORTCUT_SLOTS: usize = MAX_SHORTCUT_COUNT + 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MenubarIconPreference {
    Outlined = 0,
    Filled = 1,
    Colored = 2,
    LegacyOutlined = 3,
    LegacyFilled = 4,
    LegacyColored = 5,
}

impl MenubarIconPreference {
    pub const ALL: [Self; 6] = [
        Self::Outlined,
        Self::Filled,
        Self::Colored,
        Self::LegacyOutlined,
        Self::LegacyFilled,
        Self::LegacyColored,
    ];

    pub fn is_template(self) -> bool {
        !matches!(self, Self::Colored | Self::LegacyColored)
    }

    pub fn from_index(i: usize) -> Option<Self> {
        Self::ALL.get(i).copied()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GesturePreference {
    Disabled = 0,
    ThreeFingerHorizontalSwipe = 1,
    ThreeFingerVerticalSwipe = 2,
    FourFingerHorizontalSwipe = 3,
    FourFingerVerticalSwipe = 4,
}

impl GesturePreference {
    pub const ALL: [Self; 5] = [
        Self::Disabled,
        Self::ThreeFingerHorizontalSwipe,
        Self::ThreeFingerVerticalSwipe,
        Self::FourFingerHorizontalSwipe,
        Self::FourFingerVerticalSwipe,
    ];

    pub fn is_horizontal(self) -> bool {
        matches!(
            self,
            Self::ThreeFingerHorizontalSwipe | Self::FourFingerHorizontalSwipe
        )
    }

    pub fn required_fingers(self) -> usize {
        match self {
            Self::ThreeFingerHorizontalSwipe | Self::ThreeFingerVerticalSwipe => 3,
            Self::FourFingerHorizontalSwipe | Self::FourFingerVerticalSwipe => 4,
            Self::Disabled => 0,
        }
    }

    pub fn from_index(i: usize) -> Option<Self> {
        Self::ALL.get(i).copied()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LanguagePreference {
    SystemDefault = 0,
    Indonesian = 1,
    German = 2,
    English = 3,
    Spanish = 4,
    French = 5,
    Italian = 6,
    Dutch = 7,
    Polish = 8,
    PortugueseBrasil = 9,
    Swedish = 10,
    Vietnamese = 11,
    Turkish = 12,
    Russian = 13,
    Hebrew = 14,
    Arabic = 15,
    Thai = 16,
    Japanese = 17,
    ChineseSimplified = 18,
    ChineseTraditional = 19,
    ChineseHongKong = 20,
    Korean = 21,
}

impl LanguagePreference {
    pub const ALL: [Self; 22] = [
        Self::SystemDefault,
        Self::Indonesian,
        Self::German,
        Self::English,
        Self::Spanish,
        Self::French,
        Self::Italian,
        Self::Dutch,
        Self::Polish,
        Self::PortugueseBrasil,
        Self::Swedish,
        Self::Vietnamese,
        Self::Turkish,
        Self::Russian,
        Self::Hebrew,
        Self::Arabic,
        Self::Thai,
        Self::Japanese,
        Self::ChineseSimplified,
        Self::ChineseTraditional,
        Self::ChineseHongKong,
        Self::Korean,
    ];

    pub fn display_name(self) -> &'static str {
        match self {
            Self::SystemDefault => "System Default",
            Self::Arabic => "العربية",
            Self::German => "Deutsch",
            Self::English => "English",
            Self::Spanish => "Español",
            Self::Hebrew => "עִבְרִית",
            Self::French => "Français",
            Self::Indonesian => "Bahasa Indonesia",
            Self::Italian => "Italiano",
            Self::Japanese => "日本語",
            Self::Korean => "한국어",
            Self::Dutch => "Nederlands",
            Self::Polish => "Polski",
            Self::PortugueseBrasil => "Português (Brasil)",
            Self::Russian => "Русский",
            Self::Swedish => "Svenska",
            Self::Thai => "ภาษาไทย",
            Self::Turkish => "Türkçe",
            Self::Vietnamese => "Tiếng Việt",
            Self::ChineseSimplified => "简体中文",
            Self::ChineseTraditional => "繁體中文",
            Self::ChineseHongKong => "繁體中文 (香港)",
        }
    }

    pub fn apple_code(self) -> Option<&'static str> {
        match self {
            Self::SystemDefault => None,
            Self::Arabic => Some("ar"),
            Self::German => Some("de"),
            Self::English => Some("en"),
            Self::Spanish => Some("es"),
            Self::Hebrew => Some("he"),
            Self::French => Some("fr"),
            Self::Indonesian => Some("id"),
            Self::Italian => Some("it"),
            Self::Japanese => Some("ja"),
            Self::Korean => Some("ko"),
            Self::Dutch => Some("nl"),
            Self::Polish => Some("pl"),
            Self::PortugueseBrasil => Some("pt-BR"),
            Self::Russian => Some("ru"),
            Self::Swedish => Some("sv"),
            Self::Thai => Some("th"),
            Self::Turkish => Some("tr"),
            Self::Vietnamese => Some("vi"),
            Self::ChineseSimplified => Some("zh-CN"),
            Self::ChineseTraditional => Some("zh-TW"),
            Self::ChineseHongKong => Some("zh-HK"),
        }
    }

    pub fn from_index(i: usize) -> Option<Self> {
        Self::ALL.get(i).copied()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ShortcutStylePreference {
    FocusOnRelease = 0,
    DoNothingOnRelease = 1,
    SearchOnRelease = 2,
}

impl ShortcutStylePreference {
    pub const ALL: [Self; 3] = [
        Self::FocusOnRelease,
        Self::DoNothingOnRelease,
        Self::SearchOnRelease,
    ];
    pub fn from_index(i: usize) -> Option<Self> {
        Self::ALL.get(i).copied()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ShowHowPreference {
    Show = 0,
    Hide = 1,
    ShowAtTheEnd = 2,
}

impl ShowHowPreference {
    pub const ALL: [Self; 3] = [Self::Show, Self::Hide, Self::ShowAtTheEnd];
    pub fn from_index(i: usize) -> Option<Self> {
        Self::ALL.get(i).copied()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WindowOrderPreference {
    RecentlyFocused = 0,
    RecentlyCreated = 1,
    Alphabetical = 2,
    Space = 3,
}

impl WindowOrderPreference {
    pub const ALL: [Self; 4] = [
        Self::RecentlyFocused,
        Self::RecentlyCreated,
        Self::Alphabetical,
        Self::Space,
    ];
    pub fn from_index(i: usize) -> Option<Self> {
        Self::ALL.get(i).copied()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AppsToShowPreference {
    All = 0,
    Active = 1,
    NonActive = 2,
    UnderCursor = 3,
    AppUnderCursor = 4,
}

impl AppsToShowPreference {
    pub const ALL: [Self; 5] = [
        Self::All,
        Self::Active,
        Self::NonActive,
        Self::UnderCursor,
        Self::AppUnderCursor,
    ];
    pub fn from_index(i: usize) -> Option<Self> {
        Self::ALL.get(i).copied()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SpacesToShowPreference {
    All = 0,
    Visible = 1,
    NonVisible = 2,
}

impl SpacesToShowPreference {
    pub const ALL: [Self; 3] = [Self::All, Self::Visible, Self::NonVisible];
    pub fn from_index(i: usize) -> Option<Self> {
        Self::ALL.get(i).copied()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ScreensToShowPreference {
    All = 0,
    ShowingAltTab = 1,
}

impl ScreensToShowPreference {
    pub const ALL: [Self; 2] = [Self::All, Self::ShowingAltTab];
    pub fn from_index(i: usize) -> Option<Self> {
        Self::ALL.get(i).copied()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ShowOnScreenPreference {
    Active = 0,
    IncludingMouse = 1,
    IncludingMenubar = 2,
}

impl ShowOnScreenPreference {
    pub const ALL: [Self; 3] = [Self::Active, Self::IncludingMouse, Self::IncludingMenubar];
    pub fn from_index(i: usize) -> Option<Self> {
        Self::ALL.get(i).copied()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TitleTruncationPreference {
    Start = 0,
    Middle = 1,
    End = 2,
}

impl TitleTruncationPreference {
    pub const ALL: [Self; 3] = [Self::Start, Self::Middle, Self::End];
    pub fn from_index(i: usize) -> Option<Self> {
        Self::ALL.get(i).copied()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GroupAppsPreference {
    MainWindow = 0,
    AllWindows = 1,
}

impl GroupAppsPreference {
    pub const ALL: [Self; 2] = [Self::MainWindow, Self::AllWindows];
    pub fn from_index(i: usize) -> Option<Self> {
        Self::ALL.get(i).copied()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GroupTabsPreference {
    SingleWindow = 0,
    SeparateWindows = 1,
}

impl GroupTabsPreference {
    pub const ALL: [Self; 2] = [Self::SingleWindow, Self::SeparateWindows];
    pub fn from_index(i: usize) -> Option<Self> {
        Self::ALL.get(i).copied()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CursorFollowFocus {
    Never = 0,
    Always = 1,
    DifferentScreen = 2,
}

impl CursorFollowFocus {
    pub const ALL: [Self; 3] = [Self::Never, Self::Always, Self::DifferentScreen];
    pub fn from_index(i: usize) -> Option<Self> {
        Self::ALL.get(i).copied()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ShowTitlesPreference {
    WindowTitle = 0,
    AppName = 1,
    AppNameAndWindowTitle = 2,
}

impl ShowTitlesPreference {
    pub const ALL: [Self; 3] = [
        Self::WindowTitle,
        Self::AppName,
        Self::AppNameAndWindowTitle,
    ];
    pub fn from_index(i: usize) -> Option<Self> {
        Self::ALL.get(i).copied()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AppearanceStylePreference {
    Thumbnails = 0,
    AppIcons = 1,
    Titles = 2,
}

impl AppearanceStylePreference {
    pub const ALL: [Self; 3] = [Self::Thumbnails, Self::AppIcons, Self::Titles];
    pub fn from_index(i: usize) -> Option<Self> {
        Self::ALL.get(i).copied()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AppearanceSizePreference {
    Small = 0,
    Medium = 1,
    Large = 2,
    Auto = 3,
}

impl AppearanceSizePreference {
    pub const ALL: [Self; 4] = [Self::Small, Self::Medium, Self::Large, Self::Auto];
    pub fn from_index(i: usize) -> Option<Self> {
        Self::ALL.get(i).copied()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AppearanceThemePreference {
    Light = 0,
    Dark = 1,
    System = 2,
}

impl AppearanceThemePreference {
    pub const ALL: [Self; 3] = [Self::Light, Self::Dark, Self::System];
    pub fn from_index(i: usize) -> Option<Self> {
        Self::ALL.get(i).copied()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum UpdatePolicyPreference {
    Manual = 0,
    AutoCheck = 1,
    AutoInstall = 2,
}

impl UpdatePolicyPreference {
    pub const ALL: [Self; 3] = [Self::Manual, Self::AutoCheck, Self::AutoInstall];
    pub fn from_index(i: usize) -> Option<Self> {
        Self::ALL.get(i).copied()
    }
}

/// Exception hide rule persisted in JSON under `"0".."4"` with legacy `"windowTitleDoesNotContain"` fallback.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ExceptionHidePreference {
    #[serde(rename = "0")]
    None,
    #[serde(rename = "1")]
    Always,
    #[serde(rename = "2")]
    WhenNoOpenWindow,
    #[serde(rename = "3")]
    WindowTitleContains,
    #[serde(rename = "4")]
    WindowTitleDoesNotContain,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ExceptionIgnorePreference {
    #[serde(rename = "0")]
    None,
    #[serde(rename = "1")]
    Always,
    #[serde(rename = "2")]
    WhenFullscreen,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExceptionEntry {
    pub bundle_identifier: String,
    pub hide: ExceptionHidePreference,
    pub ignore: ExceptionIgnorePreference,
    pub window_title_contains: Option<Vec<String>>,
}

#[derive(Serialize, Deserialize)]
struct ExceptionEntryWire {
    #[serde(rename = "bundleIdentifier")]
    bundle_identifier: String,
    hide: ExceptionHidePreference,
    ignore: ExceptionIgnorePreference,
    #[serde(
        rename = "windowTitleContains",
        skip_serializing_if = "Option::is_none"
    )]
    window_title_contains: Option<serde_json::Value>,
    #[serde(
        rename = "windowTitleDoesNotContain",
        skip_serializing_if = "Option::is_none"
    )]
    window_title_does_not_contain: Option<bool>,
}

impl Serialize for ExceptionEntry {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let (hide, neg_flag) = if self.hide == ExceptionHidePreference::WindowTitleDoesNotContain {
            (ExceptionHidePreference::None, Some(true))
        } else {
            (self.hide, None)
        };
        let wire = ExceptionEntryWire {
            bundle_identifier: self.bundle_identifier.clone(),
            hide,
            ignore: self.ignore,
            window_title_contains: self
                .window_title_contains
                .as_ref()
                .map(|v| serde_json::Value::Array(v.iter().cloned().map(serde_json::Value::String).collect())),
            window_title_does_not_contain: neg_flag,
        };
        wire.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ExceptionEntry {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = ExceptionEntryWire::deserialize(deserializer)?;
        let hide = if wire.hide == ExceptionHidePreference::None
            && wire.window_title_does_not_contain == Some(true)
        {
            ExceptionHidePreference::WindowTitleDoesNotContain
        } else {
            wire.hide
        };
        let window_title_contains = match wire.window_title_contains {
            Some(serde_json::Value::Array(arr)) => {
                let items: Vec<String> = arr
                    .into_iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect();
                if items.is_empty() {
                    None
                } else {
                    Some(items)
                }
            }
            Some(serde_json::Value::String(s)) if !s.is_empty() => Some(vec![s]),
            _ => None,
        };
        Ok(Self {
            bundle_identifier: wire.bundle_identifier,
            hide,
            ignore: wire.ignore,
            window_title_contains,
        })
    }
}

pub fn default_exceptions() -> Vec<ExceptionEntry> {
    let entries = [
        ("com.apple.finder", ExceptionHidePreference::WhenNoOpenWindow, ExceptionIgnorePreference::None),
        ("com.apple.ScreenSharing", ExceptionHidePreference::None, ExceptionIgnorePreference::WhenFullscreen),
        ("com.microsoft.rdc.macos", ExceptionHidePreference::None, ExceptionIgnorePreference::WhenFullscreen),
        ("com.teamviewer.TeamViewer", ExceptionHidePreference::None, ExceptionIgnorePreference::WhenFullscreen),
        ("org.virtualbox.app.VirtualBoxVM", ExceptionHidePreference::None, ExceptionIgnorePreference::WhenFullscreen),
        ("com.parallels.", ExceptionHidePreference::None, ExceptionIgnorePreference::WhenFullscreen),
        ("com.citrix.XenAppViewer", ExceptionHidePreference::None, ExceptionIgnorePreference::WhenFullscreen),
        ("com.citrix.receiver.icaviewer.mac", ExceptionHidePreference::None, ExceptionIgnorePreference::WhenFullscreen),
        ("com.nicesoftware.dcvviewer", ExceptionHidePreference::None, ExceptionIgnorePreference::WhenFullscreen),
        ("com.vmware.fusion", ExceptionHidePreference::None, ExceptionIgnorePreference::WhenFullscreen),
        ("com.utmapp.UTM", ExceptionHidePreference::None, ExceptionIgnorePreference::WhenFullscreen),
        ("com.McAfee.McAfeeSafariHost", ExceptionHidePreference::Always, ExceptionIgnorePreference::None),
    ];
    entries
        .into_iter()
        .map(|(bundle_id, hide, ignore)| ExceptionEntry {
            bundle_identifier: bundle_id.to_string(),
            hide,
            ignore,
            window_title_contains: None,
        })
        .collect()
}

/// Pure representation of a keyboard shortcut binding (Carbon keycode + cleaned modifier mask + readable label).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ShortcutBinding {
    pub key_code: Option<u32>,
    pub modifiers: u32,
    pub readable: String,
}

impl ShortcutBinding {
    pub fn new(key_code: Option<u32>, modifiers: u32, readable: impl Into<String>) -> Self {
        Self {
            key_code,
            modifiers: crate::types::carbon_mods::clean(modifiers),
            readable: readable.into(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.key_code.is_none() && self.modifiers == 0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShortcutSlotConfig {
    pub hold_shortcut: Option<ShortcutBinding>,
    pub next_window_shortcut: Option<ShortcutBinding>,
    pub apps_to_show: AppsToShowPreference,
    pub spaces_to_show: SpacesToShowPreference,
    pub screens_to_show: ScreensToShowPreference,
    pub show_minimized_windows: ShowHowPreference,
    pub show_hidden_windows: ShowHowPreference,
    pub show_fullscreen_windows: ShowHowPreference,
    pub show_windowless_apps: ShowHowPreference,
    pub window_order: WindowOrderPreference,
    pub shortcut_style: ShortcutStylePreference,
    pub group_apps: GroupAppsPreference,
    pub group_tabs: GroupTabsPreference,
    pub appearance_style_override: Option<AppearanceStylePreference>,
    pub appearance_size_override: Option<AppearanceSizePreference>,
    pub appearance_theme_override: Option<AppearanceThemePreference>,
    pub shortcut_style_override: Option<ShortcutStylePreference>,
    pub preview_focused_window_override: Option<bool>,
}

impl ShortcutSlotConfig {
    pub fn default_for_index(index: usize) -> Self {
        use crate::types::{carbon_mods, key_codes};
        let hold_shortcut = if index < MAX_SHORTCUT_COUNT {
            Some(ShortcutBinding::new(None, carbon_mods::OPTION_KEY, "⌥"))
        } else {
            None
        };
        let next_window_shortcut = match index {
            0 => Some(ShortcutBinding::new(Some(key_codes::TAB), 0, "⇥")),
            1 => Some(ShortcutBinding::new(Some(key_codes::GRAVE), 0, "`")),
            _ => None,
        };
        let apps_to_show = match index {
            1 => AppsToShowPreference::Active,
            2 => AppsToShowPreference::NonActive,
            _ => AppsToShowPreference::All,
        };
        Self {
            hold_shortcut,
            next_window_shortcut,
            apps_to_show,
            spaces_to_show: SpacesToShowPreference::All,
            screens_to_show: ScreensToShowPreference::All,
            show_minimized_windows: ShowHowPreference::Show,
            show_hidden_windows: ShowHowPreference::Show,
            show_fullscreen_windows: ShowHowPreference::Show,
            show_windowless_apps: ShowHowPreference::ShowAtTheEnd,
            window_order: WindowOrderPreference::RecentlyFocused,
            shortcut_style: ShortcutStylePreference::FocusOnRelease,
            group_apps: GroupAppsPreference::AllWindows,
            group_tabs: GroupTabsPreference::SingleWindow,
            appearance_style_override: None,
            appearance_size_override: None,
            appearance_theme_override: None,
            shortcut_style_override: None,
            preview_focused_window_override: None,
        }
    }
}

/// Complete preferences state (all upstream features unlocked with zero paywall gates).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreferencesState {
    pub shortcut_count: usize,
    pub next_window_gesture: GesturePreference,
    pub focus_window_shortcut: Option<ShortcutBinding>,
    pub previous_window_shortcut: Option<ShortcutBinding>,
    pub cancel_shortcut: Option<ShortcutBinding>,
    pub close_window_shortcut: Option<ShortcutBinding>,
    pub min_demin_window_shortcut: Option<ShortcutBinding>,
    pub toggle_fullscreen_window_shortcut: Option<ShortcutBinding>,
    pub quit_app_shortcut: Option<ShortcutBinding>,
    pub hide_show_app_shortcut: Option<ShortcutBinding>,
    pub search_shortcut: Option<ShortcutBinding>,
    pub show_search_hint: bool,
    pub arrow_keys_enabled: bool,
    pub vim_keys_enabled: bool,
    pub mouse_hover_enabled: bool,
    pub cursor_follow_focus: CursorFollowFocus,
    pub trackpad_haptic_feedback_enabled: bool,
    pub hide_colored_circles: bool,
    pub window_display_delay_ms: u64,
    pub appearance_style: AppearanceStylePreference,
    pub appearance_size: AppearanceSizePreference,
    pub appearance_theme: AppearanceThemePreference,
    pub show_on_screen: ShowOnScreenPreference,
    pub title_truncation: TitleTruncationPreference,
    pub show_titles: ShowTitlesPreference,
    pub fade_out_animation: bool,
    pub preview_fade_in_animation: bool,
    pub start_at_login: bool,
    pub menubar_icon: MenubarIconPreference,
    pub menubar_icon_shown: bool,
    pub language: LanguagePreference,
    pub exceptions: Vec<ExceptionEntry>,
    pub update_policy: UpdatePolicyPreference,
    pub hide_thumbnails: bool,
    pub hide_space_number_labels: bool,
    pub hide_status_icons: bool,
    pub preview_selected_window: bool,
    pub capture_windows_in_background: bool,
    pub screen_recording_permission_skipped: bool,
    pub settings_window_shown_on_first_launch: bool,
    pub slots: Vec<ShortcutSlotConfig>,
}

impl Default for PreferencesState {
    fn default() -> Self {
        use crate::types::{carbon_mods, key_codes};
        Self {
            shortcut_count: 2,
            next_window_gesture: GesturePreference::Disabled,
            focus_window_shortcut: Some(ShortcutBinding::new(Some(key_codes::RETURN), 0, "↩")),
            previous_window_shortcut: Some(ShortcutBinding::new(None, carbon_mods::SHIFT_KEY, "⇧")),
            cancel_shortcut: Some(ShortcutBinding::new(Some(key_codes::ESCAPE), 0, "⎋")),
            close_window_shortcut: Some(ShortcutBinding::new(Some(0x0D), 0, "W")), // kVK_ANSI_W
            min_demin_window_shortcut: Some(ShortcutBinding::new(Some(0x2E), 0, "M")), // kVK_ANSI_M
            toggle_fullscreen_window_shortcut: Some(ShortcutBinding::new(Some(0x03), 0, "F")), // kVK_ANSI_F
            quit_app_shortcut: Some(ShortcutBinding::new(Some(0x0C), 0, "Q")), // kVK_ANSI_Q
            hide_show_app_shortcut: Some(ShortcutBinding::new(Some(0x04), 0, "H")), // kVK_ANSI_H
            search_shortcut: Some(ShortcutBinding::new(Some(0x01), 0, "S")), // kVK_ANSI_S
            show_search_hint: true,
            arrow_keys_enabled: true,
            vim_keys_enabled: false,
            mouse_hover_enabled: false,
            cursor_follow_focus: CursorFollowFocus::Never,
            trackpad_haptic_feedback_enabled: true,
            hide_colored_circles: false,
            window_display_delay_ms: 100,
            appearance_style: AppearanceStylePreference::Thumbnails,
            appearance_size: AppearanceSizePreference::Auto,
            appearance_theme: AppearanceThemePreference::System,
            show_on_screen: ShowOnScreenPreference::Active,
            title_truncation: TitleTruncationPreference::End,
            show_titles: ShowTitlesPreference::WindowTitle,
            fade_out_animation: false,
            preview_fade_in_animation: true,
            start_at_login: true,
            menubar_icon: MenubarIconPreference::Outlined,
            menubar_icon_shown: true,
            language: LanguagePreference::SystemDefault,
            exceptions: default_exceptions(),
            update_policy: UpdatePolicyPreference::AutoCheck,
            hide_thumbnails: false,
            hide_space_number_labels: true,
            hide_status_icons: false,
            preview_selected_window: false,
            capture_windows_in_background: true,
            screen_recording_permission_skipped: false,
            settings_window_shown_on_first_launch: false,
            slots: (0..NUM_SHORTCUT_SLOTS)
                .map(ShortcutSlotConfig::default_for_index)
                .collect(),
        }
    }
}

impl PreferencesState {
    pub fn slot(&self, index: usize) -> &ShortcutSlotConfig {
        self.slots.get(index).unwrap_or(&self.slots[0])
    }

    pub fn effective_appearance_style(&self, index: usize) -> AppearanceStylePreference {
        self.slot(index)
            .appearance_style_override
            .unwrap_or(self.appearance_style)
    }

    pub fn effective_appearance_size(&self, index: usize) -> AppearanceSizePreference {
        self.slot(index)
            .appearance_size_override
            .unwrap_or(self.appearance_size)
    }

    pub fn effective_appearance_theme(&self, index: usize) -> AppearanceThemePreference {
        self.slot(index)
            .appearance_theme_override
            .unwrap_or(self.appearance_theme)
    }

    pub fn effective_shortcut_style(&self, index: usize) -> ShortcutStylePreference {
        self.slot(index)
            .shortcut_style_override
            .unwrap_or(self.slot(index).shortcut_style)
    }

    pub fn effective_preview_selected_window(&self, index: usize) -> bool {
        self.slot(index)
            .preview_focused_window_override
            .unwrap_or(self.preview_selected_window)
    }

    pub fn shows_one_window_per_app(&self, index: usize) -> bool {
        self.slot(index).group_apps == GroupAppsPreference::MainWindow
    }

    pub fn effective_window_order(&self, index: usize) -> WindowOrderPreference {
        self.slot(index).window_order
    }

    pub fn effective_show_windowless_apps(&self, index: usize) -> ShowHowPreference {
        self.slot(index).show_windowless_apps
    }

    pub fn effective_show_hidden_windows(&self, index: usize) -> ShowHowPreference {
        self.slot(index).show_hidden_windows
    }

    pub fn effective_show_minimized_windows(&self, index: usize) -> ShowHowPreference {
        self.slot(index).show_minimized_windows
    }

    pub fn effective_show_fullscreen_windows(&self, index: usize) -> ShowHowPreference {
        self.slot(index).show_fullscreen_windows
    }

    pub fn any_shortcut_uses_preview(&self) -> bool {
        (0..NUM_SHORTCUT_SLOTS).any(|i| self.effective_preview_selected_window(i))
    }

    pub fn any_shortcut_shows_window_captures(&self) -> bool {
        self.any_shortcut_uses_preview()
            || (0..NUM_SHORTCUT_SLOTS)
                .any(|i| self.effective_appearance_style(i) == AppearanceStylePreference::Thumbnails)
    }

    pub fn index_to_name(base_name: &str, index: usize) -> String {
        if index == 0 {
            base_name.to_string()
        } else {
            format!("{}{}", base_name, index + 1)
        }
    }

    pub fn name_to_index(name: &str) -> usize {
        let digits: String = name
            .chars()
            .rev()
            .take_while(|c| c.is_ascii_digit())
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        digits
            .parse::<usize>()
            .ok()
            .and_then(|n| n.checked_sub(1))
            .unwrap_or(0)
    }

    /// Maps a localized or ASCII key for vim directional cycling.
    pub fn vim_direction_for_char(ch: char) -> Option<Direction> {
        match ch {
            'h' => Some(Direction::Left),
            'j' => Some(Direction::Down),
            'k' => Some(Direction::Up),
            'l' => Some(Direction::Right),
            _ => None,
        }
    }

    /// Parses boolean preference strings across `"true"/"false"` and NSNumber `"1"/"0"`.
    pub fn parse_bool_flexible(s: &str) -> Option<bool> {
        match s.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" => Some(true),
            "false" | "0" | "no" => Some(false),
            _ => None,
        }
    }

    /// Import upstream `AltTab` string-encoded defaults dictionary (JSON or UserDefaults dump).
    pub fn apply_upstream_string_map(&mut self, map: &HashMap<String, String>) {
        if let Some(v) = map.get("shortcutCount").and_then(|s| s.parse::<usize>().ok()) {
            self.shortcut_count = v.clamp(MIN_SHORTCUT_COUNT, MAX_SHORTCUT_COUNT);
        }
        if let Some(v) = map
            .get("nextWindowGesture")
            .and_then(|s| s.parse::<usize>().ok())
            .and_then(GesturePreference::from_index)
        {
            self.next_window_gesture = v;
        }
        if let Some(v) = map.get("arrowKeysEnabled").and_then(|s| Self::parse_bool_flexible(s)) {
            self.arrow_keys_enabled = v;
        }
        if let Some(v) = map.get("vimKeysEnabled").and_then(|s| Self::parse_bool_flexible(s)) {
            self.vim_keys_enabled = v;
        }
        if let Some(v) = map.get("mouseHoverEnabled").and_then(|s| Self::parse_bool_flexible(s)) {
            self.mouse_hover_enabled = v;
        }
        if let Some(v) = map
            .get("cursorFollowFocus")
            .and_then(|s| s.parse::<usize>().ok())
            .and_then(CursorFollowFocus::from_index)
        {
            self.cursor_follow_focus = v;
        }
        if let Some(v) = map
            .get("trackpadHapticFeedbackEnabled")
            .and_then(|s| Self::parse_bool_flexible(s))
        {
            self.trackpad_haptic_feedback_enabled = v;
        }
        if let Some(v) = map.get("hideColoredCircles").and_then(|s| Self::parse_bool_flexible(s)) {
            self.hide_colored_circles = v;
        }
        if let Some(v) = map.get("showSearchHint").and_then(|s| Self::parse_bool_flexible(s)) {
            self.show_search_hint = v;
        }
        if let Some(v) = map
            .get("appearanceStyle")
            .and_then(|s| s.parse::<usize>().ok())
            .and_then(AppearanceStylePreference::from_index)
        {
            self.appearance_style = v;
        }
        if let Some(v) = map
            .get("appearanceSize")
            .and_then(|s| s.parse::<usize>().ok())
            .and_then(AppearanceSizePreference::from_index)
        {
            self.appearance_size = v;
        }
        if let Some(v) = map
            .get("appearanceTheme")
            .and_then(|s| s.parse::<usize>().ok())
            .and_then(AppearanceThemePreference::from_index)
        {
            self.appearance_theme = v;
        }
        if let Some(v) = map
            .get("showOnScreen")
            .and_then(|s| s.parse::<usize>().ok())
            .and_then(ShowOnScreenPreference::from_index)
        {
            self.show_on_screen = v;
        }
        if let Some(v) = map
            .get("titleTruncation")
            .and_then(|s| s.parse::<usize>().ok())
            .and_then(TitleTruncationPreference::from_index)
        {
            self.title_truncation = v;
        }
        if let Some(v) = map
            .get("showTitles")
            .and_then(|s| s.parse::<usize>().ok())
            .and_then(ShowTitlesPreference::from_index)
        {
            self.show_titles = v;
        }
        if let Some(v) = map.get("fadeOutAnimation").and_then(|s| Self::parse_bool_flexible(s)) {
            self.fade_out_animation = v;
        }
        if let Some(v) = map
            .get("previewFadeInAnimation")
            .and_then(|s| Self::parse_bool_flexible(s))
        {
            self.preview_fade_in_animation = v;
        }
        if let Some(v) = map.get("startAtLogin").and_then(|s| Self::parse_bool_flexible(s)) {
            self.start_at_login = v;
        }
        if let Some(v) = map
            .get("menubarIcon")
            .and_then(|s| s.parse::<usize>().ok())
            .and_then(MenubarIconPreference::from_index)
        {
            self.menubar_icon = v;
        }
        if let Some(v) = map.get("menubarIconShown").and_then(|s| Self::parse_bool_flexible(s)) {
            self.menubar_icon_shown = v;
        }
        if let Some(v) = map
            .get("language")
            .and_then(|s| s.parse::<usize>().ok())
            .and_then(LanguagePreference::from_index)
        {
            self.language = v;
        }
        if let Some(v) = map
            .get("windowDisplayDelay")
            .and_then(|s| s.parse::<u64>().ok())
        {
            self.window_display_delay_ms = v;
        }
        if let Some(v) = map
            .get("exceptions")
            .and_then(|s| serde_json::from_str::<Vec<ExceptionEntry>>(s).ok())
        {
            self.exceptions = v;
        }
        if let Some(v) = map
            .get("updatePolicy")
            .and_then(|s| s.parse::<usize>().ok())
            .and_then(UpdatePolicyPreference::from_index)
        {
            self.update_policy = v;
        }
        if let Some(v) = map.get("hideThumbnails").and_then(|s| Self::parse_bool_flexible(s)) {
            self.hide_thumbnails = v;
        }
        if let Some(v) = map
            .get("hideSpaceNumberLabels")
            .and_then(|s| Self::parse_bool_flexible(s))
        {
            self.hide_space_number_labels = v;
        }
        if let Some(v) = map.get("hideStatusIcons").and_then(|s| Self::parse_bool_flexible(s)) {
            self.hide_status_icons = v;
        }
        if let Some(v) = map
            .get("previewFocusedWindow")
            .or_else(|| map.get("previewSelectedWindow"))
            .and_then(|s| Self::parse_bool_flexible(s))
        {
            self.preview_selected_window = v;
        }
        if let Some(v) = map
            .get("captureWindowsInBackground")
            .and_then(|s| Self::parse_bool_flexible(s))
        {
            self.capture_windows_in_background = v;
        }
        if let Some(v) = map
            .get("screenRecordingPermissionSkipped")
            .and_then(|s| Self::parse_bool_flexible(s))
        {
            self.screen_recording_permission_skipped = v;
        }
        if let Some(v) = map
            .get("settingsWindowShownOnFirstLaunch")
            .and_then(|s| Self::parse_bool_flexible(s))
        {
            self.settings_window_shown_on_first_launch = v;
        }

        for idx in 0..self.slots.len().min(NUM_SHORTCUT_SLOTS) {
            let slot = &mut self.slots[idx];
            if let Some(v) = map
                .get(&Self::index_to_name("appsToShow", idx))
                .and_then(|s| s.parse::<usize>().ok())
                .and_then(AppsToShowPreference::from_index)
            {
                slot.apps_to_show = v;
            }
            if let Some(v) = map
                .get(&Self::index_to_name("spacesToShow", idx))
                .and_then(|s| s.parse::<usize>().ok())
                .and_then(SpacesToShowPreference::from_index)
            {
                slot.spaces_to_show = v;
            }
            if let Some(v) = map
                .get(&Self::index_to_name("screensToShow", idx))
                .and_then(|s| s.parse::<usize>().ok())
                .and_then(ScreensToShowPreference::from_index)
            {
                slot.screens_to_show = v;
            }
            if let Some(v) = map
                .get(&Self::index_to_name("showMinimizedWindows", idx))
                .and_then(|s| s.parse::<usize>().ok())
                .and_then(ShowHowPreference::from_index)
            {
                slot.show_minimized_windows = v;
            }
            if let Some(v) = map
                .get(&Self::index_to_name("showHiddenWindows", idx))
                .and_then(|s| s.parse::<usize>().ok())
                .and_then(ShowHowPreference::from_index)
            {
                slot.show_hidden_windows = v;
            }
            if let Some(v) = map
                .get(&Self::index_to_name("showFullscreenWindows", idx))
                .and_then(|s| s.parse::<usize>().ok())
                .and_then(ShowHowPreference::from_index)
            {
                slot.show_fullscreen_windows = v;
            }
            if let Some(v) = map
                .get(&Self::index_to_name("showWindowlessApps", idx))
                .and_then(|s| s.parse::<usize>().ok())
                .and_then(ShowHowPreference::from_index)
            {
                slot.show_windowless_apps = v;
            }
            if let Some(v) = map
                .get(&Self::index_to_name("windowOrder", idx))
                .and_then(|s| s.parse::<usize>().ok())
                .and_then(WindowOrderPreference::from_index)
            {
                slot.window_order = v;
            }
            if let Some(v) = map
                .get(&Self::index_to_name("shortcutStyle", idx))
                .and_then(|s| s.parse::<usize>().ok())
                .and_then(ShortcutStylePreference::from_index)
            {
                slot.shortcut_style = v;
            }
            if let Some(v) = map
                .get(&Self::index_to_name("showAppsOrWindows", idx))
                .or_else(|| map.get(&Self::index_to_name("groupApps", idx)))
                .and_then(|s| s.parse::<usize>().ok())
                .and_then(GroupAppsPreference::from_index)
            {
                slot.group_apps = v;
            }
            if let Some(s) = map
                .get(&Self::index_to_name("showTabsAsWindows", idx))
                .or_else(|| map.get(&Self::index_to_name("groupTabs", idx)))
            {
                if let Some(v) = s.parse::<usize>().ok().and_then(GroupTabsPreference::from_index) {
                    slot.group_tabs = v;
                } else if let Some(b) = Self::parse_bool_flexible(s) {
                    slot.group_tabs = if b {
                        GroupTabsPreference::SeparateWindows
                    } else {
                        GroupTabsPreference::SingleWindow
                    };
                }
            }
            if let Some(v) = map
                .get(&Self::index_to_name("appearanceStyleOverride", idx))
                .and_then(|s| s.parse::<usize>().ok())
                .and_then(AppearanceStylePreference::from_index)
            {
                slot.appearance_style_override = Some(v);
            }
            if let Some(v) = map
                .get(&Self::index_to_name("appearanceSizeOverride", idx))
                .and_then(|s| s.parse::<usize>().ok())
                .and_then(AppearanceSizePreference::from_index)
            {
                slot.appearance_size_override = Some(v);
            }
            if let Some(v) = map
                .get(&Self::index_to_name("appearanceThemeOverride", idx))
                .and_then(|s| s.parse::<usize>().ok())
                .and_then(AppearanceThemePreference::from_index)
            {
                slot.appearance_theme_override = Some(v);
            }
            if let Some(v) = map
                .get(&Self::index_to_name("shortcutStyleOverride", idx))
                .and_then(|s| s.parse::<usize>().ok())
                .and_then(ShortcutStylePreference::from_index)
            {
                slot.shortcut_style_override = Some(v);
            }
            if let Some(v) = map
                .get(&Self::index_to_name("previewFocusedWindowOverride", idx))
                .or_else(|| map.get(&Self::index_to_name("previewSelectedWindowOverride", idx)))
                .and_then(|s| Self::parse_bool_flexible(s))
            {
                slot.preview_focused_window_override = Some(v);
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FullscreenWindowEvidence {
    pub pid: Pid,
    pub wid: u32,
    pub is_fullscreen: bool,
    pub is_on_current_space: bool,
}

pub enum ShortcutExceptionContextResolver {}

impl ShortcutExceptionContextResolver {
    pub fn is_fullscreen(
        context_pid: Option<Pid>,
        context_wid: Option<u32>,
        app_pid: Pid,
        active_window_is_fullscreen: bool,
        windows: &[FullscreenWindowEvidence],
    ) -> bool {
        if let (Some(pid), Some(wid)) = (context_pid, context_wid)
            && pid == app_pid
            && let Some(win) = windows.iter().find(|w| w.pid == app_pid && w.wid == wid)
        {
            return win.is_fullscreen;
        }
        active_window_is_fullscreen
            || windows
                .iter()
                .any(|w| w.pid == app_pid && w.is_fullscreen && w.is_on_current_space)
    }
}

/// Pure matcher for per-app hide & shortcut-ignore rules.
pub enum ExceptionMatcher {}

impl ExceptionMatcher {
    pub fn hides_window(
        s: &WindowState,
        app: &ApplicationState,
        exceptions: &[ExceptionEntry],
        active_app_override: bool,
    ) -> bool {
        let Some(bundle_id) = app.bundle_identifier.as_deref() else {
            return false;
        };
        exceptions.iter().any(|e| {
            !e.bundle_identifier.is_empty()
                && bundle_id.starts_with(&e.bundle_identifier)
                && Self::hide_matches(e, s, active_app_override)
        })
    }

    pub fn hide_matches(
        e: &ExceptionEntry,
        s: &WindowState,
        active_app_override: bool,
    ) -> bool {
        match e.hide {
            ExceptionHidePreference::None => false,
            ExceptionHidePreference::Always => !active_app_override,
            ExceptionHidePreference::WhenNoOpenWindow => !active_app_override && s.is_windowless_app,
            ExceptionHidePreference::WindowTitleContains
            | ExceptionHidePreference::WindowTitleDoesNotContain => {
                let Some(patterns) = e.window_title_contains.as_ref() else {
                    return false;
                };
                for pattern in patterns {
                    if !pattern.is_empty() && s.title.contains(pattern) {
                        return e.hide == ExceptionHidePreference::WindowTitleContains;
                    }
                }
                e.hide == ExceptionHidePreference::WindowTitleDoesNotContain
                    && patterns.iter().any(|p| !p.is_empty())
            }
        }
    }

    pub fn disables_shortcuts(
        app: &ApplicationState,
        is_fullscreen: bool,
        exceptions: &[ExceptionEntry],
    ) -> bool {
        let Some(bundle_id) = app.bundle_identifier.as_deref() else {
            return false;
        };
        exceptions.iter().any(|e| {
            !e.bundle_identifier.is_empty()
                && bundle_id.starts_with(&e.bundle_identifier)
                && (e.ignore == ExceptionIgnorePreference::Always
                    || (e.ignore == ExceptionIgnorePreference::WhenFullscreen && is_fullscreen))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exception_entry_roundtrips_negated_title_flag() {
        let raw = r#"{"bundleIdentifier":"com.test.app","hide":"0","ignore":"1","windowTitleContains":"Secret","windowTitleDoesNotContain":true}"#;
        let parsed: ExceptionEntry = serde_json::from_str(raw).unwrap();
        assert_eq!(parsed.hide, ExceptionHidePreference::WindowTitleDoesNotContain);
        assert_eq!(parsed.window_title_contains, Some(vec!["Secret".to_string()]));
        let reencoded = serde_json::to_string(&parsed).unwrap();
        assert!(reencoded.contains(r#""windowTitleDoesNotContain":true"#));
    }

    #[test]
    fn exception_matcher_respects_active_override_and_prefix() {
        let app = ApplicationState {
            pid: 100,
            bundle_identifier: Some("com.parallels.desktop".to_string()),
            localized_name: Some("Parallels".to_string()),
            is_hidden: false,
        };
        let win = WindowState::test_default("wid-1");
        let exceptions = default_exceptions();
        assert!(ExceptionMatcher::disables_shortcuts(&app, true, &exceptions));
        assert!(!ExceptionMatcher::disables_shortcuts(&app, false, &exceptions));

        let finder = ApplicationState {
            pid: 101,
            bundle_identifier: Some("com.apple.finder".to_string()),
            localized_name: Some("Finder".to_string()),
            is_hidden: false,
        };
        let mut wl = WindowState::test_default("pid-101");
        wl.is_windowless_app = true;
        assert!(ExceptionMatcher::hides_window(&wl, &finder, &exceptions, false));
        assert!(!ExceptionMatcher::hides_window(&wl, &finder, &exceptions, true));
        assert!(!ExceptionMatcher::hides_window(&win, &finder, &exceptions, false));
    }

    #[test]
    fn upstream_string_map_applies_all_global_and_slot_preferences() {
        let mut prefs = PreferencesState::default();
        let mut map = HashMap::new();
        map.insert("appsToShow".to_string(), "1".to_string());
        map.insert("appsToShow2".to_string(), "2".to_string());
        map.insert("windowOrder".to_string(), "1".to_string());
        map.insert("fadeOutAnimation".to_string(), "1".to_string());
        map.insert("previewFocusedWindow".to_string(), "true".to_string());
        map.insert("previewFocusedWindowOverride2".to_string(), "0".to_string());
        map.insert("showAppsOrWindows".to_string(), "0".to_string());
        map.insert("showTabsAsWindows".to_string(), "true".to_string());
        map.insert("screensToShow".to_string(), "1".to_string());
        map.insert("showWindowlessApps".to_string(), "1".to_string());
        map.insert("appearanceSize".to_string(), "3".to_string());
        map.insert("appearanceSizeOverride".to_string(), "0".to_string());
        map.insert("shortcutStyle".to_string(), "1".to_string());
        map.insert("shortcutStyleOverride2".to_string(), "2".to_string());
        map.insert("language".to_string(), "3".to_string());
        map.insert("menubarIcon".to_string(), "2".to_string());
        map.insert("menubarIconShown".to_string(), "0".to_string());
        map.insert("trackpadHapticFeedbackEnabled".to_string(), "0".to_string());
        map.insert("captureWindowsInBackground".to_string(), "0".to_string());

        prefs.apply_upstream_string_map(&map);

        assert_eq!(prefs.slot(0).apps_to_show, AppsToShowPreference::Active);
        assert_eq!(prefs.slot(1).apps_to_show, AppsToShowPreference::NonActive);
        assert_eq!(prefs.slot(0).window_order, WindowOrderPreference::RecentlyCreated);
        assert!(prefs.fade_out_animation);
        assert!(prefs.preview_selected_window);
        assert!(prefs.effective_preview_selected_window(0));
        assert!(!prefs.effective_preview_selected_window(1));
        assert!(prefs.shows_one_window_per_app(0));
        assert_eq!(prefs.slot(0).group_tabs, GroupTabsPreference::SeparateWindows);
        assert_eq!(prefs.slot(0).screens_to_show, ScreensToShowPreference::ShowingAltTab);
        assert_eq!(prefs.slot(0).show_windowless_apps, ShowHowPreference::Hide);
        assert_eq!(prefs.appearance_size, AppearanceSizePreference::Auto);
        assert_eq!(prefs.effective_appearance_size(0), AppearanceSizePreference::Small);
        assert_eq!(prefs.effective_shortcut_style(0), ShortcutStylePreference::DoNothingOnRelease);
        assert_eq!(prefs.effective_shortcut_style(1), ShortcutStylePreference::SearchOnRelease);
        assert_eq!(prefs.language, LanguagePreference::English);
        assert_eq!(prefs.menubar_icon, MenubarIconPreference::Colored);
        assert!(!prefs.menubar_icon_shown);
        assert!(!prefs.trackpad_haptic_feedback_enabled);
        assert!(!prefs.capture_windows_in_background);
    }
}
