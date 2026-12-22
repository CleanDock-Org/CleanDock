//! Single coalescing writer for ordinary preference edits. Safety-critical
//! preview/exit operations wait for the same queue, preventing stale overwrites.
//!
//! Disk protection: one coalescing queue, rolling minute/hour limits, and no
//! automatic retries. A single reserved final save is available on clean exit.
use crate::settings::Settings;
use std::{
    panic::{catch_unwind, AssertUnwindSafe},
    sync::{Arc, Condvar, Mutex, MutexGuard},
    time::{Duration, Instant},
};

const MIN_INTERVAL: Duration = Duration::from_secs(5);
const URGENT_INTERVAL: Duration = Duration::from_secs(1);
const FLUSH_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Default)]
struct State {
    pending: Option<(u64, Settings, bool)>,
    serial: u64,
    completed: u64,
    /// Outcome of the newest finished write; `flush` reads it without consuming.
    last: Option<Result<(), String>>,
    /// Unread outcome for the UI.
    report: Option<(bool, Result<(), String>)>,
    urgent: bool,
    final_flush: bool,
    final_used: bool,
    closed: bool,
}

impl State {
    fn push(&mut self, settings: Settings, announce: bool) -> u64 {
        self.serial = self.serial.saturating_add(1);
        let announce = announce || self.pending.as_ref().is_some_and(|(_, _, a)| *a);
        self.pending = Some((self.serial, settings, announce));
        self.serial
    }
}

type Shared = (Mutex<State>, Condvar);

fn lock(m: &Mutex<State>) -> MutexGuard<'_, State> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn run(shared: &Shared) {
    let (mutex, wake) = shared;
    let mut last_attempt: Option<Instant> = None;
    let mut minute = crate::write_budget::Window::new(12, Duration::from_secs(60));
    let mut hour = crate::write_budget::Window::new(120, Duration::from_secs(3600));
    loop {
        let mut s = lock(mutex);
        loop {
            if s.pending.is_none() {
                if s.closed {
                    return;
                }
                s = wake.wait(s).unwrap_or_else(|e| e.into_inner());
                continue;
            }
            let now = Instant::now();
            let spacing = if s.urgent {
                URGENT_INTERVAL
            } else {
                MIN_INTERVAL
            };
            let interval = last_attempt.map_or(Duration::ZERO, |at| {
                spacing.saturating_sub(now.saturating_duration_since(at))
            });
            let delay = interval.max(minute.delay(now)).max(hour.delay(now));
            if delay.is_zero() {
                let _ = minute.take(now);
                let _ = hour.take(now);
                break;
            }
            if s.final_flush && !s.final_used {
                s.final_used = true;
                break;
            }
            // A dropped writer never bypasses limits.
            if s.closed {
                return;
            }
            // Newer edits replace the pending one while we wait.
            s = wake
                .wait_timeout(s, delay)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        let Some((id, settings, announce)) = s.pending.take() else {
            continue;
        };
        s.urgent = false;
        s.final_flush = false;
        last_attempt = Some(Instant::now());
        drop(s);

        // A panic in `save` must not kill the writer and stall every later edit.
        let result = catch_unwind(AssertUnwindSafe(|| {
            settings.save().map_err(|e| e.to_string())
        }))
        .unwrap_or_else(|_| Err("Settings save panicked".into()));

        let mut s = lock(mutex);
        let announce = announce || s.report.as_ref().is_some_and(|(a, _)| *a);
        s.completed = id;
        s.last = Some(result.clone());
        s.report = Some((announce, result));
        wake.notify_all();
    }
}

/// Waits until write `id` has finished, or the timeout passes.
fn wait_for<'a>(wake: &Condvar, s: MutexGuard<'a, State>, id: u64) -> MutexGuard<'a, State> {
    wake.wait_timeout_while(s, FLUSH_TIMEOUT, |s| s.completed < id)
        .unwrap_or_else(|e| e.into_inner())
        .0
}

pub(crate) struct Writer {
    state: Arc<Shared>,
}

impl Writer {
    pub(crate) fn new() -> Self {
        let state = Arc::new(Shared::default());
        let worker = state.clone();
        std::thread::spawn(move || run(&worker));
        Self { state }
    }

    pub(crate) fn queue(&self, settings: Settings, announce: bool) -> u64 {
        let id = lock(&self.state.0).push(settings, announce);
        self.state.1.notify_all();
        id
    }

    pub(crate) fn pending(&self) -> bool {
        let s = lock(&self.state.0);
        s.serial > s.completed
    }

    pub(crate) fn take_result(&self) -> Option<(bool, Result<(), String>)> {
        lock(&self.state.0).report.take()
    }

    pub(crate) fn flush(&self, settings: Settings) -> Result<(), String> {
        self.flush_inner(settings, false)
    }

    pub(crate) fn flush_final(&self, settings: Settings) -> Result<(), String> {
        self.flush_inner(settings, true)
    }

    fn flush_inner(&self, settings: Settings, final_exit: bool) -> Result<(), String> {
        let (mutex, wake) = &*self.state;
        let mut s = lock(mutex);
        let id = s.push(settings, false);
        s.urgent = true;
        s.final_flush = final_exit;
        wake.notify_all();
        let s = wait_for(wake, s, id);
        if s.completed < id {
            return Err(
                "Settings save is deferred or still running; the latest edit remains queued".into(),
            );
        }
        s.last
            .clone()
            .unwrap_or_else(|| Err("Settings write result is missing".into()))
    }
}

impl Drop for Writer {
    /// Gives the last queued edit a bounded chance to reach disk before exit.
    fn drop(&mut self) {
        let (mutex, wake) = &*self.state;
        let mut s = lock(mutex);
        s.closed = true;
        wake.notify_all();
        let id = s.serial;
        drop(wait_for(wake, s, id));
    }
}
