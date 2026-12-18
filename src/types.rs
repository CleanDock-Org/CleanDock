//! Plain data shared between the platform layer, the event bus and the UI.
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct AppWindow {
    pub hwnd: isize,
    pub pid: u32,
    pub title: String,
    pub exe: PathBuf,
    pub minimized: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub windows: Vec<AppWindow>, // front-to-back z-order
    pub foreground: isize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PowerState {
    pub percent: Option<u8>,
    pub ac_online: bool,
    pub charging: bool,
    pub secs_remaining: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioState {
    pub level: f32,
    pub muted: bool,
    pub device: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NetState {
    pub ssid: Option<String>,
    pub signal: u32, // 0..=100
    pub internet: bool,
}

/// Case-insensitive identity of an app (its exe path).
pub fn key_of(p: &Path) -> String {
    p.to_string_lossy().to_lowercase()
}

pub fn display_name(p: &Path) -> String {
    let s = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let mut c = s.chars();
    match c.next() { Some(f) => f.to_uppercase().collect::<String>() + c.as_str(), None => s }
}
