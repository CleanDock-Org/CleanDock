//! Replacement mode via the documented appbar API: set the Windows taskbar to auto-hide, restore afterwards.
//! The original state is persisted so a crash can be recovered on the next launch.
use std::fs;
use windows::{core::w, Win32::{Foundation::*, UI::{Shell::*, WindowsAndMessaging::*}}};

fn flag() -> std::path::PathBuf { crate::settings::dir().join("taskbar_original_state.txt") }

fn abd() -> APPBARDATA {
    APPBARDATA {
        cbSize: std::mem::size_of::<APPBARDATA>() as u32,
        hWnd: unsafe { FindWindowW(w!("Shell_TrayWnd"), None).unwrap_or(HWND(std::ptr::null_mut())) },
        ..Default::default()
    }
}

fn get_state() -> u32 { let mut a = abd(); unsafe { SHAppBarMessage(ABM_GETSTATE, &mut a) as u32 } }
fn set_state(s: u32) { let mut a = abd(); a.lParam = LPARAM(s as isize); unsafe { SHAppBarMessage(ABM_SETSTATE, &mut a); } }

pub fn hide() {
    if flag().exists() { return; } // already hidden by us
    let orig = get_state();
    let _ = fs::create_dir_all(crate::settings::dir());
    let _ = fs::write(flag(), orig.to_string());
    set_state(orig | ABS_AUTOHIDE);
}

pub fn restore() {
    if let Ok(s) = fs::read_to_string(flag()) {
        if let Ok(v) = s.trim().parse::<u32>() { set_state(v); }
        let _ = fs::remove_file(flag());
    }
}

/// Call at startup: undo a previous run that died without restoring.
pub fn recover() { restore(); }
