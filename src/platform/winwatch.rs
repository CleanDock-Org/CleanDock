//! Running-window tracking, event driven: SetWinEventHook -> debounce -> EnumWindows (Alt-Tab rules).
use crate::{bus::Event, types::*};
use std::{ffi::{c_void, OsString}, os::windows::ffi::OsStringExt, path::PathBuf, sync::{mpsc, Arc, OnceLock}, time::Duration};
use tokio::sync::broadcast::Sender;
use windows::{
    core::PWSTR,
    Win32::{
        Foundation::*,
        Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED},
        System::Threading::*,
        UI::{Accessibility::*, WindowsAndMessaging::*},
    },
};

static WAKE: OnceLock<mpsc::Sender<()>> = OnceLock::new();

pub fn spawn(bus: Sender<Event>) {
    let (tx, rx) = mpsc::channel::<()>();
    let _ = WAKE.set(tx.clone());
    std::thread::spawn(move || {
        let own = std::process::id();
        while rx.recv().is_ok() {
            while rx.recv_timeout(Duration::from_millis(40)).is_ok() {} // debounce bursts
            let _ = bus.send(Event::Windows(Arc::new(enumerate(own))));
        }
    });
    let _ = tx.send(());
    std::thread::spawn(|| unsafe {
        let events = [
            EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND,
            EVENT_OBJECT_CREATE, EVENT_OBJECT_DESTROY, EVENT_OBJECT_SHOW, EVENT_OBJECT_HIDE,
            EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED,
        ];
        for e in events {
            SetWinEventHook(e, e, None, Some(hook), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);
        }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    });
}

unsafe extern "system" fn hook(_h: HWINEVENTHOOK, _event: u32, hwnd: HWND, idobject: i32, idchild: i32, _t: u32, _ms: u32) {
    if idobject == OBJID_WINDOW.0 && idchild == 0 && !hwnd.0.is_null() {
        if let Some(w) = WAKE.get() { let _ = w.send(()); }
    }
}

struct Ctx { own: u32, out: Vec<AppWindow> }

fn enumerate(own: u32) -> Snapshot {
    let mut ctx = Ctx { own, out: Vec::new() };
    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM(&mut ctx as *mut Ctx as isize));
        Snapshot { windows: ctx.out, foreground: GetForegroundWindow().0 as isize }
    }
}

unsafe fn class_name(h: HWND) -> String {
    let mut b = [0u16; 128];
    let n = GetClassNameW(h, &mut b);
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}

unsafe fn pid_of(h: HWND) -> u32 { let mut pid = 0; GetWindowThreadProcessId(h, Some(&mut pid)); pid }

unsafe fn exe_of(pid: u32) -> Option<PathBuf> {
    let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    let r = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
    let _ = CloseHandle(h);
    r.ok()?;
    Some(PathBuf::from(OsString::from_wide(&buf[..len as usize])))
}

unsafe extern "system" fn child_proc(h: HWND, lp: LPARAM) -> BOOL {
    let (frame_pid, found) = &mut *(lp.0 as *mut (u32, u32));
    let p = pid_of(h);
    if p != *frame_pid { *found = p; return BOOL(0); }
    BOOL(1)
}

unsafe extern "system" fn enum_proc(hwnd: HWND, lp: LPARAM) -> BOOL {
    let ctx = &mut *(lp.0 as *mut Ctx);
    if !IsWindowVisible(hwnd).as_bool() { return BOOL(1); }
    let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
    let appwin = ex & WS_EX_APPWINDOW.0 != 0;
    if ex & WS_EX_TOOLWINDOW.0 != 0 && !appwin { return BOOL(1); }
    let owner = GetWindow(hwnd, GW_OWNER).unwrap_or_default();
    if !owner.0.is_null() && !appwin { return BOOL(1); }
    let mut cloaked = 0u32;
    let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut c_void, 4);
    if cloaked != 0 { return BOOL(1); }
    let len = GetWindowTextLengthW(hwnd);
    if len == 0 { return BOOL(1); }
    let class = class_name(hwnd);
    if matches!(class.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") { return BOOL(1); }
    let mut pid = pid_of(hwnd);
    if pid == ctx.own { return BOOL(1); }
    if class == "ApplicationFrameWindow" {
        // UWP: the frame is hosted by ApplicationFrameHost; the real app is a child in another process.
        let mut st = (pid, 0u32);
        let _ = EnumChildWindows(hwnd, Some(child_proc), LPARAM(&mut st as *mut _ as isize));
        if st.1 != 0 { pid = st.1; }
    }
    let Some(exe) = exe_of(pid) else { return BOOL(1) };
    let mut t = vec![0u16; len as usize + 1];
    let n = GetWindowTextW(hwnd, &mut t);
    ctx.out.push(AppWindow {
        hwnd: hwnd.0 as isize, pid, exe,
        title: String::from_utf16_lossy(&t[..n.max(0) as usize]),
        minimized: IsIconic(hwnd).as_bool(),
    });
    BOOL(1)
}
