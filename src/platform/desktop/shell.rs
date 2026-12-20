//! Launching, activating and closing windows; Explorer integration through ShellExecute.
use crate::platform::wide;
use std::{
    ffi::c_void,
    path::{Path, PathBuf},
};
use windows::{
    core::{w, Interface, PCWSTR},
    Win32::{
        Foundation::*,
        System::Com::*,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
};

fn hw(h: isize) -> HWND {
    HWND(h as *mut c_void)
}

pub fn launch_elevated(path: &Path, args: &str) -> anyhow::Result<()> {
    let p = wide(path);
    let a = wide(args);
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("runas"),
            PCWSTR(p.as_ptr()),
            if args.is_empty() {
                PCWSTR::null()
            } else {
                PCWSTR(a.as_ptr())
            },
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    anyhow::ensure!(
        result.0 as isize > 32,
        "Administrator launch cancelled or denied."
    );
    Ok(())
}

pub fn open_uri(uri: &str) {
    let u = wide(uri);
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(u.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

/// Check the actual HWND owner, not the executable identity of a UWP frame's
/// child. A stale title is rejected too, rather than closing the wrong tab/window.
pub fn window_matches(window: &crate::types::AppWindow) -> bool {
    let hwnd = hw(window.hwnd);
    unsafe {
        let mut owner = 0;
        IsWindow(hwnd).as_bool()
            && window.owner_pid != 0
            && window.owner_thread != 0
            && GetWindowThreadProcessId(hwnd, Some(&mut owner)) == window.owner_thread
            && owner == window.owner_pid
            && super::winwatch::window_title(hwnd).as_deref() == Some(window.title.as_str())
    }
}

pub fn activate_window(window: &crate::types::AppWindow) {
    if window_matches(window) {
        activate(window.hwnd);
    } else {
        super::winwatch::refresh();
    }
}
pub fn minimize_window(window: &crate::types::AppWindow) {
    if window_matches(window) {
        minimize(window.hwnd);
    } else {
        super::winwatch::refresh();
    }
}
pub fn close_window(window: &crate::types::AppWindow) {
    if window_matches(window) {
        close(window.hwnd);
    } else {
        super::winwatch::refresh();
    }
}

pub fn activate(hwnd: isize) {
    unsafe {
        let h = hw(hwnd);
        if IsIconic(h).as_bool() {
            let _ = ShowWindow(h, SW_RESTORE);
        }
        if !SetForegroundWindow(h).as_bool() {
            SwitchToThisWindow(h, true);
        }
    }
}

pub fn minimize(hwnd: isize) {
    unsafe {
        let _ = ShowWindow(hw(hwnd), SW_MINIMIZE);
    }
}

pub fn close(hwnd: isize) {
    unsafe {
        let _ = PostMessageW(hw(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}

pub fn show_in_folder(path: &Path) {
    use std::os::windows::process::CommandExt;
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    // raw_arg: Rust would otherwise quote the whole `/select,<path>` argument,
    // which Explorer does not parse as a select request when the path has spaces.
    let _ = std::process::Command::new(PathBuf::from(root).join("explorer.exe"))
        .raw_arg(format!("/select,\"{}\"", path.display()))
        .spawn();
}

pub fn properties(path: &Path) {
    let p = wide(path);
    unsafe {
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_INVOKEIDLIST,
            lpVerb: w!("properties"),
            lpFile: PCWSTR(p.as_ptr()),
            nShow: SW_SHOW.0,
            ..Default::default()
        };
        let _ = ShellExecuteExW(&mut info);
    }
}

/// Resolve a .lnk to its target (so dropped shortcuts match running exe paths).
pub fn resolve_lnk(lnk: &Path) -> Option<(PathBuf, String)> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let file: IPersistFile = link.cast().ok()?;
        let w = wide(lnk);
        file.Load(PCWSTR(w.as_ptr()), STGM_READ).ok()?;
        let mut buf = [0u16; 1024];
        link.GetPath(&mut buf, std::ptr::null_mut(), 0).ok()?;
        let n = buf.iter().position(|&c| c == 0).unwrap_or(0);
        if n == 0 {
            return None;
        }
        let target = PathBuf::from(String::from_utf16_lossy(&buf[..n]));
        let mut ab = [0u16; 1024];
        let _ = link.GetArguments(&mut ab);
        let an = ab.iter().position(|&c| c == 0).unwrap_or(0);
        Some((target, String::from_utf16_lossy(&ab[..an])))
    }
}

// Explicit user shortcuts to native shell surfaces. No shell hooks or keyboard monitoring.
pub fn shortcut(keys: &[u16]) -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    let event = |key, flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(key),
                dwFlags: flags,
                dwExtraInfo: super::win_key::EXTRA_INFO,
                ..Default::default()
            },
        },
    };
    let mut inputs: Vec<INPUT> = keys
        .iter()
        .map(|&k| event(k, KEYBD_EVENT_FLAGS(0)))
        .collect();
    inputs.extend(keys.iter().rev().map(|&k| event(k, KEYEVENTF_KEYUP)));
    unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) as usize == inputs.len() }
}
