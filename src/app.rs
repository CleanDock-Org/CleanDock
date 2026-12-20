//! The dock UI: model reconciliation, macOS-inspired magnification, springs, bounce, drag-reorder, Quick Settings.
use crate::{
    bus::{Bus, Event},
    controls::{self, Command as Control, Page, PanelInput},
    platform::{
        self, appearance,
        audio::AudioCmd,
        bluetooth,
        brightness::BrightnessCmd,
        launcher, menu, preview,
        radios::{RadioCmd, RadioSnapshot},
        shell, wifi,
    },
    settings::{DockEdge, DockStyle, Mode, PinnedApp, Settings, Theme},
    types::*,
    update_state::{Status as UpdateStatus, REPO},
};
#[path = "../Updates/dock_updates.rs"]
mod dock_updates;
#[path = "ui/secondary_docks.rs"]
mod secondary_docks;

use eframe::egui::{epaint::PathShape, *};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    ffi::c_void,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    time::{Duration, Instant, SystemTime},
};
use tokio::sync::broadcast::{self, error::TryRecvError};
use windows::Win32::Foundation::HWND;

const PAD: f32 = 10.0;
const START_W: f32 = 38.0;
const START_LOGO_BYTES: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/cleandock-startmenu.ico"));
const WIDGET_W: f32 = 38.0;

// Decode once during startup. Keep the artwork's original colors and transparency.
fn decode_start_logo(bytes: &[u8]) -> Option<ColorImage> {
    if bytes.is_empty() {
        return None;
    }
    let rgba = match ::image::load_from_memory_with_format(bytes, ::image::ImageFormat::Ico) {
        Ok(image) => image.into_rgba8(),
        Err(error) => {
            tracing::warn!("Invalid embedded ICO: {error}; using built-in logo");
            return None;
        }
    };
    let size = [rgba.width() as usize, rgba.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()))
}

#[cfg(test)]
mod start_logo_tests {
    use super::*;

    #[test]
    fn missing_or_invalid_icon_uses_fallback() {
        assert!(decode_start_logo(&[]).is_none());
        assert!(decode_start_logo(b"not an icon").is_none());
    }

    #[test]
    fn valid_ico_preserves_alpha_and_dimensions() {
        let icon = ::image::RgbaImage::from_pixel(16, 16, ::image::Rgba([30, 120, 200, 128]));
        let mut data = std::io::Cursor::new(Vec::new());
        ::image::DynamicImage::ImageRgba8(icon)
            .write_to(&mut data, ::image::ImageFormat::Ico)
            .unwrap();
        let decoded = decode_start_logo(data.get_ref()).unwrap();
        assert_eq!(decoded.size, [16, 16]);
        assert_eq!(
            decoded.pixels[0],
            Color32::from_rgba_unmultiplied(30, 120, 200, 128)
        );
    }
}

// ---------- springs ----------
#[derive(Clone, Copy, Default)]
struct Spring {
    v: f32,
    vel: f32,
}
impl Spring {
    fn at(v: f32) -> Self {
        Self { v, vel: 0.0 }
    }
    /// Returns true while still moving. `zeta` < 1 gives the elastic overshoot.
    fn step(&mut self, target: f32, dt: f32, k: f32, zeta: f32) -> bool {
        if (self.v - target).abs() <= 0.0015 && self.vel.abs() <= 0.02 {
            *self = Self::at(target);
            return false;
        }
        let c = 2.0 * zeta * k.sqrt();
        let n = ((dt / 0.004).ceil() as i32).max(1);
        let h = dt / n as f32;
        for _ in 0..n {
            let a = k * (target - self.v) - c * self.vel;
            self.vel += a * h;
            self.v += self.vel * h;
        }
        let moving = (self.v - target).abs() > 0.0015 || self.vel.abs() > 0.02;
        if !moving {
            *self = Self::at(target);
        }
        moving
    }
}

// ---------- model ----------
#[derive(Clone, Copy, PartialEq, Eq)]
enum ItemKind {
    App,
    Recent,
    Folder,
    Recycle,
    Minimized,
    TaskView,
}
struct ItemData {
    kind: ItemKind,
    key: String,
    name: String,
    path: PathBuf,
    args: String,
    pinned: bool,
    windows: Vec<AppWindow>,
}

struct AnimItem {
    kind: ItemKind,
    key: String,
    name: String,
    path: PathBuf,
    args: String,
    pinned: bool,
    windows: Vec<AppWindow>,
    presence: Spring,
    alive: bool,
}
impl AnimItem {
    fn new(key: &str) -> Self {
        Self {
            kind: ItemKind::App,
            key: key.into(),
            name: String::new(),
            path: PathBuf::new(),
            args: String::new(),
            pinned: false,
            windows: vec![],
            presence: Spring::at(0.0),
            alive: true,
        }
    }
    fn apply(&mut self, d: ItemData) {
        self.kind = d.kind;
        self.name = d.name;
        self.path = d.path;
        self.args = d.args;
        self.pinned = d.pinned;
        self.windows = d.windows;
    }
}

struct ItemLayout {
    rect: Rect,
}
struct DockLayout {
    screen: Rect,
    panel: Rect,
    items: Vec<ItemLayout>,
    status: Rect,
    divider_x: f32,
    start: Rect,
    settings_app: Rect,
    widgets: Rect,
    media: Rect,
}

enum Action {
    Click(usize),
    DoubleClick(usize),
    MiddleClick(usize),
    ContextItem(usize),
    ContextDock,
    ToggleQuick,
    Notifications,
    Widgets,
    Media(platform::media::Command),
    Drag(usize, Pos2),
    DragEnd(usize, Pos2),
    MoveDock(Pos2, bool, bool),
    ResizeDock(bool, bool),
    Control(Control),
    Start,
    SettingsApp,
}
#[derive(Clone)]
enum ItemMenu {
    None,
    Activate(isize),
    Launch,
    LaunchElevated,
    TogglePin,
    ShowInFolder,
    Properties,
    CloseAll,
    MuteNotifications,
    RecentDestinations,
    EmptyRecycle,
}
#[derive(Clone)]
enum DockMenu {
    None,
    Settings,
    ToggleMode,
    ToggleAutostart,
    MoveTo(usize),
    Update,
    Quit,
    WindowsTaskbar,
    Shortcut(&'static [u16]),
}

pub struct DockApp {
    hwnd: HWND,
    rx: broadcast::Receiver<Event>,
    settings: Settings,
    safe_mode: bool,
    icon_tx: mpsc::Sender<PathBuf>,
    audio_tx: mpsc::Sender<AudioCmd>,
    radio_tx: mpsc::Sender<RadioCmd>,
    native_switch_tx: mpsc::Sender<platform::native_quick::Switch>,
    native_switch_rx: mpsc::Receiver<platform::native_quick::Reply>,
    native_switches: platform::native_quick::Switches,
    quick_acrylic: appearance::AcrylicBackdrop,
    dock_acrylic: appearance::AcrylicBackdrop,
    window_motion: appearance::WindowMotion,
    resize_drag: Option<(i32, i32, f32, f32)>,
    fullscreen_active: bool,
    brightness_tx: mpsc::Sender<BrightnessCmd>,
    snapshot: Arc<Snapshot>,
    notification_tx: mpsc::Sender<platform::notifications::Command>,
    notification_rx: mpsc::Receiver<platform::notifications::Update>,
    notification_tracker: platform::notifications::Tracker,
    order: Vec<String>,
    items: Vec<AnimItem>,
    icons: HashMap<String, TextureHandle>,
    start_logo: Option<TextureHandle>,
    requested: HashMap<String, Instant>,
    icon_order: VecDeque<String>,
    icon_retry_at: Instant,
    last_wall_frame: SystemTime,
    shell_recovery: bool,
    battery_health: Option<u8>,
    appbar_height: i32,
    appbar_edge: Option<DockEdge>,
    appbar_retry_at: Option<Instant>,
    replacement_pending: bool,
    replacement_attempt_at: Instant,
    power: PowerState,
    audio: AudioState,
    net: NetState,
    radios: RadioSnapshot,
    brightness: Option<u8>,
    light: bool,
    system_light: bool,
    update: UpdateStatus,
    update_at: Instant,
    cancel_update: Arc<AtomicBool>,
    bus_tx: broadcast::Sender<Event>,
    hover: Spring,
    quick: Spring,
    quick_open: bool,
    media_tx: mpsc::Sender<platform::media::Command>,
    media_rx: mpsc::Receiver<Option<platform::media::NowPlaying>>,
    media: Option<platform::media::NowPlaying>,
    media_artwork: Option<TextureHandle>,
    welcome_open: bool,
    whats_new_open: bool,
    settings_open: bool,
    settings_focus: bool,
    settings_tab: controls::SettingsTab,
    page: Page,
    panel_input: PanelInput,
    popup_x: Option<f32>,
    popup_dock: Option<Rect>,
    dock_drag: Option<Vec2>,
    last_panel: Rect,
    tooltip_rect: Option<Rect>,
    previews: preview::Preview,
    launcher_refreshed: Option<Instant>,
    wifi_tx: mpsc::Sender<wifi::Cmd>,
    bluetooth_tx: mpsc::Sender<bluetooth::Cmd>,
    launcher_tx: mpsc::Sender<()>,
    file_search_tx: mpsc::Sender<platform::file_search::Request>,
    file_search: FileSearchResult,
    file_search_id: u64,
    wifi_list: WifiList,
    bluetooth_list: BluetoothList,
    launcher_apps: Vec<LauncherEntry>,
    launcher_loading: bool,
    launcher_previous_foreground: Option<isize>,
    detail_refresh_at: Instant,
    audio_outputs: Vec<AudioOutput>,
    mag_x: f32,
    notice: Option<(String, Instant)>,
    brightness_at: Instant,
    startup: bool,
    startup_change: Option<mpsc::Receiver<Result<(), String>>>,
    save_at: Option<Instant>,
    save_notice: bool,
    shell_handle: Option<isize>,
    appbar_monitor: Option<(i32, i32, i32, i32)>,
    max_width: f32,
    item_offset: usize,
    launching: HashMap<String, Instant>,
    minimizing: HashMap<String, Instant>,
    dragging: Option<String>,
    last_centers: Vec<(String, f32)>,
    last_frame: Instant,
    last_place: (i32, i32, i32, i32),
    last_hit: Vec<crate::geometry::HitRegion>,
    visibility: crate::dock_features::Visibility,
    background_overlap: bool,
    last_overlap_scan: Instant,
    native_hidden: bool,
    extras_tx: mpsc::Sender<platform::dock_extras::Command>,
    extras_rx: mpsc::Receiver<platform::dock_extras::Update>,
    folder: Option<PathBuf>,
    destination_title: Option<String>,
    destination_request: u64,
    stack_paths: HashSet<String>,
    folder_entries: Vec<platform::dock_extras::Entry>,
    folder_animation_at: Instant,
    folder_error: Option<String>,
    recent_documents: Vec<platform::dock_extras::Entry>,
    recycle_count: Option<u64>,
    spring_hover: Option<(String, Instant, bool)>,
    badge_history: Vec<controls::NotificationActivity>,
    last_badges: HashMap<String, (usize, bool)>,
    frame_badges: HashMap<String, platform::notifications::Badge>,
    monitors: Vec<platform::monitors::Mon>,
    monitors_at: Instant,
    native_widgets: bool,
    secondary_docks: HashMap<String, secondary_docks::SecondaryDock>,
    dock_model_generation: u64,
    notification_model: Vec<ItemData>,
    secondary_panel: Option<secondary_docks::SecondaryPanel>,
    gaming_active: bool,
    gaming_checked: Instant,
    identify_until: Option<Instant>,
    retry_release: Option<crate::update_state::Release>,
}

impl DockApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        rt: tokio::runtime::Handle,
        bus: Bus,
        rx: broadcast::Receiver<Event>,
        settings: Settings,
        safe_mode: bool,
        manual_launch: bool,
        icon_tx: mpsc::Sender<PathBuf>,
        audio_tx: mpsc::Sender<AudioCmd>,
        radio_tx: mpsc::Sender<RadioCmd>,
        brightness_tx: mpsc::Sender<BrightnessCmd>,
        wifi_tx: mpsc::Sender<wifi::Cmd>,
        bluetooth_tx: mpsc::Sender<bluetooth::Cmd>,
        launcher_tx: mpsc::Sender<()>,
        file_search_tx: mpsc::Sender<platform::file_search::Request>,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        platform::set_resource_mode(settings.low_resource_mode, false);
        controls::set_diagnostic_logging(settings.diagnostic_logging);
        let hwnd = match cc.window_handle()?.as_raw() {
            RawWindowHandle::Win32(h) => HWND(h.hwnd.get() as *mut c_void),
            _ => return Err("not a Win32 window".into()),
        };
        let (media_tx, media_rx) = platform::media::spawn(cc.egui_ctx.clone());
        platform::notifications::set_emergency_enabled(settings.emergency_restore);
        let (notification_tx, notification_rx) =
            platform::notifications::spawn(cc.egui_ctx.clone(), settings.show_notification_badges);
        let (native_switch_tx, native_switch_rx) =
            platform::native_quick::spawn(cc.egui_ctx.clone());
        let (extras_tx, extras_rx) = platform::dock_extras::spawn(cc.egui_ctx.clone());
        let _ = extras_tx.send(platform::dock_extras::Command::Recycle(
            settings.show_recycle_bin,
        ));
        appearance::style_window(hwnd);
        platform::clickaway::set_dock(hwnd);
        // Wake the UI whenever any subsystem publishes; egui otherwise sleeps (zero idle CPU).
        let ctx = cc.egui_ctx.clone();
        let mut wake = bus.subscribe();
        rt.spawn(async move {
            loop {
                match wake.recv().await {
                    Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => ctx.request_repaint(),
                    Err(_) => break,
                }
            }
        });
        let system_light = platform::theme::read().unwrap_or(false);
        let light = match settings.theme {
            Theme::System => system_light,
            Theme::Light => true,
            Theme::Dark => false,
        };
        if let Some(root) = std::env::var_os("SystemRoot") {
            if let Ok(bytes) = std::fs::read(PathBuf::from(root).join("Fonts/segoeui.ttf")) {
                let mut fonts = FontDefinitions::default();
                fonts
                    .font_data
                    .insert("Segoe UI".into(), FontData::from_owned(bytes));
                fonts
                    .families
                    .entry(FontFamily::Proportional)
                    .or_default()
                    .insert(0, "Segoe UI".into());
                cc.egui_ctx.set_fonts(fonts);
            }
        }
        cc.egui_ctx.set_visuals(if light {
            Visuals::light()
        } else {
            Visuals::dark()
        });
        let start_logo = decode_start_logo(START_LOGO_BYTES).map(|image| {
            cc.egui_ctx
                .load_texture("cleandock-startmenu", image, TextureOptions::LINEAR)
        });
        let replacement_pending = settings.mode == Mode::Replacement;
        let whats_new_open = !safe_mode && crate::startup_health::whats_new_pending();
        let welcome_open = manual_launch && !safe_mode && !whats_new_open && settings.show_welcome;
        let mut this = Self {
            hwnd,
            rx,
            settings,
            safe_mode,
            icon_tx,
            audio_tx,
            radio_tx,
            native_switch_tx,
            native_switch_rx,
            native_switches: Default::default(),
            quick_acrylic: Default::default(),
            dock_acrylic: Default::default(),
            window_motion: Default::default(),
            resize_drag: None,
            fullscreen_active: false,
            brightness_tx,
            snapshot: Arc::new(Snapshot::default()),
            notification_tx,
            notification_rx,
            notification_tracker: Default::default(),
            order: vec![],
            items: vec![],
            icons: HashMap::new(),
            start_logo,
            requested: HashMap::new(),
            icon_order: VecDeque::new(),
            icon_retry_at: Instant::now(),
            last_wall_frame: SystemTime::now(),
            shell_recovery: false,
            battery_health: None,
            appbar_height: -1,
            appbar_edge: None,
            appbar_retry_at: None,
            replacement_pending,
            replacement_attempt_at: Instant::now()
                .checked_sub(Duration::from_secs(1))
                .unwrap_or_else(Instant::now),
            power: PowerState::default(),
            audio: AudioState::default(),
            net: NetState::default(),
            radios: RadioSnapshot::default(),
            brightness: None,
            light,
            system_light,
            update: if REPO.is_empty() {
                UpdateStatus::Unconfigured
            } else {
                UpdateStatus::Idle
            },
            update_at: Instant::now(),
            cancel_update: Arc::new(AtomicBool::new(false)),
            bus_tx: bus.sender(),
            hover: Spring::at(0.0),
            quick: Spring::at(0.0),
            quick_open: false,
            media_tx,
            media_rx,
            media: None,
            media_artwork: None,
            welcome_open,
            whats_new_open,
            settings_open: safe_mode,
            settings_focus: safe_mode,
            settings_tab: controls::SettingsTab::default(),
            page: Page::Quick,
            panel_input: PanelInput::default(),
            popup_x: None,
            popup_dock: None,
            dock_drag: None,
            last_panel: Rect::NOTHING,
            tooltip_rect: None,
            previews: preview::Preview::new(),
            launcher_refreshed: None,
            wifi_tx,
            bluetooth_tx,
            launcher_tx,
            file_search_tx,
            file_search: FileSearchResult::default(),
            file_search_id: 0,
            wifi_list: WifiList::default(),
            bluetooth_list: BluetoothList::default(),
            launcher_apps: vec![],
            launcher_loading: false,
            launcher_previous_foreground: None,
            detail_refresh_at: Instant::now(),
            audio_outputs: vec![],
            mag_x: 0.0,
            notice: None,
            brightness_at: Instant::now(),
            startup: platform::autostart::is_enabled(),
            startup_change: None,
            save_at: None,
            save_notice: false,
            shell_handle: platform::taskbar::shell_handle(),
            appbar_monitor: None,
            max_width: 1200.0,
            item_offset: 0,
            launching: HashMap::new(),
            minimizing: HashMap::new(),
            dragging: None,
            last_centers: vec![],
            last_frame: Instant::now(),
            last_place: (0, 0, 0, 0),
            last_hit: vec![],
            visibility: Default::default(),
            background_overlap: false,
            last_overlap_scan: Instant::now()
                .checked_sub(Duration::from_secs(1))
                .unwrap_or_else(Instant::now),
            native_hidden: false,
            extras_tx,
            extras_rx,
            folder: None,
            destination_title: None,
            destination_request: 0,
            stack_paths: HashSet::new(),
            folder_entries: vec![],
            folder_animation_at: Instant::now(),
            folder_error: None,
            recent_documents: vec![],
            recycle_count: None,
            spring_hover: None,
            badge_history: vec![],
            last_badges: HashMap::new(),
            frame_badges: HashMap::new(),
            monitors: platform::monitors::list(),
            monitors_at: Instant::now(),
            native_widgets: platform::widgets::enabled(),
            secondary_docks: HashMap::new(),
            dock_model_generation: 0,
            notification_model: Vec::new(),
            secondary_panel: None,
            gaming_active: false,
            gaming_checked: Instant::now(),
            identify_until: None,
            retry_release: None,
        };
        this.refresh_monitor_selection();
        this.inspect_pins();
        this.rebuild(); // pinned icons exist even before window enumeration publishes
        platform::win_key::set_shortcuts(this.settings.shortcuts);
        this.sync_replacement_controls();
        if this.settings.auto_check_updates && !REPO.is_empty() {
            this.check_updates();
        }
        Ok(this)
    }

    // ----- model -----
    fn desired(
        &self,
        order: &mut Vec<String>,
        monitor: Option<isize>,
        primary: bool,
    ) -> Vec<ItemData> {
        let mut groups: HashMap<String, Vec<AppWindow>> = HashMap::new();
        let mut ordered: HashSet<String> = order.iter().cloned().collect();
        let additional = if primary && monitor.is_some() {
            secondary_docks::selected_monitors(
                &self.monitors,
                self.settings.monitor,
                self.settings.dock_display_count,
            )
        } else {
            Vec::new()
        };
        let visible_window = |w: &&AppWindow| {
            (!self.settings.current_desktop_only || w.current_desktop)
                && !self.settings.app_hidden(&w.exe)
                && monitor.is_none_or(|m| {
                    w.monitor_handle == m
                        || (primary
                            && !additional
                                .iter()
                                .any(|display| display.handle.0 as isize == w.monitor_handle))
                })
        };
        for w in self.snapshot.windows.iter().filter(|w| visible_window(w)) {
            let key = key_of(&w.exe);
            if ordered.insert(key.clone()) {
                order.push(key.clone());
            }
            groups.entry(key).or_default().push(w.clone());
        }
        let pinned_keys: HashSet<String> = self
            .settings
            .pinned
            .iter()
            .map(|p| key_of(&p.path))
            .collect();
        order.retain(|k| groups.contains_key(k) && !pinned_keys.contains(k));
        let mut out = vec![];
        for p in self
            .settings
            .pinned
            .iter()
            .filter(|p| !self.settings.app_hidden(&p.path))
        {
            let k = key_of(&p.path);
            out.push(ItemData {
                // Avoid inspecting remote network paths during UI reconciliation.
                kind: if self.settings.folder_stacks && self.stack_paths.contains(&k) {
                    ItemKind::Folder
                } else {
                    ItemKind::App
                },
                key: k.clone(),
                name: p.name.clone(),
                path: p.path.clone(),
                args: p.args.clone(),
                pinned: true,
                windows: groups.get(&k).cloned().unwrap_or_default(),
            });
        }
        for k in order.iter() {
            if !self.settings.show_running {
                break;
            }
            let ws = &groups[k];
            out.push(ItemData {
                kind: ItemKind::App,
                key: k.clone(),
                name: display_name(&ws[0].exe),
                path: ws[0].exe.clone(),
                args: String::new(),
                pinned: false,
                windows: ws.clone(),
            });
        }
        if self.settings.show_recent_apps {
            for p in self
                .settings
                .recent_apps
                .iter()
                .filter(|p| {
                    let k = key_of(&p.path);
                    !pinned_keys.contains(&k)
                        && !groups.contains_key(&k)
                        && !self.settings.app_hidden(&p.path)
                })
                .take(usize::from(self.settings.recent_app_limit))
            {
                out.push(ItemData {
                    kind: ItemKind::Recent,
                    key: key_of(&p.path),
                    name: p.name.clone(),
                    path: p.path.clone(),
                    args: p.args.clone(),
                    pinned: false,
                    windows: vec![],
                });
            }
        }
        if self.settings.show_minimized_windows {
            for w in self
                .snapshot
                .windows
                .iter()
                .filter(|w| visible_window(w))
                .filter(|w| w.minimized)
                .take(8)
            {
                out.push(ItemData {
                    kind: ItemKind::Minimized,
                    key: format!("minimized:{}", w.hwnd),
                    name: w.title.clone(),
                    path: w.exe.clone(),
                    args: String::new(),
                    pinned: false,
                    windows: vec![w.clone()],
                });
            }
        }
        if self.settings.task_view_button {
            out.push(ItemData {
                kind: ItemKind::TaskView,
                key: "cleandock:task-view".into(),
                name: "Window overview".into(),
                path: PathBuf::new(),
                args: String::new(),
                pinned: false,
                windows: vec![],
            });
        }
        if self.settings.show_recycle_bin {
            out.push(ItemData {
                kind: ItemKind::Recycle,
                key: "cleandock:recycle".into(),
                name: "Recycle Bin".into(),
                path: PathBuf::from("shell:RecycleBinFolder"),
                args: String::new(),
                pinned: false,
                windows: vec![],
            });
        }
        out
    }

    fn rebuild(&mut self) {
        self.dock_model_generation = self.dock_model_generation.wrapping_add(1);
        // The notification center represents applications across all docks.
        self.notification_model = self.desired(&mut Vec::new(), None, true);

        let filter = if self.monitors.len() > 1
            && self.settings.dock_display_count > 1
            && self.settings.per_display_windows
        {
            self.monitors
                .get(self.settings.monitor)
                .map(|m| m.handle.0 as isize)
        } else {
            None
        };
        let mut order = std::mem::take(&mut self.order);
        let desired = self.desired(&mut order, filter, true);
        self.order = order;
        let old_keys: Vec<String> = self.items.iter().map(|i| i.key.clone()).collect();
        let mut old: HashMap<String, AnimItem> = std::mem::take(&mut self.items)
            .into_iter()
            .map(|i| (i.key.clone(), i))
            .collect();
        let mut new = Vec::with_capacity(desired.len());
        for d in desired {
            let mut it = old.remove(&d.key).unwrap_or_else(|| AnimItem::new(&d.key));
            it.apply(d);
            it.alive = true;
            new.push(it);
        }
        for (idx, k) in old_keys.iter().enumerate() {
            if let Some(mut it) = old.remove(k) {
                it.alive = false;
                it.windows.clear();
                let at = idx.min(new.len());
                new.insert(at, it);
            }
        }
        self.items = new;
        self.request_missing_dock_icons();
    }

    fn request_icon(&mut self, path: PathBuf) {
        let key = key_of(&path);
        if self.icons.contains_key(&key)
            || self
                .requested
                .get(&key)
                .is_some_and(|at| at.elapsed() < Duration::from_secs(30))
        {
            return;
        }
        if self.requested.len() < 512 && self.icon_tx.send(path).is_ok() {
            self.requested.insert(key, Instant::now());
        }
    }

    fn request_missing_dock_icons(&mut self) {
        self.requested
            .retain(|_, at| at.elapsed() < Duration::from_secs(30));
        let paths: Vec<_> = self
            .items
            .iter()
            .filter(|it| it.alive && !matches!(it.kind, ItemKind::TaskView | ItemKind::Recycle))
            .filter(|it| !self.icons.contains_key(&key_of(&it.path)))
            .map(|it| it.path.clone())
            .collect();
        for path in paths {
            self.request_icon(path);
        }
        let custom: Vec<_> = self
            .settings
            .app_rules
            .iter()
            .filter_map(|r| self.settings.custom_icon(&r.app).map(|p| p.to_owned()))
            .collect();
        for path in custom {
            self.request_icon(path);
        }
    }

    fn trim_icon_cache(&mut self) {
        // Keep all dock items, and a bounded number of recently loaded other icons.
        let limit = if self.settings.low_resource_mode {
            128
        } else {
            256
        };
        let mut live: HashSet<_> = self
            .items
            .iter()
            .filter(|it| it.alive)
            .map(|it| key_of(&it.path))
            .collect();
        if self.settings.dock_display_count > 1 {
            live.extend(self.snapshot.windows.iter().map(|w| key_of(&w.exe)));
        }
        live.extend(
            self.settings
                .app_rules
                .iter()
                .filter_map(|r| self.settings.custom_icon(&r.app))
                .map(key_of),
        );
        let mut inspected = 0;
        let count = self.icon_order.len();
        while self.icons.len() > limit && inspected < count {
            let Some(key) = self.icon_order.pop_front() else {
                break;
            };
            if live.contains(&key) {
                self.icon_order.push_back(key);
            } else {
                self.icons.remove(&key);
            }
            inspected += 1;
        }
    }

    fn save_preferences(&self) {
        if self.safe_mode || crate::startup_health::panicked() {
            return;
        }
        if let Err(e) = self.settings.save() {
            tracing::warn!("save settings: {e}");
        }
    }

    fn inspect_pins(&self) {
        if self.settings.folder_stacks {
            let _ = self.extras_tx.send(platform::dock_extras::Command::Inspect(
                self.settings
                    .pinned
                    .iter()
                    .map(|p| p.path.clone())
                    .collect(),
            ));
        }
    }
    fn pin(&mut self, name: String, path: PathBuf, args: String) {
        let k = key_of(&path);
        if self.settings.pinned.iter().any(|p| key_of(&p.path) == k) {
            return;
        }
        self.settings.pinned.push(PinnedApp { name, path, args });
        self.inspect_pins();
        self.save_preferences();
        self.rebuild();
    }

    fn pin_dropped(&mut self, p: PathBuf) {
        if p.extension()
            .map_or(false, |e| e.eq_ignore_ascii_case("lnk"))
        {
            if let Some((t, a)) = shell::resolve_lnk(&p) {
                let n = display_name(&t);
                self.pin(n, t, a);
                return;
            }
        }
        let n = display_name(&p);
        self.pin(n, p, String::new());
    }

    fn open_dropped_file(
        &mut self,
        app: &std::path::Path,
        args: &str,
        kind: ItemKind,
        file: PathBuf,
    ) {
        if !matches!(kind, ItemKind::App | ItemKind::Recent)
            || !args.is_empty()
            || !app.is_absolute()
            || !file.is_absolute()
            || !matches!(app.components().next(), Some(std::path::Component::Prefix(prefix)) if matches!(prefix.kind(), std::path::Prefix::Disk(_)))
            || !app
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
            || !self
                .settings
                .app_rule(app)
                .is_some_and(|rule| rule.accept_files)
        {
            self.notify("File drop unavailable for this app. Enable Open dropped files with this app in the application rules for a compatible desktop executable without launch arguments.".into());
            return;
        }
        // A separate OS argument preserves spaces and quotes without interpreting
        // the dropped path as a command or modifying the source file.
        let app = app.to_owned();
        let tx = self.bus_tx.clone();
        std::thread::spawn(move || {
            if let Err(error) = std::process::Command::new(app).arg(file).spawn() {
                let _ = tx.send(Event::Notice(format!(
                    "Could not open dropped file: {error}"
                )));
            }
        });
    }

    fn drain(&mut self, ctx: &Context) {
        let mut latest_snapshot = None;
        for _ in 0..512 {
            match self.rx.try_recv() {
                Ok(Event::Windows(s)) => latest_snapshot = Some(s),
                Ok(Event::Power(p)) => self.power = p,
                Ok(Event::Audio(a)) => self.audio = a,
                Ok(Event::Net(n)) => self.net = n,
                Ok(Event::Radios(r)) => {
                    let wifi_changed = self.radios.wifi != r.wifi;
                    let bt_changed = self.radios.bluetooth != r.bluetooth;
                    self.radios = r;
                    if self.quick_open && self.page == Page::Wifi && wifi_changed {
                        if self.radios.wifi == Some(true) {
                            self.scan_wifi();
                        } else if self.radios.wifi == Some(false) {
                            self.wifi_list = WifiList::default();
                            self.panel_input.clear_sensitive();
                        }
                    }
                    if self.quick_open && self.page == Page::Bluetooth && bt_changed {
                        if self.radios.bluetooth == Some(true) {
                            self.scan_bluetooth();
                        } else if self.radios.bluetooth == Some(false) {
                            self.bluetooth_list = BluetoothList::default();
                        }
                    }
                }
                Ok(Event::WifiList(list)) => self.wifi_list = list,
                Ok(Event::BluetoothList(list)) => self.bluetooth_list = list,
                Ok(Event::FileSearch(result)) => {
                    if result.request == self.file_search_id
                        && ((self.quick_open && self.page == Page::Launcher)
                            || self.secondary_panel.is_some())
                    {
                        self.file_search = result;
                    }
                }
                Ok(Event::Launcher(apps)) => {
                    self.launcher_apps = apps;
                    // Pending or failed icons retry through the bounded backoff.
                    self.request_missing_dock_icons();
                    self.launcher_loading = false;
                    self.launcher_refreshed = Some(Instant::now());
                }
                Ok(Event::AudioOutputs(list)) => self.audio_outputs = list,
                Ok(Event::Brightness(monitor, b)) => {
                    if monitor == self.settings.monitor {
                        self.brightness = b;
                    }
                }
                Ok(Event::TaskbarConflicts(found)) => {
                    if let Some(message) = controls::update_background_conflicts(found) {
                        self.notify(message);
                    }
                }
                Ok(Event::Notice(s)) => self.notify(s),
                Ok(Event::Theme { light }) => {
                    self.system_light = light;
                    self.apply_theme(ctx);
                }
                Ok(Event::BatteryHealth(h)) => self.battery_health = h,
                Ok(Event::ClickAway) => self.close_panel(),
                Ok(Event::Shortcut(crate::shortcuts::ShortcutAction::Launcher)) => {
                    if self.settings.shortcuts.enabled && !self.safe_mode {
                        let opening = !self.quick_open || self.page != Page::Launcher;
                        if opening {
                            self.launcher_previous_foreground = appearance::foreground_window();
                        }
                        self.toggle_launcher();
                        if opening {
                            ctx.send_viewport_cmd(ViewportCommand::Focus);
                        } else {
                            // Only dismiss CleanDock's launcher. Keep the dock
                            // and the native taskbar guard active after closing.
                            if self.settings.edge_suppression_enabled() && !self.replacement_pending
                            {
                                platform::taskbar_visibility::nudge();
                            }
                            appearance::keep_topmost(self.hwnd);
                        }
                    }
                }
                Ok(Event::Shortcut(action)) => {
                    if self.settings.shortcuts.enabled && !self.safe_mode {
                        self.media_shortcut(action);
                    }
                }
                Ok(Event::WindowsKeyError(message)) => {
                    if self.settings.windows_key_enabled() {
                        self.notify(message);
                    }
                }
                Ok(Event::UpdateStatus(status)) => {
                    if matches!(self.update, UpdateStatus::Checking)
                        && matches!(
                            status,
                            UpdateStatus::Current
                                | UpdateStatus::Available(_)
                                | UpdateStatus::Failed(_)
                        )
                    {
                        let now =
                            unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
                        self.settings.last_update_check = format!(
                            "{:04}-{:02}-{:02} {:02}:{:02}{}",
                            now.wYear,
                            now.wMonth,
                            now.wDay,
                            now.wHour,
                            now.wMinute,
                            if matches!(status, UpdateStatus::Failed(_)) {
                                " (failed)"
                            } else {
                                ""
                            }
                        );
                        if !self.safe_mode && self.save_at.is_none() {
                            self.save_at = Some(Instant::now());
                        }
                    }
                    if matches!(
                        status,
                        UpdateStatus::InstallerOpen
                            | UpdateStatus::Finished(_)
                            | UpdateStatus::Current
                    ) {
                        self.retry_release = None;
                    }
                    if let UpdateStatus::Failed(message) = &status {
                        controls::record_diagnostic(&format!("Update failed: {message}"));
                    }
                    if !matches!(self.update, UpdateStatus::Cancelling)
                        || !matches!(status, UpdateStatus::Downloading { .. })
                    {
                        if let UpdateStatus::Available(release) = &status {
                            if self.settings.update_notifications
                                && !self.quiet_now()
                                && !self.safe_mode
                            {
                                self.notify(format!(
                                    "CleanDock {} available · Open dock notifications",
                                    release.version
                                ));
                            }
                        }
                        self.update = status;
                    }
                }
                Ok(Event::Icon { key, size, rgba }) => {
                    self.requested.remove(&key);
                    self.icon_order.retain(|k| k != &key);
                    self.icon_order.push_back(key.clone());
                    let img = ColorImage::from_rgba_premultiplied(size, &rgba);
                    self.icons.insert(
                        key.clone(),
                        ctx.load_texture(key, img, TextureOptions::LINEAR),
                    );
                }
                Err(TryRecvError::Lagged(_)) => {
                    ctx.request_repaint();
                }
                Err(_) => break,
            }
        }
        if let Some(snapshot) =
            latest_snapshot.filter(|next| next.as_ref() != self.snapshot.as_ref())
        {
            let mut changed = self.snapshot.windows != snapshot.windows;
            if self.settings.show_recent_apps && self.snapshot.foreground != snapshot.foreground {
                if let Some(w) = snapshot
                    .windows
                    .iter()
                    .find(|w| w.hwnd == snapshot.foreground)
                {
                    let k = key_of(&w.exe);
                    if !self
                        .settings
                        .recent_apps
                        .first()
                        .is_some_and(|p| key_of(&p.path) == k)
                    {
                        self.settings.recent_apps.retain(|p| key_of(&p.path) != k);
                        self.settings.recent_apps.insert(
                            0,
                            PinnedApp {
                                name: display_name(&w.exe),
                                path: w.exe.clone(),
                                args: String::new(),
                            },
                        );
                        self.settings.recent_apps.truncate(12);
                        changed = true;
                    }
                }
            }
            self.snapshot = snapshot;
            if let Some(message) = controls::update_conflict_warning(&self.snapshot.windows) {
                self.notify(message);
            }
            if changed {
                self.rebuild();
                let live: HashSet<String> = self
                    .snapshot
                    .windows
                    .iter()
                    .map(|w| key_of(&w.exe))
                    .chain(
                        self.items
                            .iter()
                            .filter(|item| item.alive)
                            .map(|item| item.key.clone()),
                    )
                    .collect();
                self.notification_tracker.retain_apps(&live);
            }
        }
    }

    fn drain_notifications(&mut self, ctx: &Context) {
        use platform::notifications::Update;
        for _ in 0..256 {
            let Ok(event) = self.notification_rx.try_recv() else {
                break;
            };
            match event {
                Update::Flash { key, at } if self.settings.show_notification_badges => {
                    self.notification_tracker.flash(key, at);
                }
                Update::Toasts(toasts) if self.settings.show_notification_badges => {
                    self.notification_tracker.update_toasts(toasts);
                }
                Update::Access(message) => self.notify(message),
                Update::EmergencyRestore => self.control(Control::Restore, ctx),
                _ => {}
            }
        }
        if !self.settings.show_notification_badges {
            return;
        }
        let apps: Vec<_> = self
            .notification_model
            .iter()
            .filter(|item| matches!(item.kind, ItemKind::App | ItemKind::Recent))
            .map(|item| platform::notifications::AppIdentity {
                key: item.key.as_str(),
                name: item.name.as_str(),
                app_ids: item
                    .windows
                    .iter()
                    .filter_map(|w| w.app_id.as_deref())
                    .collect(),
                running: !item.windows.is_empty(),
            })
            .collect();
        // Clear only when Windows confirms foreground activation (not merely
        // on a click that may open a picker or fail to launch the application).
        let foreground = appearance::foreground_window();
        if let Some(window) = self
            .snapshot
            .windows
            .iter()
            .find(|w| Some(w.hwnd) == foreground)
        {
            let key = key_of(&window.exe);
            self.notification_tracker
                .acknowledge(&key, window.app_id.as_deref(), &apps);
        }
    }

    fn notification_badges(&self) -> HashMap<String, platform::notifications::Badge> {
        if !self.settings.show_notification_badges || self.settings.do_not_disturb {
            return HashMap::new();
        }
        let apps: Vec<_> = self
            .notification_model
            .iter()
            .filter(|item| matches!(item.kind, ItemKind::App | ItemKind::Recent))
            .map(|item| platform::notifications::AppIdentity {
                key: item.key.as_str(),
                name: item.name.as_str(),
                app_ids: item
                    .windows
                    .iter()
                    .filter_map(|w| w.app_id.as_deref())
                    .collect(),
                running: !item.windows.is_empty(),
            })
            .collect();
        let mut badges = self.notification_tracker.badges(&apps);
        badges.retain(|key, _| !self.settings.muted_apps.contains(key));
        badges
    }

    // A stable display name survives display ordering changes. If unplugged,
    // temporarily use the primary display and restore the preference on reconnect.
    fn refresh_monitor_selection(&mut self) {
        let next = platform::monitors::list();
        let topology_changed = next.len() != self.monitors.len()
            || next
                .iter()
                .zip(&self.monitors)
                .any(|(a, b)| !a.same_topology(b));
        let old_selected = self.monitors.get(self.settings.monitor).map(|m| m.handle);
        let geometry_changed = topology_changed
            || next
                .iter()
                .zip(&self.monitors)
                .any(|(a, b)| a.work != b.work);
        self.monitors = next;
        if !self.monitors.is_empty() {
            if self.settings.monitor_device.is_empty() {
                self.settings.monitor = self.settings.monitor.min(self.monitors.len() - 1);
                self.settings.monitor_device = self.monitors[self.settings.monitor].identity();
            } else if let Some(index) = self
                .monitors
                .iter()
                .position(|m| m.matches_device(&self.settings.monitor_device))
            {
                self.settings.monitor = index;
                let identity = self.monitors[index].identity();
                if self.settings.monitor_device != identity {
                    let old =
                        std::mem::replace(&mut self.settings.monitor_device, identity.clone());
                    for profile in &mut self.settings.display_profiles {
                        if profile.device.eq_ignore_ascii_case(&old) {
                            profile.device = identity.clone();
                        }
                    }
                    if !self.safe_mode && self.save_at.is_none() {
                        self.save_at = Some(Instant::now());
                    }
                }
            } else {
                // Keep the disconnected preference; display 1 is temporary.
                self.settings.monitor = 0;
            }
        }
        if geometry_changed {
            self.previews.dismiss();
            self.secondary_panel = None;
            self.popup_x = None;
            self.popup_dock = None;
            self.last_hit.clear();
        }
        if topology_changed
            || self.monitors.get(self.settings.monitor).map(|m| m.handle) != old_selected
        {
            self.secondary_docks.clear();
            self.gaming_checked = Instant::now()
                .checked_sub(Duration::from_secs(1))
                .unwrap_or_else(Instant::now);
            self.brightness = None;
            if !self.monitors.is_empty() {
                let _ = self
                    .brightness_tx
                    .send(BrightnessCmd::Refresh(self.settings.monitor));
            }
            platform::winwatch::refresh();
            self.rebuild();
        }
        self.seed_extra_profiles();
    }

    fn seed_extra_profiles(&mut self) {
        if self.safe_mode || !self.settings.remember_display_positions {
            return;
        }
        let displays = secondary_docks::selected_monitors(
            &self.monitors,
            self.settings.monitor,
            self.settings.dock_display_count,
        );
        let mut changed = false;
        for (slot, monitor) in displays.iter().enumerate() {
            let device = monitor.identity();
            if !self
                .settings
                .extra_display_profiles
                .iter()
                .any(|p| p.device.eq_ignore_ascii_case(&device))
            {
                let placement = self.settings.extra_placement(&device, slot);
                self.settings.set_extra_placement(&device, slot, placement);
                changed = true;
            }
        }
        if changed && self.save_at.is_none() {
            self.save_at = Some(Instant::now());
        }
    }

    fn remember_profile(settings: &mut Settings) {
        if !settings.remember_display_positions || settings.monitor_device.is_empty() {
            return;
        }
        settings
            .display_profiles
            .retain(|p| p.device != settings.monitor_device);
        settings.display_profiles.insert(
            0,
            crate::settings::DisplayProfile {
                device: settings.monitor_device.clone(),
                edge: settings.dock_edge,
                x: settings.dock_x,
                y: settings.dock_y,
            },
        );
        settings.display_profiles.truncate(32);
    }
    fn restore_profile(settings: &mut Settings) {
        if !settings.remember_display_positions {
            return;
        }
        if let Some(p) = settings
            .display_profiles
            .iter()
            .find(|p| p.device == settings.monitor_device)
        {
            settings.dock_edge = p.edge;
            settings.dock_x = p.x.clamp(0., 1.);
            settings.dock_y = p.y.clamp(0., 1.);
        }
    }
    fn select_monitor(&mut self, index: usize) {
        if let Some(m) = self.monitors.get(index) {
            let name = m.identity();
            if index != self.settings.monitor || name != self.settings.monitor_device {
                Self::remember_profile(&mut self.settings);
                self.settings.monitor = index;
                self.settings.monitor_device = name;
                if self.dock_drag.is_none() {
                    Self::restore_profile(&mut self.settings);
                }
                self.brightness = None;
                let _ = self.brightness_tx.send(BrightnessCmd::Refresh(index));
                self.rebuild();
            }
        }
    }

    fn release_work_area(&mut self) {
        platform::appbar::unregister();
        self.appbar_height = -1;
        self.appbar_edge = None;
        self.appbar_monitor = None;
        self.appbar_retry_at = None;
        // Query synchronously AFTER ABM_REMOVE, not from the stale 2s cache.
        self.refresh_monitor_selection();
    }

    fn sync_work_area(&mut self) {
        let Some(m) = self.monitors.get(self.settings.monitor).copied() else {
            if self.appbar_height >= 0 {
                self.release_work_area();
            }
            return;
        };
        if !self.settings.avoid_window_overlap
            || self.settings.intelligent_hide
            || self.replacement_pending
            || self.dock_drag.is_some()
        {
            if self.appbar_height >= 0 || self.appbar_retry_at.is_some() {
                self.release_work_area();
            }
            return;
        }
        let edge = self.settings.dock_edge;
        let monitor = (m.full.left, m.full.top, m.full.right, m.full.bottom);
        // Target-monitor DPI, not the scale of the previously occupied window.
        // dock_rect has a 6pt outer margin; reserve only that + the actual dock.
        let thickness = ((self.panel_h() + 8.0) * m.scale()).ceil() as i32;
        let handoff = self.appbar_monitor != Some(monitor) || self.appbar_edge != Some(edge);
        let changed = handoff
            || self.appbar_height != thickness
            || platform::appbar::reserved_rect().is_none();
        if !changed {
            return;
        }
        if !handoff
            && self.appbar_height >= 0
            && platform::appbar::reserved_rect().is_some()
            && self
                .save_at
                .is_some_and(|at| at.elapsed() < Duration::from_millis(120))
        {
            return;
        }
        if self
            .appbar_retry_at
            .is_some_and(|when| Instant::now() < when)
        {
            return;
        }
        if platform::taskbar::shell_handle().is_none() {
            return;
        }
        if handoff {
            // One registered host at any time; never leave an old appbar behind.
            platform::appbar::unregister();
            self.appbar_height = -1;
            self.appbar_edge = None;
            self.appbar_monitor = None;
        }
        if platform::appbar::register(m.full)
            && platform::appbar::reserve_edge(m.full, thickness, edge)
        {
            self.appbar_height = thickness;
            self.appbar_monitor = Some(monitor);
            self.appbar_edge = Some(edge);
            if self.appbar_retry_at.take().is_some() {
                self.notify("Success · Windows work area reserved".into());
            }
        } else {
            platform::appbar::unregister();
            self.appbar_height = -1;
            self.appbar_monitor = None;
            self.appbar_edge = None;
            if self.appbar_retry_at.is_none() {
                self.notify("Failed · Windows could not reserve dock space; retrying.".into());
            }
            self.appbar_retry_at = Some(Instant::now() + Duration::from_secs(3));
        }
        // Windows updates each monitor's work area independently; immediately
        // refresh after both the removal and registration before laying out.
        self.refresh_monitor_selection();
    }

    fn move_dock_from_cursor(&mut self, pt: Pos2, lay: &DockLayout, ppp: f32, finish: bool) {
        let (px, py) = appearance::cursor_position().unwrap_or((
            self.last_place.0 + (pt.x * ppp).round() as i32,
            self.last_place.1 + (pt.y * ppp).round() as i32,
        ));
        if let Some(target) =
            platform::monitors::Mon::at_point(windows::Win32::Foundation::POINT { x: px, y: py })
        {
            if let Some(index) = self.monitors.iter().position(|m| m.handle == target.handle) {
                self.select_monitor(index);
            } else {
                self.refresh_monitor_selection();
                if let Some(index) = self.monitors.iter().position(|m| m.handle == target.handle) {
                    self.select_monitor(index);
                }
            }
            let full = target.full;
            // Coordinates relative to this monitor, in its own logical units.
            // The physical drag offset survives crossing a mixed-DPI boundary.
            let scale = target.scale().max(0.1);
            let screen = Rect::from_min_size(
                Pos2::ZERO,
                vec2(
                    (full.right - full.left) as f32 / scale,
                    (full.bottom - full.top) as f32 / scale,
                ),
            );
            let cursor = pos2(
                (px - full.left) as f32 / scale,
                (py - full.top) as f32 / scale,
            );
            let offset = self.dock_drag.unwrap_or(Vec2::ZERO) / scale;
            let mut size = lay.panel.size();
            if finish {
                let next_edge = crate::geometry::nearest_edge(screen, cursor);
                if next_edge.vertical() != self.settings.dock_edge.vertical() {
                    size = vec2(size.y, size.x);
                }
                let (x, y) = crate::geometry::position_for_center(screen, size, cursor - offset);
                self.settings.dock_edge = next_edge;
                (self.settings.dock_x, self.settings.dock_y) =
                    next_edge.anchor(if next_edge.vertical() { y } else { x });
            } else {
                (self.settings.dock_x, self.settings.dock_y) =
                    crate::geometry::position_for_center(screen, size, cursor - offset);
            }
        }
        if finish {
            self.dock_drag = None;
            Self::remember_profile(&mut self.settings);
            self.appbar_retry_at = None;
            self.sync_work_area();
            self.save_preferences();
        }
    }

    // ----- geometry -----
    fn status_content_w(&self) -> f32 {
        if self.settings.dock_edge.vertical() {
            return if self.settings.show_clock { 83.0 } else { 50.0 };
        }
        if self.settings.show_clock {
            if self.settings.clock_24h {
                185.0
            } else {
                195.0
            }
        } else {
            106.0
        }
    }
    fn status_w(&self) -> f32 {
        self.status_content_w()
            + if self.settings.dedicated_tray {
                30.0
            } else {
                0.0
            }
    }
    fn widgets_w(&self) -> f32 {
        if self.settings.show_widgets && self.native_widgets {
            WIDGET_W
        } else {
            0.0
        }
    }
    fn fixed_width(&self) -> f32 {
        PAD * 2.0
            + START_W
            + self.widgets_w()
            + self.slot_size()
            + self.settings.icon_spacing
            + 14.0
            + self.status_w()
    }
    fn media_w(&self) -> f32 {
        if !self.settings.show_media || self.media.is_none() {
            return 0.0;
        }
        if self.settings.dock_edge.vertical() {
            return if self.panel_h() >= 54.0 { 52.0 } else { 0.0 };
        }
        let app_slot = if self.items.is_empty() {
            0.0
        } else {
            self.slot_size() + self.settings.icon_spacing
        };
        controls::media_slot_width(self.max_width - self.fixed_width() - app_slot)
    }
    fn capacity(&self) -> usize {
        let available = self.max_width - self.fixed_width() - self.media_w();
        (available / (self.slot_size() + self.settings.icon_spacing))
            .floor()
            .max(1.0) as usize
    }
    fn visible_range(&self) -> std::ops::Range<usize> {
        let cap = self.capacity();
        let start = self.item_offset.min(self.items.len().saturating_sub(cap));
        start..(start + cap).min(self.items.len())
    }
    fn slot_size(&self) -> f32 {
        self.settings.icon_size
    }
    fn base(&self) -> f32 {
        self.settings.icon_size
    }
    fn quiet_now(&self) -> bool {
        self.settings.do_not_disturb || (self.settings.quiet_fullscreen && self.fullscreen_active)
    }

    fn animation_enabled(&self) -> bool {
        self.settings.animations
            && !self.gaming_active
            && !self.visibility.hidden
            && !self.settings.low_resource_mode
            && !self.settings.reduced_motion
            && !(self.settings.battery_saver_mode && self.power.battery_saver)
    }
    fn magnification(&self) -> f32 {
        if self.settings.animations
            && !self.gaming_active
            && !self.settings.low_resource_mode
            && !self.settings.reduced_motion
            && !(self.settings.battery_saver_mode && self.power.battery_saver)
        {
            self.settings.magnification
        } else {
            1.0
        }
    }
    fn head(&self) -> f32 {
        self.base() * (self.magnification() - 1.0)
            + 42.0
            + (self.base() + 9.0 - self.panel_h()).max(0.0)
    }
    fn panel_h(&self) -> f32 {
        self.settings
            .dock_size
            .max(self.settings.minimum_dock_height())
            .max(if self.settings.dock_edge.vertical() {
                64.0
            } else {
                0.0
            })
    }
    fn panel_w(&self) -> f32 {
        let base = self.slot_size();
        let slots: f32 = self
            .visible_range()
            .map(|n| (base + self.settings.icon_spacing) * self.items[n].presence.v.clamp(0.0, 1.0))
            .sum();
        let radius_budget = (self.settings.magnification_radius * 2.0).ceil() as usize;
        let extra = self.items.len().min(radius_budget) as f32
            * base
            * (self.magnification() - 1.0)
            * self.hover.v.clamp(0.0, 1.0);
        (self.fixed_width() + self.media_w() + slots + extra).min(self.max_width)
    }
    fn envelope_width(&self) -> f32 {
        let count = self.items.len().saturating_add(1).max(1);
        let bucket = count.div_ceil(4).saturating_mul(4) as f32;
        (PAD * 2.
            + START_W
            + self.widgets_w()
            + self.media_w()
            + bucket * (80. + self.settings.icon_spacing)
            + 160.
            + 14.
            + self.status_w())
        .min(self.max_width)
    }
    fn show_popup_media(&self) -> bool {
        !self.settings.show_media || (self.media.is_some() && self.media_w() == 0.0)
    }
    fn edge_position(&self) -> (f32, f32) {
        if self.dock_drag.is_some() {
            return (self.settings.dock_x, self.settings.dock_y);
        }
        let along = if self.settings.dock_edge.vertical() {
            self.settings.dock_y
        } else {
            self.settings.dock_x
        };
        self.settings.dock_edge.anchor(along)
    }
    fn flyout_h(&self) -> f32 {
        match self.page {
            Page::Quick => {
                controls::QUICK_HEIGHT
                    + if self.show_popup_media() {
                        controls::QUICK_MEDIA_HEIGHT
                    } else {
                        0.0
                    }
            }
            Page::Preferences => controls::SETTINGS_HEIGHT,
            Page::Launcher => controls::LAUNCHER_HEIGHT,
            Page::Notifications => controls::notification_height(
                self.frame_badges.len(),
                controls::notification_group_count(&self.badge_history),
                self.settings.update_notifications
                    && !self.safe_mode
                    && controls::update_notification_visible(Some(&self.update)),
                controls::has_conflict_warning(),
                self.settings.do_not_disturb,
            ),
            _ => controls::DETAIL_HEIGHT,
        }
    }

    fn layout(&self, screen: Rect, hover: f32, mx: f32) -> DockLayout {
        let real_screen = screen;
        let edge = self.settings.dock_edge;
        let vertical = edge.vertical();
        let screen = if vertical {
            crate::geometry::transpose_rect(screen)
        } else {
            screen
        };
        let (x, y) = self.edge_position();
        let (x, y) = if vertical { (y, x) } else { (x, y) };
        let base = self.base();
        let m = self.magnification();
        let slot_size = self.slot_size();
        let panel_w = self.panel_w().min((screen.width() - 4.0).max(1.0));
        let panel_h = self.panel_h();
        let panel = crate::geometry::dock_rect(screen, vec2(panel_w, panel_h), x, y);
        let status_w = self.status_w();
        let status = Rect::from_min_max(
            pos2(panel.right() - PAD - status_w, panel.top() + 6.0),
            pos2(panel.right() - PAD, panel.bottom() - 6.0),
        );
        let start = Rect::from_center_size(
            pos2(panel.left() + PAD + START_W / 2.0 - 2.0, panel.center().y),
            vec2(START_W - 4.0, panel.height() - 12.0),
        );
        let widgets = if self.widgets_w() > 0.0 {
            Rect::from_center_size(
                pos2(start.right() + WIDGET_W / 2.0, panel.center().y),
                vec2(WIDGET_W - 5.0, panel.height() - 12.0),
            )
        } else {
            Rect::NOTHING
        };
        let settings_app = Rect::from_center_size(
            pos2(
                start.right() + self.widgets_w() + 3. + slot_size / 2.,
                panel.bottom() - 9. - base / 2.,
            ),
            vec2(base, base),
        );
        let range = self.visible_range();
        let sigma = (slot_size + self.settings.icon_spacing) * self.settings.magnification_radius;
        let slot_total: f32 = range
            .clone()
            .map(|i| {
                (slot_size + self.settings.icon_spacing) * self.items[i].presence.v.clamp(0.0, 1.0)
            })
            .sum();
        let bounds_left =
            start.right() + self.widgets_w() + 3.0 + slot_size + self.settings.icon_spacing;
        let media_width = self.media_w();
        let media_right = status.left() - 9.0;
        let media = if media_width > 0.0 {
            Rect::from_min_max(
                pos2(media_right - media_width + 8.0, panel.top() + 6.0),
                pos2(media_right, panel.bottom() - 6.0),
            )
        } else {
            Rect::NOTHING
        };
        let bounds_right = media_right - media_width;
        let midpoint = (bounds_left + bounds_right) / 2.0;
        let mut x = midpoint - slot_total / 2.0;
        let mut slots = Vec::new();
        for i in range.clone() {
            let presence = self.items[i].presence.v.clamp(0.0, 1.0);
            let slot = (slot_size + self.settings.icon_spacing) * presence;
            let center = x + slot / 2.0;
            let strength = (m - 1.0) * hover.clamp(0.0, 1.0);
            let sc = if strength > 0.0001 {
                crate::dock_features::magnification(mx - center, sigma, strength)
            } else {
                1.0
            };
            slots.push((i, slot, base * presence, base * (sc - 1.0) * presence));
            x += slot;
        }
        let extra: f32 = slots.iter().map(|s| s.3).sum();
        let fit = if extra > 0.0 {
            ((bounds_right - bounds_left - slot_total) / extra).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let mut items: Vec<ItemLayout> = (0..self.items.len())
            .map(|_| ItemLayout {
                rect: Rect::NOTHING,
            })
            .collect();
        let mut x = midpoint - (slot_total + extra * fit) / 2.0;
        for (i, slot, base_size, added) in slots {
            let width = slot + added * fit;
            let size = base_size + added * fit;
            let c = pos2(
                x + width / 2.0,
                panel.bottom() - 9.0 - size / 2.0 + self.bounce_offset(&self.items[i]),
            );
            items[i] = ItemLayout {
                rect: Rect::from_center_size(c, Vec2::splat(size)),
            };
            x += width;
        }
        let mirror = |r: Rect| {
            if matches!(edge, DockEdge::Top | DockEdge::Left) && r.is_positive() {
                Rect::from_min_max(
                    pos2(r.left(), 2.0 * panel.center().y - r.bottom()),
                    pos2(r.right(), 2.0 * panel.center().y - r.top()),
                )
            } else {
                r
            }
        };
        let real = |r: Rect| {
            if vertical && r.is_positive() {
                crate::geometry::transpose_rect(r)
            } else {
                r
            }
        };
        for item in &mut items {
            item.rect = real(mirror(item.rect));
        }
        DockLayout {
            screen: real_screen,
            panel: real(panel),
            items,
            status: real(status),
            divider_x: status.left() - 5.0,
            start: real(start),
            settings_app: real(mirror(settings_app)),
            widgets: real(widgets),
            media: real(media),
        }
    }

    fn bounce_offset(&self, it: &AnimItem) -> f32 {
        if !self.animation_enabled() || !self.settings.animation_profile.expressive() {
            return 0.0;
        }
        if self.settings.minimize_feedback {
            if let Some(at) = self.minimizing.get(&it.key) {
                let t = at.elapsed().as_secs_f32() / 0.35;
                if t < 1. {
                    return -self.settings.icon_size * 0.12 * (std::f32::consts::PI * t).sin();
                }
            }
        }
        if !self.settings.launch_bounce {
            return 0.0;
        }
        match self.launching.get(&it.key) {
            Some(t0) => {
                let t = t0.elapsed().as_secs_f32();
                if t > 1.15 {
                    0.0
                } else {
                    -self.settings.icon_size
                        * 0.42
                        * (std::f32::consts::PI * t / 0.62).sin().abs()
                        * (1.0 - t / 1.15)
                }
            }
            None => 0.0,
        }
    }

    // ----- painting -----
    fn draw(&mut self, ui: &mut Ui, lay: &DockLayout, actions: &mut Vec<Action>) {
        let ctx = ui.ctx().clone();
        let p = ui.painter().clone();
        let light = self.light;
        let alpha = (self.settings.opacity as f32
            * if self.settings.effective_glass() && self.dock_acrylic.active() {
                2.55 - 1.65 * f32::from(self.settings.glass_transparency) / 100.0
            } else if self.settings.effective_glass() {
                1.75
            } else {
                2.55
            })
        .round() as u8;
        let (mut fill, border, fg) = if light {
            (
                Color32::from_rgba_unmultiplied(245, 248, 252, alpha),
                Color32::from_black_alpha(34),
                Color32::from_gray(30),
            )
        } else {
            (
                Color32::from_rgba_unmultiplied(26, 30, 38, alpha),
                Color32::from_white_alpha(54),
                Color32::from_gray(235),
            )
        };
        if self.settings.custom_tint {
            let [r, g, b] = self.settings.tint;
            fill = Color32::from_rgba_unmultiplied(r, g, b, alpha);
        } else if self.settings.dock_style == DockStyle::Retro {
            fill = Color32::from_rgba_unmultiplied(106, 116, 127, alpha);
        } else if self.settings.adaptive_glass && self.settings.effective_glass() {
            fill = if light {
                Color32::from_rgba_unmultiplied(227, 237, 250, alpha)
            } else {
                Color32::from_rgba_unmultiplied(33, 44, 61, alpha)
            };
        }
        self.tooltip_rect = None;
        let radius =
            crate::geometry::dock_corner_radius(lay.panel, self.settings.effective_roundness());
        // Two inexpensive shadow layers (the native region clips the rest).
        if self.settings.dock_shadow > 0 {
            let strength = f32::from(self.settings.dock_shadow) / 100.0;
            // Match the small native region around the dock rather than a
            // full-monitor transparent input surface.
            for i in (1..=3).rev() {
                let e = i as f32 * 1.3;
                p.rect_filled(
                    lay.panel.expand(e).translate(vec2(0.0, 1.0)),
                    Rounding::same(radius + e),
                    Color32::from_black_alpha((22.0 * strength) as u8),
                );
            }
        }
        p.rect_filled(lay.panel, Rounding::same(radius), fill);
        p.rect_stroke(
            lay.panel,
            Rounding::same(radius),
            Stroke::new(1.0_f32, border),
        );

        let vertical = self.settings.dock_edge.vertical();
        let classic = self.settings.dock_style == DockStyle::Classic
            && self.settings.dock_edge == DockEdge::Bottom;
        if classic {
            let r = lay.panel;
            let y = r.bottom() - r.height() * 0.46;
            let inset = (r.width() * 0.08).min(24.0);
            let shelf = vec![
                pos2(r.left() + inset, y),
                pos2(r.right() - inset, y),
                pos2(r.right() - 2.0, r.bottom() - 5.0),
                pos2(r.left() + 2.0, r.bottom() - 5.0),
            ];
            p.add(Shape::convex_polygon(
                shelf,
                Color32::from_rgba_unmultiplied(175, 185, 198, alpha),
                Stroke::new(1.0_f32, Color32::from_white_alpha(150)),
            ));
            p.line_segment(
                [
                    pos2(r.left() + 4.0, r.bottom() - 4.0),
                    pos2(r.right() - 4.0, r.bottom() - 4.0),
                ],
                Stroke::new(3.0_f32, Color32::from_gray(75)),
            );
        }
        // Restrained edge lighting gives the floating dock a finished surface
        // without additional effects, blur allocations or layout changes.
        if !classic && !self.settings.effective_glass() {
            let inner = lay.panel.shrink(1.0);
            if inner.is_positive() {
                p.rect_stroke(
                    inner,
                    Rounding::same((radius - 1.0).max(0.0)),
                    Stroke::new(
                        0.65_f32,
                        Color32::from_white_alpha(if light { 140 } else { 18 }),
                    ),
                );
            }
        }
        if self.settings.effective_glass() {
            let inner = lay.panel.shrink(1.5);
            if inner.is_positive() {
                p.rect_stroke(
                    inner,
                    Rounding::same((radius - 1.5).max(0.0)),
                    Stroke::new(
                        1.0_f32,
                        Color32::from_white_alpha(if light { 175 } else { 90 }),
                    ),
                );
                let highlight = Rect::from_min_max(
                    pos2(
                        inner.left() + radius.min(inner.width() * 0.25),
                        inner.top() + 2.0,
                    ),
                    pos2(
                        inner.right() - radius.min(inner.width() * 0.25),
                        inner.top() + 4.0,
                    ),
                );
                if highlight.is_positive() {
                    p.rect_filled(
                        highlight,
                        1.0,
                        Color32::from_white_alpha(if light { 150 } else { 65 }),
                    );
                }
            }
        }

        // Drag the dock by its top edge or empty glass. Application icons
        // retain their own click/drag handling.
        let bg = ui.interact(lay.panel, Id::new("dock_bg"), Sense::click_and_drag());
        if bg.drag_started() || bg.dragged() || bg.drag_stopped() {
            if let Some(pt) = ui.input(|i| i.pointer.interact_pos()) {
                actions.push(Action::MoveDock(pt, bg.drag_started(), bg.drag_stopped()));
            }
        }
        if bg.secondary_clicked() {
            actions.push(Action::ContextDock);
        }

        let pointer = ctx.input(|i| i.pointer.hover_pos());
        let badges = &self.frame_badges;
        let mut tooltip: Option<(Rect, String)> = None;
        for (i, (it, l)) in self.items.iter().zip(&lay.items).enumerate() {
            if l.rect.width() < 2.0 {
                continue;
            }
            let alpha = it.presence.v.clamp(0.0, 1.0);
            let dragging_me = self.dragging.as_deref() == Some(&it.key);
            let mut rect = l.rect;
            if self.animation_enabled() && !dragging_me {
                let id = Id::new(("dock-icon-position", &it.key));
                let target = rect.center();
                let previous = ctx.data_mut(|d| d.get_temp::<Pos2>(id).unwrap_or(target));
                let dt = ctx.input(|i| i.stable_dt).clamp(0.001, 0.05);
                let blend = 1.0
                    - (-dt
                        * 24.0
                        * self.settings.animation_profile.speed()
                        * self.settings.animation_speed)
                        .exp();
                let center = previous + (target - previous) * blend;
                if center.distance(target) > 0.4 {
                    ctx.request_repaint();
                }
                ctx.data_mut(|d| d.insert_temp(id, center));
                rect = Rect::from_center_size(center, rect.size());
                let active = it
                    .windows
                    .iter()
                    .any(|w| w.hwnd == self.snapshot.foreground);
                let focus = if self.settings.smooth_app_focus && self.settings.focus_indicator {
                    ctx.animate_bool(id.with("focus"), active)
                } else {
                    0.0
                };
                if self.settings.animation_profile.expressive() && self.settings.smooth_app_focus {
                    rect =
                        Rect::from_center_size(rect.center(), rect.size() * (1.0 + 0.045 * focus));
                }
            } else {
                ctx.data_mut(|d| {
                    d.insert_temp(Id::new(("dock-icon-position", &it.key)), rect.center())
                });
            }
            if dragging_me {
                if let Some(pt) = pointer {
                    rect = Rect::from_center_size(pt, rect.size());
                }
            }
            if self.settings.show_separators
                && i > 0
                && lay.items[i - 1].rect.is_positive()
                && ((self.items[i - 1].kind != it.kind
                    && (it.kind != ItemKind::App || self.items[i - 1].kind == ItemKind::Recent))
                    || (self.items[i - 1].pinned && !it.pinned)
                    || self
                        .settings
                        .app_rule(&it.path)
                        .is_some_and(|r| r.separator_before))
            {
                let prev = lay.items[i - 1].rect.center();
                let c = (prev.to_vec2() + rect.center().to_vec2()) * 0.5;
                let c = Pos2::ZERO + c;
                let d = if vertical {
                    vec2(lay.panel.width() * 0.27, 0.)
                } else {
                    vec2(0., lay.panel.height() * 0.27)
                };
                p.line_segment([c - d, c + d], Stroke::new(1.0_f32, border));
            }
            if self.settings.notification_wiggle
                && self.animation_enabled()
                && self.settings.animation_profile.expressive()
                && !dragging_me
            {
                if let Some(at) = badges.get(&it.key).and_then(|b| b.pulse) {
                    let t = at.elapsed().as_secs_f32();
                    if t < self.settings.notification_bounce_secs as f32 && t < 1.2 {
                        let d = (t * 23.).sin() * 4.5 * (1. - t / 1.2);
                        rect = rect.translate(match self.settings.dock_edge {
                            DockEdge::Bottom | DockEdge::Top => vec2(d, 0.),
                            DockEdge::Left | DockEdge::Right => vec2(0., d),
                        });
                        ctx.request_repaint_after(Duration::from_millis(16));
                    }
                }
            }
            if self.settings.classic_reflections && !vertical && !dragging_me {
                if let Some(t) = self.icons.get(&it.key) {
                    let depth = rect.height() * 0.20;
                    let (reflection, uv) = if self.settings.dock_edge == DockEdge::Bottom {
                        (
                            Rect::from_min_max(
                                pos2(rect.left(), rect.bottom()),
                                pos2(
                                    rect.right(),
                                    (rect.bottom() + depth).min(lay.panel.bottom() - 2.0),
                                ),
                            ),
                            Rect::from_min_max(pos2(0.0, 1.0), pos2(1.0, 0.80)),
                        )
                    } else {
                        (
                            Rect::from_min_max(
                                pos2(rect.left(), (rect.top() - depth).max(lay.panel.top() + 2.0)),
                                pos2(rect.right(), rect.top()),
                            ),
                            Rect::from_min_max(pos2(0.0, 0.20), pos2(1.0, 0.0)),
                        )
                    };
                    if reflection.is_positive() {
                        p.image(
                            t.id(),
                            reflection,
                            uv,
                            Color32::WHITE.gamma_multiply(alpha * 0.18),
                        );
                    }
                }
            }
            if self.animation_enabled()
                && self.settings.animation_profile.expressive()
                && self.settings.minimize_feedback
            {
                if let Some(at) = self.minimizing.get(&it.key) {
                    let t = (at.elapsed().as_secs_f32() / 0.35).clamp(0.0, 1.0);
                    if t < 1.0 {
                        let eased = 1.0 - (1.0 - t).powi(3);
                        let distance = (1.0 - eased) * 30.0;
                        let offset = match self.settings.dock_edge {
                            DockEdge::Bottom => vec2(0.0, -distance),
                            DockEdge::Top => vec2(0.0, distance),
                            DockEdge::Left => vec2(distance, 0.0),
                            DockEdge::Right => vec2(-distance, 0.0),
                        };
                        let ghost = Rect::from_center_size(
                            rect.center() + offset,
                            rect.size() * (1.0 + (1.0 - eased) * 0.6),
                        );
                        p.rect_filled(ghost, 5.0, fg.gamma_multiply(0.13 * (1.0 - t)));
                        p.rect_stroke(
                            ghost,
                            5.0,
                            Stroke::new(1.0_f32, fg.gamma_multiply(0.45 * (1.0 - t))),
                        );
                    }
                }
            }
            let remove_ready = dragging_me
                && self.settings.drag_to_remove
                && pointer.is_some_and(|pt| {
                    crate::dock_features::removal_distance(lay.panel, self.settings.dock_edge, pt)
                        >= self.base() * self.settings.drag_remove_distance
                });
            self.paint_icon(
                &p,
                it,
                rect,
                alpha
                    * if remove_ready {
                        0.38
                    } else if dragging_me {
                        0.85
                    } else {
                        1.0
                    },
                fg,
            );
            if remove_ready {
                let label = "Release to unpin";
                let tip = Rect::from_center_size(
                    rect.center() + vec2(0.0, -rect.height() / 2.0 - 16.0),
                    vec2(118.0, 27.0),
                );
                p.rect_filled(tip, 7.0, Color32::from_rgb(37, 41, 50));
                p.text(
                    tip.center(),
                    Align2::CENTER_CENTER,
                    label,
                    FontId::proportional(12.0),
                    Color32::WHITE,
                );
            }
            if let Some(badge) = badges
                .get(&it.key)
                .copied()
                .filter(|b| b.visible() && !self.quiet_now())
            {
                let flashing = self.settings.notification_bounce
                    && self.animation_enabled()
                    && badge.blinking(Duration::from_secs(
                        self.settings.notification_bounce_secs as u64,
                    ));
                if flashing {
                    ctx.request_repaint_after(Duration::from_millis(170));
                    let phase = badge.pulse.map_or(0, |at| at.elapsed().as_millis() / 330);
                    if phase % 2 == 0 {
                        p.rect_filled(rect, 8.0, Color32::from_rgba_unmultiplied(220, 30, 48, 60));
                        p.rect_stroke(
                            rect.shrink(0.5),
                            8.0,
                            Stroke::new(2.0_f32, Color32::from_rgb(234, 61, 68)),
                        );
                    }
                }
                let label = badge.text();
                let height = (rect.height() * 0.37).clamp(13.0, 19.0).min(rect.height());
                let width = (height
                    + if label.len() > 1 {
                        (label.len() - 1) as f32 * 6.0
                    } else {
                        0.0
                    })
                .min(rect.width());
                let r = Rect::from_min_size(
                    pos2(rect.right() - width, rect.top()),
                    vec2(width, height),
                );
                p.rect_filled(r, height / 2.0, Color32::from_rgb(206, 32, 50));
                p.text(
                    r.center(),
                    Align2::CENTER_CENTER,
                    label,
                    FontId::proportional((height * 0.65).min(12.0)),
                    Color32::WHITE,
                );
                if pointer.is_some_and(|pt| rect.contains(pt))
                    && self.settings.show_tooltips
                    && !self.quick_open
                {
                    let detail = if badge.count > 0 {
                        format!("{} · {} new Windows notification(s)", it.name, badge.count)
                    } else {
                        format!("{} · App requests attention", it.name)
                    };
                    tooltip = Some((l.rect, detail));
                }
            }
            if let Some(label) = crate::dock_features::window_group_label(it.windows.len())
                .filter(|_| it.alive && !dragging_me)
            {
                let height = (rect.height() * 0.32).clamp(12.0, 17.0).min(rect.height());
                let width = (height + label.len().saturating_sub(1) as f32 * 5.0).min(rect.width());
                let group = Rect::from_min_size(rect.left_top(), vec2(width, height));
                p.rect_filled(group, height / 2.0, Color32::from_rgb(38, 80, 138));
                p.text(
                    group.center(),
                    Align2::CENTER_CENTER,
                    label,
                    FontId::proportional((height * 0.68).min(11.0)),
                    Color32::WHITE,
                );
            }
            if !it.windows.is_empty() && !dragging_me {
                let fg_win = self.settings.focus_indicator
                    && it
                        .windows
                        .iter()
                        .any(|w| w.hwnd == self.snapshot.foreground);
                let c = match self.settings.dock_edge {
                    DockEdge::Bottom => pos2(l.rect.center().x, lay.panel.bottom() - 4.5),
                    DockEdge::Top => pos2(l.rect.center().x, lay.panel.top() + 4.5),
                    DockEdge::Left => pos2(lay.panel.left() + 4.5, l.rect.center().y),
                    DockEdge::Right => pos2(lay.panel.right() - 4.5, l.rect.center().y),
                };
                use crate::settings::IndicatorStyle::*;
                let indicator = self.indicator_color(if light {
                    Color32::from_rgb(32, 111, 208)
                } else {
                    Color32::from_rgb(119, 184, 255)
                });
                if self.settings.indicator_style == None {
                    // Explicitly disabled.
                } else if self.settings.indicator_style == Glow
                    || (classic && self.settings.indicator_style == Automatic)
                {
                    let glow = self.indicator_color(Color32::from_rgb(110, 205, 255));
                    p.circle_filled(c, 4.0, glow.gamma_multiply(alpha * 0.25));
                    p.circle_filled(
                        c,
                        2.0,
                        glow.gamma_multiply(alpha * if fg_win { 1.0 } else { 0.65 }),
                    );
                } else if self.settings.indicator_style == Bars
                    || (fg_win && self.settings.indicator_style == Automatic)
                {
                    p.rect_filled(
                        Rect::from_center_size(
                            c,
                            if vertical {
                                vec2(3.0, 13.0)
                            } else {
                                vec2(13.0, 3.0)
                            },
                        ),
                        2.0,
                        indicator.gamma_multiply(alpha * if fg_win { 1.0 } else { 0.6 }),
                    );
                } else {
                    p.circle_filled(
                        c,
                        2.0,
                        self.indicator_color(fg).gamma_multiply(0.55 * alpha),
                    );
                }
            }
            if !it.alive {
                continue;
            }
            let r = ui.interact(
                if dragging_me { l.rect } else { rect },
                Id::new(("item", &it.key)),
                Sense::click_and_drag(),
            );
            r.widget_info(|| {
                WidgetInfo::labeled(
                    WidgetType::Button,
                    true,
                    if it.windows.len() > 1 {
                        format!("{} · {} windows", it.name, it.windows.len())
                    } else {
                        it.name.clone()
                    },
                )
            });
            if r.hovered()
                && self.dragging.is_none()
                && self.settings.show_tooltips
                && !self.quick_open
            {
                // Running apps use a native live preview, not a textual count.
                if it.windows.is_empty() && !badges.contains_key(&it.key) {
                    tooltip = Some((l.rect, it.name.clone()));
                }
            }
            if r.double_clicked() && self.settings.double_click_minimize && !it.windows.is_empty() {
                actions.push(Action::DoubleClick(i));
            } else if r.clicked() {
                actions.push(Action::Click(i));
            }
            if r.middle_clicked() {
                actions.push(Action::MiddleClick(i));
            }
            if r.secondary_clicked() {
                actions.push(Action::ContextItem(i));
            }
            if it.pinned {
                if r.dragged() {
                    if let Some(pt) = pointer {
                        actions.push(Action::Drag(i, pt));
                    }
                }
                if r.drag_stopped() {
                    if let Some(pt) = pointer.or(r.interact_pointer_pos()) {
                        actions.push(Action::DragEnd(i, pt));
                    }
                }
            }
        }
        let grip = match self.settings.dock_edge {
            DockEdge::Bottom => Rect::from_center_size(
                pos2(lay.panel.center().x, lay.panel.top() + 4.),
                vec2(62., 8.),
            ),
            DockEdge::Top => Rect::from_center_size(
                pos2(lay.panel.center().x, lay.panel.bottom() - 4.),
                vec2(62., 8.),
            ),
            DockEdge::Left => Rect::from_center_size(
                pos2(lay.panel.right() - 4., lay.panel.center().y),
                vec2(8., 62.),
            ),
            DockEdge::Right => Rect::from_center_size(
                pos2(lay.panel.left() + 4., lay.panel.center().y),
                vec2(8., 62.),
            ),
        };
        let grab = ui.interact(grip, Id::new("move-dock-grip"), Sense::drag());
        p.rect_filled(
            Rect::from_center_size(
                grip.center(),
                if vertical {
                    vec2(2., 28.)
                } else {
                    vec2(28., 2.)
                },
            ),
            1.,
            fg.gamma_multiply(0.45),
        );
        if grab.drag_started() || grab.dragged() || grab.drag_stopped() {
            if let Some(pt) = ui.input(|i| i.pointer.interact_pos()) {
                actions.push(Action::MoveDock(
                    pt,
                    grab.drag_started(),
                    grab.drag_stopped(),
                ));
            }
        }
        grab.on_hover_cursor(CursorIcon::Grab)
            .on_hover_text("Drag dock to move");

        if self.settings.resize_from_dock {
            let center = if vertical {
                pos2(lay.panel.center().x, lay.status.top() - 5.0)
            } else {
                pos2(lay.divider_x, lay.panel.center().y)
            };
            let handle = Rect::from_center_size(
                center,
                if vertical {
                    vec2(lay.panel.width() - 16.0, 10.0)
                } else {
                    vec2(10.0, lay.panel.height() - 16.0)
                },
            );
            let response = ui.interact(handle, Id::new("dock-size-divider"), Sense::drag());
            if response.hovered() || response.dragged() {
                p.rect_filled(handle.shrink(2.0), 3.0, fg.gamma_multiply(0.22));
            }
            if response.drag_started() || response.dragged() || response.drag_stopped() {
                actions.push(Action::ResizeDock(
                    response.drag_started(),
                    response.drag_stopped(),
                ));
            }
            response
                .on_hover_cursor(if vertical {
                    CursorIcon::ResizeHorizontal
                } else {
                    CursorIcon::ResizeVertical
                })
                .on_hover_text("Drag to resize the dock");
        }

        // Distinct launch button and running-app overflow controls.
        let start = ui.interact(lay.start, Id::new("start_launch"), Sense::click());
        if start.hovered() || (self.quick_open && self.page == Page::Launcher) {
            p.rect_filled(lay.start.shrink(1.0), 11.0, fg.gamma_multiply(0.12));
        }
        let c = lay.start.center();
        // Theme-aware fallback logo (also the accent for the Settings indicator).
        let logo = if light {
            Color32::from_rgb(0, 104, 196)
        } else {
            Color32::from_rgb(89, 177, 249)
        };
        if let Some(texture) = &self.start_logo {
            let available = (lay.start.width().min(lay.start.height()) - 6.0).clamp(0.0, 28.0);
            let [w, h] = texture.size();
            let scale = available / w.max(h).max(1) as f32;
            let rect = Rect::from_center_size(c, vec2(w as f32 * scale, h as f32 * scale));
            p.image(
                texture.id(),
                rect,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        } else {
            for row in 0..2 {
                for col in 0..2 {
                    p.rect_filled(
                        Rect::from_center_size(
                            c + vec2(col as f32 * 10. - 5., row as f32 * 10. - 5.),
                            vec2(8.8, 8.8),
                        ),
                        0.,
                        logo,
                    );
                }
            }
        }
        if start.clicked() {
            actions.push(Action::Start);
        }
        if start.hovered() && !self.quick_open && self.settings.show_tooltips {
            tooltip = Some((lay.start, "Start".into()));
        }
        let settings = ui.interact(
            lay.settings_app,
            Id::new("built-in-settings-app"),
            Sense::click(),
        );
        if settings.hovered() || self.settings_open {
            p.rect_filled(lay.settings_app.expand(1.0), 11.0, fg.gamma_multiply(0.10));
        }
        controls::settings_app_icon(
            &p,
            lay.settings_app.shrink(2.0),
            light,
            self.settings.icon_shape,
        );
        if self.settings_open {
            p.rect_filled(
                Rect::from_center_size(
                    match self.settings.dock_edge {
                        DockEdge::Bottom => {
                            pos2(lay.settings_app.center().x, lay.panel.bottom() - 4.5)
                        }
                        DockEdge::Top => pos2(lay.settings_app.center().x, lay.panel.top() + 4.5),
                        DockEdge::Left => pos2(lay.panel.left() + 4.5, lay.settings_app.center().y),
                        DockEdge::Right => {
                            pos2(lay.panel.right() - 4.5, lay.settings_app.center().y)
                        }
                    },
                    if vertical {
                        vec2(3., 13.)
                    } else {
                        vec2(13., 3.)
                    },
                ),
                2.,
                logo,
            );
        }
        if settings.clicked() || settings.secondary_clicked() {
            actions.push(Action::SettingsApp);
        }
        if settings.hovered() && !self.quick_open && self.settings.show_tooltips {
            tooltip = Some((lay.settings_app, "CleanDock Settings".into()));
        }
        if let Some((r, text)) = tooltip {
            self.tooltip_rect =
                Some(self.paint_tooltip(&p, r, &text, fg, fill, border, lay.screen));
        }
        if self.items.len() > self.capacity() {
            let text = format!(
                "Showing apps {}–{} of {}. Scroll over dock for more.",
                self.visible_range().start + 1,
                self.visible_range().end,
                self.items.len()
            );
            bg.on_hover_text(text);
        }
        if lay.widgets.is_positive() {
            let r = lay.widgets;
            let response = ui.interact(r, Id::new("windows-widgets"), Sense::click());
            response
                .widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Windows Widgets"));
            if response.hovered() {
                p.rect_filled(r, 8.0, fg.gamma_multiply(0.14));
            }
            let c = r.center();
            for (x, y, w, h) in [(-10., -9., 9., 18.), (1., -9., 9., 8.), (1., 1., 9., 8.)] {
                p.rect_stroke(
                    Rect::from_min_size(c + vec2(x, y), vec2(w, h)),
                    2.0,
                    Stroke::new(1.5_f32, fg),
                );
            }
            if response.clicked() {
                actions.push(Action::Widgets);
            }
            response.on_hover_text("Windows Widgets");
        }
        if lay.media.is_positive() {
            if let Some(media) = self.media.as_ref() {
                if let Some(action) = controls::media_strip(
                    ui,
                    lay.media,
                    self.light,
                    media,
                    self.media_artwork.as_ref(),
                ) {
                    actions.push(Action::Media(platform::media::Command {
                        source_id: media.source_id.clone(),
                        action,
                    }));
                }
                // Native compact hit regions clip egui's ordinary popups.
                // Paint track details using the dock's own bounded tooltip.
                if !self.quick_open
                    && self.settings.show_tooltips
                    && pointer.is_some_and(|pt| lay.media.contains(pt))
                {
                    let detail =
                        format!("{}\n{}\n{}", media.title, media.artist, media.source_name);
                    self.tooltip_rect = Some(
                        self.paint_tooltip(&p, lay.media, &detail, fg, fill, border, lay.screen),
                    );
                }
            }
        }
        // Divider follows the dock orientation.
        let line = if vertical {
            [
                pos2(lay.panel.left() + 12., lay.status.top() - 5.),
                pos2(lay.panel.right() - 12., lay.status.top() - 5.),
            ]
        } else {
            [
                pos2(lay.divider_x, lay.panel.top() + 14.),
                pos2(lay.divider_x, lay.panel.bottom() - 14.),
            ]
        };
        p.line_segment(line, Stroke::new(1.0_f32, border));
        let mut status = lay.status;
        if self.settings.dedicated_tray {
            let tray = if vertical {
                let r = Rect::from_min_size(status.min, vec2(status.width(), 28.0));
                status.min.y += 30.0;
                r
            } else {
                let r = Rect::from_min_size(status.min, vec2(28.0, status.height()));
                status.min.x += 30.0;
                r
            };
            let hit = ui.interact(tray, Id::new("system-tray-button"), Sense::click());
            hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "System tray"));
            if hit.hovered() || (self.quick_open && self.page == Page::Tray) {
                p.rect_filled(tray, 8.0, fg.gamma_multiply(0.12));
            }
            p.line_segment(
                [
                    tray.center() + vec2(-5.0, 2.0),
                    tray.center() + vec2(0.0, -3.0),
                ],
                Stroke::new(1.6_f32, fg),
            );
            p.line_segment(
                [
                    tray.center() + vec2(0.0, -3.0),
                    tray.center() + vec2(5.0, 2.0),
                ],
                Stroke::new(1.6_f32, fg),
            );
            if hit.on_hover_text("Open system tray").clicked() {
                if self.quick_open && self.page == Page::Tray {
                    actions.push(Action::Control(Control::DismissPanel));
                } else {
                    actions.push(Action::Control(Control::View(Page::Tray)));
                }
            }
        }
        let notification_count: usize = if self.settings.muted_apps.is_empty() {
            self.notification_tracker.total().0
        } else {
            badges.values().map(|b| b.count).sum()
        };
        let notification_attention = badges.values().any(|b| b.attention);
        let update_alert = self.settings.update_notifications
            && !self.safe_mode
            && matches!(self.update, UpdateStatus::Available(_));
        let conflict_alert = controls::has_conflict_warning();
        let notification_rect = if !self.quiet_now()
            && (update_alert
                || conflict_alert
                || (self.settings.show_notification_badges
                    && (notification_count > 0 || notification_attention)))
        {
            let label = if update_alert {
                "↑".into()
            } else if conflict_alert {
                "!".into()
            } else if notification_count > 99 {
                "99+".into()
            } else if notification_count > 0 {
                notification_count.to_string()
            } else {
                "!".into()
            };
            let width = if label.len() > 2 { 23. } else { 17. };
            Some((
                Rect::from_min_size(pos2(status.right() - width, status.top()), vec2(width, 15.)),
                label,
            ))
        } else {
            None
        };
        let sr = ui.interact(status, Id::new("status"), Sense::click());
        // A quiet grouped status capsule separates system controls from apps.
        p.rect_filled(
            status,
            11.0,
            fg.gamma_multiply(if sr.hovered() || self.quick_open {
                0.13
            } else {
                0.045
            }),
        );
        if sr.hovered() || self.quick_open {
            p.rect_stroke(status, 11.0, Stroke::new(0.7_f32, border));
        }
        if sr.clicked() {
            if notification_rect
                .as_ref()
                .is_some_and(|(r, _)| pointer.is_some_and(|p| r.contains(p)))
            {
                if update_alert {
                    actions.push(Action::Control(Control::View(Page::Notifications)));
                } else {
                    actions.push(Action::Notifications);
                }
            } else {
                actions.push(Action::ToggleQuick);
            }
        }
        if sr.secondary_clicked() {
            actions.push(Action::Notifications);
        }
        if vertical {
            let c = status.center();
            let y = status.top() + 14.0;
            draw_wifi(
                &p,
                pos2(c.x, y + 4.0),
                self.net.signal,
                self.net.ssid.is_some(),
                self.radios.wifi,
                self.net.internet,
                fg,
            );
            let battery = self
                .power
                .percent
                .map(|n| format!("{n}%"))
                .unwrap_or_else(|| {
                    if self.power.battery_present == Some(false) {
                        "AC".into()
                    } else {
                        "—".into()
                    }
                });
            p.text(
                pos2(c.x, y + 22.),
                Align2::CENTER_CENTER,
                battery,
                FontId::proportional(11.),
                fg,
            );
            if self.settings.show_clock {
                let now = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
                p.text(
                    pos2(c.x, y + 40.),
                    Align2::CENTER_CENTER,
                    format_clock(now.wHour, now.wMinute, self.settings.clock_24h),
                    FontId::proportional(10.),
                    fg,
                );
                p.text(
                    pos2(c.x, y + 55.),
                    Align2::CENTER_CENTER,
                    format!("{:02}/{:02}", now.wMonth, now.wDay),
                    FontId::proportional(10.),
                    fg,
                );
            }
            sr.on_hover_text(if update_alert {
                "CleanDock update available · Click the blue arrow to install"
            } else {
                "Open Control Center · Right-click for notifications"
            });
        } else {
            let cy = status.center().y;
            draw_wifi(
                &p,
                pos2(status.left() + 15.0, cy + 6.0),
                self.net.signal,
                self.net.ssid.is_some(),
                self.radios.wifi,
                self.net.internet,
                fg,
            );
            draw_volume(
                &p,
                pos2(status.left() + 45.0, cy),
                self.audio.level,
                self.audio.muted,
                fg,
            );
            draw_battery(
                &p,
                pos2(status.left() + 77.0, cy - 5.0),
                self.power.percent,
                self.power.charging,
                self.power.ac_online,
                fg,
            );

            let battery_text = self
                .power
                .percent
                .map(|n| format!("{n}%"))
                .unwrap_or_else(|| {
                    if self.power.battery_present == Some(false) {
                        "AC".into()
                    } else {
                        "—".into()
                    }
                });
            p.text(
                pos2(status.left() + 77.0, cy + 10.0),
                Align2::CENTER_CENTER,
                battery_text,
                FontId::proportional(10.0),
                fg,
            );
            if update_alert {
                sr.on_hover_text("CleanDock update available · Click the blue arrow to install");
            } else if !self.quick_open {
                let (b, detail) = controls::battery_label(&self.power);
                sr.on_hover_text(format!(
                    "{} · {}\n{}\n{}\nClick to open Control center · Right-click for notifications",
                    b,
                    detail,
                    if self.net.ssid.is_some() {
                        "Wi-Fi connected"
                    } else if self.net.internet {
                        "Internet connected · Wi-Fi signal unavailable"
                    } else {
                        "No internet reported"
                    },
                    if self.audio.available {
                        self.audio.device.as_str()
                    } else {
                        "Audio unavailable"
                    }
                ));
            }
            if self.settings.show_clock {
                let now = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
                let clock = format_clock(now.wHour, now.wMinute, self.settings.clock_24h);
                p.text(
                    pos2(status.right() - 1.0, cy - 6.0),
                    Align2::RIGHT_CENTER,
                    clock,
                    FontId::proportional(13.0),
                    fg,
                );
                p.text(
                    pos2(status.right() - 1.0, cy + 9.0),
                    Align2::RIGHT_CENTER,
                    format!("{:02}/{:02}/{}", now.wMonth, now.wDay, now.wYear),
                    FontId::proportional(10.0),
                    fg.gamma_multiply(0.7),
                );
            }
        }
        if let Some((r, label)) = notification_rect {
            p.rect_filled(
                r,
                7.5,
                if update_alert {
                    Color32::from_rgb(32, 105, 210)
                } else if conflict_alert {
                    Color32::from_rgb(163, 91, 15)
                } else {
                    Color32::from_rgb(206, 32, 50)
                },
            );
            p.text(
                r.center(),
                Align2::CENTER_CENTER,
                label,
                FontId::proportional(10.),
                Color32::WHITE,
            );
        }
        if self.quick.v > 0.01 || self.quick_open {
            self.draw_quick(ui, lay, actions);
        }
    }

    fn indicator_color(&self, fallback: Color32) -> Color32 {
        if self.settings.custom_indicator_color {
            let [r, g, b] = self.settings.indicator_color;
            Color32::from_rgb(r, g, b)
        } else {
            fallback
        }
    }

    fn paint_icon(&self, p: &Painter, it: &AnimItem, rect: Rect, alpha: f32, fg: Color32) {
        if it.kind == ItemKind::TaskView {
            for (x, y) in [(-0.17, -0.15), (0.17, 0.15)] {
                let r = Rect::from_center_size(
                    rect.center() + vec2(x * rect.width(), y * rect.height()),
                    rect.size() * 0.58,
                );
                p.rect_filled(r, 4., Color32::from_rgb(85, 104, 139));
                p.rect_stroke(r, 4., Stroke::new(1.5_f32, fg));
            }
            return;
        }
        if it.kind == ItemKind::Recycle {
            let r = rect.shrink2(vec2(rect.width() * 0.23, rect.height() * 0.13));
            p.rect_filled(r, 5., Color32::from_rgb(142, 154, 169));
            p.rect_stroke(r, 5., Stroke::new(1.5_f32, fg));
            p.line_segment(
                [r.left_top() - vec2(3., 1.), r.right_top() + vec2(3., -1.)],
                Stroke::new(3.0_f32, fg),
            );
            if self.recycle_count.is_some_and(|n| n > 0) {
                p.text(
                    r.center(),
                    Align2::CENTER_CENTER,
                    "↻",
                    FontId::proportional(r.width() * 0.8),
                    Color32::WHITE,
                );
            }
            return;
        }
        let rect = if it.kind == ItemKind::Minimized {
            let frame = rect.shrink(2.);
            p.rect_filled(
                frame,
                4.,
                Color32::from_rgba_unmultiplied(92, 104, 122, (alpha * 220.) as u8),
            );
            p.rect_stroke(frame, 4., Stroke::new(1.0_f32, fg.gamma_multiply(alpha)));
            p.line_segment(
                [
                    frame.left_top() + vec2(2., 5.),
                    frame.right_top() + vec2(-2., 5.),
                ],
                Stroke::new(1.0_f32, fg.gamma_multiply(alpha * 0.65)),
            );
            Rect::from_center_size(frame.center() + vec2(0., 2.), frame.size() * 0.65)
        } else {
            rect
        };
        let rect = controls::icon_tile(p, rect, self.settings.icon_shape, self.light, alpha);
        match self
            .settings
            .custom_icon(&it.path)
            .and_then(|path| self.icons.get(&key_of(path)))
            .or_else(|| self.icons.get(&key_of(&it.path)))
        {
            Some(t) => {
                p.image(
                    t.id(),
                    rect,
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    Color32::WHITE.gamma_multiply(alpha),
                );
            }
            None => {
                p.rect_filled(
                    rect,
                    Rounding::same(rect.width() * 0.22),
                    fg.gamma_multiply(0.18 * alpha),
                );
                let _ = p.text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    it.name.chars().next().unwrap_or('?'),
                    FontId::proportional(rect.width() * 0.5),
                    fg.gamma_multiply(alpha),
                );
            }
        };
    }

    fn paint_tooltip(
        &self,
        p: &Painter,
        anchor: Rect,
        text: &str,
        fg: Color32,
        fill: Color32,
        border: Color32,
        screen: Rect,
    ) -> Rect {
        let text = text
            .lines()
            .map(|line| line.chars().take(60).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        let g = p.layout_no_wrap(text, FontId::proportional(13.0), fg);
        let size = g.size() + vec2(20.0, 10.0);
        let gap = 6.0;
        let center = match self.settings.dock_edge {
            DockEdge::Left => pos2(anchor.right() + gap + size.x / 2.0, anchor.center().y),
            DockEdge::Right => pos2(anchor.left() - gap - size.x / 2.0, anchor.center().y),
            DockEdge::Top => pos2(anchor.center().x, anchor.bottom() + gap + size.y / 2.0),
            DockEdge::Bottom => pos2(anchor.center().x, anchor.top() - gap - size.y / 2.0),
        };
        let half = size.min(screen.size()) / 2.0;
        let center = pos2(
            center
                .x
                .clamp(screen.left() + half.x, screen.right() - half.x),
            center
                .y
                .clamp(screen.top() + half.y, screen.bottom() - half.y),
        );
        let r = Rect::from_center_size(center, size).intersect(screen);
        let bg = if self.light {
            Color32::from_rgba_unmultiplied(250, 250, 252, 235)
        } else {
            Color32::from_rgba_unmultiplied(40, 40, 46, 235)
        };
        let _ = fill;
        p.rect_filled(r, Rounding::same(8.0), bg);
        p.rect_stroke(r, Rounding::same(8.0), Stroke::new(1.0_f32, border));
        p.galley(r.center() - g.size() / 2.0, g, fg);
        r
    }

    fn quick_rect(&self, lay: &DockLayout) -> Rect {
        let width = match self.page {
            Page::Launcher => controls::LAUNCHER_WIDTH,
            Page::Quick => controls::QUICK_WIDTH,
            _ => controls::WIDTH,
        };
        if self.settings.dock_edge.vertical() {
            let anchor = self
                .popup_dock
                .map(|r| r.translate(lay.screen.min.to_vec2()))
                .unwrap_or(lay.panel);
            return crate::geometry::side_popup(
                lay.screen,
                anchor,
                self.settings.dock_edge == DockEdge::Left,
                width,
                self.flyout_h(),
            );
        }
        crate::geometry::dock_popup(
            lay.screen,
            self.popup_dock
                .map(|r| r.translate(lay.screen.min.to_vec2()))
                .unwrap_or(lay.panel),
            // Align the smaller Control Center with the dock's status edge.
            // Detail pages keep their original width and frozen anchor.
            if self.page == Page::Quick {
                None
            } else {
                self.popup_x.map(|x| x + lay.screen.left())
            },
            width,
            self.flyout_h(),
        )
    }
    /// Upload artwork only when the worker publishes new pixels.
    fn receive_media(&mut self, ctx: &Context) {
        while let Ok(media) = self.media_rx.try_recv() {
            let old_icon = self.media.as_ref().and_then(|m| m.artwork.as_ref());
            let new_icon = media.as_ref().and_then(|m| m.artwork.as_ref());
            let changed = match (old_icon, new_icon) {
                (Some(old), Some(new)) => !Arc::ptr_eq(old, new),
                (None, None) => false,
                _ => true,
            };
            if changed {
                self.media_artwork = new_icon.map(|icon| {
                    ctx.load_texture(
                        "media-track-artwork",
                        ColorImage::from_rgba_premultiplied(icon.size, &icon.rgba),
                        TextureOptions::LINEAR,
                    )
                });
            }
            self.media = media;
        }
    }

    fn draw_quick(&mut self, ui: &mut Ui, lay: &DockLayout, actions: &mut Vec<Action>) {
        if self.page == Page::Preferences {
            controls::set_display_info(ui.ctx(), &self.monitors);
        }
        let rect = self.quick_rect(lay);
        if rect.height() < 100.0 || rect.width() < 200.0 {
            return;
        }
        let mut child = ui.new_child(
            UiBuilder::new()
                .max_rect(rect)
                .layout(Layout::top_down(Align::Min)),
        );
        child.set_clip_rect(ui.clip_rect().intersect(rect));
        // No positional slide animation; it shifts clickable targets.
        child.set_opacity(self.quick.v.clamp(0.0, 1.0).max(0.15));
        let mut commands = Vec::new();
        let notice = self.notice.as_ref().map(|(s, _)| s.as_str());
        let state = controls::State {
            power: &self.power,
            audio: &self.audio,
            net: &self.net,
            radios: &self.radios,
            native_switches: self.native_switches,
            brightness: self.brightness,
            health: self.battery_health,
            notice,
            light: self.light,
        };
        match self.page {
            Page::Preferences => controls::preferences(
                &mut child,
                rect,
                &self.settings,
                self.light,
                self.monitors.len(),
                self.startup,
                notice,
                &self.update,
                &mut commands,
            ),
            Page::Quick => {
                if let Some(action) = controls::quick_with_media(
                    &mut child,
                    rect,
                    state,
                    self.quick_acrylic.active(),
                    self.show_popup_media(),
                    self.media.as_ref(),
                    self.media_artwork.as_ref(),
                    &mut commands,
                ) {
                    if let Some(media) = self.media.as_ref() {
                        actions.push(Action::Media(platform::media::Command {
                            source_id: media.source_id.clone(),
                            action,
                        }));
                    }
                }
            }
            Page::Launcher => controls::launcher(
                &mut child,
                rect,
                self.light,
                &self.launcher_apps,
                &self.file_search,
                &self.recent_documents,
                &self.settings,
                &self.icons,
                &mut self.panel_input,
                self.launcher_loading,
                notice,
                &mut commands,
            ),
            Page::Tray => controls::tray_panel(
                &mut child,
                rect,
                self.light,
                &self.settings,
                &self.icons,
                &state,
                &mut commands,
            ),
            Page::FolderStack => controls::folder_stack(
                &mut child,
                rect,
                self.light,
                self.folder.as_deref(),
                self.destination_title.as_deref(),
                &self.folder_entries,
                self.folder_error.as_deref(),
                self.settings.folder_stack_list,
                self.settings.folder_stack_fan,
                if self.animation_enabled() && self.settings.animated_stacks {
                    (self.folder_animation_at.elapsed().as_secs_f32()
                        * 5.0
                        * self.settings.animation_profile.speed())
                    .clamp(0.0, 1.0)
                } else {
                    1.0
                },
                &mut commands,
            ),
            Page::Notifications => {
                let badges = &self.frame_badges;
                let rows: Vec<_> = self
                    .notification_model
                    .iter()
                    .filter_map(|it| {
                        badges
                            .get(&it.key)
                            .map(|b| (it.key.clone(), it.name.clone(), *b))
                    })
                    .collect();
                controls::notification_panel(
                    &mut child,
                    rect,
                    self.light,
                    &rows,
                    &self.icons,
                    &self.badge_history,
                    self.settings.do_not_disturb,
                    self.quick_acrylic.active(),
                    self.animation_enabled(),
                    (self.settings.update_notifications && !self.safe_mode).then_some(&self.update),
                    &mut commands,
                );
            }
            Page::Wifi => controls::wifi_panel(
                &mut child,
                rect,
                self.light,
                &self.radios,
                &self.wifi_list,
                &mut self.panel_input,
                &mut commands,
            ),
            Page::Bluetooth => controls::bluetooth_panel(
                &mut child,
                rect,
                self.light,
                &self.radios,
                &self.bluetooth_list,
                &mut self.panel_input,
                &mut commands,
            ),
            page => controls::extra_panel(
                &mut child,
                rect,
                self.light,
                page,
                state,
                &self.audio_outputs,
                &mut commands,
            ),
        }
        actions.extend(commands.into_iter().map(Action::Control));
    }

    fn notify(&mut self, message: String) {
        controls::record_diagnostic(&message);
        self.notice = Some((message, Instant::now()));
    }
    fn apply_theme(&mut self, ctx: &Context) {
        self.light = match self.settings.theme {
            Theme::System => self.system_light,
            Theme::Light => true,
            Theme::Dark => false,
        };
        ctx.set_visuals(if self.light {
            Visuals::light()
        } else {
            Visuals::dark()
        });
    }
    fn refresh_controls(&mut self) {
        let _ = self.audio_tx.send(AudioCmd::Refresh);
        let _ = self.radio_tx.send(RadioCmd::Refresh);
        let _ = self
            .brightness_tx
            .send(BrightnessCmd::Refresh(self.settings.monitor));
        self.brightness_at = Instant::now();
    }
    fn scan_wifi(&mut self) {
        if !self.wifi_list.busy && self.radios.wifi != Some(false) {
            self.wifi_list.busy = true;
            if self.wifi_tx.send(wifi::Cmd::Scan).is_err() {
                self.wifi_list.busy = false;
                self.wifi_list.message = Some("Wi-Fi worker is unavailable.".into());
            }
        }
    }
    fn scan_bluetooth(&mut self) {
        if !self.bluetooth_list.busy && self.radios.bluetooth != Some(false) {
            self.bluetooth_list.busy = true;
            if self.bluetooth_tx.send(bluetooth::Cmd::Scan).is_err() {
                self.bluetooth_list.busy = false;
                self.bluetooth_list.message = Some("Bluetooth worker is unavailable.".into());
            }
        }
    }
    fn refresh_launcher(&mut self) {
        if !self.launcher_loading {
            self.launcher_loading = true;
            if self.launcher_tx.send(()).is_err() {
                self.launcher_loading = false;
            }
        }
    }
    fn open_app_recent(&mut self, item_name: String, path: PathBuf, window: Option<AppWindow>) {
        if self.safe_mode || !self.settings.recent_jump_lists {
            return;
        }
        // AppsFolder targets already contain an explicit app identity. Never
        // guess an application ID from its display name or executable hash.
        let target = path.to_string_lossy();
        let id = target
            .get(..17)
            .filter(|prefix| prefix.eq_ignore_ascii_case("shell:AppsFolder\\"))
            .and_then(|_| target.get(17..))
            .map(str::to_owned);
        self.destination_request = self.destination_request.wrapping_add(1);
        self.folder = None;
        self.destination_title = Some(format!("Recent · {item_name}"));
        self.folder_entries.clear();
        self.folder_error = Some("Loading recent destinations…".into());
        self.folder_animation_at = Instant::now();
        if self
            .extras_tx
            .send(platform::dock_extras::Command::AppRecent(
                self.destination_request,
                id,
                window,
            ))
            .is_err()
        {
            self.folder_error = Some("Recent destination worker is unavailable.".into());
        }
        self.open_page(Page::FolderStack);
    }
    fn open_stack(&mut self, path: PathBuf) {
        self.destination_title = None;
        self.destination_request = self.destination_request.wrapping_add(1);
        self.folder_animation_at = Instant::now();
        self.folder = Some(path.clone());
        self.folder_entries.clear();
        self.folder_error = None;
        let _ = self
            .extras_tx
            .send(platform::dock_extras::Command::Folder(path));
        self.open_page(Page::FolderStack);
    }
    fn open_page(&mut self, page: Page) {
        if page != Page::FolderStack && self.destination_title.take().is_some() {
            self.destination_request = self.destination_request.wrapping_add(1);
            self.folder_entries.clear();
            self.folder_error = None;
        }
        self.secondary_panel = None;
        if page != Page::Quick {
            self.quick_acrylic.hide();
        }
        if page == Page::Launcher && self.settings.recent_documents {
            let _ = self.extras_tx.send(platform::dock_extras::Command::Recent);
        }
        self.previews.dismiss();
        if self.settings.edge_suppression_enabled() {
            platform::taskbar_visibility::nudge();
            appearance::keep_topmost(self.hwnd);
        }
        let starting = !self.quick_open || self.page == Page::Launcher || page == Page::Launcher;
        if starting && self.last_panel.is_positive() {
            self.popup_x = Some(if page == Page::Launcher {
                self.last_panel.left()
            } else {
                self.last_panel.right() - controls::WIDTH
            });
            // Freeze the maximum-size dock anchor while settings are open.
            // Bottom-mounted docks can grow upward without moving the flyout.
            let mut anchor = self.last_panel;
            match self.settings.dock_edge {
                DockEdge::Bottom => anchor.min.y = (anchor.bottom() - 116.).min(anchor.top()),
                DockEdge::Top => anchor.max.y = (anchor.top() + 116.).max(anchor.bottom()),
                DockEdge::Left => anchor.max.x = (anchor.left() + 116.).max(anchor.right()),
                DockEdge::Right => anchor.min.x = (anchor.right() - 116.).min(anchor.left()),
            }
            self.popup_dock = Some(anchor);
        }
        if self.page != page {
            self.panel_input.clear_sensitive();
        }
        self.quick_open = true;
        self.page = page;
        self.detail_refresh_at = Instant::now();
        appearance::set_interactive(
            self.hwnd,
            matches!(
                page,
                Page::Preferences | Page::Launcher | Page::Wifi | Page::Bluetooth
            ),
        );
        match page {
            Page::Launcher => {
                self.panel_input.search.clear();
                self.panel_input.search_kind =
                    controls::SearchKind::from_preference(self.settings.launcher_default_filter);
                self.file_search_id = self.file_search_id.wrapping_add(1);
                self.file_search = FileSearchResult::default();
                self.panel_input.autofocus = true;
                if self
                    .launcher_refreshed
                    .is_none_or(|t| t.elapsed() > Duration::from_secs(90))
                {
                    self.refresh_launcher();
                }
            }
            Page::Wifi => self.scan_wifi(),
            Page::Bluetooth => self.scan_bluetooth(),
            Page::Quick | Page::Sound | Page::Display => self.refresh_controls(),
            _ => {}
        }
    }
    fn open_panel(&mut self, settings: bool) {
        if settings {
            self.welcome_open = false;
            self.previews.dismiss();
            if self.quick_open {
                self.close_panel();
            }
            self.settings_open = true;
            self.settings_focus = true;
        } else {
            self.open_page(Page::Quick);
        }
    }

    fn draw_welcome(&mut self, ctx: &Context) {
        if !self.welcome_open || self.safe_mode {
            return;
        }
        let mut close = false;
        let mut open_settings = false;
        let mut show_next_time = self.settings.show_welcome;
        ctx.show_viewport_immediate(
            ViewportId::from_hash_of("cleandock-welcome"),
            ViewportBuilder::default()
                .with_title("Welcome to CleanDock")
                .with_inner_size([560.0, 425.0])
                .with_min_inner_size([480.0, 370.0])
                .with_resizable(true)
                .with_taskbar(true),
            |child, class| {
                if class == ViewportClass::Embedded
                    || child.input(|i| i.viewport().close_requested())
                {
                    close = true;
                    return;
                }
                let (done, settings) = controls::welcome_window(
                    child,
                    &self.settings,
                    self.light,
                    &mut show_next_time,
                );
                close |= done || settings;
                open_settings |= settings;
            },
        );
        if self.settings.show_welcome != show_next_time {
            self.settings.show_welcome = show_next_time;
            self.save_at = Some(Instant::now());
        }
        if close {
            self.welcome_open = false;
        }
        if open_settings {
            self.open_panel(true);
        }
    }

    fn draw_whats_new(&mut self, ctx: &Context) {
        if !self.whats_new_open || self.safe_mode {
            return;
        }
        let mut close = false;
        let mut notes = false;
        ctx.show_viewport_immediate(
            ViewportId::from_hash_of("cleandock-whats-new"),
            ViewportBuilder::default()
                .with_title("What's new in CleanDock")
                .with_inner_size([660.0, 580.0])
                .with_min_inner_size([440.0, 340.0])
                .with_resizable(true)
                .with_taskbar(true),
            |child, class| {
                if class == ViewportClass::Embedded {
                    close = true;
                    notes = true;
                    return;
                }
                if child.input(|i| i.viewport().close_requested()) {
                    close = true;
                    return;
                }
                let (done, open_notes) =
                    controls::whats_new_window(child, &self.settings, self.light);
                close |= done || open_notes;
                notes |= open_notes;
            },
        );
        if close {
            self.whats_new_open = false;
            if crate::startup_health::whats_new_pending() {
                if let Err(e) = crate::startup_health::acknowledge_whats_new() {
                    self.notify(format!(
                        "Failed · Could not save release acknowledgement: {e}"
                    ));
                }
            }
        }
        if notes {
            self.settings_tab = controls::SettingsTab::Updates;
            controls::open_release_notes(ctx);
            self.open_panel(true);
        }
    }

    fn draw_settings_window(&mut self, ctx: &Context) {
        if !self.settings_open {
            return;
        }
        let id = ViewportId::from_hash_of("cleandock-settings-window");
        controls::set_display_info(ctx, &self.monitors);
        let mut commands = Vec::new();
        let mut closed = false;
        let focus = std::mem::take(&mut self.settings_focus);
        ctx.show_viewport_immediate(
            id,
            ViewportBuilder::default()
                .with_title("CleanDock Settings")
                .with_inner_size([920.0, 650.0])
                .with_min_inner_size([480.0, 370.0])
                .with_decorations(false)
                .with_transparent(false)
                .with_resizable(true)
                .with_taskbar(true),
            |child, class| {
                if class == ViewportClass::Embedded {
                    closed = true;
                    return;
                }
                if child.input(|i| i.viewport().close_requested()) {
                    closed = true;
                    return;
                }
                if focus {
                    child.send_viewport_cmd(ViewportCommand::Minimized(false));
                    child.send_viewport_cmd(ViewportCommand::Focus);
                }
                controls::set_compatibility(
                    child,
                    controls::Compatibility {
                        brightness: self.brightness.is_some(),
                        acrylic: self.quick_acrylic.support_status(),
                        airplane: self.native_switches.airplane,
                        night_light: self.native_switches.night_light,
                        safe_mode: self.safe_mode,
                        monitors: self.monitors.len(),
                    },
                );
                controls::settings_window(
                    child,
                    &self.settings,
                    self.light,
                    self.monitors.len(),
                    self.startup,
                    self.notice.as_ref().map(|(s, _)| s.as_str()),
                    &self.update,
                    &mut self.settings_tab,
                    &mut commands,
                );
            },
        );
        if closed {
            self.settings_open = false;
        }
        // Dispatch through the dock context, so Quit and theme changes target the root.
        for command in commands {
            self.control(command, ctx);
        }
    }

    fn close_panel(&mut self) {
        if self.destination_title.take().is_some() {
            self.destination_request = self.destination_request.wrapping_add(1);
            self.folder_entries.clear();
            self.folder_error = None;
        }
        self.quick_acrylic.hide();
        self.quick_open = false;
        // Preserve the anchor throughout the closing animation.
        self.panel_input.clear_sensitive();
        appearance::set_interactive(self.hwnd, false);
        if let Some(previous) = self.launcher_previous_foreground.take() {
            appearance::restore_foreground(self.hwnd, previous);
        }
    }
    fn media_shortcut(&mut self, shortcut: crate::shortcuts::ShortcutAction) {
        use crate::shortcuts::ShortcutAction;
        use platform::media::{Action, Command};
        // A media command targets only the session shown in the dock, never
        // another application if that session disappears.
        let Some(media) = self.media.as_ref() else {
            return;
        };
        let action = match shortcut {
            ShortcutAction::PlayPause if media.can_play_pause => Action::Toggle,
            ShortcutAction::Next if media.can_next => Action::Next,
            ShortcutAction::Previous if media.can_previous => Action::Previous,
            _ => return,
        };
        let command = Command {
            source_id: media.source_id.clone(),
            action,
        };
        if self.media_tx.send(command).is_err() {
            self.notify("Media controls unavailable. Restart CleanDock and try again.".into());
        }
    }

    fn toggle_launcher(&mut self) {
        if self.quick_open && self.page == Page::Launcher {
            self.close_panel();
        } else {
            self.open_page(Page::Launcher);
        }
    }
    fn sync_replacement_controls(&mut self) {
        platform::win_key::set_enabled(
            self.settings.windows_key_enabled() && !self.replacement_pending,
        );
        if let Err(e) = platform::taskbar::set_edge_suppression(
            self.settings.edge_suppression_enabled() && !self.replacement_pending,
        ) {
            self.notify(format!("Failed · Taskbar visibility: {e}"));
        }
    }
    fn retry_replacement(&mut self, ctx: &Context) {
        if !self.replacement_pending || self.settings.mode != Mode::Replacement {
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(100));
        if self.replacement_attempt_at.elapsed() < Duration::from_millis(350)
            || platform::taskbar::shell_handle().is_none()
        {
            return;
        }
        self.replacement_attempt_at = Instant::now();
        // Recovery may have been deferred because the logon task began
        // before Explorer. A failed attempt never changes saved preferences.
        let result = if self.shell_recovery {
            platform::taskbar::resume_replacement()
        } else {
            platform::taskbar::recover().and_then(|_| platform::taskbar::hide())
        };
        match result {
            Ok(()) => {
                self.shell_recovery = false;
                self.replacement_pending = false;
                self.shell_handle = platform::taskbar::shell_handle();
                self.sync_replacement_controls();
                self.appbar_height = -1;
                self.appbar_monitor = None;
            }
            Err(e) => tracing::warn!("Waiting for taskbar replacement: {e}"),
        }
    }
    fn set_mode(&mut self, mode: Mode) -> bool {
        if self.safe_mode && mode == Mode::Replacement {
            self.notify("Failed · Replacement mode is disabled in safe mode.".into());
            return false;
        }
        if self.settings.mode == mode {
            return true;
        }
        if mode == Mode::Replacement && platform::taskbar::shell_handle().is_none() {
            self.settings.mode = mode;
            self.replacement_pending = true;
            self.replacement_attempt_at = Instant::now();
            self.sync_replacement_controls();
            return true;
        }
        let result = if mode == Mode::Replacement {
            platform::taskbar::hide()
        } else {
            platform::appbar::unregister();
            self.appbar_height = -1;
            platform::taskbar::restore()
        };
        match result {
            Ok(()) => {
                self.settings.mode = mode;
                self.shell_recovery = false;
                self.replacement_pending = false;
                self.sync_replacement_controls();
                self.appbar_height = -1;
                self.appbar_monitor = None;
                true
            }
            Err(e) => {
                self.notify(format!("Failed · Taskbar change: {e}"));
                if mode == Mode::Floating {
                    // Do not re-arm the guard while restoration is incomplete.
                    // Keep the ledger and retry only restoration in Floating.
                    self.settings.mode = Mode::Floating;
                    self.shell_recovery = false;
                    self.replacement_pending = false;
                    self.sync_replacement_controls();
                    return true;
                }
                false
            }
        }
    }
    fn request_radio(&mut self, bluetooth: bool, on: bool) {
        // RequestAccessAsync must start in a user-consent-capable UI context.
        appearance::set_interactive(self.hwnd, true);
        match platform::radios::request(bluetooth, on) {
            Ok(cmd) => {
                if self.radio_tx.send(cmd).is_err() {
                    self.notify("Radio worker unavailable. Open Windows settings.".into());
                }
            }
            Err(e) => self.notify(format!(
                "Radio access unavailable: {e}. Open Windows settings."
            )),
        }
        if !matches!(
            self.page,
            Page::Preferences | Page::Launcher | Page::Wifi | Page::Bluetooth
        ) {
            appearance::set_interactive(self.hwnd, false);
        }
    }
    fn control(&mut self, cmd: Control, ctx: &Context) {
        match cmd {
            Control::ShowWelcome => {
                if !self.safe_mode && !self.whats_new_open { self.settings_open = false; self.welcome_open = true; }
            }
            Control::ShowWhatsNew => {
                if !self.safe_mode {
                    self.welcome_open = false;
                    self.whats_new_open = true;
                }
            }
            Control::BackupPreferences => {
                if !self.safe_mode {
                    match self.settings.backup_before_update() { Ok(_) => self.notify("Success · Preferences backed up".into()), Err(e) => self.notify(format!("Failed · {e}")) }
                }
            }
            Control::RestoreBackup => {
                if !self.safe_mode {
                    match self.settings.restore_update_backup() { Ok(next) => { self.control(Control::Apply(next),ctx); self.notify("Success · Preferences restored".into()); }, Err(e) => self.notify(format!("Failed · {e}")) }
                }
            }
            Control::ExportProfile => {
                if self.safe_mode {
                    self.notify("Failed · Preferences are read-only in safe mode.".into());
                    return;
                }
                match self.settings.export_profile() {Ok(p)=>self.notify(format!("Success · Exported {}",p.display())),Err(e)=>self.notify(format!("Failed · {e}"))}
            }
            Control::ImportProfile => {
                match self.settings.import_profile() {Ok(next)=>self.control(Control::Apply(next),ctx),Err(e)=>self.notify(format!("Failed · {e}"))}
            }
            Control::OpenStack(path)=>self.open_stack(path),
            Control::ClearBadge(key)=>{
                let apps:Vec<_>=self.notification_model.iter().filter(|it|matches!(it.kind,ItemKind::App|ItemKind::Recent)).map(|it|platform::notifications::AppIdentity{
                    key:&it.key,name:&it.name,app_ids:it.windows.iter().filter_map(|w|w.app_id.as_deref()).collect(),running:!it.windows.is_empty(),
                }).collect();
                self.notification_tracker.acknowledge(&key,None,&apps);
            }
            Control::ClearAllBadges=>{self.notification_tracker.clear_all();self.badge_history.clear();}
            Control::ActivateBadge(key)=>{
                if let Some(it)=self.notification_model.iter().find(|it|it.key==key) {
                    if let Some(w)=it.windows.first(){shell::activate_window(w);}
                    else if let Err(e)=launcher::launch(&it.path,&it.args){self.notify(e.to_string());}
                }
                self.close_panel();
            }
            Control::Volume(v) => {
                if self.audio.available {
                    let _ = self.audio_tx.send(AudioCmd::SetLevel(v));
                    self.audio.level = v;
                }
            }
            Control::Mute => {
                let _ = self.audio_tx.send(AudioCmd::ToggleMute);
            }
            Control::Brightness(v) => {
                if self.brightness.is_some() {
                    let _ = self
                        .brightness_tx
                        .send(BrightnessCmd::Set(self.settings.monitor, v));
                    self.brightness = Some(v);
                }
            }
            Control::ToggleNative(which) => {
                if self.safe_mode {
                    self.notify("Failed · Native quick toggles are disabled in safe mode.".into());
                } else if self.native_switches.pending.is_none() {
                    if self.native_switch_tx.send(which).is_ok() {
                        self.native_switches.pending = Some(which);
                        self.quick_acrylic.hide();
                    } else {
                        self.notify("Windows control worker is unavailable.".into());
                    }
                }
            }
            Control::Wifi(v) => self.request_radio(false, v),
            Control::Bluetooth(v) => self.request_radio(true, v),
            Control::View(page) => self.open_page(page),
            Control::WifiScan => self.scan_wifi(),
            Control::WifiConnect {
                network,
                password,
                auto,
            } => {
                if !self.wifi_list.busy {
                    self.wifi_list.busy = true;
                    if self
                        .wifi_tx
                        .send(wifi::Cmd::Connect {
                            network,
                            password,
                            auto,
                        })
                        .is_err()
                    {
                        self.wifi_list.busy = false;
                        self.wifi_list.message = Some("Wi-Fi worker unavailable.".into());
                    }
                }
            }
            Control::WifiForget { interface, profile } => {
                if !self.wifi_list.busy {
                    self.wifi_list.busy = true;
                    if self
                        .wifi_tx
                        .send(wifi::Cmd::Forget { interface, profile })
                        .is_err()
                    {
                        self.wifi_list.busy = false
                    }
                }
            }
            Control::WifiDisconnect(id) => {
                if !self.wifi_list.busy {
                    self.wifi_list.busy = true;
                    if self.wifi_tx.send(wifi::Cmd::Disconnect(id)).is_err() {
                        self.wifi_list.busy = false;
                    }
                }
            }
            Control::BluetoothScan => self.scan_bluetooth(),
            Control::BluetoothPair(id) => {
                if !self.bluetooth_list.busy {
                    self.bluetooth_list.busy = true;
                    if self.bluetooth_tx.send(bluetooth::Cmd::Pair(id)).is_err() {
                        self.bluetooth_list.busy = false;
                    }
                }
            }
            Control::BluetoothUnpair(id) => {
                if !self.bluetooth_list.busy {
                    self.bluetooth_list.busy = true;
                    if self.bluetooth_tx.send(bluetooth::Cmd::Unpair(id)).is_err() {
                        self.bluetooth_list.busy = false;
                    }
                }
            }
            Control::LauncherRefresh => self.refresh_launcher(),
            Control::PowerMenu => self.show_power_menu(ctx),
            Control::PowerAction(action) => self.execute_power_action(ctx, action),
            Control::SearchFiles { query, refresh } => {
                let query = query.trim().to_owned();
                if !refresh
                    && self.file_search.query == query
                    && (!self.file_search.busy || !query.is_empty())
                {
                    return;
                }
                self.file_search_id = self.file_search_id.wrapping_add(1);
                self.file_search = FileSearchResult {
                    request: self.file_search_id,
                    query: query.clone(),
                    busy: !query.is_empty(),
                    ..Default::default()
                };
                if !query.is_empty()
                    && self
                        .file_search_tx
                        .send(platform::file_search::Request {
                            id: self.file_search_id,
                            query,
                            refresh,
                        })
                        .is_err()
                {
                    self.file_search.busy = false;
                    self.notify("File search worker unavailable.".into());
                }
            }
            Control::PinApp { name, target, args } => {
                self.pin(name, target, args);
            }
            Control::UnpinApp(target) => {
                self.settings
                    .pinned
                    .retain(|p| key_of(&p.path) != key_of(&target));
                self.save_preferences();
                self.rebuild();
            }
            Control::ShowInFolder(target) => {
                self.close_panel();
                shell::show_in_folder(&target);
            }
            Control::Launch { target, args } => match launcher::launch(&target, &args) {
                Ok(()) => self.close_panel(),
                Err(e) => self.notify(e.to_string()),
            },
            Control::RequestIcon(path) => self.request_icon(path),
            Control::Uri(uri) => {
                self.close_panel();
                shell::open_uri(uri);
            }
            Control::IdentifyDisplays => {
                self.refresh_monitor_selection();
                self.identify_until = Some(Instant::now() + Duration::from_secs(4));
                ctx.request_repaint();
            }
            Control::RefreshDisplays => {
                self.refresh_monitor_selection();
                ctx.request_repaint();
            }
            Control::RetryUpdate => self.retry_update(),
            Control::CheckUpdates => self.check_updates(),
            Control::InstallUpdate => self.install_update(),
            Control::CancelUpdate => {
                if matches!(self.update, UpdateStatus::Downloading { .. }) {
                    self.cancel_update.store(true, Ordering::Release);
                    self.update = UpdateStatus::Cancelling;
                }
            }
            Control::Settings => self.open_panel(true),
            Control::Quick => self.open_panel(false),
            Control::DismissPanel => self.close_panel(),
            Control::Quit => ctx.send_viewport_cmd(ViewportCommand::Close),
            Control::Startup(v) => {
                if self.startup_change.is_some() {
                    self.notify("Startup preference is being updated. Please wait.".into());
                    return;
                }
                let (tx, rx) = mpsc::channel();
                let repaint = ctx.clone();
                match std::thread::Builder::new().name("cleandock-startup-setting".into()).spawn(move || {
                    let result = platform::autostart::set(v).map_err(|e| e.to_string());
                    let _ = tx.send(result);
                    repaint.request_repaint();
                }) {
                    Ok(_) => {
                        self.startup_change = Some(rx);
                        self.notify("Updating startup preference…".into());
                    }
                    Err(e) => self.notify(format!("Failed · Startup worker: {e}")),
                }
            }
            Control::NotificationAccess => {
                match platform::notifications::request_permission() {
                    Ok(command) => {
                        if self.notification_tx.send(command).is_err() {
                            self.notify("Failed · Notification listener unavailable".into());
                        }
                    }
                    Err(_) => self.notify("Failed · This Windows installation or package cannot access toast counts. Attention badges still work.".into()),
                }
            }
            Control::Apply(mut updated) => {
                self.notice = None;
                updated.ensure_dock_fit();
                updated.normalize_dock_options();
                if self.safe_mode {
                    updated.apply_safe_mode();
                }
                if self.update.busy() { updated.beta_updates = self.settings.beta_updates; }
                let channel_changed = updated.beta_updates != self.settings.beta_updates;
                // A preference edit or imported profile cannot fabricate check history.
                updated.last_update_check = if channel_changed { String::new() } else { self.settings.last_update_check.clone() };
                if updated.intelligent_hide { updated.avoid_window_overlap = false; }
                if updated.mode != self.settings.mode && !self.set_mode(updated.mode) {
                    return;
                }
                let reservation_changed = updated.monitor != self.settings.monitor
                    || updated.avoid_window_overlap != self.settings.avoid_window_overlap
                    || updated.dock_edge != self.settings.dock_edge;
                if updated.monitor != self.settings.monitor {
                    Self::remember_profile(&mut self.settings);
                    updated.display_profiles=self.settings.display_profiles.clone();
                    updated.monitor_device = self.monitors.get(updated.monitor).map(|m| m.identity()).unwrap_or_default();
                    Self::restore_profile(&mut updated);
                }
                Self::remember_profile(&mut updated);
                if reservation_changed { self.release_work_area(); }
                let rebuild = updated.dock_display_count != self.settings.dock_display_count
                    || updated.per_display_windows != self.settings.per_display_windows
                    || updated.recent_app_limit != self.settings.recent_app_limit
                    || updated.current_desktop_only != self.settings.current_desktop_only
                    || updated.app_rules != self.settings.app_rules
                    || updated.monitor != self.settings.monitor
                    || updated.pinned != self.settings.pinned || updated.show_running != self.settings.show_running || updated.show_recent_apps != self.settings.show_recent_apps || updated.folder_stacks != self.settings.folder_stacks || updated.show_recycle_bin != self.settings.show_recycle_bin || updated.show_minimized_windows != self.settings.show_minimized_windows || updated.task_view_button != self.settings.task_view_button || updated.recent_apps != self.settings.recent_apps;
                let theme_changed = updated.theme != self.settings.theme;
                if updated.monitor != self.settings.monitor || updated.dock_edge != self.settings.dock_edge {
                    self.close_panel();
                    self.previews.dismiss();
                    self.popup_x = None;
                    self.popup_dock = None;
                }
                let integration_changed =
                    updated.hide_native_taskbar != self.settings.hide_native_taskbar;
                let monitor_changed = updated.monitor != self.settings.monitor;
                if updated.show_notification_badges != self.settings.show_notification_badges {
                    let _ = self.notification_tx.send(platform::notifications::Command::SetEnabled(updated.show_notification_badges));
                    if !updated.show_notification_badges { self.notification_tracker = Default::default(); self.badge_history.clear(); self.last_badges.clear(); self.frame_badges.clear(); }
                }
                if updated.show_recycle_bin != self.settings.show_recycle_bin {
                    let _=self.extras_tx.send(platform::dock_extras::Command::Recycle(updated.show_recycle_bin));
                }
                if !updated.show_recent_apps {updated.recent_apps.clear();}
                platform::notifications::set_emergency_enabled(updated.emergency_restore);
                let inspect=updated.folder_stacks && (!self.settings.folder_stacks || updated.pinned!=self.settings.pinned);
                updated.shortcuts.validate();
                if updated.shortcuts != self.settings.shortcuts {
                    platform::win_key::set_shortcuts(updated.shortcuts);
                }
                self.settings = updated;
                self.seed_extra_profiles();
                controls::set_diagnostic_logging(self.settings.diagnostic_logging);
                platform::set_resource_mode(self.settings.low_resource_mode, self.quick_open);
                if reservation_changed || !self.settings.intelligent_hide {
                    self.background_overlap = false;
                    self.last_overlap_scan = Instant::now().checked_sub(Duration::from_secs(1)).unwrap_or_else(Instant::now);
                }
                if channel_changed {
                    self.retry_release = None;
                    self.update = if REPO.is_empty() { UpdateStatus::Unconfigured } else { UpdateStatus::Idle };
                    self.update_at = Instant::now();
                }
                if inspect {self.inspect_pins();}
                if monitor_changed {
                    self.brightness = None;
                    let _ = self
                        .brightness_tx
                        .send(BrightnessCmd::Refresh(self.settings.monitor));
                }
                // Appearance sliders must not reconfigure taskbar or recovery
                // state. Mode changes are already handled by set_mode().
                if integration_changed {
                    self.sync_replacement_controls();
                }
                if theme_changed {
                    self.apply_theme(ctx);
                }
                if rebuild {
                    self.rebuild();
                }
                // Position/work-area changes must not wait for the disk-save debounce.
                self.sync_work_area();
                if !self.safe_mode {self.save_at = Some(Instant::now()); self.save_notice = true;}
                else {self.notify("Safe mode · Changes are temporary".into());}
                ctx.request_repaint();
            }
            Control::Restore => {
                self.settings.avoid_window_overlap=false; self.settings.intelligent_hide=false;
                self.release_work_area();
                platform::appbar::unregister();
                self.appbar_height = -1;
                self.appbar_monitor = None;
                match platform::taskbar::restore() {
                    Ok(()) => {
                        self.settings.mode = Mode::Floating;
                        self.shell_recovery = false;
                        self.replacement_pending = false;
                        self.sync_replacement_controls();
                        self.save_preferences();
                        self.notify("Original Windows taskbar state restored.".into());
                    }
                    Err(e) => self.notify(format!("Could not restore Windows taskbar: {e}")),
                }
            }
            Control::Refresh => {
                self.refresh_controls();
                self.notify("Refreshing Windows system status".into());
            }
            Control::Shortcut(keys) => {
                self.close_panel();
                if !shell::shortcut(keys) {
                    self.notify("Windows shortcut could not be sent.".into());
                }
            }
        }
    }

    fn begin_minimize_motion(&mut self, window: &AppWindow, target: Rect, scale: f32) {
        if !self.settings.minimize_feedback
            || !self.animation_enabled()
            || !self.settings.animation_profile.expressive()
            || !target.is_positive()
            || self.last_place.2 <= 0
            || window.minimized
            || !shell::window_matches(window)
        {
            return;
        }
        let destination = windows::Win32::Foundation::RECT {
            left: self.last_place.0 + (target.left() * scale).round() as i32,
            top: self.last_place.1 + (target.top() * scale).round() as i32,
            right: self.last_place.0 + (target.right() * scale).round() as i32,
            bottom: self.last_place.1 + (target.bottom() * scale).round() as i32,
        };
        if let Some((source, _)) =
            appearance::window_bounds(HWND(window.hwnd as *mut c_void), self.hwnd)
        {
            self.window_motion.begin(
                source,
                destination,
                self.light,
                0.34 / (self.settings.animation_speed * self.settings.animation_profile.speed())
                    .max(0.5),
            );
        }
    }

    // ----- actions -----
    fn handle(&mut self, a: Action, ctx: &Context, lay: &DockLayout) {
        if !matches!(&a, Action::Click(_)) {
            self.previews.dismiss();
        }
        match a {
            Action::DoubleClick(i) => {
                if let Some(it) = self.items.get(i) {
                    let windows = it.windows.clone();
                    let key = it.key.clone();
                    if let Some(w) = windows
                        .iter()
                        .find(|w| w.hwnd == self.snapshot.foreground)
                        .or_else(|| windows.first())
                    {
                        if let Some(target) = lay.items.get(i) {
                            self.begin_minimize_motion(w, target.rect, ctx.pixels_per_point());
                        }
                    }
                    for w in &windows {
                        shell::minimize_window(w);
                    }
                    if self.settings.minimize_feedback
                        && self.animation_enabled()
                        && self.settings.animation_profile.expressive()
                    {
                        self.minimizing.insert(key, Instant::now());
                    }
                }
            }
            Action::Click(i) => {
                self.close_panel();
                let Some(it) = self.items.get(i) else { return };
                match it.kind {
                    ItemKind::TaskView => {
                        let _ = shell::shortcut(&[0x5b, 0x09]);
                        return;
                    }
                    ItemKind::Recycle => {
                        shell::open_uri("shell:RecycleBinFolder");
                        return;
                    }
                    ItemKind::Folder => {
                        let path = it.path.clone();
                        self.open_stack(path);
                        return;
                    }
                    ItemKind::Minimized => {
                        if let Some(w) = it.windows.first() {
                            shell::activate_window(w);
                        }
                        return;
                    }
                    _ => {}
                }
                match it.windows.len() {
                    0 => {
                        self.previews.dismiss();
                        match launcher::launch(&it.path, &it.args) {
                            Ok(()) => {
                                self.launching.insert(it.key.clone(), Instant::now());
                            }
                            Err(e) => self.notify(e.to_string()),
                        }
                    }
                    1 => {
                        self.previews.dismiss();
                        let w = &it.windows[0];
                        if w.hwnd == self.snapshot.foreground && !w.minimized {
                            let window = w.clone();
                            let key = it.key.clone();
                            if let Some(target) = lay.items.get(i) {
                                self.begin_minimize_motion(
                                    &window,
                                    target.rect,
                                    ctx.pixels_per_point(),
                                );
                            }
                            shell::minimize_window(&window);
                            if self.settings.minimize_feedback
                                && self.animation_enabled()
                                && self.settings.animation_profile.expressive()
                            {
                                self.minimizing.insert(key, Instant::now());
                            }
                        } else {
                            shell::activate_window(w)
                        }
                    }
                    _ if self.settings.application_overview => {
                        if self.settings.live_previews
                            && !self.settings.low_resource_mode
                            && !self.gaming_active
                        {
                            self.previews.request(&it.key);
                        } else {
                            let choices: Vec<_> = it
                                .windows
                                .iter()
                                .map(|w| (w.title.clone(), w.clone()))
                                .collect();
                            if let Some(window) = menu::popup(self.hwnd, &choices) {
                                shell::activate_window(&window);
                            }
                        }
                    }
                    _ => shell::activate_window(&it.windows[0]),
                }
            }
            Action::MiddleClick(i) => {
                if let Some(it) = self
                    .items
                    .get(i)
                    .filter(|it| matches!(it.kind, ItemKind::App | ItemKind::Recent))
                {
                    match launcher::launch(&it.path, &it.args) {
                        Ok(()) => {
                            self.launching.insert(it.key.clone(), Instant::now());
                        }
                        Err(e) => self.notify(e.to_string()),
                    }
                }
            }
            Action::ContextItem(i) => self.item_menu(i, ctx.pixels_per_point()),
            Action::ContextDock => self.dock_menu(ctx),
            Action::ToggleQuick => {
                if self.quick_open && self.page == Page::Quick {
                    self.close_panel();
                } else {
                    self.open_panel(false);
                }
            }
            Action::Control(cmd) => self.control(cmd, ctx),
            Action::Media(command) => {
                let _ = self.media_tx.send(command);
            }
            Action::Widgets => {
                self.close_panel();
                if !shell::shortcut(&[0x5b, 0x57]) {
                    self.notify("Could not open Windows Widgets.".into());
                }
            }
            Action::Notifications => {
                if !self.settings.custom_notification_center {
                    let _ = shell::shortcut(&[0x5b, 0x4e]);
                    return;
                }
                if self.quick_open && self.page == Page::Notifications {
                    self.close_panel();
                } else {
                    self.open_page(Page::Notifications);
                }
            }
            Action::Start => self.toggle_launcher(),
            Action::SettingsApp => {
                self.open_panel(true);
            }
            Action::ResizeDock(start, end) => {
                if let Some((x, y)) = appearance::cursor_position() {
                    if start || self.resize_drag.is_none() {
                        self.close_panel();
                        self.resize_drag =
                            Some((x, y, self.settings.icon_size, self.settings.dock_size));
                    }
                    if let Some((start_x, start_y, initial, depth)) = self.resize_drag {
                        let scale = ctx.pixels_per_point().max(0.5);
                        let delta = match self.settings.dock_edge {
                            DockEdge::Bottom => (start_y - y) as f32,
                            DockEdge::Top => (y - start_y) as f32,
                            DockEdge::Left => (x - start_x) as f32,
                            DockEdge::Right => (start_x - x) as f32,
                        } / scale;
                        self.settings.icon_size =
                            crate::dock_features::resized_icon(initial, delta);
                        self.settings.dock_size =
                            (depth + self.settings.icon_size - initial).clamp(32.0, 99.0);
                        self.settings.ensure_dock_fit();
                    }
                }
                if end {
                    self.resize_drag = None;
                    self.sync_work_area();
                    self.save_preferences();
                }
                ctx.request_repaint();
            }
            Action::MoveDock(pt, start, end) => {
                let ppp = ctx.pixels_per_point();
                if start || self.dock_drag.is_none() {
                    let logical = self.drag_pointer(pt, ppp);
                    self.close_panel();
                    self.dock_drag = Some((logical - lay.panel.center()) * ppp);
                    self.hover = Spring::at(0.);
                    self.release_work_area();
                }
                self.move_dock_from_cursor(pt, lay, ppp, end);
                ctx.request_repaint();
            }
            Action::Drag(i, pt) => {
                let pt = self.drag_pointer(pt, ctx.pixels_per_point());
                let Some(key) = self
                    .dragging
                    .clone()
                    .or_else(|| self.items.get(i).map(|i| i.key.clone()))
                else {
                    return;
                };
                self.dragging = Some(key.clone());
                if self.settings.drag_to_remove
                    && crate::dock_features::removal_distance(
                        lay.panel,
                        self.settings.dock_edge,
                        pt,
                    ) >= self.base() * self.settings.drag_remove_distance
                {
                    return;
                }
                self.mag_x = if self.settings.dock_edge.vertical() {
                    pt.y - lay.screen.top()
                } else {
                    pt.x - lay.screen.left()
                };
                let Some(cur) = self
                    .settings
                    .pinned
                    .iter()
                    .position(|p| key_of(&p.path) == key)
                else {
                    return;
                };
                let target = self
                    .last_centers
                    .iter()
                    .filter(|(k, c)| {
                        *k != key
                            && *c
                                < if self.settings.dock_edge.vertical() {
                                    pt.y
                                } else {
                                    pt.x
                                }
                            && self.settings.pinned.iter().any(|p| key_of(&p.path) == *k)
                    })
                    .count();
                if target != cur {
                    let p = self.settings.pinned.remove(cur);
                    self.settings
                        .pinned
                        .insert(target.min(self.settings.pinned.len()), p);
                    self.rebuild();
                }
            }
            Action::DragEnd(i, pt) => {
                let pt = self.drag_pointer(pt, ctx.pixels_per_point());
                let key = self
                    .dragging
                    .take()
                    .or_else(|| self.items.get(i).map(|i| i.key.clone()));
                if let Some(key) = key {
                    let distance = crate::dock_features::removal_distance(
                        lay.panel,
                        self.settings.dock_edge,
                        pt,
                    );
                    if self.settings.drag_to_remove
                        && distance > self.settings.icon_size * self.settings.drag_remove_distance
                    {
                        self.settings.pinned.retain(|p| key_of(&p.path) != key);
                        self.rebuild();
                    }
                }
                self.save_preferences();
            }
        }
    }

    fn show_power_menu(&mut self, ctx: &Context) {
        use menu::Glyph;
        use platform::power::PowerAction;

        let entries: Vec<_> = PowerAction::ALL
            .into_iter()
            .map(|action| {
                let glyph = match action {
                    PowerAction::Lock => Glyph::Lock,
                    PowerAction::Sleep => Glyph::Sleep,
                    PowerAction::Shutdown => Glyph::Power,
                    PowerAction::Restart => Glyph::Restart,
                    PowerAction::SignOut => Glyph::SignOut,
                };
                (action.label().to_owned(), action, glyph)
            })
            .collect();
        platform::clickaway::set_active(false);
        let choice = menu::modern_popup(self.hwnd, &entries, self.light, ctx.pixels_per_point());
        let Some(action) = choice else {
            platform::clickaway::set_active(self.quick_open);
            return;
        };
        self.execute_power_action(ctx, action);
    }

    fn execute_power_action(&mut self, ctx: &Context, action: platform::power::PowerAction) {
        self.save_preferences();
        self.close_panel();
        // Power transitions may block (sleep can return only after resume).
        // Keep the dock responsive and surface denied actions to the user.
        let tx = self.bus_tx.clone();
        let repaint = ctx.clone();
        std::thread::spawn(move || {
            if let Err(err) = action.execute() {
                let message = format!("{} failed: {err}", action.label());
                let _ = tx.send(Event::Notice(message.clone()));
                repaint.request_repaint();
                // The launcher is now closed. Report an explicit failure even
                // if the user doesn't immediately reopen a dock panel.
                use windows::{
                    core::{w, PCWSTR},
                    Win32::UI::WindowsAndMessaging::{
                        MessageBoxW, MB_ICONWARNING, MB_OK, MB_SETFOREGROUND,
                    },
                };
                let message = platform::wide(&message);
                unsafe {
                    let _ = MessageBoxW(
                        None,
                        PCWSTR(message.as_ptr()),
                        w!("CleanDock power options"),
                        MB_OK | MB_ICONWARNING | MB_SETFOREGROUND,
                    );
                }
            }
        });
    }

    fn item_menu(&mut self, i: usize, scale: f32) {
        use menu::Glyph;
        let Some(it) = self.items.get(i) else { return };
        if it.kind == ItemKind::Recycle {
            let entries = vec![
                ("Open Recycle Bin".to_owned(), ItemMenu::Launch),
                ("Empty Recycle Bin…".to_owned(), ItemMenu::EmptyRecycle),
            ];
            match menu::popup(self.hwnd, &entries) {
                Some(ItemMenu::Launch) => shell::open_uri("shell:RecycleBinFolder"),
                Some(ItemMenu::EmptyRecycle) => {
                    if !platform::dock_extras::empty_recycle(self.hwnd) {
                        self.notify("Recycle Bin was not emptied.".into());
                    }
                    let _ = self
                        .extras_tx
                        .send(platform::dock_extras::Command::Recycle(true));
                }
                _ => {}
            }
            return;
        }
        if it.kind == ItemKind::TaskView {
            let _ = shell::shortcut(&[0x5b, 0x09]);
            return;
        }
        if it.kind == ItemKind::Minimized {
            if let Some(w) = it.windows.first() {
                shell::activate_window(w);
            }
            return;
        }
        let (path, args, pinned, key, name) = (
            it.path.clone(),
            it.args.clone(),
            it.pinned,
            it.key.clone(),
            it.name.clone(),
        );
        let wins = it.windows.clone();
        let folder = it.kind == ItemKind::Folder;
        let mut e: Vec<(String, ItemMenu, Glyph)> = vec![];
        for w in wins.iter().take(8) {
            e.push((
                w.title.chars().take(52).collect(),
                ItemMenu::Activate(w.hwnd),
                Glyph::Window,
            ));
        }
        if !wins.is_empty() {
            e.push(("-".into(), ItemMenu::None, Glyph::Separator));
        }
        e.push((
            if wins.is_empty() {
                "Open".into()
            } else {
                "New window".into()
            },
            ItemMenu::Launch,
            Glyph::Open,
        ));
        if !folder {
            e.push((
                "Run as administrator…".into(),
                ItemMenu::LaunchElevated,
                Glyph::Shield,
            ));
            e.push((
                if self.settings.muted_apps.contains(&key) {
                    "Unmute dock notifications".into()
                } else {
                    "Mute dock notifications".into()
                },
                ItemMenu::MuteNotifications,
                Glyph::Info,
            ));
        }
        if !folder && self.settings.recent_jump_lists && !self.safe_mode {
            e.push((
                "Recent documents…".into(),
                ItemMenu::RecentDestinations,
                Glyph::Folder,
            ));
        }
        e.push((
            if pinned {
                "Unpin from dock".into()
            } else {
                "Pin to dock".into()
            },
            ItemMenu::TogglePin,
            if pinned { Glyph::Unpin } else { Glyph::Pin },
        ));
        e.push(("-".into(), ItemMenu::None, Glyph::Separator));
        e.push((
            "Show in folder".into(),
            ItemMenu::ShowInFolder,
            Glyph::Folder,
        ));
        e.push(("Properties".into(), ItemMenu::Properties, Glyph::Info));
        if !wins.is_empty() {
            e.push(("-".into(), ItemMenu::None, Glyph::Separator));
            e.push((
                if wins.len() > 1 {
                    "Close all windows".into()
                } else {
                    "Close window".into()
                },
                ItemMenu::CloseAll,
                Glyph::Close,
            ));
        }
        self.previews.dismiss();
        platform::clickaway::set_active(false);
        let choice = menu::modern_popup(self.hwnd, &e, self.light, scale);
        platform::clickaway::set_active(self.quick_open);
        match choice {
            Some(ItemMenu::Activate(h)) => {
                if let Some(window) = wins.iter().find(|w| w.hwnd == h) {
                    shell::activate_window(window);
                }
            }
            Some(ItemMenu::RecentDestinations) => {
                self.open_app_recent(name, path, wins.first().cloned())
            }
            Some(ItemMenu::Launch) => {
                let _ = launcher::launch(&path, &args);
                self.launching.insert(key, Instant::now());
            }
            Some(ItemMenu::LaunchElevated) => {
                if let Err(e) = shell::launch_elevated(&path, &args) {
                    self.notify(e.to_string());
                    self.open_panel(true);
                }
            }
            Some(ItemMenu::TogglePin) => {
                if pinned {
                    self.settings.pinned.retain(|p| key_of(&p.path) != key);
                    self.save_preferences();
                    self.rebuild();
                } else {
                    self.pin(name, path, args);
                }
            }
            Some(ItemMenu::MuteNotifications) => {
                if self.settings.muted_apps.contains(&key) {
                    self.settings.muted_apps.retain(|k| k != &key);
                } else {
                    self.settings.muted_apps.push(key);
                }
                self.save_preferences();
            }
            Some(ItemMenu::ShowInFolder) => shell::show_in_folder(&path),
            Some(ItemMenu::Properties) => shell::properties(&path),
            Some(ItemMenu::CloseAll) => {
                for w in &wins {
                    shell::close_window(w)
                }
            }
            _ => {}
        }
    }

    fn drag_pointer(&self, fallback: Pos2, ppp: f32) -> Pos2 {
        if self.last_place.2 > 0 {
            if let Some((x, y)) = appearance::cursor_position() {
                return pos2(
                    (x - self.last_place.0) as f32 / ppp,
                    (y - self.last_place.1) as f32 / ppp,
                );
            }
        }
        fallback
    }

    fn update_previews(
        &mut self,
        ctx: &Context,
        lay: &DockLayout,
        area: Option<windows::Win32::Foundation::RECT>,
        ppp: f32,
    ) {
        use windows::Win32::Foundation::RECT;
        let Some(bounds) = area else {
            self.previews.dismiss();
            return;
        };
        let disabled = self.settings.low_resource_mode
            || self.gaming_active
            || !self.settings.live_previews
            || self.quick_open
            || self.secondary_panel.is_some()
            || self.dock_drag.is_some()
            || self.dragging.is_some()
            || ctx.input(|i| {
                (i.pointer.any_down() && !self.previews.is_open()) || i.key_pressed(Key::Escape)
            });
        if disabled {
            self.previews.dismiss();
            return;
        }
        // The dock's compact rendering surface is moved and resized by Win32.
        // Map egui's logical coordinates relative to the monitor, not the
        // movable viewport, into absolute physical screen coordinates.
        let to_screen = |r: Rect| RECT {
            left: bounds.left + ((r.left() - lay.screen.left()) * ppp).floor() as i32,
            top: bounds.top + ((r.top() - lay.screen.top()) * ppp).floor() as i32,
            right: bounds.left + ((r.right() - lay.screen.left()) * ppp).ceil() as i32,
            bottom: bounds.top + ((r.bottom() - lay.screen.top()) * ppp).ceil() as i32,
        };
        let targets: Vec<_> = self
            .items
            .iter()
            .zip(&lay.items)
            .filter(|(item, layout)| {
                item.alive
                    && (item.windows.len() > 1
                        || (item.windows.len() == 1 && self.settings.show_tooltips))
                    && layout.rect.is_positive()
            })
            .map(|(item, layout)| preview::Target {
                key: &item.key,
                windows: &item.windows,
                icon: to_screen(layout.rect),
                // Include the entire icon/dock height so a moved top-edge
                // dock and magnified icons cannot overlap the thumbnails.
                anchor: to_screen(if self.settings.dock_edge.vertical() {
                    Rect::from_min_max(
                        pos2(lay.panel.left().min(layout.rect.left()), layout.rect.top()),
                        pos2(
                            lay.panel.right().max(layout.rect.right()),
                            layout.rect.bottom(),
                        ),
                    )
                } else {
                    Rect::from_min_max(
                        pos2(layout.rect.left(), lay.panel.top().min(layout.rect.top())),
                        pos2(
                            layout.rect.right(),
                            lay.panel.bottom().max(layout.rect.bottom()),
                        ),
                    )
                }),
                edge: self.settings.dock_edge,
            })
            .collect();
        if self.previews.update(
            self.hwnd,
            &targets,
            bounds,
            ppp,
            self.light,
            self.settings.preview_delay_ms,
        ) {
            // Native DWM renders the thumbnails itself. Poll only to bridge
            // pointer travel to the separate popup, not to capture images.
            ctx.request_repaint_after(Duration::from_millis(40));
        }
    }

    fn update_native_surface(
        &mut self,
        ctx: &Context,
        lay: &DockLayout,
        area: Option<windows::Win32::Foundation::RECT>,
        ppp: f32,
        viewport: Rect,
    ) {
        let dragging = self.dragging.is_some() || self.dock_drag.is_some();
        let popup = (self.quick_open || self.quick.v > 0.01).then(|| self.quick_rect(lay));
        let full = dragging || !self.settings.compact_rendering;
        let mut origin = viewport.min;
        let mut w = (viewport.width() * ppp).round().max(1.) as i32;
        let mut h = (viewport.height() * ppp).round().max(1.) as i32;
        if let Some(a) = area {
            let vertical = self.settings.dock_edge.vertical();
            let (x, y) = self.edge_position();
            let axis_screen = if vertical {
                crate::geometry::transpose_rect(lay.screen)
            } else {
                lay.screen
            };
            let (x, y) = if vertical { (y, x) } else { (x, y) };
            let axis_popup = popup.map(|p| {
                if vertical {
                    crate::geometry::transpose_rect(p)
                } else {
                    p
                }
            });
            let mut target = crate::geometry::compact_canvas(
                axis_screen,
                self.envelope_width(),
                x,
                y,
                axis_popup,
                full,
            );
            if matches!(self.settings.dock_edge, DockEdge::Top | DockEdge::Left) {
                let envelope =
                    crate::geometry::dock_rect(axis_screen, vec2(self.envelope_width(), 99.), x, y);
                target = target
                    .union(envelope.expand2(vec2(12., 145.)))
                    .intersect(axis_screen);
            }
            if vertical {
                target = crate::geometry::transpose_rect(target);
            }
            // On the release frame the layout was drawn at the previous
            // position. Keep it visible until the next frame has caught up.
            target = target.union(lay.panel.expand(if self.settings.dock_shadow > 0 {
                6.0
            } else {
                2.0
            }));
            if let Some(tip) = self.tooltip_rect {
                target = target.union(tip.expand(2.));
            }
            target = target.intersect(lay.screen);
            let l = ((target.left() - lay.screen.left()) * ppp).floor() as i32;
            let t = ((target.top() - lay.screen.top()) * ppp).floor() as i32;
            let r = ((target.right() - lay.screen.left()) * ppp).ceil() as i32;
            let b = ((target.bottom() - lay.screen.top()) * ppp).ceil() as i32;
            let next = (a.left + l, a.top + t, (r - l).max(1), (b - t).max(1));
            if self.last_place != next {
                self.dock_acrylic.hide();
                self.quick_acrylic.hide();
            }
            if self.last_place != next
                && appearance::place(self.hwnd, next.0, next.1, next.2, next.3)
            {
                self.last_place = next;
                self.last_hit.clear();
                ctx.request_repaint();
            }
            if self.last_place.2 > 0 {
                origin = lay.screen.min
                    + vec2(
                        (self.last_place.0 - a.left) as f32 / ppp,
                        (self.last_place.1 - a.top) as f32 / ppp,
                    );
                w = self.last_place.2;
                h = self.last_place.3;
            }
        }
        if self.visibility.hidden {
            self.quick_acrylic.hide();
            self.dock_acrylic.hide();
            self.window_motion.hide();
            if (!self.native_hidden || !self.last_hit.is_empty())
                && appearance::set_hit_regions(self.hwnd, &[])
            {
                self.native_hidden = true;
                self.last_hit.clear();
            }
            return;
        }
        if self.native_hidden {
            self.native_hidden = false;
            self.last_hit.clear();
        }
        use crate::geometry::HitRegion;
        let px = |r: Rect| HitRegion::rect(crate::geometry::pixel_rect(r, origin, ppp, w, h));
        let mut hit = Vec::with_capacity(8);
        if dragging {
            hit.push(HitRegion::rect((0, 0, w, h)));
        } else {
            let panel = lay.panel.expand(1.);
            let radius =
                crate::geometry::dock_corner_radius(lay.panel, self.settings.effective_roundness());
            let shadow = if self.settings.dock_shadow > 0 {
                4.0
            } else {
                0.0
            };
            hit.push(crate::geometry::dock_hit_region(
                lay.panel.expand(shadow),
                radius + shadow,
                origin,
                ppp,
                w,
                h,
            ));
            // Icons that fit inside the glass don't need any extra GDI rectangles.
            // Only the visible overhang of magnified/bouncing icons is added.
            for item in &lay.items {
                let r = item.rect.expand(1.);
                if item.rect.is_positive() && !panel.contains_rect(r) {
                    hit.push(px(r));
                }
            }
            if let Some(tooltip) = self.tooltip_rect {
                if tooltip.is_positive() {
                    hit.push(px(tooltip));
                }
            }
            if let Some(q) = popup {
                if q.is_positive() {
                    if matches!(self.page, Page::Quick | Page::Notifications) {
                        hit.push(crate::geometry::dock_hit_region(
                            q,
                            if self.page == Page::Quick {
                                controls::QUICK_RADIUS
                            } else {
                                controls::PANEL_RADIUS
                            },
                            origin,
                            ppp,
                            w,
                            h,
                        ));
                    } else {
                        hit.push(px(q));
                    }
                }
            }
        }
        hit.retain(HitRegion::is_positive);
        let region_ready = if hit == self.last_hit {
            true
        } else if appearance::set_hit_regions(self.hwnd, &hit) {
            self.last_hit = hit;
            true
        } else {
            false
        };
        if self.quick_open {
            self.dock_acrylic.hide();
        }
        let was_active = self.quick_acrylic.active();
        if region_ready
            && self.quick_open
            && matches!(self.page, Page::Quick | Page::Notifications)
            && !dragging
            && !self.safe_mode
            && !self.settings.low_resource_mode
            && self.settings.control_center_blur
            && self.native_switches.pending.is_none()
            && self.last_place.2 > 0
        {
            if let Some(q) = popup.filter(|q| q.is_positive()) {
                // Convert the exact popup rectangle from logical viewport coordinates
                // into the currently installed native surface. No full-screen blur.
                let (l, t, r, b) = crate::geometry::pixel_rect(q, origin, ppp, w, h);
                let radius = if self.page == Page::Quick {
                    controls::QUICK_RADIUS
                } else {
                    controls::PANEL_RADIUS
                };
                let diameter = (2. * radius * ppp).round() as i32;
                if area.is_some()
                    && r > l
                    && b > t
                    && ((r - l) as f32 - q.width() * ppp).abs() < 3.
                    && ((b - t) as f32 - q.height() * ppp).abs() < 3.
                {
                    self.quick_acrylic.show(
                        self.hwnd,
                        self.last_place.0 + l,
                        self.last_place.1 + t,
                        r - l,
                        b - t,
                        diameter,
                        self.light,
                    );
                } else {
                    self.quick_acrylic.hide();
                }
            } else {
                self.quick_acrylic.hide();
            }
        } else {
            self.quick_acrylic.hide();
        }
        if was_active != self.quick_acrylic.active() {
            ctx.request_repaint();
        }
        let was_glass = self.dock_acrylic.active();
        // One acrylic backdrop at a time: both require a position immediately
        // behind the same renderer. Never compete with the control centre.
        if self.settings.effective_glass()
            && self.settings.dock_glass_blur
            && region_ready
            && !self.quick_open
            && !self.settings.low_resource_mode
            && !self.gaming_active
            && !self.safe_mode
            && !dragging
            && self.resize_drag.is_none()
            && area.is_some()
        {
            let (l, t, r, b) = crate::geometry::pixel_rect(lay.panel, origin, ppp, w, h);
            let radius =
                crate::geometry::dock_corner_radius(lay.panel, self.settings.effective_roundness());
            if r > l && b > t && self.last_place.2 > 0 {
                self.dock_acrylic.show(
                    self.hwnd,
                    self.last_place.0 + l,
                    self.last_place.1 + t,
                    r - l,
                    b - t,
                    (radius * ppp * 2.0).round() as i32,
                    self.light,
                );
            } else {
                self.dock_acrylic.hide();
            }
        } else {
            self.dock_acrylic.hide();
        }
        if was_glass != self.dock_acrylic.active() {
            ctx.request_repaint();
        }
    }

    fn dock_menu(&mut self, ctx: &Context) {
        let mut e: Vec<(String, DockMenu)> = vec![];
        e.push(("CleanDock settings…".into(), DockMenu::Settings));
        e.push(("Windows taskbar settings…".into(), DockMenu::WindowsTaskbar));
        e.push(("Search Windows".into(), DockMenu::Shortcut(&[0x5b, 0x53])));
        e.push(("Task view".into(), DockMenu::Shortcut(&[0x5b, 0x09])));
        if self.settings.desktop_reveal_action {
            e.push(("Show desktop".into(), DockMenu::Shortcut(&[0x5b, 0x44])));
        }
        e.push(("Notifications".into(), DockMenu::Shortcut(&[0x5b, 0x4e])));
        e.push((
            "Native Quick Settings".into(),
            DockMenu::Shortcut(&[0x5b, 0x41]),
        ));
        e.push(("-".into(), DockMenu::None));
        e.push((
            if self.settings.mode == Mode::Floating {
                "Replace Windows taskbar (auto-hide it)".into()
            } else {
                "Back to floating dock (restore taskbar)".into()
            },
            DockMenu::ToggleMode,
        ));
        e.push((
            if platform::autostart::is_enabled() {
                "✓ Start with Windows".into()
            } else {
                "Start with Windows".into()
            },
            DockMenu::ToggleAutostart,
        ));
        if self.monitors.len() > 1 {
            for n in 0..self.monitors.len() {
                if n != self.settings.monitor {
                    e.push((
                        format!("Move dock to display {}", n + 1),
                        DockMenu::MoveTo(n),
                    ));
                }
            }
        }
        e.push(("-".into(), DockMenu::None));
        let update_label = match &self.update {
            UpdateStatus::Available(r) => format!("Update {} available…", r.version),
            _ => "Check for updates…".into(),
        };
        e.push((update_label, DockMenu::Update));
        e.push(("-".into(), DockMenu::None));
        e.push(("Quit CleanDock".into(), DockMenu::Quit));
        match menu::popup(self.hwnd, &e) {
            Some(DockMenu::Settings) => self.open_panel(true),
            Some(DockMenu::Shortcut(keys)) => {
                self.close_panel();
                let _ = shell::shortcut(keys);
            }
            Some(DockMenu::WindowsTaskbar) => {
                self.close_panel();
                shell::open_uri("ms-settings:taskbar");
            }
            Some(DockMenu::ToggleMode) => {
                let mode = if self.settings.mode == Mode::Floating {
                    Mode::Replacement
                } else {
                    Mode::Floating
                };
                if self.set_mode(mode) {
                    self.save_preferences();
                } else {
                    self.open_panel(true);
                }
            }
            Some(DockMenu::ToggleAutostart) => {
                self.control(Control::Startup(!platform::autostart::is_enabled()), ctx)
            }
            Some(DockMenu::MoveTo(n)) => {
                self.release_work_area();
                self.select_monitor(n);
                self.sync_work_area();
                self.save_preferences();
                ctx.request_repaint();
            }
            Some(DockMenu::Update) => self.open_updates(ctx),
            Some(DockMenu::Quit) => ctx.send_viewport_cmd(ViewportCommand::Close),
            _ => {}
        }
    }
}

impl eframe::App for DockApp {
    fn clear_color(&self, _: &Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.quick_acrylic.hide();
        self.dock_acrylic.hide();
        self.window_motion.hide();
        self.previews.dismiss();
        self.secondary_docks.clear();
        self.secondary_panel = None;
        self.identify_until = None;
        platform::win_key::set_enabled(false);
        self.save_preferences();
        platform::appbar::unregister();
        if let Err(error) = platform::taskbar::restore_with_retry(2) {
            tracing::warn!("Taskbar restore pending on exit; recovery journal retained: {error}");
        }
    }

    fn update(&mut self, ctx: &Context, _f: &mut eframe::Frame) {
        if crate::startup_health::panicked() {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        let now = Instant::now();
        let wall = SystemTime::now();
        // A long frame gap may be system resume, a clock change, or an OS stall.
        // Refresh read-only state without treating it as permission to re-hide Explorer.
        let native_resume = platform::notifications::take_resume();
        let resumed = native_resume
            || now.saturating_duration_since(self.last_frame) > Duration::from_secs(15)
            || wall
                .duration_since(self.last_wall_frame)
                .is_ok_and(|gap| gap > Duration::from_secs(15));
        self.last_wall_frame = wall;
        // Do not re-query native DWM bounds on every animation frame.
        // Reassess quickly on resume and when leaving fullscreen.
        let was_gaming = self.gaming_active;
        if !self.settings.gaming_optimization && !self.settings.quiet_fullscreen {
            self.fullscreen_active = false;
        } else if resumed || self.gaming_checked.elapsed() >= Duration::from_millis(250) {
            self.gaming_checked = now;
            self.fullscreen_active =
                appearance::foreground_bounds(self.hwnd).is_some_and(|(r, zoomed)| {
                    !zoomed
                        && self.monitors.iter().any(|m| {
                            (r.left - m.full.left).abs() <= 3
                                && (r.top - m.full.top).abs() <= 3
                                && (r.right - m.full.right).abs() <= 3
                                && (r.bottom - m.full.bottom).abs() <= 3
                        })
                });
        }
        self.gaming_active = self.settings.gaming_optimization && self.fullscreen_active;
        if was_gaming != self.gaming_active {
            self.previews.dismiss();
            if !self.gaming_active {
                platform::winwatch::refresh();
                self.request_missing_dock_icons();
                self.refresh_controls();
                ctx.request_repaint();
            }
        }
        if self.settings.gaming_optimization || self.settings.quiet_fullscreen {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        platform::set_resource_mode(
            self.settings.low_resource_mode || self.gaming_active,
            self.quick_open || self.secondary_panel.is_some(),
        );
        if resumed {
            self.previews.dismiss();
            self.secondary_docks.clear();
            self.secondary_panel = None;
            self.quick_acrylic.hide();
            self.hover = Spring::at(0.0);
            self.launching.clear();
            self.minimizing.clear();
            self.background_overlap = false;
            // Re-negotiate CleanDock's work area; do not overwrite the native
            // taskbar preference journal merely because Windows resumed.
            self.release_work_area();
            self.refresh_controls();
            platform::power::refresh();
            platform::winwatch::refresh();
            self.request_missing_dock_icons();
            self.native_widgets = platform::widgets::enabled();
            self.last_hit.clear();
            if native_resume {
                controls::record_diagnostic("Recovery: Windows resume broadcast");
            } else {
                controls::record_diagnostic("Recovery: long frame gap fallback");
            }
        }
        let dt = ((now - self.last_frame).as_secs_f32()
            * self.settings.animation_speed
            * self.settings.animation_profile.speed())
        .clamp(0.001, 0.05);
        self.last_frame = now;
        if let Some(result) = self
            .startup_change
            .as_ref()
            .and_then(|rx| match rx.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some(Err("Startup worker stopped unexpectedly".into()))
                }
                Err(mpsc::TryRecvError::Empty) => None,
            })
        {
            self.startup_change = None;
            self.startup = platform::autostart::is_enabled();
            match result {
                Ok(()) => self.notify("Success · Startup preference updated".into()),
                Err(e) => self.notify(format!("Failed · Startup registration: {e}")),
            }
        }
        if self.startup_change.is_some() && ctx.input(|i| i.viewport().close_requested()) {
            // Do not interrupt a live Task Scheduler transaction on normal exit.
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.notify(
                "Startup preference is being saved. Try closing again when it finishes.".into(),
            );
        }
        self.receive_media(ctx);
        self.drain(ctx);
        self.drain_notifications(ctx);
        if self.icon_retry_at.elapsed() >= Duration::from_secs(5) {
            self.icon_retry_at = now;
            self.request_missing_dock_icons();
            // Avoid evicting textures in the middle of launcher scrolling.
            if !self.quick_open {
                self.trim_icon_cache();
            }
        }
        // Bounded, session-local metadata history; never record message bodies.
        let badges = self.notification_badges();
        for (key, badge) in &badges {
            if self.settings.notification_history
                && self.last_badges.get(key).is_none_or(|(n, attention)| {
                    badge.count > *n || (badge.attention && !attention)
                })
            {
                if let Some(item) = self.notification_model.iter().find(|it| &it.key == key) {
                    self.badge_history.insert(
                        0,
                        (
                            key.clone(),
                            item.name.clone(),
                            if badge.count > 0 {
                                format!("{} new", badge.count)
                            } else {
                                "Attention requested".into()
                            },
                            now,
                        ),
                    );
                }
            }
        }
        if !self.settings.notification_history {
            self.badge_history.clear();
        }
        self.badge_history.truncate(50);
        self.last_badges = badges
            .iter()
            .map(|(k, b)| (k.clone(), (b.count, b.attention)))
            .collect();
        self.frame_badges = badges;
        while let Ok(update) = self.extras_rx.try_recv() {
            use platform::dock_extras::Update::*;
            match update {
                Folder(path, result) if self.folder.as_ref() == Some(&path) => match result {
                    Ok(entries) => {
                        self.folder_animation_at = Instant::now();
                        self.folder_entries = entries;
                        self.folder_error = None;
                    }
                    Err(e) => {
                        self.folder_error = Some(e);
                    }
                },
                Folders(paths) => {
                    self.stack_paths = paths.iter().map(|p| key_of(p)).collect();
                    self.rebuild();
                }
                AppRecent(request, result)
                    if request == self.destination_request && self.destination_title.is_some() =>
                {
                    self.folder_animation_at = Instant::now();
                    match result {
                        Ok(entries) => {
                            self.folder_entries = entries;
                            self.folder_error = if self.folder_entries.is_empty() {
                                Some("No supported recent documents are available.".into())
                            } else {
                                None
                            };
                        }
                        Err(error) => self.folder_error = Some(error),
                    }
                }
                Recent(entries) => self.recent_documents = entries,
                Recycle(count) => self.recycle_count = count,
                _ => {}
            }
        }
        while let Ok(reply) = self.native_switch_rx.try_recv() {
            self.native_switches.pending = None;
            if let Some((which, on)) = reply.other {
                self.native_switches.set(which, Some(on));
            }
            match reply.result {
                Ok(on) => {
                    self.native_switches.set(reply.which, Some(on));
                    self.notify(format!(
                        "Success · {} {}",
                        reply.which.label(),
                        if on { "on" } else { "off" }
                    ));
                }
                Err(message) => {
                    self.native_switches.set(reply.which, None);
                    self.notify(message);
                }
            }
            self.refresh_controls();
        }
        if platform::maintenance::requested() {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        self.handle_update_timer(ctx);
        let shell = platform::taskbar::shell_handle();
        let shell_broadcast = platform::notifications::take_shell_changed();
        if shell_broadcast || shell != self.shell_handle {
            self.release_work_area();
            self.shell_handle = shell;
            if shell.is_some() {
                self.launcher_refreshed = None;
                if self.quick_open && self.page == Page::Launcher {
                    self.refresh_launcher();
                }
                self.refresh_controls();
                platform::winwatch::refresh();
                self.request_missing_dock_icons();
                controls::record_diagnostic("Recovery: Explorer taskbar handle changed");
            }
            if self.settings.mode == Mode::Replacement {
                self.shell_recovery |= !self.replacement_pending;
                self.replacement_pending = true;
                self.replacement_attempt_at =
                    now.checked_sub(Duration::from_secs(1)).unwrap_or(now);
                self.sync_replacement_controls();
            }
        }
        if shell.is_none() {
            ctx.request_repaint_after(Duration::from_millis(75));
        }
        if platform::notifications::take_display_changed()
            || self.monitors_at.elapsed() > Duration::from_secs(2)
        {
            self.refresh_monitor_selection();
            self.native_widgets = platform::widgets::enabled();
            self.monitors_at = now;
            if self.settings.mode == Mode::Replacement
                && !self.replacement_pending
                && platform::taskbar::is_auto_hidden() == Some(false)
            {
                platform::appbar::unregister();
                self.appbar_height = -1;
                match platform::taskbar::relinquish() {
                    Ok(()) => {
                        self.settings.mode = Mode::Floating;
                        self.shell_recovery = false;
                        self.replacement_pending = false;
                        self.sync_replacement_controls();
                        self.save_preferences();
                        self.notify("Windows taskbar restored · floating mode".into());
                    }
                    Err(e) => self.notify(e.to_string()),
                }
            }
            if self.settings.mode == Mode::Floating
                && shell.is_some()
                && platform::taskbar::recovery_pending()
            {
                // Recover journals on the next available Explorer instance,
                // even when the user has already selected Floating.
                if let Err(e) = platform::taskbar::recover() {
                    tracing::warn!("Waiting for taskbar restoration: {e}");
                }
            }
            if self.settings.mode == Mode::Replacement
                && !self.replacement_pending
                && platform::taskbar::is_auto_hidden() == Some(true)
            {
                // Native auto-hide also needs a watchdog when explicit edge
                // suppression is OFF.
                let armed = platform::taskbar::ensure_watcher().and_then(|_| {
                    if self.settings.edge_suppression_enabled() {
                        platform::taskbar::set_edge_suppression(true)
                    } else {
                        Ok(())
                    }
                });
                if let Err(e) = armed {
                    self.set_mode(Mode::Floating);
                    self.save_preferences();
                    self.notify(format!("Failed · Taskbar watchdog: {e}. Switched to Floating; restoration will retry."));
                }
            }
            self.startup = platform::autostart::is_enabled();
        }
        self.retry_replacement(ctx);
        if self
            .notice
            .as_ref()
            .is_some_and(|(_, t)| t.elapsed() >= Duration::from_secs(5))
        {
            self.notice = None;
        }
        if self
            .save_at
            .is_some_and(|t| t.elapsed() > Duration::from_millis(400))
        {
            self.save_at = None;
            let announce = std::mem::take(&mut self.save_notice);
            if !self.safe_mode {
                match self.settings.save() {
                    Ok(()) => {
                        if announce
                            && !self
                                .notice
                                .as_ref()
                                .is_some_and(|(message, _)| message.starts_with("Failed"))
                        {
                            self.notify("Success · Settings saved".into());
                        }
                    }
                    Err(e) => self.notify(format!("Failed · Settings not saved: {e}")),
                }
            }
        }
        if self.quick_open
            && matches!(self.page, Page::Quick | Page::Display)
            && self.brightness_at.elapsed() > Duration::from_secs(12)
        {
            let _ = self
                .brightness_tx
                .send(BrightnessCmd::Refresh(self.settings.monitor));
            self.brightness_at = now;
        }
        if self.quick_open && self.detail_refresh_at.elapsed() > Duration::from_secs(12) {
            self.detail_refresh_at = now;
            if self.page == Page::Wifi
                && self.radios.wifi != Some(false)
                && !self.wifi_list.busy
                && self.wifi_list.message.is_none()
            {
                self.wifi_list.busy = true;
                if self.wifi_tx.send(wifi::Cmd::Refresh).is_err() {
                    self.wifi_list.busy = false;
                }
            }
            if self.page == Page::Bluetooth
                && self.radios.bluetooth != Some(false)
                && !self.bluetooth_list.busy
                && self.bluetooth_list.message.is_none()
            {
                self.bluetooth_list.busy = true;
                if self.bluetooth_tx.send(bluetooth::Cmd::Refresh).is_err() {
                    self.bluetooth_list.busy = false;
                }
            }
        }
        if self.quick_open && ctx.input(|i| i.key_pressed(Key::Escape)) {
            if self.page == Page::Launcher && self.panel_input.power_menu_open {
                self.panel_input.power_menu_open = false;
                self.panel_input.autofocus = true;
                ctx.request_repaint();
            } else {
                self.close_panel();
            }
        }
        let ppp = ctx.pixels_per_point();
        let viewport = ctx.screen_rect();
        let ptr = ctx.input(|i| i.pointer.hover_pos());
        if self
            .monitors
            .get(self.settings.monitor)
            .is_some_and(|m| platform::monitors::Mon::geometry_from_handle(m.handle).is_none())
        {
            self.release_work_area();
        }
        self.sync_work_area();
        let mon = self
            .monitors
            .get(self.settings.monitor)
            .copied()
            .and_then(|cached| platform::monitors::Mon::geometry_from_handle(cached.handle));
        let drawn_monitor = self.settings.monitor;
        let drawn_edge = self.settings.dock_edge;
        let area = mon.map(|m| {
            if let Some(strip) = platform::appbar::reserved_rect() {
                // Keep the other OS work-area edges, but include our own
                // strip in the drawing canvas (the shell excludes it for apps).
                let mut area = m.work;
                match self.settings.dock_edge {
                    DockEdge::Top => {
                        area.top = strip.top;
                        area.left = strip.left;
                        area.right = strip.right;
                    }
                    DockEdge::Bottom => {
                        area.bottom = strip.bottom;
                        area.left = strip.left;
                        area.right = strip.right;
                    }
                    DockEdge::Left => {
                        area.left = strip.left;
                        area.top = strip.top;
                        area.bottom = strip.bottom;
                    }
                    DockEdge::Right => {
                        area.right = strip.right;
                        area.top = strip.top;
                        area.bottom = strip.bottom;
                    }
                }
                if area.left < area.right && area.top < area.bottom {
                    area
                } else {
                    m.full
                }
            } else if self.dock_drag.is_some()
                || (self.settings.mode == Mode::Replacement && !self.replacement_pending)
            {
                m.full
            } else {
                m.work
            }
        });
        // All layout math uses monitor coordinates translated into the CURRENT
        // native window. The compact surface can move without moving logical anchors.
        let screen = if let Some(a) = area {
            let size = vec2(
                (a.right - a.left) as f32 / ppp,
                (a.bottom - a.top) as f32 / ppp,
            );
            self.max_width = ((if self.settings.dock_edge.vertical() {
                size.y
            } else {
                size.x
            }) - 24.)
                .max(220.);
            let offset = if self.last_place.2 > 0 {
                vec2(
                    (a.left - self.last_place.0) as f32 / ppp,
                    (a.top - self.last_place.1) as f32 / ppp,
                )
            } else {
                Vec2::ZERO
            };
            Rect::from_min_size(Pos2::ZERO + offset, size)
        } else {
            viewport
        };
        let hover_panel = self.layout(screen, 0.0, 0.0).panel;
        // True foreground bounds are in physical desktop pixels, unlike egui's
        // compact viewport coordinates. Re-evaluate after every monitor/edge move.
        let cursor = area.and_then(|a| {
            appearance::cursor_position().map(|(x, y)| {
                screen.min + vec2((x - a.left) as f32 / ppp, (y - a.top) as f32 / ppp)
            })
        });
        let foreground = if self.settings.intelligent_hide || self.settings.fullscreen_hide {
            appearance::foreground_bounds(self.hwnd)
        } else {
            None
        };
        let (overlap, fullscreen) = if let (Some(a), Some(m), Some((r, zoomed))) =
            (area, mon, foreground)
        {
            let bounds = Rect::from_min_max(
                screen.min + vec2((r.left - a.left) as f32 / ppp, (r.top - a.top) as f32 / ppp),
                screen.min
                    + vec2(
                        (r.right - a.left) as f32 / ppp,
                        (r.bottom - a.top) as f32 / ppp,
                    ),
            );
            let full = !zoomed
                && (r.left - m.full.left).abs() <= 3
                && (r.top - m.full.top).abs() <= 3
                && (r.right - m.full.right).abs() <= 3
                && (r.bottom - m.full.bottom).abs() <= 3;
            let foreground_overlap = bounds.intersect(hover_panel).is_positive();
            if self.settings.foreground_only_hide {
                self.background_overlap = false;
            }
            if self.settings.intelligent_hide
                && !self.settings.foreground_only_hide
                && !foreground_overlap
                && now.saturating_duration_since(self.last_overlap_scan)
                    >= Duration::from_millis(if self.settings.low_resource_mode {
                        500
                    } else {
                        250
                    })
            {
                self.last_overlap_scan = now;
                self.background_overlap = self
                    .snapshot
                    .windows
                    .iter()
                    .filter(|w| !w.minimized && w.current_desktop)
                    .take(20)
                    .any(|w| {
                        appearance::window_bounds(HWND(w.hwnd as *mut c_void), self.hwnd)
                            .is_some_and(|(r, _)| {
                                let rect = Rect::from_min_max(
                                    screen.min
                                        + vec2(
                                            (r.left - a.left) as f32 / ppp,
                                            (r.top - a.top) as f32 / ppp,
                                        ),
                                    screen.min
                                        + vec2(
                                            (r.right - a.left) as f32 / ppp,
                                            (r.bottom - a.top) as f32 / ppp,
                                        ),
                                );
                                rect.intersect(hover_panel).is_positive()
                            })
                    });
            }
            (
                self.settings.intelligent_hide && (foreground_overlap || self.background_overlap),
                self.settings.fullscreen_hide && full,
            )
        } else {
            self.background_overlap = false;
            (false, false)
        };
        let cursor_other_dock = self.settings.cursor_display_only
            && self.settings.dock_display_count > 1
            && appearance::cursor_position().is_some_and(|(x, y)| {
                secondary_docks::selected_monitors(
                    &self.monitors,
                    self.settings.monitor,
                    self.settings.dock_display_count,
                )
                .iter()
                .any(|m| {
                    x >= m.full.left && x < m.full.right && y >= m.full.top && y < m.full.bottom
                })
            });
        let was_hidden = self.visibility.hidden;
        let changed = self.visibility.update(
            crate::dock_features::VisibilityInput {
                overlap,
                fullscreen: fullscreen || cursor_other_dock,
                at_edge: cursor.is_some_and(|p| {
                    crate::dock_features::reveal_edge(
                        screen,
                        hover_panel,
                        self.settings.dock_edge,
                        p,
                        self.settings.reveal_sensitivity,
                    )
                }),
                inside: cursor.is_some_and(|p| hover_panel.expand(8.).contains(p)),
                hold_open: self.quick_open
                    || self.dock_drag.is_some()
                    || self.dragging.is_some()
                    || self.resize_drag.is_some()
                    || self.previews.is_open(),
                reveal_delay: Duration::from_millis(self.settings.reveal_delay_ms as u64),
                hide_delay: Duration::from_millis(self.settings.hide_delay_ms as u64),
            },
            now,
        );
        if changed || was_hidden != self.visibility.hidden {
            self.tooltip_rect = None;
            ctx.request_repaint();
        }
        if self.settings.intelligent_hide
            || self.settings.fullscreen_hide
            || self.settings.cursor_display_only
        {
            ctx.request_repaint_after(Duration::from_millis(
                if self.visibility.hidden
                    && cursor.is_some_and(|p| {
                        crate::dock_features::reveal_edge(
                            screen,
                            hover_panel,
                            self.settings.dock_edge,
                            p,
                            self.settings.reveal_sensitivity,
                        ) || hover_panel.expand(8.).contains(p)
                    })
                {
                    60
                } else if self.settings.low_resource_mode {
                    180
                } else {
                    140
                },
            ));
        }
        let zone = hover_panel.expand(self.head().max(30.0));
        let in_zone = !self.visibility.hidden
            && !self.quick_open
            && self.dock_drag.is_none()
            && (self.previews.is_open()
                || self.dragging.is_some()
                || ptr.map_or(false, |p| zone.contains(p)));
        if in_zone && !self.previews.is_open() && ctx.input(|i| i.raw_scroll_delta.y.abs() > 0.0) {
            let step = ctx.input(|i| i.raw_scroll_delta.y);
            if step < 0.0 {
                self.item_offset = self
                    .item_offset
                    .saturating_add(1)
                    .min(self.items.len().saturating_sub(self.capacity()));
            } else {
                self.item_offset = self.item_offset.saturating_sub(1);
            }
        }
        let mut pointer_moving = false;
        if let Some(p) = ptr {
            if in_zone && self.dragging.is_none() && !self.previews.is_open() {
                let target = if self.settings.dock_edge.vertical() {
                    p.y - screen.top()
                } else {
                    p.x - screen.left()
                };
                self.mag_x = if !self.animation_enabled()
                    || self.hover.v < 0.05
                    || (target - self.mag_x).abs() < 0.25
                {
                    target
                } else {
                    self.mag_x + (target - self.mag_x) * (1.0 - (-dt * 42.0).exp())
                };
                pointer_moving = (target - self.mag_x).abs() >= 0.25
                    && self.animation_enabled()
                    && self.settings.magnification > 1.;
            }
        }

        let mut moving = pointer_moving;
        if self.animation_enabled() {
            moving |= self
                .hover
                .step(if in_zone { 1.0 } else { 0.0 }, dt, 420.0, 1.0);
            moving |= self
                .quick
                .step(if self.quick_open { 1.0 } else { 0.0 }, dt, 360.0, 0.9);
            for it in &mut self.items {
                if !self.settings.smooth_dock_resize {
                    it.presence = Spring::at(if it.alive { 1.0 } else { 0.0 });
                    continue;
                }
                moving |= it.presence.step(
                    if it.alive { 1.0 } else { 0.0 },
                    dt,
                    230.0 * self.settings.animation_speed * self.settings.animation_profile.speed(),
                    if self.settings.animation_profile == crate::settings::AnimationProfile::Playful
                    {
                        0.62
                    } else {
                        0.95
                    },
                );
            }
        } else {
            self.hover = Spring::at(0.0);
            self.quick = Spring::at(if self.quick_open { 1.0 } else { 0.0 });
            for it in &mut self.items {
                it.presence = Spring::at(if it.alive { 1.0 } else { 0.0 });
            }
            moving = false;
        }
        self.items.retain(|i| i.alive || i.presence.v > 0.01);
        self.launching
            .retain(|_, t| t.elapsed() < Duration::from_secs(8));
        self.minimizing
            .retain(|_, t| t.elapsed() < Duration::from_millis(350));
        if self.animation_enabled() && self.settings.minimize_feedback {
            if self.window_motion.tick() {
                ctx.request_repaint_after(Duration::from_millis(16));
            }
        } else {
            self.window_motion.hide();
        }
        if self.animation_enabled()
            && self.settings.minimize_feedback
            && !self.minimizing.is_empty()
        {
            moving = true;
        }
        if self.animation_enabled()
            && self
                .launching
                .values()
                .any(|t| t.elapsed() < Duration::from_millis(1150))
        {
            moving = true;
        }

        let axis = if self.settings.dock_edge.vertical() {
            screen.top()
        } else {
            screen.left()
        };
        let lay = self.layout(screen, self.hover.v, self.mag_x + axis);
        self.last_panel = lay.panel.translate(-screen.min.to_vec2());
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        let drop_target = if !dropped.is_empty() && !self.visibility.hidden {
            cursor.or(ptr).and_then(|p| {
                self.items
                    .iter()
                    .zip(&lay.items)
                    .find(|(it, l)| it.alive && l.rect.is_positive() && l.rect.contains(p))
                    .map(|(it, _)| (it.path.clone(), it.args.clone(), it.kind))
            })
        } else {
            None
        };
        let drop_on_panel =
            !self.visibility.hidden && cursor.or(ptr).is_some_and(|p| lay.panel.contains(p));

        if self.settings.spring_loaded_folders && ctx.input(|i| !i.raw.hovered_files.is_empty()) {
            let target = cursor.and_then(|p| {
                self.items
                    .iter()
                    .zip(&lay.items)
                    .find(|(it, l)| it.kind == ItemKind::Folder && l.rect.contains(p))
                    .map(|(it, _)| (it.key.clone(), it.path.clone()))
            });
            if let Some((key, path)) = target {
                if self.spring_hover.as_ref().is_none_or(|(k, _, _)| k != &key) {
                    self.spring_hover = Some((key, now, false));
                }
                if let Some((_, at, opened)) = &mut self.spring_hover {
                    if !*opened && at.elapsed() > Duration::from_millis(650) {
                        *opened = true;
                        let _ = launcher::launch(&path, "");
                    }
                }
            } else {
                self.spring_hover = None;
            }
        } else {
            self.spring_hover = None;
        }
        // Quick Settings: dismiss on outside click (inside our window here; other windows via the mouse hook)
        platform::clickaway::set_active(self.quick_open);
        if self.quick_open && ctx.input(|i| i.pointer.any_pressed()) {
            if let Some(p) = ptr {
                if !self.quick_rect(&lay).contains(p)
                    && !lay.status.contains(p)
                    && !lay.start.contains(p)
                    && !lay.settings_app.contains(p)
                    && !lay.media.contains(p)
                {
                    self.close_panel();
                }
            }
        }
        if self.dragging.is_some() || ctx.input(|i| i.pointer.primary_down()) {
            self.last_centers = self
                .items
                .iter()
                .zip(&lay.items)
                .filter(|(_, l)| l.rect.is_positive())
                .map(|(it, l)| {
                    (
                        it.key.clone(),
                        if self.settings.dock_edge.vertical() {
                            l.rect.center().y
                        } else {
                            l.rect.center().x
                        },
                    )
                })
                .collect();
        }
        let mut actions: Vec<Action> = vec![];
        CentralPanel::default()
            .frame(Frame::none())
            .show(ctx, |ui| {
                if !self.visibility.hidden {
                    self.draw(ui, &lay, &mut actions);
                }
            });
        for a in actions {
            self.handle(a, ctx, &lay);
        }

        // Release the temporary full-screen hit region even when a drag loses capture.
        if !ctx.input(|i| i.pointer.primary_down()) {
            if self.dock_drag.is_some() {
                self.move_dock_from_cursor(ptr.unwrap_or(lay.panel.center()), &lay, ppp, true);
                ctx.request_repaint();
            }
            if self.dragging.take().is_some() {
                ctx.request_repaint();
            }
        }

        if drawn_monitor == self.settings.monitor && drawn_edge == self.settings.dock_edge {
            self.update_native_surface(ctx, &lay, area, ppp, viewport);
            if !self.visibility.hidden {
                self.update_previews(ctx, &lay, area, ppp);
            } else {
                self.previews.dismiss();
            }
        } else {
            // Never place a frame calculated on the old monitor back onto it.
            self.quick_acrylic.hide();
            self.last_hit.clear();
            ctx.request_repaint();
        }
        for file in dropped.into_iter().filter_map(|f| f.path) {
            if let Some((path, args, kind)) = &drop_target {
                self.open_dropped_file(path, args, *kind, file);
            } else if drop_on_panel {
                self.pin_dropped(file);
            }
        }
        self.draw_secondary_docks(ctx);
        self.draw_settings_window(ctx);
        self.draw_display_identification(ctx);
        self.draw_welcome(ctx);
        self.draw_whats_new(ctx);
        controls::record_first_frame();
        crate::startup_health::frame_completed();
        if let Some((_, created)) = self.notice.as_ref() {
            ctx.request_repaint_after(Duration::from_secs(5).saturating_sub(created.elapsed()));
        }
        if moving && !self.visibility.hidden {
            // Avoid scheduling 125+ frames per second on ordinary displays.
            // Low-resource mode already disables optional movement.
            ctx.request_repaint_after(Duration::from_millis(16));
        } else {
            ctx.request_repaint_after(Duration::from_millis(if self.save_at.is_some() {
                450
            } else {
                1000
            }));
        }
    }
}

// ---------- hand-drawn status glyphs (no icon fonts needed) ----------
fn arc(c: Pos2, r: f32, a0: f32, a1: f32) -> Vec<Pos2> {
    (0..=10)
        .map(|i| {
            let a = a0 + (a1 - a0) * i as f32 / 10.0;
            c + vec2(a.cos(), a.sin()) * r
        })
        .collect()
}

fn format_clock(hour: u16, minute: u16, use_24h: bool) -> String {
    if use_24h {
        format!("{hour:02}:{minute:02}")
    } else {
        let h = if hour % 12 == 0 { 12 } else { hour % 12 };
        let period = if hour < 12 { "AM" } else { "PM" };
        format!("{h}:{minute:02} {period}")
    }
}

fn draw_wifi(
    p: &Painter,
    c: Pos2,
    signal: u32,
    connected: bool,
    radio: Option<bool>,
    internet: bool,
    fg: Color32,
) {
    // A blocked SSID/location query does NOT prove Wi-Fi is off. Draw the
    // full symbol in all states and only dim signal segments when known.
    let lit = if connected {
        ((signal.clamp(1, 100) + 32) / 33).min(3)
    } else {
        0
    };
    let (a0, a1) = (-std::f32::consts::PI * 0.82, -std::f32::consts::PI * 0.18);
    for (i, r) in [5.0f32, 9.0, 13.0].iter().enumerate() {
        let opacity = if (i as u32) < lit {
            1.0
        } else if !connected && radio != Some(false) {
            0.82 // Unknown signal: keep the full glyph visibly neutral.
        } else {
            0.52
        };
        p.add(PathShape::line(
            arc(c, *r, a0, a1),
            Stroke::new(1.8_f32, fg.gamma_multiply(opacity)),
        ));
    }
    p.circle_filled(
        c,
        1.7,
        fg.gamma_multiply(if connected || internet { 1.0 } else { 0.70 }),
    );
    if radio == Some(false) && !connected {
        p.line_segment(
            [c + vec2(-9.0, -13.0), c + vec2(8.5, 3.0)],
            Stroke::new(1.7_f32, fg),
        );
    }
}

#[cfg(test)]
mod clock_tests {
    use super::format_clock;
    #[test]
    fn clock_handles_noon_midnight_and_leading_zero() {
        assert_eq!(format_clock(0, 5, false), "12:05 AM");
        assert_eq!(format_clock(12, 0, false), "12:00 PM");
        assert_eq!(format_clock(23, 45, false), "11:45 PM");
        assert_eq!(format_clock(0, 5, true), "00:05");
        assert_eq!(format_clock(23, 45, true), "23:45");
    }
}

fn draw_volume(p: &Painter, c: Pos2, level: f32, muted: bool, fg: Color32) {
    let s = Stroke::new(1.6_f32, fg);
    p.add(Shape::convex_polygon(
        vec![
            c + vec2(-9.0, -3.0),
            c + vec2(-5.0, -3.0),
            c + vec2(0.0, -8.0),
            c + vec2(0.0, 8.0),
            c + vec2(-5.0, 3.0),
            c + vec2(-9.0, 3.0),
        ],
        fg,
        Stroke::NONE,
    ));
    if muted {
        p.line_segment([c + vec2(3.0, -4.0), c + vec2(10.0, 4.0)], s);
        p.line_segment([c + vec2(10.0, -4.0), c + vec2(3.0, 4.0)], s);
    } else {
        let waves = if level > 0.66 {
            3
        } else if level > 0.33 {
            2
        } else if level > 0.0 {
            1
        } else {
            0
        };
        for i in 0..waves {
            p.add(PathShape::line(
                arc(c + vec2(1.0, 0.0), 4.0 + i as f32 * 3.4, -0.9, 0.9),
                s,
            ));
        }
    }
}

fn draw_battery(
    p: &Painter,
    c: Pos2,
    pct: Option<u8>,
    charging: bool,
    ac_online: bool,
    fg: Color32,
) {
    let body = Rect::from_center_size(c, vec2(22.0, 11.0));
    p.rect_stroke(body, Rounding::same(2.5), Stroke::new(1.3_f32, fg));
    p.rect_filled(
        Rect::from_center_size(pos2(body.right() + 2.0, c.y), vec2(2.2, 4.5)),
        Rounding::same(1.0),
        fg,
    );
    if let Some(v) = pct {
        let f = (v as f32 / 100.0).clamp(0.0, 1.0);
        let col = if v <= 20 && !ac_online {
            Color32::from_rgb(235, 80, 70)
        } else if charging || (v == 100 && ac_online) {
            Color32::from_rgb(70, 200, 110)
        } else {
            fg
        };
        p.rect_filled(
            Rect::from_min_size(
                body.min + vec2(2.0, 2.0),
                vec2((body.width() - 4.0) * f, body.height() - 4.0),
            ),
            Rounding::same(1.2),
            col,
        );
    }
    if charging {
        p.add(PathShape::line(
            vec![
                c + vec2(1.5, -4.5),
                c + vec2(-2.5, 0.5),
                c + vec2(0.5, 0.5),
                c + vec2(-1.5, 4.5),
            ],
            Stroke::new(
                1.5_f32,
                if fg.r() > 128 {
                    Color32::BLACK
                } else {
                    Color32::WHITE
                },
            ),
        ));
    }
}
