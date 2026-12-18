//! Validated settings, forward-compatible via `#[serde(default)]`, written atomically.
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{fs, io::Write, path::PathBuf};

pub const SCHEMA_VERSION: u32 = 3;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub enum Mode {
    /// Floating dock; Windows taskbar untouched.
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
            icon_size: 48.0,
            magnification: 1.35,
            monitor: 0,
            dock_x: 0.5,
            dock_y: 1.,
            theme: Theme::System,
            opacity: 88,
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
        self.icon_size = if self.icon_size.is_finite() {
            self.icon_size.clamp(28.0, 80.0)
        } else {
            48.0
        };
        self.magnification = if self.magnification.is_finite() {
            self.magnification.clamp(1.0, 1.8)
        } else {
            1.5
        };
        self.opacity = self.opacity.clamp(60, 100);
        let mut seen = std::collections::HashSet::new();
        self.pinned.retain(|p| {
            !p.path.as_os_str().is_empty() && seen.insert(crate::types::key_of(&p.path))
        });
        // Old default reserved a full-width strip, which exposed wallpaper
        // around the floating dock. Opt in again if that behavior is desired.
        if self.version < 3 {
            self.reserve_space = false;
        }
        self.dock_x = if self.dock_x.is_finite() {
            self.dock_x.clamp(0., 1.)
        } else {
            0.5
        };
        self.dock_y = if self.dock_y.is_finite() {
            self.dock_y.clamp(0., 1.)
        } else {
            1.
        };
        self.version = SCHEMA_VERSION;
        self
    }

    pub fn load() -> Self {
        let p = Self::path();
        let Ok(text) = fs::read_to_string(&p) else {
            return Self::default();
        };
        match toml::from_str::<Settings>(&text) {
            Ok(s) => s.validate(),
            Err(e) => {
                tracing::warn!("settings corrupt ({e}); backing up and using defaults");
                let _ = fs::rename(&p, p.with_extension("toml.bad"));
                Self::default()
            }
        }
    }

    pub fn save(&self) -> Result<()> {
        let p = Self::path();
        fs::create_dir_all(p.parent().unwrap())?;
        let tmp = p.with_extension("toml.tmp");
        let mut f = fs::File::create(&tmp).context("create tmp")?;
        f.write_all(toml::to_string_pretty(self)?.as_bytes())?;
        f.sync_all()?;
        drop(f);
        // MoveFileEx can replace an existing destination on Windows atomically.
        #[cfg(windows)]
        {
            let from = crate::platform::wide(&tmp);
            let to = crate::platform::wide(&p);
            unsafe {
                use windows::{core::PCWSTR, Win32::Storage::FileSystem::*};
                MoveFileExW(
                    PCWSTR(from.as_ptr()),
                    PCWSTR(to.as_ptr()),
                    MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
                )
                .context("atomic settings replace")?;
            }
        }
        #[cfg(not(windows))]
        fs::rename(&tmp, &p).context("atomic settings replace")?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
        assert_eq!(s.icon_size, 48.0);
        assert_eq!(s.magnification, 1.8);
        assert_eq!(s.opacity, 60);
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
}