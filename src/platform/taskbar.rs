//! Reversible replacement using the Windows AppBar API and optional window visibility guard.
//! Never kill Explorer or rewrite its private Taskband/registry data.
use anyhow::{ensure, Context, Result};
use std::{fs, io::Write, os::windows::process::CommandExt, process::Child, sync::Mutex};
use windows::{
    core::w,
    Win32::{
        Foundation::*,
        System::Threading::*,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
};

static WATCHER: Mutex<Option<Child>> = Mutex::new(None);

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
    if crate::platform::single_instance() {
        for _ in 0..30 {
            if restore().is_ok() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
    }
}

pub fn hide() -> Result<()> {
    if flag().exists() {
        recover()?;
    }
    let orig = get_state()?;
    fs::create_dir_all(crate::settings::dir())?;
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(flag())
        .context("write recovery journal")?;
    if let Err(e) = (|| -> std::io::Result<()> {
        write!(f, "{orig}")?;
        f.sync_all()
    })() {
        drop(f);
        let _ = fs::remove_file(flag());
        return Err(e.into());
    }
    drop(f);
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
        let _ = restore();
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
    match fs::remove_file(flag()) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

pub fn restore() -> Result<()> {
    // Stop and drain the guard first. Restore the native AppBar state before
    // showing explicitly-hidden windows, so Explorer doesn't immediately undo
    // a show request while transitioning out of native auto-hide.
    super::taskbar_visibility::suspend();
    let native_result = restore_original_state();
    let window_result = super::taskbar_visibility::restore();
    native_result?;
    window_result?;
    match fs::remove_file(flag()) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

fn restore_original_state() -> Result<()> {
    let raw = match fs::read_to_string(flag()) {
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
    // Do not overwrite a choice made outside CleanDock.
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
            ensure!(flag().exists(), "Taskbar recovery is not armed");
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
    if !flag().exists() {
        return hide();
    }
    super::taskbar_visibility::restore()?;
    let original: u32 = fs::read_to_string(flag())?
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

pub fn recover() -> Result<()> {
    restore()
}
