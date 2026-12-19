//! Window chrome the way real docks do it: tool-window + no-activate + topmost, DWM blur-behind on the panel
//! region only, and a window region so transparent areas don't eat desktop clicks.
use crate::geometry::HitRegion;
use windows::{
    core::PWSTR,
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::Threading::{
            OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
            PROCESS_QUERY_LIMITED_INFORMATION,
        },
        UI::WindowsAndMessaging::*,
    },
};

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

pub fn set_hit_regions(hwnd: HWND, rects: &[HitRegion]) -> bool {
    unsafe {
        let out = CreateRectRgn(0, 0, 0, 0);
        if out.0.is_null() {
            return false;
        }
        for region in rects {
            let (l, t, r, b) = region.bounds;
            if !region.is_positive() {
                continue;
            }
            let diameter = region.diameter.clamp(0, (r - l).min(b - t));
            let part = if diameter > 0 {
                CreateRoundRectRgn(l, t, r, b, diameter, diameter)
            } else {
                CreateRectRgn(l, t, r, b)
            };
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

/// Shell surfaces are not real return-to-app targets. In particular, restoring
/// the native Start host on the second Win tap can bring Windows Start back
/// even though the keyboard hook consumed both taps.
unsafe fn native_start_surface(hwnd: HWND) -> bool {
    let root = GetAncestor(hwnd, GA_ROOT);
    let root = if root.0.is_null() { hwnd } else { root };
    let mut class = [0u16; 128];
    let n = GetClassNameW(root, &mut class);
    if n > 0
        && matches!(
            String::from_utf16_lossy(&class[..n as usize]).as_str(),
            "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "Start"
        )
    {
        return true;
    }

    let mut pid = 0;
    GetWindowThreadProcessId(root, Some(&mut pid));
    if pid == 0 {
        return false;
    }
    let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
        return false;
    };
    let mut path = vec![0u16; 32768];
    let mut len = path.len() as u32;
    let result = QueryFullProcessImageNameW(
        process,
        PROCESS_NAME_WIN32,
        PWSTR(path.as_mut_ptr()),
        &mut len,
    );
    let _ = CloseHandle(process);
    if result.is_err() || len == 0 || len as usize > path.len() {
        return false;
    }
    let path = String::from_utf16_lossy(&path[..len as usize]);
    let executable = path.rsplit(['\\', '/']).next().unwrap_or_default();
    matches!(
        executable.to_ascii_lowercase().as_str(),
        "startmenuexperiencehost.exe" | "searchhost.exe" | "searchapp.exe"
    )
}

/// Remember the app which had focus before a global launcher tap, without
/// saving native Start or taskbar windows as a return target.
pub fn foreground_window() -> Option<isize> {
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.0.is_null() || unsafe { native_start_surface(hwnd) } {
        None
    } else {
        Some(hwnd.0 as isize)
    }
}

/// Only restore focus if the dock still owns it; never steal focus from
/// an app the user has subsequently clicked or reopen a native Start surface.
pub fn restore_foreground(dock: HWND, previous: isize) {
    unsafe {
        let target = HWND(previous as *mut std::ffi::c_void);
        if target != dock
            && GetForegroundWindow() == dock
            && IsWindow(target).as_bool()
            && !native_start_surface(target)
        {
            let _ = SetForegroundWindow(target);
        }
    }
}
