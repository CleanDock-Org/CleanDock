//! Validated settings, forward-compatible via `#[serde(default)]`, written atomically.
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{fs, io::Write, path::PathBuf};

pub const SCHEMA_VERSION: u32 = 1;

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

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub version: u32,
    pub mode: Mode,
    pub icon_size: f32,
    pub magnification: f32,
    pub monitor: usize,
    pub pinned: Vec<PinnedApp>,
}

impl Default for Settings {
    fn default() -> Self {
        let win = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
        Self {
            version: SCHEMA_VERSION,
            mode: Mode::Floating,
            icon_size: 48.0,
            magnification: 1.7,
            monitor: 0,
            pinned: vec![
                PinnedApp { name: "File Explorer".into(), path: PathBuf::from(format!("{win}\\explorer.exe")), args: String::new() },
                PinnedApp { name: "Notepad".into(), path: PathBuf::from(format!("{win}\\notepad.exe")), args: String::new() },
            ],
        }
    }
}

pub fn dir() -> PathBuf {
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("CleanDock")
}

impl Settings {
    pub fn path() -> PathBuf { dir().join("settings.toml") }

    fn validate(mut self) -> Self {
        self.icon_size = self.icon_size.clamp(28.0, 96.0);
        self.magnification = self.magnification.clamp(1.0, 2.5);
        self.version = SCHEMA_VERSION; // migration hook: branch on old self.version here
        self
    }

    pub fn load() -> Self {
        let p = Self::path();
        let Ok(text) = fs::read_to_string(&p) else { return Self::default() };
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
        fs::rename(&tmp, &p).context("atomic replace")?;
        Ok(())
    }
}
