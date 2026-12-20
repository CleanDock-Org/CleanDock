//! Click-away handling. The mouse hook is installed ONLY while a flyout is open;
//! it observes button-down coordinates to dismiss the flyout and never stores input.
use crate::bus::Event;
use std::{
    ffi::c_void,
    sync::{
        atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering},
        OnceLock,
    },
};
use tokio::sync::broadcast::Sender;
use windows::Win32::{
    Foundation::*,
    System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId},
    UI::WindowsAndMessaging::*,
};

static DOCK: AtomicIsize = AtomicIsize::new(0);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static THREAD: AtomicU32 = AtomicU32::new(0);
static TX: OnceLock<Sender<Event>> = OnceLock::new();
const SYNC_HOOK: u32 = WM_APP + 0x42;

pub fn set_dock(h: HWND) {
    DOCK.store(h.0 as isize, Ordering::Relaxed);
}
pub fn set_active(on: bool) {
    if ACTIVE.swap(on, Ordering::AcqRel) != on {
        let id = THREAD.load(Ordering::Acquire);
        if id != 0 {
            unsafe {
                let _ = PostThreadMessageW(id, SYNC_HOOK, WPARAM(0), LPARAM(0));
            }
        }
    }
}

unsafe extern "system" fn proc(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code >= 0 && ACTIVE.load(Ordering::Relaxed) {
        let m = w.0 as u32;
        if m == WM_LBUTTONDOWN || m == WM_RBUTTONDOWN || m == WM_MBUTTONDOWN {
            let s = &*(l.0 as *const MSLLHOOKSTRUCT);
            let h = HWND(DOCK.load(Ordering::Relaxed) as *mut c_void);
            let target = WindowFromPoint(s.pt);
            if target != h && GetAncestor(target, GA_ROOT) != h {
                if let Some(tx) = TX.get() {
                    let _ = tx.send(Event::ClickAway);
                }
            }
        }
    }
    CallNextHookEx(None, code, w, l)
}

pub fn spawn(tx: Sender<Event>) {
    let _ = TX.set(tx);
    std::thread::spawn(|| unsafe {
        let mut msg = MSG::default();
        // Create the queue before publishing the thread ID.
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
        THREAD.store(GetCurrentThreadId(), Ordering::Release);
        let mut hook: Option<HHOOK> = None;
        loop {
            if ACTIVE.load(Ordering::Acquire) && hook.is_none() {
                let module = GetModuleHandleW(None)
                    .ok()
                    .map(|h| HINSTANCE(h.0))
                    .unwrap_or_default();
                hook = SetWindowsHookExW(WH_MOUSE_LL, Some(proc), module, 0).ok();
            } else if !ACTIVE.load(Ordering::Acquire) {
                if let Some(h) = hook.take() {
                    let _ = UnhookWindowsHookEx(h);
                }
            }
            if GetMessageW(&mut msg, None, 0, 0).0 <= 0 {
                break;
            }
            if msg.message != SYNC_HOOK {
                DispatchMessageW(&msg);
            }
        }
        if let Some(h) = hook {
            let _ = UnhookWindowsHookEx(h);
        }
        THREAD.store(0, Ordering::Release);
    });
}
