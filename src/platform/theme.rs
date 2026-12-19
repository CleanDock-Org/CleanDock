//! Light/dark theme: registry change notification (read-only), no polling.
//!
//! * **No missed changes.** The old loop read the value and *then* armed the
//!   one-shot registry notification, so a change landing between the two was lost
//!   until the next unrelated change. Now the notification is armed first, then
//!   the value is read, so any write after the arm re-signals.
//! * **Stoppable.** The notification is event-based (`RegNotifyChangeKeyValue`
//!   async mode + `WaitForMultipleObjects`), so [`ThemeWatcher::stop`] ends the
//!   thread immediately instead of leaving it blocked forever.
//! * **Quiet.** Only publishes when the theme actually changes. The Personalize
//!   key holds other settings (transparency, accent-on-surfaces, …) that also
//!   fire notifications; those no longer produce duplicate `Theme` events. A
//!   short debounce lets Windows finish writing both the Apps and System values.
//! * **Self-healing.** If the key can't be opened or is deleted/recreated, it
//!   publishes the light default once (as before), then retries every 30s.
//! * **No leaks.** Registry keys and event handles are RAII-owned.
//! * Can follow either the *apps* theme (default, as before) or the *system*
//!   (taskbar / Start / shell) theme; a dock arguably wants the latter. See
//!   [`spawn_with`].
//!
//! `spawn(bus)` returns the watcher so the app can stop it on shutdown.
//! `read()` continues to follow the Windows apps theme.
//!
//! `windows` features: `Win32_Foundation`, `Win32_System_Registry`,
//! `Win32_System_Threading`.
use crate::bus::Event;
use std::{ffi::c_void, mem::size_of, sync::Arc, thread::JoinHandle};
use tokio::sync::broadcast::Sender;
use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::*,
        System::{Registry::*, Threading::*},
    },
};

/// Wait this long after a notification so related writes land before we read.
const DEBOUNCE_MS: u32 = 75;
/// Retry delay when the key can't be opened or watched.
const RETRY_MS: u32 = 30_000;

fn personalize_key() -> PCWSTR {
    w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize")
}

/// Which Windows setting counts as "the theme".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// `AppsUseLightTheme`: what apps should use (the original behavior).
    Apps,
    /// `SystemUsesLightTheme`: the taskbar, Start and other shell surfaces.
    #[allow(dead_code)] // Optional shell-theme source; the dock currently follows apps.
    System,
}

impl Source {
    fn value_name(self) -> PCWSTR {
        match self {
            Source::Apps => w!("AppsUseLightTheme"),
            Source::System => w!("SystemUsesLightTheme"),
        }
    }
}

// ───────────────────────────── registry helpers ─────────────────────────────

fn read_dword(root: HKEY, subkey: PCWSTR, name: PCWSTR) -> Option<u32> {
    let mut value = 0u32;
    let mut size = size_of::<u32>() as u32;
    let result = unsafe {
        RegGetValueW(
            root,
            subkey,
            name,
            RRF_RT_REG_DWORD,
            None,
            Some(&mut value as *mut u32 as *mut c_void),
            Some(&mut size),
        )
    };
    (result == ERROR_SUCCESS).then_some(value)
}

/// One-shot read of the apps theme: `Some(true)` = light, `None` if unreadable.
pub fn read() -> Option<bool> {
    read_source(Source::Apps)
}

pub fn read_source(source: Source) -> Option<bool> {
    read_dword(HKEY_CURRENT_USER, personalize_key(), source.value_name()).map(|v| v != 0)
}

/// An open registry key, closed on drop.
struct Key(HKEY);

impl Key {
    fn open() -> Option<Self> {
        let mut key = HKEY::default();
        let result = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                personalize_key(),
                0,
                KEY_NOTIFY | KEY_READ,
                &mut key,
            )
        };
        if result == ERROR_SUCCESS {
            Some(Self(key))
        } else {
            None
        }
    }

    fn read(&self, source: Source) -> Option<bool> {
        read_dword(self.0, w!(""), source.value_name()).map(|v| v != 0)
    }

    /// Arms a one-shot notification that signals `event` on the next value change.
    fn arm(&self, event: &OwnedEvent) -> bool {
        let result = unsafe {
            RegNotifyChangeKeyValue(self.0, false, REG_NOTIFY_CHANGE_LAST_SET, event.0, true)
        };
        result == ERROR_SUCCESS
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

// ───────────────────────────── event helper ─────────────────────────────

struct OwnedEvent(HANDLE);

// A Win32 event handle is just a kernel object reference; any thread may wait
// on, signal or close it.
unsafe impl Send for OwnedEvent {}
unsafe impl Sync for OwnedEvent {}

impl OwnedEvent {
    fn new(manual_reset: bool) -> Option<Self> {
        unsafe { CreateEventW(None, manual_reset, false, PCWSTR::null()) }
            .ok()
            .map(Self)
    }

    fn signal(&self) {
        unsafe {
            let _ = SetEvent(self.0);
        }
    }
}

impl Drop for OwnedEvent {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

enum Wake {
    Changed,
    Stop,
    Failed,
}

fn wait_for_change(notify: &OwnedEvent, stop: &OwnedEvent) -> Wake {
    let result = unsafe { WaitForMultipleObjects(&[stop.0, notify.0], false, INFINITE) };
    match result.0.wrapping_sub(WAIT_OBJECT_0.0) {
        0 => Wake::Stop,
        1 => Wake::Changed,
        _ => Wake::Failed,
    }
}

/// Sleeps up to `ms`, returning `true` early if `stop` is signalled.
fn stopped_within(stop: &OwnedEvent, ms: u32) -> bool {
    unsafe { WaitForSingleObject(stop.0, ms) == WAIT_OBJECT_0 }
}

// ───────────────────────────── watcher ─────────────────────────────

/// Handle to a running watcher. Retain this handle for the application's
/// lifetime and call [`stop`](Self::stop) for a clean shutdown.
pub struct ThemeWatcher {
    stop: Arc<OwnedEvent>,
    thread: Option<JoinHandle<()>>,
}

impl ThemeWatcher {
    /// Signals the thread and waits for it to exit.
    pub fn stop(mut self) {
        self.stop.signal();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Follows the apps theme and returns a handle for orderly shutdown.
pub fn spawn(bus: Sender<Event>) -> Option<ThemeWatcher> {
    spawn_with(bus, Source::Apps)
}

/// Starts a watcher for the chosen [`Source`]. Publishes `Event::Theme` once at
/// startup and then on every real change.
pub fn spawn_with(bus: Sender<Event>, source: Source) -> Option<ThemeWatcher> {
    let stop = Arc::new(OwnedEvent::new(true)?); // manual reset: stays signalled
    let thread = {
        let stop = stop.clone();
        std::thread::Builder::new()
            .name("theme-watch".into())
            .spawn(move || watch(bus, source, &stop))
            .ok()?
    };
    Some(ThemeWatcher {
        stop,
        thread: Some(thread),
    })
}

/// Publishes `light` if it differs from the last value that went out.
fn publish(bus: &Sender<Event>, last: &mut Option<bool>, light: bool) {
    if *last != Some(light) && bus.send(Event::Theme { light }).is_ok() {
        *last = Some(light); // a failed send keeps the old baseline, so we retry
    }
}

fn watch(bus: Sender<Event>, source: Source, stop: &OwnedEvent) {
    let Some(notify) = OwnedEvent::new(false) else {
        return;
    }; // auto-reset
    let mut last: Option<bool> = None;

    loop {
        match Key::open() {
            Some(key) => loop {
                // Arm BEFORE reading: a write after this point re-signals
                // `notify`, so no change can slip between read and wait.
                if !key.arm(&notify) {
                    break; // key deleted or invalidated: reopen
                }
                // Missing value (very old Windows) means the light default.
                publish(&bus, &mut last, key.read(source).unwrap_or(true));

                match wait_for_change(&notify, stop) {
                    Wake::Changed => {
                        if stopped_within(stop, DEBOUNCE_MS) {
                            return;
                        }
                    }
                    Wake::Stop => return,
                    Wake::Failed => break,
                }
            },
            // Can't open the key at all: behave like before (default light), once.
            None => publish(&bus, &mut last, true),
        }
        if stopped_within(stop, RETRY_MS) {
            return;
        }
    }
}

// ───────────────────────────── tests ─────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn channel() -> (Sender<Event>, tokio::sync::broadcast::Receiver<Event>) {
        tokio::sync::broadcast::channel(16)
    }

    fn next_theme(rx: &mut tokio::sync::broadcast::Receiver<Event>) -> Option<bool> {
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if let Ok(Event::Theme { light }) = rx.try_recv() {
                return Some(light);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        None
    }

    #[test]
    fn value_names() {
        unsafe {
            assert_eq!(
                Source::Apps.value_name().to_string().unwrap(),
                "AppsUseLightTheme"
            );
            assert_eq!(
                Source::System.value_name().to_string().unwrap(),
                "SystemUsesLightTheme"
            );
        }
    }

    #[test]
    fn publish_skips_duplicates_and_retries_failed_sends() {
        let (tx, mut rx) = channel();
        let mut last = None;
        publish(&tx, &mut last, true);
        publish(&tx, &mut last, true); // duplicate: dropped
        publish(&tx, &mut last, false);
        assert!(matches!(rx.try_recv(), Ok(Event::Theme { light: true })));
        assert!(matches!(rx.try_recv(), Ok(Event::Theme { light: false })));
        assert!(rx.try_recv().is_err());

        // With no receivers the send fails, so the baseline must not advance.
        drop(rx);
        let mut last = None;
        publish(&tx, &mut last, true);
        assert_eq!(last, None);
    }

    #[test]
    fn stop_event_is_observed_and_idle_wait_times_out() {
        let stop = OwnedEvent::new(true).unwrap();
        assert!(!stopped_within(&stop, 10));
        stop.signal();
        assert!(stopped_within(&stop, 10));
        assert!(stopped_within(&stop, 10)); // manual reset: stays signalled
    }

    #[test]
    fn watcher_publishes_current_theme_and_stops_promptly() {
        let (tx, mut rx) = channel();
        let watcher = spawn_with(tx, Source::Apps).expect("watcher should start");

        // The first event is the current setting (light by default if unreadable).
        let first = next_theme(&mut rx).expect("initial theme event");
        assert_eq!(first, read().unwrap_or(true));

        let started = Instant::now();
        watcher.stop();
        assert!(started.elapsed() < Duration::from_secs(2));
    }
}
