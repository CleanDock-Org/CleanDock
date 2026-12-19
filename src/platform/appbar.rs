//! Optional work-area reservation. A separate invisible appbar host owns the
//! registered strip, so showing a flyout never changes the reserved work area.
//!
//! Threading model:
//! * `register` must be called on a thread that pumps messages (the UI thread),
//!   because the host window is created there and receives appbar callbacks.
//! * `reserve_bottom` and `unregister` may be called from any thread.
//! * No lock in this module is ever held across a Win32 call. Several of those
//!   calls (`SetWindowPos`, `SHAppBarMessage`) can synchronously re-enter the
//!   host's window procedure, so holding a lock would risk a deadlock.
use std::sync::{
    atomic::{AtomicBool, AtomicIsize, Ordering},
    Mutex, MutexGuard, Once, PoisonError,
};
use windows::{
    core::w,
    Win32::{
        Foundation::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
};

/// Raw `HWND` of the live appbar host, or 0 when not registered.
static REG: AtomicIsize = AtomicIsize::new(0);
/// True while a `REPOSITION` message is already queued, so a burst of
/// `ABN_POSCHANGED` notifications collapses into a single re-apply.
static REPOSITION_QUEUED: AtomicBool = AtomicBool::new(false);
/// Ensures the host window class is registered exactly once per process.
static CLASS_ONCE: Once = Once::new();

type Edges = (i32, i32, i32, i32);

#[derive(Default)]
struct State {
    /// Monitor rectangle and strip height requested by the caller.
    desired: Option<(RECT, i32)>,
    /// Last rectangle successfully handed to `ABM_SETPOS`.
    applied: Option<Edges>,
}

static STATE: Mutex<State> = Mutex::new(State {
    desired: None,
    applied: None,
});

const CALLBACK: u32 = WM_APP + 0x43;
const REPOSITION: u32 = WM_APP + 0x44;

/// Locks the shared state, recovering from poisoning: the data is plain
/// `Copy` values, so a panic elsewhere can never leave it half-updated.
fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn edges(rc: &RECT) -> Edges {
    (rc.left, rc.top, rc.right, rc.bottom)
}

fn data(h: HWND) -> APPBARDATA {
    APPBARDATA {
        cbSize: std::mem::size_of::<APPBARDATA>() as u32,
        hWnd: h,
        uCallbackMessage: CALLBACK,
        uEdge: ABE_BOTTOM,
        ..Default::default()
    }
}

/// True if `h` is the currently registered host window.
fn is_current(h: HWND) -> bool {
    REG.load(Ordering::Acquire) == h.0 as isize
}

unsafe extern "system" fn wndproc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        CALLBACK if w.0 as u32 == ABN_POSCHANGED => {
            // Coalesce: only queue a re-apply if one isn't already pending.
            if !REPOSITION_QUEUED.swap(true, Ordering::AcqRel)
                && PostMessageW(h, REPOSITION, WPARAM(0), LPARAM(0)).is_err()
            {
                REPOSITION_QUEUED.store(false, Ordering::Release);
            }
            LRESULT(0)
        }
        REPOSITION => {
            // Clear first so a change arriving mid-apply queues another pass.
            REPOSITION_QUEUED.store(false, Ordering::Release);
            if is_current(h) {
                let _ = apply(h);
            }
            LRESULT(0)
        }
        // Appbars are expected to forward these so the shell keeps its
        // z-order and work-area bookkeeping correct. `apply` is idempotent
        // (see `State::applied`), so any follow-up ABN_POSCHANGED settles.
        WM_ACTIVATE if is_current(h) => {
            let mut a = data(h);
            SHAppBarMessage(ABM_ACTIVATE, &mut a);
            DefWindowProcW(h, m, w, l)
        }
        WM_WINDOWPOSCHANGED if is_current(h) => {
            let mut a = data(h);
            SHAppBarMessage(ABM_WINDOWPOSCHANGED, &mut a);
            DefWindowProcW(h, m, w, l)
        }
        _ => DefWindowProcW(h, m, w, l),
    }
}

/// Creates the invisible appbar host and registers it with the shell.
/// Returns `true` if a host is (or already was) registered.
pub fn register(_dock: HWND) -> bool {
    if REG.load(Ordering::Acquire) != 0 {
        return true;
    }
    unsafe {
        let Ok(module) = GetModuleHandleW(None) else {
            return false;
        };
        let instance = HINSTANCE(module.0);
        let class = w!("CleanDock.WorkAreaReservation");

        // Register the class once; later calls (e.g. after a monitor switch)
        // reuse it instead of relying on RegisterClassW failing harmlessly.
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
            w!("CleanDock work area"),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            instance,
            None,
        ) else {
            return false;
        };

        // Publish the handle *before* ABM_NEW so messages the shell sends
        // during registration are recognised by `is_current`.
        REG.store(host.0 as isize, Ordering::Release);
        let mut a = data(host);
        if SHAppBarMessage(ABM_NEW, &mut a) == 0 {
            REG.store(0, Ordering::Release);
            let _ = DestroyWindow(host);
            return false;
        }
        true
    }
}

/// Negotiates the strip with the shell and moves the host window onto it.
fn apply(h: HWND) -> bool {
    let Some((monitor, height)) = state().desired else {
        return false;
    };
    let mut a = data(h);
    a.rc = monitor;
    a.rc.top = a.rc.bottom - height;
    unsafe {
        // Let the shell adjust for other appbars, then restore our height.
        SHAppBarMessage(ABM_QUERYPOS, &mut a);
        a.rc.top = a.rc.bottom - height;

        if state().applied == Some(edges(&a.rc)) {
            return true;
        }
        if SHAppBarMessage(ABM_SETPOS, &mut a) == 0 {
            return false;
        }
        // We may have been unregistered while talking to the shell; don't
        // cache or move a host that no longer owns the reservation.
        if !is_current(h) {
            return false;
        }
        let r = edges(&a.rc);
        state().applied = Some(r);
        let _ = SetWindowPos(
            h,
            None,
            r.0,
            r.1,
            r.2 - r.0,
            r.3 - r.1,
            SWP_NOACTIVATE | SWP_NOZORDER,
        );
        true
    }
}

/// Reserves a strip of `height` pixels along the bottom of `monitor`.
/// Returns `false` if no host is registered or the shell rejected the request.
pub fn reserve_bottom(_dock: HWND, monitor: RECT, height: i32) -> bool {
    let h = REG.load(Ordering::Acquire);
    if h == 0 {
        return false;
    }
    // A strip can't be negative or taller than the monitor itself.
    let height = height.clamp(0, (monitor.bottom - monitor.top).max(0));
    state().desired = Some((monitor, height));
    apply(HWND(h as *mut _))
}

/// Releases the reservation and tears down the host window.
pub fn unregister() {
    let raw = REG.swap(0, Ordering::AcqRel);
    if raw != 0 {
        let h = HWND(raw as *mut _);
        unsafe {
            let mut a = data(h);
            SHAppBarMessage(ABM_REMOVE, &mut a);
            // On the owning UI thread, destroy immediately; otherwise ask it to close.
            if DestroyWindow(h).is_err() {
                let _ = PostMessageW(h, WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
    }
    REPOSITION_QUEUED.store(false, Ordering::Release);
    *state() = State::default();
}
