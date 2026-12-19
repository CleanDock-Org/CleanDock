// ============================================================
// CleanDock - Windows Platform Layer
//
// Central module for documented, supported Win32 functionality.
// Provides shared Windows utilities and process-level initialization.
// ============================================================

#![cfg(target_os = "windows")]

pub mod appbar;
pub mod appearance;
pub mod audio;
pub mod autostart;
pub mod battery;
pub mod bluetooth;
pub mod brightness;
pub mod clickaway;
pub mod file_search;
pub mod icons;
pub mod launcher;
pub mod maintenance;
pub mod media;
pub mod menu;
pub mod monitors;
pub mod native_quick;
pub mod net;
pub mod notifications;
pub mod power;
pub mod preview;
pub mod radios;
pub mod shell;
pub mod taskbar;
pub mod taskbar_visibility;
pub mod theme;
pub mod widgets;
pub mod wifi;
pub mod win_key;
pub mod winwatch;

use std::{
    ffi::OsStr,
    os::windows::ffi::OsStrExt,
    sync::atomic::{AtomicIsize, Ordering},
};

use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS},
        System::Threading::CreateMutexW,
    },
};

// ============================================================
// GLOBAL PLATFORM STATE
// ============================================================

/// Native Windows mutex handle.
///
/// Zero means the mutex has not been initialized.
/// The handle remains open for the lifetime of the process.
static LOW_RESOURCE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static PANEL_ACTIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_resource_mode(low: bool, panel_active: bool) {
    LOW_RESOURCE.store(low, Ordering::Relaxed);
    PANEL_ACTIVE.store(panel_active, Ordering::Relaxed);
}

/// Never use this for taskbar safety or input/reveal polling.
pub(super) fn resource_poll(
    active_secs: u64,
    idle_secs: u64,
    low_secs: u64,
) -> std::time::Duration {
    let secs = if PANEL_ACTIVE.load(Ordering::Relaxed) {
        active_secs
    } else if LOW_RESOURCE.load(Ordering::Relaxed) {
        low_secs
    } else {
        idle_secs
    };
    std::time::Duration::from_secs(secs)
}

static INSTANCE_MUTEX: AtomicIsize = AtomicIsize::new(0);

// ============================================================
// UTF-16 STRING UTILITIES
// ============================================================

/// Converts an OS string into a null-terminated UTF-16 buffer.
pub fn wide(value: impl AsRef<OsStr>) -> Vec<u16> {
    value
        .as_ref()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

// ============================================================
// SINGLE INSTANCE PROTECTION
// ============================================================

/// Prevents multiple CleanDock instances from running simultaneously.
///
/// Returns:
/// - true: this process may continue starting.
/// - false: another CleanDock instance already exists.
///
/// The mutex handle is retained until process termination.
pub fn single_instance() -> bool {
    // Avoid creating the mutex more than once in this process.
    if INSTANCE_MUTEX.load(Ordering::Acquire) != 0 {
        return true;
    }

    let mutex_name = wide("Local\\CleanDock.SingleInstance");

    unsafe {
        let handle = match CreateMutexW(None, true, PCWSTR(mutex_name.as_ptr())) {
            Ok(handle) => handle,
            Err(_) => {
                tracing::error!("Could not create single-instance lock");
                return false;
            }
        };

        // Windows reports whether the named mutex already existed.
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(handle);
            return false;
        }

        // Store the native handle as an integer.
        let raw_handle = handle.0 as isize;

        match INSTANCE_MUTEX.compare_exchange(0, raw_handle, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => {
                // Keep the handle open for the lifetime of CleanDock.
                true
            }

            Err(_) => {
                // Another thread initialized the mutex first.
                let _ = CloseHandle(handle);
                true
            }
        }
    }
}
pub mod dock_extras;
