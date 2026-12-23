//! On-demand live window previews. DWM composites directly into a small,
//! opaque, non-activating native popup; no desktop screenshots or capture loop.
use crate::types::AppWindow;
use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
    time::{Duration, Instant},
};
use windows::{
    core::w,
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::*,
    },
};

const LEAVE_DELAY: Duration = Duration::from_millis(300);

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}
fn width(r: RECT) -> i32 {
    r.right - r.left
}
fn height(r: RECT) -> i32 {
    r.bottom - r.top
}
fn contains(r: RECT, p: POINT) -> bool {
    p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
}
fn inset(r: RECT, d: i32) -> RECT {
    rect(r.left + d, r.top + d, r.right - d, r.bottom - d)
}

#[derive(Clone)]
struct Layout {
    popup: RECT,
    bounds: RECT,
    local: RECT,
    cards: Vec<RECT>,
    images: Vec<RECT>,
    titles: Vec<RECT>,
    close_buttons: Vec<RECT>,
    minimize_buttons: Vec<RECT>,
    previous: RECT,
    next: RECT,
    page_label: RECT,
    per_page: usize,
    pages: usize,
    scale: f32,
}
impl Layout {
    #[cfg(test)]
    fn new(bounds: RECT, anchor: RECT, count: usize, scale: f32) -> Option<Self> {
        Self::for_edge(
            bounds,
            anchor,
            count,
            scale,
            crate::settings::DockEdge::Bottom,
        )
    }

    fn for_edge(
        bounds: RECT,
        anchor: RECT,
        count: usize,
        scale: f32,
        edge: crate::settings::DockEdge,
    ) -> Option<Self> {
        use crate::settings::DockEdge;
        let px = |n: f32| (n * scale).round().max(1.) as i32;
        let margin = px(8.);
        let gap = px(10.);
        let usable_w = match edge {
            DockEdge::Left => bounds.right - anchor.right - margin - gap,
            DockEdge::Right => anchor.left - bounds.left - margin - gap,
            _ => width(bounds) - 2 * margin,
        };
        let usable_h = height(bounds) - 2 * margin;
        if count == 0 || usable_w < px(120.) || usable_h < px(80.) {
            return None;
        }
        let pad = px(10.);
        let card_w = px(236.).min(usable_w - 2 * pad);
        let per_page = (((usable_w - 2 * pad + gap) / (card_w + gap)).max(1) as usize)
            .min(count)
            .min(5);
        let pages = count.div_ceil(per_page);
        let footer = if pages > 1 { px(34.) } else { 0 };
        let above = anchor.top - bounds.top - margin - gap;
        let below = bounds.bottom - anchor.bottom - margin - gap;
        let wanted = px(196.) + pad * 2 + footer;
        let use_above = above >= wanted || above >= below;
        let available = if edge.vertical() {
            usable_h
        } else if use_above {
            above
        } else {
            below
        };
        let card_h = (available - pad * 2 - footer).min(px(196.));
        let title_h = px(34.);
        if card_h < title_h + px(24.) {
            return None;
        }
        let w = pad * 2 + per_page as i32 * card_w + (per_page as i32 - 1) * gap;
        let h = pad * 2 + card_h + footer;
        let (x, y) = match edge {
            DockEdge::Left | DockEdge::Right => (
                if edge == DockEdge::Left {
                    anchor.right + gap
                } else {
                    anchor.left - gap - w
                },
                ((anchor.top + anchor.bottom - h) / 2)
                    .clamp(bounds.top + margin, bounds.bottom - margin - h),
            ),
            _ => (
                ((anchor.left + anchor.right - w) / 2)
                    .clamp(bounds.left + margin, bounds.right - margin - w),
                if use_above {
                    anchor.top - gap - h
                } else {
                    anchor.bottom + gap
                },
            ),
        };
        let mut cards = Vec::with_capacity(per_page);
        let mut images = Vec::with_capacity(per_page);
        let mut titles = Vec::with_capacity(per_page);
        let mut close_buttons = Vec::with_capacity(per_page);
        let mut minimize_buttons = Vec::with_capacity(per_page);
        for n in 0..per_page {
            let left = pad + n as i32 * (card_w + gap);
            let card = rect(left, pad, left + card_w, pad + card_h);
            cards.push(card);
            // Reserve a generous DPI-scaled hit area in the header, outside
            // both the title and the live DWM thumbnail.
            let close = rect(
                card.right - px(28.),
                pad,
                card.right - px(3.),
                pad + title_h,
            );
            close_buttons.push(close);
            let minimize = rect(close.left - px(28.), pad, close.left, pad + title_h);
            minimize_buttons.push(minimize);
            titles.push(rect(
                left + px(10.),
                pad,
                minimize.left - px(3.),
                pad + title_h,
            ));
            images.push(rect(
                left + gap,
                pad + title_h,
                card.right - gap,
                card.bottom - gap,
            ));
        }
        let fy = pad + card_h + gap;
        let button = px(35.).min(w / 4);
        Some(Self {
            popup: rect(x, y, x + w, y + h),
            bounds,
            local: rect(0, 0, w, h),
            cards,
            images,
            titles,
            close_buttons,
            minimize_buttons,
            previous: rect(pad, fy, pad + button, h - pad),
            next: rect(w - pad - button, fy, w - pad, h - pad),
            page_label: rect(pad + button, fy, w - pad - button, h - pad),
            per_page,
            pages,
            scale,
        })
    }
}

/// Fit the full source window into the allotted space, preserving its aspect ratio.
fn fit(area: RECT, source: SIZE) -> RECT {
    if source.cx <= 0 || source.cy <= 0 {
        return area;
    }
    let scale = (width(area) as f64 / source.cx as f64).min(height(area) as f64 / source.cy as f64);
    let w = (source.cx as f64 * scale).round().max(1.) as i32;
    let h = (source.cy as f64 * scale).round().max(1.) as i32;
    let x = area.left + (width(area) - w) / 2;
    let y = area.top + (height(area) - h) / 2;
    rect(x, y, x + w, y + h)
}

struct Thumbnail(isize);
impl Thumbnail {
    fn new(destination: HWND, window: isize, area: RECT) -> Option<Self> {
        unsafe {
            let source = HWND(window as *mut c_void);
            if !IsWindow(source).as_bool() {
                return None;
            }
            let thumb = Self(DwmRegisterThumbnail(destination, source).ok()?);
            let size = DwmQueryThumbnailSourceSize(thumb.0).ok()?;
            if size.cx <= 0 || size.cy <= 0 {
                return None;
            }
            let props = DWM_THUMBNAIL_PROPERTIES {
                dwFlags: DWM_TNP_RECTDESTINATION
                    | DWM_TNP_VISIBLE
                    | DWM_TNP_OPACITY
                    | DWM_TNP_SOURCECLIENTAREAONLY,
                rcDestination: fit(area, size),
                opacity: 255,
                fVisible: BOOL(1),
                fSourceClientAreaOnly: BOOL(0),
                ..Default::default()
            };
            DwmUpdateThumbnailProperties(thumb.0, &props).ok()?;
            Some(thumb)
        }
    }
}
impl Drop for Thumbnail {
    fn drop(&mut self) {
        unsafe {
            let _ = DwmUnregisterThumbnail(self.0);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    Window(isize),
    Close(isize),
    Minimize(isize),
    Previous,
    Next,
}
struct Content {
    layout: Layout,
    windows: Vec<AppWindow>,
    available: Vec<bool>,
    page: usize,
    light: bool,
}
impl Content {
    fn visible(&self) -> &[AppWindow] {
        let start = self.page * self.layout.per_page;
        &self.windows[start..(start + self.layout.per_page).min(self.windows.len())]
    }
    fn matches_windows(&self, windows: &[AppWindow]) -> bool {
        self.windows.len() == windows.len()
            && self
                .windows
                .iter()
                .all(|old| windows.iter().any(|new| old == new))
    }

    fn needs_reflow(&self, bounds: RECT, count: usize, scale: f32) -> bool {
        self.windows.len() != count
            || (self.layout.scale - scale).abs() > 0.01
            || self.layout.bounds != bounds
    }

    fn hit(&self, point: POINT) -> Option<Hit> {
        for (i, window) in self.visible().iter().enumerate() {
            // Closing takes precedence over activating the containing card.
            if contains(self.layout.close_buttons[i], point) {
                return Some(Hit::Close(window.hwnd));
            }
            if contains(self.layout.minimize_buttons[i], point) {
                return Some(Hit::Minimize(window.hwnd));
            }
            if contains(self.layout.cards[i], point) {
                return Some(Hit::Window(window.hwnd));
            }
        }
        if self.page > 0 && contains(self.layout.previous, point) {
            return Some(Hit::Previous);
        }
        if self.page + 1 < self.layout.pages && contains(self.layout.next, point) {
            return Some(Hit::Next);
        }
        None
    }
}

#[derive(Default)]
struct State {
    content: RefCell<Option<Content>>,
    hovered: Cell<Option<Hit>>,
    pressed: Cell<Option<Hit>>,
    event: Cell<Option<Hit>>,
}

fn color(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF(r as u32 | ((g as u32) << 8) | ((b as u32) << 16))
}

unsafe fn fill(dc: HDC, r: RECT, color: COLORREF) {
    let brush = CreateSolidBrush(color);
    if !brush.0.is_null() {
        FillRect(dc, &r, brush);
        let _ = DeleteObject(HGDIOBJ(brush.0));
    }
}
unsafe fn rounded_card(dc: HDC, r: RECT, radius: i32, background: COLORREF, edge: COLORREF) {
    let region = CreateRoundRectRgn(r.left, r.top, r.right, r.bottom, radius * 2, radius * 2);
    if region.0.is_null() {
        fill(dc, r, background);
        return;
    }
    let brush = CreateSolidBrush(background);
    if !brush.0.is_null() {
        let _ = FillRgn(dc, region, brush);
        let _ = DeleteObject(HGDIOBJ(brush.0));
    }
    let outline = CreateSolidBrush(edge);
    if !outline.0.is_null() {
        let _ = FrameRgn(dc, region, outline, 1, 1);
        let _ = DeleteObject(HGDIOBJ(outline.0));
    }
    let _ = DeleteObject(HGDIOBJ(region.0));
}
unsafe fn text(dc: HDC, label: &str, mut r: RECT, fg: COLORREF, align: DRAW_TEXT_FORMAT) {
    let mut utf16: Vec<u16> = label.encode_utf16().collect();
    if !utf16.is_empty() {
        SetTextColor(dc, fg);
        DrawTextW(
            dc,
            &mut utf16,
            &mut r,
            align | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
    }
}

/// A macOS-inspired red window close control. Its clickable header slot
/// is larger than the visible circle, so it remains easy to hit at any DPI.
unsafe fn paint(hwnd: HWND, state: &State) {
    let mut ps = PAINTSTRUCT::default();
    let dc = BeginPaint(hwnd, &mut ps);
    if let Ok(content) = state.content.try_borrow() {
        if let Some(c) = content.as_ref() {
            let (bg, card, hover, frame, fg, subtle, image_bg) = if c.light {
                (
                    color(250, 250, 252),
                    color(243, 245, 248),
                    color(222, 234, 249),
                    color(207, 212, 221),
                    color(24, 28, 36),
                    color(90, 98, 112),
                    color(222, 225, 230),
                )
            } else {
                (
                    color(26, 29, 35),
                    color(37, 41, 49),
                    color(45, 57, 75),
                    color(62, 67, 79),
                    color(245, 246, 249),
                    color(174, 183, 198),
                    color(18, 20, 25),
                )
            };
            fill(dc, c.layout.local, bg);

            let mut logfont = LOGFONTW {
                lfHeight: -(14. * c.layout.scale).round() as i32,
                lfWeight: 500,
                ..Default::default()
            };
            for (d, s) in logfont.lfFaceName.iter_mut().zip("Segoe UI".encode_utf16()) {
                *d = s;
            }
            let font = CreateFontIndirectW(&logfont);
            let old_font = if font.0.is_null() {
                SelectObject(dc, GetStockObject(DEFAULT_GUI_FONT))
            } else {
                SelectObject(dc, HGDIOBJ(font.0))
            };
            SetBkMode(dc, TRANSPARENT);
            for (i, window) in c.visible().iter().enumerate() {
                let r = c.layout.cards[i];
                let close_hit = Hit::Close(window.hwnd);
                let close_hot = state.hovered.get() == Some(close_hit);
                let minimize_hit = Hit::Minimize(window.hwnd);
                let minimize_hot = state.hovered.get() == Some(minimize_hit);
                let hot = state.hovered.get() == Some(Hit::Window(window.hwnd))
                    || close_hot
                    || minimize_hot;
                rounded_card(
                    dc,
                    r,
                    (10.0 * c.layout.scale).round() as i32,
                    if hot { hover } else { card },
                    if hot { color(87, 152, 225) } else { frame },
                );
                fill(dc, c.layout.images[i], image_bg);
                let title = if window.minimized {
                    format!("{} (minimized)", window.title)
                } else {
                    window.title.clone()
                };
                text(dc, &title, c.layout.titles[i], fg, DT_LEFT);
                if close_hot {
                    fill(dc, inset(c.layout.close_buttons[i], 4), color(190, 53, 62));
                }
                text(
                    dc,
                    "×",
                    c.layout.close_buttons[i],
                    if close_hot { color(255, 255, 255) } else { fg },
                    DT_CENTER,
                );
                if minimize_hot {
                    fill(dc, inset(c.layout.minimize_buttons[i], 4), hover);
                }
                text(dc, "−", c.layout.minimize_buttons[i], fg, DT_CENTER);
                if !c.available.get(i).copied().unwrap_or(false) {
                    text(
                        dc,
                        if window.current_desktop {
                            "Preview unavailable"
                        } else {
                            "On another virtual desktop"
                        },
                        inset(c.layout.images[i], 4),
                        subtle,
                        DT_CENTER,
                    );
                }
            }
            if c.layout.pages > 1 {
                for (r, hit, label, enabled) in [
                    (c.layout.previous, Hit::Previous, "‹", c.page > 0),
                    (c.layout.next, Hit::Next, "›", c.page + 1 < c.layout.pages),
                ] {
                    fill(
                        dc,
                        r,
                        if enabled && state.hovered.get() == Some(hit) {
                            hover
                        } else {
                            card
                        },
                    );
                    text(dc, label, r, if enabled { fg } else { subtle }, DT_CENTER);
                }
                text(
                    dc,
                    &format!("{} / {}", c.page + 1, c.layout.pages),
                    c.layout.page_label,
                    subtle,
                    DT_CENTER,
                );
            }
            SelectObject(dc, old_font);
            if !font.0.is_null() {
                let _ = DeleteObject(HGDIOBJ(font.0));
            }
        }
    }
    let _ = EndPaint(hwnd, &ps);
}

fn point(l: LPARAM) -> POINT {
    POINT {
        x: l.0 as i16 as i32,
        y: (l.0 >> 16) as i16 as i32,
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_MOUSEACTIVATE {
        return LRESULT(MA_NOACTIVATE as isize);
    }
    if msg == WM_ERASEBKGND {
        return LRESULT(1);
    }
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const State;
    if let Some(state) = ptr.as_ref() {
        let hit = || {
            state
                .content
                .try_borrow()
                .ok()
                .and_then(|c| c.as_ref().and_then(|c| c.hit(point(lparam))))
        };
        match msg {
            WM_PAINT => {
                paint(hwnd, state);
                return LRESULT(0);
            }
            WM_MOUSEMOVE => {
                let next = hit();
                if state.hovered.replace(next) != next {
                    let _ = InvalidateRect(hwnd, None, false);
                }
                return LRESULT(0);
            }
            WM_LBUTTONDOWN => {
                state.pressed.set(hit());
                let _ = InvalidateRect(hwnd, None, false);
                return LRESULT(0);
            }
            WM_LBUTTONUP => {
                let selected = state.pressed.take();
                if selected.is_some() && selected == hit() {
                    let window = match selected {
                        Some(Hit::Close(target) | Hit::Minimize(target) | Hit::Window(target)) => {
                            state.content.try_borrow().ok().and_then(|content| {
                                content.as_ref().and_then(|c| {
                                    c.visible().iter().find(|w| w.hwnd == target).cloned()
                                })
                            })
                        }
                        _ => None,
                    };
                    match selected {
                        Some(Hit::Close(_)) => {
                            // Normal WM_CLOSE: the application can prompt to
                            // save changes. Never kill the process or activate
                            // the window as a side effect of the close click.
                            if let Some(window) = window.as_ref() {
                                super::shell::close_window(window);
                            }
                            // Keep the other previews open; the existing
                            // window snapshot refresh removes the closed card.
                        }
                        Some(Hit::Minimize(_)) => {
                            if let Some(window) = window.as_ref() {
                                super::shell::minimize_window(window);
                            }
                        }
                        Some(Hit::Window(_)) => {
                            state.event.set(selected);
                            // Activate on the actual click, retaining foreground
                            // activation permission from Windows.
                            let _ = ShowWindow(hwnd, SW_HIDE);
                            if let Some(window) = window.as_ref() {
                                super::shell::activate_window(window);
                            }
                        }
                        Some(Hit::Previous | Hit::Next) => state.event.set(selected),
                        None => {}
                    }
                }
                let _ = InvalidateRect(hwnd, None, false);
                return LRESULT(0);
            }
            WM_MOUSEWHEEL => {
                let delta = (wparam.0 >> 16) as i16;
                if delta != 0 {
                    state
                        .event
                        .set(Some(if delta > 0 { Hit::Previous } else { Hit::Next }));
                }
                return LRESULT(0);
            }
            WM_CLOSE => {
                // This tool window is owned by the dock and is only hidden here.
                let _ = ShowWindow(hwnd, SW_HIDE);
                return LRESULT(0);
            }
            _ => {}
        }
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

/// Coordinates are physical screen pixels, including negative monitor origins.
pub struct Target<'a> {
    pub key: &'a str,
    pub windows: &'a [AppWindow],
    pub icon: RECT,
    pub anchor: RECT,
    pub edge: crate::settings::DockEdge,
}

pub struct Preview {
    hwnd: HWND,
    state: Box<State>,
    thumbnails: Vec<Thumbnail>,
    group: Option<String>,
    pending: Option<(String, Instant)>,
    requested: Option<String>,
    blocked: Option<String>,
    last_inside: Instant,
}
impl Preview {
    pub fn new() -> Self {
        Self {
            hwnd: HWND::default(),
            state: Box::new(State::default()),
            thumbnails: Vec::new(),
            group: None,
            pending: None,
            requested: None,
            blocked: None,
            last_inside: Instant::now(),
        }
    }

    pub fn is_open(&self) -> bool {
        self.group.is_some()
    }

    pub fn request(&mut self, key: &str) {
        self.requested = Some(key.to_owned());
        self.blocked = None;
    }

    pub fn dismiss(&mut self) {
        if let Some(key) = self
            .group
            .clone()
            .or_else(|| self.pending.as_ref().map(|(k, _)| k.clone()))
        {
            self.blocked = Some(key);
        }
        self.pending = None;
        self.requested = None;
        self.hide();
    }

    fn hide(&mut self) {
        if self.is_open() {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
        self.thumbnails.clear();
        self.group = None;
        *self.state.content.borrow_mut() = None;
        self.state.hovered.set(None);
        self.state.pressed.set(None);
        self.state.event.set(None);
    }

    fn ensure_window(&mut self, dock: HWND) -> bool {
        if !self.hwnd.0.is_null() {
            return true;
        }
        unsafe {
            let Ok(module) = GetModuleHandleW(None) else {
                return false;
            };
            let instance = HINSTANCE(module.0);
            let class = w!("DesktopUI.LiveWindowPreviews");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wndproc),
                hInstance: instance,
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: class,
                ..Default::default()
            };
            RegisterClassW(&wc);
            let Ok(hwnd) = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
                class,
                w!("DesktopUI window previews"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                dock,
                None,
                instance,
                None,
            ) else {
                return false;
            };
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, (&*self.state as *const State) as isize);
            self.hwnd = hwnd;
            let round = 2u32; // DWMWCP_ROUND
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&round as *const u32).cast(),
                4,
            );
        }
        true
    }

    fn show(
        &mut self,
        dock: HWND,
        key: &str,
        windows: Vec<AppWindow>,
        layout: Layout,
        page: usize,
        light: bool,
    ) -> bool {
        if !self.ensure_window(dock) {
            return false;
        }
        self.thumbnails.clear();
        self.state.hovered.set(None);
        self.state.pressed.set(None);
        let page = page.min(layout.pages - 1);
        let start = page * layout.per_page;
        let count = (windows.len() - start).min(layout.per_page);
        let popup = layout.popup;
        // Size the real, non-layered destination before registering its live images.
        if unsafe {
            SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                popup.left,
                popup.top,
                width(popup),
                height(popup),
                SWP_NOACTIVATE,
            )
        }
        .is_err()
        {
            self.hide();
            return false;
        }
        let mut available = Vec::with_capacity(count);
        for (i, window) in windows[start..start + count].iter().enumerate() {
            let thumb = if window.current_desktop && super::shell::window_matches(window) {
                Thumbnail::new(self.hwnd, window.hwnd, layout.images[i])
            } else {
                None
            };
            available.push(thumb.is_some());
            if let Some(thumb) = thumb {
                self.thumbnails.push(thumb);
            }
        }
        *self.state.content.borrow_mut() = Some(Content {
            layout,
            windows,
            available,
            page,
            light,
        });
        self.group = Some(key.to_owned());
        self.pending = None;
        self.last_inside = Instant::now();
        unsafe {
            let _ = InvalidateRect(self.hwnd, None, false);
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        }
        true
    }

    /// Returns true only while a hover delay or an open popup needs polling.
    pub fn update(
        &mut self,
        dock: HWND,
        targets: &[Target<'_>],
        bounds: RECT,
        scale: f32,
        light: bool,
        hover_delay_ms: u32,
    ) -> bool {
        let now = Instant::now();
        let mut cursor = POINT::default();
        if unsafe { GetCursorPos(&mut cursor) }.is_err() {
            self.dismiss();
            return false;
        }
        let under_cursor = unsafe { WindowFromPoint(cursor) };
        let hovered = if under_cursor == dock {
            targets.iter().find(|target| contains(target.icon, cursor))
        } else {
            None
        };
        let hovered_key = hovered.map(|target| target.key);
        if self.blocked.as_deref() != hovered_key {
            self.blocked = None;
        }
        let event = self.state.event.take();
        if matches!(event, Some(Hit::Window(_))) {
            self.dismiss();
            return false;
        }
        if let Some(key) = self.requested.take() {
            if let Some(target) = targets.iter().find(|t| t.key == key.as_str()) {
                if self.group.as_deref() == Some(target.key) {
                    self.last_inside = now;
                    return true;
                }
                self.hide();
                let opened = Layout::for_edge(
                    bounds,
                    target.anchor,
                    target.windows.len(),
                    scale,
                    target.edge,
                )
                .is_some_and(|layout| {
                    self.show(dock, target.key, target.windows.to_vec(), layout, 0, light)
                });
                if !opened {
                    // Even if native preview creation fails, grouped click is a
                    // window picker, not the old arbitrary cycling behavior.
                    let entries: Vec<_> = target
                        .windows
                        .iter()
                        .map(|w| (w.title.clone(), w.clone()))
                        .collect();
                    if let Some(window) = super::menu::popup(dock, &entries) {
                        super::shell::activate_window(&window);
                    }
                    self.blocked = Some(key);
                }
                return opened;
            }
        }

        if self.is_open() && !unsafe { IsWindowVisible(self.hwnd).as_bool() } {
            self.dismiss();
            return false;
        }
        if let Some(key) = self.group.clone() {
            let current = targets.iter().find(|t| t.key == key.as_str());
            let over_popup = under_cursor == self.hwnd;
            if let Some(target) = current {
                if over_popup || hovered_key == Some(key.as_str()) {
                    self.last_inside = now;
                    if !over_popup && self.state.hovered.take().is_some() {
                        unsafe {
                            let _ = InvalidateRect(self.hwnd, None, false);
                        }
                    }
                    let (mut windows, mut layout, mut page, previous_light, reflow) = {
                        let c = self.state.content.borrow();
                        let c = c.as_ref().expect("open preview has content");
                        let reflow = c.needs_reflow(bounds, target.windows.len(), scale);
                        let navigation = matches!(event, Some(Hit::Previous | Hit::Next));
                        // DWM provides live imagery itself. The unchanged case
                        // needs no window/title or card copies and no thumbnail
                        // re-registration; only the pointer grace timer runs.
                        if !reflow
                            && !navigation
                            && c.light == light
                            && c.matches_windows(target.windows)
                        {
                            return true;
                        }
                        (c.windows.clone(), c.layout.clone(), c.page, c.light, reflow)
                    };
                    // Keep the cards in the same order when z-order changes.
                    windows.retain(|w| target.windows.iter().any(|new| new.hwnd == w.hwnd));
                    for w in &mut windows {
                        if let Some(new) = target.windows.iter().find(|new| new.hwnd == w.hwnd) {
                            *w = new.clone();
                        }
                    }
                    for w in target.windows {
                        if !windows.iter().any(|existing| existing.hwnd == w.hwnd) {
                            windows.push(w.clone());
                        }
                    }
                    let (changed, same_handles) = {
                        let content = self.state.content.borrow();
                        let c = content.as_ref().expect("open preview has content");
                        (
                            c.windows != windows,
                            c.windows.len() == windows.len()
                                && c.windows
                                    .iter()
                                    .zip(&windows)
                                    .all(|(old, new)| old.same_native_window(new)),
                        )
                    };
                    if reflow {
                        let Some(next) = Layout::for_edge(
                            bounds,
                            target.anchor,
                            windows.len(),
                            scale,
                            target.edge,
                        ) else {
                            self.hide();
                            return false;
                        };
                        layout = next;
                        page = page.min(layout.pages - 1);
                    }
                    let next_page = match event {
                        Some(Hit::Previous) => page.saturating_sub(1),
                        Some(Hit::Next) => (page + 1).min(layout.pages - 1),
                        _ => page,
                    };
                    if reflow || !same_handles || page != next_page {
                        if !self.show(dock, &key, windows, layout, next_page, light) {
                            self.hide();
                            return false;
                        }
                    } else if changed || light != previous_light {
                        // Title/focus changes do not require re-registering live DWM sources.
                        self.state.pressed.set(None);
                        if let Some(c) = self.state.content.borrow_mut().as_mut() {
                            c.windows = windows;
                            c.light = light;
                        }
                        unsafe {
                            let _ = InvalidateRect(self.hwnd, None, false);
                        }
                    }
                    return true;
                }
                // A short grace period bridges the gap from the icon to the popup.
                if hovered.is_none() && now.duration_since(self.last_inside) < LEAVE_DELAY {
                    if self.state.hovered.take().is_some() {
                        unsafe {
                            let _ = InvalidateRect(self.hwnd, None, false);
                        }
                    }
                    return true;
                }
            }
            self.hide();
        }

        let Some(target) = hovered else {
            self.pending = None;
            return false;
        };
        if self.blocked.as_deref() == Some(target.key) {
            return false;
        }
        if self
            .pending
            .as_ref()
            .is_none_or(|(key, _)| key.as_str() != target.key)
        {
            self.pending = Some((target.key.to_owned(), now));
        }
        if self.pending.as_ref().is_some_and(|(_, started)| {
            now.duration_since(*started) >= Duration::from_millis(u64::from(hover_delay_ms))
        }) {
            let opened = Layout::for_edge(
                bounds,
                target.anchor,
                target.windows.len(),
                scale,
                target.edge,
            )
            .is_some_and(|layout| {
                self.show(dock, target.key, target.windows.to_vec(), layout, 0, light)
            });
            if !opened {
                self.pending = None;
                self.blocked = Some(target.key.to_owned());
            }
            return opened;
        }
        true
    }
}
impl Drop for Preview {
    fn drop(&mut self) {
        self.hide();
        if !self.hwnd.0.is_null() {
            unsafe {
                SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_windows_fit_side_by_side_and_flip_at_top() {
        for scale in [1., 1.25, 1.5, 2.] {
            let screen = rect(-2560, 0, 0, 1440);
            for anchor in [rect(-1400, 1350, -1300, 1420), rect(-1400, 8, -1300, 78)] {
                let l = Layout::new(screen, anchor, 2, scale).unwrap();
                assert_eq!(l.per_page, 2);
                assert_eq!(l.pages, 1);
                assert!(l.cards[0].right < l.cards[1].left);
                assert!(l.popup.bottom <= anchor.top || l.popup.top >= anchor.bottom);
                assert!(l.popup.left >= screen.left && l.popup.right <= screen.right);
            }
        }
    }

    #[test]
    fn vertical_dock_previews_open_inward() {
        use crate::settings::DockEdge;
        let screen = rect(-1920, 0, 0, 1080);
        for (edge, anchor) in [
            (DockEdge::Left, rect(-1914, 500, -1830, 580)),
            (DockEdge::Right, rect(-90, 500, -6, 580)),
        ] {
            let l = Layout::for_edge(screen, anchor, 6, 1.25, edge).unwrap();
            assert!(l.popup.left >= screen.left && l.popup.right <= screen.right);
            assert!(l.popup.top >= screen.top && l.popup.bottom <= screen.bottom);
            assert!(l.popup.left > anchor.right || l.popup.right < anchor.left);
        }
    }

    #[test]
    fn many_windows_are_paginated_with_distinct_click_targets() {
        let layout = Layout::new(rect(0, 0, 800, 600), rect(400, 520, 470, 580), 11, 1.).unwrap();
        assert!(layout.pages > 1);
        assert!(layout.per_page * layout.pages >= 11);
        let windows = (1..=11)
            .map(|n| AppWindow {
                hwnd: n,
                owner_pid: 1,
                owner_thread: 1,
                monitor_handle: 0,
                current_desktop: true,
                title: format!("Window {n}"),
                exe: "test.exe".into(),
                app_id: None,
                minimized: false,
            })
            .collect();
        let c = Content {
            layout,
            windows,
            available: vec![],
            page: 1,
            light: false,
        };
        for (card, w) in c.layout.cards.iter().zip(c.visible()) {
            assert_eq!(
                c.hit(POINT {
                    x: card.left + 1,
                    y: card.top + 1
                }),
                Some(Hit::Window(w.hwnd))
            );
        }
        let prev = c.layout.previous;
        assert_eq!(
            c.hit(POINT {
                x: prev.left + 1,
                y: prev.top + 1
            }),
            Some(Hit::Previous)
        );
    }

    #[test]
    fn stable_preview_does_not_need_to_reflow_or_reorder() {
        let bounds = rect(0, 0, 1920, 1080);
        let layout = Layout::new(bounds, rect(900, 1000, 960, 1074), 2, 1.0).unwrap();
        let windows: Vec<_> = [100, 200]
            .into_iter()
            .map(|hwnd| AppWindow {
                hwnd,
                owner_pid: 1,
                owner_thread: 1,
                monitor_handle: 0,
                current_desktop: true,
                title: format!("Window {hwnd}"),
                exe: "test.exe".into(),
                app_id: None,
                minimized: false,
            })
            .collect();
        let c = Content {
            layout,
            windows: windows.clone(),
            available: vec![true, true],
            page: 0,
            light: false,
        };
        assert!(c.matches_windows(&windows));
        let mut reordered = windows.clone();
        reordered.reverse();
        assert!(c.matches_windows(&reordered));
        reordered[0].title.push('!');
        assert!(!c.matches_windows(&reordered));
        assert!(!c.needs_reflow(bounds, 2, 1.0));
        assert!(c.needs_reflow(bounds, 3, 1.0));
        assert!(c.needs_reflow(bounds, 2, 1.25));
        assert!(c.needs_reflow(rect(0, 0, 1280, 720), 2, 1.0));
    }

    #[test]
    fn left_and_right_cards_activate_their_own_windows() {
        let layout =
            Layout::new(rect(0, 0, 1920, 1080), rect(900, 1000, 960, 1074), 2, 1.).unwrap();
        let windows = [100, 200]
            .into_iter()
            .map(|hwnd| AppWindow {
                hwnd,
                owner_pid: 1,
                owner_thread: 1,
                monitor_handle: 0,
                current_desktop: true,
                title: format!("Window {hwnd}"),
                exe: "test.exe".into(),
                app_id: None,
                minimized: hwnd == 200,
            })
            .collect();
        let c = Content {
            layout,
            windows,
            available: vec![true, false],
            page: 0,
            light: true,
        };
        for (i, expected) in [100, 200].into_iter().enumerate() {
            let image = c.layout.images[i];
            assert_eq!(
                c.hit(POINT {
                    x: image.left + 2,
                    y: image.top + 2
                }),
                Some(Hit::Window(expected)),
            );
            let title = c.layout.titles[i];
            assert_eq!(
                c.hit(POINT {
                    x: title.left + 1,
                    y: title.top + 1
                }),
                Some(Hit::Window(expected)),
            );
        }
    }

    #[test]
    fn close_buttons_target_only_their_own_window_at_every_scale_and_page() {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let layout =
                Layout::new(rect(0, 0, 1920, 1080), rect(900, 960, 970, 1040), 12, scale).unwrap();
            let windows = (1..=12)
                .map(|hwnd| AppWindow {
                    hwnd,
                    owner_pid: 1,
                    owner_thread: 1,
                    monitor_handle: 0,
                    current_desktop: true,
                    title: format!("Window {hwnd}"),
                    exe: "test.exe".into(),
                    app_id: None,
                    minimized: hwnd % 2 == 0,
                })
                .collect::<Vec<_>>();
            for page in 0..layout.pages {
                let content = Content {
                    layout: layout.clone(),
                    windows: windows.clone(),
                    available: vec![],
                    page,
                    light: page % 2 == 0,
                };
                for (i, window) in content.visible().iter().enumerate() {
                    let close = layout.close_buttons[i];
                    let title = layout.titles[i];
                    let image = layout.images[i];
                    let card = layout.cards[i];
                    let center = |r: RECT| POINT {
                        x: (r.left + r.right) / 2,
                        y: (r.top + r.bottom) / 2,
                    };
                    assert!(close.left >= title.right);
                    assert!(close.bottom <= image.top);
                    assert!(close.right <= card.right);
                    assert_eq!(content.hit(center(close)), Some(Hit::Close(window.hwnd)));
                    assert_eq!(
                        content.hit(center(content.layout.minimize_buttons[i])),
                        Some(Hit::Minimize(window.hwnd))
                    );
                    assert_eq!(content.hit(center(title)), Some(Hit::Window(window.hwnd)));
                    assert_eq!(content.hit(center(image)), Some(Hit::Window(window.hwnd)));
                }
            }
        }
    }

    #[test]
    fn thumbnail_fits_without_stretching() {
        let image = rect(10, 20, 210, 220);
        let result = fit(image, SIZE { cx: 1600, cy: 900 });
        assert_eq!(width(result), 200);
        assert_eq!(height(result), 113);
        assert!(result.top > image.top && result.bottom < image.bottom);
    }
}
