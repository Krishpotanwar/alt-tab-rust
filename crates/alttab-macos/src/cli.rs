//! CFMessagePort CLI server (`io.github.krishpotanwar.alttab-rust.cli`) & headless CLI client.

use std::ffi::c_void;
use std::sync::{Mutex, OnceLock};

use alttab_core::types::{Point, Size, WindowId};
use objc2_core_foundation::{
    kCFRunLoopCommonModes, kCFRunLoopDefaultMode, CFData, CFMessagePort,
    CFMessagePortContext, CFRetained, CFRunLoop, CFString,
};
use serde::Serialize;

use crate::preferences_store::APP_BUNDLE_ID;
use crate::schedulers::{dispatch_main_sync, BackgroundWork};

pub fn cli_port_name() -> String {
    format!("{APP_BUNDLE_ID}.cli")
}

#[derive(Debug, Clone, Serialize)]
pub struct JsonWindow {
    pub id: Option<WindowId>,
    pub title: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct JsonWindowList {
    pub windows: Vec<JsonWindow>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JsonWindowFull {
    pub id: Option<WindowId>,
    pub title: String,
    pub app_name: Option<String>,
    pub app_bundle_id: Option<String>,
    pub space_indexes: Vec<usize>,
    pub last_focus_order: usize,
    pub creation_order: usize,
    pub is_tabbed: bool,
    pub is_hidden: bool,
    pub is_fullscreen: bool,
    pub is_minimized: bool,
    pub is_on_all_spaces: bool,
    pub position: Option<Point>,
    pub size: Option<Size>,
}

#[derive(Debug, Clone, Serialize)]
pub struct JsonWindowFullList {
    pub windows: Vec<JsonWindowFull>,
}

pub type CliCommandHandler = Box<dyn Fn(&str) -> String + Send + Sync>;

static CLI_HANDLER: OnceLock<CliCommandHandler> = OnceLock::new();
static LOCAL_PORT: Mutex<Option<usize>> = Mutex::new(None);

pub fn start_cli_server(handler: impl Fn(&str) -> String + Send + Sync + 'static) {
    let _ = CLI_HANDLER.set(Box::new(handler));
    let port_name = CFString::from_str(&cli_port_name());
    let mut should_free_info: u8 = 0;
    let mut ctx = CFMessagePortContext {
        version: 0,
        info: std::ptr::null_mut(),
        retain: None,
        release: None,
        copyDescription: None,
    };
    let port = unsafe {
        CFMessagePort::new_local(None, Some(&port_name), Some(cli_callback), &mut ctx, &mut should_free_info)
    };
    let Some(port) = port else {
        tracing::error!("Can't listen on CFMessagePort {}; is another instance running?", cli_port_name());
        return;
    };
    let Some(source) = CFMessagePort::new_run_loop_source(None, Some(&port), 0) else {
        return;
    };
    let rl = BackgroundWork::shared().cli_thread.run_loop();
    unsafe {
        if let Some(modes) = kCFRunLoopCommonModes {
            CFRunLoop::add_source(rl, Some(&source), Some(modes));
        }
    }
    let ptr = CFRetained::into_raw(port).as_ptr() as usize;
    *LOCAL_PORT.lock().expect("cli port lock") = Some(ptr);
}

pub fn stop_cli_server() {
    if let Some(ptr) = LOCAL_PORT.lock().expect("cli port lock").take() {
        let port = unsafe { &*(ptr as *const CFMessagePort) };
        CFMessagePort::invalidate(port);
        unsafe {
            let _ = CFRetained::from_raw(
                std::ptr::NonNull::new_unchecked(ptr as *mut CFMessagePort),
            );
        }
    }
}

unsafe extern "C-unwind" fn cli_callback(
    _local: *mut CFMessagePort,
    _msgid: i32,
    data: *const CFData,
    _info: *mut c_void,
) -> *const CFData {
    if data.is_null() {
        return std::ptr::null();
    }
    let bytes = unsafe { (&*data).to_vec() };
    let Ok(cmd) = String::from_utf8(bytes) else {
        return std::ptr::null();
    };
    let reply_json = if let Some(handler) = CLI_HANDLER.get() {
        dispatch_main_sync(move || handler(&cmd))
    } else {
        serde_json::json!({"error": "CLI handler not initialized"}).to_string()
    };
    let reply_data = CFData::from_bytes(reply_json.as_bytes());
    CFRetained::into_raw(reply_data).as_ptr()
}

pub fn try_run_cli_client() -> Option<i32> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = args.into_iter().find(|a| {
        a == "--list"
            || a == "--detailed-list"
            || a == "--hide"
            || a.starts_with("--focus=")
            || a.starts_with("--focusUsingLastFocusOrder=")
            || a.starts_with("--show=")
            || a == "--help"
            || a == "-h"
            || a == "--version"
    })?;

    if command == "--help" || command == "-h" {
        println!(
            "AltTab Rust CLI:\n  --list\n  --detailed-list\n  --focus=<wid>\n  --focusUsingLastFocusOrder=<n>\n  --show=<shortcut_index>\n  --hide\n  --version"
        );
        return Some(0);
    }
    if command == "--version" {
        println!("AltTab Rust {}", env!("CARGO_PKG_VERSION"));
        return Some(0);
    }

    let port_name = CFString::from_str(&cli_port_name());
    let Some(remote) = CFMessagePort::new_remote(None, Some(&port_name)) else {
        eprintln!("AltTab Rust is not running (no listener on {}).", cli_port_name());
        return Some(1);
    };
    let req_data = CFData::from_bytes(command.as_bytes());
    let mut return_data: *const CFData = std::ptr::null();
    let mode = unsafe { kCFRunLoopDefaultMode };
    let status = unsafe {
        CFMessagePort::send_request(
            &remote,
            0,
            Some(&req_data),
            5.0,
            5.0,
            mode,
            &mut return_data,
        )
    };
    if status != 0 {
        eprintln!("CFMessagePortSendRequest failed with status {status}");
        return Some(1);
    }
    if !return_data.is_null() {
        let ret = unsafe {
            CFRetained::from_raw(std::ptr::NonNull::new_unchecked(return_data as *mut CFData))
        };
        let s = String::from_utf8_lossy(&ret.to_vec()).into_owned();
        if s != "\"noOutput\"" && s != "noOutput" && !s.is_empty() {
            println!("{s}");
        }
    }
    Some(0)
}
