//! Native Win32 popup menus (TrackPopupMenu). Modal by design, exactly like Explorer's own menus.
use crate::platform::wide;
use windows::{
    core::PCWSTR,
    Win32::{Foundation::*, UI::WindowsAndMessaging::*},
};

/// Entries with label "-" are separators. Returns the chosen action, if any.
pub fn popup<T: Clone>(owner: HWND, entries: &[(String, T)]) -> Option<T> {
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        let labels: Vec<Vec<u16>> = entries.iter().map(|(l, _)| wide(l)).collect();
        for (i, (l, _)) in entries.iter().enumerate() {
            if l == "-" {
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            } else {
                let _ = AppendMenuW(menu, MF_STRING, i + 1, PCWSTR(labels[i].as_ptr()));
            }
        }
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(owner); // required so the menu dismisses on outside click
        let cmd = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN | TPM_CENTERALIGN,
            pt.x,
            pt.y - 8,
            0,
            owner,
            None,
        );
        let _ = PostMessageW(owner, WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        let id = cmd.0 as usize;
        (id >= 1 && id <= entries.len()).then(|| entries[id - 1].1.clone())
    }
}
