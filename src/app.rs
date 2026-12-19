//! The dock UI: model reconciliation, macOS-style magnification, springs, bounce, drag-reorder, Quick Settings.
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
    settings::{DockStyle, Mode, PinnedApp, Settings, Theme},
    types::*,
    update_state::{Status as UpdateStatus, REPO},
    updater,
};
use eframe::egui::{epaint::PathShape, *};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    collections::{HashMap, HashSet},
    ffi::c_void,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    time::{Duration, Instant},
};
use tokio::sync::broadcast::{self, error::TryRecvError};
use windows::Win32::Foundation::HWND;

const PAD: f32 = 10.0;
const START_W: f32 = 38.0;
const START_LOGO_BYTES: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/cleandock-startmenu.ico"));
const WIDGET_W: f32 = 38.0;
const BOTTOM: f32 = 6.0;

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
struct ItemData {
    key: String,
    name: String,
    path: PathBuf,
    args: String,
    pinned: bool,
    windows: Vec<AppWindow>,
}

struct AnimItem {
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
    icon_tx: mpsc::Sender<PathBuf>,
    audio_tx: mpsc::Sender<AudioCmd>,
    radio_tx: mpsc::Sender<RadioCmd>,
    native_switch_tx: mpsc::Sender<platform::native_quick::Switch>,
    native_switch_rx: mpsc::Receiver<platform::native_quick::Reply>,
    native_switches: platform::native_quick::Switches,
    brightness_tx: mpsc::Sender<BrightnessCmd>,
    snapshot: Arc<Snapshot>,
    order: Vec<String>,
    items: Vec<AnimItem>,
    icons: HashMap<String, TextureHandle>,
    start_logo: Option<TextureHandle>,
    requested: HashSet<String>,
    battery_health: Option<u8>,
    appbar_height: i32,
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
    save_at: Option<Instant>,
    shell_handle: Option<isize>,
    appbar_monitor: Option<(i32, i32, i32, i32)>,
    max_width: f32,
    item_offset: usize,
    launching: HashMap<String, Instant>,
    dragging: Option<String>,
    last_centers: Vec<(String, f32)>,
    last_frame: Instant,
    last_place: (i32, i32, i32, i32),
    last_hit: Vec<crate::geometry::HitRegion>,
    monitors: Vec<platform::monitors::Mon>,
    monitors_at: Instant,
    native_widgets: bool,
}

impl DockApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        rt: tokio::runtime::Handle,
        bus: Bus,
        rx: broadcast::Receiver<Event>,
        settings: Settings,
        icon_tx: mpsc::Sender<PathBuf>,
        audio_tx: mpsc::Sender<AudioCmd>,
        radio_tx: mpsc::Sender<RadioCmd>,
        brightness_tx: mpsc::Sender<BrightnessCmd>,
        wifi_tx: mpsc::Sender<wifi::Cmd>,
        bluetooth_tx: mpsc::Sender<bluetooth::Cmd>,
        launcher_tx: mpsc::Sender<()>,
        file_search_tx: mpsc::Sender<platform::file_search::Request>,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let hwnd = match cc.window_handle()?.as_raw() {
            RawWindowHandle::Win32(h) => HWND(h.hwnd.get() as *mut c_void),
            _ => return Err("not a Win32 window".into()),
        };
        let (media_tx, media_rx) = platform::media::spawn(cc.egui_ctx.clone());
        let (native_switch_tx, native_switch_rx) =
            platform::native_quick::spawn(cc.egui_ctx.clone());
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
        let mut this = Self {
            hwnd,
            rx,
            settings,
            icon_tx,
            audio_tx,
            radio_tx,
            native_switch_tx,
            native_switch_rx,
            native_switches: Default::default(),
            brightness_tx,
            snapshot: Arc::new(Snapshot::default()),
            order: vec![],
            items: vec![],
            icons: HashMap::new(),
            start_logo,
            requested: HashSet::new(),
            battery_health: None,
            appbar_height: -1,
            replacement_pending,
            replacement_attempt_at: Instant::now()
                .checked_sub(Duration::from_millis(350))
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
            settings_open: false,
            settings_focus: false,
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
            save_at: None,
            shell_handle: platform::taskbar::shell_handle(),
            appbar_monitor: None,
            max_width: 1200.0,
            item_offset: 0,
            launching: HashMap::new(),
            dragging: None,
            last_centers: vec![],
            last_frame: Instant::now(),
            last_place: (0, 0, 0, 0),
            last_hit: vec![],
            monitors: platform::monitors::list(),
            monitors_at: Instant::now(),
            native_widgets: platform::widgets::enabled(),
        };
        this.rebuild(); // pinned icons exist even before window enumeration publishes
        this.refresh_launcher(); // catalogue and icons are loaded off the first menu interaction
        this.sync_replacement_controls();
        if this.settings.auto_check_updates && !REPO.is_empty() {
            this.check_updates();
        }
        this.start_update_timer();
        Ok(this)
    }

    // ----- model -----
    fn desired(&mut self) -> Vec<ItemData> {
        let mut groups: HashMap<String, Vec<AppWindow>> = HashMap::new();
        for w in &self.snapshot.windows {
            groups.entry(key_of(&w.exe)).or_default().push(w.clone());
        }
        for w in &self.snapshot.windows {
            let k = key_of(&w.exe);
            if !self.order.contains(&k) {
                self.order.push(k);
            }
        }
        let pinned_keys: HashSet<String> = self
            .settings
            .pinned
            .iter()
            .map(|p| key_of(&p.path))
            .collect();
        self.order
            .retain(|k| groups.contains_key(k) && !pinned_keys.contains(k));
        let mut out = vec![];
        for p in &self.settings.pinned {
            let k = key_of(&p.path);
            out.push(ItemData {
                key: k.clone(),
                name: p.name.clone(),
                path: p.path.clone(),
                args: p.args.clone(),
                pinned: true,
                windows: groups.get(&k).cloned().unwrap_or_default(),
            });
        }
        for k in &self.order {
            if !self.settings.show_running {
                break;
            }
            let ws = &groups[k];
            out.push(ItemData {
                key: k.clone(),
                name: display_name(&ws[0].exe),
                path: ws[0].exe.clone(),
                args: String::new(),
                pinned: false,
                windows: ws.clone(),
            });
        }
        out
    }

    fn rebuild(&mut self) {
        let desired = self.desired();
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
        for it in &self.items {
            if it.alive
                && !self.icons.contains_key(&it.key)
                && self.requested.insert(it.key.clone())
            {
                let _ = self.icon_tx.send(it.path.clone());
            }
            if !it.windows.is_empty() {
                self.launching.remove(&it.key);
            }
        }
    }

    fn save_preferences(&self) {
        if let Err(e) = self.settings.save() {
            tracing::warn!("save settings: {e}");
        }
    }

    fn pin(&mut self, name: String, path: PathBuf, args: String) {
        let k = key_of(&path);
        if self.settings.pinned.iter().any(|p| key_of(&p.path) == k) {
            return;
        }
        self.settings.pinned.push(PinnedApp { name, path, args });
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
                        && self.quick_open
                        && self.page == Page::Launcher
                    {
                        self.file_search = result;
                    }
                }
                Ok(Event::Launcher(apps)) => {
                    self.launcher_apps = apps;
                    // A Shell icon request can fail during early logon.
                    // Refresh permits failed icons to be requested again.
                    self.requested.retain(|key| self.icons.contains_key(key));
                    self.launcher_loading = false;
                    self.launcher_refreshed = Some(Instant::now());
                }
                Ok(Event::AudioOutputs(list)) => self.audio_outputs = list,
                Ok(Event::Brightness(monitor, b)) => {
                    if monitor == self.settings.monitor {
                        self.brightness = b;
                    }
                }
                Ok(Event::Notice(s)) => self.notify(s),
                Ok(Event::Theme { light }) => {
                    self.system_light = light;
                    self.apply_theme(ctx);
                }
                Ok(Event::BatteryHealth(h)) => self.battery_health = h,
                Ok(Event::ClickAway) => self.close_panel(),
                Ok(Event::WindowsKeyTap) => {
                    if self.settings.windows_key_enabled() {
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
                Ok(Event::WindowsKeyError(message)) => {
                    if self.settings.windows_key_enabled() {
                        self.notify(message);
                    }
                }
                Ok(Event::UpdateStatus(status)) => {
                    if !matches!(self.update, UpdateStatus::Cancelling)
                        || !matches!(status, UpdateStatus::Downloading { .. })
                    {
                        self.update = status;
                    }
                }
                Ok(Event::Icon { key, size, rgba }) => {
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
        if let Some(snapshot) = latest_snapshot {
            let changed = self.snapshot.windows != snapshot.windows;
            self.snapshot = snapshot;
            if changed {
                self.rebuild();
            }
        }
    }

    // ----- geometry -----
    fn status_w(&self) -> f32 {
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
    fn magnification(&self) -> f32 {
        if self.settings.animations {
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
    }
    fn panel_w(&self) -> f32 {
        let base = self.slot_size();
        let slots: f32 = self
            .visible_range()
            .map(|n| (base + self.settings.icon_spacing) * self.items[n].presence.v.clamp(0.0, 1.0))
            .sum();
        let extra = self.items.len().min(3) as f32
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
    fn flyout_h(&self) -> f32 {
        match self.page {
            Page::Quick => controls::QUICK_HEIGHT,
            Page::Preferences => controls::SETTINGS_HEIGHT,
            Page::Launcher => controls::LAUNCHER_HEIGHT,
            _ => controls::DETAIL_HEIGHT,
        }
    }

    fn layout(&self, screen: Rect, hover: f32, mx: f32) -> DockLayout {
        let base = self.base();
        let m = self.magnification();
        let slot_size = self.slot_size();
        let panel_w = self.panel_w().min((screen.width() - 4.0).max(1.0));
        let panel_h = self.panel_h();
        let panel = crate::geometry::dock_rect(
            screen,
            vec2(panel_w, panel_h),
            self.settings.dock_x,
            self.settings.dock_y,
        );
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
        let sigma = base * 1.35;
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
                1.0 + strength * (-((mx - center).abs() / sigma).powi(2)).exp()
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
        DockLayout {
            screen,
            panel,
            items,
            status,
            divider_x: status.left() - 5.0,
            start,
            settings_app,
            widgets,
            media,
        }
    }

    fn bounce_offset(&self, it: &AnimItem) -> f32 {
        if !self.settings.animations || !self.settings.launch_bounce {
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
            * if self.settings.effective_glass() {
                1.75
            } else {
                2.55
            })
        .round() as u8;
        let (fill, border, fg) = if light {
            (
                Color32::from_rgba_unmultiplied(244, 244, 245, alpha),
                Color32::from_black_alpha(40),
                Color32::from_gray(30),
            )
        } else {
            (
                Color32::from_rgba_unmultiplied(27, 28, 31, alpha),
                Color32::from_white_alpha(46),
                Color32::from_gray(235),
            )
        };
        self.tooltip_rect = None;
        let radius =
            crate::geometry::dock_corner_radius(lay.panel, self.settings.effective_roundness());
        // Two inexpensive shadow layers (the native region clips the rest).
        for i in 0..2 {
            let e = i as f32 * 2.0;
            p.rect_filled(
                lay.panel.expand(e).translate(vec2(0.0, 5.0)),
                Rounding::same(radius + e),
                Color32::from_black_alpha(10),
            );
        }
        p.rect_filled(lay.panel, Rounding::same(radius), fill);
        p.rect_stroke(
            lay.panel,
            Rounding::same(radius),
            Stroke::new(1.0_f32, border),
        );

        let classic = self.settings.dock_style == DockStyle::Classic;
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
                Stroke::new(1.0, Color32::from_white_alpha(150)),
            ));
            p.line_segment(
                [
                    pos2(r.left() + 4.0, r.bottom() - 4.0),
                    pos2(r.right() - 4.0, r.bottom() - 4.0),
                ],
                Stroke::new(3.0, Color32::from_gray(75)),
            );
        }
        if self.settings.effective_glass() {
            let inner = lay.panel.shrink(1.5);
            if inner.is_positive() {
                p.rect_stroke(
                    inner,
                    Rounding::same((radius - 1.5).max(0.0)),
                    Stroke::new(1.0, Color32::from_white_alpha(if light { 175 } else { 90 })),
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
        let mut tooltip: Option<(Rect, String)> = None;
        for (i, (it, l)) in self.items.iter().zip(&lay.items).enumerate() {
            if l.rect.width() < 2.0 {
                continue;
            }
            let alpha = it.presence.v.clamp(0.0, 1.0);
            let dragging_me = self.dragging.as_deref() == Some(&it.key);
            let mut rect = l.rect;
            if dragging_me {
                if let Some(pt) = pointer {
                    rect = Rect::from_center_size(pt, rect.size());
                }
            }
            if classic && self.settings.classic_reflections && !dragging_me {
                if let Some(t) = self.icons.get(&it.key) {
                    let reflection = Rect::from_min_max(
                        pos2(rect.left(), rect.bottom()),
                        pos2(
                            rect.right(),
                            (rect.bottom() + rect.height() * 0.25).min(lay.panel.bottom() - 5.0),
                        ),
                    );
                    if reflection.is_positive() {
                        p.image(
                            t.id(),
                            reflection,
                            Rect::from_min_max(pos2(0.0, 1.0), pos2(1.0, 0.75)),
                            Color32::WHITE.gamma_multiply(alpha * 0.22),
                        );
                    }
                }
            }
            self.paint_icon(
                &p,
                it,
                rect,
                alpha * if dragging_me { 0.85 } else { 1.0 },
                fg,
            );
            if !it.windows.is_empty() && !dragging_me {
                let fg_win = it
                    .windows
                    .iter()
                    .any(|w| w.hwnd == self.snapshot.foreground);
                let c = pos2(l.rect.center().x, lay.panel.bottom() - 4.5);
                if classic {
                    let glow = Color32::from_rgb(110, 205, 255);
                    p.circle_filled(c, 4.0, glow.gamma_multiply(alpha * 0.25));
                    p.circle_filled(
                        c,
                        2.0,
                        glow.gamma_multiply(alpha * if fg_win { 1.0 } else { 0.65 }),
                    );
                } else if fg_win {
                    p.rect_filled(
                        Rect::from_center_size(c, vec2(13.0, 3.0)),
                        2.0,
                        Color32::from_rgb(122, 178, 241).gamma_multiply(alpha),
                    );
                } else {
                    p.circle_filled(c, 2.0, fg.gamma_multiply(0.55 * alpha));
                }
            }
            if !it.alive {
                continue;
            }
            let r = ui.interact(l.rect, Id::new(("item", &it.key)), Sense::click_and_drag());
            if r.hovered()
                && self.dragging.is_none()
                && self.settings.show_tooltips
                && !self.quick_open
            {
                // Running apps use a native live preview, not a textual count.
                if it.windows.is_empty() {
                    tooltip = Some((l.rect, it.name.clone()));
                }
            }
            if r.clicked() {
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
        let grip = Rect::from_center_size(
            pos2(lay.panel.center().x, lay.panel.top() + 4.),
            vec2(62., 8.),
        );
        let grab = ui.interact(grip, Id::new("move-dock-grip"), Sense::drag());
        p.rect_filled(
            Rect::from_center_size(grip.center(), vec2(28., 2.)),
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

        // Distinct launch button and running-app overflow controls.
        let start = ui.interact(lay.start, Id::new("start_launch"), Sense::click());
        if start.hovered() || (self.quick_open && self.page == Page::Launcher) {
            p.rect_filled(lay.start, 8.0, fg.gamma_multiply(0.12));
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
        controls::settings_app_icon(
            &p,
            lay.settings_app.shrink(2.0),
            light,
            self.settings.icon_shape,
        );
        if self.settings_open {
            p.rect_filled(
                Rect::from_center_size(
                    pos2(lay.settings_app.center().x, lay.panel.bottom() - 4.5),
                    vec2(13., 3.),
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
                    Stroke::new(1.5, fg),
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
        // divider + status cluster
        p.line_segment(
            [
                pos2(lay.divider_x, lay.panel.top() + 14.0),
                pos2(lay.divider_x, lay.panel.bottom() - 14.0),
            ],
            Stroke::new(1.0_f32, border),
        );
        let sr = ui.interact(lay.status, Id::new("status"), Sense::click());
        if sr.hovered() || self.quick_open {
            p.rect_filled(lay.status, Rounding::same(12.0), fg.gamma_multiply(0.14));
        }
        if sr.clicked() {
            actions.push(Action::ToggleQuick);
        }
        if sr.secondary_clicked() {
            actions.push(Action::Notifications);
        }
        let cy = lay.status.center().y;
        draw_wifi(
            &p,
            pos2(lay.status.left() + 15.0, cy + 6.0),
            self.net.signal,
            self.net.ssid.is_some(),
            self.radios.wifi,
            self.net.internet,
            fg,
        );
        draw_volume(
            &p,
            pos2(lay.status.left() + 45.0, cy),
            self.audio.level,
            self.audio.muted,
            fg,
        );
        draw_battery(
            &p,
            pos2(lay.status.left() + 77.0, cy - 5.0),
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
            pos2(lay.status.left() + 77.0, cy + 10.0),
            Align2::CENTER_CENTER,
            battery_text,
            FontId::proportional(10.0),
            fg,
        );
        if !self.quick_open {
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
                pos2(lay.status.right() - 1.0, cy - 6.0),
                Align2::RIGHT_CENTER,
                clock,
                FontId::proportional(13.0),
                fg,
            );
            p.text(
                pos2(lay.status.right() - 1.0, cy + 9.0),
                Align2::RIGHT_CENTER,
                format!("{:02}/{:02}/{}", now.wMonth, now.wDay, now.wYear),
                FontId::proportional(10.0),
                fg.gamma_multiply(0.7),
            );
        }
        if self.quick.v > 0.01 || self.quick_open {
            self.draw_quick(ui, lay, actions);
        }
    }

    fn paint_icon(&self, p: &Painter, it: &AnimItem, rect: Rect, alpha: f32, fg: Color32) {
        let rect = controls::icon_tile(p, rect, self.settings.icon_shape, self.light, alpha);
        match self.icons.get(&it.key) {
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
        let cy = if anchor.top() - size.y - 4. < screen.top() {
            anchor.bottom() + size.y / 2. + 4.
        } else {
            anchor.top() - size.y / 2. - 4.
        };
        let cx = anchor.center().x.clamp(
            screen.left() + size.x.min(screen.width()) / 2.,
            screen.right() - size.x.min(screen.width()) / 2.,
        );
        let r = Rect::from_center_size(pos2(cx, cy), size).intersect(screen);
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
        let width = if self.page == Page::Launcher {
            controls::LAUNCHER_WIDTH
        } else {
            controls::WIDTH
        };
        crate::geometry::dock_popup(
            lay.screen,
            self.popup_dock
                .map(|r| r.translate(lay.screen.min.to_vec2()))
                .unwrap_or(lay.panel),
            self.popup_x.map(|x| x + lay.screen.left()),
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
            Page::Quick => controls::quick(&mut child, rect, state, &mut commands),
            Page::Launcher => controls::launcher(
                &mut child,
                rect,
                self.light,
                &self.launcher_apps,
                &self.file_search,
                &self.settings,
                &self.icons,
                &mut self.panel_input,
                self.launcher_loading,
                notice,
                &mut commands,
            ),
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
    fn open_page(&mut self, page: Page) {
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
            anchor.min.y = (anchor.bottom() - 116.).min(anchor.top());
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
                self.panel_input.search_kind = controls::SearchKind::All;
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

    fn draw_settings_window(&mut self, ctx: &Context) {
        if !self.settings_open {
            return;
        }
        let id = ViewportId::from_hash_of("cleandock-settings-window");
        let mut commands = Vec::new();
        let mut closed = false;
        let focus = std::mem::take(&mut self.settings_focus);
        ctx.show_viewport_immediate(
            id,
            ViewportBuilder::default()
                .with_title("CleanDock Settings")
                .with_inner_size([920.0, 650.0])
                .with_min_inner_size([600.0, 400.0])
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
        self.quick_open = false;
        // Preserve the anchor throughout the closing animation.
        self.panel_input.clear_sensitive();
        appearance::set_interactive(self.hwnd, false);
        if let Some(previous) = self.launcher_previous_foreground.take() {
            appearance::restore_foreground(self.hwnd, previous);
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
        platform::win_key::set_enabled(self.settings.windows_key_enabled());
        if let Err(e) = platform::taskbar::set_edge_suppression(
            self.settings.edge_suppression_enabled() && !self.replacement_pending,
        ) {
            self.notify(format!("Taskbar visibility: {e}"));
        }
    }
    fn retry_replacement(&mut self, ctx: &Context) {
        if !self.replacement_pending || self.settings.mode != Mode::Replacement {
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(250));
        if self.replacement_attempt_at.elapsed() < Duration::from_millis(500)
            || platform::taskbar::shell_handle().is_none()
        {
            return;
        }
        self.replacement_attempt_at = Instant::now();
        // Recovery may have been deferred because the logon task began
        // before Explorer. A failed attempt never changes saved preferences.
        match platform::taskbar::recover().and_then(|_| platform::taskbar::hide()) {
            Ok(()) => {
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
                self.replacement_pending = false;
                self.sync_replacement_controls();
                self.appbar_height = -1;
                self.appbar_monitor = None;
                true
            }
            Err(e) => {
                self.notify(format!("Taskbar change failed: {e}"));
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
    fn check_updates(&mut self) {
        if self.update.busy() {
            return;
        }
        self.update = UpdateStatus::Checking;
        self.update_at = Instant::now();
        let tx = self.bus_tx.clone();
        std::thread::spawn(move || {
            let started = Instant::now();
            let result = updater::check();
            // Keep the checking transition visible even for a cached response.
            std::thread::sleep(Duration::from_millis(450).saturating_sub(started.elapsed()));
            let _ = tx.send(Event::UpdateStatus(result));
        });
    }
    fn install_update(&mut self) {
        let UpdateStatus::Available(release) = self.update.clone() else {
            return;
        };
        self.update = UpdateStatus::Downloading {
            release: release.clone(),
            received: 0,
            total: release.setup_size,
        };
        let tx = self.bus_tx.clone();
        self.cancel_update = Arc::new(AtomicBool::new(false));
        let cancelled = self.cancel_update.clone();
        std::thread::spawn(move || {
            updater::install(release, &cancelled, |status| {
                let _ = tx.send(Event::UpdateStatus(status));
            })
        });
    }
    fn open_updates(&mut self, _ctx: &Context) {
        self.settings_tab = controls::SettingsTab::Updates;
        self.open_panel(true);
        if matches!(self.update, UpdateStatus::Idle) {
            self.check_updates();
        }
    }
    fn start_update_timer(&mut self) {
        if !self.settings.auto_check_updates || REPO.is_empty() {
            return;
        }
        self.update_at = Instant::now();
    }
    fn handle_update_timer(&mut self, _ctx: &Context) {
        if !self.settings.auto_check_updates || REPO.is_empty() {
            return;
        }
        if self.update_at.elapsed() >= Duration::from_secs(2 * 60) {
            if !self.update.busy() && !matches!(self.update, UpdateStatus::Available(_)) {
                self.check_updates();
            }
            self.update_at = Instant::now();
        }
    }

    fn control(&mut self, cmd: Control, ctx: &Context) {
        match cmd {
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
                if self.native_switches.pending.is_none() {
                    self.close_panel();
                    if self.native_switch_tx.send(which).is_ok() {
                        self.native_switches.pending = Some(which);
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
            Control::RequestIcon(path) => {
                let key = key_of(&path);
                if !self.icons.contains_key(&key) && self.requested.insert(key) {
                    let _ = self.icon_tx.send(path);
                }
            }
            Control::Uri(uri) => {
                self.close_panel();
                shell::open_uri(uri);
            }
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
            Control::Quit => ctx.send_viewport_cmd(ViewportCommand::Close),
            Control::Startup(v) => {
                if let Err(e) = platform::autostart::set(v) {
                    self.notify(format!("Startup registration: {e}"));
                }
                self.startup = platform::autostart::is_enabled();
            }
            Control::Apply(mut updated) => {
                updated.ensure_dock_fit();
                if updated.mode != self.settings.mode && !self.set_mode(updated.mode) {
                    updated.mode = self.settings.mode;
                }
                if updated.monitor != self.settings.monitor
                    || updated.reserve_space != self.settings.reserve_space
                {
                    platform::appbar::unregister();
                    self.appbar_height = -1;
                    self.appbar_monitor = None;
                }
                let rebuild = updated.show_running != self.settings.show_running;
                let theme_changed = updated.theme != self.settings.theme;
                if updated.monitor != self.settings.monitor {
                    self.popup_x = None;
                    self.popup_dock = None;
                }
                let integration_changed =
                    updated.hide_native_taskbar != self.settings.hide_native_taskbar;
                let monitor_changed = updated.monitor != self.settings.monitor;
                self.settings = updated;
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
                self.save_at = Some(Instant::now());
                ctx.request_repaint();
            }
            Control::Restore => {
                platform::appbar::unregister();
                self.appbar_height = -1;
                self.appbar_monitor = None;
                match platform::taskbar::restore() {
                    Ok(()) => {
                        self.settings.mode = Mode::Floating;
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

    // ----- actions -----
    fn handle(&mut self, a: Action, ctx: &Context, lay: &DockLayout) {
        if !matches!(&a, Action::Click(_)) {
            self.previews.dismiss();
        }
        match a {
            Action::Click(i) => {
                self.close_panel();
                let Some(it) = self.items.get(i) else { return };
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
                            shell::minimize(w.hwnd)
                        } else {
                            shell::activate(w.hwnd)
                        }
                    }
                    _ => self.previews.request(&it.key),
                }
            }
            Action::MiddleClick(i) => {
                if let Some(it) = self.items.get(i) {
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
                self.close_panel();
                let _ = shell::shortcut(&[0x5b, 0x4e]);
            }
            Action::Start => self.toggle_launcher(),
            Action::SettingsApp => {
                self.open_panel(true);
            }
            Action::MoveDock(pt, start, end) => {
                let pt = self.drag_pointer(pt, ctx.pixels_per_point());
                if start || self.dock_drag.is_none() {
                    self.close_panel();
                    self.dock_drag = Some(pt - lay.panel.center());
                    self.hover = Spring::at(0.);
                }
                if let Some(offset) = self.dock_drag {
                    let (x, y) = crate::geometry::position_for_center(
                        lay.screen,
                        lay.panel.size(),
                        pt - offset,
                    );
                    self.settings.dock_x = x;
                    self.settings.dock_y = if y > 0.985 { 1. } else { y };
                    if end {
                        self.dock_drag = None;
                        self.save_preferences();
                    }
                    ctx.request_repaint();
                }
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
                self.mag_x = pt.x - lay.screen.left();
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
                            && *c < pt.x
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
                    if pt.y < lay.panel.top() - self.settings.icon_size * 1.4 {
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
        let (path, args, pinned, key, name) = (
            it.path.clone(),
            it.args.clone(),
            it.pinned,
            it.key.clone(),
            it.name.clone(),
        );
        let wins = it.windows.clone();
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
        e.push((
            "Run as administrator…".into(),
            ItemMenu::LaunchElevated,
            Glyph::Shield,
        ));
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
            Some(ItemMenu::Activate(h)) => shell::activate(h),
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
            Some(ItemMenu::ShowInFolder) => shell::show_in_folder(&path),
            Some(ItemMenu::Properties) => shell::properties(&path),
            Some(ItemMenu::CloseAll) => {
                for w in &wins {
                    shell::close(w.hwnd)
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
        let disabled = !self.settings.live_previews
            || self.quick_open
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
                anchor: to_screen(Rect::from_min_max(
                    pos2(layout.rect.left(), lay.panel.top().min(layout.rect.top())),
                    pos2(
                        layout.rect.right(),
                        lay.panel.bottom().max(layout.rect.bottom()),
                    ),
                )),
            })
            .collect();
        if self
            .previews
            .update(self.hwnd, &targets, bounds, ppp, self.light)
        {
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
            let mut target = crate::geometry::compact_canvas(
                lay.screen,
                self.envelope_width(),
                self.settings.dock_x,
                self.settings.dock_y,
                popup,
                full,
            );
            // On the release frame the layout was drawn at the previous
            // position. Keep it visible until the next frame has caught up.
            target = target.union(lay.panel.expand(2.)).intersect(lay.screen);
            let l = ((target.left() - lay.screen.left()) * ppp).floor() as i32;
            let t = ((target.top() - lay.screen.top()) * ppp).floor() as i32;
            let r = ((target.right() - lay.screen.left()) * ppp).ceil() as i32;
            let b = ((target.bottom() - lay.screen.top()) * ppp).ceil() as i32;
            let next = (a.left + l, a.top + t, (r - l).max(1), (b - t).max(1));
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
        use crate::geometry::HitRegion;
        let px = |r: Rect| HitRegion::rect(crate::geometry::pixel_rect(r, origin, ppp, w, h));
        let mut hit = Vec::with_capacity(8);
        if dragging {
            hit.push(HitRegion::rect((0, 0, w, h)));
        } else {
            let panel = lay.panel.expand(1.);
            let radius =
                crate::geometry::dock_corner_radius(lay.panel, self.settings.effective_roundness());
            hit.push(crate::geometry::dock_hit_region(
                lay.panel, radius, origin, ppp, w, h,
            ));
            // Icons that fit inside the glass don't need any extra GDI rectangles.
            // Only the visible overhang of magnified/bouncing icons is added.
            for item in &lay.items {
                let r = item.rect.expand(1.);
                if item.rect.is_positive() && r.top() < panel.top() {
                    hit.push(px(Rect::from_min_max(
                        r.min,
                        pos2(r.right(), r.bottom().min(panel.top() + 1.)),
                    )));
                }
            }
            if let Some(tooltip) = self.tooltip_rect {
                if tooltip.is_positive() {
                    hit.push(px(tooltip));
                }
            }
            if let Some(q) = popup {
                if q.is_positive() {
                    hit.push(px(q));
                }
            }
        }
        hit.retain(HitRegion::is_positive);
        if hit != self.last_hit && appearance::set_hit_regions(self.hwnd, &hit) {
            self.last_hit = hit;
        }
    }

    fn dock_menu(&mut self, ctx: &Context) {
        let mut e: Vec<(String, DockMenu)> = vec![];
        e.push(("CleanDock settings…".into(), DockMenu::Settings));
        e.push(("Windows taskbar settings…".into(), DockMenu::WindowsTaskbar));
        e.push(("Search Windows".into(), DockMenu::Shortcut(&[0x5b, 0x53])));
        e.push(("Task view".into(), DockMenu::Shortcut(&[0x5b, 0x09])));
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
                self.settings.monitor = n;
                platform::appbar::unregister();
                self.appbar_height = -1;
                self.save_preferences();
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
        self.previews.dismiss();
        platform::win_key::set_enabled(false);
        self.save_preferences();
        platform::appbar::unregister();
        let _ = platform::taskbar::restore();
    }

    fn update(&mut self, ctx: &Context, _f: &mut eframe::Frame) {
        let now = Instant::now();
        let dt = (now - self.last_frame).as_secs_f32().clamp(0.001, 0.05);
        self.last_frame = now;
        self.drain(ctx);
        self.receive_media(ctx);
        while let Ok((which, result)) = self.native_switch_rx.try_recv() {
            self.native_switches.pending = None;
            match result {
                Ok(on) => self.native_switches.set(which, Some(on)),
                Err(message) => {
                    self.native_switches.set(which, None);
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
        for f in ctx.input(|i| i.raw.dropped_files.clone()) {
            if let Some(p) = f.path {
                self.pin_dropped(p);
            }
        }
        if self.monitors_at.elapsed() > Duration::from_secs(2) {
            self.monitors = platform::monitors::list();
            self.native_widgets = platform::widgets::enabled();
            self.monitors_at = now;
            let shell = platform::taskbar::shell_handle();
            if shell != self.shell_handle {
                platform::appbar::unregister();
                self.appbar_height = -1;
                self.shell_handle = shell;
                if shell.is_some() {
                    self.launcher_refreshed = None;
                    self.refresh_launcher();
                }
                if self.settings.mode == Mode::Replacement {
                    self.replacement_pending = true;
                    self.replacement_attempt_at = now;
                    self.sync_replacement_controls();
                }
            }
            if self.settings.mode == Mode::Replacement
                && !self.replacement_pending
                && platform::taskbar::is_auto_hidden() == Some(false)
            {
                platform::appbar::unregister();
                self.appbar_height = -1;
                match platform::taskbar::relinquish() {
                    Ok(()) => {
                        self.settings.mode = Mode::Floating;
                        self.replacement_pending = false;
                        self.sync_replacement_controls();
                        self.save_preferences();
                        self.notify("Windows taskbar restored · floating mode".into());
                    }
                    Err(e) => self.notify(e.to_string()),
                }
            }
            if !self.replacement_pending
                && self.settings.edge_suppression_enabled()
                && platform::taskbar::is_auto_hidden() == Some(true)
            {
                // Re-arm the watchdog if it exited unexpectedly. Don't tie
                // this check to the icon size or other appearance controls.
                if let Err(e) = platform::taskbar::set_edge_suppression(true) {
                    self.notify(format!("Taskbar visibility: {e}"));
                }
            }
            self.startup = platform::autostart::is_enabled();
        }
        self.retry_replacement(ctx);
        if self
            .notice
            .as_ref()
            .is_some_and(|(_, t)| t.elapsed() > Duration::from_secs(10))
        {
            self.notice = None;
        }
        if self
            .save_at
            .is_some_and(|t| t.elapsed() > Duration::from_millis(400))
        {
            self.save_at = None;
            if let Err(e) = self.settings.save() {
                self.notify(format!("Preferences not saved: {e}"));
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
            self.close_panel();
        }
        let ppp = ctx.pixels_per_point();
        let viewport = ctx.screen_rect();
        let ptr = ctx.input(|i| i.pointer.hover_pos());
        let mon = self
            .monitors
            .get(self.settings.monitor)
            .or(self.monitors.first())
            .copied();
        let area = mon.map(|m| {
            if self.settings.mode == Mode::Replacement && !self.replacement_pending {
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
            self.max_width = (size.x - 24.).max(220.);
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
        let hover_panel = crate::geometry::dock_rect(
            screen,
            vec2(
                self.panel_w().min((screen.width() - 4.).max(1.)),
                self.panel_h(),
            ),
            self.settings.dock_x,
            self.settings.dock_y,
        );
        let zone = Rect::from_min_max(
            pos2(hover_panel.left() - 30.0, hover_panel.top() - self.head()),
            pos2(hover_panel.right() + 30.0, hover_panel.bottom() + 20.0),
        );
        let in_zone = !self.quick_open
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
                let target = p.x - screen.left();
                self.mag_x = if !self.settings.animations
                    || self.hover.v < 0.05
                    || (target - self.mag_x).abs() < 0.25
                {
                    target
                } else {
                    self.mag_x + (target - self.mag_x) * (1.0 - (-dt * 42.0).exp())
                };
                pointer_moving = (target - self.mag_x).abs() >= 0.25
                    && self.settings.animations
                    && self.settings.magnification > 1.;
            }
        }

        let mut moving = pointer_moving;
        if self.settings.animations {
            moving |= self
                .hover
                .step(if in_zone { 1.0 } else { 0.0 }, dt, 420.0, 1.0);
            moving |= self
                .quick
                .step(if self.quick_open { 1.0 } else { 0.0 }, dt, 360.0, 0.9);
            for it in &mut self.items {
                moving |= it
                    .presence
                    .step(if it.alive { 1.0 } else { 0.0 }, dt, 230.0, 0.62);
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
        if self.settings.animations
            && self
                .launching
                .values()
                .any(|t| t.elapsed() < Duration::from_millis(1150))
        {
            moving = true;
        }

        // Replacement optionally reserves just the dock strip, never the flyout height.
        if self.settings.mode == Mode::Replacement
            && !self.replacement_pending
            && self.settings.reserve_space
            && self.settings.dock_y >= 0.985
            && self.dock_drag.is_none()
        {
            if let Some(m) = mon {
                let h = ((self.panel_h() + BOTTOM + 8.0) * ppp).round() as i32;
                let monitor = (m.full.left, m.full.top, m.full.right, m.full.bottom);
                if platform::appbar::register(self.hwnd)
                    && self.save_at.is_none()
                    && (h != self.appbar_height || self.appbar_monitor != Some(monitor))
                {
                    if platform::appbar::reserve_bottom(self.hwnd, m.full, h) {
                        self.appbar_height = h;
                        self.appbar_monitor = Some(monitor);
                    }
                }
            }
        } else if self.appbar_height != -1 {
            platform::appbar::unregister();
            self.appbar_height = -1;
            self.appbar_monitor = None;
        }

        let lay = self.layout(screen, self.hover.v, self.mag_x + screen.left());
        self.last_panel = lay.panel.translate(-screen.min.to_vec2());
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
                .map(|(it, l)| (it.key.clone(), l.rect.center().x))
                .collect();
        }
        let mut actions: Vec<Action> = vec![];
        CentralPanel::default()
            .frame(Frame::none())
            .show(ctx, |ui| self.draw(ui, &lay, &mut actions));
        for a in actions {
            self.handle(a, ctx, &lay);
        }

        // Release the temporary full-screen hit region even when a drag loses capture.
        if !ctx.input(|i| i.pointer.primary_down()) {
            if self.dock_drag.take().is_some() {
                self.save_preferences();
                ctx.request_repaint();
            }
            if self.dragging.take().is_some() {
                ctx.request_repaint();
            }
        }

        self.update_native_surface(ctx, &lay, area, ppp, viewport);
        self.update_previews(ctx, &lay, area, ppp);
        self.draw_settings_window(ctx);
        if moving {
            // Vsync governs presentation. A short active-frame budget allows
            // smoother motion on high refresh displays without busy idle redraws.
            ctx.request_repaint_after(Duration::from_millis(8));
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
            Stroke::new(1.8, fg.gamma_multiply(opacity)),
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
            Stroke::new(1.7, fg),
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
