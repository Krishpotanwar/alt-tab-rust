//! Localization loader (`Localizable.strings` across 22 locales), RTL check, and bundled icons/illustrations.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};

use alttab_core::preferences::{LanguagePreference, MenubarIconPreference};
use alttab_macos::preferences_store::PreferencesStore;
use objc2::AnyThread;
use objc2::rc::Retained;
use objc2_app_kit::{NSImage, NSUserInterfaceLayoutDirection};
use objc2_foundation::{NSBundle, NSLocale, NSString};

pub struct L10n {
    tables: RwLock<HashMap<String, HashMap<String, String>>>,
}

impl L10n {
    pub fn shared() -> &'static Self {
        static INST: OnceLock<L10n> = OnceLock::new();
        INST.get_or_init(|| Self {
            tables: RwLock::new(HashMap::new()),
        })
    }

    pub fn tr(key: &str) -> String {
        let lang = PreferencesStore::shared().snapshot().language;
        let code = match lang.apple_code() {
            Some(c) => c.to_string(),
            None => system_preferred_language_code(),
        };
        let table = Self::shared().table_for(&code);
        if let Some(val) = table.get(key) {
            return val.clone();
        }
        let en = Self::shared().table_for("en");
        en.get(key).cloned().unwrap_or_else(|| key.to_string())
    }

    pub fn is_left_to_right() -> bool {
        let lang = PreferencesStore::shared().snapshot().language;
        match lang {
            LanguagePreference::Arabic | LanguagePreference::Hebrew => false,
            LanguagePreference::SystemDefault => {
                let code = system_preferred_language_code();
                let ns_code = NSString::from_str(&code);
                NSLocale::characterDirectionForLanguage(&ns_code)
                    != objc2_foundation::NSLocaleLanguageDirection::RightToLeft
            }
            _ => true,
        }
    }

    pub fn layout_direction() -> NSUserInterfaceLayoutDirection {
        if Self::is_left_to_right() {
            NSUserInterfaceLayoutDirection::LeftToRight
        } else {
            NSUserInterfaceLayoutDirection::RightToLeft
        }
    }

    fn table_for(&self, code: &str) -> HashMap<String, String> {
        if let Some(cached) = self.tables.read().expect("l10n lock").get(code) {
            return cached.clone();
        }
        let parsed = load_strings_for_locale(code);
        self.tables
            .write()
            .expect("l10n lock")
            .insert(code.to_string(), parsed.clone());
        parsed
    }
}

fn system_preferred_language_code() -> String {
    let langs = NSLocale::preferredLanguages();
    if langs.count() > 0 {
        let first = langs.objectAtIndex(0).to_string();
        if first.starts_with("pt-BR") || first.starts_with("zh-Hant-HK") {
            return if first.starts_with("pt-BR") {
                "pt-BR".to_string()
            } else {
                "zh-HK".to_string()
            };
        }
        if first.starts_with("zh-Hans") || first.starts_with("zh-CN") {
            return "zh-CN".to_string();
        }
        if first.starts_with("zh-Hant") || first.starts_with("zh-TW") {
            return "zh-TW".to_string();
        }
        if let Some(base) = first.split('-').next() {
            return base.to_string();
        }
    }
    "en".to_string()
}

pub fn resources_dir() -> Option<PathBuf> {
    if let Some(res) = NSBundle::mainBundle().resourcePath() {
        let p = PathBuf::from(res.to_string());
        if p.join("icons").exists() || p.join("l10n").exists() {
            return Some(p);
        }
    }
    // Development fallback when running directly via `cargo run` outside `.app` bundle
    let dev = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("resources");
    if dev.exists() {
        return Some(dev);
    }
    None
}

pub fn load_menubar_icon(pref: MenubarIconPreference) -> Option<Retained<NSImage>> {
    let idx = pref as usize;
    let filename = format!("menubar-{idx}.pdf");
    let dir = resources_dir()?;
    let candidates = [
        dir.join("icons").join("menubar").join(&filename),
        dir.join(&filename),
    ];
    for p in candidates {
        if p.exists()
            && let Some(path_str) = p.to_str()
        {
            let alloc = NSImage::alloc();
            if let Some(img) = NSImage::initWithContentsOfFile(alloc, &NSString::from_str(path_str)) {
                img.setTemplate(pref.is_template());
                return Some(img);
            }
        }
    }
    None
}

pub fn load_app_icon() -> Option<Retained<NSImage>> {
    let dir = resources_dir()?;
    let candidates = [
        dir.join("icons").join("app").join("app.png"),
        dir.join("app.png"),
    ];
    for p in candidates {
        if p.exists()
            && let Some(path_str) = p.to_str()
        {
            let alloc = NSImage::alloc();
            if let Some(img) = NSImage::initWithContentsOfFile(alloc, &NSString::from_str(path_str)) {
                return Some(img);
            }
        }
    }
    None
}

pub fn load_illustration_scene_names() -> Vec<String> {
    let Some(dir) = resources_dir() else {
        return Vec::new();
    };
    let plist_path = dir.join("native-illustrations").join("scenes.plist");
    if !plist_path.exists() {
        return Vec::new();
    }
    let Ok(val) = plist::Value::from_file(&plist_path) else {
        return Vec::new();
    };
    let Some(dict) = val.as_dictionary() else {
        return Vec::new();
    };
    dict.keys().cloned().collect()
}

fn load_strings_for_locale(code: &str) -> HashMap<String, String> {
    let Some(dir) = resources_dir() else {
        return HashMap::new();
    };
    let lproj = format!("{code}.lproj");
    let candidates = [
        dir.join(&lproj).join("Localizable.strings"),
        dir.join("l10n").join(&lproj).join("Localizable.strings"),
        dir.join("l10n").join("Localizable.strings"),
    ];
    for p in candidates {
        if p.exists()
            && let Ok(text) = fs::read_to_string(&p)
        {
            let map = parse_apple_strings(&text);
            if !map.is_empty() {
                return map;
            }
        }
    }
    HashMap::new()
}

pub fn parse_apple_strings(input: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    let n = chars.len();
    while i < n {
        if chars[i] == '/' && i + 1 < n && chars[i + 1] == '*' {
            i += 2;
            while i + 1 < n && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            i += 2;
            continue;
        }
        if chars[i] == '/' && i + 1 < n && chars[i + 1] == '/' {
            while i < n && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if chars[i] == '"' {
            let (k, next_i) = read_quoted(&chars, i);
            i = next_i;
            while i < n && chars[i] != '"' && chars[i] != ';' {
                i += 1;
            }
            if i < n && chars[i] == '"' {
                let (v, after_v) = read_quoted(&chars, i);
                i = after_v;
                map.insert(k, v);
            }
        } else {
            i += 1;
        }
    }
    map
}

fn read_quoted(chars: &[char], start: usize) -> (String, usize) {
    let mut out = String::new();
    let mut i = start + 1;
    let n = chars.len();
    while i < n {
        let c = chars[i];
        if c == '\\' && i + 1 < n {
            let next = chars[i + 1];
            match next {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                other => out.push(other),
            }
            i += 2;
        } else if c == '"' {
            return (out, i + 1);
        } else {
            out.push(c);
            i += 1;
        }
    }
    (out, n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_apple_strings_comments_and_escapes() {
        let src = r#"
/* Comment */
"Show" = "Show";
"About %@" = "About \"%@\"\nLine2";
"#;
        let map = parse_apple_strings(src);
        assert_eq!(map.get("Show").map(String::as_str), Some("Show"));
        assert_eq!(
            map.get("About %@").map(String::as_str),
            Some("About \"%@\"\nLine2")
        );
    }

    #[test]
    fn parses_double_slash_comments_and_escaped_backslash() {
        let src = r#"
// Line comment should be ignored
"Path" = "C:\\Users\\Demo";
"Tab\tSep" = "A\tB";
"#;
        let map = parse_apple_strings(src);
        assert_eq!(map.get("Path").map(String::as_str), Some("C:\\Users\\Demo"));
        assert_eq!(map.get("Tab\tSep").map(String::as_str), Some("A\tB"));
    }

    #[test]
    fn language_codes_match_expected_lproj_directories() {
        assert_eq!(LanguagePreference::SystemDefault.apple_code(), None);
        assert_eq!(LanguagePreference::English.apple_code(), Some("en"));
        assert_eq!(LanguagePreference::PortugueseBrasil.apple_code(), Some("pt-BR"));
        assert_eq!(LanguagePreference::ChineseSimplified.apple_code(), Some("zh-CN"));
    }
}
