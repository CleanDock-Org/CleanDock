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
        UI::{
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
};

/// Stop Windows painting a classic title bar over the borderless root window
/// when another surface (for example Win+Shift+S) takes focus. The window region
/// turns off DWM frame rendering, so the default handler would draw it with GDI.
unsafe extern "system" fn frame_guard(
    h: HWND,
    m: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    // Undocumented themed-caption paint messages (WM_NCUAHDRAW*).
    const NCUAHDRAWCAPTION: u32 = 0x00AE;
    const NCUAHDRAWFRAME: u32 = 0x00AF;
    match m {
        WM_NCPAINT | NCUAHDRAWCAPTION | NCUAHDRAWFRAME => LRESULT(0),
        // Still forward, so winit tracks focus; -1 means "do not repaint".
        WM_NCACTIVATE => DefSubclassProc(h, m, w, LPARAM(-1)),
        WM_NCDESTROY => {
            let _ = RemoveWindowSubclass(h, Some(frame_guard), id);
            DefSubclassProc(h, m, w, l)
        }
        _ => DefSubclassProc(h, m, w, l),
    }
}

pub fn style_window(hwnd: HWND) {
    unsafe {
        let _ = SetWindowSubclass(hwnd, Some(frame_guard), 0x4446, 0);
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(
            hwnd,
            GWL_EXSTYLE,
            ex | WS_EX_TOOLWINDOW.0 as isize | WS_EX_NOACTIVATE.0 as isize,
        );
    }
}

/// Use a black color key for the TopBar only. Its artwork is non-black.
/// Keep the existing no-activate style and roll back on failure.
pub fn enable_topbar_alpha(hwnd: HWND) -> bool {
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | WS_EX_LAYERED.0 as isize);
        if SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_COLORKEY).is_ok() {
            true
        } else {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex);
            false
        }
    }
}

/// Verify that the compositor still has the key after a viewport update.
pub fn topbar_color_key_active(hwnd: HWND) -> bool {
    unsafe {
        if GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & WS_EX_LAYERED.0 as isize == 0 {
            return false;
        }
        let mut key = COLORREF(0);
        let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS(0);
        GetLayeredWindowAttributes(hwnd, Some(&mut key), None, Some(&mut flags)).is_ok()
            && key == COLORREF(0)
            && flags.contains(LWA_COLORKEY)
    }
}

pub fn show_topbar_without_activation(hwnd: HWND) {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
    }
}

/// Position a TopBar popup before revealing its first complete frame.
pub fn prepare_topbar_popup(hwnd: HWND, desired: RECT, ready: bool) -> bool {
    place_if_changed(hwnd, desired);
    let mut actual = RECT::default();
    // The HWND is a borrowed current-process viewport validated by the caller.
    let placed = unsafe { GetWindowRect(hwnd, &mut actual) }.is_ok() && actual == desired;
    if ready && placed {
        ensure_topmost(hwnd);
        show_topbar_without_activation(hwnd);
        true
    } else {
        hide_topbar_popup(hwnd);
        false
    }
}

/// Hide a known DesktopUI popup immediately while eframe retires its viewport.
pub fn hide_topbar_popup(hwnd: HWND) {
    // The caller resolved the current-process HWND by its exact popup title.
    unsafe {
        if IsWindowVisible(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
}

pub fn refresh_topbar(hwnd: HWND) {
    unsafe {
        let _ = InvalidateRect(hwnd, None, false);
    }
}

pub fn place(hwnd: HWND, x: i32, y: i32, w: i32, h: i32) -> bool {
    unsafe { SetWindowPos(hwnd, HWND_TOPMOST, x, y, w, h, SWP_NOACTIVATE).is_ok() }
}

pub fn cursor_position() -> Option<(i32, i32)> {
    let mut pt = POINT::default();
    unsafe { GetCursorPos(&mut pt) }.ok().map(|_| (pt.x, pt.y))
}

pub fn ensure_topmost(hwnd: HWND) {
    if unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } & WS_EX_TOPMOST.0 as isize == 0 {
        keep_topmost(hwnd);
    }
}

pub fn lower_launcher(hwnd: HWND) {
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            HWND_NOTOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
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
    apply_hit_regions(hwnd, rects, true)
}

pub fn set_topbar_hit_regions(hwnd: HWND, rects: &[HitRegion]) -> bool {
    apply_hit_regions(hwnd, rects, false)
}

fn apply_hit_regions(hwnd: HWND, rects: &[HitRegion], redraw: bool) -> bool {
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
        if SetWindowRgn(hwnd, out, redraw) == 0 {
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

/// True only for the Explorer desktop itself or the explicitly authorized
/// DesktopUI TopBar flyout. Do not treat arbitrary Explorer windows (including
/// File Explorer) or other DesktopUI windows as the desktop.
pub fn desktop_or_topbar_panel_foreground(panel_title: Option<&str>) -> bool {
    // All HWNDs are borrowed from the OS, never dereferenced or retained here.
    // No focus, shell, or taskbar state is changed by this read-only check.
    unsafe {
        let foreground = GetForegroundWindow();
        // Show Desktop and minimizing the last window can temporarily leave
        // no foreground window. Do not require a click on Explorer.
        if foreground.0.is_null() || IsIconic(foreground).as_bool() {
            return true;
        }
        if panel_title.and_then(owned_viewport) == Some(foreground) {
            return true;
        }
        // Clicking a status button can temporarily activate its own viewport.
        // Treat that viewport as desktop UI, not as an external application.
        let mut pid = 0;
        GetWindowThreadProcessId(foreground, Some(&mut pid));
        if pid == std::process::id() {
            let mut title = [0u16; 256];
            let len = GetWindowTextW(foreground, &mut title).max(0) as usize;
            if String::from_utf16_lossy(&title[..len]).starts_with("DesktopUI TopBar ") {
                return true;
            }
        }
        let shell = GetShellWindow();
        if shell.0.is_null() {
            return false;
        }
        if foreground == shell {
            return true;
        }
        // Explorer can use WorkerW to host another desktop surface. Require
        // the Shell desktop's process as well as its desktop window class.
        let root = GetAncestor(foreground, GA_ROOT);
        let foreground = if root.0.is_null() { foreground } else { root };
        if foreground == shell {
            return true;
        }
        let mut class = [0u16; 128];
        let len = GetClassNameW(foreground, &mut class);
        if len <= 0
            || !matches!(
                String::from_utf16_lossy(&class[..len as usize]).as_str(),
                "Progman" | "WorkerW"
            )
        {
            return false;
        }
        let mut shell_pid = 0;
        let mut foreground_pid = 0;
        GetWindowThreadProcessId(shell, Some(&mut shell_pid));
        GetWindowThreadProcessId(foreground, Some(&mut foreground_pid));
        shell_pid != 0 && shell_pid == foreground_pid
    }
}

/// Read only the foreground application's visible bounds. Never resize or
/// relocate another process's windows, and ignore the desktop and shell bars.
pub fn foreground_bounds(own: HWND) -> Option<(RECT, bool)> {
    window_bounds(unsafe { GetForegroundWindow() }, own)
}

pub fn window_bounds(h: HWND, own: HWND) -> Option<(RECT, bool)> {
    use windows::Win32::Graphics::Dwm::{
        DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
    };
    unsafe {
        let mut cloaked = 0u32;
        if DwmGetWindowAttribute(h, DWMWA_CLOAKED, (&mut cloaked as *mut u32).cast(), 4).is_ok()
            && cloaked != 0
        {
            return None;
        }
        if h.0.is_null()
            || h == own
            || !IsWindowVisible(h).as_bool()
            || IsIconic(h).as_bool()
            || native_start_surface(h)
        {
            return None;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        if pid == std::process::id() {
            return None;
        }
        let mut class = [0u16; 128];
        let len = GetClassNameW(h, &mut class).max(0) as usize;
        let class = String::from_utf16_lossy(&class[..len]);
        if matches!(
            class.as_str(),
            "Progman"
                | "WorkerW"
                | "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "MultitaskingViewFrame"
                | "TaskSwitcherWnd"
                | "XamlExplorerHostIslandWindow"
        ) {
            return None;
        }
        let mut r = RECT::default();
        if DwmGetWindowAttribute(
            h,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&mut r as *mut RECT).cast(),
            std::mem::size_of::<RECT>() as u32,
        )
        .is_err()
        {
            GetWindowRect(h, &mut r).ok()?;
        }
        (r.right > r.left && r.bottom > r.top).then(|| (r, IsZoomed(h).as_bool()))
    }
}

// A narrow, separate non-activating native surface for Control Center only.
// DWM system backdrop (Desktop Acrylic) is documented on Win11 22H2+.
// Keeping it separate avoids applying DWM frame changes to the transparent
// eframe renderer or the shell. Older builds and failed HRESULTs use tint.
#[derive(Default)]
pub struct AcrylicBackdrop {
    hwnd: Option<HWND>,
    active: bool,
    unsupported: bool,
    last: Option<(i32, i32, i32, i32, i32, bool)>,
    configured_light: Option<bool>,
    configured_region: Option<(i32, i32, i32)>,
    retry_after: Option<std::time::Instant>,
}

unsafe extern "system" fn acrylic_wndproc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        _ => DefWindowProcW(h, m, w, l),
    }
}

impl AcrylicBackdrop {
    pub fn active(&self) -> bool {
        self.active
    }
    pub fn support_status(&self) -> Option<bool> {
        if self.unsupported {
            Some(false)
        } else if self.hwnd.is_some() {
            Some(true)
        } else {
            None
        }
    }

    fn create() -> Option<HWND> {
        use windows::{
            core::w,
            Win32::{
                Graphics::Dwm::*, System::LibraryLoader::GetModuleHandleW, UI::Controls::MARGINS,
            },
        };
        static CLASS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        unsafe {
            if !DwmIsCompositionEnabled().ok()?.as_bool() {
                return None;
            }
            let module = GetModuleHandleW(None).ok()?;
            let instance = HINSTANCE(module.0);
            let class = w!("DesktopUI.ControlCenterAcrylic");
            if !*CLASS.get_or_init(|| {
                let wc = WNDCLASSW {
                    hInstance: instance,
                    lpszClassName: class,
                    lpfnWndProc: Some(acrylic_wndproc),
                    hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
                    ..Default::default()
                };
                RegisterClassW(&wc) != 0
            }) {
                return None;
            }

            // No owner: an owned window would always be above the dock.
            // Begin hidden and disabled; never subscribe to input.
            let h = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_TOPMOST,
                class,
                w!("DesktopUI Control Center backdrop"),
                WS_POPUP | WS_DISABLED,
                0,
                0,
                1,
                1,
                None,
                None,
                instance,
                None,
            )
            .ok()?;
            let margins = MARGINS {
                cxLeftWidth: -1,
                cxRightWidth: -1,
                cyTopHeight: -1,
                cyBottomHeight: -1,
            };
            let kind = DWMSBT_TRANSIENTWINDOW;
            let accepted = DwmSetWindowAttribute(
                h,
                DWMWA_SYSTEMBACKDROP_TYPE,
                (&kind as *const DWM_SYSTEMBACKDROP_TYPE).cast(),
                std::mem::size_of::<DWM_SYSTEMBACKDROP_TYPE>() as u32,
            )
            .is_ok()
                && DwmExtendFrameIntoClientArea(h, &margins).is_ok();
            if !accepted {
                let _ = DestroyWindow(h);
                return None;
            }
            Some(h)
        }
    }

    /// Show behind the existing native renderer, restricted to exactly the
    /// popup bounds and matching the visual corner radius.
    pub fn show(
        &mut self,
        dock: HWND,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        diameter: i32,
        light: bool,
    ) -> bool {
        use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
        if self.unsupported || w < 1 || h < 1 {
            self.hide();
            return false;
        }
        if self
            .retry_after
            .is_some_and(|at| std::time::Instant::now() < at)
        {
            return false;
        }
        if self.hwnd.is_none() {
            self.hwnd = Self::create();
            if self.hwnd.is_none() {
                self.unsupported = true;
                return false;
            }
        }
        let Some(backdrop) = self.hwnd else {
            return false;
        };
        let signature = (x, y, w, h, diameter, light);
        // Never compete for z-order with another window. If the small surface
        // is not immediately behind our renderer, fall back to tint.
        if self.active && self.last == Some(signature) {
            if unsafe { GetWindow(dock, GW_HWNDNEXT) }.ok() == Some(backdrop) {
                return true;
            }
            self.hide();
            self.retry_after =
                Some(std::time::Instant::now() + std::time::Duration::from_millis(500));
            return false;
        }
        // Hide before changing region/position so no old strip remains.
        self.hide();
        if self.configured_light != Some(light) {
            let dark = BOOL::from(!light);
            let accepted = unsafe {
                DwmSetWindowAttribute(
                    backdrop,
                    DWMWA_USE_IMMERSIVE_DARK_MODE,
                    (&dark as *const BOOL).cast(),
                    std::mem::size_of::<BOOL>() as u32,
                )
                .is_ok()
            };
            if accepted {
                self.configured_light = Some(light);
            } else {
                self.configured_light = None;
            }
        }
        let diameter = diameter.clamp(0, w.min(h));
        let region = (w, h, diameter);
        if self.configured_region != Some(region) {
            let rounded = HitRegion {
                bounds: (0, 0, w, h),
                diameter,
            };
            self.configured_region = set_hit_regions(backdrop, &[rounded]).then_some(region);
        }
        if self.configured_light != Some(light)
            || self.configured_region != Some(region)
            || unsafe { SetWindowPos(backdrop, dock, x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW) }
                .is_err()
            || unsafe { GetWindow(dock, GW_HWNDNEXT) }.ok() != Some(backdrop)
        {
            self.hide();
            self.retry_after = Some(std::time::Instant::now() + std::time::Duration::from_secs(2));
            return false;
        }
        self.retry_after = None;
        self.active = true;
        self.last = Some(signature);
        true
    }

    pub fn hide(&mut self) {
        if let Some(h) = self.hwnd {
            // Hide also on error paths even if the active flag was never set.
            if self.active || unsafe { IsWindowVisible(h).as_bool() } {
                unsafe {
                    let _ = ShowWindow(h, SW_HIDE);
                }
            }
        }
        self.active = false;
        self.last = None;
    }
}

impl Drop for AcrylicBackdrop {
    fn drop(&mut self) {
        self.hide();
        if let Some(h) = self.hwnd.take() {
            unsafe {
                let _ = DestroyWindow(h);
            }
        }
    }
}

/// Locate only a viewport belonging to this process. Titles are private to
/// DesktopUI; never move a similarly titled window belonging to another app.
pub fn owned_viewport(title: &str) -> Option<HWND> {
    use windows::core::PCWSTR;
    let title = crate::platform::wide(title);
    unsafe {
        let hwnd = FindWindowW(None, PCWSTR(title.as_ptr())).ok()?;
        let mut pid = 0;
        if hwnd.0.is_null()
            || GetWindowThreadProcessId(hwnd, Some(&mut pid)) == 0
            || pid != std::process::id()
        {
            return None;
        }
        Some(hwnd)
    }
}

pub fn place_if_changed(hwnd: HWND, desired: RECT) {
    // Cache successful geometry for a short interval, then verify against
    // Windows again to recover from external movement or an HWND reuse.
    thread_local! {
        static GEOMETRY: std::cell::RefCell<std::collections::HashMap<isize, (RECT, std::time::Instant)>> = Default::default();
    }
    let key = hwnd.0 as isize;
    if GEOMETRY.with(|cache| {
        cache.borrow().get(&key).is_some_and(|(rect, at)| {
            *rect == desired && at.elapsed() < std::time::Duration::from_millis(250)
        })
    }) {
        return;
    }
    let mut current = RECT::default();
    let same = unsafe { GetWindowRect(hwnd, &mut current) }.is_ok() && current == desired;
    if same
        || place(
            hwnd,
            desired.left,
            desired.top,
            desired.right - desired.left,
            desired.bottom - desired.top,
        )
    {
        GEOMETRY.with(|cache| {
            let mut cache = cache.borrow_mut();
            if cache.len() >= 64 {
                cache.clear();
            }
            cache.insert(key, (desired, std::time::Instant::now()));
        });
    } else {
        GEOMETRY.with(|cache| {
            cache.borrow_mut().remove(&key);
        });
    }
}
/// A brief translucent window silhouette that travels from the window's
/// physical bounds to its dock icon. No capture, hooks, or desktop-wide
/// rendering. The real minimize request remains the ordinary Windows action.
#[derive(Default)]
pub struct WindowMotion {
    hwnd: Option<HWND>,
    flight: Option<(RECT, RECT, std::time::Instant, f32)>,
}

impl WindowMotion {
    fn create() -> Option<HWND> {
        use windows::{core::w, Win32::System::LibraryLoader::GetModuleHandleW};
        static CLASS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        // The class belongs to DesktopUI; the disabled layered popup neither
        // accepts input nor takes focus. Windows owns the stock brush.
        unsafe {
            let module = GetModuleHandleW(None).ok()?;
            let instance = HINSTANCE(module.0);
            let class = w!("DesktopUI.WindowMotion");
            if !*CLASS.get_or_init(|| {
                RegisterClassW(&WNDCLASSW {
                    hInstance: instance,
                    lpfnWndProc: Some(acrylic_wndproc),
                    lpszClassName: class,
                    hbrBackground: HBRUSH(GetStockObject(GRAY_BRUSH).0),
                    ..Default::default()
                }) != 0
            }) {
                return None;
            }
            CreateWindowExW(
                WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_NOACTIVATE
                    | WS_EX_TOOLWINDOW
                    | WS_EX_TOPMOST,
                class,
                w!("DesktopUI Window Motion"),
                WS_POPUP | WS_DISABLED | WS_BORDER,
                0,
                0,
                1,
                1,
                None,
                None,
                instance,
                None,
            )
            .ok()
        }
    }

    pub fn begin(&mut self, source: RECT, target: RECT, light: bool, seconds: f32) {
        self.hide();
        if source.right <= source.left
            || source.bottom <= source.top
            || target.right <= target.left
            || target.bottom <= target.top
        {
            return;
        }
        if self.hwnd.is_none() {
            self.hwnd = Self::create();
        }
        let Some(h) = self.hwnd else {
            return;
        };
        // Never show until the translucent, click-through attributes succeeded.
        if unsafe {
            SetLayeredWindowAttributes(h, COLORREF(0), if light { 100 } else { 135 }, LWA_ALPHA)
        }
        .is_err()
        {
            return;
        }
        self.flight = Some((
            source,
            target,
            std::time::Instant::now(),
            seconds.clamp(0.16, 0.65),
        ));
        let _ = self.tick();
    }

    pub fn tick(&mut self) -> bool {
        let (Some(h), Some((a, b, started, duration))) = (self.hwnd, self.flight) else {
            return false;
        };
        let progress = started.elapsed().as_secs_f32() / duration;
        if progress >= 1.0 {
            self.hide();
            return false;
        }
        let t = crate::dock_features::ease_arrival(progress);
        let lerp =
            |from: i32, to: i32| (from as f32 + (to as f32 - from as f32) * t).round() as i32;
        let (left, top, right, bottom) = (
            lerp(a.left, b.left),
            lerp(a.top, b.top),
            lerp(a.right, b.right),
            lerp(a.bottom, b.bottom),
        );
        let alpha = (125.0 * (1.0 - progress * 0.85)) as u8;
        // The HWND is exclusively owned by this object on the GUI thread.
        let ok = unsafe {
            SetLayeredWindowAttributes(h, COLORREF(0), alpha, LWA_ALPHA).is_ok()
                && SetWindowPos(
                    h,
                    HWND_TOPMOST,
                    left,
                    top,
                    (right - left).max(1),
                    (bottom - top).max(1),
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                )
                .is_ok()
        };
        if !ok {
            self.hide();
        }
        ok
    }

    pub fn hide(&mut self) {
        if self.flight.take().is_some() {
            if let Some(h) = self.hwnd {
                unsafe {
                    let _ = ShowWindow(h, SW_HIDE);
                }
            }
        }
    }
}

impl Drop for WindowMotion {
    fn drop(&mut self) {
        self.hide();
        if let Some(h) = self.hwnd.take() {
            unsafe {
                let _ = DestroyWindow(h);
            }
        }
    }
}

/// Read the system-managed glass color. Windows may derive it from wallpaper;
/// no wallpaper file or display pixels are accessed by DesktopUI.
pub fn system_glass_color() -> Option<[u8; 3]> {
    use windows::Win32::Graphics::Dwm::DwmGetColorizationColor;
    let mut color = 0u32;
    let mut opaque = BOOL::default();
    unsafe {
        DwmGetColorizationColor(&mut color, &mut opaque).ok()?;
    }
    Some([(color >> 16) as u8, (color >> 8) as u8, color as u8])
}
