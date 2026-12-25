//! Reversible replacement using the Windows AppBar API and optional window visibility guard.
//! Never kill Explorer or rewrite its private Taskband/registry data.
use crate::protected_storage as storage;
use anyhow::{ensure, Context, Result};
use std::{
    fs,
    os::windows::process::CommandExt,
    process::Child,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};
use windows::{
    core::w,
    Win32::{
        Foundation::*,
        System::Threading::*,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
};

static WATCHER: Mutex<Option<Child>> = Mutex::new(None);
static RESTORE_LOCK: Mutex<()> = Mutex::new(());
static HIDE_BUDGET: OnceLock<Mutex<crate::write_budget::Window>> = OnceLock::new();

fn flag() -> std::path::PathBuf {
    crate::settings::dir().join("taskbar_original_state.txt")
}

pub fn shell_handle() -> Option<isize> {
    unsafe {
        FindWindowW(w!("Shell_TrayWnd"), None)
            .ok()
            .filter(|h| !h.0.is_null())
            .map(|h| h.0 as isize)
    }
}

fn abd() -> Result<APPBARDATA> {
    let h =
        shell_handle().context("Windows taskbar is not available (Explorer may be restarting)")?;
    Ok(APPBARDATA {
        cbSize: std::mem::size_of::<APPBARDATA>() as u32,
        hWnd: HWND(h as *mut _),
        ..Default::default()
    })
}

fn get_state() -> Result<u32> {
    let mut a = abd()?;
    Ok(unsafe { SHAppBarMessage(ABM_GETSTATE, &mut a) as u32 })
}

fn set_state(s: u32) -> Result<()> {
    let mut a = abd()?;
    ensure!(
        super::taskbar_visibility::verified_shell_taskbar(a.hWnd)?,
        "Native Windows taskbar identity could not be confirmed"
    );
    a.lParam = LPARAM(s as isize);
    unsafe {
        SHAppBarMessage(ABM_SETSTATE, &mut a);
    }
    Ok(())
}

pub fn is_auto_hidden() -> Option<bool> {
    get_state().ok().map(|s| s & ABS_AUTOHIDE != 0)
}

fn wait_for_autohide(expected: bool) -> bool {
    for _ in 0..15 {
        if is_auto_hidden() == Some(expected) {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
    false
}

fn start_watcher() -> Result<()> {
    let mut watcher = WATCHER.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(child) = watcher.as_mut() {
        if child.try_wait()?.is_none() {
            return Ok(());
        }
    }
    *watcher = Some(
        std::process::Command::new(std::env::current_exe()?)
            .arg("--watch-taskbar")
            .arg(std::process::id().to_string())
            .creation_flags(0x08000000)
            .spawn()?,
    );
    Ok(())
}

/// Restore after a forced process exit, unless a newer dock instance took over.
/// The journal also protects against a machine shutdown before the watcher can run.
pub fn watch_parent(pid: u32) {
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            WaitForSingleObject(h, INFINITE);
            let _ = CloseHandle(h);
        }
    }
    for _ in 0..5 {
        if crate::platform::single_instance() {
            if let Err(error) = restore_with_retry(30) {
                tracing::warn!("Taskbar watchdog could not restore preferences; recovery journal retained: {error}");
            }
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    // A newer dock owns the desktop: it is responsible for the journal.
}

pub fn hide() -> Result<()> {
    if fs::symlink_metadata(flag()).is_ok() {
        recover()?;
    }
    let taskbar = abd()?.hWnd;
    ensure!(
        super::taskbar_visibility::verified_shell_taskbar(taskbar)?,
        "Waiting for Windows taskbar initialization"
    );
    let orig = get_state()?;
    ensure!(
        orig & !(ABS_AUTOHIDE | ABS_ALWAYSONTOP) == 0,
        "Unexpected Windows taskbar state; replacement was not enabled"
    );
    // Limit repeated attempts to open a NEW journal. Never perform a new
    // hide without its durable original state; actual recovery is exempt.
    let budget = HIDE_BUDGET
        .get_or_init(|| Mutex::new(crate::write_budget::Window::new(6, Duration::from_secs(60))));
    ensure!(
        budget
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take(Instant::now()),
        "New taskbar replacement attempts are paused by write-rate protection"
    );
    // Persist the exact original state before changing any Windows preference.
    storage::write_new(&flag(), orig.to_string().as_bytes())
        .context("write protected recovery journal")?;
    if let Err(e) = start_watcher()
        .and_then(|_| set_state(orig | ABS_AUTOHIDE))
        .and_then(|_| {
            ensure!(
                wait_for_autohide(true),
                "Windows did not enable taskbar auto-hide"
            );
            Ok(())
        })
    {
        if let Err(rollback) = restore_with_retry(3) {
            tracing::warn!("Taskbar rollback incomplete; recovery journal retained: {rollback}");
        }
        return Err(e);
    }
    Ok(())
}

/// A user explicitly turned auto-hide off in Windows Taskbar Settings.
/// Respect that choice instead of continually hiding the shell again.
pub fn relinquish() -> Result<()> {
    super::taskbar_visibility::suspend();
    ensure!(
        is_auto_hidden() == Some(false),
        "Taskbar is still auto-hidden"
    );
    super::taskbar_visibility::restore()?;
    match storage::remove_file(&flag()) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

pub fn restore() -> Result<()> {
    let _serial = RESTORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // Stop and drain the guard first. Restore the native AppBar state before
    // showing explicitly-hidden windows, so Explorer doesn't immediately undo
    // a show request while transitioning out of native auto-hide.
    super::taskbar_visibility::suspend();
    let native_result = restore_original_state();
    let window_result = super::taskbar_visibility::restore();
    native_result?;
    window_result?;
    match storage::remove_file(&flag()) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

fn restore_original_state() -> Result<()> {
    let raw = match storage::read_text(&flag(), 64) {
        Ok(v) => v,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    let original: u32 = raw
        .trim()
        .parse()
        .context("Invalid taskbar recovery journal")?;
    ensure!(
        original & !(ABS_AUTOHIDE | ABS_ALWAYSONTOP) == 0,
        "Invalid taskbar state in recovery journal"
    );
    let current = get_state()?;
    // Do not overwrite a choice made outside DesktopUI.
    if current & ABS_AUTOHIDE != 0 && original & ABS_AUTOHIDE == 0 {
        set_state(current & !ABS_AUTOHIDE)?;
        ensure!(
            wait_for_autohide(false),
            "Windows taskbar restoration has not completed"
        );
    }
    Ok(())
}

pub fn set_edge_suppression(enabled: bool) -> Result<()> {
    if enabled {
        let armed = (|| {
            let state: u32 = storage::read_text(&flag(), 64)?.trim().parse()?;
            ensure!(
                state & !(ABS_AUTOHIDE | ABS_ALWAYSONTOP) == 0,
                "Invalid taskbar recovery state"
            );
            start_watcher()
        })();
        if let Err(e) = armed {
            // Never keep explicitly hidden windows if recovery is unavailable.
            super::taskbar_visibility::restore()?;
            return Err(e);
        }
    }
    super::taskbar_visibility::set_enabled(enabled)
}

/// Re-arm an existing replacement after Explorer recreates its taskbar.
/// Preserve the pre-replacement preference journal rather than capturing the
/// new shell's transient default as the user's original setting.
pub fn resume_replacement() -> Result<()> {
    ensure!(
        super::taskbar_visibility::verified_shell_taskbar(abd()?.hWnd)?,
        "Waiting for Windows taskbar initialization"
    );
    if fs::symlink_metadata(flag()).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) {
        return hide();
    }
    super::taskbar_visibility::restore()?;
    let original: u32 = storage::read_text(&flag(), 64)?
        .trim()
        .parse()
        .context("Invalid taskbar recovery journal")?;
    ensure!(
        original & !(ABS_AUTOHIDE | ABS_ALWAYSONTOP) == 0,
        "Invalid taskbar state in recovery journal"
    );
    start_watcher()?;
    let current = get_state()?;
    if current & ABS_AUTOHIDE == 0 {
        set_state(current | ABS_AUTOHIDE)?;
    }
    ensure!(
        wait_for_autohide(true),
        "Windows did not enable taskbar auto-hide after Explorer restart"
    );
    Ok(())
}

pub fn recovery_pending() -> bool {
    flag().try_exists().unwrap_or(true)
        || crate::settings::dir()
            .join("taskbar_hidden_windows.json")
            .try_exists()
            .unwrap_or(true)
}

pub fn ensure_watcher() -> Result<()> {
    let state: u32 = storage::read_text(&flag(), 64)?.trim().parse()?;
    ensure!(
        state & !(ABS_AUTOHIDE | ABS_ALWAYSONTOP) == 0,
        "Invalid taskbar recovery state"
    );
    start_watcher()
}

pub fn restore_with_retry(attempts: u32) -> Result<()> {
    let mut last = restore();
    for _ in 1..attempts {
        if last.is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
        last = restore();
    }
    last
}

pub fn recover() -> Result<()> {
    restore()
}
