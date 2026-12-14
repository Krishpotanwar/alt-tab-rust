//! NSUserDefaults-backed preference persistence + seamless importer for upstream `com.lwouis.alt-tab-macos`.

use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

use alttab_core::preferences::{
    NUM_SHORTCUT_SLOTS, PreferencesState, ShortcutBinding,
};
use alttab_core::types::{carbon_mods, key_codes};
use objc2::rc::Retained;
use objc2::AnyThread;
use objc2_foundation::{
    NSData, NSDictionary, NSNumber, NSPropertyListFormat, NSPropertyListMutabilityOptions,
    NSPropertyListSerialization, NSString, NSUserDefaults,
};

pub const APP_BUNDLE_ID: &str = "io.github.krishpotanwar.alttab-rust";
pub const UPSTREAM_BUNDLE_ID: &str = "com.lwouis.alt-tab-macos";

/// Thread-safe cached preferences store backed by `NSUserDefaults`.
pub struct PreferencesStore {
    state: RwLock<PreferencesState>,
    raw_cache: RwLock<HashMap<String, String>>,
}

impl PreferencesStore {
    pub fn shared() -> &'static Self {
        static INST: OnceLock<PreferencesStore> = OnceLock::new();
        INST.get_or_init(|| {
            let store = Self {
                state: RwLock::new(PreferencesState::default()),
                raw_cache: RwLock::new(HashMap::new()),
            };
            store.reload_from_defaults();
            store
        })
    }

    pub fn snapshot(&self) -> PreferencesState {
        self.state.read().expect("prefs lock").clone()
    }

    pub fn update<F, R>(&self, f: F) -> R
    where
        F: FnOnce(&mut PreferencesState) -> R,
    {
        let mut g = self.state.write().expect("prefs lock");
        f(&mut g)
    }

    pub fn set(&self, key: &str, value: &str, write_to_defaults: bool) {
        {
            let mut raw = self.raw_cache.write().expect("raw prefs lock");
            raw.insert(key.to_string(), value.to_string());
        }
        if write_to_defaults {
            let defaults = NSUserDefaults::standardUserDefaults();
            let ns_val = NSString::from_str(value);
            let ns_key = NSString::from_str(key);
            unsafe { defaults.setObject_forKey(Some(&ns_val), &ns_key) };
        }
        let raw_snap = self.raw_cache.read().expect("raw prefs lock").clone();
        let mut state = PreferencesState::default();
        state.apply_upstream_string_map(&raw_snap);
        self.apply_shortcut_bindings(&raw_snap, &mut state);
        *self.state.write().expect("prefs lock") = state;
    }

    pub fn remove(&self, key: &str) {
        {
            let mut raw = self.raw_cache.write().expect("raw prefs lock");
            raw.remove(key);
        }
        let defaults = NSUserDefaults::standardUserDefaults();
        let ns_key = NSString::from_str(key);
        defaults.removeObjectForKey(&ns_key);
        let raw_snap = self.raw_cache.read().expect("raw prefs lock").clone();
        let mut state = PreferencesState::default();
        state.apply_upstream_string_map(&raw_snap);
        self.apply_shortcut_bindings(&raw_snap, &mut state);
        *self.state.write().expect("prefs lock") = state;
    }

    pub fn get_raw(&self, key: &str) -> Option<String> {
        self.raw_cache.read().expect("raw prefs lock").get(key).cloned()
    }

    pub fn reset_all_to_defaults(&self) {
        let defaults = NSUserDefaults::standardUserDefaults();
        let bundle = NSString::from_str(APP_BUNDLE_ID);
        defaults.removePersistentDomainForName(&bundle);
        defaults.synchronize();
        self.raw_cache.write().expect("raw prefs lock").clear();
        *self.state.write().expect("prefs lock") = PreferencesState::default();
    }

    pub fn reload_from_defaults(&self) {
        let defaults = NSUserDefaults::standardUserDefaults();
        let raw = read_defaults_map(&defaults);
        *self.raw_cache.write().expect("raw prefs lock") = raw.clone();
        let mut state = PreferencesState::default();
        state.apply_upstream_string_map(&raw);
        self.apply_shortcut_bindings(&raw, &mut state);
        *self.state.write().expect("prefs lock") = state;
    }

    pub fn has_upstream_settings() -> bool {
        let upstream = NSUserDefaults::alloc();
        let suite = NSString::from_str(UPSTREAM_BUNDLE_ID);
        let Some(upstream_defaults) = NSUserDefaults::initWithSuiteName(upstream, Some(&suite)) else {
            return false;
        };
        let domain = NSString::from_str(UPSTREAM_BUNDLE_ID);
        upstream_defaults
            .persistentDomainForName(&domain)
            .is_some_and(|dict| dict.count() > 0)
    }

    pub fn import_from_upstream_alt_tab() -> bool {
        let upstream_alloc = NSUserDefaults::alloc();
        let suite = NSString::from_str(UPSTREAM_BUNDLE_ID);
        let Some(upstream) = NSUserDefaults::initWithSuiteName(upstream_alloc, Some(&suite)) else {
            return false;
        };
        let map = read_defaults_map(&upstream);
        if map.is_empty() {
            return false;
        }
        let ours = NSUserDefaults::standardUserDefaults();
        for (k, v) in &map {
            if k.to_lowercase().contains("license")
                || k == "proActivationEmail"
                || k == "SUHasLaunchedBefore"
            {
                continue;
            }
            let ns_k = NSString::from_str(k);
            let ns_v = NSString::from_str(v);
            unsafe { ours.setObject_forKey(Some(&ns_v), &ns_k) };
        }
        ours.synchronize();
        Self::shared().reload_from_defaults();
        true
    }

    fn apply_shortcut_bindings(&self, raw: &HashMap<String, String>, state: &mut PreferencesState) {
        for (idx, slot) in state
            .slots
            .iter_mut()
            .enumerate()
            .take(NUM_SHORTCUT_SLOTS)
        {
            let hold_key = PreferencesState::index_to_name("holdShortcut", idx);
            if let Some(s) = raw.get(&hold_key) {
                slot.hold_shortcut = Some(parse_shortcut_string(s));
            }
            let next_key = PreferencesState::index_to_name("nextWindowShortcut", idx);
            if let Some(s) = raw.get(&next_key) {
                slot.next_window_shortcut = Some(parse_shortcut_string(s));
            }
        }
    }
}

pub fn parse_shortcut_string(raw: &str) -> ShortcutBinding {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return ShortcutBinding::new(None, 0, "");
    }
    if let Some((mods_str, key_str)) = trimmed.split_once(':')
        && let Ok(mods) = mods_str.parse::<u32>()
    {
        let key_code = if key_str == "none" || key_str.is_empty() {
            None
        } else {
            key_str.parse::<u32>().ok()
        };
        return ShortcutBinding::new(key_code, mods, trimmed);
    }
    let mut mods = 0u32;
    let mut rest = trimmed.to_string();
    if rest.contains('⌘') {
        mods |= carbon_mods::CMD_KEY;
        rest = rest.replace('⌘', "");
    }
    if rest.contains('⌥') {
        mods |= carbon_mods::OPTION_KEY;
        rest = rest.replace('⌥', "");
    }
    if rest.contains('⌃') {
        mods |= carbon_mods::CONTROL_KEY;
        rest = rest.replace('⌃', "");
    }
    if rest.contains('⇧') {
        mods |= carbon_mods::SHIFT_KEY;
        rest = rest.replace('⇧', "");
    }
    let key_code = match rest.trim() {
        "" => None,
        "⇥" | "Tab" => Some(key_codes::TAB),
        "Space" | "␣" => Some(key_codes::SPACE),
        "`" => Some(key_codes::GRAVE),
        "⎋" | "Esc" | "Escape" => Some(key_codes::ESCAPE),
        "↩" | "Return" => Some(key_codes::RETURN),
        "←" => Some(key_codes::LEFT_ARROW),
        "→" => Some(key_codes::RIGHT_ARROW),
        "↓" => Some(key_codes::DOWN_ARROW),
        "↑" => Some(key_codes::UP_ARROW),
        ch if ch.eq_ignore_ascii_case("W") => Some(0x0D),
        ch if ch.eq_ignore_ascii_case("Q") => Some(0x0C),
        ch if ch.eq_ignore_ascii_case("H") => Some(0x04),
        ch if ch.eq_ignore_ascii_case("M") => Some(0x2E),
        ch if ch.eq_ignore_ascii_case("F") => Some(0x03),
        ch if ch.eq_ignore_ascii_case("S") => Some(0x01),
        _ => None,
    };
    ShortcutBinding::new(key_code, mods, trimmed)
}

fn read_defaults_map(defaults: &NSUserDefaults) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let dict: Retained<NSDictionary<NSString, objc2::runtime::AnyObject>> =
        defaults.dictionaryRepresentation();
    let keys = dict.allKeys();
    for i in 0..keys.count() {
        let key = keys.objectAtIndex(i);
        let key_str = key.to_string();
        let Some(val) = dict.objectForKey(&key) else {
            continue;
        };
        if let Some(s) = val.downcast_ref::<NSString>() {
            map.insert(key_str, s.to_string());
        } else if let Some(n) = val.downcast_ref::<NSNumber>() {
            map.insert(key_str, n.stringValue().to_string());
        } else if let Some(data) = val.downcast_ref::<NSData>() {
            let bytes = unsafe { data.as_bytes_unchecked() };
            if let Ok(s) = std::str::from_utf8(bytes) {
                map.insert(key_str, s.to_string());
            } else {
                let mut fmt = NSPropertyListFormat::XMLFormat_v1_0;
                if let Ok(plist_obj) = unsafe {
                    NSPropertyListSerialization::propertyListWithData_options_format_error(
                        data,
                        NSPropertyListMutabilityOptions::Immutable,
                        &mut fmt,
                    )
                } && let Some(s) = plist_obj.downcast_ref::<NSString>()
                {
                    map.insert(key_str, s.to_string());
                }
            }
        }
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_readable_and_symbolic_shortcuts() {
        let b1 = parse_shortcut_string("⌥⇥");
        assert_eq!(b1.modifiers, carbon_mods::OPTION_KEY);
        assert_eq!(b1.key_code, Some(key_codes::TAB));

        let b2 = parse_shortcut_string("⌘⇧W");
        assert_eq!(b2.modifiers, carbon_mods::CMD_KEY | carbon_mods::SHIFT_KEY);
        assert_eq!(b2.key_code, Some(0x0D));
    }
}
