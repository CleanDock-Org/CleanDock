//! Window chrome the way real docks do it: tool-window + no-activate + topmost, DWM blur-behind on the panel
//! region only, and a window region so transparent areas don't eat desktop clicks.
use windows::Win32::{Foundation::*, Graphics::Gdi::*, UI::WindowsAndMessaging::*};

pub fn style_window(hwnd: HWND) {
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(
            hwnd,
            GWL_EXSTYLE,
            ex | WS_EX_TOOLWINDOW.0 as isize | WS_EX_NOACTIVATE.0 as isize,
        );
    }
}

pub fn place(hwnd: HWND, x: i32, y: i32, w: i32, h: i32) -> bool {
    unsafe { SetWindowPos(hwnd, HWND_TOPMOST, x, y, w, h, SWP_NOACTIVATE).is_ok() }
}

pub fn cursor_position() -> Option<(i32, i32)> {
    let mut pt = POINT::default();
    unsafe { GetCursorPos(&mut pt) }.ok().map(|_| (pt.x, pt.y))
}

pub fn keep_topmost(hwnd: HWND) {
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}
pub fn set_interactive(hwnd: HWND, active: bool) {
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let style = if active {
            ex & !(WS_EX_NOACTIVATE.0 as isize)
        } else {
            ex | WS_EX_NOACTIVATE.0 as isize
        };
        if style != ex {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style);
        }
        if active {
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

pub fn set_hit_regions(hwnd: HWND, rects: &[(i32, i32, i32, i32)]) -> bool {
    unsafe {
        let out = CreateRectRgn(0, 0, 0, 0);
        if out.0.is_null() {
            return false;
        }
        for &(l, t, r, b) in rects {
            if r <= l || b <= t {
                continue;
            }
            let part = CreateRectRgn(l, t, r, b);
            if part.0.is_null() {
                let _ = DeleteObject(HGDIOBJ(out.0));
                return false;
            }
            let ok = CombineRgn(out, out, part, RGN_OR).0 != 0;
            let _ = DeleteObject(HGDIOBJ(part.0));
            if !ok {
                let _ = DeleteObject(HGDIOBJ(out.0));
                return false;
            }
        }
        if SetWindowRgn(hwnd, out, true) == 0 {
            let _ = DeleteObject(HGDIOBJ(out.0));
            false
        } else {
            true
        }
    }
}

/// Remember the app which had focus before a global launcher tap.
pub fn foreground_window() -> Option<isize> {
    let hwnd = unsafe { GetForegroundWindow() };
    (!hwnd.0.is_null()).then_some(hwnd.0 as isize)
}

/// Only restore focus if the dock still owns it; never steal focus from
/// an app the user has subsequently clicked or launched.
pub fn restore_foreground(dock: HWND, previous: isize) {
    unsafe {
        let target = HWND(previous as *mut std::ffi::c_void);
        if target != dock && GetForegroundWindow() == dock && IsWindow(target).as_bool() {
            let _ = SetForegroundWindow(target);
        }
    }
}
