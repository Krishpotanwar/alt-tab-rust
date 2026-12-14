//! Lightweight pure-Rust GitHub Releases update checker (replaces proprietary Sparkle binary).

use std::sync::{Mutex, OnceLock};

use alttab_core::preferences::UpdatePolicyPreference;
use block2::RcBlock;
use objc2::runtime::AnyObject;
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSData, NSError, NSString, NSURL, NSURLResponse, NSURLSession};
use serde::Deserialize;

use crate::preferences_store::PreferencesStore;
use crate::schedulers::{dispatch_main_async, BackgroundWork};

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const RELEASES_API_URL: &str =
    "https://api.github.com/repos/Krishpotanwar/alt-tab-rust/releases/latest";
pub const RELEASES_HTML_URL: &str =
    "https://github.com/Krishpotanwar/alt-tab-rust/releases";

#[derive(Debug, Clone, Deserialize)]
pub struct ReleaseInfo {
    pub tag_name: String,
    pub html_url: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateCheckResult {
    UpToDate { current: String },
    UpdateAvailable { latest: String, url: String },
    Failed(String),
}

pub struct AppUpdater {
    last_result: Mutex<Option<UpdateCheckResult>>,
}

impl AppUpdater {
    pub fn shared() -> &'static Self {
        static INST: OnceLock<AppUpdater> = OnceLock::new();
        INST.get_or_init(|| Self {
            last_result: Mutex::new(None),
        })
    }

    pub fn start_background_schedule() {
        let policy = PreferencesStore::shared().snapshot().update_policy;
        if policy == UpdatePolicyPreference::Manual {
            return;
        }
        BackgroundWork::shared().updater.spawn(|| {
            std::thread::sleep(std::time::Duration::from_secs(10));
            Self::check_now(|_res| {});
        });
    }

    pub fn last_result(&self) -> Option<UpdateCheckResult> {
        self.last_result.lock().expect("updater lock").clone()
    }

    pub fn check_now<F>(on_complete: F)
    where
        F: FnOnce(UpdateCheckResult) + Send + 'static,
    {
        let Some(url) = NSURL::URLWithString(&NSString::from_str(RELEASES_API_URL)) else {
            on_complete(UpdateCheckResult::Failed("Invalid URL".into()));
            return;
        };
        let session = NSURLSession::sharedSession();
        let cb_slot = std::sync::Arc::new(Mutex::new(Some(Box::new(on_complete) as Box<dyn FnOnce(UpdateCheckResult) + Send>)));
        let block = RcBlock::new(
            move |data: *mut NSData, _resp: *mut NSURLResponse, err: *mut NSError| {
                let result = if !err.is_null() {
                    let e = unsafe { &*err };
                    UpdateCheckResult::Failed(e.localizedDescription().to_string())
                } else if data.is_null() {
                    UpdateCheckResult::Failed("Empty HTTP response".into())
                } else {
                    let bytes = unsafe { (&*data).as_bytes_unchecked() };
                    match serde_json::from_slice::<ReleaseInfo>(bytes) {
                        Ok(info) => {
                            let latest = info.tag_name.trim_start_matches('v').to_string();
                            if is_newer_version(CURRENT_VERSION, &latest) {
                                UpdateCheckResult::UpdateAvailable {
                                    latest,
                                    url: info.html_url,
                                }
                            } else {
                                UpdateCheckResult::UpToDate {
                                    current: CURRENT_VERSION.to_string(),
                                }
                            }
                        }
                        Err(e) => UpdateCheckResult::Failed(e.to_string()),
                    }
                };
                *Self::shared().last_result.lock().expect("updater lock") = Some(result.clone());
                if let Some(cb) = cb_slot.lock().expect("cb lock").take() {
                    dispatch_main_async(move || cb(result));
                }
            },
        );
        unsafe {
            let task: *mut AnyObject =
                objc2::msg_send![&*session, dataTaskWithURL: &*url, completionHandler: &*block];
            if !task.is_null() {
                let _: () = objc2::msg_send![task, resume];
            }
        }
        std::mem::forget(block);
    }

    pub fn open_releases_page(url_override: Option<&str>) {
        let target = url_override.unwrap_or(RELEASES_HTML_URL);
        if let Some(url) = NSURL::URLWithString(&NSString::from_str(target)) {
            NSWorkspace::sharedWorkspace().openURL(&url);
        }
    }
}

pub fn is_newer_version(current: &str, candidate: &str) -> bool {
    let parse = |s: &str| -> Vec<u64> {
        s.trim_start_matches('v')
            .split('.')
            .filter_map(|p| p.split('-').next()?.parse::<u64>().ok())
            .collect()
    };
    let a = parse(current);
    let b = parse(candidate);
    let len = a.len().max(b.len());
    for i in 0..len {
        let va = a.get(i).copied().unwrap_or(0);
        let vb = b.get(i).copied().unwrap_or(0);
        if vb > va {
            return true;
        }
        if vb < va {
            return false;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparison_handles_v_prefix_and_prerelease() {
        assert!(is_newer_version("0.1.0", "v0.1.1"));
        assert!(is_newer_version("0.1.0", "7.45.0"));
        assert!(!is_newer_version("1.2.0", "v1.2.0"));
        assert!(!is_newer_version("1.2.1", "v1.2.0"));
    }
}
