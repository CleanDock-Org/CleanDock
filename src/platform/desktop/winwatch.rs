// ============================================================
// CleanDock - Advanced Windows Window Watcher
//
// Responsibilities:
// - Monitor Windows application-window events.
// - Debounce event bursts.
// - Enumerate windows using Windows Alt-Tab conventions.
// - Detect UWP / packaged application processes.
// - Filter hidden, cloaked, shell and tool windows.
// - Publish snapshots through the application event bus.
// ============================================================

use crate::{bus::Event, types::*};

use std::{
    collections::{HashMap, HashSet},
    ffi::{c_void, OsString},
    os::windows::ffi::OsStringExt,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, OnceLock,
    },
    time::{Duration, Instant},
};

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

// ============================================================
// GLOBAL EVENT SIGNAL
// ============================================================

static WAKE: OnceLock<mpsc::SyncSender<()>> = OnceLock::new();
static RESCAN: AtomicBool = AtomicBool::new(false);

const DEBOUNCE_MS: u64 = 45;
const PROCESS_PATH_BUFFER: usize = 32_768;

// ============================================================
// PUBLIC ENTRY POINT
// ============================================================

/// Starts the Windows window-monitoring system.
///
/// This creates:
/// 1. A worker thread for snapshot enumeration.
/// 2. A WinEventHook message-loop thread.
///
/// Window events are debounced before snapshots are published.
pub fn refresh() {
    RESCAN.store(true, Ordering::Release);
    if let Some(sender) = WAKE.get() {
        let _ = sender.try_send(());
    }
}

pub fn spawn(bus: Sender<Event>) {
    let (tx, rx) = mpsc::sync_channel::<()>(1);

    if WAKE.set(tx.clone()).is_err() {
        return;
    }

    // --------------------------------------------------------
    // Snapshot worker
    // --------------------------------------------------------

    std::thread::Builder::new()
        .name("cleandock-window-worker".into())
        .spawn(move || {
            let own_pid = std::process::id();

            let mut previous: Option<Snapshot> = None;
            let mut scan_at: Option<Instant> = None;
            let mut shell_seen = None;
            let mut processes = Vec::new();
            let mut modules = Vec::new();
            loop {
                match rx.recv_timeout(super::resource_poll(5, 8, 15)) {
                    Ok(()) => {
                        // At most one pending signal; don't let a noisy application
                        // postpone a refresh forever.
                        let deadline = Instant::now() + Duration::from_millis(100);
                        loop {
                            let wait = deadline
                                .saturating_duration_since(Instant::now())
                                .min(Duration::from_millis(DEBOUNCE_MS));
                            if wait.is_zero() || rx.recv_timeout(wait).is_err() {
                                break;
                            }
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
                let shell = super::taskbar::shell_handle();
                if RESCAN.swap(false, Ordering::AcqRel)
                    || shell != shell_seen
                    || scan_at.is_none_or(|at| at.elapsed() >= Duration::from_secs(30))
                {
                    scan_at = Some(Instant::now());
                    if shell != shell_seen {
                        modules.clear();
                        shell_seen = shell;
                    }
                    if let Some(found) = super::compatibility::processes() {
                        processes = found;
                    }
                    if let Some(found) = shell.and_then(super::compatibility::explorer_modules) {
                        modules = found;
                    }
                    let mut found: Vec<_> = processes.iter().chain(&modules).copied().collect();
                    found.sort_unstable();
                    found.dedup();
                    // Repeat the bounded snapshot for late or lagging subscribers.
                    // The UI deduplicates identical warning sets.
                    let _ = bus.send(Event::TaskbarConflicts(found));
                }
                let snapshot = enumerate(own_pid);
                if previous.as_ref() != Some(&snapshot) {
                    previous = Some(snapshot.clone());
                    let _ = bus.send(Event::Windows(Arc::new(snapshot)));
                }
            }
        })
        .expect("Failed to start CleanDock window worker");

    // Initial snapshot.
    let _ = tx.try_send(());

    // --------------------------------------------------------
    // WinEventHook thread
    // --------------------------------------------------------

    std::thread::Builder::new()
        .name("cleandock-winevent-monitor".into())
        .spawn(|| unsafe {
            run_event_monitor();
        })
        .expect("Failed to start CleanDock WinEvent monitor");
}

// ============================================================
// WINDOWS EVENT MONITOR
// ============================================================

unsafe fn run_event_monitor() {
    let events = [
        EVENT_SYSTEM_FOREGROUND,
        EVENT_SYSTEM_MINIMIZESTART,
        EVENT_SYSTEM_MINIMIZEEND,
        EVENT_OBJECT_CREATE,
        EVENT_OBJECT_DESTROY,
        EVENT_OBJECT_SHOW,
        EVENT_OBJECT_HIDE,
        EVENT_OBJECT_NAMECHANGE,
        EVENT_OBJECT_CLOAKED,
        EVENT_OBJECT_UNCLOAKED,
    ];

    let mut hooks: Vec<HWINEVENTHOOK> = Vec::with_capacity(events.len());

    for event in events {
        let hook_handle = SetWinEventHook(
            event,
            event,
            None,
            Some(win_event_callback),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        );

        if !hook_handle.0.is_null() {
            hooks.push(hook_handle);
        }
    }

    // Continue even if some hooks fail.
    // The message loop keeps the successfully installed hooks alive.
    if hooks.is_empty() {
        eprintln!("CleanDock: Unable to install Windows event hooks.");
        return;
    }

    let mut message = MSG::default();

    while GetMessageW(&mut message, None, 0, 0).as_bool() {
        let _ = TranslateMessage(&message);
        DispatchMessageW(&message);
    }

    // Release all installed hooks when the thread exits.
    for hook_handle in hooks {
        let _ = UnhookWinEvent(hook_handle);
    }
}

// ============================================================
// EVENT CALLBACK
// ============================================================

unsafe extern "system" fn win_event_callback(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    object_id: i32,
    child_id: i32,
    _thread_id: u32,
    _event_time: u32,
) {
    // We only care about top-level window objects.
    if object_id != OBJID_WINDOW.0 || child_id != 0 {
        return;
    }

    if hwnd.0.is_null() {
        return;
    }

    if matches!(
        event,
        EVENT_OBJECT_CREATE | EVENT_OBJECT_SHOW | EVENT_OBJECT_UNCLOAKED
    ) {
        super::taskbar_visibility::window_shown(hwnd);
    }

    // Ignore child-control events (such as changing text in a browser).
    // Destroyed handles no longer have an ancestor; retain those signals.
    if event != EVENT_OBJECT_DESTROY && GetAncestor(hwnd, GA_ROOT) != hwnd {
        return;
    }
    if event == EVENT_OBJECT_NAMECHANGE && !IsWindowVisible(hwnd).as_bool() {
        return;
    }
    // Signal the worker instead of enumerating inside the callback.
    if let Some(sender) = WAKE.get() {
        let _ = sender.try_send(());
    }
}

// ============================================================
// ENUMERATION CONTEXT
// ============================================================

struct EnumContext {
    own_pid: u32,
    windows: Vec<AppWindow>,
    handles: HashSet<isize>,
    process_paths: HashMap<u32, Option<PathBuf>>,
    process_app_ids: HashMap<u32, Option<String>>,
}

// ============================================================
// WINDOW ENUMERATION
// ============================================================

fn enumerate(own_pid: u32) -> Snapshot {
    let mut context = EnumContext {
        own_pid,
        windows: Vec::new(),
        handles: HashSet::new(),
        process_paths: HashMap::new(),
        process_app_ids: HashMap::new(),
    };

    unsafe {
        let _ = EnumWindows(
            Some(enum_window_callback),
            LPARAM(&mut context as *mut EnumContext as isize),
        );

        let foreground = GetForegroundWindow().0 as isize;

        Snapshot {
            windows: context.windows,
            foreground,
        }
    }
}

// ============================================================
// WINDOW CLASS
// ============================================================

unsafe fn window_class(hwnd: HWND) -> String {
    let mut buffer = [0u16; 256];

    let length = GetClassNameW(hwnd, &mut buffer);

    if length <= 0 {
        return String::new();
    }

    String::from_utf16_lossy(&buffer[..length as usize])
}

// ============================================================
// PROCESS IDENTIFICATION
// ============================================================

unsafe fn process_id(hwnd: HWND) -> u32 {
    let mut pid = 0u32;

    GetWindowThreadProcessId(hwnd, Some(&mut pid));

    pid
}

// ============================================================
// PROCESS EXECUTABLE PATH
// ============================================================

unsafe fn executable_path(pid: u32) -> Option<PathBuf> {
    if pid == 0 {
        return None;
    }

    let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;

    let mut buffer = vec![0u16; PROCESS_PATH_BUFFER];
    let mut length = buffer.len() as u32;

    let result = QueryFullProcessImageNameW(
        process,
        PROCESS_NAME_WIN32,
        PWSTR(buffer.as_mut_ptr()),
        &mut length,
    );

    // Always close the process handle.
    let _ = CloseHandle(process);

    result.ok()?;

    if length == 0 || length as usize > buffer.len() {
        return None;
    }

    Some(PathBuf::from(OsString::from_wide(
        &buffer[..length as usize],
    )))
}

// Documented Win32 package query; classic applications without an application
// ID simply return no result. No elevated process rights are requested.
#[link(name = "kernel32")]
extern "system" {
    fn GetApplicationUserModelId(process: HANDLE, length: *mut u32, id: PWSTR) -> i32;
}
unsafe fn application_id(pid: u32) -> Option<String> {
    let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
    let mut buffer = [0u16; 512];
    let mut length = buffer.len() as u32;
    let result = GetApplicationUserModelId(process, &mut length, PWSTR(buffer.as_mut_ptr()));
    let _ = CloseHandle(process);
    if result != 0 || length < 2 || length as usize > buffer.len() {
        return None;
    }
    let value = String::from_utf16_lossy(&buffer[..length as usize - 1]).to_lowercase();
    (!value.is_empty()).then_some(value)
}

// ============================================================
// UWP / APPLICATION FRAME DETECTION
// ============================================================

struct ChildProcessContext {
    frame_pid: u32,
    discovered_pid: Option<u32>,
}

unsafe extern "system" fn child_window_callback(hwnd: HWND, parameter: LPARAM) -> BOOL {
    let context = &mut *(parameter.0 as *mut ChildProcessContext);

    if hwnd.0.is_null() {
        return BOOL(1);
    }

    let child_pid = process_id(hwnd);

    if child_pid != 0 && child_pid != context.frame_pid {
        context.discovered_pid = Some(child_pid);

        // Stop enumeration after finding a different process.
        return BOOL(0);
    }

    BOOL(1)
}

/// Resolves the application process behind ApplicationFrameWindow.
unsafe fn resolve_application_pid(hwnd: HWND, frame_pid: u32) -> u32 {
    let mut context = ChildProcessContext {
        frame_pid,
        discovered_pid: None,
    };

    let _ = EnumChildWindows(
        hwnd,
        Some(child_window_callback),
        LPARAM(&mut context as *mut ChildProcessContext as isize),
    );

    context.discovered_pid.unwrap_or(frame_pid)
}

/// Resolves a shell attention event to the same executable identity used by
/// the dock window list. No process memory or window contents are read.
pub(super) fn attention_key(hwnd: HWND) -> Option<String> {
    unsafe {
        if hwnd.0.is_null() || !IsWindow(hwnd).as_bool() {
            return None;
        }
        let root = GetAncestor(hwnd, GA_ROOT);
        let hwnd = if root.0.is_null() { hwnd } else { root };
        let class = window_class(hwnd);
        if is_shell_class(&class) {
            return None;
        }
        let mut pid = process_id(hwnd);
        if class == "ApplicationFrameWindow" {
            pid = resolve_application_pid(hwnd, pid);
        }
        if pid == 0 || pid == std::process::id() {
            return None;
        }
        executable_path(pid).map(|path| key_of(&path))
    }
}

// ============================================================
// CLOAKED WINDOW DETECTION
// ============================================================

unsafe fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked = 0u32;

    let result = DwmGetWindowAttribute(
        hwnd,
        DWMWA_CLOAKED,
        &mut cloaked as *mut u32 as *mut c_void,
        std::mem::size_of::<u32>() as u32,
    );

    // Do not reject a window solely because DWM querying failed.
    result.is_ok() && cloaked != 0
}

// ============================================================
// SHELL WINDOW FILTERING
// ============================================================

fn is_shell_class(class: &str) -> bool {
    matches!(
        class,
        "Progman"
            | "WorkerW"
            | "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "Shell_NotifyIconOverflowWindow"
            | "NotifyIconOverflowWindow"
            | "Windows.UI.Core.CoreWindow"
    )
}

// ============================================================
// WINDOW TITLE
// ============================================================

unsafe fn window_title(hwnd: HWND) -> Option<String> {
    let length = GetWindowTextLengthW(hwnd);

    if length <= 0 {
        return None;
    }

    let mut buffer = vec![0u16; length as usize + 1];

    let copied = GetWindowTextW(hwnd, &mut buffer);

    if copied <= 0 {
        return None;
    }

    let title = String::from_utf16_lossy(&buffer[..copied as usize])
        .trim()
        .to_string();

    if title.is_empty() {
        None
    } else {
        Some(title)
    }
}

// ============================================================
// ALT-TAB WINDOW FILTERING
// ============================================================

unsafe fn should_include_window(hwnd: HWND) -> bool {
    if hwnd.0.is_null() {
        return false;
    }

    if !IsWindow(hwnd).as_bool() {
        return false;
    }

    if !IsWindowVisible(hwnd).as_bool() {
        return false;
    }

    // Exclude DWM-cloaked windows.
    if is_cloaked(hwnd) {
        return false;
    }

    let extended_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;

    let is_app_window = extended_style & WS_EX_APPWINDOW.0 != 0;
    let is_tool_window = extended_style & WS_EX_TOOLWINDOW.0 != 0;

    // Tool windows are not normally shown in Alt-Tab.
    if is_tool_window && !is_app_window {
        return false;
    }

    // Owned popup windows are generally excluded unless explicitly
    // marked as application windows.
    let owner = GetWindow(hwnd, GW_OWNER).unwrap_or_default();

    if !owner.0.is_null() && !is_app_window {
        return false;
    }

    true
}

// ============================================================
// ENUMWINDOWS CALLBACK
// ============================================================

unsafe extern "system" fn enum_window_callback(hwnd: HWND, parameter: LPARAM) -> BOOL {
    let context = &mut *(parameter.0 as *mut EnumContext);

    if !should_include_window(hwnd) {
        return BOOL(1);
    }

    let handle = hwnd.0 as isize;

    // Prevent duplicate entries.
    if !context.handles.insert(handle) {
        return BOOL(1);
    }

    let mut pid = process_id(hwnd);

    if pid == 0 || pid == context.own_pid {
        return BOOL(1);
    }

    let class = window_class(hwnd);

    if is_shell_class(&class) {
        return BOOL(1);
    }
    let Some(title) = window_title(hwnd) else {
        return BOOL(1);
    };

    // Resolve UWP application process where possible.
    if class == "ApplicationFrameWindow" {
        pid = resolve_application_pid(hwnd, pid);
    }

    if pid == 0 || pid == context.own_pid {
        return BOOL(1);
    }

    let Some(exe) = context
        .process_paths
        .entry(pid)
        .or_insert_with(|| executable_path(pid))
        .clone()
    else {
        return BOOL(1);
    };

    let minimized = IsIconic(hwnd).as_bool();

    let app_id = context
        .process_app_ids
        .entry(pid)
        .or_insert_with(|| application_id(pid))
        .clone();
    context.windows.push(AppWindow {
        hwnd: handle,
        title,
        exe,
        app_id,
        minimized,
    });

    // Continue enumerating.
    BOOL(1)
}
