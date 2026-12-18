//! The dock UI: model reconciliation, macOS-style magnification, springs, bounce, drag-reorder, Quick Settings.
use crate::{
    bus::{Bus, Event},
    platform::{self, appearance, audio::AudioCmd, menu, radios::RadioCmd, shell},
    settings::{Mode, PinnedApp, Settings},
    types::*,
    updater,
};
use eframe::egui::{epaint::PathShape, *};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{collections::{HashMap, HashSet}, ffi::c_void, path::PathBuf, sync::{mpsc, Arc}, time::{Duration, Instant}};
use tokio::sync::broadcast::{self, error::TryRecvError};
use windows::Win32::Foundation::HWND;

const GAP: f32 = 10.0;
const PAD: f32 = 12.0;
const MARGIN_X: f32 = 60.0;
const STATUS_W: f32 = 124.0;
const QUICK_W: f32 = 330.0;
const QUICK_H: f32 = 336.0;
const BOTTOM: f32 = 6.0;

// ---------- springs ----------
#[derive(Clone, Copy, Default)]
struct Spring { v: f32, vel: f32 }
impl Spring {
    fn at(v: f32) -> Self { Self { v, vel: 0.0 } }
    /// Returns true while still moving. `zeta` < 1 gives the elastic overshoot.
    fn step(&mut self, target: f32, dt: f32, k: f32, zeta: f32) -> bool {
        let c = 2.0 * zeta * k.sqrt();
        let n = ((dt / 0.004).ceil() as i32).max(1);
        let h = dt / n as f32;
        for _ in 0..n {
            let a = k * (target - self.v) - c * self.vel;
            self.vel += a * h;
            self.v += self.vel * h;
        }
        (self.v - target).abs() > 0.0015 || self.vel.abs() > 0.0015
    }
}

// ---------- model ----------
struct ItemData { key: String, name: String, path: PathBuf, args: String, pinned: bool, windows: Vec<AppWindow> }

struct AnimItem {
    key: String, name: String, path: PathBuf, args: String, pinned: bool,
    windows: Vec<AppWindow>, presence: Spring, alive: bool,
}
impl AnimItem {
    fn new(key: &str) -> Self {
        Self { key: key.into(), name: String::new(), path: PathBuf::new(), args: String::new(), pinned: false, windows: vec![], presence: Spring::at(0.0), alive: true }
    }
    fn apply(&mut self, d: ItemData) { self.name = d.name; self.path = d.path; self.args = d.args; self.pinned = d.pinned; self.windows = d.windows; }
}

struct ItemLayout { rect: Rect, scale: f32 }
struct DockLayout { panel: Rect, items: Vec<ItemLayout>, status: Rect, divider_x: f32 }

enum Action {
    Click(usize), MiddleClick(usize), ContextItem(usize), ContextDock, ToggleQuick,
    Drag(usize, Pos2), DragEnd(usize, Pos2),
    SetVolume(f32), ToggleMute, SetBluetooth(bool), OpenUri(&'static str),
}
#[derive(Clone)]
enum ItemMenu { None, Activate(isize), Launch, TogglePin, ShowInFolder, Properties, CloseAll }
#[derive(Clone)]
enum DockMenu { ToggleMode, ToggleAutostart, MoveTo(usize), Update, Quit }

pub struct DockApp {
    hwnd: HWND, bus: Bus, rx: broadcast::Receiver<Event>, settings: Settings,
    icon_tx: mpsc::Sender<PathBuf>, audio_tx: mpsc::Sender<AudioCmd>, radio_tx: mpsc::Sender<RadioCmd>,
    snapshot: Arc<Snapshot>, order: Vec<String>, items: Vec<AnimItem>,
    icons: HashMap<String, TextureHandle>, requested: HashSet<String>,
    battery_health: Option<u8>, appbar_height: i32,
    power: PowerState, audio: AudioState, net: NetState, bt: Option<bool>, light: bool, update: Option<updater::Update>,
    hover: Spring, quick: Spring, quick_open: bool, mag_x: f32,
    launching: HashMap<String, Instant>, dragging: Option<String>, last_centers: Vec<(String, f32)>,
    last_frame: Instant, last_place: (i32, i32, i32, i32), last_blur: (i32, i32, i32, i32), last_hit: (i32, i32, i32, i32),
    monitors: Vec<platform::monitors::Mon>, monitors_at: Instant,
}

impl DockApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>, rt: tokio::runtime::Handle, bus: Bus, settings: Settings,
        icon_tx: mpsc::Sender<PathBuf>, audio_tx: mpsc::Sender<AudioCmd>, radio_tx: mpsc::Sender<RadioCmd>,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let hwnd = match cc.window_handle()?.as_raw() {
            RawWindowHandle::Win32(h) => HWND(h.hwnd.get() as *mut c_void),
            _ => return Err("not a Win32 window".into()),
        };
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
        let rx = bus.subscribe();
        Ok(Self {
            hwnd, bus, rx, settings, icon_tx, audio_tx, radio_tx,
            snapshot: Arc::new(Snapshot::default()), order: vec![], items: vec![],
            icons: HashMap::new(), requested: HashSet::new(),
            battery_health: None, appbar_height: -1,
            power: PowerState::default(), audio: AudioState::default(), net: NetState::default(), bt: None, light: false, update: None,
            hover: Spring::at(0.0), quick: Spring::at(0.0), quick_open: false, mag_x: 0.0,
            launching: HashMap::new(), dragging: None, last_centers: vec![],
            last_frame: Instant::now(), last_place: (0, 0, 0, 0), last_blur: (0, 0, 0, 0), last_hit: (-1, 0, 0, 0),
            monitors: platform::monitors::list(), monitors_at: Instant::now(),
        })
    }

    // ----- model -----
    fn desired(&mut self) -> Vec<ItemData> {
        let mut groups: HashMap<String, Vec<AppWindow>> = HashMap::new();
        for w in &self.snapshot.windows { groups.entry(key_of(&w.exe)).or_default().push(w.clone()); }
        for w in &self.snapshot.windows { let k = key_of(&w.exe); if !self.order.contains(&k) { self.order.push(k); } }
        let pinned_keys: HashSet<String> = self.settings.pinned.iter().map(|p| key_of(&p.path)).collect();
        self.order.retain(|k| groups.contains_key(k) && !pinned_keys.contains(k));
        let mut out = vec![];
        for p in &self.settings.pinned {
            let k = key_of(&p.path);
            out.push(ItemData { key: k.clone(), name: p.name.clone(), path: p.path.clone(), args: p.args.clone(), pinned: true, windows: groups.get(&k).cloned().unwrap_or_default() });
        }
        for k in &self.order {
            let ws = &groups[k];
            out.push(ItemData { key: k.clone(), name: display_name(&ws[0].exe), path: ws[0].exe.clone(), args: String::new(), pinned: false, windows: ws.clone() });
        }
        out
    }

    fn rebuild(&mut self) {
        let desired = self.desired();
        let old_keys: Vec<String> = self.items.iter().map(|i| i.key.clone()).collect();
        let mut old: HashMap<String, AnimItem> = std::mem::take(&mut self.items).into_iter().map(|i| (i.key.clone(), i)).collect();
        let mut new = Vec::with_capacity(desired.len());
        for d in desired {
            let mut it = old.remove(&d.key).unwrap_or_else(|| AnimItem::new(&d.key));
            it.apply(d);
            it.alive = true;
            new.push(it);
        }
        for (idx, k) in old_keys.iter().enumerate() {
            if let Some(mut it) = old.remove(k) { it.alive = false; it.windows.clear(); let at = idx.min(new.len()); new.insert(at, it); }
        }
        self.items = new;
        for it in &self.items {
            if it.alive && !self.icons.contains_key(&it.key) && self.requested.insert(it.key.clone()) { let _ = self.icon_tx.send(it.path.clone()); }
            if !it.windows.is_empty() { self.launching.remove(&it.key); }
        }
    }

    fn save(&self) { if let Err(e) = self.settings.save() { tracing::warn!("save settings: {e}"); } }

    fn pin(&mut self, name: String, path: PathBuf, args: String) {
        let k = key_of(&path);
        if self.settings.pinned.iter().any(|p| key_of(&p.path) == k) { return; }
        self.settings.pinned.push(PinnedApp { name, path, args });
        self.save();
        self.rebuild();
    }

    fn pin_dropped(&mut self, p: PathBuf) {
        if p.extension().map_or(false, |e| e.eq_ignore_ascii_case("lnk")) {
            if let Some((t, a)) = shell::resolve_lnk(&p) { let n = display_name(&t); self.pin(n, t, a); return; }
        }
        let n = display_name(&p);
        self.pin(n, p, String::new());
    }

    fn drain(&mut self, ctx: &Context) {
        loop {
            match self.rx.try_recv() {
                Ok(Event::Windows(s)) => { self.snapshot = s; self.rebuild(); }
                Ok(Event::Power(p)) => self.power = p,
                Ok(Event::Audio(a)) => self.audio = a,
                Ok(Event::Net(n)) => self.net = n,
                Ok(Event::Bluetooth(b)) => self.bt = b,
                Ok(Event::Theme { light }) => { self.light = light; ctx.set_visuals(if light { Visuals::light() } else { Visuals::dark() }); }
                Ok(Event::BatteryHealth(h)) => self.battery_health = h,
                Ok(Event::ClickAway) => self.quick_open = false,
                Ok(Event::UpdateAvailable(u)) => self.update = Some(u),
                Ok(Event::Icon { key, size, rgba }) => {
                    let img = ColorImage::from_rgba_premultiplied(size, &rgba);
                    self.icons.insert(key.clone(), ctx.load_texture(key, img, TextureOptions::LINEAR));
                }
                Err(TryRecvError::Lagged(_)) => { self.rebuild(); }
                Err(_) => break,
            }
        }
    }

    // ----- geometry -----
    fn head(&self) -> f32 { self.settings.icon_size * (self.settings.magnification - 1.0) + 46.0 }
    fn panel_h(&self) -> f32 { self.settings.icon_size + 22.0 }
    fn panel_w(&self) -> f32 {
        let slots: f32 = self.items.iter().map(|i| (self.settings.icon_size + GAP) * i.presence.v.max(0.0)).sum();
        PAD * 2.0 + slots + 14.0 + STATUS_W
    }
    fn win_size(&self) -> Vec2 {
        let w = (self.panel_w() + MARGIN_X * 2.0).max(QUICK_W + 40.0);
        let up = self.head().max(10.0 + QUICK_H * self.quick.v.clamp(0.0, 1.0));
        vec2(w, BOTTOM + self.panel_h() + up)
    }

    fn layout(&self, screen: Rect, hover: f32, mx: f32) -> DockLayout {
        let base = self.settings.icon_size;
        let m = self.settings.magnification;
        let panel_w = self.panel_w();
        let panel_h = self.panel_h();
        let panel = Rect::from_min_size(pos2(screen.center().x - panel_w / 2.0, screen.bottom() - BOTTOM - panel_h), vec2(panel_w, panel_h));
        let sigma = base * 1.6;
        let n = self.items.len();
        let mut x = panel.left() + PAD;
        let (mut centers, mut scales, mut extra) = (Vec::with_capacity(n), Vec::with_capacity(n), Vec::with_capacity(n));
        for it in &self.items {
            let p = it.presence.v.max(0.0);
            let slot = (base + GAP) * p;
            let c = x + slot / 2.0;
            let sc = 1.0 + (m - 1.0) * hover * (-((mx - c).abs() / sigma).powi(2)).exp();
            centers.push(c); scales.push(sc); extra.push(base * (sc - 1.0) * p);
            x += slot;
        }
        let total: f32 = extra.iter().sum();
        let mut before = 0.0;
        let mut items = Vec::with_capacity(n);
        for i in 0..n {
            let shift = before + extra[i] / 2.0 - total / 2.0;
            before += extra[i];
            let p = self.items[i].presence.v;
            let size = (base * scales[i] * p).max(0.0);
            let bounce = self.bounce_offset(&self.items[i]);
            let c = pos2(centers[i] + shift, panel.bottom() - 10.0 - size / 2.0 + bounce);
            items.push(ItemLayout { rect: Rect::from_center_size(c, Vec2::splat(size)), scale: scales[i] });
        }
        let status = Rect::from_min_max(pos2(panel.right() - PAD - STATUS_W, panel.top() + 7.0), pos2(panel.right() - PAD, panel.bottom() - 7.0));
        DockLayout { panel, items, status, divider_x: status.left() - 7.0 }
    }

    fn bounce_offset(&self, it: &AnimItem) -> f32 {
        match self.launching.get(&it.key) {
            Some(t0) => {
                let t = t0.elapsed().as_secs_f32();
                if t > 8.0 { 0.0 } else { -self.settings.icon_size * 0.42 * (std::f32::consts::PI * t / 0.62).sin().abs() * (1.0 - t / 8.0) }
            }
            None => 0.0,
        }
    }

    // ----- painting -----
    fn draw(&self, ui: &mut Ui, lay: &DockLayout, actions: &mut Vec<Action>) {
        let ctx = ui.ctx().clone();
        let p = ui.painter().clone();
        let light = self.light;
        let (fill, border, fg) = if light {
            (Color32::from_rgba_unmultiplied(246, 246, 250, 150), Color32::from_black_alpha(40), Color32::from_gray(30))
        } else {
            (Color32::from_rgba_unmultiplied(32, 32, 38, 150), Color32::from_white_alpha(46), Color32::from_gray(235))
        };
        // soft shadow
        for i in 0..6 {
            let e = i as f32 * 3.0;
            p.rect_filled(lay.panel.expand(e).translate(vec2(0.0, 5.0)), Rounding::same(22.0 + e), Color32::from_black_alpha(10));
        }
        p.rect_filled(lay.panel, Rounding::same(22.0), fill);
        p.rect_stroke(lay.panel, Rounding::same(22.0), Stroke::new(1.0, border));

        // dock background: right-click menu
        let bg = ui.interact(lay.panel, Id::new("dock_bg"), Sense::click());
        if bg.secondary_clicked() { actions.push(Action::ContextDock); }

        let pointer = ctx.input(|i| i.pointer.hover_pos());
        let mut tooltip: Option<(Rect, String)> = None;
        for (i, (it, l)) in self.items.iter().zip(&lay.items).enumerate() {
            if l.rect.width() < 2.0 { continue; }
            let alpha = it.presence.v.clamp(0.0, 1.0);
            let dragging_me = self.dragging.as_deref() == Some(&it.key);
            let mut rect = l.rect;
            if dragging_me { if let Some(pt) = pointer { rect = Rect::from_center_size(pt, rect.size()); } }
            self.paint_icon(&p, it, rect, alpha * if dragging_me { 0.85 } else { 1.0 }, fg);
            if !it.windows.is_empty() && !dragging_me {
                let fg_win = it.windows.iter().any(|w| w.hwnd == self.snapshot.foreground);
                let c = pos2(l.rect.center().x, lay.panel.bottom() - 4.5);
                p.circle_filled(c, 2.2, fg.gamma_multiply(if fg_win { 0.95 } else { 0.5 } * alpha));
            }
            if !it.alive { continue; }
            let r = ui.interact(l.rect, Id::new(("item", &it.key)), Sense::click_and_drag());
            if r.hovered() && self.dragging.is_none() {
                let label = match it.windows.len() { 0 => it.name.clone(), 1 => it.windows[0].title.clone(), n => format!("{} — {} windows", it.name, n) };
                tooltip = Some((l.rect, label));
            }
            if r.clicked() { actions.push(Action::Click(i)); }
            if r.middle_clicked() { actions.push(Action::MiddleClick(i)); }
            if r.secondary_clicked() { actions.push(Action::ContextItem(i)); }
            if it.pinned {
                if r.dragged() { if let Some(pt) = pointer { actions.push(Action::Drag(i, pt)); } }
                if r.drag_stopped() { if let Some(pt) = pointer.or(r.interact_pointer_pos()) { actions.push(Action::DragEnd(i, pt)); } }
            }
        }
        if let Some((r, text)) = tooltip { self.paint_tooltip(&p, r, &text, fg, fill, border); }

        // divider + status cluster
        p.line_segment([pos2(lay.divider_x, lay.panel.top() + 14.0), pos2(lay.divider_x, lay.panel.bottom() - 14.0)], Stroke::new(1.0, border));
        let sr = ui.interact(lay.status, Id::new("status"), Sense::click());
        if sr.hovered() || self.quick_open { p.rect_filled(lay.status, Rounding::same(12.0), fg.gamma_multiply(0.14)); }
        if sr.clicked() { actions.push(Action::ToggleQuick); }
        let cy = lay.status.center().y;
        draw_wifi(&p, pos2(lay.status.left() + 20.0, cy + 6.0), self.net.signal, self.net.ssid.is_some(), self.net.internet, fg);
        draw_volume(&p, pos2(lay.status.left() + 50.0, cy), self.audio.level, self.audio.muted, fg);
        draw_battery(&p, pos2(lay.status.left() + 88.0, cy), self.power.percent, self.power.charging || self.power.ac_online, fg);

        if self.quick.v > 0.01 { self.draw_quick(ui, lay, fg, fill, border, actions); }
    }

    fn paint_icon(&self, p: &Painter, it: &AnimItem, rect: Rect, alpha: f32, fg: Color32) {
        match self.icons.get(&it.key) {
            Some(t) => { p.image(t.id(), rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE.gamma_multiply(alpha)); }
            None => {
                p.rect_filled(rect, Rounding::same(rect.width() * 0.22), fg.gamma_multiply(0.18 * alpha));
                let _ = p.text(rect.center(), Align2::CENTER_CENTER, it.name.chars().next().unwrap_or('?'), FontId::proportional(rect.width() * 0.5), fg.gamma_multiply(alpha));
            }
        };
    }

    fn paint_tooltip(&self, p: &Painter, anchor: Rect, text: &str, fg: Color32, fill: Color32, border: Color32) {
        let text: String = text.chars().take(60).collect();
        let g = p.layout_no_wrap(text, FontId::proportional(13.0), fg);
        let r = Rect::from_center_size(pos2(anchor.center().x, anchor.top() - 18.0), g.size() + vec2(20.0, 10.0));
        let bg = if self.light { Color32::from_rgba_unmultiplied(250, 250, 252, 235) } else { Color32::from_rgba_unmultiplied(40, 40, 46, 235) };
        let _ = fill;
        p.rect_filled(r, Rounding::same(8.0), bg);
        p.rect_stroke(r, Rounding::same(8.0), Stroke::new(1.0, border));
        p.galley(r.center() - g.size() / 2.0, g, fg);
    }

    fn quick_rect(&self, lay: &DockLayout) -> Rect {
        let bottom = lay.panel.top() - 10.0 + (1.0 - self.quick.v.clamp(0.0, 1.0)) * 36.0;
        Rect::from_min_max(pos2(lay.panel.right() - QUICK_W, bottom - QUICK_H), pos2(lay.panel.right(), bottom))
    }

    fn draw_quick(&self, ui: &mut Ui, lay: &DockLayout, fg: Color32, fill: Color32, border: Color32, actions: &mut Vec<Action>) {
        let q = self.quick.v.clamp(0.0, 1.0);
        let rect = self.quick_rect(lay);
        let p = ui.painter();
        let a = q.min(1.0);
        let solid = Color32::from_rgba_unmultiplied(fill.r(), fill.g(), fill.b(), 205);
        p.rect_filled(rect, Rounding::same(18.0), solid.gamma_multiply(a));
        p.rect_stroke(rect, Rounding::same(18.0), Stroke::new(1.0, border.gamma_multiply(a)));
        let mut child = ui.new_child(UiBuilder::new().max_rect(rect.shrink(16.0)).layout(Layout::top_down(Align::Min)));
        child.set_opacity(a);
        let ui = &mut child;
        ui.visuals_mut().override_text_color = Some(fg);

        ui.label(RichText::new("Battery").strong());
        let b = &self.power;
        let mut line = match b.percent { Some(p) => format!("{p}%"), None => "No battery".into() };
        line += if b.charging { " · charging" } else if b.ac_online { " · plugged in" } else { " · on battery" };
        if let Some(s) = b.secs_remaining { line += &format!(" · {}h {:02}m left", s / 3600, (s % 3600) / 60); }
        ui.label(line);
        if let Some(h) = self.battery_health { ui.label(RichText::new(format!("Health: {h}% of original capacity")).small()); }
        ui.add_space(8.0);

        ui.label(RichText::new("Sound").strong());
        let mut vol = self.audio.level * 100.0;
        ui.horizontal(|ui| {
            if ui.button(if self.audio.muted { "Unmute" } else { "Mute" }).clicked() { actions.push(Action::ToggleMute); }
            ui.spacing_mut().slider_width = 190.0;
            if ui.add(Slider::new(&mut vol, 0.0..=100.0).show_value(true).integer()).changed() { actions.push(Action::SetVolume(vol / 100.0)); }
        });
        ui.label(RichText::new(if self.audio.device.is_empty() { "No output device".to_string() } else { self.audio.device.clone() }).small());
        if ui.small_button("Choose output device…").clicked() { actions.push(Action::OpenUri("ms-settings:sound")); }
        ui.add_space(8.0);

        ui.label(RichText::new("Network").strong());
        ui.label(match (&self.net.ssid, self.net.internet) {
            (Some(s), true) => format!("{s} · signal {}%", self.net.signal),
            (Some(s), false) => format!("{s} · no internet"),
            (None, true) => "Connected (wired)".to_string(),
            (None, false) => "Not connected".to_string(),
        });
        if ui.small_button("Wi-Fi networks…").clicked() { actions.push(Action::OpenUri("ms-settings:network-wifi")); }
        ui.add_space(10.0);

        ui.horizontal(|ui| {
            let mut on = self.bt.unwrap_or(false);
            ui.add_enabled_ui(self.bt.is_some(), |ui| { if ui.toggle_value(&mut on, "Bluetooth").changed() { actions.push(Action::SetBluetooth(on)); } });
            if ui.button("Airplane mode").clicked() { actions.push(Action::OpenUri("ms-settings:network-airplanemode")); }
            if ui.button("Hotspot").clicked() { actions.push(Action::OpenUri("ms-settings:network-mobilehotspot")); }
        });
    }

    // ----- actions -----
    fn handle(&mut self, a: Action, ctx: &Context, lay: &DockLayout) {
        match a {
            Action::Click(i) => {
                self.quick_open = false;
                let Some(it) = self.items.get(i) else { return };
                match it.windows.len() {
                    0 => { shell::launch(&it.path, &it.args); self.launching.insert(it.key.clone(), Instant::now()); }
                    1 => { let w = &it.windows[0]; if w.hwnd == self.snapshot.foreground && !w.minimized { shell::minimize(w.hwnd) } else { shell::activate(w.hwnd) } }
                    _ => {
                        // cycle: activate the window after the foreground one
                        let pos = it.windows.iter().position(|w| w.hwnd == self.snapshot.foreground);
                        let next = pos.map_or(0, |p| (p + 1) % it.windows.len());
                        shell::activate(it.windows[next].hwnd);
                    }
                }
            }
            Action::MiddleClick(i) => if let Some(it) = self.items.get(i) { shell::launch(&it.path, &it.args); self.launching.insert(it.key.clone(), Instant::now()); },
            Action::ContextItem(i) => self.item_menu(i),
            Action::ContextDock => self.dock_menu(ctx),
            Action::ToggleQuick => self.quick_open = !self.quick_open,
            Action::SetVolume(v) => { let _ = self.audio_tx.send(AudioCmd::SetLevel(v)); self.audio.level = v; }
            Action::ToggleMute => { let _ = self.audio_tx.send(AudioCmd::ToggleMute); }
            Action::SetBluetooth(on) => { let _ = self.radio_tx.send(RadioCmd::SetBluetooth(on)); }
            Action::OpenUri(u) => shell::open_uri(u),
            Action::Drag(i, pt) => {
                let Some(key) = self.items.get(i).map(|i| i.key.clone()) else { return };
                self.dragging = Some(key.clone());
                self.mag_x = pt.x;
                let Some(cur) = self.settings.pinned.iter().position(|p| key_of(&p.path) == key) else { return };
                let target = self.last_centers.iter().filter(|(k, c)| *k != key && *c < pt.x && self.settings.pinned.iter().any(|p| key_of(&p.path) == *k)).count();
                if target != cur { let p = self.settings.pinned.remove(cur); self.settings.pinned.insert(target.min(self.settings.pinned.len()), p); self.rebuild(); }
            }
            Action::DragEnd(i, pt) => {
                self.dragging = None;
                let key = self.items.get(i).map(|i| i.key.clone());
                if let Some(key) = key {
                    if pt.y < lay.panel.top() - self.settings.icon_size * 1.4 { self.settings.pinned.retain(|p| key_of(&p.path) != key); self.rebuild(); }
                }
                self.save();
            }
        }
    }

    fn item_menu(&mut self, i: usize) {
        let Some(it) = self.items.get(i) else { return };
        let (path, args, pinned, key, name) = (it.path.clone(), it.args.clone(), it.pinned, it.key.clone(), it.name.clone());
        let wins = it.windows.clone();
        let mut e: Vec<(String, ItemMenu)> = vec![];
        for w in wins.iter().take(8) { e.push((w.title.chars().take(52).collect(), ItemMenu::Activate(w.hwnd))); }
        if !wins.is_empty() { e.push(("-".into(), ItemMenu::None)); }
        e.push((if wins.is_empty() { "Open".into() } else { "New window".into() }, ItemMenu::Launch));
        e.push((if pinned { "Unpin from dock".into() } else { "Pin to dock".into() }, ItemMenu::TogglePin));
        e.push(("-".into(), ItemMenu::None));
        e.push(("Show in folder".into(), ItemMenu::ShowInFolder));
        e.push(("Properties".into(), ItemMenu::Properties));
        if !wins.is_empty() { e.push(("-".into(), ItemMenu::None)); e.push((if wins.len() > 1 { "Close all windows".into() } else { "Close window".into() }, ItemMenu::CloseAll)); }
        match menu::popup(self.hwnd, &e) {
            Some(ItemMenu::Activate(h)) => shell::activate(h),
            Some(ItemMenu::Launch) => { shell::launch(&path, &args); self.launching.insert(key, Instant::now()); }
            Some(ItemMenu::TogglePin) => {
                if pinned { self.settings.pinned.retain(|p| key_of(&p.path) != key); self.save(); self.rebuild(); } else { self.pin(name, path, args); }
            }
            Some(ItemMenu::ShowInFolder) => shell::show_in_folder(&path),
            Some(ItemMenu::Properties) => shell::properties(&path),
            Some(ItemMenu::CloseAll) => for w in &wins { shell::close(w.hwnd) },
            _ => {}
        }
    }

    fn dock_menu(&mut self, ctx: &Context) {
        let mut e: Vec<(String, DockMenu)> = vec![];
        e.push((if self.settings.mode == Mode::Floating { "Replace Windows taskbar (auto-hide it)".into() } else { "Back to floating dock (restore taskbar)".into() }, DockMenu::ToggleMode));
        e.push((if platform::autostart::is_enabled() { "✓ Start with Windows".into() } else { "Start with Windows".into() }, DockMenu::ToggleAutostart));
        if self.monitors.len() > 1 {
            for n in 0..self.monitors.len() { if n != self.settings.monitor { e.push((format!("Move dock to display {}", n + 1), DockMenu::MoveTo(n))); } }
        }
        if let Some(u) = &self.update { e.push(("-".into(), DockMenu::Quit)); e.push((format!("Install update {} and restart", u.version), DockMenu::Update)); }
        e.push(("-".into(), DockMenu::Quit));
        e.push(("Quit CleanDock".into(), DockMenu::Quit));
        match menu::popup(self.hwnd, &e) {
            Some(DockMenu::ToggleMode) => {
                if self.settings.mode == Mode::Floating { self.settings.mode = Mode::Replacement; platform::taskbar::hide(); }
                else { self.settings.mode = Mode::Floating; platform::taskbar::restore(); platform::appbar::unregister(); self.appbar_height = -1; }
                self.save();
            }
            Some(DockMenu::ToggleAutostart) => platform::autostart::set(!platform::autostart::is_enabled()),
            Some(DockMenu::MoveTo(n)) => { self.settings.monitor = n; self.save(); }
            Some(DockMenu::Update) => if let Some(u) = self.update.clone() {
                std::thread::spawn(move || match updater::apply(&u) { Ok(()) => std::process::exit(0), Err(e) => tracing::error!("update failed: {e}") });
            },
            Some(DockMenu::Quit) => ctx.send_viewport_cmd(ViewportCommand::Close),
            None => {}
        }
    }
}

impl eframe::App for DockApp {
    fn clear_color(&self, _: &Visuals) -> [f32; 4] { [0.0; 4] }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) { platform::appbar::unregister(); platform::taskbar::restore(); }

    fn update(&mut self, ctx: &Context, _f: &mut eframe::Frame) {
        let now = Instant::now();
        let dt = (now - self.last_frame).as_secs_f32().clamp(0.001, 0.05);
        self.last_frame = now;
        self.drain(ctx);
        for f in ctx.input(|i| i.raw.dropped_files.clone()) { if let Some(p) = f.path { self.pin_dropped(p); } }
        if self.monitors_at.elapsed() > Duration::from_secs(3) { self.monitors = platform::monitors::list(); self.monitors_at = now; }

        let ppp = ctx.pixels_per_point();
        let screen = ctx.screen_rect();
        let ptr = ctx.input(|i| i.pointer.hover_pos());

        // hover zone from the previous layout
        let lay0 = self.layout(screen, self.hover.v, self.mag_x);
        let zone = Rect::from_min_max(pos2(lay0.panel.left() - 30.0, lay0.panel.top() - self.head()), pos2(lay0.panel.right() + 30.0, lay0.panel.bottom() + 20.0));
        let in_zone = self.dragging.is_some() || ptr.map_or(false, |p| zone.contains(p));
        if let Some(p) = ptr { if in_zone && self.dragging.is_none() { self.mag_x = if self.hover.v < 0.05 { p.x } else { self.mag_x + (p.x - self.mag_x) * (1.0 - (-dt * 30.0).exp()) }; } }

        let mut moving = false;
        moving |= self.hover.step(if in_zone { 1.0 } else { 0.0 }, dt, 420.0, 1.0);
        moving |= self.quick.step(if self.quick_open { 1.0 } else { 0.0 }, dt, 360.0, 0.9);
        for it in &mut self.items { moving |= it.presence.step(if it.alive { 1.0 } else { 0.0 }, dt, 230.0, 0.62); }
        self.items.retain(|i| i.alive || i.presence.v > 0.01);
        if !self.launching.is_empty() { moving = true; self.launching.retain(|_, t| t.elapsed() < Duration::from_secs(8)); }
        // (icons are requested in rebuild())

        // placement (physical px) — SetWindowPos directly, so DPI mixes across monitors can't skew it
        let ws = self.win_size();
        let (wp, hp) = ((ws.x * ppp).round() as i32, (ws.y * ppp).round() as i32);
        let mon = self.monitors.get(self.settings.monitor).or(self.monitors.first()).copied();
        if let Some(m) = mon {
            let area = if self.settings.mode == Mode::Replacement { m.full } else { m.work };
            let x = area.left + ((area.right - area.left) - wp) / 2;
            let y = area.bottom - hp;
            if self.last_place != (x, y, wp, hp) { self.last_place = (x, y, wp, hp); appearance::place(self.hwnd, x, y, wp, hp); }
        }

        // Replacement mode: reserve space (documented AppBar) so maximized windows stop above the dock.
        if self.settings.mode == Mode::Replacement {
            platform::appbar::register(self.hwnd);
            if let Some(m) = mon {
                let h = ((self.panel_h() + BOTTOM + 8.0) * ppp).round() as i32;
                if h != self.appbar_height { self.appbar_height = h; platform::appbar::reserve_bottom(self.hwnd, m.full, h); }
            }
        }

        let lay = self.layout(screen, self.hover.v, self.mag_x);
        // Quick Settings: dismiss on outside click (inside our window here; other windows via the mouse hook)
        platform::clickaway::set_active(self.quick_open);
        if self.quick_open && ctx.input(|i| i.pointer.any_pressed()) {
            if let Some(p) = ptr { if !self.quick_rect(&lay).contains(p) && !lay.status.contains(p) { self.quick_open = false; } }
        }
        self.last_centers = self.items.iter().zip(&lay.items).map(|(it, l)| (it.key.clone(), l.rect.center().x)).collect();

        // blur only the panel; accept mouse only where something is visible
        let px = |v: f32, o: f32| ((v - o) * ppp).round() as i32;
        let pr = (px(lay.panel.left(), screen.left()), px(lay.panel.top(), screen.top()), px(lay.panel.right(), screen.left()), px(lay.panel.bottom(), screen.top()));
        if pr != self.last_blur { self.last_blur = pr; appearance::set_blur(self.hwnd, pr.0, pr.1, pr.2, pr.3, (22.0 * ppp) as i32); }
        let full = self.hover.v > 0.01 || self.quick_open || self.quick.v > 0.01 || self.dragging.is_some();
        let hit = if full { (0, 0, wp, hp) } else { pr };
        if hit != self.last_hit { self.last_hit = hit; appearance::set_hit_region(self.hwnd, hit.0, hit.1, hit.2, hit.3); }

        let mut actions: Vec<Action> = vec![];
        CentralPanel::default().frame(Frame::none()).show(ctx, |ui| self.draw(ui, &lay, &mut actions));
        for a in actions { self.handle(a, ctx, &lay); }

        if moving { ctx.request_repaint(); }
    }
}

// ---------- hand-drawn status glyphs (no icon fonts needed) ----------
fn arc(c: Pos2, r: f32, a0: f32, a1: f32) -> Vec<Pos2> {
    (0..=10).map(|i| { let a = a0 + (a1 - a0) * i as f32 / 10.0; c + vec2(a.cos(), a.sin()) * r }).collect()
}

fn draw_wifi(p: &Painter, c: Pos2, signal: u32, wifi: bool, internet: bool, fg: Color32) {
    let lit = if !wifi { 0 } else { ((signal as f32 / 100.0) * 3.0).ceil() as i32 };
    let (a0, a1) = (-std::f32::consts::PI * 0.80, -std::f32::consts::PI * 0.20);
    for (i, r) in [5.0f32, 9.5, 14.0].iter().enumerate() {
        let on = (i as i32) < lit.max(if wifi { 1 } else { 0 });
        p.add(PathShape::line(arc(c, *r, a0, a1), Stroke::new(2.0, fg.gamma_multiply(if on { 1.0 } else { 0.28 }))));
    }
    p.circle_filled(c, 1.8, fg.gamma_multiply(if wifi || internet { 1.0 } else { 0.4 }));
}

fn draw_volume(p: &Painter, c: Pos2, level: f32, muted: bool, fg: Color32) {
    let s = Stroke::new(1.6, fg);
    p.add(Shape::convex_polygon(vec![c + vec2(-9.0, -3.0), c + vec2(-5.0, -3.0), c + vec2(0.0, -8.0), c + vec2(0.0, 8.0), c + vec2(-5.0, 3.0), c + vec2(-9.0, 3.0)], fg, Stroke::NONE));
    if muted {
        p.line_segment([c + vec2(3.0, -4.0), c + vec2(10.0, 4.0)], s);
        p.line_segment([c + vec2(10.0, -4.0), c + vec2(3.0, 4.0)], s);
    } else {
        let waves = if level > 0.66 { 3 } else if level > 0.33 { 2 } else if level > 0.0 { 1 } else { 0 };
        for i in 0..waves { p.add(PathShape::line(arc(c + vec2(1.0, 0.0), 4.0 + i as f32 * 3.4, -0.9, 0.9), s)); }
    }
}

fn draw_battery(p: &Painter, c: Pos2, pct: Option<u8>, power: bool, fg: Color32) {
    let body = Rect::from_center_size(c, vec2(22.0, 11.0));
    p.rect_stroke(body, Rounding::same(2.5), Stroke::new(1.3, fg));
    p.rect_filled(Rect::from_center_size(pos2(body.right() + 2.0, c.y), vec2(2.2, 4.5)), Rounding::same(1.0), fg);
    if let Some(v) = pct {
        let f = (v as f32 / 100.0).clamp(0.0, 1.0);
        let col = if v <= 20 && !power { Color32::from_rgb(235, 80, 70) } else if power { Color32::from_rgb(70, 200, 110) } else { fg };
        p.rect_filled(Rect::from_min_size(body.min + vec2(2.0, 2.0), vec2((body.width() - 4.0) * f, body.height() - 4.0)), Rounding::same(1.2), col);
    }
    if power {
        p.add(PathShape::line(vec![c + vec2(1.5, -4.5), c + vec2(-2.5, 0.5), c + vec2(0.5, 0.5), c + vec2(-1.5, 4.5)], Stroke::new(1.5, if fg.r() > 128 { Color32::BLACK } else { Color32::WHITE })));
    }
}
