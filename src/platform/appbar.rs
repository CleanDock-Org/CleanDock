//! Optional work-area reservation. A separate invisible appbar host owns the
//! registered strip, so showing a flyout never changes the reserved work area.
use std::sync::{
    atomic::{AtomicIsize, Ordering},
    Mutex,
};
use windows::{
    core::w,
    Win32::{
        Foundation::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
};

static REG: AtomicIsize = AtomicIsize::new(0);
static DESIRED: Mutex<Option<(RECT, i32)>> = Mutex::new(None);
static APPLIED: Mutex<Option<(i32, i32, i32, i32)>> = Mutex::new(None);
const CALLBACK: u32 = WM_APP + 0x43;
const REPOSITION: u32 = WM_APP + 0x44;

fn data(h: HWND) -> APPBARDATA {
    APPBARDATA {
        cbSize: std::mem::size_of::<APPBARDATA>() as u32,
        hWnd: h,
        uCallbackMessage: CALLBACK,
        uEdge: ABE_BOTTOM,
        ..Default::default()
    }
}

unsafe extern "system" fn wndproc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if m == CALLBACK && w.0 as u32 == ABN_POSCHANGED {
        let _ = PostMessageW(h, REPOSITION, WPARAM(0), LPARAM(0));
        return LRESULT(0);
    }
    if m == REPOSITION {
        if REG.load(Ordering::Acquire) == h.0 as isize {
            let _ = apply(h);
        }
        return LRESULT(0);
    }
    DefWindowProcW(h, m, w, l)
}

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
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance,
            lpszClassName: class,
            ..Default::default()
        };
        RegisterClassW(&wc); // class may already exist after a monitor switch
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
        let mut a = data(host);
        if SHAppBarMessage(ABM_NEW, &mut a) == 0 {
            let _ = DestroyWindow(host);
            return false;
        }
        REG.store(host.0 as isize, Ordering::Release);
        true
    }
}

fn apply(h: HWND) -> bool {
    let Some((monitor, height)) = DESIRED.lock().ok().and_then(|v| *v) else {
        return false;
    };
    let mut a = data(h);
    a.rc = monitor;
    a.rc.top = a.rc.bottom - height;
    unsafe {
        SHAppBarMessage(ABM_QUERYPOS, &mut a);
        a.rc.top = a.rc.bottom - height;
        let r = (a.rc.left, a.rc.top, a.rc.right, a.rc.bottom);
        if APPLIED.lock().ok().and_then(|v| *v) == Some(r) {
            return true;
        }
        if SHAppBarMessage(ABM_SETPOS, &mut a) == 0 {
            return false;
        }
        let r = (a.rc.left, a.rc.top, a.rc.right, a.rc.bottom);
        if let Ok(mut prev) = APPLIED.lock() {
            *prev = Some(r);
        }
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

pub fn reserve_bottom(_dock: HWND, monitor: RECT, height: i32) -> bool {
    let h = REG.load(Ordering::Acquire);
    if h == 0 {
        return false;
    }
    if let Ok(mut desired) = DESIRED.lock() {
        *desired = Some((monitor, height));
    }
    apply(HWND(h as *mut _))
}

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
    if let Ok(mut desired) = DESIRED.lock() {
        *desired = None;
    }
    if let Ok(mut applied) = APPLIED.lock() {
        *applied = None;
    }
}
