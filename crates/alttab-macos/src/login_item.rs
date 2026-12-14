//! LaunchAgent plist lifecycle (`~/Library/LaunchAgents/io.github.krishpotanwar.alttab-rust.plist`).

use std::fs;
use std::path::PathBuf;

use objc2_foundation::NSBundle;

use crate::preferences_store::{APP_BUNDLE_ID, PreferencesStore};

pub struct LoginItem;

impl LoginItem {
    pub fn apply_current_preference() {
        let enabled = PreferencesStore::shared().snapshot().start_at_login;
        if let Err(err) = Self::write_plist_to_disk(enabled) {
            tracing::error!("Failed to reconcile LaunchAgent plist: {err}");
        }
    }

    pub fn launch_agent_path() -> Option<PathBuf> {
        let home = std::env::var_os("HOME")?;
        Some(
            PathBuf::from(home)
                .join("Library")
                .join("LaunchAgents")
                .join(format!("{APP_BUNDLE_ID}.plist")),
        )
    }

    fn write_plist_to_disk(enabled: bool) -> std::io::Result<()> {
        let Some(plist_path) = Self::launch_agent_path() else {
            return Ok(());
        };
        if !enabled {
            if plist_path.exists() {
                fs::remove_file(&plist_path)?;
            }
            return Ok(());
        }
        if let Some(parent) = plist_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let executable_path = NSBundle::mainBundle()
            .executablePath()
            .map(|p| p.to_string())
            .unwrap_or_else(|| "/Applications/AltTab Rust.app/Contents/MacOS/AltTab".to_string());

        let xml = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>{APP_BUNDLE_ID}</string>
	<key>Program</key>
	<string>{executable_path}</string>
	<key>RunAtLoad</key>
	<true/>
	<key>LimitLoadToSessionType</key>
	<string>Aqua</string>
	<key>AssociatedBundleIdentifiers</key>
	<string>{APP_BUNDLE_ID}</string>
	<key>ProcessType</key>
	<string>Interactive</string>
	<key>LegacyTimers</key>
	<true/>
</dict>
</plist>
"#
        );
        let tmp_path = plist_path.with_extension("plist.tmp");
        fs::write(&tmp_path, xml.as_bytes())?;
        fs::rename(&tmp_path, &plist_path)?;
        Ok(())
    }
}
