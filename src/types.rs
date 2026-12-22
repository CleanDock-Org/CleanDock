// ============================================================
// DesktopUI - Shared Application Types
//
// Plain data shared between:
// - Windows platform monitoring
// - Event bus
// - Dock interface
// - System status monitoring
// ============================================================

use std::path::{Path, PathBuf};

// ============================================================
// APPLICATION WINDOWS
// ============================================================

/// Information about a detected application window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppWindow {
    /// Native Windows window handle.
    pub hwnd: isize,
    /// Actual owner of the top-level HWND, including packaged-app frame hosts.
    pub owner_pid: u32,
    pub owner_thread: u32,
    /// Monitor handle as an opaque identity, never dereferenced by the UI.
    pub monitor_handle: isize,
    /// False only when the public virtual desktop manager confirms another desktop.
    pub current_desktop: bool,

    /// Window title.
    pub title: String,

    /// Full executable path.
    pub exe: PathBuf,
    /// Windows package/application identity, if exposed.
    pub app_id: Option<String>,

    /// Whether the window is minimized.
    pub minimized: bool,
}

impl AppWindow {
    pub fn same_native_window(&self, other: &Self) -> bool {
        self.hwnd == other.hwnd
            && self.owner_pid == other.owner_pid
            && self.owner_thread == other.owner_thread
    }
}

// ============================================================
// WINDOW SNAPSHOT
// ============================================================

/// Current collection of detected application windows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    /// Windows ordered from front to back.
    pub windows: Vec<AppWindow>,

    /// Currently foreground window handle.
    pub foreground: isize,
}

// ============================================================
// POWER STATE
// ============================================================

/// System battery and power information.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PowerState {
    /// Battery percentage (0-100).
    pub percent: Option<u8>,
    /// None means Windows could not determine whether a battery is present.
    pub battery_present: Option<bool>,
    pub ac_known: bool,
    pub battery_saver: bool,

    /// Whether external power is connected.
    pub ac_online: bool,

    /// Whether the battery is charging.
    pub charging: bool,
    pub charging_known: bool,

    /// Estimated remaining battery time in seconds.
    pub secs_remaining: Option<u32>,
}

impl PowerState {
    /// Convert Win32's sentinel values before they reach the UI.
    pub fn from_win32(flag: u8, percent: u8, ac: u8, saver: u8, lifetime: u32) -> Self {
        let present = if flag == 255 {
            None
        } else {
            Some(flag & 128 == 0)
        };
        let percent = (present != Some(false) && percent <= 100).then_some(percent);
        Self {
            percent,
            battery_present: present.or_else(|| percent.map(|_| true)),
            ac_known: ac <= 1,
            ac_online: ac == 1,
            charging_known: flag != 255,
            charging: present != Some(false) && flag != 255 && flag & 8 != 0,
            battery_saver: saver == 1,
            secs_remaining: (present != Some(false) && lifetime != u32::MAX && ac == 0)
                .then_some(lifetime),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RadioSnapshot {
    pub bluetooth: Option<bool>,
    pub wifi: Option<bool>,
    pub connected: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LauncherEntry {
    pub name: String,
    pub target: PathBuf,
    pub args: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileEntry {
    pub name: String,
    pub path: PathBuf,
    pub folder: bool,
}
#[derive(Clone, Debug, Default)]
pub struct FileSearchResult {
    pub request: u64,
    pub query: String,
    pub files: Vec<FileEntry>,
    pub busy: bool,
    pub limited: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WifiSecurity {
    Open,
    Wpa2Personal,
    Wpa3Personal,
    Other,
}
impl WifiSecurity {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Open => "Open",
            Self::Wpa2Personal => "WPA2",
            Self::Wpa3Personal => "WPA3",
            Self::Other => "Secured",
        }
    }
    pub fn can_create_profile(&self) -> bool {
        !matches!(self, Self::Other)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WifiNetwork {
    pub interface: u128,
    pub ssid: Vec<u8>,
    pub name: String,
    pub profile: Option<String>,
    pub security: WifiSecurity,
    pub signal: u32,
    pub connected: bool,
    pub connectable: bool,
}
impl WifiNetwork {
    pub fn same_network(&self, other: &Self) -> bool {
        self.interface == other.interface
            && self.ssid == other.ssid
            && self.security == other.security
    }
}
#[derive(Clone, Debug, Default)]
pub struct WifiList {
    pub networks: Vec<WifiNetwork>,
    pub busy: bool,
    pub message: Option<String>,
}

/// Password remains in memory only until passed to Windows. Debug output is redacted.
#[derive(Clone)]
pub struct WifiPassword(pub zeroize::Zeroizing<String>);
impl std::fmt::Debug for WifiPassword {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("WifiPassword([redacted])")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BluetoothEntry {
    pub id: String,
    pub name: String,
    pub paired: bool,
    pub connected: bool,
    pub can_pair: bool,
}
#[derive(Clone, Debug, Default)]
pub struct BluetoothList {
    pub devices: Vec<BluetoothEntry>,
    pub busy: bool,
    pub message: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioOutput {
    pub name: String,
    pub current: bool,
}

// ============================================================
// AUDIO STATE
// ============================================================

/// System audio information.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioState {
    /// Audio volume (0.0-1.0).
    pub level: f32,

    /// Whether audio is muted.
    pub muted: bool,

    /// Current output device name.
    pub device: String,
    pub available: bool,
}

// ============================================================
// NETWORK STATE
// ============================================================

/// System network information.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NetState {
    /// Connected Wi-Fi network name.
    pub ssid: Option<String>,

    /// Signal strength (0-100).
    pub signal: u32,

    /// Whether internet connectivity is available.
    pub internet: bool,
}

// ============================================================
// APPLICATION IDENTIFICATION
// ============================================================

/// Creates a case-insensitive application identity from its path.
pub fn key_of(path: &Path) -> String {
    path.to_string_lossy()
        .replace('/', "\\")
        .trim()
        .to_lowercase()
}

/// Creates a readable application name from its executable path.
pub fn display_name(path: &Path) -> String {
    let name = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();

    let mut chars = name.chars();

    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => "Unknown Application".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unknown_is_not_absence_or_charging() {
        let p = PowerState::from_win32(255, 255, 255, 0, u32::MAX);
        assert_eq!(p.battery_present, None);
        assert_eq!(p.percent, None);
        assert!(!p.charging && !p.ac_known && !p.charging_known);
    }
    #[test]
    fn desktop_and_charging_laptop() {
        let p = PowerState::from_win32(128, 255, 1, 0, u32::MAX);
        assert_eq!(p.battery_present, Some(false));
        assert!(p.ac_online && !p.charging);
        let p = PowerState::from_win32(8, 72, 1, 0, u32::MAX);
        assert_eq!(p.percent, Some(72));
        assert!(p.charging && p.charging_known);
    }
    #[test]
    fn full_and_battery_life() {
        let p = PowerState::from_win32(1, 100, 1, 0, u32::MAX);
        assert_eq!(p.percent, Some(100));
        assert!(!p.charging);
        let p = PowerState::from_win32(2, 45, 0, 1, 3600);
        assert_eq!(p.secs_remaining, Some(3600));
        assert!(p.battery_saver && !p.ac_online);
    }
    #[test]
    fn case_insensitive_paths() {
        assert_eq!(
            key_of(Path::new("C:/Windows/Explorer.EXE")),
            key_of(Path::new(r"c:\windows\explorer.exe"))
        );
    }
}

#[cfg(test)]
mod window_identity_tests {
    use super::*;

    #[test]
    fn reused_handle_with_different_owner_is_not_the_same_window() {
        let window = AppWindow {
            hwnd: 100,
            owner_pid: 1,
            owner_thread: 2,
            monitor_handle: 0,
            current_desktop: true,
            title: "Window".into(),
            exe: PathBuf::new(),
            app_id: None,
            minimized: false,
        };
        let mut replacement = window.clone();
        assert!(window.same_native_window(&replacement));
        replacement.owner_pid = 3;
        assert!(!window.same_native_window(&replacement));
        replacement.owner_pid = 1;
        replacement.owner_thread = 4;
        assert!(!window.same_native_window(&replacement));
    }
}
