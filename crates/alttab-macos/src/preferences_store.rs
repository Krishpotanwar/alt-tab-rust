//! NSUserDefaults-backed preference persistence + seamless importer for upstream `com.lwouis.alt-tab-macos`.

use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

use alttab_core::preferences::{
    NUM_SHORTCUT_SLOTS, PreferencesState, ShortcutBinding,
};
use alttab_core::types::{carbon_mods, key_codes};
use objc2::AnyThread;
use objc2_foundation::{
    NSArray, NSData, NSDictionary, NSNumber, NSPropertyListFormat,
    NSPropertyListMutabilityOptions, NSPropertyListSerialization, NSString, NSUserDefaults,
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
        let Some(domain) = upstream.persistentDomainForName(&suite) else {
            return false;
        };
        let map = read_dictionary_to_map(&domain);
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
        let parse_opt = |s: &str| {
            let parsed = parse_shortcut_string(s);
            if parsed.is_empty() {
                None
            } else {
                Some(parsed)
            }
        };
        for (idx, slot) in state
            .slots
            .iter_mut()
            .enumerate()
            .take(NUM_SHORTCUT_SLOTS)
        {
            let hold_key = PreferencesState::index_to_name("holdShortcut", idx);
            if let Some(s) = raw.get(&hold_key) {
                slot.hold_shortcut = parse_opt(s);
            }
            let next_key = PreferencesState::index_to_name("nextWindowShortcut", idx);
            if let Some(s) = raw.get(&next_key) {
                slot.next_window_shortcut = parse_opt(s);
            }
        }
        if let Some(s) = raw.get("focusWindowShortcut") {
            state.focus_window_shortcut = parse_opt(s);
        }
        if let Some(s) = raw.get("previousWindowShortcut") {
            state.previous_window_shortcut = parse_opt(s);
        }
        if let Some(s) = raw.get("cancelShortcut") {
            state.cancel_shortcut = parse_opt(s);
        }
        if let Some(s) = raw.get("closeWindowShortcut") {
            state.close_window_shortcut = parse_opt(s);
        }
        if let Some(s) = raw.get("minDeminWindowShortcut") {
            state.min_demin_window_shortcut = parse_opt(s);
        }
        if let Some(s) = raw.get("toggleFullscreenWindowShortcut") {
            state.toggle_fullscreen_window_shortcut = parse_opt(s);
        }
        if let Some(s) = raw.get("quitAppShortcut") {
            state.quit_app_shortcut = parse_opt(s);
        }
        if let Some(s) = raw.get("hideShowAppShortcut") {
            state.hide_show_app_shortcut = parse_opt(s);
        }
        if let Some(s) = raw.get("searchShortcut") {
            state.search_shortcut = parse_opt(s);
        }
    }
}

pub fn cocoa_mods_to_carbon(cocoa_flags: u64) -> u32 {
    let mut carbon = 0u32;
    if (cocoa_flags & (1 << 17)) != 0 {
        carbon |= carbon_mods::SHIFT_KEY;
    }
    if (cocoa_flags & (1 << 18)) != 0 {
        carbon |= carbon_mods::CONTROL_KEY;
    }
    if (cocoa_flags & (1 << 19)) != 0 {
        carbon |= carbon_mods::OPTION_KEY;
    }
    if (cocoa_flags & (1 << 20)) != 0 {
        carbon |= carbon_mods::CMD_KEY;
    }
    carbon
}

pub fn format_shortcut_readable(key_code: Option<u32>, modifiers: u32) -> String {
    let mut s = String::new();
    if (modifiers & carbon_mods::CONTROL_KEY) != 0 {
        s.push('⌃');
    }
    if (modifiers & carbon_mods::OPTION_KEY) != 0 {
        s.push('⌥');
    }
    if (modifiers & carbon_mods::SHIFT_KEY) != 0 {
        s.push('⇧');
    }
    if (modifiers & carbon_mods::CMD_KEY) != 0 {
        s.push('⌘');
    }
    if let Some(code) = key_code {
        s.push_str(key_code_to_label(code));
    }
    s
}

fn key_code_to_label(code: u32) -> &'static str {
    match code {
        0x00 => "A",
        0x01 => "S",
        0x02 => "D",
        0x03 => "F",
        0x04 => "H",
        0x05 => "G",
        0x06 => "Z",
        0x07 => "X",
        0x08 => "C",
        0x09 => "V",
        0x0B => "B",
        0x0C => "Q",
        0x0D => "W",
        0x0E => "E",
        0x0F => "R",
        0x10 => "Y",
        0x11 => "T",
        0x12 => "1",
        0x13 => "2",
        0x14 => "3",
        0x15 => "4",
        0x16 => "6",
        0x17 => "5",
        0x18 => "=",
        0x19 => "9",
        0x1A => "7",
        0x1B => "-",
        0x1C => "8",
        0x1D => "0",
        0x1E => "]",
        0x1F => "O",
        0x20 => "U",
        0x21 => "[",
        0x22 => "I",
        0x23 => "P",
        0x24 | 0x4C => "↩",
        0x25 => "L",
        0x26 => "J",
        0x27 => "'",
        0x28 => "K",
        0x29 => ";",
        0x2A => "\\",
        0x2B => ",",
        0x2C => "/",
        0x2D => "N",
        0x2E => "M",
        0x2F => ".",
        0x30 => "⇥",
        0x31 => "␣",
        0x32 => "`",
        0x33 => "⌫",
        0x35 => "⎋",
        0x60 => "F5",
        0x61 => "F6",
        0x62 => "F7",
        0x63 => "F3",
        0x64 => "F8",
        0x65 => "F9",
        0x67 => "F11",
        0x6D => "F10",
        0x6F => "F12",
        0x73 => "↖",
        0x74 => "⇞",
        0x75 => "⌦",
        0x76 => "F4",
        0x77 => "↘",
        0x78 => "F2",
        0x79 => "⇟",
        0x7A => "F1",
        0x7B => "←",
        0x7C => "→",
        0x7D => "↓",
        0x7E => "↑",
        _ => "?",
    }
}

fn label_to_key_code(token: &str) -> Option<u32> {
    let t = token.trim();
    if t.is_empty() {
        return None;
    }
    match t {
        "⇥" => return Some(key_codes::TAB),
        "␣" => return Some(key_codes::SPACE),
        "⎋" => return Some(key_codes::ESCAPE),
        "↩" | "⏎" | "⌅" => return Some(key_codes::RETURN),
        "←" => return Some(key_codes::LEFT_ARROW),
        "→" => return Some(key_codes::RIGHT_ARROW),
        "↓" => return Some(key_codes::DOWN_ARROW),
        "↑" => return Some(key_codes::UP_ARROW),
        "⌫" => return Some(0x33),
        "⌦" => return Some(0x75),
        "↖" => return Some(0x73),
        "↘" => return Some(0x77),
        "⇞" => return Some(0x74),
        "⇟" => return Some(0x79),
        _ => {}
    }
    match t.to_ascii_uppercase().as_str() {
        "A" => Some(0x00),
        "S" => Some(0x01),
        "D" => Some(0x02),
        "F" => Some(0x03),
        "H" => Some(0x04),
        "G" => Some(0x05),
        "Z" => Some(0x06),
        "X" => Some(0x07),
        "C" => Some(0x08),
        "V" => Some(0x09),
        "B" => Some(0x0B),
        "Q" => Some(0x0C),
        "W" => Some(0x0D),
        "E" => Some(0x0E),
        "R" => Some(0x0F),
        "Y" => Some(0x10),
        "T" => Some(0x11),
        "1" => Some(0x12),
        "2" => Some(0x13),
        "3" => Some(0x14),
        "4" => Some(0x15),
        "6" => Some(0x16),
        "5" => Some(0x17),
        "=" | "EQUAL" | "EQUALS" => Some(0x18),
        "9" => Some(0x19),
        "7" => Some(0x1A),
        "-" | "MINUS" => Some(0x1B),
        "8" => Some(0x1C),
        "0" => Some(0x1D),
        "]" => Some(0x1E),
        "O" => Some(0x1F),
        "U" => Some(0x20),
        "[" => Some(0x21),
        "I" => Some(0x22),
        "P" => Some(0x23),
        "RETURN" | "ENTER" => Some(key_codes::RETURN),
        "L" => Some(0x25),
        "J" => Some(0x26),
        "'" => Some(0x27),
        "K" => Some(0x28),
        ";" => Some(0x29),
        "\\" => Some(0x2A),
        "," => Some(0x2B),
        "/" => Some(0x2C),
        "N" => Some(0x2D),
        "M" => Some(0x2E),
        "." => Some(0x2F),
        "TAB" => Some(key_codes::TAB),
        "SPACE" => Some(key_codes::SPACE),
        "`" | "GRAVE" | "~" => Some(key_codes::GRAVE),
        "DELETE" | "BACKSPACE" => Some(0x33),
        "ESC" | "ESCAPE" => Some(key_codes::ESCAPE),
        "FORWARDDELETE" | "DEL" => Some(0x75),
        "HOME" => Some(0x73),
        "PAGEUP" => Some(0x74),
        "END" => Some(0x77),
        "PAGEDOWN" => Some(0x79),
        "LEFT" => Some(key_codes::LEFT_ARROW),
        "RIGHT" => Some(key_codes::RIGHT_ARROW),
        "DOWN" => Some(key_codes::DOWN_ARROW),
        "UP" => Some(key_codes::UP_ARROW),
        "F1" => Some(0x7A),
        "F2" => Some(0x78),
        "F3" => Some(0x63),
        "F4" => Some(0x76),
        "F5" => Some(0x60),
        "F6" => Some(0x61),
        "F7" => Some(0x62),
        "F8" => Some(0x64),
        "F9" => Some(0x65),
        "F10" => Some(0x6D),
        "F11" => Some(0x67),
        "F12" => Some(0x6F),
        "F13" => Some(0x69),
        "F14" => Some(0x6B),
        "F15" => Some(0x71),
        "F16" => Some(0x6A),
        "F17" => Some(0x40),
        "F18" => Some(0x4F),
        "F19" => Some(0x50),
        "F20" => Some(0x5A),
        _ => None,
    }
}

pub fn parse_shortcut_string(raw: &str) -> ShortcutBinding {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return ShortcutBinding::new(None, 0, "");
    }
    let (main_part, custom_label) = trimmed
        .split_once('|')
        .map(|(m, l)| (m.trim(), Some(l.trim())))
        .unwrap_or((trimmed, None));
    if let Some((mods_str, key_str)) = main_part.split_once(':')
        && let Ok(mods) = mods_str.trim().parse::<u32>()
    {
        let key_code = if key_str.trim() == "none" || key_str.trim().is_empty() {
            None
        } else {
            key_str.trim().parse::<u32>().ok()
        };
        let clean_mods = carbon_mods::clean(mods);
        let readable = custom_label
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format_shortcut_readable(key_code, clean_mods));
        return ShortcutBinding::new(key_code, clean_mods, readable);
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

    let mut key_code = None;
    let mut used_named_tokens = false;
    if rest.contains('+') {
        used_named_tokens = true;
        let mut remaining_tokens = Vec::new();
        for tok in rest.split('+').map(str::trim).filter(|t| !t.is_empty()) {
            match tok.to_ascii_lowercase().as_str() {
                "cmd" | "command" => mods |= carbon_mods::CMD_KEY,
                "opt" | "option" | "alt" => mods |= carbon_mods::OPTION_KEY,
                "ctrl" | "control" => mods |= carbon_mods::CONTROL_KEY,
                "shift" => mods |= carbon_mods::SHIFT_KEY,
                _ => remaining_tokens.push(tok),
            }
        }
        if remaining_tokens.len() == 1 {
            key_code = label_to_key_code(remaining_tokens[0]);
        }
    } else if !rest.trim().is_empty() {
        let lower = rest.trim().to_ascii_lowercase();
        match lower.as_str() {
            "cmd" | "command" => {
                mods |= carbon_mods::CMD_KEY;
                used_named_tokens = true;
            }
            "opt" | "option" | "alt" => {
                mods |= carbon_mods::OPTION_KEY;
                used_named_tokens = true;
            }
            "ctrl" | "control" => {
                mods |= carbon_mods::CONTROL_KEY;
                used_named_tokens = true;
            }
            "shift" => {
                mods |= carbon_mods::SHIFT_KEY;
                used_named_tokens = true;
            }
            _ => {
                key_code = label_to_key_code(&rest);
            }
        }
    }

    let clean_mods = carbon_mods::clean(mods);
    let readable = if used_named_tokens {
        format_shortcut_readable(key_code, clean_mods)
    } else {
        trimmed.to_string()
    };
    ShortcutBinding::new(key_code, clean_mods, readable)
}

fn decode_archived_shortcut_plist(data: &NSData, fallback_label: Option<&str>) -> Option<String> {
    let mut fmt = NSPropertyListFormat::XMLFormat_v1_0;
    let plist_obj = unsafe {
        NSPropertyListSerialization::propertyListWithData_options_format_error(
            data,
            NSPropertyListMutabilityOptions::Immutable,
            &mut fmt,
        )
    }
    .ok()?;
    if let Some(s) = plist_obj.downcast_ref::<NSString>() {
        return Some(s.to_string());
    }
    let dict = plist_obj.downcast_ref::<NSDictionary>()?;
    let dict_any: &NSDictionary<NSString, objc2::runtime::AnyObject> = unsafe {
        &*((dict as *const NSDictionary)
            as *const NSDictionary<NSString, objc2::runtime::AnyObject>)
    };
    if let Some(encoded) = extract_shortcut_from_archive_dict(dict_any, fallback_label) {
        return Some(encoded);
    }
    let objects_key = NSString::from_str("$objects");
    if let Some(objects_any) = dict_any.objectForKey(&objects_key)
        && let Some(objects) = objects_any.downcast_ref::<NSArray>()
    {
        for i in 0..objects.count() {
            let item = objects.objectAtIndex(i);
            if let Some(sub) = item.downcast_ref::<NSDictionary>() {
                let sub_any: &NSDictionary<NSString, objc2::runtime::AnyObject> = unsafe {
                    &*((sub as *const NSDictionary)
                        as *const NSDictionary<NSString, objc2::runtime::AnyObject>)
                };
                if let Some(encoded) = extract_shortcut_from_archive_dict(sub_any, fallback_label)
                {
                    return Some(encoded);
                }
            }
        }
    }
    None
}

fn extract_shortcut_from_archive_dict(
    dict: &NSDictionary<NSString, objc2::runtime::AnyObject>,
    fallback_label: Option<&str>,
) -> Option<String> {
    let key_code_num = dict
        .objectForKey(&NSString::from_str("SRkeyCode"))
        .or_else(|| dict.objectForKey(&NSString::from_str("keyCode")))
        .and_then(|o| o.downcast_ref::<NSNumber>().map(|n| n.longLongValue()));
    let mod_flags_num = dict
        .objectForKey(&NSString::from_str("SRmodifierFlags"))
        .or_else(|| dict.objectForKey(&NSString::from_str("modifierFlags")))
        .and_then(|o| o.downcast_ref::<NSNumber>().map(|n| n.unsignedLongLongValue()));

    if key_code_num.is_none() && mod_flags_num.is_none() {
        return None;
    }

    let raw_key = key_code_num.unwrap_or(-1);
    let key_code = if !(0..0x100).contains(&raw_key) {
        None
    } else {
        Some(raw_key as u32)
    };
    let carbon = cocoa_mods_to_carbon(mod_flags_num.unwrap_or(0));
    if key_code.is_none() && carbon == 0 {
        return Some(String::new());
    }
    let key_str = key_code.map_or_else(|| "none".to_string(), |k| k.to_string());
    if let Some(label) = fallback_label.filter(|s| !s.is_empty()) {
        Some(format!("{carbon}:{key_str}|{label}"))
    } else {
        Some(format!("{carbon}:{key_str}"))
    }
}

fn read_defaults_map(defaults: &NSUserDefaults) -> HashMap<String, String> {
    let dict = defaults.dictionaryRepresentation();
    read_dictionary_to_map(&dict)
}

fn read_dictionary_to_map(
    dict: &NSDictionary<NSString, objc2::runtime::AnyObject>,
) -> HashMap<String, String> {
    let mut map = HashMap::new();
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
            if !bytes.starts_with(b"bplist")
                && let Ok(s) = std::str::from_utf8(bytes)
            {
                map.insert(key_str, s.to_string());
            } else if let Some(decoded) = decode_archived_shortcut_plist(data, None) {
                map.insert(key_str, decoded);
            }
        } else if let Some(sub) = val.downcast_ref::<NSDictionary>() {
            let sub_any: &NSDictionary<NSString, objc2::runtime::AnyObject> = unsafe {
                &*((sub as *const NSDictionary)
                    as *const NSDictionary<NSString, objc2::runtime::AnyObject>)
            };
            let label = sub_any
                .objectForKey(&NSString::from_str("string"))
                .and_then(|o| o.downcast_ref::<NSString>().map(|s| s.to_string()));
            if let Some(data_obj) = sub_any.objectForKey(&NSString::from_str("secureData"))
                && let Some(data) = data_obj.downcast_ref::<NSData>()
                && let Some(decoded) = decode_archived_shortcut_plist(data, label.as_deref())
            {
                map.insert(key_str, decoded);
            } else if let Some(s) = label {
                map.insert(key_str, s);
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

        let b3 = parse_shortcut_string("Cmd+Shift+F5");
        assert_eq!(b3.modifiers, carbon_mods::CMD_KEY | carbon_mods::SHIFT_KEY);
        assert_eq!(b3.key_code, Some(0x60));
        assert_eq!(b3.readable, "⇧⌘F5");

        let b4 = parse_shortcut_string("2048:48|⌥⇥");
        assert_eq!(b4.modifiers, carbon_mods::OPTION_KEY);
        assert_eq!(b4.key_code, Some(key_codes::TAB));
        assert_eq!(b4.readable, "⌥⇥");

        let b5 = parse_shortcut_string("opt+tab");
        assert_eq!(b5.modifiers, carbon_mods::OPTION_KEY);
        assert_eq!(b5.key_code, Some(key_codes::TAB));
        assert_eq!(b5.readable, "⌥⇥");
    }

    #[test]
    fn converts_cocoa_modifier_flags_to_carbon() {
        let cocoa = (1u64 << 17) | (1u64 << 19); // Shift + Option
        assert_eq!(
            cocoa_mods_to_carbon(cocoa),
            carbon_mods::SHIFT_KEY | carbon_mods::OPTION_KEY
        );
    }
}
