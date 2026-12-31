//! Windows Explorer and the user's browser.

use std::{os::windows::process::CommandExt, path::Path, process::Command};

use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};

/// Opens an address in the user's browser.
pub fn open(address: &str) {
    let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (verb, address) = (wide("open"), wide(address));
    let none = std::ptr::null();
    // SAFETY: both strings are NUL-terminated and outlive the call.
    unsafe { ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), address.as_ptr(), none, none, SW_SHOWNORMAL) };
}

/// Shows a file in its folder.
pub fn reveal(path: &Path) {
    // Explorer reads this argument in its own way; normal quoting breaks it.
    let _ = Command::new("explorer").raw_arg(format!("/select,\"{}\"", path.display())).spawn();
}
