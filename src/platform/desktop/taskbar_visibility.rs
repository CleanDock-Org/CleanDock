//! Optional strict Replacement-mode visibility guard. The Shell's documented
//! AppBar API still owns work-area/auto-hide state; this module only hides
//! verified Explorer taskbar windows and journals each visibility change.
//! Explorer remains running, and there is no mouse interception or shell injection.
use crate::{
    bus::Event,
    taskbar_visibility_state::{VisibilityJournal, WindowIdentity},
};
use anyhow::{ensure, Context, Result};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, SyncSender},
        Mutex, OnceLock,
    },
    time::{Duration, Instant},
};
use tokio::sync::broadcast::Sender;
use windows::{
    core::{w, PWSTR},
    Win32::{
        Foundation::*,
        Graphics::Dwm::{DwmGetWindowAttribute, DwmSetWindowAttribute, DWMWA_CLOAK, DWMWA_CLOAKED},
        System::{SystemInformation::GetWindowsDirectoryW, Threading::*},
        UI::WindowsAndMessaging::*,
    },
};

static ACTIVE: AtomicBool = AtomicBool::new(false);
static READY: AtomicBool = AtomicBool::new(false);
static WAKE: OnceLock<SyncSender<()>> = OnceLock::new();
// Serialize journaling/hide against restoration, even if exit happens during a scan.
static SERIAL: Mutex<()> = Mutex::new(());
static JOURNAL_BUDGET: OnceLock<Mutex<crate::write_budget::Window>> = OnceLock::new();
const INTERVAL: Duration = Duration::from_millis(75);

fn path() -> PathBuf {
    crate::settings::dir().join("taskbar_hidden_windows.json")
}

fn read_journal() -> Result<VisibilityJournal> {
    match crate::protected_storage::read(&path(), 256 * 1024) {
        Ok(bytes) => serde_json::from_slice(&bytes).context("invalid taskbar visibility journal"),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(VisibilityJournal::default()),
        Err(e) => Err(e.into()),
    }
}

fn write_journal(journal: &VisibilityJournal) -> Result<()> {
    let data = serde_json::to_vec(journal)?;
    ensure!(
        data.len() <= 256 * 1024,
        "Taskbar visibility recovery journal is too large"
    );
    // This path records NEW hides only. Restoration never consumes this
    // budget, and no window is hidden when its required journal write fails.
    let budget = JOURNAL_BUDGET.get_or_init(|| {
        Mutex::new(crate::write_budget::Window::new(
            24,
            Duration::from_secs(60),
        ))
    });
    ensure!(
        budget
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take(Instant::now()),
        "New taskbar hides are paused by the write-rate limit"
    );
    crate::settings::write_atomic(&path(), &data)
}

fn taskbar_class(hwnd: HWND) -> bool {
    let mut buf = [0u16; 64];
    let n = unsafe { GetClassNameW(hwnd, &mut buf) };
    if n <= 0 {
        return false;
    }
    matches!(
        String::from_utf16_lossy(&buf[..n as usize]).as_str(),
        "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
    )
}

fn explorer_path() -> Result<String> {
    let mut buf = [0u16; 32768];
    let n = unsafe { GetWindowsDirectoryW(Some(&mut buf)) };
    ensure!(
        n > 0 && (n as usize) < buf.len(),
        "Could not identify Windows directory"
    );
    Ok(format!(
        "{}\\explorer.exe",
        String::from_utf16_lossy(&buf[..n as usize]).trim_end_matches('\\')
    ))
}

// Validate the class and executable path; class name alone is not sufficient.
pub(super) fn verified_shell_taskbar(hwnd: HWND) -> Result<bool> {
    Ok(identify(hwnd)?.is_some())
}

fn identify(hwnd: HWND) -> Result<Option<WindowIdentity>> {
    if hwnd.0.is_null() || !taskbar_class(hwnd) {
        return Ok(None);
    }
    unsafe {
        let mut pid = 0;
        if GetWindowThreadProcessId(hwnd, Some(&mut pid)) == 0 || pid == 0 {
            return Ok(None);
        }
        let process = match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            Ok(p) => p,
            Err(e) => {
                if !IsWindow(hwnd).as_bool() {
                    return Ok(None);
                }
                return Err(e.into());
            }
        };
        let result = (|| -> Result<Option<WindowIdentity>> {
            let mut image = [0u16; 32768];
            let mut length = image.len() as u32;
            QueryFullProcessImageNameW(
                process,
                PROCESS_NAME_WIN32,
                PWSTR(image.as_mut_ptr()),
                &mut length,
            )?;
            if !String::from_utf16_lossy(&image[..length as usize])
                .eq_ignore_ascii_case(&explorer_path()?)
            {
                return Ok(None);
            }
            let (mut created, mut exited, mut kernel, mut user) = (
                FILETIME::default(),
                FILETIME::default(),
                FILETIME::default(),
                FILETIME::default(),
            );
            GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user)?;
            let started = ((created.dwHighDateTime as u64) << 32) | created.dwLowDateTime as u64;
            let mut current_pid = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut current_pid));
            Ok(
                (current_pid == pid && taskbar_class(hwnd)).then_some(WindowIdentity {
                    handle: hwnd.0 as isize as i64,
                    process_id: pid,
                    process_started: started,
                }),
            )
        })();
        let _ = CloseHandle(process);
        result
    }
}

fn hwnd(id: WindowIdentity) -> HWND {
    HWND(id.handle as isize as *mut std::ffi::c_void)
}

fn visible_taskbars() -> Result<Vec<WindowIdentity>> {
    let mut windows = Vec::new();
    // Search only these two native shell classes instead of walking every
    // application window on the desktop eight times a second.
    for class in [w!("Shell_TrayWnd"), w!("Shell_SecondaryTrayWnd")] {
        let mut after = HWND::default();
        let mut seen = std::collections::HashSet::new();
        loop {
            let Ok(h) = (unsafe { FindWindowExW(None, after, class, None) }) else {
                break;
            };
            if h.0.is_null() || !seen.insert(h.0 as isize) {
                break;
            }
            after = h;
            if unsafe { IsWindowVisible(h).as_bool() } && cloak_flags(h).unwrap_or(0) == 0 {
                if let Some(id) = identify(h)? {
                    windows.push(id);
                }
            }
        }
    }
    Ok(windows)
}

fn cloak_flags(h: HWND) -> Option<u32> {
    let mut flags = 0u32;
    unsafe {
        DwmGetWindowAttribute(h, DWMWA_CLOAKED, (&mut flags as *mut u32).cast(), 4).ok()?;
    }
    Some(flags)
}
fn cloak(h: HWND, enabled: bool) -> bool {
    let value = BOOL::from(enabled);
    unsafe {
        DwmSetWindowAttribute(
            h,
            DWMWA_CLOAK,
            (&value as *const BOOL).cast(),
            std::mem::size_of::<BOOL>() as u32,
        )
        .is_ok()
    }
}
pub fn nudge() {
    if ACTIVE.load(Ordering::Acquire) {
        wake();
    }
}
fn wake() {
    if let Some(sender) = WAKE.get() {
        let _ = sender.try_send(());
    }
}

// Called by the already-existing WinEvent monitor on top-level show/create
// events. No extra system-wide event hook or input hook is installed.
pub fn window_shown(h: HWND) {
    if ACTIVE.load(Ordering::Acquire) && taskbar_class(h) {
        wake();
    }
}

fn enforce() -> Result<()> {
    if !ACTIVE.load(Ordering::Acquire) {
        return Ok(());
    }
    // Respect an explicit Windows Taskbar Settings change and let the UI
    // transition to Floating. Never fight an Explorer restart or a policy.
    if super::taskbar::is_auto_hidden() != Some(true) {
        return Ok(());
    }
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    if !ACTIVE.load(Ordering::Acquire) {
        return Ok(());
    }
    let visible = visible_taskbars()?;
    if visible.is_empty() {
        return Ok(());
    }
    let mut journal = read_journal()?;
    for id in visible {
        let h = hwnd(id);
        if !ACTIVE.load(Ordering::Acquire)
            || identify(h)? != Some(id)
            || !unsafe { IsWindowVisible(h).as_bool() }
        {
            continue;
        }
        // Cloaking keeps the taskbar composition invisible even when Explorer
        // changes its show state. Some Windows builds reject cross-process
        // cloaking; in that case use the existing guarded visibility fallback.
        if !journal.owns(id) && cloak_flags(h) == Some(0) {
            if journal.record_cloak(id) {
                write_journal(&journal)?;
            }
            let accepted = cloak(h, true);
            if accepted && cloak_flags(h).is_some_and(|f| f & 1 != 0) {
                continue;
            }
            // A successful asynchronous request might apply after our check.
            // Keep that recovery entry even if the fallback is also needed.
            if !accepted && cloak_flags(h) == Some(0) {
                journal.cloaked.retain(|w| *w != id);
                write_journal(&journal)?;
            }
        }
        if journal.record(&[id]) {
            write_journal(&journal)?;
        }
        ensure!(
            unsafe { ShowWindowAsync(h, SW_HIDE).as_bool() },
            "Explorer did not accept taskbar hide"
        );
    }
    Ok(())
}

pub fn spawn(tx: Sender<Event>) {
    let (sender, receiver) = mpsc::sync_channel(1);
    if WAKE.set(sender).is_err() {
        return;
    }
    match std::thread::Builder::new()
        .name("desktopui-taskbar-visibility".into())
        .spawn(move || {
            let mut last_error = None;
            loop {
                if ACTIVE.load(Ordering::Acquire) {
                    match enforce() {
                        Ok(()) => last_error = None,
                        Err(e) => {
                            let message = format!(
                                "Taskbar visibility guard: {e}. Use Restore taskbar if needed."
                            );
                            if last_error.as_ref() != Some(&message) {
                                let _ = tx.send(Event::Notice(message.clone()));
                                tracing::warn!("{message}");
                                last_error = Some(message);
                            }
                        }
                    }
                    let delay = if last_error.is_some() {
                        Duration::from_secs(2)
                    } else {
                        INTERVAL
                    };
                    if let Err(mpsc::RecvTimeoutError::Disconnected) = receiver.recv_timeout(delay)
                    {
                        break;
                    }
                } else {
                    last_error = None;
                    if receiver.recv().is_err() {
                        break;
                    }
                }
            }
            READY.store(false, Ordering::Release);
        }) {
        Ok(_) => READY.store(true, Ordering::Release),
        Err(e) => tracing::warn!("Taskbar visibility worker unavailable: {e}"),
    }
}

pub fn set_enabled(enabled: bool) -> Result<()> {
    if enabled {
        ensure!(
            READY.load(Ordering::Acquire),
            "Taskbar visibility worker is unavailable"
        );
        ACTIVE.store(true, Ordering::Release);
        wake();
        Ok(())
    } else {
        restore()
    }
}

/// Stop suppression BEFORE restoring. Send a show request even if a previous
/// async hide has not yet been processed, so Explorer receives requests in
/// hide-then-show order. Retain journal until all owned live windows are visible.
pub fn deactivate() {
    ACTIVE.store(false, Ordering::Release);
    wake();
}

pub fn suspend() {
    deactivate();
    // Wait for an in-flight hide request before altering native AppBar state.
    drop(SERIAL.lock().unwrap_or_else(|e| e.into_inner()));
}

pub fn restore() -> Result<()> {
    suspend();
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let journal = read_journal()?;
    let mut cloak_error = None;
    for &id in &journal.cloaked {
        let h = hwnd(id);
        match identify(h) {
            Ok(Some(current)) if current == id => {
                let before = cloak_flags(h);
                if !cloak(h, false) && before.is_none_or(|f| f & 1 != 0) {
                    cloak_error = Some(anyhow::anyhow!("Explorer taskbar could not be uncloaked"));
                }
            }
            Err(e) => cloak_error = Some(e),
            _ => {}
        }
    }
    if !journal.hidden.is_empty() || !journal.cloaked.is_empty() {
        let mut restore_error = cloak_error;
        for &id in &journal.hidden {
            let h = hwnd(id);
            match identify(h) {
                Ok(Some(current)) if current == id => {
                    if !unsafe { ShowWindowAsync(h, SW_SHOWNOACTIVATE).as_bool() } {
                        restore_error = Some(anyhow::anyhow!(
                            "Explorer did not accept a taskbar restore request"
                        ));
                    }
                }
                Err(e) => restore_error = Some(e),
                _ => {}
            }
        }
        // Attempt restoration of EVERY owned monitor, even if one request
        // failed. Keep the ledger until any failed request can be retried.
        if let Some(e) = restore_error {
            return Err(e);
        }
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(50));
            let mut pending = false;
            for &id in &journal.hidden {
                let h = hwnd(id);
                if identify(h)? == Some(id) && !unsafe { IsWindowVisible(h).as_bool() } {
                    pending = true;
                    break;
                }
            }
            if !pending {
                for &id in &journal.cloaked {
                    let h = hwnd(id);
                    if identify(h)? == Some(id) && cloak_flags(h).is_some_and(|f| f & 1 != 0) {
                        pending = true;
                        break;
                    }
                }
            }
            if !pending {
                return remove_journal();
            }
        }
        anyhow::bail!("Explorer did not restore all taskbar windows; recovery journal retained");
    }
    remove_journal()
}

fn remove_journal() -> Result<()> {
    match crate::protected_storage::remove_file(&path()) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}
