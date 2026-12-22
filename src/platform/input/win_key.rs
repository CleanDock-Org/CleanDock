//! Replacement-mode Windows-key suppression and registered hotkeys.
//! The low-level hook never records or publishes other key identities. It
//! observes only the two Windows keys and whether another key was involved.
//! Standalone taps are consumed from key-down through release. Ordinary chords
//! replay their initial Windows-down and chord event through SendInput.
pub(crate) use super::global_hotkeys::status as shortcut_status;
use crate::{
    bus::Event,
    shortcuts::Shortcuts,
    win_key_state::{Down, TapState, Up, WinKey},
};
use std::{
    cell::Cell,
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        Mutex,
    },
};
use tokio::sync::broadcast::Sender;
use windows::Win32::{
    Foundation::*,
    System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId},
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

static ACTIVE: AtomicBool = AtomicBool::new(false);
static THREAD: AtomicU32 = AtomicU32::new(0);
static SHORTCUTS: Mutex<Option<Shortcuts>> = Mutex::new(None);
const SYNC_HOOK: u32 = WM_APP + 0x43;
pub(super) const EXTRA_INFO: usize = 0x43444B59;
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

/// Update the existing input worker, without reinstalling the hook or polling.
pub fn set_shortcuts(mut shortcuts: Shortcuts) {
    shortcuts.validate();
    let mut desired = SHORTCUTS.lock().unwrap_or_else(|e| e.into_inner());
    if *desired == Some(shortcuts) {
        return;
    }
    *desired = Some(shortcuts);
    drop(desired);
    let id = THREAD.load(Ordering::Acquire);
    if id != 0 {
        // SAFETY: the worker creates its message queue before publishing its ID.
        unsafe {
            let _ = PostThreadMessageW(id, SYNC_HOOK, WPARAM(0), LPARAM(0));
        }
    }
}

pub fn stop() {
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
    if code < 0 || l.0 == 0 {
        return CallNextHookEx(None, code, w, l);
    }
    let data = &*(l.0 as *const KBDLLHOOKSTRUCT);
    let down = matches!(w.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
    let up = matches!(w.0 as u32, WM_KEYUP | WM_SYSKEYUP);
    if !down && !up {
        return CallNextHookEx(None, code, w, l);
    }

    let injected = data.flags.contains(LLKHF_INJECTED);
    if injected && data.dwExtraInfo == EXTRA_INFO {
        // Only our own shortcut replay bypasses the remapper. Other injected
        // Windows-key taps are classified too, rather than leaking to Start.
        return CallNextHookEx(None, code, w, l);
    }
    let replacement = ACTIVE.load(Ordering::Acquire);
    if !replacement {
        update_state(|s| s.cancel_pending());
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
            // Never select native Start just because focus is changing, an
            // elevated app is foreground, or the custom launcher is closing.
            // Keep the low-level hook free of slow process/token queries.
            if update_state(|s| s.down(key, replacement, injected)) == Down::Hold {
                return LRESULT(1);
            }
        } else {
            let decision = update_state(|s| s.up(key, replacement));
            // After a mode switch, finish consuming the owned key release
            // before letting the worker uninstall the hook.
            if !replacement && !update_state(|s| s.has_owned_input()) {
                let _ = PostThreadMessageW(GetCurrentThreadId(), SYNC_HOOK, WPARAM(0), LPARAM(0));
            }
            match decision {
                Up::Pass => {}
                Up::Consume => return LRESULT(1),
            }
        }
    } else if replacement && down {
        if let Some(pending) = update_state(|s| s.chord(injected)) {
            // Replay only a genuine shortcut. If Windows denies SendInput
            // (for example across an integrity boundary), pass the other key
            // and still consume the swallowed Windows release.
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
    let error_tx = tx.clone();
    if let Err(e) = std::thread::Builder::new().name("desktopui-win-key".into()).spawn(move || unsafe {
        let mut msg = MSG::default();
        // Create the queue before publishing the thread ID.
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
        THREAD.store(GetCurrentThreadId(), Ordering::Release);
        let mut hook: Option<HHOOK> = None;
        let mut shortcuts = super::global_hotkeys::Registration::default();
        // Thread timer (no window) that re-tries bindings another app was holding.
        let mut retry_timer = 0usize;
        loop {
            if let Some(desired) = *SHORTCUTS.lock().unwrap_or_else(|e| e.into_inner()) {
                shortcuts.sync(desired, &tx);
            }
            if shortcuts.needs_retry() {
                if retry_timer == 0 {
                    retry_timer = SetTimer(None, 0, 30_000, None);
                }
            } else if retry_timer != 0 {
                let _ = KillTimer(None, retry_timer);
                retry_timer = 0;
            }
            if ACTIVE.load(Ordering::Acquire) && hook.is_none() {
                reset();
                // Enabling while a Windows key is already held must allow
                // its original (native) key-down to be released normally.
                for (vk, key) in [(VK_LWIN, WinKey::Left), (VK_RWIN, WinKey::Right)] {
                    if held(vk) {
                        update_state(|s| s.down(key, false, false));
                    }
                }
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
                update_state(|s| s.cancel_pending());
                // Do not uninstall mid-press: a key-up must not escape after
                // its key-down was swallowed. The callback wakes this worker
                // again as soon as that key is released.
                if !update_state(|s| s.has_owned_input()) {
                    if let Some(h) = hook.take() {
                        let _ = UnhookWindowsHookEx(h);
                    }
                    reset();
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
                if msg.message == SYNC_HOOK
                    || (msg.message == WM_TIMER && retry_timer != 0 && msg.wParam.0 == retry_timer)
                {
                    break;
                }
                if !shortcuts.dispatch(&msg, &tx) { DispatchMessageW(&msg); }
            }
        }
    }) {
        let _ = error_tx.send(Event::Notice(format!("Global shortcuts and Windows-key worker unavailable: {e}")));
    }
}
