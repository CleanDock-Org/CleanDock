//! Validated, self-healing settings, written atomically.
//!
//! * Forward-compatible: unknown keys are ignored and missing keys take their
//!   defaults (`#[serde(default)]`).
//! * Self-healing: a single invalid value never costs the user the rest of
//!   their file; only the bad values are reset (see [`LoadOutcome`]).
//! * Safe to lose power during a save: the file is replaced atomically.
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize, Serializer};
use std::{
    fs,
    io::{self, Write},
    ops::RangeInclusive,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

pub const SCHEMA_VERSION: u32 = 5;

/// Version assumed for a file that has no `version` key at all, i.e. one
/// written before versioning existed. Without this, serde would fill the gap
/// with [`SCHEMA_VERSION`] and silently skip every migration.
const LEGACY_VERSION: u32 = 1;

/// Valid ranges, shared with the settings UI so sliders and validation can
/// never disagree.
pub const ICON_SIZE: RangeInclusive<f32> = 28.0..=80.0;
pub const ICON_SPACING: RangeInclusive<f32> = 0.0..=24.0;
pub const DOCK_ROUNDNESS: RangeInclusive<u8> = 0..=100;
const DEFAULT_DOCK_ROUNDNESS: u8 = 50;
const DEFAULT_ICON_SPACING: f32 = 6.0;
pub const MAGNIFICATION: RangeInclusive<f32> = 1.0..=1.8;
pub const OPACITY: RangeInclusive<u8> = 60..=100;
pub const MAX_DOCK_DISPLAYS: u8 = 3;
pub const MAGNIFICATION_RADIUS: RangeInclusive<f32> = 0.75..=3.0;
pub const DRAG_REMOVE_DISTANCE: RangeInclusive<f32> = 1.0..=3.0;
pub const EFFECT_PERCENT: RangeInclusive<u8> = 0..=100;
pub const EDGE_SENSITIVITY: RangeInclusive<u8> = 1..=16;
pub const PREVIEW_DELAY_MS: RangeInclusive<u32> = 0..=1500;
pub const RECENT_LIMIT: RangeInclusive<u8> = 1..=12;

const DEFAULT_ICON_SIZE: f32 = 48.0;
const DEFAULT_MAGNIFICATION: f32 = 1.35;
const DEFAULT_OPACITY: u8 = 88;
const DEFAULT_DOCK_X: f32 = 0.5;
const DEFAULT_DOCK_Y: f32 = 1.0;

/// Highest number of numbered `.bad.N` backups; preserve the original if full.
const MAX_BACKUPS: u32 = 99;

/// Serializes saves so two threads never fight over the same temp file.
static SAVE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum Mode {
    /// Floating dock; Windows taskbar untouched.
    #[default]
    Floating,
    /// Windows taskbar set to auto-hide (documented ABM_SETSTATE); restored on exit.
    Replacement,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

/// The silhouette surrounding the original application artwork.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum IconShape {
    #[default]
    Native,
    Square,
    Rounded,
    Circle,
}
impl IconShape {
    pub const ALL: [Self; 4] = [Self::Native, Self::Square, Self::Rounded, Self::Circle];

    pub fn label(self) -> &'static str {
        match self {
            Self::Native => "Original",
            Self::Square => "Square",
            Self::Rounded => "Rounded square",
            Self::Circle => "Circle",
        }
    }

    pub fn radius(self, size: f32) -> f32 {
        size.max(0.0)
            * match self {
                Self::Native | Self::Rounded => 0.24,
                Self::Square => 0.0,
                Self::Circle => 0.5,
            }
    }

    /// Keep every edge of the original logo visible, including in circles.
    pub fn artwork_inset(self, size: f32) -> f32 {
        size.max(0.0)
            * match self {
                Self::Native => 0.0,
                Self::Square | Self::Rounded => 0.10,
                Self::Circle => 0.16,
            }
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum DockStyle {
    #[default]
    Modern,
    Classic,
    Retro,
    Glass,
}
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum IndicatorStyle {
    #[default]
    Automatic,
    Dots,
    Bars,
    Glow,
    None,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct DisplayProfile {
    pub device: String,
    pub edge: DockEdge,
    pub x: f32,
    pub y: f32,
}

/// Physical monitor edge for the dock; positions along that edge remain draggable.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum DockEdge {
    Top,
    #[default]
    Bottom,
    Left,
    Right,
}
impl DockEdge {
    pub const ALL: [Self; 4] = [Self::Top, Self::Bottom, Self::Left, Self::Right];
    pub fn label(self) -> &'static str {
        match self {
            Self::Top => "Top",
            Self::Bottom => "Bottom",
            Self::Left => "Left",
            Self::Right => "Right",
        }
    }
    pub fn vertical(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }
    pub fn anchor(self, along: f32) -> (f32, f32) {
        match self {
            Self::Top => (along, 0.0),
            Self::Bottom => (along, 1.0),
            Self::Left => (0.0, along),
            Self::Right => (1.0, along),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PinnedApp {
    pub name: String,
    pub path: PathBuf,
    #[serde(default)]
    pub args: String,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum AnimationProfile {
    Fast,
    #[default]
    Smooth,
    Playful,
    Minimal,
}
impl AnimationProfile {
    pub fn speed(self) -> f32 {
        match self {
            Self::Fast => 1.65,
            Self::Smooth => 1.0,
            Self::Playful => 0.85,
            Self::Minimal => 1.4,
        }
    }
    pub fn expressive(self) -> bool {
        self != Self::Minimal
    }
}

/// Rules are keyed by the executable or registered app path, not its display name.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AppRule {
    pub app: PathBuf,
    pub icon: PathBuf,
    pub hidden: bool,
    pub separator_before: bool,
    pub tray_shortcut: bool,
    pub accept_files: bool,
}

/// Extra displays have their own edge/alignment, with shared pinned apps.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ExtraDisplay {
    pub edge: DockEdge,
    pub alignment: f32,
}
impl Default for ExtraDisplay {
    fn default() -> Self {
        Self {
            edge: DockEdge::Bottom,
            alignment: 0.5,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ExtraDisplayProfile {
    pub device: String,
    pub placement: ExtraDisplay,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    #[serde(default = "legacy_version")]
    pub version: u32,
    pub mode: Mode,
    #[serde(serialize_with = "short_f32")]
    pub icon_size: f32,
    pub icon_shape: IconShape,
    #[serde(serialize_with = "short_f32")]
    pub dock_size: f32,
    /// 0 = square corners, 100 = fully rounded ends.
    pub dock_roundness: u8,
    #[serde(serialize_with = "short_f32")]
    pub icon_spacing: f32,
    #[serde(serialize_with = "short_f32")]
    pub magnification: f32,
    pub magnification_radius: f32,
    pub smooth_dock_resize: bool,
    pub smooth_app_focus: bool,
    pub dock_shadow: u8,
    pub dock_glass_blur: bool,
    pub glass_transparency: u8,
    pub drag_to_remove: bool,
    pub drag_remove_distance: f32,
    pub resize_from_dock: bool,
    pub recent_app_limit: u8,
    pub folder_stack_fan: bool,
    pub animated_stacks: bool,
    pub reveal_sensitivity: u8,
    pub foreground_only_hide: bool,
    pub cursor_display_only: bool,
    pub quiet_fullscreen: bool,
    pub recent_jump_lists: bool,
    pub desktop_reveal_action: bool,
    pub focus_indicator: bool,
    pub monitor: usize,
    /// Stable display identity; index remains a fallback for old settings.
    pub monitor_device: String,
    pub dock_display_count: u8,
    pub per_display_windows: bool,
    pub extra_displays: [ExtraDisplay; 2],
    pub extra_display_profiles: Vec<ExtraDisplayProfile>,
    pub app_rules: Vec<AppRule>,
    pub custom_indicator_color: bool,
    pub indicator_color: [u8; 3],
    pub dedicated_tray: bool,
    pub current_desktop_only: bool,
    pub gaming_optimization: bool,
    pub preview_delay_ms: u32,
    pub launcher_default_filter: u8,
    pub recent_document_limit: u8,
    #[serde(serialize_with = "short_f32")]
    pub dock_x: f32,
    #[serde(serialize_with = "short_f32")]
    pub dock_y: f32,
    pub theme: Theme,
    pub opacity: u8,
    pub liquid_glass: bool,
    pub control_center_blur: bool,
    pub dock_style: DockStyle,
    pub classic_reflections: bool,
    pub launch_bounce: bool,
    pub live_previews: bool,
    pub reserve_space: bool, // legacy preference
    pub avoid_window_overlap: bool,
    pub intelligent_hide: bool,
    pub fullscreen_hide: bool,
    pub hide_delay_ms: u32,
    pub reveal_delay_ms: u32,
    pub animation_speed: f32,
    pub animation_profile: AnimationProfile,
    pub classic_settings_ui: bool,
    pub notification_wiggle: bool,
    pub reduced_motion: bool,
    pub battery_saver_mode: bool,
    pub adaptive_glass: bool,
    pub custom_tint: bool,
    pub tint: [u8; 3],
    pub indicator_style: IndicatorStyle,
    pub notification_bounce: bool,
    pub notification_history: bool,
    pub custom_notification_center: bool,
    pub notification_bounce_secs: u8,
    pub do_not_disturb: bool,
    pub muted_apps: Vec<String>,
    pub show_recent_apps: bool,
    pub recent_apps: Vec<PinnedApp>,
    pub folder_stacks: bool,
    pub folder_stack_list: bool,
    pub spring_loaded_folders: bool,
    pub show_recycle_bin: bool,
    pub show_minimized_windows: bool,
    pub show_separators: bool,
    pub task_view_button: bool,
    pub application_overview: bool,
    pub double_click_minimize: bool,
    pub minimize_feedback: bool,
    pub remember_display_positions: bool,
    pub display_profiles: Vec<DisplayProfile>,
    pub quick_calculator: bool,
    pub quick_commands: bool,
    pub recent_documents: bool,
    pub emergency_restore: bool,
    pub shortcuts: crate::shortcuts::Shortcuts,
    pub dock_edge: DockEdge,
    // Legacy preference retained for on-disk compatibility. Mode now controls routing.
    pub remap_windows_key: bool,
    pub hide_native_taskbar: bool,
    pub animations: bool,
    pub low_resource_mode: bool,
    pub diagnostic_logging: bool,
    pub compact_rendering: bool,
    pub show_running: bool,
    pub show_tooltips: bool,
    pub show_clock: bool,
    pub clock_24h: bool,
    /// Reserve a dock slot for Windows Widgets if enabled in Windows.
    pub show_widgets: bool,
    pub show_media: bool,
    pub show_notification_badges: bool,
    pub auto_check_updates: bool,
    pub update_notifications: bool,
    pub beta_updates: bool,
    /// Local timestamp of the most recent completed check (including failure).
    pub last_update_check: String,
    pub show_welcome: bool,
    pub pinned: Vec<PinnedApp>,
}

fn legacy_version() -> u32 {
    LEGACY_VERSION
}

/// Write an `f32` as its shortest decimal form. toml widens `f32` to `f64`
/// first, which would turn `1.35` into `1.350000023841858` in the user's file.
fn short_f32<S: Serializer>(v: &f32, s: S) -> std::result::Result<S::Ok, S::Error> {
    s.serialize_f64(v.to_string().parse().unwrap_or_else(|_| f64::from(*v)))
}

fn default_pins() -> Vec<PinnedApp> {
    let win = PathBuf::from(std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into()));
    [
        ("File Explorer", "explorer.exe"),
        ("Notepad", "notepad.exe"),
    ]
    .into_iter()
    .map(|(name, exe)| PinnedApp {
        name: name.into(),
        path: win.join(exe),
        args: String::new(),
    })
    .collect()
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: SCHEMA_VERSION,
            mode: Mode::Floating,
            icon_size: DEFAULT_ICON_SIZE,
            icon_shape: IconShape::Native,
            dock_size: 60.0,
            dock_roundness: DEFAULT_DOCK_ROUNDNESS,
            icon_spacing: DEFAULT_ICON_SPACING,
            magnification: DEFAULT_MAGNIFICATION,
            magnification_radius: 1.65,
            smooth_dock_resize: true,
            smooth_app_focus: true,
            dock_shadow: 45,
            dock_glass_blur: true,
            glass_transparency: 55,
            drag_to_remove: true,
            drag_remove_distance: 1.6,
            resize_from_dock: true,
            recent_app_limit: 6,
            folder_stack_fan: false,
            animated_stacks: true,
            reveal_sensitivity: 3,
            foreground_only_hide: true,
            cursor_display_only: false,
            quiet_fullscreen: true,
            recent_jump_lists: true,
            desktop_reveal_action: true,
            focus_indicator: true,
            monitor: 0,
            monitor_device: String::new(),
            dock_display_count: 1,
            per_display_windows: true,
            extra_displays: [ExtraDisplay::default(); 2],
            extra_display_profiles: Vec::new(),
            app_rules: Vec::new(),
            custom_indicator_color: false,
            indicator_color: [119, 184, 255],
            dedicated_tray: true,
            current_desktop_only: true,
            gaming_optimization: true,
            preview_delay_ms: 280,
            launcher_default_filter: 0,
            recent_document_limit: 8,
            dock_x: DEFAULT_DOCK_X,
            dock_y: DEFAULT_DOCK_Y,
            theme: Theme::System,
            opacity: DEFAULT_OPACITY,
            liquid_glass: false,
            control_center_blur: true,
            dock_style: DockStyle::Modern,
            classic_reflections: true,
            launch_bounce: true,
            live_previews: true,
            reserve_space: false,
            avoid_window_overlap: false,
            intelligent_hide: true,
            fullscreen_hide: true,
            hide_delay_ms: 350,
            reveal_delay_ms: 120,
            animation_speed: 1.0,
            animation_profile: AnimationProfile::Smooth,
            classic_settings_ui: false,
            notification_wiggle: true,
            reduced_motion: false,
            battery_saver_mode: true,
            adaptive_glass: true,
            custom_tint: false,
            tint: [58, 78, 106],
            indicator_style: IndicatorStyle::Automatic,
            notification_bounce: true,
            notification_history: true,
            custom_notification_center: true,
            notification_bounce_secs: 5,
            do_not_disturb: false,
            muted_apps: vec![],
            show_recent_apps: false,
            recent_apps: vec![],
            folder_stacks: true,
            folder_stack_list: false,
            spring_loaded_folders: false,
            show_recycle_bin: true,
            show_minimized_windows: false,
            show_separators: true,
            task_view_button: true,
            application_overview: true,
            double_click_minimize: true,
            minimize_feedback: true,
            remember_display_positions: true,
            display_profiles: vec![],
            quick_calculator: true,
            quick_commands: true,
            recent_documents: true,
            emergency_restore: true,
            shortcuts: crate::shortcuts::Shortcuts::default(),
            dock_edge: DockEdge::Bottom,
            remap_windows_key: true,
            hide_native_taskbar: true,
            animations: true,
            low_resource_mode: false,
            diagnostic_logging: true,
            compact_rendering: true,
            show_running: true,
            show_tooltips: true,
            show_clock: true,
            clock_24h: false,
            show_widgets: true,
            show_media: true,
            show_notification_badges: true,
            auto_check_updates: true,
            update_notifications: true,
            beta_updates: false,
            last_update_check: String::new(),
            show_welcome: true,
            pinned: default_pins(),
        }
    }
}

/// Where the settings live (`%APPDATA%\CleanDock` on Windows).
pub fn dir() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("CleanDock")
}

/// Clamp `v` into `range`, or return `fallback` if it is NaN/infinite.
fn clamp_finite(v: f32, range: &RangeInclusive<f32>, fallback: f32) -> f32 {
    if v.is_finite() {
        v.clamp(*range.start(), *range.end())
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

/// Write `bytes` to `path` so that readers see either the old or the new
/// file, never a partial one.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let _guard = SAVE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let dir = path.parent().context("settings path has no parent")?;
    fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
    let tmp = path.with_extension("toml.tmp");
    let result = (|| -> Result<()> {
        let mut f = fs::File::create(&tmp).context("create tmp")?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        replace_file(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// First unused `settings.toml.bad`, `settings.toml.bad.1`, … so an earlier
/// backup is never overwritten by a later one.
fn backup_path(p: &Path) -> Option<PathBuf> {
    let base = p.with_extension("toml.bad");
    if !base.exists() {
        return Some(base);
    }
    (1..=MAX_BACKUPS)
        .map(|n| {
            let mut name = base.clone().into_os_string();
            name.push(format!(".{n}"));
            PathBuf::from(name)
        })
        .find(|candidate| !candidate.exists())
}

/// Run a file operation into a fresh backup path, logging (not failing) on error.
fn make_backup(
    p: &Path,
    op: impl FnOnce(&Path, &Path) -> io::Result<()>,
    verb: &str,
) -> Option<PathBuf> {
    let Some(bad) = backup_path(p) else {
        tracing::warn!("Settings backup slots are full; leaving original intact");
        return None;
    };
    match op(p, &bad) {
        Ok(()) => Some(bad),
        Err(error) => {
            tracing::warn!(backup = %bad.display(), %error, "could not {verb} settings");
            None
        }
    }
}

/// What happened when settings were loaded. Nothing here is fatal: the app
/// always gets a usable [`Settings`]; this says how much of the file survived.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoadOutcome {
    /// Read and validated normally.
    Loaded,
    /// No settings file yet (first run); defaults are in use.
    Missing,
    /// The file parsed but some values were invalid. Those were reset; every
    /// other setting was kept. A copy of the original was saved.
    Salvaged {
        dropped: Vec<String>,
        backup: Option<PathBuf>,
    },
    /// The file was not usable at all. It was moved aside and defaults are in use.
    Reset {
        reason: String,
        backup: Option<PathBuf>,
    },
    /// The file exists but could not be read (locked, permissions). It was left
    /// untouched and defaults are in use; saving would overwrite it.
    Unreadable(String),
    /// The file is valid or salvageable, but must not be replaced.
    Protected(String),
    /// Raw pre-migration preferences have been saved independently.
    Migrated { from: u32, backup: PathBuf },
}

impl LoadOutcome {
    /// A short, user-facing explanation, or `None` when nothing needs saying.
    pub fn requires_read_only(&self) -> bool {
        matches!(self, Self::Unreadable(_) | Self::Protected(_))
    }

    pub fn user_message(&self) -> Option<String> {
        let kept = |backup: &Option<PathBuf>| match backup {
            Some(path) => format!(" The original was kept as {}.", path.display()),
            None => String::new(),
        };
        match self {
            Self::Loaded | Self::Missing => None,
            Self::Salvaged { dropped, backup } => Some(format!(
                "Some saved settings were invalid and were reset: {}.{}",
                dropped.join(", "),
                kept(backup)
            )),
            Self::Reset { reason, backup } => Some(format!(
                "Your settings file could not be used ({reason}), so defaults are active.{}",
                kept(backup)
            )),
            Self::Unreadable(error) => Some(format!(
                "Your settings file could not be read ({error}); safe mode will not overwrite it."
            )),
            Self::Protected(reason) => Some(format!(
                "Preferences protected: {reason}. Safe mode will not overwrite the original file."
            )),
            Self::Migrated { from, backup } => Some(format!(
                "Preferences upgraded from schema {from}. Original saved as {}.",
                backup.display()
            )),
        }
    }
}

/// Keep only the elements of `value` (an array of pins) that deserialize.
fn retain_valid_pins(value: toml::Value, dropped: &mut Vec<String>) -> toml::Value {
    let toml::Value::Array(items) = value else {
        return value;
    };
    let kept = items
        .into_iter()
        .enumerate()
        .filter_map(|(i, item)| match item.clone().try_into::<PinnedApp>() {
            Ok(_) => Some(item),
            Err(_) => {
                dropped.push(format!("pinned[{i}]"));
                None
            }
        })
        .collect();
    toml::Value::Array(kept)
}

/// Rebuild settings from a table that failed strict parsing, keeping every
/// key that is individually valid. Returns the settings and the dropped keys.
fn salvage(user: toml::Table) -> (Settings, Vec<String>) {
    let mut dropped = Vec::new();
    let mut kept = toml::Table::new();
    for (key, value) in user {
        let value = if key == "pinned" {
            retain_valid_pins(value, &mut dropped)
        } else {
            value
        };
        let mut candidate = kept.clone();
        candidate.insert(key.clone(), value.clone());
        if candidate.try_into::<Settings>().is_ok() {
            kept.insert(key, value);
        } else {
            dropped.push(key);
        }
    }
    (kept.try_into().unwrap_or_default(), dropped)
}

impl Settings {
    pub fn app_rule(&self, path: &Path) -> Option<&AppRule> {
        let key = crate::types::key_of(path);
        self.app_rules
            .iter()
            .find(|rule| crate::types::key_of(&rule.app) == key)
    }

    pub fn app_hidden(&self, path: &Path) -> bool {
        self.app_rule(path).is_some_and(|rule| rule.hidden)
    }

    pub fn custom_icon(&self, path: &Path) -> Option<&Path> {
        let icon = &self.app_rule(path)?.icon;
        // Only local drive paths to explicitly supported image files.
        let text = icon.to_string_lossy();
        let bytes = text.as_bytes();
        (icon.is_absolute()
            && bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && matches!(bytes[2], b'\\' | b'/')
            && icon.extension().is_some_and(|ext| {
                ext.eq_ignore_ascii_case("ico") || ext.eq_ignore_ascii_case("png")
            }))
        .then_some(icon.as_path())
    }

    pub fn extra_placement(&self, device: &str, slot: usize) -> ExtraDisplay {
        if self.remember_display_positions {
            if let Some(profile) = self
                .extra_display_profiles
                .iter()
                .find(|p| p.device.eq_ignore_ascii_case(device))
            {
                return profile.placement;
            }
        }
        self.extra_displays.get(slot).copied().unwrap_or_default()
    }

    pub fn set_extra_placement(&mut self, device: &str, slot: usize, placement: ExtraDisplay) {
        if self.remember_display_positions && !device.is_empty() {
            self.extra_display_profiles
                .retain(|p| !p.device.eq_ignore_ascii_case(device));
            self.extra_display_profiles.insert(
                0,
                ExtraDisplayProfile {
                    device: device.to_owned(),
                    placement,
                },
            );
            self.extra_display_profiles.truncate(32);
        } else if let Some(value) = self.extra_displays.get_mut(slot) {
            *value = placement;
        }
    }

    pub fn normalize_dock_options(&mut self) {
        self.dock_display_count = self.dock_display_count.clamp(1, MAX_DOCK_DISPLAYS);
        self.magnification_radius =
            clamp_finite(self.magnification_radius, &MAGNIFICATION_RADIUS, 1.65);
        self.drag_remove_distance =
            clamp_finite(self.drag_remove_distance, &DRAG_REMOVE_DISTANCE, 1.6);
        self.dock_shadow = self
            .dock_shadow
            .clamp(*EFFECT_PERCENT.start(), *EFFECT_PERCENT.end());
        self.glass_transparency = self
            .glass_transparency
            .clamp(*EFFECT_PERCENT.start(), *EFFECT_PERCENT.end());
        self.recent_app_limit = self
            .recent_app_limit
            .clamp(*RECENT_LIMIT.start(), *RECENT_LIMIT.end());
        self.reveal_sensitivity = self
            .reveal_sensitivity
            .clamp(*EDGE_SENSITIVITY.start(), *EDGE_SENSITIVITY.end());
        if self.folder_stack_list {
            self.folder_stack_fan = false;
        }
        // A cursor-only dock cannot reserve an edge on an inactive display.
        if self.cursor_display_only && self.dock_display_count > 1 {
            self.avoid_window_overlap = false;
        }
        self.preview_delay_ms = self
            .preview_delay_ms
            .clamp(*PREVIEW_DELAY_MS.start(), *PREVIEW_DELAY_MS.end());
        self.recent_document_limit = self
            .recent_document_limit
            .clamp(*RECENT_LIMIT.start(), *RECENT_LIMIT.end());
        self.launcher_default_filter = self.launcher_default_filter.min(2);
        self.last_update_check = self
            .last_update_check
            .chars()
            .filter(|c| !c.is_control())
            .take(64)
            .collect();
        for d in &mut self.extra_displays {
            d.alignment = clamp_finite(d.alignment, &(0.0..=1.0), 0.5);
        }
        let mut displays = std::collections::HashSet::new();
        self.extra_display_profiles
            .retain(|p| !p.device.is_empty() && displays.insert(p.device.to_lowercase()));
        self.extra_display_profiles.truncate(32);
        for profile in &mut self.extra_display_profiles {
            profile.placement.alignment =
                clamp_finite(profile.placement.alignment, &(0.0..=1.0), 0.5);
        }
        let mut seen = std::collections::HashSet::new();
        self.app_rules
            .retain(|r| !r.app.as_os_str().is_empty() && seen.insert(crate::types::key_of(&r.app)));
        self.app_rules.truncate(128);
    }

    pub fn effective_glass(&self) -> bool {
        self.dock_style == DockStyle::Glass
            || (self.dock_style == DockStyle::Modern && self.liquid_glass)
    }
    pub fn effective_roundness(&self) -> u8 {
        match self.dock_style {
            DockStyle::Classic => 12,
            DockStyle::Retro => 5,
            DockStyle::Glass => 100,
            DockStyle::Modern => self.dock_roundness,
        }
    }

    pub fn edge_suppression_enabled(&self) -> bool {
        self.mode == Mode::Replacement && self.hide_native_taskbar
    }

    pub fn windows_key_enabled(&self) -> bool {
        self.mode == Mode::Replacement
    }

    pub fn path() -> PathBuf {
        dir().join("settings.toml")
    }

    /// Normal icons need nine points below and three above.
    pub fn minimum_dock_height(&self) -> f32 {
        (self.icon_size + 12.0).clamp(32.0, 99.0)
    }

    pub fn ensure_dock_fit(&mut self) {
        self.dock_size = self.dock_size.max(self.minimum_dock_height());
    }

    /// Clamp everything into range, drop junk pins and apply migrations.
    fn validate(mut self) -> Self {
        self.normalize_dock_options();
        self.icon_size = clamp_finite(self.icon_size, &ICON_SIZE, DEFAULT_ICON_SIZE);
        self.icon_spacing = clamp_finite(self.icon_spacing, &ICON_SPACING, DEFAULT_ICON_SPACING);
        self.dock_size = clamp_finite(self.dock_size, &(32.0..=99.0), 60.0);
        self.dock_roundness = self
            .dock_roundness
            .clamp(*DOCK_ROUNDNESS.start(), *DOCK_ROUNDNESS.end());
        self.ensure_dock_fit();
        self.animation_speed = clamp_finite(self.animation_speed, &(0.5..=2.0), 1.0);
        self.hide_delay_ms = self.hide_delay_ms.clamp(0, 2500);
        self.reveal_delay_ms = self.reveal_delay_ms.clamp(0, 1500);
        self.notification_bounce_secs = self.notification_bounce_secs.clamp(1, 15);
        self.shortcuts.validate();
        self.recent_apps.truncate(12);
        self.display_profiles
            .retain(|p| !p.device.is_empty() && p.x.is_finite() && p.y.is_finite());
        for p in &mut self.display_profiles {
            p.x = p.x.clamp(0., 1.);
            p.y = p.y.clamp(0., 1.);
        }
        self.display_profiles.truncate(32);
        self.muted_apps.truncate(512);
        self.magnification =
            clamp_finite(self.magnification, &MAGNIFICATION, DEFAULT_MAGNIFICATION);
        self.opacity = self.opacity.clamp(*OPACITY.start(), *OPACITY.end());
        self.dock_x = clamp_finite(self.dock_x, &(0.0..=1.0), DEFAULT_DOCK_X);
        self.dock_y = clamp_finite(self.dock_y, &(0.0..=1.0), DEFAULT_DOCK_Y);

        let mut seen = std::collections::HashSet::new();
        self.pinned.retain(|p| {
            !p.path.as_os_str().is_empty() && seen.insert(crate::types::key_of(&p.path))
        });
        for pin in &mut self.pinned {
            if pin.name.trim().is_empty() {
                pin.name = pin
                    .path
                    .file_stem()
                    .map_or_else(|| "App".into(), |s| s.to_string_lossy().into_owned());
            }
        }

        self.migrate();
        self
    }

    fn migrate(&mut self) {
        if self.version > SCHEMA_VERSION {
            tracing::warn!(
                found = self.version,
                supported = SCHEMA_VERSION,
                "settings were written by a newer CleanDock; unknown fields are ignored"
            );
        }
        // v3: the old default reserved a full-width strip, which exposed
        // wallpaper around the floating dock. Opt in again if desired.
        if self.version < 3 {
            self.reserve_space = false;
        }
        if self.version < 4 {
            self.dock_edge = if self.dock_y < 0.5 {
                DockEdge::Top
            } else {
                DockEdge::Bottom
            };
        }
        if self.version < 5 {
            // The previous AppBar default reserved the entire edge. Migrate
            // users to the gap-free smart behavior; reserve mode remains opt-in.
            self.avoid_window_overlap = false;
            self.intelligent_hide = true;
        }
        if self.intelligent_hide {
            self.avoid_window_overlap = false;
        }
        self.version = SCHEMA_VERSION;
    }

    /// Load settings and report what happened, so the UI can tell the user
    /// when something was reset.
    pub fn load_detailed() -> (Self, LoadOutcome) {
        Self::load_from(&Self::path())
    }

    pub(crate) fn load_read_only() -> Self {
        fs::read_to_string(Self::path())
            .ok()
            .and_then(|text| toml::from_str::<Self>(&text).ok())
            .map(Self::validate)
            .unwrap_or_default()
    }

    pub(crate) fn apply_safe_mode(&mut self) {
        self.dock_display_count = 1;
        self.app_rules.clear();
        self.shortcuts.enabled = false;
        self.mode = Mode::Floating;
        self.avoid_window_overlap = false;
        self.intelligent_hide = false;
        self.fullscreen_hide = false;
        self.hide_native_taskbar = false;
        self.animations = false;
        self.reduced_motion = true;
        self.auto_check_updates = false;
        self.show_notification_badges = false;
        self.show_recent_apps = false;
        self.dock_glass_blur = false;
        self.recent_jump_lists = false;
        self.cursor_display_only = false;
        self.show_minimized_windows = false;
        self.show_recycle_bin = false;
        self.folder_stacks = false;
        self.spring_loaded_folders = false;
        self.show_media = false;
        self.live_previews = false;
        self.control_center_blur = false;
        self.compact_rendering = false;
        self.low_resource_mode = true;
    }

    fn reset(p: &Path, reason: impl Into<String>) -> (Self, LoadOutcome) {
        let reason = reason.into();
        tracing::warn!(%reason, "settings unusable; backing up and using defaults");
        let backup = make_backup(p, |from, to| fs::rename(from, to), "back up");
        if backup.is_none() {
            return (
                Self::default(),
                LoadOutcome::Protected("Could not back up unreadable preferences".into()),
            );
        }
        (Self::default(), LoadOutcome::Reset { reason, backup })
    }

    fn load_from(p: &Path) -> (Self, LoadOutcome) {
        let text = match fs::read_to_string(p) {
            Ok(t) => t,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return (Self::default(), LoadOutcome::Missing)
            }
            Err(e) if e.kind() == io::ErrorKind::InvalidData => {
                return Self::reset(p, "not valid UTF-8")
            }
            Err(e) => {
                // Unreadable but not provably corrupt (locked, permissions): leave the file alone.
                tracing::warn!(error = %e, "settings unreadable; using defaults");
                return (Self::default(), LoadOutcome::Unreadable(e.to_string()));
            }
        };
        let table = match text.parse::<toml::Table>() {
            Ok(t) => t,
            Err(e) => return Self::reset(p, format!("invalid TOML: {}", e.message())),
        };
        let schema = table
            .get("version")
            .and_then(toml::Value::as_integer)
            .unwrap_or(LEGACY_VERSION as i64);
        if schema > SCHEMA_VERSION as i64 {
            let (decoded, _) = salvage(table);
            return (
                decoded.validate(),
                LoadOutcome::Protected(format!(
                    "Settings schema {schema} belongs to a newer CleanDock"
                )),
            );
        }
        match table.clone().try_into::<Settings>() {
            Ok(s) if s.version < SCHEMA_VERSION && !table.is_empty() => {
                let old = s.version;
                let backup = p.with_extension(format!("schema-{old}.toml"));
                // Don't overwrite an earlier snapshot of this schema.
                let snapshot = if backup.exists() {
                    if fs::read(&backup).ok().as_deref() == Some(text.as_bytes()) {
                        Some(backup)
                    } else {
                        make_backup(p, |from, to| fs::copy(from, to).map(drop), "copy")
                    }
                } else if write_atomic(&backup, text.as_bytes()).is_ok() {
                    Some(backup)
                } else {
                    None
                };
                match snapshot {
                    Some(backup) => (s.validate(), LoadOutcome::Migrated { from: old, backup }),
                    None => (
                        s.validate(),
                        LoadOutcome::Protected("Could not save pre-migration snapshot".into()),
                    ),
                }
            }
            Ok(s) => (s.validate(), LoadOutcome::Loaded),
            Err(strict) => {
                let (settings, dropped) = salvage(table);
                if dropped.is_empty() {
                    return Self::reset(p, strict.message().to_owned());
                }
                tracing::warn!(?dropped, "invalid settings values reset; keeping the rest");
                let backup = make_backup(p, |from, to| fs::copy(from, to).map(drop), "copy");
                if backup.is_none() {
                    return (
                        settings.validate(),
                        LoadOutcome::Protected(
                            "Could not preserve invalid preferences before repair".into(),
                        ),
                    );
                }
                (
                    settings.validate(),
                    LoadOutcome::Salvaged { dropped, backup },
                )
            }
        }
    }

    pub fn export_profile(&self) -> Result<PathBuf> {
        let p = dir().join("CleanDock-profile.toml");
        self.save_to(&p)?;
        Ok(p)
    }

    pub fn import_profile(&self) -> Result<Self> {
        let p = dir().join("CleanDock-profile.toml");
        let text = fs::read_to_string(&p)
            .context("Place CleanDock-profile.toml in the settings directory first")?;
        let decoded = toml::from_str::<Self>(&text)?;
        anyhow::ensure!(
            decoded.version <= SCHEMA_VERSION,
            "Profile was created by a newer CleanDock"
        );
        let mut next = decoded.validate();
        // Import appearance/preferences, never opt the user into replacement.
        next.mode = self.mode;
        next.hide_native_taskbar = self.hide_native_taskbar;
        next.beta_updates = self.beta_updates;
        Ok(next)
    }

    /// Snapshot the exact saved bytes after maintenance has stopped the dock.
    /// Manual installers get the same protection as in-app updates. Unknown
    /// fields are preserved rather than serializing a possibly older schema.
    pub(crate) fn backup_saved_profile() -> Result<()> {
        let raw = match fs::read(Self::path()) {
            Ok(raw) => raw,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e).context("Read preferences for upgrade backup"),
        };
        write_atomic(&dir().join("settings.pre-update.toml"), &raw)?;
        Ok(())
    }

    /// Atomic snapshot of current preferences, independent of recovery journals.
    pub fn backup_before_update(&self) -> Result<PathBuf> {
        let path = dir().join("settings.pre-update.toml");
        self.save_to(&path)?;
        Ok(path)
    }

    pub fn restore_update_backup(&self) -> Result<Self> {
        let path = dir().join("settings.pre-update.toml");
        let raw = fs::read_to_string(path).context("No readable update backup found")?;
        let decoded = toml::from_str::<Self>(&raw)?;
        anyhow::ensure!(
            decoded.version <= SCHEMA_VERSION,
            "Backup was created by a newer CleanDock"
        );
        let mut next = decoded.validate();
        // Never activate replacement mode or a prerelease channel via restore.
        next.mode = self.mode;
        next.hide_native_taskbar = self.hide_native_taskbar;
        next.beta_updates = self.beta_updates;
        Ok(next)
    }

    pub fn save(&self) -> Result<()> {
        self.save_to(&Self::path())
    }

    fn save_to(&self, p: &Path) -> Result<()> {
        // Serialize first so a failure never leaves a stray temp file.
        let text = toml::to_string_pretty(self).context("serialize settings")?;
        write_atomic(p, text.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn extra_display_positions_follow_device_identity() {
        let mut settings = Settings::default();
        settings.remember_display_positions = true;
        let left = ExtraDisplay {
            edge: DockEdge::Left,
            alignment: 0.2,
        };
        let right = ExtraDisplay {
            edge: DockEdge::Right,
            alignment: 0.8,
        };
        settings.set_extra_placement("display-a", 0, left);
        settings.set_extra_placement("display-b", 1, right);
        assert_eq!(settings.extra_placement("DISPLAY-A", 1), left);
        assert_eq!(settings.extra_placement("display-b", 0), right);
        let mut loaded: Settings = toml::from_str(&toml::to_string(&settings).unwrap()).unwrap();
        loaded.normalize_dock_options();
        assert_eq!(loaded.extra_placement("display-a", 1), left);
        assert_eq!(loaded.extra_placement("display-b", 0), right);
        loaded.set_extra_placement("DISPLAY-A", 0, right);
        assert_eq!(loaded.extra_display_profiles.len(), 2);
        loaded.remember_display_positions = false;
        assert_eq!(
            loaded.extra_placement("display-a", 0),
            loaded.extra_displays[0]
        );
    }

    #[test]
    fn shortcut_preferences_round_trip_and_old_profiles_get_defaults() {
        use crate::shortcuts::{ShortcutAction, Shortcuts};
        let mut settings = Settings::default();
        settings.shortcuts.set(ShortcutAction::Previous, None);
        let text = toml::to_string(&settings).unwrap();
        let loaded: Settings = toml::from_str(&text).unwrap();
        assert_eq!(loaded.shortcuts, settings.shortcuts);
        assert_eq!(loaded.shortcuts.get(ShortcutAction::Previous), None);
        let old: Settings = toml::from_str("version = 5").unwrap();
        assert_eq!(old.shortcuts, Shortcuts::default());
    }

    #[test]
    fn motion_and_layout_preferences_roundtrip() {
        for profile in [
            super::AnimationProfile::Fast,
            super::AnimationProfile::Smooth,
            super::AnimationProfile::Playful,
            super::AnimationProfile::Minimal,
        ] {
            let settings = super::Settings {
                animation_profile: profile,
                classic_settings_ui: true,
                notification_wiggle: false,
                ..Default::default()
            };
            let decoded: super::Settings =
                toml::from_str(&toml::to_string(&settings).unwrap()).unwrap();
            assert_eq!(decoded, settings);
        }
    }

    use super::*;

    /// A unique scratch directory removed on drop, even if the test panics.
    struct TempDir(PathBuf);
    impl TempDir {
        fn new(name: &str) -> Self {
            let d =
                std::env::temp_dir().join(format!("cleandock-test-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&d);
            fs::create_dir_all(&d).unwrap();
            Self(d)
        }
        fn file(&self) -> PathBuf {
            self.0.join("settings.toml")
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn pin(path: &str) -> PinnedApp {
        PinnedApp {
            name: "x".into(),
            path: PathBuf::from(path),
            args: String::new(),
        }
    }

    #[test]
    fn resource_and_diagnostic_preferences_roundtrip() {
        let old: Settings = toml::from_str("").unwrap();
        assert!(!old.low_resource_mode);
        assert!(old.diagnostic_logging);
        let changed = Settings {
            low_resource_mode: true,
            diagnostic_logging: false,
            ..Settings::default()
        };
        let decoded: Settings = toml::from_str(&toml::to_string(&changed).unwrap()).unwrap();
        assert!(decoded.low_resource_mode);
        assert!(!decoded.diagnostic_logging);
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
    fn file_without_a_version_key_is_treated_as_legacy() {
        // Regression: serde used to fill the gap with SCHEMA_VERSION, skipping migrations.
        let s: Settings = toml::from_str("reserve_space = true\n").unwrap();
        assert_eq!(s.version, LEGACY_VERSION);
        assert!(!s.validate().reserve_space);
        // ...while a brand-new default is current and keeps the opt-in.
        let fresh = Settings {
            reserve_space: true,
            ..Settings::default()
        };
        assert!(fresh.validate().reserve_space);
    }

    #[test]
    fn invalid_preferences_are_clamped() {
        let s = Settings {
            icon_size: f32::NAN,
            magnification: 9.0,
            opacity: 0,
            ..Settings::default()
        }
        .validate();
        assert_eq!(s.icon_size, DEFAULT_ICON_SIZE);
        assert_eq!(s.magnification, *MAGNIFICATION.end());
        assert_eq!(s.opacity, *OPACITY.start());
    }

    #[test]
    fn ranges_are_inclusive_and_defaults_are_inside_them() {
        assert!(ICON_SIZE.contains(&DEFAULT_ICON_SIZE));
        assert!(MAGNIFICATION.contains(&DEFAULT_MAGNIFICATION));
        assert!(OPACITY.contains(&DEFAULT_OPACITY));
        let low = Settings {
            icon_size: 1.0,
            magnification: 0.1,
            opacity: 255,
            ..Settings::default()
        }
        .validate();
        assert_eq!(low.icon_size, *ICON_SIZE.start());
        assert_eq!(low.magnification, *MAGNIFICATION.start());
        assert_eq!(low.opacity, *OPACITY.end());
    }

    #[test]
    fn non_finite_values_fall_back_to_defaults() {
        let s = Settings {
            magnification: f32::INFINITY,
            dock_x: f32::NAN,
            dock_y: f32::NEG_INFINITY,
            ..Settings::default()
        }
        .validate();
        assert_eq!(s.magnification, DEFAULT_MAGNIFICATION);
        assert_eq!(s.dock_x, DEFAULT_DOCK_X);
        assert_eq!(s.dock_y, DEFAULT_DOCK_Y);
    }

    #[test]
    fn display_identity_and_notification_preferences_roundtrip() {
        let s = Settings {
            monitor: 1,
            monitor_device: r"\.\DISPLAY2".into(),
            show_notification_badges: false,
            update_notifications: false,
            ..Settings::default()
        };
        let decoded: Settings = toml::from_str(&toml::to_string(&s).unwrap()).unwrap();
        assert_eq!(decoded.monitor, s.monitor);
        assert_eq!(decoded.monitor_device, s.monitor_device);
        assert!(!decoded.show_notification_badges);
        assert!(!decoded.update_notifications);
        assert!(Settings::default().update_notifications);
        assert!(Settings::default().show_notification_badges);
    }

    #[test]
    fn edge_presets_roundtrip_and_overlap_protection_defaults_on() {
        assert!(!Settings::default().avoid_window_overlap);
        assert!(Settings::default().intelligent_hide);
        for edge in DockEdge::ALL {
            let (dock_x, dock_y) = edge.anchor(0.5);
            let original = Settings {
                dock_edge: edge,
                dock_x,
                dock_y,
                ..Settings::default()
            };
            let restored: Settings = toml::from_str(&toml::to_string(&original).unwrap()).unwrap();
            assert_eq!(restored.validate().dock_edge, edge);
        }
        let old: Settings = toml::from_str("version = 3\ndock_y = 0.0\n").unwrap();
        assert_eq!(old.validate().dock_edge, DockEdge::Top);
    }

    #[test]
    fn dock_position_is_clamped() {
        let s = Settings {
            dock_x: -3.0,
            dock_y: 7.0,
            ..Settings::default()
        }
        .validate();
        assert_eq!((s.dock_x, s.dock_y), (0.0, 1.0));
    }

    #[test]
    fn legacy_versions_reset_reserve_space_only() {
        let old = Settings {
            version: 2,
            reserve_space: true,
            ..Settings::default()
        };
        assert!(!old.validate().reserve_space);

        let current = Settings {
            reserve_space: true,
            ..Settings::default()
        };
        assert!(current.validate().reserve_space);
    }

    #[test]
    fn newer_files_load_known_fields_and_are_marked_current() {
        let s: Settings =
            toml::from_str("version = 99\nicon_size = 60\nfuture_flag = true\n").unwrap();
        let s = s.validate();
        assert_eq!((s.version, s.icon_size), (SCHEMA_VERSION, 60.0));
    }

    #[test]
    fn pins_are_deduped_and_empty_paths_dropped() {
        let s = Settings {
            pinned: vec![pin("C:\\a.exe"), pin("C:\\a.exe"), pin("")],
            ..Settings::default()
        };
        assert_eq!(s.validate().pinned.len(), 1);
    }

    #[test]
    fn nameless_pins_get_a_name_from_their_file() {
        let s = Settings {
            pinned: vec![PinnedApp {
                name: "   ".into(),
                ..pin("C:/Tools/Calc.exe")
            }],
            ..Settings::default()
        }
        .validate();
        assert_eq!(s.pinned[0].name, "Calc");
    }

    #[test]
    fn windows_key_routing_follows_mode_even_with_legacy_opt_out() {
        let mut s = Settings::default();
        assert!(!s.windows_key_enabled());
        s.mode = Mode::Replacement;
        assert!(s.windows_key_enabled());
        s.remap_windows_key = false;
        assert!(s.windows_key_enabled());
        let encoded = toml::to_string_pretty(&s).unwrap();
        let mut restored = toml::from_str::<Settings>(&encoded).unwrap();
        assert!(restored.windows_key_enabled());
        restored.mode = Mode::Floating;
        assert!(!restored.windows_key_enabled());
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
    fn dock_roundness_defaults_clamps_and_persists_independently() {
        let mut s: Settings = toml::from_str("icon_size = 48\ndock_size = 75").unwrap();
        assert_eq!(s.dock_roundness, DEFAULT_DOCK_ROUNDNESS);
        let dimensions = (s.icon_size, s.dock_size, s.icon_spacing, s.dock_x, s.dock_y);
        s.dock_roundness = 255;
        let s = s.validate();
        assert_eq!(s.dock_roundness, 100);
        assert_eq!(
            (s.icon_size, s.dock_size, s.icon_spacing, s.dock_x, s.dock_y),
            dimensions
        );
        let encoded = toml::to_string_pretty(&s).unwrap();
        assert_eq!(toml::from_str::<Settings>(&encoded).unwrap(), s);
    }

    #[test]
    fn icon_shape_and_media_settings_persist_without_resizing_dock() {
        for shape in IconShape::ALL {
            let original = Settings::default();
            let s = Settings {
                icon_shape: shape,
                show_media: false,
                ..original.clone()
            };
            let copy: Settings = toml::from_str(&toml::to_string_pretty(&s).unwrap()).unwrap();
            assert_eq!(copy.icon_shape, shape);
            assert!(!copy.show_media);
            assert_eq!(copy.icon_size, original.icon_size);
            assert_eq!(copy.dock_size, original.dock_size);
            assert!(shape.artwork_inset(48.0) < 24.0);
        }
        let old: Settings = toml::from_str("").unwrap();
        assert_eq!(old.icon_shape, IconShape::Native);
        assert!(old.show_media);
        assert_eq!(IconShape::Square.radius(40.0), 0.0);
        assert_eq!(IconShape::Circle.radius(40.0), 20.0);
    }

    #[test]
    fn clock_and_widgets_preferences_round_trip() {
        let s = Settings {
            clock_24h: true,
            show_widgets: false,
            ..Settings::default()
        };
        let encoded = toml::to_string_pretty(&s).unwrap();
        let decoded: Settings = toml::from_str(&encoded).unwrap();
        assert!(decoded.clock_24h);
        assert!(!decoded.show_widgets);
        let old: Settings = toml::from_str("").unwrap();
        assert!(!old.clock_24h);
        assert!(old.show_widgets);
    }

    #[test]
    fn preferences_roundtrip() {
        let s = Settings::default();
        let encoded = toml::to_string_pretty(&s).unwrap();
        assert_eq!(toml::from_str::<Settings>(&encoded).unwrap(), s);
    }

    #[test]
    fn floats_are_written_in_their_shortest_form_and_roundtrip_exactly() {
        let s = Settings {
            icon_size: 47.5,
            magnification: 1.35,
            dock_x: 0.1,
            ..Settings::default()
        };
        let encoded = toml::to_string_pretty(&s).unwrap();
        assert!(encoded.contains("magnification = 1.35\n"), "{encoded}");
        assert!(encoded.contains("dock_x = 0.1\n"), "{encoded}");
        assert_eq!(toml::from_str::<Settings>(&encoded).unwrap(), s);
    }

    #[test]
    fn save_then_load_roundtrips_and_leaves_no_tmp() {
        let d = TempDir::new("roundtrip");
        let p = d.file();
        let s = Settings {
            theme: Theme::Dark,
            opacity: 70,
            ..Settings::default()
        };
        s.save_to(&p).unwrap();
        s.save_to(&p).unwrap(); // overwrite path
        assert_eq!(Settings::load_from(&p), (s, LoadOutcome::Loaded));
        assert!(!p.with_extension("toml.tmp").exists());
    }

    #[test]
    fn concurrent_saves_never_corrupt_the_file() {
        let d = TempDir::new("concurrent");
        let p = d.file();
        std::thread::scope(|scope| {
            for i in 0..8_u8 {
                let p = &p;
                scope.spawn(move || {
                    for _ in 0..10 {
                        Settings {
                            opacity: 60 + i,
                            ..Settings::default()
                        }
                        .save_to(p)
                        .unwrap();
                    }
                });
            }
        });
        let (loaded, outcome) = Settings::load_from(&p);
        assert_eq!(outcome, LoadOutcome::Loaded);
        assert!(OPACITY.contains(&loaded.opacity));
        assert!(!p.with_extension("toml.tmp").exists());
    }

    #[test]
    fn missing_file_yields_defaults() {
        let d = TempDir::new("missing");
        let (s, outcome) = Settings::load_from(&d.file());
        assert_eq!(
            (s, outcome.clone()),
            (Settings::default(), LoadOutcome::Missing)
        );
        assert_eq!(outcome.user_message(), None);
    }

    #[test]
    fn future_profile_is_protected_and_known_fields_survive() {
        let d = TempDir::new("future");
        let p = d.file();
        let raw = "version = 99\nicon_size = 60\nfuture_flag = true\n";
        fs::write(&p, raw).unwrap();
        let (s, outcome) = Settings::load_from(&p);
        assert_eq!(s.icon_size, 60.0);
        assert!(outcome.requires_read_only());
        assert_eq!(fs::read_to_string(&p).unwrap(), raw);
    }

    #[test]
    fn migration_snapshots_original_bytes() {
        let d = TempDir::new("migration-snapshot");
        let p = d.file();
        let raw = "version = 4\nicon_size = 68\nshow_clock = false\n";
        fs::write(&p, raw).unwrap();
        let (s, outcome) = Settings::load_from(&p);
        assert_eq!(s.icon_size, 68.0);
        assert!(!s.show_clock);
        let LoadOutcome::Migrated { from, backup } = outcome else {
            panic!("missing migration backup");
        };
        assert_eq!(from, 4);
        assert_eq!(fs::read_to_string(backup).unwrap(), raw);
        assert_eq!(fs::read_to_string(&p).unwrap(), raw);
    }

    #[test]
    fn empty_file_is_valid_and_yields_defaults() {
        let d = TempDir::new("empty");
        fs::write(d.file(), "").unwrap();
        let (s, outcome) = Settings::load_from(&d.file());
        assert_eq!(outcome, LoadOutcome::Loaded);
        assert_eq!(s, Settings::default());
    }

    #[test]
    fn corrupt_file_is_backed_up_and_defaults_used() {
        let d = TempDir::new("corrupt");
        let p = d.file();
        fs::write(&p, "mode = [[[ not toml").unwrap();
        let (s, outcome) = Settings::load_from(&p);
        assert_eq!(s, Settings::default());
        assert!(!p.exists());
        assert!(p.with_extension("toml.bad").exists());
        assert!(matches!(
            outcome,
            LoadOutcome::Reset {
                backup: Some(_),
                ..
            }
        ));
        assert!(outcome
            .user_message()
            .unwrap()
            .contains("settings.toml.bad"));
    }

    #[test]
    fn non_utf8_file_is_backed_up() {
        let d = TempDir::new("binary");
        let p = d.file();
        fs::write(&p, [0xff, 0xfe, 0x00, 0x80]).unwrap();
        let (s, outcome) = Settings::load_from(&p);
        assert_eq!(s, Settings::default());
        assert!(matches!(outcome, LoadOutcome::Reset { .. }));
        assert!(p.with_extension("toml.bad").exists());
    }

    #[test]
    fn repeated_corruption_keeps_every_backup() {
        // Regression: the second backup used to overwrite the first.
        let d = TempDir::new("backups");
        let p = d.file();
        for round in ["FIRST", "SECOND", "THIRD"] {
            fs::write(&p, format!("{round} [[[")).unwrap();
            let _ = Settings::load_from(&p);
        }
        let read = |name: &str| fs::read_to_string(d.0.join(name)).unwrap();
        assert!(read("settings.toml.bad").starts_with("FIRST"));
        assert!(read("settings.toml.bad.1").starts_with("SECOND"));
        assert!(read("settings.toml.bad.2").starts_with("THIRD"));
    }

    #[test]
    fn one_invalid_value_does_not_reset_the_rest() {
        // Regression: an unknown enum value used to discard the whole file.
        let d = TempDir::new("salvage");
        let p = d.file();
        let original =
            "theme = \"HighContrast\"\nicon_size = 70\nopacity = 75\nanimations = false\n";
        fs::write(&p, original).unwrap();
        let (s, outcome) = Settings::load_from(&p);
        assert_eq!(s.icon_size, 70.0);
        assert_eq!(s.opacity, 75);
        assert!(!s.animations);
        assert_eq!(s.theme, Theme::System, "only the bad value falls back");
        let LoadOutcome::Salvaged { dropped, backup } = outcome else {
            panic!("expected Salvaged");
        };
        assert_eq!(dropped, ["theme"]);
        // The user's file stays in place, and a copy of the original is kept.
        assert_eq!(fs::read_to_string(&p).unwrap(), original);
        assert_eq!(fs::read_to_string(backup.unwrap()).unwrap(), original);
    }

    #[test]
    fn wrong_types_are_dropped_individually() {
        let d = TempDir::new("types");
        fs::write(
            d.file(),
            "icon_size = \"big\"\nmonitor = -1\nshow_clock = false\n",
        )
        .unwrap();
        let (s, outcome) = Settings::load_from(&d.file());
        assert!(!s.show_clock);
        assert_eq!(s.icon_size, DEFAULT_ICON_SIZE);
        assert_eq!(s.monitor, 0);
        let LoadOutcome::Salvaged { mut dropped, .. } = outcome else {
            panic!("expected Salvaged");
        };
        dropped.sort();
        assert_eq!(dropped, ["icon_size", "monitor"]);
    }

    #[test]
    fn a_broken_pin_is_dropped_but_good_pins_survive() {
        let d = TempDir::new("pins");
        fs::write(
            d.file(),
            "[[pinned]]\nname = \"Good\"\npath = 'C:\\good.exe'\n\n[[pinned]]\nname = \"No path\"\n\n[[pinned]]\nname = \"Also good\"\npath = 'C:\\also.exe'\n",
        )
        .unwrap();
        let (s, outcome) = Settings::load_from(&d.file());
        let names: Vec<_> = s.pinned.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Good", "Also good"]);
        assert!(
            matches!(&outcome, LoadOutcome::Salvaged { dropped, .. } if dropped == &["pinned[1]"])
        );
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_file_is_left_alone() {
        // A directory where the file should be: unreadable, but not "corrupt".
        let d = TempDir::new("unreadable");
        let p = d.file();
        fs::create_dir(&p).unwrap();
        let (s, outcome) = Settings::load_from(&p);
        assert_eq!(s, Settings::default());
        assert!(matches!(outcome, LoadOutcome::Unreadable(_)));
        assert!(p.is_dir(), "must not be moved or deleted");
        assert!(!p.with_extension("toml.bad").exists());
    }
}

#[cfg(test)]
mod advanced_dock_tests {
    use super::*;

    #[test]
    fn dock_configuration_is_bounded_and_deduplicates_rules() {
        let mut settings = Settings::default();
        settings.dock_display_count = 255;
        settings.preview_delay_ms = u32::MAX;
        settings.recent_document_limit = 255;
        settings.launcher_default_filter = 255;
        settings.extra_displays[0].alignment = f32::NAN;
        settings.app_rules = vec![
            AppRule {
                app: PathBuf::from(r"C:\Test.exe"),
                hidden: true,
                ..AppRule::default()
            },
            AppRule {
                app: PathBuf::from(r"c:\test.exe"),
                ..AppRule::default()
            },
            AppRule::default(),
        ];
        settings.normalize_dock_options();
        assert_eq!(settings.dock_display_count, 3);
        assert_eq!(settings.preview_delay_ms, 1500);
        assert_eq!(settings.recent_document_limit, 12);
        assert_eq!(settings.launcher_default_filter, 2);
        assert_eq!(settings.extra_displays[0].alignment, 0.5);
        assert_eq!(settings.app_rules.len(), 1);
        assert!(settings.app_hidden(Path::new(r"C:\Test.exe")));
    }

    #[test]
    fn custom_icon_rule_rejects_network_and_non_image_paths() {
        let app = PathBuf::from(r"C:\App.exe");
        let mut settings = Settings::default();
        settings.app_rules.push(AppRule {
            app: app.clone(),
            icon: PathBuf::from(r"\\server\share\app.ico"),
            ..AppRule::default()
        });
        assert!(settings.custom_icon(&app).is_none());
        settings.app_rules[0].icon = PathBuf::from(r"C:\Icons\app.exe");
        assert!(settings.custom_icon(&app).is_none());
        settings.app_rules[0].icon = PathBuf::from(r"C:\Icons\app.png");
        assert_eq!(
            settings.custom_icon(&app),
            Some(settings.app_rules[0].icon.as_path())
        );
    }

    #[test]
    fn extended_display_and_rule_preferences_round_trip() {
        let mut settings = Settings::default();
        settings.dock_display_count = 3;
        settings.extra_displays[1].edge = DockEdge::Left;
        settings.extra_displays[1].alignment = 0.25;
        settings.app_rules.push(AppRule {
            app: PathBuf::from(r"C:\App.exe"),
            accept_files: true,
            ..AppRule::default()
        });
        let encoded = toml::to_string_pretty(&settings).unwrap();
        let decoded: Settings = toml::from_str(&encoded).unwrap();
        assert_eq!(decoded.extra_displays, settings.extra_displays);
        assert_eq!(decoded.dock_display_count, 3);
        assert_eq!(decoded.app_rules, settings.app_rules);
    }
}
#[cfg(test)]
#[test]
fn dock_experience_preferences_roundtrip_and_normalize() {
    let mut settings: Settings = toml::from_str("icon_size = 48").unwrap();
    assert_eq!(settings.recent_app_limit, 6);
    settings.folder_stack_list = true;
    settings.folder_stack_fan = true;
    settings.recent_app_limit = 255;
    settings.glass_transparency = 255;
    settings.dock_display_count = 3;
    settings.cursor_display_only = true;
    settings.avoid_window_overlap = true;
    settings.magnification_radius = 99.0;
    settings.normalize_dock_options();
    assert!(!settings.folder_stack_fan);
    assert!(!settings.avoid_window_overlap);
    assert_eq!(settings.recent_app_limit, *RECENT_LIMIT.end());
    assert_eq!(settings.glass_transparency, *EFFECT_PERCENT.end());
    assert_eq!(settings.magnification_radius, *MAGNIFICATION_RADIUS.end());
    let copy: Settings = toml::from_str(&toml::to_string(&settings).unwrap()).unwrap();
    assert!(copy.cursor_display_only);
    assert_eq!(copy.recent_app_limit, settings.recent_app_limit);
    assert_eq!(copy.glass_transparency, settings.glass_transparency);
}
