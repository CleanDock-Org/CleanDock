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
    core::{s, w, PCSTR, PCWSTR, PWSTR},
    Win32::{
        Foundation::*,
        Graphics::Gdi::HBITMAP,
        System::{LibraryLoader::*, SystemInformation::OSVERSIONINFOW},
        UI::WindowsAndMessaging::*,
    },
};

// ───────────────────────────── model ─────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Check {
    None,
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
    pub fn literal(label: &str, value: T) -> Self {
        Self::new(escape_mnemonics(label), value)
    }

    pub fn enabled(mut self, on: bool) -> Self {
        self.enabled = on;
        self
    }
    pub fn disabled(self) -> Self {
        self.enabled(false)
    }
    /// Check mark when `on`.
    pub fn checked(mut self, on: bool) -> Self {
        self.check = if on { Check::Check } else { Check::None };
        self
    }
    /// Radio bullet when `on` (for mutually exclusive choices).
    pub fn radio(mut self, on: bool) -> Self {
        self.check = if on { Check::Radio } else { Check::None };
        self
    }
    /// Draw in bold: the action a double-click would perform.
    pub fn default(mut self) -> Self {
        self.default = true;
        self
    }
    /// Right-aligned hint text, e.g. `"Ctrl+P"`. Display only; it doesn't bind a key.
    pub fn shortcut(mut self, hint: impl Into<String>) -> Self {
        self.shortcut = Some(hint.into());
        self
    }
    /// A bitmap shown beside the label. Not owned: keep it alive until the menu closes.
    pub fn icon(mut self, bitmap: HBITMAP) -> Self {
        self.icon = Some(bitmap);
        self
    }
}

enum Item<T> {
    Action(Action<T>),
    Separator,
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
    AboveRect(RECT),
    /// Centered below `rect` (screen coordinates) without covering it.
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
    pub fn submenu(self, label: impl Into<String>, menu: Menu<T>) -> Self {
        self.submenu_enabled(label, true, menu)
    }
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
        let mut text: Vec<u16> = Vec::new(); // must outlive InsertMenuItemW below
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
