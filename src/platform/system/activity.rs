//! Read the session's last-input tick only when the five-minute policy is due.
use std::time::Duration;
#[repr(C)]
struct LastInputInfo {
    size: u32,
    tick: u32,
}
#[link(name = "user32")]
extern "system" {
    fn GetLastInputInfo(info: *mut LastInputInfo) -> i32;
}
#[link(name = "kernel32")]
extern "system" {
    fn GetTickCount() -> u32;
}
pub(crate) fn input_idle() -> Option<Duration> {
    let mut info = LastInputInfo {
        size: std::mem::size_of::<LastInputInfo>() as u32,
        tick: 0,
    };
    // SAFETY: the documented structure is two DWORDs and writable for this call.
    // Wrapping subtraction handles the 32-bit uptime counter rollover.
    unsafe {
        if GetLastInputInfo(&mut info) == 0 {
            return None;
        }
        Some(Duration::from_millis(
            GetTickCount().wrapping_sub(info.tick) as u64,
        ))
    }
}
