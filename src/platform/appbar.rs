//! Reserve screen space at the bottom edge (documented AppBar API) so maximized windows stop above the dock.
use std::sync::atomic::{AtomicIsize, Ordering};
use windows::Win32::{Foundation::*, UI::{Shell::*, WindowsAndMessaging::*}};

static REG: AtomicIsize = AtomicIsize::new(0);

fn data(h: HWND) -> APPBARDATA {
    APPBARDATA { cbSize: std::mem::size_of::<APPBARDATA>() as u32, hWnd: h, uCallbackMessage: WM_USER + 0x42, uEdge: ABE_BOTTOM, ..Default::default() }
}

pub fn register(h: HWND) {
    if REG.load(Ordering::SeqCst) != 0 { return; }
    let mut a = data(h);
    unsafe { SHAppBarMessage(ABM_NEW, &mut a); }
    REG.store(h.0 as isize, Ordering::SeqCst);
}

/// `monitor` = full monitor rect in px. Reserves `height` px along its bottom edge.
pub fn reserve_bottom(h: HWND, monitor: RECT, height: i32) {
    if REG.load(Ordering::SeqCst) == 0 { return; }
    let mut a = data(h);
    a.rc = monitor;
    a.rc.top = a.rc.bottom - height;
    unsafe {
        SHAppBarMessage(ABM_QUERYPOS, &mut a);
        a.rc.top = a.rc.bottom - height;
        SHAppBarMessage(ABM_SETPOS, &mut a);
    }
}

/// Safe to call from anywhere (exit, panic hook, mode switch); a no-op if nothing is registered.
pub fn unregister() {
    let h = REG.swap(0, Ordering::SeqCst);
    if h != 0 {
        let mut a = data(HWND(h as *mut std::ffi::c_void));
        unsafe { SHAppBarMessage(ABM_REMOVE, &mut a); }
    }
}
