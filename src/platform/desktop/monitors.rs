//! Monitor discovery and geometry helpers (Win32).
//!
//! All coordinates are **physical pixels in virtual-screen space**; that is only
//! true if the process is per-monitor DPI aware (declare
//! `PerMonitorV2` in the app manifest, or the OS will hand back virtualized,
//! scaled numbers).
//!
//! * [`list()`] still returns every monitor, primary first (then left-to-right,
//!   top-to-bottom), and now never returns an empty list if the OS can name a
//!   primary monitor.
//! * [`Mon`] adds the device name, effective DPI / scale, and taskbar/appbar
//!   insets (which edge the taskbar is on, and how thick).
//! * [`Layout`] answers "which monitor is this point / window / rect on?" and
//!   fingerprints the arrangement so hot-plug, resolution and DPI changes are
//!   cheap to detect (re-query on `WM_DISPLAYCHANGE` / `WM_DPICHANGED` /
//!   `WM_SETTINGCHANGE`, compare fingerprints, and only relayout when it changed).
//! * [`RectExt`] gives `RECT` the geometry methods you always end up writing,
//!   including `clamp_into` for keeping a window inside a work area.
//!
//! `windows` features: `Win32_Foundation`, `Win32_Graphics_Gdi`,
//! `Win32_UI_HiDpi`, `Win32_UI_WindowsAndMessaging`.
use std::{mem::size_of, ops::Deref};
use windows::core::PCWSTR;
use windows::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    UI::{
        HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
        WindowsAndMessaging::GetCursorPos,
    },
};

const MONITORINFOF_PRIMARY: u32 = 1;
const BASE_DPI: u32 = 96;

// ───────────────────────────── RECT helpers ─────────────────────────────

#[allow(dead_code)] // Optional monitor API; retained for future use.
pub trait RectExt {
    fn width(&self) -> i32;
    fn height(&self) -> i32;
    fn is_empty(&self) -> bool;
    fn center(&self) -> POINT;
    /// Half-open: left/top inclusive, right/bottom exclusive (like Win32's `PtInRect`).
    fn contains(&self, p: POINT) -> bool;
    fn intersection(&self, other: &RECT) -> Option<RECT>;
    /// Overlapping area in px² (0 if disjoint).
    fn overlap_area(&self, other: &RECT) -> i64;
    fn union(&self, other: &RECT) -> RECT;
    /// Squared distance from `p` to the nearest point of the rect (0 if inside).
    fn distance_sq(&self, p: POINT) -> i64;
    /// Moves (never resizes) the rect to fit inside `bounds`. If it is larger
    /// than `bounds` on an axis, it is pinned to the bounds' left/top edge.
    fn clamp_into(&self, bounds: &RECT) -> RECT;
}

impl RectExt for RECT {
    fn width(&self) -> i32 {
        self.right - self.left
    }
    fn height(&self) -> i32 {
        self.bottom - self.top
    }
    fn is_empty(&self) -> bool {
        self.width() <= 0 || self.height() <= 0
    }
    fn center(&self) -> POINT {
        POINT {
            x: self.left + self.width() / 2,
            y: self.top + self.height() / 2,
        }
    }
    fn contains(&self, p: POINT) -> bool {
        p.x >= self.left && p.x < self.right && p.y >= self.top && p.y < self.bottom
    }
    fn intersection(&self, o: &RECT) -> Option<RECT> {
        let r = RECT {
            left: self.left.max(o.left),
            top: self.top.max(o.top),
            right: self.right.min(o.right),
            bottom: self.bottom.min(o.bottom),
        };
        (!r.is_empty()).then_some(r)
    }
    fn overlap_area(&self, o: &RECT) -> i64 {
        self.intersection(o)
            .map_or(0, |r| r.width() as i64 * r.height() as i64)
    }
    fn union(&self, o: &RECT) -> RECT {
        RECT {
            left: self.left.min(o.left),
            top: self.top.min(o.top),
            right: self.right.max(o.right),
            bottom: self.bottom.max(o.bottom),
        }
    }
    fn distance_sq(&self, p: POINT) -> i64 {
        let dx = (self.left - p.x).max(0).max(p.x - (self.right - 1)) as i64;
        let dy = (self.top - p.y).max(0).max(p.y - (self.bottom - 1)) as i64;
        dx * dx + dy * dy
    }
    fn clamp_into(&self, b: &RECT) -> RECT {
        let (w, h) = (self.width(), self.height());
        let left = if w >= b.width() {
            b.left
        } else {
            self.left.clamp(b.left, b.right - w)
        };
        let top = if h >= b.height() {
            b.top
        } else {
            self.top.clamp(b.top, b.bottom - h)
        };
        RECT {
            left,
            top,
            right: left + w,
            bottom: top + h,
        }
    }
}

// ───────────────────────────── Mon ─────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)] // Optional monitor API; retained for future use.
pub enum Edge {
    Left,
    Top,
    Right,
    Bottom,
}

/// Space the taskbar / appbars take from each side of a monitor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(dead_code)] // Optional monitor API; retained for future use.
pub struct Insets {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mon {
    /// Usable area: the monitor minus the taskbar and other appbars.
    pub work: RECT,
    /// Entire monitor.
    pub full: RECT,
    pub primary: bool,
    pub handle: HMONITOR,
    /// Effective DPI (96 = 100 %).
    pub dpi: u32,
    /// Active mode, not the panel's advertised maximum. Zero is unknown.
    pub refresh_hz: u32,
    device: [u16; 32],
    interface_id: [u16; 128],
    friendly: [u16; 128],
}

impl Mon {
    /// Queries one monitor by handle.
    pub fn from_handle(h: HMONITOR) -> Option<Self> {
        Self::query(h, true)
    }

    /// Fast geometry refresh for the animation/render path. The periodic
    /// monitor list owns identity discovery, not every frame or drag event.
    pub fn geometry_from_handle(h: HMONITOR) -> Option<Self> {
        Self::query(h, false)
    }

    fn query(h: HMONITOR, include_identity: bool) -> Option<Self> {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        // SAFETY: `info` is a valid MONITORINFOEXW whose cbSize says so; the
        // pointer cast is the documented way to request the extended struct.
        let ok = unsafe {
            GetMonitorInfoW(h, &mut info as *mut MONITORINFOEXW as *mut MONITORINFO).as_bool()
        };
        if !ok {
            return None;
        }
        let (mut dpi_x, mut dpi_y) = (0u32, 0u32);
        let dpi = match unsafe { GetDpiForMonitor(h, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) } {
            Ok(()) if dpi_x > 0 => dpi_x,
            _ => BASE_DPI,
        };
        // The monitor interface ID is more stable than DISPLAY1/2 when
        // Windows rearranges displays. A generic or missing ID falls back to GDI.
        let mut display = DISPLAY_DEVICEW::default();
        display.cb = size_of::<DISPLAY_DEVICEW>() as u32;
        let found = include_identity
            && unsafe { EnumDisplayDevicesW(PCWSTR(info.szDevice.as_ptr()), 0, &mut display, 1) }
                .as_bool();
        // Query only with the full monitor enumeration, never in the render path.
        let mut mode = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        let refresh_hz = if include_identity
            && unsafe {
                EnumDisplaySettingsW(
                    PCWSTR(info.szDevice.as_ptr()),
                    ENUM_CURRENT_SETTINGS,
                    &mut mode,
                )
            }
            .as_bool()
            && mode.dmDisplayFrequency > 1
        {
            mode.dmDisplayFrequency
        } else {
            0
        };
        Some(Self {
            work: info.monitorInfo.rcWork,
            full: info.monitorInfo.rcMonitor,
            primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
            handle: h,
            dpi,
            refresh_hz,
            device: info.szDevice,
            interface_id: if found { display.DeviceID } else { [0; 128] },
            friendly: if found {
                display.DeviceString
            } else {
                [0; 128]
            },
        })
    }

    /// The monitor containing (or nearest to) a screen point.
    pub fn at_point(p: POINT) -> Option<Self> {
        Self::geometry_from_handle(unsafe { MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST) })
    }

    /// The monitor under the mouse cursor.
    #[allow(dead_code)] // Optional monitor API; retained for future use.
    pub fn at_cursor() -> Option<Self> {
        let mut p = POINT::default();
        unsafe { GetCursorPos(&mut p) }.ok()?;
        Self::at_point(p)
    }

    /// The monitor with the largest overlap with `rect` (or nearest to it).
    #[allow(dead_code)] // Optional monitor API; retained for future use.
    pub fn of_rect(rect: &RECT) -> Option<Self> {
        Self::from_handle(unsafe { MonitorFromRect(rect, MONITOR_DEFAULTTONEAREST) })
    }

    /// The monitor a window is mostly on.
    #[allow(dead_code)] // Optional monitor API; retained for future use.
    pub fn of_window(hwnd: HWND) -> Option<Self> {
        Self::from_handle(unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) })
    }

    pub fn primary_monitor() -> Option<Self> {
        Self::from_handle(unsafe {
            MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTONEAREST)
        })
        .filter(|m| m.primary)
        .or_else(|| {
            Self::from_handle(unsafe {
                MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY)
            })
        })
    }

    /// GDI device name, e.g. `\\.\DISPLAY1`. Stable across resolution changes.
    #[allow(dead_code)] // Optional monitor API; retained for future use.
    pub fn name(&self) -> String {
        let n = self
            .device
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(self.device.len());
        String::from_utf16_lossy(&self.device[..n])
    }

    pub fn identity(&self) -> String {
        let n = self
            .interface_id
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(self.interface_id.len());
        if n == 0 {
            self.name()
        } else {
            String::from_utf16_lossy(&self.interface_id[..n])
        }
    }

    /// Legacy profiles used GDI names rather than monitor interface IDs.
    pub fn matches_device(&self, device: &str) -> bool {
        self.identity().eq_ignore_ascii_case(device) || self.name().eq_ignore_ascii_case(device)
    }

    pub fn label(&self) -> String {
        let n = self
            .friendly
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(self.friendly.len());
        let name = String::from_utf16_lossy(&self.friendly[..n]);
        if name.trim().is_empty() {
            self.name()
        } else {
            format!("{} · {}", name, self.name().trim_start_matches(r"\\.\"))
        }
    }

    /// Work-area changes alone do not invalidate topology (our AppBar can cause them).
    pub fn same_topology(&self, other: &Self) -> bool {
        self.handle == other.handle
            && self.full == other.full
            && self.dpi == other.dpi
            && self.primary == other.primary
            && self.identity() == other.identity()
    }

    /// DPI scale factor (1.0 = 100 %, 1.5 = 150 %, …).
    #[allow(dead_code)] // Optional monitor API; retained for future use.
    pub fn scale(&self) -> f32 {
        self.dpi as f32 / BASE_DPI as f32
    }
    #[allow(dead_code)] // Optional monitor API; retained for future use.
    pub fn to_logical(&self, physical_px: i32) -> f32 {
        physical_px as f32 / self.scale()
    }
    #[allow(dead_code)] // Optional monitor API; retained for future use.
    pub fn to_physical(&self, logical: f32) -> i32 {
        (logical * self.scale()).round() as i32
    }

    /// How much of each side the taskbar / appbars occupy.
    #[allow(dead_code)] // Optional monitor API; retained for future use.
    pub fn insets(&self) -> Insets {
        Insets {
            left: self.work.left - self.full.left,
            top: self.work.top - self.full.top,
            right: self.full.right - self.work.right,
            bottom: self.full.bottom - self.work.bottom,
        }
    }

    /// The side holding the taskbar (the thickest inset). `None` when nothing is
    /// reserved, e.g. an auto-hidden taskbar or a secondary monitor without one.
    #[allow(dead_code)] // Optional monitor API; retained for future use.
    pub fn taskbar_edge(&self) -> Option<Edge> {
        let i = self.insets();
        [
            (Edge::Bottom, i.bottom),
            (Edge::Top, i.top),
            (Edge::Left, i.left),
            (Edge::Right, i.right),
        ]
        .into_iter()
        .filter(|&(_, size)| size > 0)
        .max_by_key(|&(_, size)| size)
        .map(|(edge, _)| edge)
    }
}

// ───────────────────────────── Layout ─────────────────────────────

/// A snapshot of the whole monitor arrangement. Derefs to `[Mon]`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Layout {
    monitors: Vec<Mon>,
}

impl Deref for Layout {
    type Target = [Mon];
    fn deref(&self) -> &[Mon] {
        &self.monitors
    }
}

impl Layout {
    /// Enumerates the monitors: primary first, then left-to-right, top-to-bottom.
    pub fn query() -> Self {
        let mut monitors: Vec<Mon> = Vec::new();
        // SAFETY: `callback` only runs during this call and `monitors` outlives it.
        unsafe {
            let _ = EnumDisplayMonitors(
                None,
                None,
                Some(callback),
                LPARAM(&mut monitors as *mut Vec<Mon> as isize),
            );
        }
        if monitors.is_empty() {
            // Enumeration failed: at least return the primary monitor.
            monitors.extend(Mon::primary_monitor());
        }
        sort(&mut monitors);
        Self { monitors }
    }

    #[allow(dead_code)] // Optional monitor API; retained for future use.
    pub fn primary(&self) -> Option<&Mon> {
        self.monitors
            .iter()
            .find(|m| m.primary)
            .or_else(|| self.monitors.first())
    }

    /// Monitor whose area contains `p`, if any (no nearest-fallback).
    #[allow(dead_code)] // Optional monitor API; retained for future use.
    pub fn containing(&self, p: POINT) -> Option<&Mon> {
        self.monitors.iter().find(|m| m.full.contains(p))
    }

    /// Monitor containing `p`, or the closest one (for points in dead space).
    #[allow(dead_code)] // Optional monitor API; retained for future use.
    pub fn nearest(&self, p: POINT) -> Option<&Mon> {
        self.monitors.iter().min_by_key(|m| m.full.distance_sq(p))
    }

    /// Monitor that overlaps `r` the most; if none overlap, the one nearest its center.
    #[allow(dead_code)] // Optional monitor API; retained for future use.
    pub fn best_for_rect(&self, r: &RECT) -> Option<&Mon> {
        self.monitors
            .iter()
            .map(|m| (m, r.overlap_area(&m.full)))
            .filter(|&(_, area)| area > 0)
            .max_by_key(|&(_, area)| area)
            .map(|(m, _)| m)
            .or_else(|| self.nearest(r.center()))
    }

    #[allow(dead_code)] // Optional monitor API; retained for future use.
    pub fn by_name(&self, device: &str) -> Option<&Mon> {
        self.monitors
            .iter()
            .find(|m| m.name().eq_ignore_ascii_case(device))
    }

    /// Bounding box of every monitor (the virtual desktop).
    #[allow(dead_code)] // Optional monitor API; retained for future use.
    pub fn virtual_bounds(&self) -> Option<RECT> {
        self.monitors
            .iter()
            .map(|m| m.full)
            .reduce(|a, b| a.union(&b))
    }

    /// Moves `r` onto the work area of the monitor it mostly occupies.
    #[allow(dead_code)] // Optional monitor API; retained for future use.
    pub fn clamp_to_work(&self, r: &RECT) -> RECT {
        self.best_for_rect(r).map_or(*r, |m| r.clamp_into(&m.work))
    }

    /// Hash of everything that affects layout (geometry, work areas, DPI,
    /// primary flag, device names). Equal fingerprints ⇒ no relayout needed.
    #[allow(dead_code)] // Optional monitor API; retained for future use.
    pub fn fingerprint(&self) -> u64 {
        let mut hash = 0xcbf2_9ce4_8422_2325u64; // FNV-1a
        let mut eat = |bytes: &[u8]| {
            for &b in bytes {
                hash ^= b as u64;
                hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
            }
        };
        for m in &self.monitors {
            for v in [
                m.full.left,
                m.full.top,
                m.full.right,
                m.full.bottom,
                m.work.left,
                m.work.top,
                m.work.right,
                m.work.bottom,
                m.dpi as i32,
                m.primary as i32,
            ] {
                eat(&v.to_le_bytes());
            }
            for c in m.device {
                eat(&c.to_le_bytes());
            }
        }
        hash
    }
}

fn sort(monitors: &mut [Mon]) {
    monitors.sort_by_key(|m| (!m.primary, m.full.left, m.full.top));
}

unsafe extern "system" fn callback(h: HMONITOR, _dc: HDC, _r: *mut RECT, lp: LPARAM) -> BOOL {
    // SAFETY: `lp` is the `&mut Vec<Mon>` passed by `Layout::query`.
    let monitors = &mut *(lp.0 as *mut Vec<Mon>);
    if let Some(m) = Mon::from_handle(h) {
        monitors.push(m);
    }
    BOOL(1) // keep enumerating even if one monitor failed
}

/// Monitors with their work areas (physical px), primary first.
/// Kept for existing callers; prefer [`Layout::query`] for the richer API.
pub fn list() -> Vec<Mon> {
    Layout::query().monitors
}

// ───────────────────────────── tests ─────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    fn mon(full: RECT, work: RECT, primary: bool, name: &str) -> Mon {
        let mut device = [0u16; 32];
        for (slot, c) in device.iter_mut().zip(name.encode_utf16()) {
            *slot = c;
        }
        Mon {
            work,
            full,
            primary,
            handle: HMONITOR::default(),
            dpi: 96,
            refresh_hz: 60,
            device,
            interface_id: [0; 128],
            friendly: [0; 128],
        }
    }

    /// Primary 1920x1080 with a 48px bottom taskbar, secondary to its left.
    fn two_monitors() -> Layout {
        let mut v = vec![
            mon(
                rect(-1280, 0, 0, 1024),
                rect(-1280, 0, 0, 1024),
                false,
                "\\\\.\\DISPLAY2",
            ),
            mon(
                rect(0, 0, 1920, 1080),
                rect(0, 0, 1920, 1032),
                true,
                "\\\\.\\DISPLAY1",
            ),
        ];
        sort(&mut v);
        Layout { monitors: v }
    }

    #[test]
    fn sorts_primary_first_then_left_to_right() {
        let l = two_monitors();
        assert!(l[0].primary);
        assert_eq!(l[1].full.left, -1280);
        let mut v = vec![
            mon(
                rect(1920, 0, 3840, 1080),
                rect(1920, 0, 3840, 1080),
                false,
                "c",
            ),
            mon(rect(-1920, 0, 0, 1080), rect(-1920, 0, 0, 1080), false, "a"),
            mon(rect(0, 0, 1920, 1080), rect(0, 0, 1920, 1080), true, "b"),
        ];
        sort(&mut v);
        assert_eq!(
            v.iter().map(|m| m.name()).collect::<Vec<_>>(),
            ["b", "a", "c"]
        );
    }

    #[test]
    fn rect_basics() {
        let r = rect(10, 20, 110, 70);
        assert_eq!((r.width(), r.height()), (100, 50));
        assert_eq!(r.center(), POINT { x: 60, y: 45 });
        assert!(r.contains(POINT { x: 10, y: 20 }));
        assert!(!r.contains(POINT { x: 110, y: 20 })); // right edge is exclusive
        assert_eq!(
            r.intersection(&rect(100, 60, 200, 200)),
            Some(rect(100, 60, 110, 70))
        );
        assert_eq!(r.intersection(&rect(110, 0, 200, 200)), None); // touching only
        assert_eq!(r.union(&rect(0, 0, 5, 5)), rect(0, 0, 110, 70));
    }

    #[test]
    fn clamp_moves_but_never_resizes() {
        let work = rect(0, 0, 1920, 1032);
        // Hanging off the bottom-right corner:
        assert_eq!(
            rect(1800, 1000, 2000, 1100).clamp_into(&work),
            rect(1720, 932, 1920, 1032)
        );
        // Off the top-left:
        assert_eq!(
            rect(-50, -10, 50, 40).clamp_into(&work),
            rect(0, 0, 100, 50)
        );
        // Already inside: untouched.
        assert_eq!(rect(10, 10, 60, 60).clamp_into(&work), rect(10, 10, 60, 60));
        // Larger than the bounds: pinned to top-left.
        assert_eq!(
            rect(500, 500, 2500, 1700).clamp_into(&work),
            rect(0, 0, 2000, 1200)
        );
    }

    #[test]
    fn point_lookup_handles_dead_space() {
        let l = two_monitors();
        assert!(l.containing(POINT { x: 100, y: 100 }).unwrap().primary);
        assert!(!l.containing(POINT { x: -100, y: 100 }).unwrap().primary);
        // Below the shorter secondary, close to the seam: the taller primary
        // is actually nearer by Euclidean distance to the monitor bounds.
        let near_primary = POINT { x: -100, y: 1500 };
        assert!(l.containing(near_primary).is_none());
        assert_eq!(l[0].full.distance_sq(near_primary), 187_241);
        assert_eq!(l[1].full.distance_sq(near_primary), 227_529);
        assert!(l.nearest(near_primary).unwrap().primary);

        // Farther left in the same dead space, the secondary is nearer.
        let near_secondary = POINT { x: -500, y: 1500 };
        assert!(l.containing(near_secondary).is_none());
        assert_eq!(l[0].full.distance_sq(near_secondary), 427_241);
        assert_eq!(l[1].full.distance_sq(near_secondary), 227_529);
        assert!(!l.nearest(near_secondary).unwrap().primary);
    }

    #[test]
    fn rect_lookup_prefers_largest_overlap() {
        let l = two_monitors();
        // 300px wide window straddling the seam: 200px on the secondary, 100px on the primary.
        let window = rect(-200, 100, 100, 400);
        assert!(!l.best_for_rect(&window).unwrap().primary);
        // Fully off-screen: falls back to nearest by center.
        assert!(l.best_for_rect(&rect(5000, 0, 5100, 100)).unwrap().primary);
    }

    #[test]
    fn taskbar_edge_and_insets() {
        let l = two_monitors();
        assert_eq!(
            l[0].insets(),
            Insets {
                bottom: 48,
                ..Default::default()
            }
        );
        assert_eq!(l[0].taskbar_edge(), Some(Edge::Bottom));
        assert_eq!(l[1].taskbar_edge(), None);
    }

    #[test]
    fn clamp_to_work_avoids_the_taskbar() {
        let l = two_monitors();
        let r = l.clamp_to_work(&rect(100, 1000, 300, 1080));
        assert_eq!(r, rect(100, 952, 300, 1032));
    }

    #[test]
    fn fingerprint_tracks_layout_changes_only() {
        let a = two_monitors();
        assert_eq!(a.fingerprint(), two_monitors().fingerprint());

        let mut dpi_changed = two_monitors();
        dpi_changed.monitors[0].dpi = 144;
        assert_ne!(a.fingerprint(), dpi_changed.fingerprint());

        let mut taskbar_moved = two_monitors();
        taskbar_moved.monitors[0].work = rect(0, 0, 1920, 1080);
        assert_ne!(a.fingerprint(), taskbar_moved.fingerprint());
    }

    #[test]
    fn virtual_bounds_and_scale() {
        let l = two_monitors();
        assert_eq!(l.virtual_bounds(), Some(rect(-1280, 0, 1920, 1080)));
        let mut m = l[0];
        m.dpi = 144;
        assert_eq!(m.scale(), 1.5);
        assert_eq!(m.to_physical(100.0), 150);
        assert_eq!(m.to_logical(150), 100.0);
    }
}
