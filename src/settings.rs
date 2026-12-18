//! Validated settings, forward-compatible via `#[serde(default)]`, written atomically.
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

pub const SCHEMA_VERSION: u32 = 3;

const DEFAULT_ICON_SIZE: f32 = 48.0;
const DEFAULT_MAGNIFICATION: f32 = 1.35;
const DEFAULT_OPACITY: u8 = 88;
const DEFAULT_DOCK_X: f32 = 0.5;
const DEFAULT_DOCK_Y: f32 = 1.0;

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
pub enum Mode {
    /// Floating dock; Windows taskbar untouched.
    #[default]
    Floating,
    /// Windows taskbar set to auto-hide (documented ABM_SETSTATE); restored on exit.
    Replacement,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PinnedApp {
    pub name: String,
    pub path: PathBuf,
    #[serde(default)]
    pub args: String,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub version: u32,
    pub mode: Mode,
    pub icon_size: f32,
    pub magnification: f32,
    pub monitor: usize,
    pub dock_x: f32,
    pub dock_y: f32,
    pub theme: Theme,
    pub opacity: u8,
    pub reserve_space: bool,
    pub remap_windows_key: bool,
    pub hide_native_taskbar: bool,
    pub animations: bool,
    pub compact_rendering: bool,
    pub show_running: bool,
    pub show_tooltips: bool,
    pub show_clock: bool,
    pub auto_check_updates: bool,
    pub pinned: Vec<PinnedApp>,
}

impl Default for Settings {
    fn default() -> Self {
        let win = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
        Self {
            version: SCHEMA_VERSION,
            mode: Mode::Floating,
            icon_size: DEFAULT_ICON_SIZE,
            magnification: DEFAULT_MAGNIFICATION,
            monitor: 0,
            dock_x: DEFAULT_DOCK_X,
            dock_y: DEFAULT_DOCK_Y,
            theme: Theme::System,
            opacity: DEFAULT_OPACITY,
            reserve_space: false,
            remap_windows_key: true,
            hide_native_taskbar: true,
            animations: true,
            compact_rendering: true,
            show_running: true,
            show_tooltips: true,
            show_clock: true,
            auto_check_updates: true,
            pinned: vec![
                PinnedApp {
                    name: "File Explorer".into(),
                    path: PathBuf::from(format!("{win}\\explorer.exe")),
                    args: String::new(),
                },
                PinnedApp {
                    name: "Notepad".into(),
                    path: PathBuf::from(format!("{win}\\notepad.exe")),
                    args: String::new(),
                },
            ],
        }
    }
}

pub fn dir() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("CleanDock")
}

/// Clamp `v` into `[lo, hi]`, or return `fallback` if it is NaN/infinite.
fn clamp_finite(v: f32, lo: f32, hi: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v.clamp(lo, hi)
    } else {
        fallback
    }
}

/// Atomically replace `to` with `from`.
#[cfg(windows)]
fn replace_file(from: &Path, to: &Path) -> Result<()> {
    // MoveFileEx can replace an existing destination on Windows atomically.
    let from = crate::platform::wide(from);
    let to = crate::platform::wide(to);
    unsafe {
        use windows::{core::PCWSTR, Win32::Storage::FileSystem::*};
        MoveFileExW(
            PCWSTR(from.as_ptr()),
            PCWSTR(to.as_ptr()),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
        .context("atomic settings replace")?;
    }
    Ok(())
}

#[cfg(not(windows))]
fn replace_file(from: &Path, to: &Path) -> Result<()> {
    fs::rename(from, to).context("atomic settings replace")
}

/// Move an unreadable settings file aside so it is never silently overwritten.
fn quarantine(p: &Path) {
    let bad = p.with_extension("toml.bad");
    if let Err(e) = fs::rename(p, &bad) {
        tracing::warn!("could not back up corrupt settings to {}: {e}", bad.display());
    }
}

impl Settings {
    pub fn edge_suppression_enabled(&self) -> bool {
        self.mode == Mode::Replacement && self.hide_native_taskbar
    }
    pub fn windows_key_enabled(&self) -> bool {
        self.mode == Mode::Replacement && self.remap_windows_key
    }
    pub fn path() -> PathBuf {
        dir().join("settings.toml")
    }

    fn validate(mut self) -> Self {
        self.icon_size = clamp_finite(self.icon_size, 28.0, 80.0, DEFAULT_ICON_SIZE);
        self.magnification = clamp_finite(self.magnification, 1.0, 1.8, DEFAULT_MAGNIFICATION);
        self.opacity = self.opacity.clamp(60, 100);
        self.dock_x = clamp_finite(self.dock_x, 0.0, 1.0, DEFAULT_DOCK_X);
        self.dock_y = clamp_finite(self.dock_y, 0.0, 1.0, DEFAULT_DOCK_Y);

        let mut seen = std::collections::HashSet::new();
        self.pinned.retain(|p| {
            !p.path.as_os_str().is_empty() && seen.insert(crate::types::key_of(&p.path))
        });

        // Old default reserved a full-width strip, which exposed wallpaper
        // around the floating dock. Opt in again if that behavior is desired.
        if self.version < 3 {
            self.reserve_space = false;
        }
        self.version = SCHEMA_VERSION;
        self
    }

    pub fn load() -> Self {
        Self::load_from(&Self::path())
    }

    fn load_from(p: &Path) -> Self {
        let text = match fs::read_to_string(p) {
            Ok(t) => t,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Self::default(),
            Err(e) if e.kind() == io::ErrorKind::InvalidData => {
                tracing::warn!("settings not valid UTF-8; backing up and using defaults");
                quarantine(p);
                return Self::default();
            }
            Err(e) => {
                // Unreadable but not provably corrupt (locked, permissions): leave the file alone.
                tracing::warn!("settings unreadable ({e}); using defaults");
                return Self::default();
            }
        };
        match toml::from_str::<Settings>(&text) {
            Ok(s) => s.validate(),
            Err(e) => {
                tracing::warn!("settings corrupt ({e}); backing up and using defaults");
                quarantine(p);
                Self::default()
            }
        }
    }

    pub fn save(&self) -> Result<()> {
        self.save_to(&Self::path())
    }

    fn save_to(&self, p: &Path) -> Result<()> {
        // Serialize first so a failure never leaves a stray temp file.
        let text = toml::to_string_pretty(self)?;
        fs::create_dir_all(p.parent().context("settings path has no parent")?)?;
        let tmp = p.with_extension("toml.tmp");
        let result = (|| -> Result<()> {
            let mut f = fs::File::create(&tmp).context("create tmp")?;
            f.write_all(text.as_bytes())?;
            f.sync_all()?;
            drop(f);
            replace_file(&tmp, p)
        })();
        if result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("cleandock-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn old_settings_migrate_and_keep_pins() {
        let old = r#"version=1
mode="Replacement"
icon_size=48
magnification=1.7
monitor=1
[[pinned]]
name="Example"
path='C:\Example.exe'
"#;
        let value: Settings = toml::from_str(old).unwrap();
        let migrated = value.validate();
        assert_eq!(migrated.mode, Mode::Replacement);
        assert_eq!(migrated.version, SCHEMA_VERSION);
        assert_eq!(migrated.pinned.len(), 1);
        assert_eq!(migrated.theme, Theme::System);
        assert!(migrated.compact_rendering);
        assert!(migrated.windows_key_enabled());
        assert!(migrated.edge_suppression_enabled());
    }
    #[test]
    fn invalid_preferences_are_clamped() {
        let mut s = Settings::default();
        s.icon_size = f32::NAN;
        s.magnification = 9.0;
        s.opacity = 0;
        let s = s.validate();
        assert_eq!(s.icon_size, DEFAULT_ICON_SIZE);
        assert_eq!(s.magnification, 1.8);
        assert_eq!(s.opacity, 60);
    }
    #[test]
    fn non_finite_values_fall_back_to_defaults() {
        let mut s = Settings::default();
        s.magnification = f32::INFINITY;
        s.dock_x = f32::NAN;
        s.dock_y = f32::NEG_INFINITY;
        let s = s.validate();
        assert_eq!(s.magnification, DEFAULT_MAGNIFICATION);
        assert_eq!(s.dock_x, DEFAULT_DOCK_X);
        assert_eq!(s.dock_y, DEFAULT_DOCK_Y);
    }
    #[test]
    fn dock_position_is_clamped() {
        let mut s = Settings::default();
        s.dock_x = -3.0;
        s.dock_y = 7.0;
        let s = s.validate();
        assert_eq!((s.dock_x, s.dock_y), (0.0, 1.0));
    }
    #[test]
    fn legacy_versions_reset_reserve_space_only() {
        let mut s = Settings::default();
        s.version = 2;
        s.reserve_space = true;
        assert!(!s.validate().reserve_space);

        let mut s = Settings::default();
        s.reserve_space = true;
        assert!(s.validate().reserve_space);
    }
    #[test]
    fn pins_are_deduped_and_empty_paths_dropped() {
        let mut s = Settings::default();
        let pin = |p: &str| PinnedApp {
            name: "x".into(),
            path: PathBuf::from(p),
            args: String::new(),
        };
        s.pinned = vec![pin("C:\\a.exe"), pin("C:\\a.exe"), pin("")];
        assert_eq!(s.validate().pinned.len(), 1);
    }
    #[test]
    fn windows_key_remapping_requires_replacement_and_opt_in_setting() {
        let mut s = Settings::default();
        assert!(!s.windows_key_enabled());
        s.mode = Mode::Replacement;
        assert!(s.windows_key_enabled());
        s.remap_windows_key = false;
        assert!(!s.windows_key_enabled());
        let encoded = toml::to_string_pretty(&s).unwrap();
        assert!(!toml::from_str::<Settings>(&encoded)
            .unwrap()
            .windows_key_enabled());
    }
    #[test]
    fn edge_suppression_requires_replacement() {
        let mut s = Settings::default();
        assert!(!s.edge_suppression_enabled());
        s.mode = Mode::Replacement;
        assert!(s.edge_suppression_enabled());
        s.hide_native_taskbar = false;
        assert!(!s.edge_suppression_enabled());
        s.mode = Mode::Floating;
        assert!(!s.edge_suppression_enabled());
    }
    #[test]
    fn preferences_roundtrip() {
        let s = Settings::default();
        let encoded = toml::to_string_pretty(&s).unwrap();
        assert_eq!(toml::from_str::<Settings>(&encoded).unwrap(), s);
    }
    #[test]
    fn save_then_load_roundtrips_and_leaves_no_tmp() {
        let d = temp_dir("roundtrip");
        let p = d.join("settings.toml");
        let mut s = Settings::default();
        s.theme = Theme::Dark;
        s.opacity = 70;
        s.save_to(&p).unwrap();
        s.save_to(&p).unwrap(); // overwrite path
        assert_eq!(Settings::load_from(&p), s);
        assert!(!p.with_extension("toml.tmp").exists());
        let _ = fs::remove_dir_all(&d);
    }
    #[test]
    fn missing_file_yields_defaults() {
        let d = temp_dir("missing");
        assert_eq!(Settings::load_from(&d.join("settings.toml")), Settings::default());
        let _ = fs::remove_dir_all(&d);
    }
    #[test]
    fn corrupt_file_is_backed_up_and_defaults_used() {
        let d = temp_dir("corrupt");
        let p = d.join("settings.toml");
        fs::write(&p, "mode = [[[ not toml").unwrap();
        assert_eq!(Settings::load_from(&p), Settings::default());
        assert!(!p.exists());
        assert!(p.with_extension("toml.bad").exists());
        let _ = fs::remove_dir_all(&d);
    }
}