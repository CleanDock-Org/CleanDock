//! System-wide shortcut registration on the existing Windows input message
//! thread. Windows delivers only registered shortcuts, not typed text.
use crate::{
    bus::Event,
    shortcuts::{Shortcut, ShortcutAction, Shortcuts},
};
use tokio::sync::broadcast::Sender;
use windows::Win32::{
    Foundation::{BOOL, HWND},
    UI::WindowsAndMessaging::{MSG, WM_HOTKEY},
};

// Winuser.h: NULL HWND associates hotkeys with the calling thread.
#[link(name = "user32")]
extern "system" {
    #[link_name = "RegisterHotKey"]
    fn register(hwnd: HWND, id: i32, modifiers: u32, key: u32) -> BOOL;
    #[link_name = "UnregisterHotKey"]
    fn unregister(hwnd: HWND, id: i32) -> BOOL;
}
const BASE: i32 = 0x4300;
const NO_REPEAT: u32 = 0x4000;
// Two bits per binding: 0 disabled/pending, 1 registered, 2 unavailable.
static STATUS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
pub(crate) fn status(action: ShortcutAction) -> u32 {
    (STATUS.load(std::sync::atomic::Ordering::Acquire) >> (2 * action as u32)) & 3
}

#[derive(Default)]
pub(super) struct Registration {
    desired: Option<Shortcuts>,
    active: [Option<Shortcut>; 4],
    /// A binding could not be registered (usually another app holds it); retry later.
    failed: bool,
}
impl Registration {
    /// Only called on the thread that owns the registered IDs.
    pub(super) fn sync(&mut self, desired: Shortcuts, tx: &Sender<Event>) {
        let changed = self.desired != Some(desired);
        if !changed && !self.failed {
            return;
        }
        if changed {
            self.clear();
            self.desired = Some(desired);
        }
        self.failed = false;
        if !desired.enabled {
            return;
        }
        for (i, action) in ShortcutAction::ALL.into_iter().enumerate() {
            let Some(binding) = desired.get(action).filter(|b| b.valid()) else {
                continue;
            };
            if self.active[i] == Some(binding) {
                continue;
            }
            // SAFETY: documented thread-local registration, bounded IDs and
            // validated virtual-key/modifier values; clear unregisters each ID.
            let ok = unsafe {
                register(
                    HWND::default(),
                    BASE + i as i32,
                    binding.modifier.flags() | NO_REPEAT,
                    u32::from(binding.key),
                )
                .as_bool()
            };
            STATUS.fetch_or(
                (if ok { 1 } else { 2 }) << (i * 2),
                std::sync::atomic::Ordering::Release,
            );
            if ok {
                self.active[i] = Some(binding);
            } else {
                self.failed = true;
                // Tell the user once per settings change, not on every retry.
                if changed {
                    let _ = tx.send(Event::Notice(format!(
                        "{} shortcut ({}) unavailable. Choose another in General → Keyboard Shortcuts.",
                        action.label(),
                        binding.label()
                    )));
                }
            }
        }
    }

    /// True while some enabled binding is not registered and should be retried.
    pub(super) fn needs_retry(&self) -> bool {
        self.failed
    }

    pub(super) fn dispatch(&self, msg: &MSG, tx: &Sender<Event>) -> bool {
        if msg.message != WM_HOTKEY {
            return false;
        }
        let id = msg.wParam.0;
        let Some(i) = id
            .checked_sub(BASE as usize)
            .filter(|i| *i < self.active.len())
        else {
            return false;
        };
        // Ignore queued messages from a previous binding after a settings change.
        if let Some(binding) = self.active[i] {
            let bits = msg.lParam.0 as u32;
            if (bits & 0x000f) == binding.modifier.flags() && (bits >> 16) == u32::from(binding.key)
            {
                let _ = tx.send(Event::Shortcut(ShortcutAction::ALL[i]));
            }
        }
        true
    }

    fn clear(&mut self) {
        STATUS.store(0, std::sync::atomic::Ordering::Release);
        for (i, active) in self.active.iter_mut().enumerate() {
            if active.take().is_some() {
                // SAFETY: the same owning thread releases its registered IDs.
                unsafe {
                    let _ = unregister(HWND::default(), BASE + i as i32);
                }
            }
        }
    }
}
impl Drop for Registration {
    fn drop(&mut self) {
        self.clear();
    }
}
