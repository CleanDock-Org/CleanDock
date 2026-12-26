//! Low-frequency local watchdog; user input inactivity is not a UI freeze.
use std::{
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    time::{Duration, Instant},
};
static COMPLETE: AtomicU64 = AtomicU64::new(0);
static RECOVER: AtomicBool = AtomicBool::new(false);
static MISSED: AtomicU64 = AtomicU64::new(0);
static EXIT_ALLOWED: AtomicBool = AtomicBool::new(false);
static STARTED: AtomicBool = AtomicBool::new(false);
static MODAL: AtomicU64 = AtomicU64::new(0);
pub(crate) struct Modal;
pub(crate) fn modal() -> Modal {
    MODAL.fetch_add(1, Ordering::AcqRel);
    Modal
}
impl Drop for Modal {
    fn drop(&mut self) {
        MODAL.fetch_sub(1, Ordering::AcqRel);
        completed();
    }
}

pub(crate) fn completed() {
    COMPLETE.fetch_add(1, Ordering::Relaxed);
}
pub(crate) fn take_recovery() -> bool {
    RECOVER.swap(false, Ordering::AcqRel)
}
pub(crate) fn missed() -> u64 {
    MISSED.load(Ordering::Relaxed)
}
pub(crate) fn allow_exit(allowed: bool) {
    EXIT_ALLOWED.store(allowed, Ordering::Release);
}
pub(crate) fn start(ctx: eframe::egui::Context) {
    if STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    std::thread::spawn(move || {
        let interval = crate::performance::CHECK_INTERVAL;
        let mut previous = COMPLETE.load(Ordering::Relaxed);
        let mut missed = 0u64;
        loop {
            let before = Instant::now();
            std::thread::sleep(interval);
            let current = COMPLETE.load(Ordering::Acquire);
            // Long scheduling gaps (such as sleep) are not evidence of a freeze.
            if MODAL.load(Ordering::Acquire) > 0
                || before.elapsed() > interval + Duration::from_secs(30)
                || current != previous
            {
                missed = 0;
            } else {
                missed = missed.saturating_add(1);
            }
            previous = current;
            MISSED.store(missed, Ordering::Release);
            if missed >= 1 {
                RECOVER.store(true, Ordering::Release);
                ctx.request_repaint();
            }
            // Optional exit is limited to DesktopUI itself. The native taskbar
            // journal and existing out-of-process watcher own restoration.
            // Never terminate Explorer, another application or a worker thread.
            if missed >= 2 && EXIT_ALLOWED.load(Ordering::Acquire) {
                tracing::warn!("DesktopUI UI did not complete a frame for two health samples; exiting for recovery");
                std::process::exit(70);
            }
        }
    });
}
