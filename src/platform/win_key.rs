//! Optional Windows-key tap remapping for Replacement mode only.
//! The low-level hook never records or publishes other key identities. It
//! observes only the two Windows keys and whether another key was involved.
//! Standalone taps are consumed from key-down through release. Ordinary chords
//! replay their initial Windows-down and chord event through SendInput.
use crate::{
    bus::Event,
    win_key_state::{Down, TapState, Up, WinKey},
};
use std::{
    cell::Cell,
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        OnceLock,
    },
};
use tokio::sync::broadcast::Sender;
use windows::Win32::{
    Foundation::*,
    Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY},
    System::{
        LibraryLoader::GetModuleHandleW,
        Threading::{
            GetCurrentThreadId, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
        },
    },
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

static ACTIVE: AtomicBool = AtomicBool::new(false);
static LAUNCHER_OPEN: AtomicBool = AtomicBool::new(false);
static THREAD: AtomicU32 = AtomicU32::new(0);
static TX: OnceLock<Sender<Event>> = OnceLock::new();
const SYNC_HOOK: u32 = WM_APP + 0x43;
const EXTRA_INFO: usize = 0x43444B59;
thread_local! {
    static STATE: Cell<TapState> = Cell::new(TapState::default());
}

pub fn set_enabled(enabled: bool) {
    if ACTIVE.swap(enabled, Ordering::AcqRel) != enabled {
        let id = THREAD.load(Ordering::Acquire);
        if id != 0 {
            unsafe {
                let _ = PostThreadMessageW(id, SYNC_HOOK, WPARAM(0), LPARAM(0));
            }
        }
    }
}

pub fn set_launcher_open(open: bool) {
    LAUNCHER_OPEN.store(open, Ordering::Release);
}

pub fn stop() {
    set_launcher_open(false);
    set_enabled(false);
    let id = THREAD.load(Ordering::Acquire);
    if id != 0 {
        unsafe {
            let _ = PostThreadMessageW(id, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }
}

fn update_state<R>(f: impl FnOnce(&mut TapState) -> R) -> R {
    STATE.with(|cell| {
        let mut state = cell.get();
        let result = f(&mut state);
        cell.set(state);
        result
    })
}

fn reset() {
    STATE.with(|cell| cell.set(TapState::default()));
}

unsafe fn held(key: VIRTUAL_KEY) -> bool {
    GetAsyncKeyState(key.0 as i32) < 0
}

fn key_input(key: VIRTUAL_KEY, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: key,
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: EXTRA_INFO,
            },
        },
    }
}

/// Fail open when the foreground is elevated or cannot be inspected. A normal
/// user-mode process cannot reliably replay shortcuts into protected apps.
unsafe fn ordinary_foreground() -> bool {
    let foreground = GetForegroundWindow();
    if foreground.0.is_null() {
        return true;
    }
    let mut pid = 0;
    GetWindowThreadProcessId(foreground, Some(&mut pid));
    if pid == std::process::id() {
        return true;
    }
    let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
        return false;
    };
    let mut token = HANDLE::default();
    let result = if OpenProcessToken(process, TOKEN_QUERY, &mut token).is_ok() {
        let mut elevation = TOKEN_ELEVATION::default();
        let mut length = 0;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some((&mut elevation as *mut TOKEN_ELEVATION).cast()),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut length,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && elevation.TokenIsElevated == 0
    } else {
        false
    };
    let _ = CloseHandle(process);
    result
}
fn win_vk(key: WinKey) -> VIRTUAL_KEY {
    if key == WinKey::Left {
        VK_LWIN
    } else {
        VK_RWIN
    }
}
unsafe fn replay(key: WinKey, event: &KBDLLHOOKSTRUCT) -> u32 {
    let flags = if event.flags.contains(LLKHF_EXTENDED) {
        KEYEVENTF_EXTENDEDKEY
    } else {
        KEYBD_EVENT_FLAGS(0)
    };
    let mut second = key_input(VIRTUAL_KEY(event.vkCode as u16), flags);
    second.Anonymous.ki.wScan = event.scanCode as u16;
    let inputs = [key_input(win_vk(key), KEYEVENTF_EXTENDEDKEY), second];
    SendInput(&inputs, std::mem::size_of::<INPUT>() as i32)
}
unsafe extern "system" fn proc(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code < 0 || !ACTIVE.load(Ordering::Acquire) || l.0 == 0 {
        return CallNextHookEx(None, code, w, l);
    }
    let data = &*(l.0 as *const KBDLLHOOKSTRUCT);
    let down = matches!(w.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
    let up = matches!(w.0 as u32, WM_KEYUP | WM_SYSKEYUP);
    if !down && !up {
        return CallNextHookEx(None, code, w, l);
    }
    if data.flags.contains(LLKHF_INJECTED) {
        // Do not recursively handle our replay or take ownership of other
        // accessibility/remapping software's injected input.
        // Injected input must not cancel a physical standalone Windows tap.
        return CallNextHookEx(None, code, w, l);
    }
    let vk = VIRTUAL_KEY(data.vkCode as u16);
    let key = if vk == VK_LWIN {
        Some(WinKey::Left)
    } else if vk == VK_RWIN {
        Some(WinKey::Right)
    } else {
        None
    };
    if let Some(key) = key {
        if down {
            let pending = update_state(|s| s.pending());
            let can_defer = pending.is_some()
                || (!held(VK_CONTROL)
                    && !held(VK_SHIFT)
                    && !held(VK_MENU)
                    && (LAUNCHER_OPEN.load(Ordering::Acquire) || ordinary_foreground())
                    && TX.get().is_some_and(|tx| tx.receiver_count() > 0));
            match update_state(|s| s.down(key, can_defer)) {
                Down::Pass => {}
                Down::Hold => return LRESULT(1),
                Down::Replay(p) => {
                    let sent = replay(p, data);
                    update_state(|s| {
                        s.replayed(sent > 0);
                        s.down(key, false);
                    });
                    if sent == 2 {
                        return LRESULT(1);
                    }
                }
            }
        } else {
            match update_state(|s| s.up(key)) {
                Up::Pass => {}
                Up::Consume => return LRESULT(1),
                Up::Launch => {
                    if let Some(tx) = TX.get() {
                        let _ = tx.send(Event::WindowsKeyTap);
                    }
                    return LRESULT(1);
                }
            }
        }
    } else if let Some(pending) = update_state(|s| s.pending()) {
        if down {
            // Replay both events in order as one block. If input injection is
            // denied, do not swallow the other physical key.
            let sent = replay(pending, data);
            update_state(|s| s.replayed(sent > 0));
            if sent == 2 {
                return LRESULT(1);
            }
        }
    }
    CallNextHookEx(None, code, w, l)
}

pub fn spawn(tx: Sender<Event>) {
    let _ = TX.set(tx.clone());
    if let Err(e) = std::thread::Builder::new().name("cleandock-win-key".into()).spawn(move || unsafe {
        let mut msg = MSG::default();
        // Create the queue before publishing the thread ID.
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
        THREAD.store(GetCurrentThreadId(), Ordering::Release);
        let mut hook: Option<HHOOK> = None;
        loop {
            reset();
            // Enabling mid-hold must not interpret a repeated down/release as
            // a fresh tap. This state is sampled on the worker, not in the hook.
            if ACTIVE.load(Ordering::Acquire) {
                for (vk, key) in [(VK_LWIN, WinKey::Left), (VK_RWIN, WinKey::Right)] {
                    if held(vk) {
                        update_state(|s| s.down(key, false));
                    }
                }
            }
            if ACTIVE.load(Ordering::Acquire) && hook.is_none() {
                let module = GetModuleHandleW(None).ok().map(|h| HINSTANCE(h.0)).unwrap_or_default();
                match SetWindowsHookExW(WH_KEYBOARD_LL, Some(proc), module, 0) {
                    Ok(h) => hook = Some(h),
                    Err(e) => {
                        let _ = tx.send(Event::WindowsKeyError(format!(
                            "Windows-key remapping unavailable: {e}. Native Start remains available."
                        )));
                    }
                }
            } else if !ACTIVE.load(Ordering::Acquire) {
                if let Some(h) = hook.take() {
                    let _ = UnhookWindowsHookEx(h);
                }
            }
            // Dedicated message queue; no polling or blocking I/O in the callback.
            loop {
                if GetMessageW(&mut msg, None, 0, 0).0 <= 0 {
                    if let Some(h) = hook.take() {
                        let _ = UnhookWindowsHookEx(h);
                    }
                    THREAD.store(0, Ordering::Release);
                    return;
                }
                if msg.message == SYNC_HOOK {
                    break;
                }
                DispatchMessageW(&msg);
            }
        }
    }) {
        if let Some(tx) = TX.get() {
            let _ = tx.send(Event::WindowsKeyError(format!("Windows-key worker unavailable: {e}")));
        }
    }
}
