use windows::Win32::{Foundation::*, Graphics::Gdi::*};

#[derive(Clone, Copy, Debug)]
pub struct Mon {
    pub work: RECT,
    pub full: RECT,
    pub primary: bool,
}

unsafe extern "system" fn cb(h: HMONITOR, _dc: HDC, _r: *mut RECT, lp: LPARAM) -> BOOL {
    let v = &mut *(lp.0 as *mut Vec<Mon>);
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if GetMonitorInfoW(h, &mut mi).as_bool() {
        v.push(Mon {
            work: mi.rcWork,
            full: mi.rcMonitor,
            primary: mi.dwFlags & 1 != 0,
        });
    }
    BOOL(1)
}

/// Work areas (physical px), primary first.
pub fn list() -> Vec<Mon> {
    let mut v: Vec<Mon> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(cb), LPARAM(&mut v as *mut _ as isize));
    }
    v.sort_by_key(|m| !m.primary);
    v
}
