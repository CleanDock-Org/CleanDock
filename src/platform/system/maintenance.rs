//! Cooperatively shut down the running dock before installer maintenance.
//! No process-name kills. The same-session event carries no executable data.
use anyhow::{Context, Result};
use std::{
    sync::atomic::{AtomicIsize, Ordering},
    time::Duration,
};
use windows::{
    core::w,
    Win32::{Foundation::*, System::Threading::*},
};
// Keep the pre-rebrand event identity so setup can safely stop older builds.
static EVENT: AtomicIsize = AtomicIsize::new(0);

pub fn register() -> Result<()> {
    unsafe {
        let event = CreateEventW(None, true, false, w!("Local\\CleanDock.Maintenance"))?;
        EVENT.store(event.0 as isize, Ordering::Release);
    }
    Ok(())
}
pub fn requested() -> bool {
    let raw = EVENT.load(Ordering::Acquire);
    raw != 0 && unsafe { WaitForSingleObject(HANDLE(raw as *mut _), 0) == WAIT_OBJECT_0 }
}
pub fn prepare() -> Result<()> {
    if !super::single_instance() {
        if let Ok(event) = unsafe {
            OpenEventW(
                EVENT_MODIFY_STATE,
                false,
                w!("Local\\CleanDock.Maintenance"),
            )
        } {
            let set = unsafe { SetEvent(event) };
            let _ = unsafe { CloseHandle(event) };
            set.context("Request graceful shutdown")?;
        }
        // Older builds do not have the maintenance event. In that case the
        // installer waits briefly for the user to quit them, then aborts.
        for _ in 0..160 {
            std::thread::sleep(Duration::from_millis(125));
            if super::single_instance() {
                return super::taskbar::restore_with_retry(3);
            }
        }
        anyhow::bail!("DesktopUI is still running. Quit it from the dock menu and try again.");
    }
    super::taskbar::restore_with_retry(3)
}
