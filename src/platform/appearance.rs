//! Window chrome the way real docks do it: tool-window + no-activate + topmost, DWM blur-behind on the panel
//! region only, and a window region so transparent areas don't eat desktop clicks.
use windows::Win32::{Foundation::*, Graphics::{Dwm::*, Gdi::*}, UI::WindowsAndMessaging::*};

pub fn style_window(hwnd: HWND) {
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | WS_EX_TOOLWINDOW.0 as isize | WS_EX_NOACTIVATE.0 as isize);
    }
}

pub fn place(hwnd: HWND, x: i32, y: i32, w: i32, h: i32) {
    unsafe { let _ = SetWindowPos(hwnd, HWND_TOPMOST, x, y, w, h, SWP_NOACTIVATE); }
}

/// Blur only the (rounded) dock panel. Rect is in window-client pixels.
pub fn set_blur(hwnd: HWND, l: i32, t: i32, r: i32, b: i32, radius: i32) {
    unsafe {
        let rgn = CreateRoundRectRgn(l, t, r, b, radius * 2, radius * 2);
        let bb = DWM_BLURBEHIND {
            dwFlags: DWM_BB_ENABLE | DWM_BB_BLURREGION,
            fEnable: true.into(),
            hRgnBlur: rgn,
            fTransitionOnMaximized: false.into(),
        };
        let _ = DwmEnableBlurBehindWindow(hwnd, &bb);
        let _ = DeleteObject(HGDIOBJ(rgn.0));
    }
}

/// Only this rectangle (window px) receives mouse input; everything else clicks through to the desktop.
pub fn set_hit_region(hwnd: HWND, l: i32, t: i32, r: i32, b: i32) {
    unsafe {
        let rgn = CreateRectRgn(l, t, r, b);
        SetWindowRgn(hwnd, rgn, true); // system takes ownership of rgn
    }
}
