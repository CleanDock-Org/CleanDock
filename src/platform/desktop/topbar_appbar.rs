//! Stable Windows work-area reservations for the TopBar, one per selected
//! monitor. The HWNDs are invisible AppBar hosts, independent of the renderer.
//! Registration and synchronization run on the UI thread; cleanup is safe
//! from other threads. Never hold the state lock across a Win32 call.
use crate::types::AppWindow;
use std::{
    sync::{Mutex, MutexGuard, Once, PoisonError},
    time::{Duration, Instant},
};
use windows::{
    core::w,
    Win32::{
        Foundation::*,
        Graphics::Gdi::{
            GetMonitorInfoW, MonitorFromRect, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONULL,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON},
            Shell::*,
            WindowsAndMessaging::*,
        },
    },
};

const CALLBACK: u32 = WM_APP + 0x53;
const VERIFY_INTERVAL: Duration = Duration::from_secs(2);
const DIRTY_INTERVAL: Duration = Duration::from_millis(250);
const RETRY_INTERVAL: Duration = Duration::from_secs(3);
static CLASS_ONCE: Once = Once::new();

#[derive(Clone, Copy)]
struct Reservation {
    host: isize,
    monitor: RECT,
    thickness: i32,
    applied: Option<RECT>,
    dirty: bool,
    verified_at: Option<Instant>,
}

struct State {
    reservations: Vec<Reservation>,
    shell: Option<isize>,
    shell_checked: Option<Instant>,
    retry_at: Option<Instant>,
}

static STATE: Mutex<State> = Mutex::new(State {
    reservations: Vec::new(),
    shell: None,
    shell_checked: None,
    retry_at: None,
});

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn current(h: HWND) -> bool {
    state().reservations.iter().any(|r| r.host == h.0 as isize)
}

fn data(h: HWND) -> APPBARDATA {
    APPBARDATA {
        cbSize: std::mem::size_of::<APPBARDATA>() as u32,
        hWnd: h,
        uCallbackMessage: CALLBACK,
        uEdge: ABE_TOP,
        ..Default::default()
    }
}

unsafe extern "system" fn wndproc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        CALLBACK if wp.0 as u32 == ABN_POSCHANGED => {
            // A single dirty flag collapses notification bursts. The next UI
            // update negotiates the reservation without recursive AppBar calls.
            if let Some(r) = state()
                .reservations
                .iter_mut()
                .find(|r| r.host == h.0 as isize)
            {
                r.dirty = true;
            }
            LRESULT(0)
        }
        WM_ACTIVATE if current(h) => {
            SHAppBarMessage(ABM_ACTIVATE, &mut data(h));
            DefWindowProcW(h, m, wp, lp)
        }
        WM_WINDOWPOSCHANGED if current(h) => {
            SHAppBarMessage(ABM_WINDOWPOSCHANGED, &mut data(h));
            DefWindowProcW(h, m, wp, lp)
        }
        _ => DefWindowProcW(h, m, wp, lp),
    }
}

fn valid_strip(strip: RECT, monitor: RECT, thickness: i32) -> bool {
    strip.left >= monitor.left
        && strip.top >= monitor.top
        && strip.right <= monitor.right
        && strip.bottom <= monitor.bottom
        && strip.left < strip.right
        && strip.bottom - strip.top == thickness
}

fn live_work_area(monitor: RECT) -> Option<RECT> {
    // SAFETY: the monitor and output structure are initialized for these
    // synchronous, read-only Win32 calls. HMONITOR is borrowed from Windows.
    unsafe {
        let h = MonitorFromRect(&monitor, MONITOR_DEFAULTTONULL);
        if h.0.is_null() {
            return None;
        }
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(h, &mut info).as_bool() || info.rcMonitor != monitor {
            return None;
        }
        Some(info.rcWork)
    }
}

fn register(monitor: RECT, thickness: i32) -> bool {
    // SAFETY: the class, title and window procedure remain valid for the
    // process lifetime. This function runs on the message-pumping UI thread.
    unsafe {
        let Ok(module) = GetModuleHandleW(None) else {
            return false;
        };
        let instance = HINSTANCE(module.0);
        let class = w!("CleanDock.TopBarReservation");
        CLASS_ONCE.call_once(|| {
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wndproc),
                hInstance: instance,
                lpszClassName: class,
                ..Default::default()
            };
            RegisterClassW(&wc);
        });
        let Ok(host) = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class,
            w!("CleanDock TopBar work area"),
            WS_POPUP,
            monitor.left,
            monitor.top,
            1,
            1,
            None,
            None,
            instance,
            None,
        ) else {
            return false;
        };
        let raw = host.0 as isize;
        state().reservations.push(Reservation {
            host: raw,
            monitor,
            thickness,
            applied: None,
            dirty: true,
            verified_at: None,
        });
        if SHAppBarMessage(ABM_NEW, &mut data(host)) == 0 {
            state().reservations.retain(|r| r.host != raw);
            let _ = DestroyWindow(host);
            return false;
        }
        true
    }
}

fn release(host: isize) {
    // The entry is removed before these calls, so synchronous callbacks cannot
    // recreate it. If cleanup is on another thread, its owner closes the HWND.
    unsafe {
        let h = HWND(host as *mut _);
        if IsWindow(h).as_bool() {
            SHAppBarMessage(ABM_REMOVE, &mut data(h));
            if DestroyWindow(h).is_err() {
                let _ = PostMessageW(h, WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
    }
}

fn remove(host: isize) {
    state().reservations.retain(|r| r.host != host);
    release(host);
}

/// Negotiate the exact top strip. Re-assert it if Windows lost the work-area
/// inset even when the previously approved rectangle did not change.
fn apply(r: Reservation) -> bool {
    let h = HWND(r.host as *mut _);
    if !current(h) {
        return false;
    }
    let mut a = data(h);
    a.rc = r.monitor;
    a.rc.bottom = a.rc.top + r.thickness;
    // SAFETY: this is a live registered current-process AppBar host. No
    // state lock is held while calling the shell or positioning the host.
    unsafe {
        SHAppBarMessage(ABM_QUERYPOS, &mut a);
        a.rc.bottom = a.rc.top + r.thickness;
        if !valid_strip(a.rc, r.monitor, r.thickness) {
            return false;
        }
        let still_reserved = r.applied == Some(a.rc)
            && live_work_area(r.monitor).is_some_and(|work| work.top >= a.rc.bottom);
        if !still_reserved {
            if SHAppBarMessage(ABM_SETPOS, &mut a) == 0
                || !current(h)
                || !valid_strip(a.rc, r.monitor, r.thickness)
            {
                return false;
            }
            if SetWindowPos(
                h,
                None,
                a.rc.left,
                a.rc.top,
                a.rc.right - a.rc.left,
                a.rc.bottom - a.rc.top,
                SWP_NOACTIVATE | SWP_NOZORDER,
            )
            .is_err()
            {
                return false;
            }
        }
    }
    if let Some(entry) = state().reservations.iter_mut().find(|e| e.host == r.host) {
        entry.applied = Some(a.rc);
        entry.verified_at = Some(Instant::now());
        true
    } else {
        false
    }
}

/// Called from the UI thread with every selected monitor, including those
/// whose TopBar is momentarily hidden. Windows work areas stay stable while
/// applications switch focus, minimize, maximize, or snap.
pub fn sync(displays: &[(RECT, i32)]) {
    if displays.is_empty() {
        unregister();
        return;
    }
    let now = Instant::now();
    let check_shell = {
        let mut s = state();
        if s.shell_checked
            .is_none_or(|at| now.duration_since(at) >= VERIFY_INTERVAL)
        {
            s.shell_checked = Some(now);
            true
        } else {
            false
        }
    };
    if check_shell {
        let shell = super::taskbar::shell_handle();
        let obsolete = {
            let mut s = state();
            if s.shell != shell {
                s.shell = shell;
                s.retry_at = None;
                std::mem::take(&mut s.reservations)
            } else {
                Vec::new()
            }
        };
        for entry in obsolete {
            release(entry.host);
        }
    }
    if state().shell.is_none() {
        return;
    }

    let obsolete = {
        let mut s = state();
        let mut obsolete = Vec::new();
        s.reservations.retain_mut(|r| {
            if let Some((_, height)) = displays.iter().find(|(monitor, _)| *monitor == r.monitor) {
                if r.thickness != *height {
                    r.thickness = *height;
                    r.dirty = true;
                }
                true
            } else {
                obsolete.push(r.host);
                false
            }
        });
        obsolete
    };
    for host in obsolete {
        release(host);
    }

    let may_register = state().retry_at.is_none_or(|at| now >= at);
    if may_register {
        for &(monitor, thickness) in displays {
            if monitor.right <= monitor.left
                || thickness <= 0
                || thickness >= (monitor.bottom - monitor.top) / 2
            {
                continue;
            }
            let exists = state().reservations.iter().any(|r| r.monitor == monitor);
            if !exists && !register(monitor, thickness) {
                state().retry_at = Some(now + RETRY_INTERVAL);
                tracing::warn!(
                    "Windows could not register a TopBar work-area reservation; retrying"
                );
            }
        }
    }

    let pending = {
        let mut s = state();
        s.reservations
            .iter_mut()
            .filter_map(|r| {
                let due = r
                    .verified_at
                    .is_none_or(|at| now.duration_since(at) >= VERIFY_INTERVAL);
                let dirty_due = r.dirty
                    && r.verified_at
                        .is_none_or(|at| now.duration_since(at) >= DIRTY_INTERVAL);
                if dirty_due || due {
                    r.dirty = false;
                    Some(*r)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
    };
    for r in pending {
        if !apply(r) {
            remove(r.host);
            state().retry_at = Some(now + RETRY_INTERVAL);
            tracing::warn!("Windows rejected a TopBar work-area reservation; retrying");
        }
    }
}

/// The exact shell-approved physical strip for this monitor only.
pub fn reserved_rect(monitor: RECT) -> Option<RECT> {
    state()
        .reservations
        .iter()
        .find(|r| r.monitor == monitor)?
        .applied
}

pub fn unregister() {
    let entries = {
        let mut s = state();
        s.shell_checked = None;
        s.shell = None;
        s.retry_at = None;
        std::mem::take(&mut s.reservations)
    };
    for entry in entries {
        release(entry.host);
    }
    reset_overlap_attempt();
}

// A restored normal window can retain pre-AppBar bounds. Use the visible DWM
// frame (not the invisible resize border) to detect only actual overlap.
fn corrected_rect(
    raw: RECT,
    visible: RECT,
    full: RECT,
    work: RECT,
    strip: RECT,
    resizable: bool,
) -> Option<RECT> {
    // Never resize fullscreen windows. Maximized/minimized windows are also
    // excluded by the caller.
    if visible.left <= full.left + 3
        && visible.top <= full.top + 3
        && visible.right >= full.right - 3
        && visible.bottom >= full.bottom - 3
    {
        return None;
    }
    let overlaps = visible.left < strip.right
        && visible.right > strip.left
        && visible.top < strip.bottom
        && visible.bottom > strip.top;
    let clear_top = strip.bottom.max(work.top);
    if !overlaps || work.bottom <= clear_top {
        return None;
    }
    let delta = clear_top - visible.top;
    let overflow = (visible.bottom + delta - work.bottom).max(0);
    // Preserve normal window width and height whenever there is room. A
    // tall resizable window can be shortened just enough to fit; fixed-size
    // windows and very small resulting heights are left for the app to handle.
    if overflow > 0 && (!resizable || raw.bottom - raw.top - overflow < 100) {
        return None;
    }
    Some(RECT {
        left: raw.left,
        right: raw.right,
        top: raw.top + delta,
        bottom: raw.bottom + delta - overflow,
    })
}

#[derive(Clone, Copy)]
struct FitAttempt {
    hwnd: isize,
    pid: u32,
    thread: u32,
    rect: RECT,
    strip: RECT,
    when: Instant,
}
static LAST_FIT: Mutex<Option<FitAttempt>> = Mutex::new(None);

pub fn reset_overlap_attempt() {
    *LAST_FIT.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

/// Best-effort correction for ordinary, active application windows only.
/// Call at a bounded interval, never on each animation frame.
pub fn avoid_overlap(own: HWND, window: &AppWindow, monitor: RECT, strip: RECT) -> bool {
    let hwnd = HWND(window.hwnd as *mut _);
    if !window.current_desktop || window.owner_pid == std::process::id() {
        return false;
    }
    // No new hooks: simply skip correction while a mouse button or the
    // window's own move/resize/menu loop is active.
    let style = unsafe {
        if GetForegroundWindow() != hwnd
            || [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON]
                .iter()
                .any(|key| GetAsyncKeyState(key.0 as i32) < 0)
        {
            return false;
        }
        let mut gui = GUITHREADINFO {
            cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        if GetGUIThreadInfo(window.owner_thread, &mut gui).is_err()
            || gui.flags.0 & GUI_INMOVESIZE.0 != 0
            || gui.flags.0 & GUI_INMENUMODE.0 != 0
            || !gui.hwndCapture.0.is_null()
            || GetWindow(hwnd, GW_OWNER).is_ok_and(|owner| !owner.0.is_null())
        {
            return false;
        }
        let monitor_handle = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if monitor_handle.0.is_null()
            || !GetMonitorInfoW(monitor_handle, &mut info).as_bool()
            || info.rcMonitor != monitor
        {
            return false;
        }
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        if style & WS_CHILD.0 != 0
            || ex & WS_EX_TOOLWINDOW.0 != 0
            || (style & WS_CAPTION.0 != WS_CAPTION.0 && style & WS_THICKFRAME.0 == 0)
        {
            return false;
        }
        style
    };
    let Some(raw) = super::shell::normal_window_rect(window) else {
        reset_overlap_attempt();
        return false;
    };
    let Some((visible, maximized)) = super::appearance::window_bounds(hwnd, own) else {
        reset_overlap_attempt();
        return false;
    };
    if maximized {
        reset_overlap_attempt();
        return false;
    }
    let Some(work) = live_work_area(monitor) else {
        return false;
    };
    let target = corrected_rect(
        raw,
        visible,
        monitor,
        work,
        strip,
        style & WS_THICKFRAME.0 != 0,
    );
    let mut last = LAST_FIT.lock().unwrap_or_else(PoisonError::into_inner);
    let same_window = |a: &FitAttempt| {
        a.hwnd == window.hwnd && a.pid == window.owner_pid && a.thread == window.owner_thread
    };
    let Some(target) = target else {
        if last.as_ref().is_some_and(|a| same_window(a)) {
            *last = None;
        }
        return false;
    };
    if last.as_ref().is_some_and(|a| {
        same_window(a)
            && ((a.rect == raw && a.strip == strip) || a.when.elapsed() < VERIFY_INTERVAL)
    }) {
        return false;
    }
    *last = Some(FitAttempt {
        hwnd: window.hwnd,
        pid: window.owner_pid,
        thread: window.owner_thread,
        rect: raw,
        strip,
        when: Instant::now(),
    });
    drop(last);
    // Existing validated asynchronous helper preserves activation and Z-order
    // and checks the live HWND identity again before moving the normal window.
    super::shell::place_normal_window(window, target)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rect(l: i32, t: i32, r: i32, b: i32) -> RECT {
        RECT {
            left: l,
            top: t,
            right: r,
            bottom: b,
        }
    }
    #[test]
    fn restored_window_moves_only_enough_to_clear_topbar() {
        let full = rect(0, 0, 1920, 1080);
        let strip = rect(0, 0, 1920, 30);
        let work = rect(0, 30, 1920, 1040);
        let raw = rect(92, -8, 908, 700);
        let visible = rect(100, 0, 900, 692);
        let fitted = corrected_rect(raw, visible, full, work, strip, true).unwrap();
        assert_eq!(fitted, rect(92, 22, 908, 730));
        assert_eq!(
            corrected_rect(fitted, rect(100, 30, 900, 722), full, work, strip, true),
            None
        );
    }
    #[test]
    fn tall_normal_windows_fit_but_fixed_and_fullscreen_do_not_move() {
        let full = rect(-1920, -200, 0, 880);
        let strip = rect(-1920, -200, 0, -155);
        let work = rect(-1920, -155, 0, 840);
        let r = rect(-1900, -200, -100, 840);
        assert_eq!(
            corrected_rect(r, r, full, work, strip, true),
            Some(rect(-1900, -155, -100, 840))
        );
        assert_eq!(corrected_rect(r, r, full, work, strip, false), None);
        assert_eq!(corrected_rect(full, full, full, work, strip, true), None);
        assert!(valid_strip(strip, full, 45));
        assert!(!valid_strip(rect(0, 0, 1920, 45), full, 45));
    }
}
