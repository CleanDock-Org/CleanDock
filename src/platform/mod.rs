//! Everything that touches Win32. Only documented, supported APIs.
pub mod appbar;
pub mod appearance;
pub mod audio;
pub mod autostart;
pub mod battery;
pub mod clickaway;
pub mod icons;
pub mod menu;
pub mod monitors;
pub mod net;
pub mod power;
pub mod radios;
pub mod shell;
pub mod taskbar;
pub mod theme;
pub mod winwatch;

use std::{ffi::OsStr, os::windows::ffi::OsStrExt};

pub fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain(std::iter::once(0)).collect()
}

/// Returns false if another CleanDock instance already owns the mutex.
pub fn single_instance() -> bool {
    use windows::{core::w, Win32::{Foundation::*, System::Threading::CreateMutexW}};
    unsafe {
        match CreateMutexW(None, true, w!("Local\\CleanDock.SingleInstance")) {
            Ok(h) => { let dup = GetLastError() == ERROR_ALREADY_EXISTS; std::mem::forget(h); !dup }
            Err(_) => true,
        }
    }
}
