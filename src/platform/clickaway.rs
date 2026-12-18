//! Click-outside detection for Quick Settings. The dock never takes focus, so we watch mouse-down globally
//! with a low-level mouse hook (documented; the callback does nothing unless the flyout is open).
use crate::bus::Event;
use std::{ffi::c_void, sync::{atomic::{AtomicBool, AtomicIsize, Ordering}, OnceLock}};
use tokio::sync::broadcast::Sender;
use windows::Win32::{Foundation::*, Graphics::Gdi::PtInRect, UI::WindowsAndMessaging::*};

static DOCK: AtomicIsize = AtomicIsize::new(0);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static TX: OnceLock<Sender<Event>> = OnceLock::new();

pub fn set_dock(h: HWND) { DOCK.store(h.0 as isize, Ordering::Relaxed); }
pub fn set_active(on: bool) { ACTIVE.store(on, Ordering::Relaxed); }

unsafe extern "system" fn proc(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code >= 0 && ACTIVE.load(Ordering::Relaxed) {
        let m = w.0 as u32;
        if m == WM_LBUTTONDOWN || m == WM_RBUTTONDOWN || m == WM_MBUTTONDOWN {
            let s = &*(l.0 as *const MSLLHOOKSTRUCT);
            let mut r = RECT::default();
            let h = HWND(DOCK.load(Ordering::Relaxed) as *mut c_void);
            if GetWindowRect(h, &mut r).is_ok() && !PtInRect(&r, s.pt).as_bool() {
                if let Some(tx) = TX.get() { let _ = tx.send(Event::ClickAway); }
            }
        }
    }
    CallNextHookEx(None, code, w, l)
}

pub fn spawn(tx: Sender<Event>) {
    let _ = TX.set(tx);
    std::thread::spawn(|| unsafe {
        if SetWindowsHookExW(WH_MOUSE_LL, Some(proc), None, 0).is_err() { return; }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() { DispatchMessageW(&msg); }
    });
}
