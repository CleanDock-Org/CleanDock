
// ============================================================
// CleanDock - Shared Application Types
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
#[derive(Clone, Debug)]
pub struct AppWindow {
    /// Native Windows window handle.
    pub hwnd: isize,

    /// Window title.
    pub title: String,

    /// Full executable path.
    pub exe: PathBuf,

    /// Whether the window is minimized.
    pub minimized: bool,
}

// ============================================================
// WINDOW SNAPSHOT
// ============================================================

/// Current collection of detected application windows.
#[derive(Clone, Debug, Default)]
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

    /// Whether external power is connected.
    pub ac_online: bool,

    /// Whether the battery is charging.
    pub charging: bool,

    /// Estimated remaining battery time in seconds.
    pub secs_remaining: Option<u32>,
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
        Some(first) => {
            first.to_uppercase().collect::<String>() + chars.as_str()
        }
        None => "Unknown Application".to_string(),
    }
}