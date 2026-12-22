//! Native Win32 popup menus (`TrackPopupMenuEx`). Modal by design, exactly like
//! Explorer's own menus.
//!
//! ```ignore
//! let choice = Menu::new()
//!     .item(Action::new("Open", Cmd::Open).default())
//!     .item(Action::new("Pin to dock", Cmd::Pin).checked(is_pinned).shortcut("Ctrl+P"))
//!     .separator()
//!     .submenu("Sort by", Menu::new()
//!         .item(Action::new("Name", Cmd::SortName).radio(by == Name))
//!         .item(Action::new("Date", Cmd::SortDate).radio(by == Date)))
//!     .item(Action::new("Remove", Cmd::Remove).enabled(can_remove))
//!     .popup(hwnd, Placement::AboveRect(icon_rect));
//! ```
//!
//! Highlights
//! * Checks, radio items, disabled items, bold default item, shortcut hints,
//!   caller-owned icons and nested submenus.
//! * Items are numbered internally, so values need not be `Clone` or `Copy`.
//! * Anchors to the cursor *or* to a rectangle (e.g. a dock icon) and keeps the
//!   menu from covering that rectangle; stays inside the work area; honors RTL.
//! * Cleans up sloppy input: leading/trailing/duplicate separators and empty
//!   submenus are dropped.
//! * Every `HMENU` is owned by an RAII guard, so no early return can leak one.
//! * A re-entrancy guard stops a second menu opening from inside the modal loop.
//! * Optional dark-mode support via [`follow_system_theme`].
//!
//! The old `popup(owner, &[(String, T)])` function is kept as a thin wrapper.
//!
//! `windows` features: `Win32_Foundation`, `Win32_Graphics_Gdi`,
//! `Win32_UI_WindowsAndMessaging`, `Win32_System_LibraryLoader`,
//! `Win32_System_SystemInformation`.
use crate::platform::wide;
use std::{cell::Cell, mem::size_of, sync::Once};
use windows::{
    core::{s, w, PCSTR, PWSTR},
    Win32::{
        Foundation::*,
        Graphics::Gdi::HBITMAP,
        System::{LibraryLoader::*, SystemInformation::OSVERSIONINFOW},
        UI::WindowsAndMessaging::*,
    },
};

// ───────────────────────────── model ─────────────────────────────

// Optional native-menu builder features are intentionally kept for future
// menus. Scope dead-code allowances to these specific API items; do not
// disable dead-code (or any other warning) for the module or crate.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Check {
    None,
    #[allow(dead_code)] // Optional native-menu capability.
    Check,
    Radio,
}

/// One clickable entry. Build with [`Action::new`] and the chained setters.
pub struct Action<T> {
    label: String,
    value: T,
    enabled: bool,
    check: Check,
    default: bool,
    shortcut: Option<String>,
    icon: Option<HBITMAP>,
}

impl<T> Action<T> {
    /// `&` in `label` marks a keyboard mnemonic, as usual for Win32 menus.
    pub fn new(label: impl Into<String>, value: T) -> Self {
        Self {
            label: label.into(),
            value,
            enabled: true,
            check: Check::None,
            default: false,
            shortcut: None,
            icon: None,
        }
    }

    /// Like [`Action::new`] but for dynamic text (file names, titles): `&` is
    /// shown literally instead of swallowing the next letter.
    #[allow(dead_code)]
    pub fn literal(label: &str, value: T) -> Self {
        Self::new(escape_mnemonics(label), value)
    }

    #[allow(dead_code)]
    pub fn enabled(mut self, on: bool) -> Self {
        self.enabled = on;
        self
    }
    #[allow(dead_code)]
    pub fn disabled(self) -> Self {
        self.enabled(false)
    }
    /// Check mark when `on`.
    #[allow(dead_code)]
    pub fn checked(mut self, on: bool) -> Self {
        self.check = if on { Check::Check } else { Check::None };
        self
    }
    /// Radio bullet when `on` (for mutually exclusive choices).
    #[allow(dead_code)]
    pub fn radio(mut self, on: bool) -> Self {
        self.check = if on { Check::Radio } else { Check::None };
        self
    }
    /// Draw in bold: the action a double-click would perform.
    #[allow(dead_code)]
    pub fn default(mut self) -> Self {
        self.default = true;
        self
    }
    /// Right-aligned hint text, e.g. `"Ctrl+P"`. Display only; it doesn't bind a key.
    #[allow(dead_code)]
    pub fn shortcut(mut self, hint: impl Into<String>) -> Self {
        self.shortcut = Some(hint.into());
        self
    }
    /// A bitmap shown beside the label. Not owned: keep it alive until the menu closes.
    #[allow(dead_code)]
    pub fn icon(mut self, bitmap: HBITMAP) -> Self {
        self.icon = Some(bitmap);
        self
    }
}

enum Item<T> {
    Action(Action<T>),
    Separator,
    #[allow(dead_code)] // Optional native-menu capability.
    Submenu {
        label: String,
        enabled: bool,
        items: Vec<Item<T>>,
    },
}

pub struct Menu<T> {
    items: Vec<Item<T>>,
}

impl<T> Default for Menu<T> {
    fn default() -> Self {
        Self { items: Vec::new() }
    }
}

/// Where the menu appears.
#[derive(Clone, Copy, Debug)]
pub enum Placement {
    /// Centered above the cursor, `gap` pixels clear of it.
    Cursor { gap: i32 },
    /// Centered above `rect` (screen coordinates) without covering it.
    #[allow(dead_code)] // Optional native-menu capability.
    AboveRect(RECT),
    /// Centered below `rect` (screen coordinates) without covering it.
    #[allow(dead_code)] // Optional native-menu capability.
    BelowRect(RECT),
}

impl Default for Placement {
    fn default() -> Self {
        Placement::Cursor { gap: 8 }
    }
}

/// Doubles `&` so dynamic text isn't interpreted as a mnemonic marker.
pub fn escape_mnemonics(s: &str) -> String {
    s.replace('&', "&&")
}

impl<T> Menu<T> {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn item(mut self, action: Action<T>) -> Self {
        self.items.push(Item::Action(action));
        self
    }
    /// Shorthand for `.item(Action::new(label, value))`.
    pub fn add(self, label: impl Into<String>, value: T) -> Self {
        self.item(Action::new(label, value))
    }
    pub fn separator(mut self) -> Self {
        self.items.push(Item::Separator);
        self
    }
    #[allow(dead_code)]
    pub fn submenu(self, label: impl Into<String>, menu: Menu<T>) -> Self {
        self.submenu_enabled(label, true, menu)
    }
    #[allow(dead_code)]
    pub fn submenu_enabled(
        mut self,
        label: impl Into<String>,
        enabled: bool,
        menu: Menu<T>,
    ) -> Self {
        self.items.push(Item::Submenu {
            label: label.into(),
            enabled,
            items: menu.items,
        });
        self
    }
    /// Appends `f(self)` only when `cond` holds, so conditional entries don't break the chain.
    #[allow(dead_code)]
    pub fn when(self, cond: bool, f: impl FnOnce(Self) -> Self) -> Self {
        if cond {
            f(self)
        } else {
            self
        }
    }

    /// Shows the menu and blocks until it closes. Returns the chosen value, or
    /// `None` if dismissed (or if another menu is already open on this thread).
    /// Call from the thread that owns `owner`.
    pub fn popup(self, owner: HWND, placement: Placement) -> Option<T> {
        let items = normalize(self.items);
        if items.is_empty() {
            return None;
        }
        let _open = OpenGuard::enter()?;
        let _health_modal = crate::platform::health_monitor::modal();
        unsafe {
            let mut values = Vec::new();
            let menu = build(items, &mut values)?;
            if values.is_empty() {
                return None;
            }

            let (x, y, align, exclude) = match placement {
                Placement::Cursor { gap } => {
                    let mut pt = POINT::default();
                    let _ = GetCursorPos(&mut pt);
                    (pt.x, pt.y - gap, TPM_BOTTOMALIGN | TPM_CENTERALIGN, None)
                }
                Placement::AboveRect(r) => (
                    (r.left + r.right) / 2,
                    r.top,
                    TPM_BOTTOMALIGN | TPM_CENTERALIGN,
                    Some(r),
                ),
                Placement::BelowRect(r) => (
                    (r.left + r.right) / 2,
                    r.bottom,
                    TPM_TOPALIGN | TPM_CENTERALIGN,
                    Some(r),
                ),
            };
            let mut flags = align | TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_WORKAREA;
            if (GetWindowLongW(owner, GWL_EXSTYLE) as u32) & WS_EX_LAYOUTRTL.0 != 0 {
                flags |= TPM_LAYOUTRTL;
            }
            let params = exclude.map(|rc| TPMPARAMS {
                cbSize: size_of::<TPMPARAMS>() as u32,
                rcExclude: rc,
            });

            let _ = SetForegroundWindow(owner); // required so the menu dismisses on outside click
            let cmd = TrackPopupMenuEx(
                menu.0,
                flags.0,
                x,
                y,
                owner,
                params.as_ref().map(|p| p as *const TPMPARAMS),
            );
            // Documented companion to the foreground trick: lets the owner's
            // message loop settle so the next click isn't swallowed.
            let _ = PostMessageW(owner, WM_NULL, WPARAM(0), LPARAM(0));
            drop(menu); // destroys the root and every attached submenu

            let id = cmd.0 as usize;
            // IDs are 1-based positions in `values`; 0 means "dismissed".
            (id >= 1 && id <= values.len()).then(|| values.swap_remove(id - 1))
        }
    }
}

/// Backwards-compatible entry point. Entries labelled `"-"` are separators.
pub fn popup<T: Clone>(owner: HWND, entries: &[(String, T)]) -> Option<T> {
    let mut menu = Menu::new();
    for (label, value) in entries {
        menu = if label == "-" {
            menu.separator()
        } else {
            menu.add(label.clone(), value.clone())
        };
    }
    menu.popup(owner, Placement::default())
}

// ───────────────────────────── internals ─────────────────────────────

/// Drops leading, trailing and doubled separators and empty submenus.
fn normalize<T>(items: Vec<Item<T>>) -> Vec<Item<T>> {
    let mut out: Vec<Item<T>> = Vec::with_capacity(items.len());
    for item in items {
        match item {
            Item::Separator => {
                if !matches!(out.last(), None | Some(Item::Separator)) {
                    out.push(Item::Separator);
                }
            }
            Item::Submenu {
                label,
                enabled,
                items,
            } => {
                let items = normalize(items);
                if !items.is_empty() {
                    out.push(Item::Submenu {
                        label,
                        enabled,
                        items,
                    });
                }
            }
            action => out.push(action),
        }
    }
    while matches!(out.last(), Some(Item::Separator)) {
        out.pop();
    }
    out
}

/// Owns an `HMENU` and destroys it on drop (which also destroys attached submenus).
struct OwnedMenu(HMENU);

impl OwnedMenu {
    fn new() -> Option<Self> {
        unsafe { CreatePopupMenu().ok() }.map(Self)
    }
    /// Hands ownership to the parent menu it was attached to.
    fn release(self) -> HMENU {
        let h = self.0;
        std::mem::forget(self);
        h
    }
}

impl Drop for OwnedMenu {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyMenu(self.0);
        }
    }
}

/// Builds the native menu. Action values are moved into `values`; an action's
/// command id is its 1-based index there.
unsafe fn build<T>(items: Vec<Item<T>>, values: &mut Vec<T>) -> Option<OwnedMenu> {
    let menu = OwnedMenu::new()?;
    let mut position = 0u32;

    for item in items {
        let mut info = MENUITEMINFOW {
            cbSize: size_of::<MENUITEMINFOW>() as u32,
            ..Default::default()
        };
        let mut text: Vec<u16>; // must outlive InsertMenuItemW below
        let mut child: Option<OwnedMenu> = None;
        let mut pushed = false;

        match item {
            Item::Separator => {
                info.fMask = MIIM_FTYPE;
                info.fType = MFT_SEPARATOR;
            }
            Item::Submenu {
                label,
                enabled,
                items,
            } => {
                let Some(sub) = build(items, values) else {
                    continue;
                };
                text = wide(&label);
                info.fMask = MIIM_FTYPE | MIIM_STATE | MIIM_STRING | MIIM_SUBMENU;
                info.fType = MFT_STRING;
                info.fState = if enabled { MFS_ENABLED } else { MFS_DISABLED };
                info.hSubMenu = sub.0;
                info.dwTypeData = PWSTR(text.as_mut_ptr());
                child = Some(sub);
            }
            Item::Action(a) => {
                let label = match &a.shortcut {
                    Some(hint) => format!("{}\t{hint}", a.label), // tab right-aligns the hint
                    None => a.label,
                };
                text = wide(&label);
                values.push(a.value);
                pushed = true;

                info.fMask = MIIM_FTYPE | MIIM_STATE | MIIM_ID | MIIM_STRING;
                info.fType = if a.check == Check::Radio {
                    MFT_STRING | MFT_RADIOCHECK
                } else {
                    MFT_STRING
                };
                info.fState = if a.enabled { MFS_ENABLED } else { MFS_DISABLED };
                if a.check != Check::None {
                    info.fState |= MFS_CHECKED;
                }
                if a.default {
                    info.fState |= MFS_DEFAULT;
                }
                info.wID = values.len() as u32;
                info.dwTypeData = PWSTR(text.as_mut_ptr());
                if let Some(bitmap) = a.icon {
                    info.fMask |= MIIM_BITMAP;
                    info.hbmpItem = bitmap;
                }
            }
        }

        if InsertMenuItemW(menu.0, position, true, &info).is_ok() {
            position += 1;
            if let Some(sub) = child {
                sub.release(); // now owned by `menu`
            }
        } else {
            if pushed {
                values.pop(); // keep ids contiguous
            }
            // An unattached `child` is destroyed by its own guard here.
        }
    }
    Some(menu)
}

thread_local! {
    static MENU_OPEN: Cell<bool> = const { Cell::new(false) };
}

/// The modal loop keeps pumping messages, so a handler could try to open another
/// menu; refuse instead of nesting.
struct OpenGuard;
impl OpenGuard {
    fn enter() -> Option<Self> {
        MENU_OPEN.with(|open| (!open.replace(true)).then_some(Self))
    }
}
impl Drop for OpenGuard {
    fn drop(&mut self) {
        MENU_OPEN.with(|open| open.set(false));
    }
}

// ───────────────────────────── dark mode ─────────────────────────────

/// Opt this process's native menus into following the system light/dark setting.
///
/// Uses undocumented `uxtheme.dll` ordinals (the same ones Explorer uses), so it
/// is gated on Windows 10 1903+ and silently does nothing if anything is missing.
/// Call once at startup, before showing any menu. Safe to call repeatedly.
#[allow(dead_code)] // Optional native fallback theme API; modern menus use the dock theme.
pub fn follow_system_theme() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| unsafe {
        type RtlGetVersion = unsafe extern "system" fn(*mut OSVERSIONINFOW) -> i32;
        let Ok(ntdll) = GetModuleHandleW(w!("ntdll.dll")) else {
            return;
        };
        let Some(rtl) = GetProcAddress(ntdll, s!("RtlGetVersion")) else {
            return;
        };
        let rtl: RtlGetVersion = std::mem::transmute(rtl);
        let mut version = OSVERSIONINFOW {
            dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
            ..Default::default()
        };
        if rtl(&mut version) != 0 || version.dwBuildNumber < 18362 {
            return;
        }
        let Ok(uxtheme) = LoadLibraryExW(w!("uxtheme.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)
        else {
            return;
        };
        let (Some(set_mode), Some(flush)) = (
            GetProcAddress(uxtheme, PCSTR(135 as *const u8)), // SetPreferredAppMode
            GetProcAddress(uxtheme, PCSTR(136 as *const u8)), // FlushMenuThemes
        ) else {
            return;
        };
        let set_mode: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(set_mode);
        let flush: unsafe extern "system" fn() = std::mem::transmute(flush);
        set_mode(1); // AllowDark: follow the system setting
        flush();
    });
}

// ───────────────────────────── tests ─────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn labels<T>(items: &[Item<T>]) -> Vec<String> {
        items
            .iter()
            .map(|i| match i {
                Item::Action(a) => a.label.clone(),
                Item::Separator => "-".into(),
                Item::Submenu { label, items, .. } => {
                    format!("{label}[{}]", labels(items).join(","))
                }
            })
            .collect()
    }

    #[test]
    fn normalize_trims_and_collapses_separators() {
        let menu = Menu::new()
            .separator()
            .add("A", 1)
            .separator()
            .separator()
            .add("B", 2)
            .separator();
        assert_eq!(labels(&normalize(menu.items)), ["A", "-", "B"]);
    }

    #[test]
    fn normalize_drops_empty_submenus_recursively() {
        let menu = Menu::new()
            .add("A", 1)
            .submenu("Empty", Menu::new().separator())
            .separator()
            .submenu("Sub", Menu::new().separator().add("X", 2));
        assert_eq!(labels(&normalize(menu.items)), ["A", "-", "Sub[X]"]);
    }

    #[test]
    fn mnemonics_are_escaped_for_dynamic_text() {
        assert_eq!(escape_mnemonics("Tom & Jerry.mp3"), "Tom && Jerry.mp3");
        assert_eq!(Action::literal("R&B", ()).label, "R&&B");
        assert_eq!(Action::new("&Open", ()).label, "&Open");
    }

    #[test]
    fn when_applies_conditionally() {
        let on = Menu::new().when(true, |m| m.add("A", 1));
        let off = Menu::new().when(false, |m| m.add("A", 1));
        assert_eq!((on.items.len(), off.items.len()), (1, 0));
    }

    #[test]
    fn reentrancy_guard_is_exclusive_and_releases() {
        let first = OpenGuard::enter();
        assert!(first.is_some());
        assert!(OpenGuard::enter().is_none());
        drop(first);
        assert!(OpenGuard::enter().is_some());
    }
}

// Native positioning, keyboard navigation and dismissal with DesktopUI-painted
// rows instead of the small legacy menu font and system-colored background.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    Separator,
    Window,
    Open,
    Shield,
    Pin,
    Unpin,
    Folder,
    Info,
    Close,
    Lock,
    Sleep,
    Power,
    Restart,
    SignOut,
}

impl Glyph {
    fn code(self) -> &'static str {
        // Segoe MDL2 Assets is installed on supported Windows 11 systems.
        match self {
            Self::Separator => "",
            Self::Window => "\u{e737}",
            Self::Open => "\u{e8e5}",
            Self::Shield => "\u{e7ef}",
            Self::Pin => "\u{e718}",
            Self::Unpin => "\u{e77a}",
            Self::Folder => "\u{e8b7}",
            Self::Info => "\u{e946}",
            Self::Close => "\u{e711}",
            Self::Lock => "\u{e72e}",
            Self::Sleep => "\u{e708}",
            Self::Power => "\u{e7e8}",
            Self::Restart => "\u{e777}",
            Self::SignOut => "\u{f3b1}",
        }
    }

    fn power_action(self) -> bool {
        matches!(
            self,
            Self::Lock | Self::Sleep | Self::Power | Self::Restart | Self::SignOut
        )
    }

    fn destructive(self) -> bool {
        matches!(
            self,
            Self::Close | Self::Power | Self::Restart | Self::SignOut
        )
    }
}

mod modern {
    use super::*;
    use windows::Win32::{
        Graphics::Gdi::*,
        UI::{
            Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODS_SELECTED, ODT_MENU},
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        },
    };

    const SUBCLASS: usize = 0x4344_4d4e;
    const ROW_TAG: usize = 0x4344_0000;

    struct Style {
        rows: Vec<(String, Glyph)>,
        light: bool,
        scale: f32,
        // Power options are compact and neutral, independent of the wider
        // application-context menu's color treatment.
        power: bool,
    }

    fn color(r: u8, g: u8, b: u8) -> COLORREF {
        COLORREF(r as u32 | ((g as u32) << 8) | ((b as u32) << 16))
    }

    impl Style {
        fn px(&self, n: f32) -> i32 {
            (n * self.scale).round() as i32
        }

        fn background(&self) -> COLORREF {
            if self.power {
                return if self.light {
                    color(248, 248, 248)
                } else {
                    color(43, 43, 43)
                };
            }
            if self.light {
                color(250, 250, 252)
            } else {
                color(26, 29, 35)
            }
        }

        fn selection(&self) -> COLORREF {
            if self.power {
                return if self.light {
                    color(228, 228, 228)
                } else {
                    color(66, 66, 66)
                };
            }
            if self.light {
                color(222, 234, 249)
            } else {
                color(48, 66, 87)
            }
        }

        fn text(&self, glyph: Glyph) -> COLORREF {
            // A uniform, high-contrast foreground for the power menu. The
            // distinct power glyphs identify each action without red labels.
            if self.power {
                return if self.light {
                    color(28, 28, 28)
                } else {
                    color(245, 245, 245)
                };
            }
            match (self.light, glyph.destructive()) {
                (true, true) => color(163, 44, 46),
                (false, true) => color(255, 145, 139),
                (true, false) => color(24, 28, 36),
                (false, false) => color(245, 246, 249),
            }
        }

        fn divider(&self) -> COLORREF {
            if self.light {
                color(218, 223, 231)
            } else {
                color(67, 73, 86)
            }
        }

        fn row_width(&self) -> u32 {
            self.px(if self.power { 146.0 } else { 240.0 }) as u32
        }

        fn row_height(&self, glyph: Glyph) -> u32 {
            self.px(if glyph == Glyph::Separator {
                10.0
            } else if self.power {
                32.0
            } else {
                36.0
            }) as u32
        }

        fn row(&self, data: usize) -> Option<&(String, Glyph)> {
            self.rows.get(data.checked_sub(ROW_TAG + 1)?)
        }
    }

    struct Brush(HBRUSH);
    impl Brush {
        unsafe fn new(c: COLORREF) -> Self {
            Self(CreateSolidBrush(c))
        }
    }
    impl Drop for Brush {
        fn drop(&mut self) {
            if !self.0 .0.is_null() {
                unsafe {
                    let _ = DeleteObject(HGDIOBJ(self.0 .0));
                }
            }
        }
    }

    struct Subclass(HWND);
    impl Drop for Subclass {
        fn drop(&mut self) {
            unsafe {
                let _ = RemoveWindowSubclass(self.0, Some(proc), SUBCLASS);
            }
        }
    }

    unsafe fn fill(dc: HDC, r: RECT, c: COLORREF) {
        let brush = Brush::new(c);
        if !brush.0 .0.is_null() {
            FillRect(dc, &r, brush.0);
        }
    }

    unsafe fn rounded(dc: HDC, r: RECT, radius: i32, c: COLORREF) {
        let brush = Brush::new(c);
        if !brush.0 .0.is_null() {
            let old_brush = SelectObject(dc, HGDIOBJ(brush.0 .0));
            let old_pen = SelectObject(dc, GetStockObject(NULL_PEN));
            let _ = RoundRect(dc, r.left, r.top, r.right, r.bottom, radius, radius);
            SelectObject(dc, old_pen);
            SelectObject(dc, old_brush);
        }
    }

    unsafe fn text(
        dc: HDC,
        label: &str,
        mut r: RECT,
        fg: COLORREF,
        face: &str,
        height: i32,
        alignment: DRAW_TEXT_FORMAT,
    ) {
        let mut lf = LOGFONTW {
            lfHeight: -height,
            lfWeight: 400,
            ..Default::default()
        };
        for (dst, src) in lf.lfFaceName.iter_mut().zip(face.encode_utf16()) {
            *dst = src;
        }
        let font = CreateFontIndirectW(&lf);
        let old_font = if font.0.is_null() {
            SelectObject(dc, GetStockObject(DEFAULT_GUI_FONT))
        } else {
            SelectObject(dc, HGDIOBJ(font.0))
        };
        let saved = SaveDC(dc);
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, fg);
        let mut chars: Vec<u16> = label.encode_utf16().collect();
        DrawTextW(
            dc,
            &mut chars,
            &mut r,
            alignment | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
        if saved != 0 {
            let _ = RestoreDC(dc, saved);
        }
        SelectObject(dc, old_font);
        if !font.0.is_null() {
            let _ = DeleteObject(HGDIOBJ(font.0));
        }
    }

    unsafe fn draw(style: &Style, item: &DRAWITEMSTRUCT, label: &str, glyph: Glyph) {
        let dc = item.hDC;
        let r = item.rcItem;
        let px = |n| style.px(n);
        fill(dc, r, style.background());
        if glyph == Glyph::Separator {
            let y = (r.top + r.bottom) / 2;
            fill(
                dc,
                RECT {
                    left: r.left + px(12.0),
                    right: r.right - px(12.0),
                    top: y,
                    bottom: y + px(1.0).max(1),
                },
                style.divider(),
            );
            return;
        }
        if item.itemState.0 & ODS_SELECTED.0 != 0 {
            rounded(
                dc,
                RECT {
                    left: r.left + px(4.0),
                    right: r.right - px(4.0),
                    top: r.top + px(if style.power { 1.5 } else { 2.0 }),
                    bottom: r.bottom - px(if style.power { 1.5 } else { 2.0 }),
                },
                px(if style.power { 8.0 } else { 12.0 }),
                style.selection(),
            );
        }
        let fg = style.text(glyph);
        let (icon_left, icon_right, label_left, label_right) = if style.power {
            (7.0, 29.0, 38.0, 9.0)
        } else {
            (9.0, 35.0, 42.0, 12.0)
        };
        text(
            dc,
            glyph.code(),
            RECT {
                left: r.left + px(icon_left),
                right: r.left + px(icon_right),
                top: r.top,
                bottom: r.bottom,
            },
            fg,
            "Segoe MDL2 Assets",
            px(16.0),
            DT_CENTER,
        );
        text(
            dc,
            label,
            RECT {
                left: r.left + px(label_left),
                right: r.right - px(label_right),
                top: r.top,
                bottom: r.bottom,
            },
            fg,
            "Segoe UI",
            px(14.0),
            DT_LEFT,
        );
    }

    unsafe extern "system" fn proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _subclass_id: usize,
        data: usize,
    ) -> LRESULT {
        // Only consume messages belonging to these menu rows. Forward all other
        // owner-draw controls and normal window messages to the original proc.
        if data != 0 && wparam.0 == 0 && lparam.0 != 0 {
            let style = &*(data as *const Style);
            match message {
                WM_MEASUREITEM => {
                    let item = &mut *(lparam.0 as *mut MEASUREITEMSTRUCT);
                    if item.CtlType == ODT_MENU {
                        if let Some((_, glyph)) = style.row(item.itemData) {
                            item.itemWidth = style.row_width();
                            item.itemHeight = style.row_height(*glyph);
                            return LRESULT(1);
                        }
                    }
                }
                WM_DRAWITEM => {
                    let item = &*(lparam.0 as *const DRAWITEMSTRUCT);
                    if item.CtlType == ODT_MENU {
                        if let Some((label, glyph)) = style.row(item.itemData) {
                            draw(style, item, label, *glyph);
                            return LRESULT(1);
                        }
                    }
                }
                _ => {}
            }
        }
        DefSubclassProc(hwnd, message, wparam, lparam)
    }

    pub(super) fn show<T: Clone>(
        owner: HWND,
        entries: &[(String, T, Glyph)],
        light: bool,
        scale: f32,
    ) -> Option<Option<T>> {
        let _open = OpenGuard::enter()?;
        let _health_modal = crate::platform::health_monitor::modal();
        // Keep the immutable row data, menu and background brush alive until
        // the modal menu returns and the owner subclass has been removed.
        let style = Style {
            rows: entries
                .iter()
                .map(|(label, _, glyph)| (label.clone(), *glyph))
                .collect(),
            light,
            power: !entries.is_empty() && entries.iter().all(|(_, _, glyph)| glyph.power_action()),
            scale: if scale.is_finite() {
                scale.clamp(0.75, 4.0)
            } else {
                1.0
            },
        };
        unsafe {
            let brush = Brush::new(style.background());
            let menu = OwnedMenu::new()?;
            if brush.0 .0.is_null() {
                return None;
            }
            let info = MENUINFO {
                cbSize: size_of::<MENUINFO>() as u32,
                fMask: MIM_BACKGROUND | MIM_STYLE,
                dwStyle: MNS_NOCHECK,
                hbrBack: brush.0,
                ..Default::default()
            };
            let _ = SetMenuInfo(menu.0, &info);
            for (i, (label, _, glyph)) in entries.iter().enumerate() {
                let mut name = wide(label);
                let item = MENUITEMINFOW {
                    cbSize: size_of::<MENUITEMINFOW>() as u32,
                    fMask: MIIM_FTYPE | MIIM_STATE | MIIM_ID | MIIM_DATA | MIIM_STRING,
                    fType: MFT_OWNERDRAW,
                    fState: if *glyph == Glyph::Separator {
                        MFS_DISABLED
                    } else {
                        MFS_ENABLED
                    },
                    wID: (i + 1) as u32,
                    dwItemData: ROW_TAG + i + 1,
                    dwTypeData: PWSTR(name.as_mut_ptr()),
                    ..Default::default()
                };
                InsertMenuItemW(menu.0, i as u32, true, &item).ok()?;
            }
            if !SetWindowSubclass(owner, Some(proc), SUBCLASS, &style as *const Style as usize)
                .as_bool()
            {
                return None;
            }
            let subclass = Subclass(owner);
            let mut pt = POINT::default();
            GetCursorPos(&mut pt).ok()?;
            let _ = SetForegroundWindow(owner);
            let flags =
                TPM_BOTTOMALIGN | TPM_CENTERALIGN | TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_WORKAREA;
            let id = TrackPopupMenuEx(menu.0, flags.0, pt.x, pt.y - style.px(8.0), owner, None).0
                as usize;
            let _ = PostMessageW(owner, WM_NULL, WPARAM(0), LPARAM(0));
            drop(menu);
            drop(subclass);
            Some(super::modern_choice(entries, id))
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn power_menu_is_compact_and_neutral_in_both_themes() {
            for light in [false, true] {
                let power = Style {
                    rows: Vec::new(),
                    light,
                    scale: 1.25,
                    power: true,
                };
                let context = Style {
                    rows: Vec::new(),
                    light,
                    scale: 1.25,
                    power: false,
                };
                assert!(power.row_width() < context.row_width());
                assert_eq!(power.row_height(Glyph::Power), 40);
                assert_eq!(power.text(Glyph::Lock), power.text(Glyph::Power));
                assert_eq!(power.text(Glyph::Sleep), power.text(Glyph::Restart));
                assert_eq!(power.text(Glyph::Lock), power.text(Glyph::SignOut));
                assert_ne!(context.text(Glyph::Open), context.text(Glyph::Close));
                assert_ne!(power.background(), power.selection());
            }
        }
    }
}

fn modern_choice<T: Clone>(entries: &[(String, T, Glyph)], id: usize) -> Option<T> {
    id.checked_sub(1)
        .and_then(|index| entries.get(index))
        .filter(|(_, _, glyph)| *glyph != Glyph::Separator)
        .map(|(_, value, _)| value.clone())
}

#[cfg(test)]
mod modern_tests {
    use super::*;

    #[test]
    fn modern_menu_rejects_cancel_separator_and_invalid_command() {
        let entries = [
            ("Open".into(), 1, Glyph::Open),
            ("-".into(), 2, Glyph::Separator),
            ("Close".into(), 3, Glyph::Close),
        ];
        assert_eq!(modern_choice(&entries, 0), None);
        assert_eq!(modern_choice(&entries, 1), Some(1));
        assert_eq!(modern_choice(&entries, 2), None);
        assert_eq!(modern_choice(&entries, 3), Some(3));
        assert_eq!(modern_choice(&entries, 4), None);
    }
}

/// Keep native fallback behavior if the custom renderer cannot initialize.
/// A cancelled modern menu does not open a second menu.
pub fn modern_popup<T: Clone>(
    owner: HWND,
    entries: &[(String, T, Glyph)],
    light: bool,
    scale: f32,
) -> Option<T> {
    match modern::show(owner, entries, light, scale) {
        Some(choice) => choice,
        None => {
            let fallback: Vec<_> = entries
                .iter()
                .map(|(name, value, glyph)| {
                    let label = if *glyph == Glyph::Separator {
                        "-".into()
                    } else {
                        escape_mnemonics(name)
                    };
                    (label, value.clone())
                })
                .collect();
            popup(owner, &fallback)
        }
    }
}
