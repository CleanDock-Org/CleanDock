//! CleanDock's original, compact control center and preference editor.
use crate::{
    settings::{Mode, Settings, Theme},
    types::*,
    update_state::{Status as UpdateStatus, REPO},
};
use eframe::egui::*;
use std::{collections::HashMap, path::PathBuf};
use zeroize::{Zeroize, Zeroizing};

pub const WIDTH: f32 = 418.0;
pub const QUICK_HEIGHT: f32 = 392.0;
pub const SETTINGS_HEIGHT: f32 = 484.0;
pub const DETAIL_HEIGHT: f32 = 484.0;
pub const LAUNCHER_HEIGHT: f32 = 550.0;
pub const LAUNCHER_WIDTH: f32 = 500.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Page {
    #[default]
    Quick,
    Preferences,
    Launcher,
    Wifi,
    Bluetooth,
    Sound,
    Accessibility,
    Airplane,
    NightLight,
    Display,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SearchKind {
    #[default]
    All,
    Apps,
    Files,
}
#[derive(Default)]
pub struct PanelInput {
    pub search: String,
    pub search_kind: SearchKind,
    pub autofocus: bool,
    pub wifi_choice: Option<WifiNetwork>,
    pub password: Zeroizing<String>,
    pub auto_connect: bool,
    pub confirm_remove: Option<String>,
    pub confirm_forget: bool,
    pub scroll_to_wifi_choice: bool,
    pub scroll_to_bluetooth_choice: bool,
}
impl PanelInput {
    pub fn clear_sensitive(&mut self) {
        self.password.zeroize();
        self.wifi_choice = None;
        self.confirm_remove = None;
        self.confirm_forget = false;
        self.scroll_to_wifi_choice = false;
        self.scroll_to_bluetooth_choice = false;
    }
}

#[derive(Clone, Debug)]
pub enum Command {
    Volume(f32),
    Mute,
    Brightness(u8),
    Wifi(bool),
    Bluetooth(bool),
    View(Page),
    WifiScan,
    WifiConnect {
        network: WifiNetwork,
        password: Option<WifiPassword>,
        auto: bool,
    },
    WifiDisconnect(u128),
    WifiForget {
        interface: u128,
        profile: String,
    },
    BluetoothScan,
    BluetoothPair(String),
    BluetoothUnpair(String),
    Launch {
        target: PathBuf,
        args: String,
    },
    LauncherRefresh,
    SearchFiles {
        query: String,
        refresh: bool,
    },
    PinApp {
        name: String,
        target: PathBuf,
        args: String,
    },
    UnpinApp(PathBuf),
    ShowInFolder(PathBuf),
    RequestIcon(PathBuf),
    Uri(&'static str),
    Settings,
    Quick,
    Quit,
    Startup(bool),
    Apply(Settings),
    Refresh,
    CheckUpdates,
    InstallUpdate,
    CancelUpdate,
    Restore,
    Shortcut(&'static [u16]),
}

pub struct State<'a> {
    pub power: &'a PowerState,
    pub audio: &'a AudioState,
    pub net: &'a NetState,
    pub radios: &'a RadioSnapshot,
    pub brightness: Option<u8>,
    pub health: Option<u8>,
    pub notice: Option<&'a str>,
    pub light: bool,
}

#[derive(Clone, Copy)]
struct Palette {
    panel: Color32,
    tile: Color32,
    border: Color32,
    text: Color32,
    muted: Color32,
    accent: Color32,
    on_accent: Color32,
}
impl Palette {
    fn new(light: bool) -> Self {
        if light {
            Self {
                panel: Color32::from_rgb(246, 246, 247),
                tile: Color32::WHITE,
                border: Color32::from_rgb(218, 219, 222),
                text: Color32::from_rgb(29, 30, 34),
                muted: Color32::from_rgb(95, 98, 106),
                accent: Color32::from_rgb(30, 102, 183),
                on_accent: Color32::WHITE,
            }
        } else {
            Self {
                panel: Color32::from_rgb(27, 28, 31),
                tile: Color32::from_rgb(38, 39, 43),
                border: Color32::from_rgb(58, 60, 65),
                text: Color32::from_rgb(238, 239, 241),
                muted: Color32::from_rgb(165, 167, 174),
                accent: Color32::from_rgb(122, 178, 241),
                on_accent: Color32::from_rgb(18, 29, 45),
            }
        }
    }
}

fn style_widgets(ui: &mut Ui, p: Palette) {
    let visuals = ui.visuals_mut();
    visuals.override_text_color = Some(p.text);
    visuals.selection.bg_fill = p.accent;
    visuals.selection.stroke = Stroke::new(1.0_f32, p.on_accent);
    visuals.slider_trailing_fill = true;
    visuals.widgets.inactive.bg_fill = p.tile;
    visuals.widgets.inactive.weak_bg_fill = p.tile;
    visuals.widgets.inactive.rounding = Rounding::same(6.0);
    visuals.widgets.hovered.bg_fill = p.border;
    visuals.widgets.hovered.weak_bg_fill = p.border;
    visuals.widgets.hovered.rounding = Rounding::same(6.0);
    visuals.widgets.active.bg_fill = p.accent;
    visuals.widgets.active.weak_bg_fill = p.accent;
    visuals.widgets.active.rounding = Rounding::same(6.0);
    visuals.widgets.active.fg_stroke.color = p.on_accent;
    visuals.window_fill = p.panel;
    visuals.extreme_bg_color = p.tile;
}
fn text(p: &Painter, at: Pos2, align: Align2, value: &str, size: f32, color: Color32) {
    p.text(at, align, value, FontId::proportional(size), color);
}

fn trim(value: &str, n: usize) -> String {
    let mut chars = value.chars();
    let mut s: String = chars.by_ref().take(n).collect();
    if chars.next().is_some() {
        s.push('…');
    }
    s
}

fn glyph(p: &Painter, c: Pos2, icon: &str, color: Color32) {
    let s = Stroke::new(1.7_f32, color);
    let line = |a: Vec2, b: Vec2| {
        p.line_segment([c + a, c + b], s);
    };
    match icon {
        "wifi" => {
            for r in [5.0, 9.0, 13.0] {
                let pts = (0..=12)
                    .map(|i| {
                        let a = -2.45 + (1.76 * i as f32 / 12.0);
                        c + vec2(a.cos() * r, a.sin() * r + 5.0)
                    })
                    .collect();
                p.add(Shape::line(pts, s));
            }
            p.circle_filled(c + vec2(0.0, 5.0), 1.6, color);
        }
        "bt" => {
            let pts = [
                vec2(-6.0, -6.0),
                vec2(5.0, 5.0),
                vec2(0.0, 10.0),
                vec2(0.0, -10.0),
                vec2(5.0, -5.0),
                vec2(-6.0, 6.0),
            ];
            p.add(Shape::line(pts.into_iter().map(|v| c + v).collect(), s));
        }
        "sun" => {
            p.circle_stroke(c, 4.5, s);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::TAU / 8.0;
                let d = vec2(a.cos(), a.sin());
                line(d * 7.0, d * 10.5);
            }
        }
        "volume" | "mute" => {
            let pts = [
                vec2(-10.0, -3.0),
                vec2(-6.0, -3.0),
                vec2(-1.0, -8.0),
                vec2(-1.0, 8.0),
                vec2(-6.0, 3.0),
                vec2(-10.0, 3.0),
            ];
            p.add(Shape::convex_polygon(
                pts.into_iter().map(|v| c + v).collect(),
                color,
                Stroke::NONE,
            ));
            if icon == "mute" {
                line(vec2(3.0, -4.0), vec2(9.0, 4.0));
                line(vec2(9.0, -4.0), vec2(3.0, 4.0));
            } else {
                for r in [5.0, 9.0] {
                    p.add(Shape::line(
                        (0..=8)
                            .map(|i| {
                                let a = -0.85 + 1.7 * i as f32 / 8.0;
                                c + vec2(r * a.cos(), r * a.sin())
                            })
                            .collect(),
                        s,
                    ));
                }
            }
        }
        "plane" => {
            line(vec2(0.0, -10.0), vec2(0.0, 10.0));
            line(vec2(0.0, -3.0), vec2(-10.0, 4.0));
            line(vec2(0.0, -3.0), vec2(10.0, 4.0));
            line(vec2(0.0, 7.0), vec2(-4.0, 10.0));
            line(vec2(0.0, 7.0), vec2(4.0, 10.0));
        }
        "access" => {
            p.circle_filled(c + vec2(0.0, -8.0), 2.5, color);
            line(vec2(-8.0, -2.0), vec2(8.0, -2.0));
            line(vec2(0.0, -2.0), vec2(0.0, 3.0));
            line(vec2(0.0, 3.0), vec2(-5.0, 10.0));
            line(vec2(0.0, 3.0), vec2(5.0, 10.0));
        }
        "moon" => {
            p.add(Shape::line(
                (0..=18)
                    .map(|i| {
                        let a = 0.25 + 4.9 * i as f32 / 18.0;
                        c + vec2(9.0 * a.cos(), 9.0 * a.sin())
                    })
                    .collect(),
                s,
            ));
            line(vec2(4.0, -8.0), vec2(0.0, 1.0));
            line(vec2(0.0, 1.0), vec2(8.0, 3.0));
        }
        "gear" => {
            p.circle_stroke(c, 6.3, s);
            p.circle_stroke(c, 2.5, s);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::TAU / 8.0;
                let d = vec2(a.cos(), a.sin());
                line(d * 6.0, d * 9.0);
            }
        }
        "battery" => {
            p.rect_stroke(Rect::from_center_size(c, vec2(23.0, 12.0)), 3.0, s);
            p.rect_filled(
                Rect::from_center_size(c + vec2(13.0, 0.0), vec2(2.0, 5.0)),
                1.0,
                color,
            );
        }
        "captions" => {
            p.rect_stroke(Rect::from_center_size(c, vec2(22.0, 16.0)), 3.0, s);
            text(p, c, Align2::CENTER_CENTER, "CC", 9.0, color);
        }
        _ => {
            line(vec2(-3.0, -5.0), vec2(3.0, 0.0));
            line(vec2(3.0, 0.0), vec2(-3.0, 5.0));
        }
    }
}

/// Return a factual battery status. Unknown and absent are distinct.
pub fn battery_label(b: &PowerState) -> (String, String) {
    if b.battery_present == Some(false) {
        return ("AC power".into(), "No battery detected".into());
    }
    let headline = b
        .percent
        .map(|n| format!("{n}%"))
        .unwrap_or_else(|| "Battery status".into());
    let detail = if b.ac_online && b.percent == Some(100) {
        "Fully charged".into()
    } else if b.charging {
        "Charging".into()
    } else if b.ac_online && b.charging_known {
        "Plugged in · not charging".into()
    } else if b.ac_online {
        "Plugged in · charge state unknown".into()
    } else if let Some(t) = b.secs_remaining {
        format!("{}h {:02}m remaining", t / 3600, (t % 3600) / 60)
    } else if b.battery_present == Some(true) && b.ac_known {
        "On battery".into()
    } else {
        "Waiting for Windows power data".into()
    };
    (headline, detail)
}

fn tile(
    ui: &mut Ui,
    rect: Rect,
    palette: Palette,
    id: &str,
    icon: &str,
    name: &str,
    subtitle: &str,
    active: bool,
    main: Command,
    details: Option<Command>,
    out: &mut Vec<Command>,
) {
    let main_rect = if details.is_some() {
        Rect::from_min_max(rect.min, pos2(rect.right() - 34.0, rect.bottom()))
    } else {
        rect
    };
    let response = ui.interact(main_rect, Id::new(("control-tile", id)), Sense::click());
    let p = ui.painter();
    let fill = if response.hovered() {
        palette.tile.gamma_multiply(0.90)
    } else {
        palette.tile
    };
    p.rect_filled(rect, 7.0, fill);
    let c = pos2(rect.left() + 25.0, rect.center().y);
    p.circle_filled(c, 15.0, if active { palette.accent } else { palette.tile });
    glyph(
        p,
        c,
        icon,
        if active {
            palette.on_accent
        } else {
            palette.text
        },
    );
    let labels = Rect::from_min_max(
        pos2(rect.left() + 49., rect.top()),
        pos2(main_rect.right() - 4., rect.bottom()),
    );
    fitted(p, line_rect(labels, -7.), name, 13., palette.text);
    fitted(p, line_rect(labels, 10.), subtitle, 10.5, palette.muted);
    if response.clicked() {
        out.push(main);
    }
    response.on_hover_text(format!("{name} · {subtitle}"));
    if let Some(cmd) = details {
        let r = Rect::from_min_max(pos2(rect.right() - 34.0, rect.top()), rect.max);
        let response = ui.interact(r, Id::new(("control-detail", id)), Sense::click());
        let p = ui.painter();
        p.line_segment(
            [
                pos2(r.left(), r.top() + 14.0),
                pos2(r.left(), r.bottom() - 14.0),
            ],
            Stroke::new(1.0_f32, palette.border),
        );
        glyph(
            p,
            r.center(),
            "chevron",
            if response.hovered() {
                palette.accent
            } else {
                palette.muted
            },
        );
        if response.clicked() {
            out.push(cmd);
        }
    }
}

fn tiny_button(ui: &mut Ui, rect: Rect, p: Palette, id: &str, icon: &str, tip: &str) -> bool {
    let res = ui.interact(rect, Id::new(id), Sense::click());
    ui.painter()
        .rect_filled(rect, 9.0, if res.hovered() { p.tile } else { p.panel });
    glyph(ui.painter(), rect.center(), icon, p.text);
    let clicked = res.clicked();
    res.on_hover_text(tip);
    clicked
}

pub fn quick(ui: &mut Ui, rect: Rect, state: State<'_>, out: &mut Vec<Command>) {
    if rect.height() < QUICK_HEIGHT - 1. {
        let p = Palette::new(state.light);
        ui.painter().rect_filled(rect, 11., p.panel);
        ui.painter()
            .rect_stroke(rect, 11., Stroke::new(1_f32, p.border));
        let bounds = rect.shrink(4.);
        let mut body = sub_ui(ui, bounds);
        ScrollArea::vertical()
            .id_salt("quick-small")
            .max_height(bounds.height())
            .auto_shrink([false, false])
            .show(&mut body, |ui| {
                let (r, _) = ui
                    .allocate_exact_size(vec2(ui.available_width(), QUICK_HEIGHT), Sense::hover());
                let mut content = sub_ui(ui, r);
                quick_content(&mut content, r, state, out);
            });
    } else {
        quick_content(ui, rect, state, out);
    }
}
fn quick_content(ui: &mut Ui, rect: Rect, state: State<'_>, out: &mut Vec<Command>) {
    let p = Palette::new(state.light);
    let density = (rect.height() / QUICK_HEIGHT).clamp(0.72, 1.0);
    style_widgets(ui, p);
    ui.painter().rect_filled(rect, 11.0, p.panel);
    ui.painter()
        .rect_stroke(rect, 11.0, Stroke::new(1.0_f32, p.border));
    let x = rect.left() + 16.0;
    let w = rect.width() - 32.0;
    let y = rect.top() + 16.0 * density;
    text(
        ui.painter(),
        pos2(x, y + 10.0),
        Align2::LEFT_CENTER,
        "Control center",
        18.0,
        p.text,
    );
    let gear = Rect::from_min_size(pos2(rect.right() - 50.0, y - 3.0), vec2(34.0, 30.0));
    if tiny_button(ui, gear, p, "app-settings", "gear", "CleanDock settings") {
        out.push(Command::Settings);
    }
    let tile_w = (w - 8.0) / 2.0;
    let tr = |col: usize, row: usize| {
        Rect::from_min_size(
            pos2(
                x + col as f32 * (tile_w + 8.0),
                y + (39.0 + row as f32 * 64.0) * density,
            ),
            vec2(tile_w, 56.0 * density),
        )
    };
    let wifi_name = state.net.ssid.as_deref().unwrap_or("Wi-Fi");
    let wifi_sub = if state.net.ssid.is_some() {
        format!("{}% signal", state.net.signal)
    } else if state.radios.wifi == Some(false) {
        "Off".into()
    } else if state.net.internet {
        "Internet available".into()
    } else if state.radios.wifi == Some(true) {
        "On".into()
    } else {
        "Windows settings".into()
    };
    let wifi = state
        .radios
        .wifi
        .map(|on| Command::Wifi(!on))
        .unwrap_or(Command::View(Page::Wifi));
    tile(
        ui,
        tr(0, 0),
        p,
        "wifi",
        "wifi",
        wifi_name,
        &wifi_sub,
        state.radios.wifi == Some(true) || state.net.ssid.is_some(),
        wifi,
        Some(Command::View(Page::Wifi)),
        out,
    );
    let bt_name = state
        .radios
        .connected
        .first()
        .map(String::as_str)
        .unwrap_or("Bluetooth");
    let bt_sub = if state.radios.connected.len() > 1 {
        format!("{} connected", state.radios.connected.len())
    } else if !state.radios.connected.is_empty() {
        "Connected".into()
    } else {
        match state.radios.bluetooth {
            Some(true) => "On",
            Some(false) => "Off",
            None => "Windows settings",
        }
        .into()
    };
    let bt = state
        .radios
        .bluetooth
        .map(|on| Command::Bluetooth(!on))
        .unwrap_or(Command::View(Page::Bluetooth));
    tile(
        ui,
        tr(1, 0),
        p,
        "bt",
        "bt",
        bt_name,
        &bt_sub,
        state.radios.bluetooth == Some(true),
        bt,
        Some(Command::View(Page::Bluetooth)),
        out,
    );
    tile(
        ui,
        tr(0, 1),
        p,
        "plane",
        "plane",
        "Airplane mode",
        "Options",
        false,
        Command::View(Page::Airplane),
        None,
        out,
    );
    tile(
        ui,
        tr(1, 1),
        p,
        "access",
        "access",
        "Accessibility",
        "Options",
        false,
        Command::View(Page::Accessibility),
        None,
        out,
    );
    tile(
        ui,
        tr(0, 2),
        p,
        "night",
        "moon",
        "Night light",
        "Options",
        false,
        Command::View(Page::NightLight),
        None,
        out,
    );
    tile(
        ui,
        tr(1, 2),
        p,
        "captions",
        "captions",
        "Live captions",
        "Windows shortcut",
        false,
        Command::Shortcut(&[0x5b, 0x11, 0x4c]),
        None,
        out,
    );
    let sy = y + 239.0 * density;
    let slider_rect = |row: usize| {
        Rect::from_min_size(
            pos2(x + 34.0, sy + row as f32 * 39.0 * density),
            vec2(w - 100.0, 25.0 * density),
        )
    };
    ui.spacing_mut().slider_width = w - 116.0;
    glyph(ui.painter(), pos2(x + 13.0, sy + 12.0), "sun", p.text);
    if let Some(value) = state.brightness {
        let mut n = value;
        if ui
            .put(
                slider_rect(0),
                Slider::new(&mut n, 0..=100).show_value(false),
            )
            .changed()
        {
            out.push(Command::Brightness(n));
        }
        text(
            ui.painter(),
            pos2(x + w - 33.0, sy + 12.0),
            Align2::RIGHT_CENTER,
            &format!("{n}%"),
            12.0,
            p.muted,
        );
    } else {
        ui.put(
            slider_rect(0),
            Label::new(
                RichText::new("Display brightness · open settings")
                    .size(11.5)
                    .color(p.muted),
            ),
        );
    }
    if tiny_button(
        ui,
        Rect::from_min_size(pos2(x + w - 27.0, sy - 1.0), vec2(27.0, 27.0)),
        p,
        "display-details",
        "chevron",
        "Windows display settings",
    ) {
        out.push(Command::View(Page::Display));
    }
    let s2 = sy + 39.0 * density;
    if tiny_button(
        ui,
        Rect::from_min_size(pos2(x, s2 - 1.0), vec2(27.0, 27.0)),
        p,
        "mute",
        if state.audio.muted { "mute" } else { "volume" },
        "Mute / unmute",
    ) && state.audio.available
    {
        out.push(Command::Mute);
    }
    if state.audio.available {
        let mut n = (state.audio.level * 100.0).round().clamp(0.0, 100.0) as u8;
        if ui
            .put(
                slider_rect(1),
                Slider::new(&mut n, 0..=100).show_value(false),
            )
            .changed()
        {
            out.push(Command::Volume(n as f32 / 100.0));
        }
        text(
            ui.painter(),
            pos2(x + w - 33.0, s2 + 12.0),
            Align2::RIGHT_CENTER,
            &format!("{n}%"),
            12.0,
            p.muted,
        );
    } else {
        ui.put(
            slider_rect(1),
            Label::new(
                RichText::new("Audio output unavailable")
                    .size(11.5)
                    .color(p.muted),
            ),
        );
    }
    if tiny_button(
        ui,
        Rect::from_min_size(pos2(x + w - 27.0, s2 - 1.0), vec2(27.0, 27.0)),
        p,
        "sound-details",
        "chevron",
        "Choose Windows audio output",
    ) {
        out.push(Command::View(Page::Sound));
    }
    if state.audio.available {
        text(
            ui.painter(),
            pos2(x + 35.0, s2 + 29.0 * density),
            Align2::LEFT_CENTER,
            &trim(&state.audio.device, 45),
            10.5,
            p.muted,
        );
    }
    let foot = rect.bottom() - 52.0 * density;
    ui.painter().line_segment(
        [pos2(x, foot), pos2(x + w, foot)],
        Stroke::new(1.0_f32, p.border),
    );
    let (head, detail) = battery_label(state.power);
    glyph(
        ui.painter(),
        pos2(x + 15.0, foot + 24.0 * density),
        "battery",
        if state.power.charging {
            p.accent
        } else {
            p.text
        },
    );
    let bc = pos2(x + 15.0, foot + 24.0 * density);
    if let Some(percent) = state.power.percent {
        let col = if percent <= 20 && !state.power.ac_online {
            Color32::from_rgb(245, 107, 99)
        } else if state.power.charging || (state.power.ac_online && percent == 100) {
            p.accent
        } else {
            p.text
        };
        ui.painter().rect_filled(
            Rect::from_min_size(
                bc + vec2(-9.5, -4.0),
                vec2(19.0 * percent as f32 / 100.0, 8.0),
            ),
            1.0,
            col,
        );
        if state.power.charging {
            ui.painter().add(Shape::line(
                vec![
                    bc + vec2(1.0, -4.0),
                    bc + vec2(-2.0, 0.7),
                    bc + vec2(1.3, 0.7),
                    bc + vec2(-0.9, 4.0),
                ],
                Stroke::new(1.4_f32, p.on_accent),
            ));
        }
    }
    text(
        ui.painter(),
        pos2(x + 37.0, foot + 15.0 * density),
        Align2::LEFT_CENTER,
        &head,
        14.0,
        p.text,
    );
    let detail = if state.power.battery_saver {
        format!("{detail} · saver on")
    } else {
        detail
    };
    let detail = if let Some(h) = state.health {
        format!("{detail} · health {h}%")
    } else {
        detail
    };
    text(
        ui.painter(),
        pos2(x + 37.0, foot + 33.0 * density),
        Align2::LEFT_CENTER,
        &trim(&detail, 35),
        10.5,
        p.muted,
    );
    let settings_rect = Rect::from_min_size(
        pos2(x + w - 110.0, foot + 9.0 * density),
        vec2(110.0, 30.0 * density),
    );
    if ui
        .put(
            settings_rect,
            Button::new(RichText::new("Windows settings").size(11.5)).fill(p.tile),
        )
        .clicked()
    {
        out.push(Command::Uri("ms-settings:"));
    }
    let battery_rect = Rect::from_min_max(pos2(x, foot), pos2(x + w - 112.0, rect.bottom()));
    ui.interact(battery_rect, Id::new("battery-details"), Sense::hover())
        .on_hover_text(format!("{head}\n{detail}"));
    if let Some(notice) = state.notice {
        // Replace the heading temporarily with a compact, visible feedback line; full message on hover.
        let notice_rect = Rect::from_min_size(pos2(x, y - 3.0), vec2(w - 36.0, 30.0));
        ui.painter().rect_filled(notice_rect, 8.0, p.tile);
        text(
            ui.painter(),
            notice_rect.left_center() + vec2(7.0, 0.0),
            Align2::LEFT_CENTER,
            &trim(notice, 42),
            11.0,
            p.text,
        );
        ui.interact(notice_rect, Id::new("notice"), Sense::hover())
            .on_hover_text(notice);
    }
}

fn updates_ui(
    ui: &mut Ui,
    p: Palette,
    settings: &mut Settings,
    update: &UpdateStatus,
    out: &mut Vec<Command>,
) {
    ui.label(
        RichText::new("Software updates")
            .size(17.)
            .strong()
            .color(p.text),
    );
    ui.label(
        RichText::new(format!("Installed version {}", env!("CARGO_PKG_VERSION"))).color(p.muted),
    );
    ui.checkbox(
        &mut settings.auto_check_updates,
        "Automatically check for updates",
    );
    ui.separator();
    match update {
        UpdateStatus::Idle => {
            ui.label("Check GitHub for the latest stable release.");
        }
        UpdateStatus::Unconfigured => {
            ui.label("Updates are not configured for this local build. Set the GitHub repository when building.");
        }
        UpdateStatus::Checking => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Checking GitHub…");
            });
        }
        UpdateStatus::Current => {
            ui.label(RichText::new("You're up to date").strong());
        }
        UpdateStatus::Available(release) => {
            ui.label(
                RichText::new(format!("Version {} is available", release.version))
                    .strong()
                    .color(p.accent),
            );
            ui.label(format!(
                "{:.1} MB · Windows installer",
                release.setup_size as f64 / 1_048_576.
            ));
            if ui.button("Download & install").clicked() {
                out.push(Command::InstallUpdate);
            }
            ui.label(RichText::new("The installer will open for your confirmation and close CleanDock safely. Your pins and settings are kept.").small().color(p.muted));
        }
        UpdateStatus::Downloading {
            release,
            received,
            total,
        } => {
            ui.label(format!("Downloading version {}", release.version));
            ui.add(ProgressBar::new(update.progress().unwrap_or(0.)).show_percentage());
            ui.label(format!(
                "{:.1} / {:.1} MB",
                *received as f64 / 1_048_576.,
                *total as f64 / 1_048_576.
            ));
            if ui.button("Cancel download").clicked() {
                out.push(Command::CancelUpdate);
            }
        }
        UpdateStatus::Cancelling => {
            ui.label("Cancelling download…");
        }
        UpdateStatus::InstallerOpen => {
            ui.label("Installer open. Follow the setup instructions to finish.");
        }
        UpdateStatus::Finished(message) | UpdateStatus::Failed(message) => {
            ui.label(message);
        }
    }
    ui.add_space(6.);
    if ui
        .add_enabled(
            !update.busy() && !REPO.is_empty(),
            Button::new("Check for updates"),
        )
        .clicked()
    {
        out.push(Command::CheckUpdates);
    }
    if !REPO.is_empty() {
        ui.hyperlink_to(
            "View GitHub releases",
            format!("https://github.com/{REPO}/releases"),
        );
    }
    if ui.button("Manage installed apps").clicked() {
        out.push(Command::Uri("ms-settings:appsfeatures"));
    }
    ui.label(
        RichText::new("Downloads are checked against the release SHA-256 before setup opens.")
            .small()
            .color(p.muted),
    );
}

pub fn preferences(
    ui: &mut Ui,
    rect: Rect,
    settings: &Settings,
    light: bool,
    monitors: usize,
    startup: bool,
    notice: Option<&str>,
    update: &UpdateStatus,
    out: &mut Vec<Command>,
) {
    let p = Palette::new(light);
    ui.painter().rect_filled(rect, 11.0, p.panel);
    ui.painter()
        .rect_stroke(rect, 11.0, Stroke::new(1.0_f32, p.border));
    let mut next = settings.clone();
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(rect.shrink(17.0))
            .layout(Layout::top_down(Align::Min)),
    );
    child.set_clip_rect(ui.clip_rect().intersect(rect.shrink(10.0)));
    style_widgets(&mut child, p);
    child.spacing_mut().item_spacing = vec2(7.0, 8.0);
    child.spacing_mut().button_padding = vec2(9.0, 5.0);
    child.horizontal(|ui| {
        if ui.button("‹ Back").clicked() {
            out.push(Command::Quick);
        }
        ui.label(RichText::new("CleanDock settings").size(20.0).color(p.text));
    });
    child.add_space(2.0);
    let tab_id = Id::new("cleandock_settings_tab");
    let mut tab = child
        .ctx()
        .data_mut(|d| d.get_temp::<usize>(tab_id).unwrap_or(0));
    let tab_w = (child.available_width() - 14.0) / 3.0;
    child.horizontal(|ui| {
        for (i, label) in ["System", "Appearance", "Updates"].into_iter().enumerate() {
            let chosen = tab == i;
            let button =
                Button::new(RichText::new(label).color(if chosen { p.on_accent } else { p.text }))
                    .fill(if chosen { p.accent } else { p.tile });
            if ui.add_sized([tab_w, 32.0], button).clicked() {
                tab = i;
            }
        }
    });
    child.ctx().data_mut(|d| d.insert_temp(tab_id, tab));
    child.add_space(3.0);
    let height = (rect.bottom() - child.cursor().top() - 38.0).max(45.0);
    ScrollArea::vertical().id_salt(("preferences-scroll",tab)).max_height(height).auto_shrink([false,false]).show(&mut child,|ui|{
        ui.set_min_width(ui.available_width());
        if let Some(s)=notice{ui.label(RichText::new(s).small().color(p.accent));}
        if tab==0{
            ui.label(RichText::new("Taskbar integration").strong().size(15.0).color(p.accent));
            ui.radio_value(&mut next.mode,Mode::Floating,"Floating · keep the Windows taskbar");
            ui.radio_value(&mut next.mode,Mode::Replacement,"Replacement · hide Windows taskbar");
            ui.label(RichText::new("The visibility guard hides the native taskbar at the screen edge. Restore taskbar returns Windows to normal.").size(12.0).color(p.muted));
            ui.add_enabled_ui(next.mode==Mode::Replacement,|ui|{
                ui.checkbox(&mut next.hide_native_taskbar,"Prevent native taskbar edge reveal");
                ui.checkbox(&mut next.reserve_space,"Reserve bottom strip (leaves wallpaper around dock)");
                ui.checkbox(&mut next.remap_windows_key,"Windows key opens CleanDock launcher");
            });
            ui.horizontal(|ui|{
                if ui.button("Windows taskbar settings").clicked(){out.push(Command::Uri("ms-settings:taskbar"));}
                if ui.button("Restore taskbar").clicked(){out.push(Command::Restore);}
            });
            ui.separator();
            ui.label(RichText::new("Startup & permissions").strong().size(15.0).color(p.accent));
            let mut startup=startup;
            if ui.checkbox(&mut startup,"Launch when I sign in").changed(){out.push(Command::Startup(startup));}
            ui.label(RichText::new("Runs without admin rights. Radio access is requested on demand; app-menu administrator launches elevate only the selected app.").size(12.0).color(p.muted));
            ui.horizontal(|ui|{
                if ui.button("Refresh system status").clicked(){out.push(Command::Refresh);}
                if ui.button("Quit CleanDock").clicked(){out.push(Command::Quit);}
            });
        }else if tab==2{
            updates_ui(ui, p, &mut next, update, out);
        }else{
            ui.label(RichText::new("Appearance & layout").strong().size(15.0).color(p.accent));
            ui.horizontal(|ui|{
                ui.label("Theme");
                ComboBox::from_id_salt("theme_pref").selected_text(match next.theme{Theme::System=>"Follow Windows",Theme::Light=>"Light",Theme::Dark=>"Dark"}).show_ui(ui,|ui|{
                    ui.selectable_value(&mut next.theme,Theme::System,"Follow Windows");
                    ui.selectable_value(&mut next.theme,Theme::Light,"Light");
                    ui.selectable_value(&mut next.theme,Theme::Dark,"Dark");
                });
            });
            ui.spacing_mut().slider_width=155.0;
            ui.add(Slider::new(&mut next.icon_size,28.0..=80.0).integer().text("Icon size"));
            ui.add(Slider::new(&mut next.magnification,1.0..=1.8).step_by(0.05).max_decimals(2).text("Hover zoom"));
            ui.add(Slider::new(&mut next.opacity,60..=100).suffix("%").text("Dock opacity"));
            ui.checkbox(&mut next.animations,"Smooth animations");
            ui.checkbox(&mut next.compact_rendering,"Compact rendering (recommended)").on_hover_text("Reduces GPU work by rendering only the dock and open panel. Disable for full-monitor compatibility.");
            ui.checkbox(&mut next.show_running,"Show unpinned running apps");
            ui.checkbox(&mut next.show_tooltips,"App name tooltips");
            ui.checkbox(&mut next.show_clock,"Show clock");
            ui.horizontal(|ui|{
                ui.label("Display");
                ComboBox::from_id_salt("display_pref").selected_text(format!("Display {}",next.monitor+1)).show_ui(ui,|ui|{
                    for n in 0..monitors.max(1){ui.selectable_value(&mut next.monitor,n,format!("Display {}{}",n+1,if n==0{" (primary)"}else{""}));}
                });
            });
            if ui.button("Reset dock position").clicked(){next.dock_x=0.5;next.dock_y=1.;}
            if ui.button("Reset appearance").clicked(){
                let default=Settings::default();
                next.theme=default.theme;next.icon_size=default.icon_size;next.magnification=default.magnification;
                next.opacity=default.opacity;next.animations=default.animations;next.compact_rendering=default.compact_rendering;next.show_running=default.show_running;
                next.show_tooltips=default.show_tooltips;next.show_clock=default.show_clock;
            }
        }
    });
    if next != *settings {
        out.push(Command::Apply(next));
    }
    child.add_space(6.0);
    child.label(
        RichText::new("Changes save automatically")
            .size(11.0)
            .color(p.muted),
    );
}

/// Shared flat shell for the launcher and drill-down panels.
fn panel(ui: &mut Ui, rect: Rect, light: bool) -> (Ui, Palette) {
    let p = Palette::new(light);
    ui.painter().rect_filled(rect, 11.0, p.panel);
    ui.painter()
        .rect_stroke(rect, 11.0, Stroke::new(1.0_f32, p.border));
    let mut inner = ui.new_child(
        UiBuilder::new()
            .max_rect(rect.shrink(16.0))
            .layout(Layout::top_down(Align::Min)),
    );
    inner.set_clip_rect(ui.clip_rect().intersect(rect.shrink(5.0)));
    style_widgets(&mut inner, p);
    inner.spacing_mut().item_spacing = vec2(8.0, 8.0);
    inner.spacing_mut().button_padding = vec2(10.0, 6.0);
    (inner, p)
}
fn header(ui: &mut Ui, p: Palette, title: &str, out: &mut Vec<Command>) {
    ui.horizontal(|ui| {
        if ui
            .add_sized([33.0, 31.0], Button::new("‹"))
            .on_hover_text("Back to Control center")
            .clicked()
        {
            out.push(Command::Quick);
        }
        ui.label(RichText::new(title).size(19.0).strong().color(p.text));
    });
}
fn msg(ui: &mut Ui, p: Palette, message: &str) {
    ui.label(RichText::new(message).size(12.0).color(p.muted));
}
fn section(ui: &mut Ui, p: Palette, text: &str) {
    ui.label(RichText::new(text).size(13.0).strong().color(p.text));
}
fn toggle(
    ui: &mut Ui,
    state: Option<bool>,
    label: &str,
    make: impl FnOnce(bool) -> Command,
    out: &mut Vec<Command>,
) {
    let mut on = state.unwrap_or(false);
    if ui
        .add_enabled(state.is_some(), Checkbox::new(&mut on, label))
        .changed()
    {
        out.push(make(on));
    }
    if state.is_none() {
        ui.label(RichText::new("Radio status unavailable").small());
    }
}
// Allocate a fixed scroll viewport once; never let its rows or status text
// expand the native flyout. The footer is rendered in a separate clipped child.
fn sub_ui(ui: &mut Ui, rect: Rect) -> Ui {
    let clip = ui.clip_rect().intersect(rect);
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::top_down(Align::Min)),
    );
    child.set_clip_rect(clip);
    child
}
fn scroll_body(
    ui: &mut Ui,
    bounds: Rect,
    footer_h: f32,
    id: &'static str,
    contents: impl FnOnce(&mut Ui),
) -> Ui {
    let top = ui.cursor().top().min(bounds.bottom());
    let foot_top = (bounds.bottom() - footer_h).max(top);
    let body = Rect::from_min_max(pos2(bounds.left(), top), pos2(bounds.right(), foot_top));
    if body.height() > 0.0 {
        let mut body_ui = sub_ui(ui, body);
        ScrollArea::vertical()
            .id_salt(id)
            .max_height(body.height())
            .auto_shrink([false, false])
            .show(&mut body_ui, |ui| {
                ui.set_min_width(ui.available_width());
                contents(ui);
            });
    }
    sub_ui(
        ui,
        Rect::from_min_max(pos2(bounds.left(), foot_top), bounds.max),
    )
}
fn fitted(p: &Painter, rect: Rect, value: &str, size: f32, color: Color32) {
    if !rect.is_positive() {
        return;
    }
    let painter = p.with_clip_rect(p.clip_rect().intersect(rect));
    let font = FontId::proportional(size);
    let mut chars: Vec<_> = value.chars().take(160).collect();
    let mut shown: String = chars.iter().collect();
    let mut galley = painter.layout_no_wrap(shown.clone(), font.clone(), color);
    if galley.size().x > rect.width() {
        while !chars.is_empty() && galley.size().x > rect.width() {
            chars.pop();
            shown = chars.iter().collect::<String>() + "…";
            galley = painter.layout_no_wrap(shown.clone(), font.clone(), color);
        }
    }
    painter.galley(
        pos2(rect.left(), rect.center().y - galley.size().y / 2.0),
        galley,
        color,
    );
}
// Stable per-row visible bounds. Do not replace a ScrollArea's clip rectangle.
fn row_rects(ui: &mut Ui, height: f32, action_w: f32) -> Option<(Rect, Rect, Rect)> {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width().max(1.), height), Sense::hover());
    if !ui.is_rect_visible(r) {
        return None;
    }
    let action_w = action_w.min((r.width() * 0.4).max(32.));
    let btn = Rect::from_center_size(
        pos2(r.right() - action_w / 2. - 3., r.center().y),
        vec2(action_w, 28.),
    );
    let label = Rect::from_min_max(
        pos2(r.left() + 36., r.top()),
        pos2((btn.left() - 5.).max(r.left() + 36.), r.bottom()),
    );
    Some((r, label, btn))
}
fn line_rect(r: Rect, offset: f32) -> Rect {
    Rect::from_center_size(
        pos2(r.center().x, r.center().y + offset),
        vec2(r.width(), 18.),
    )
}
fn scan_status(ui: &mut Ui, p: Palette, busy: bool, message: Option<&str>, default: &str) {
    if busy || message.is_some() {
        ui.horizontal_top(|ui| {
            if busy {
                ui.spinner();
            }
            ui.add(
                Label::new(
                    RichText::new(message.unwrap_or(default))
                        .size(12.)
                        .color(p.muted),
                )
                .wrap(),
            );
        });
    }
}
fn network_header(
    ui: &mut Ui,
    p: Palette,
    label: &str,
    state: Option<bool>,
    busy: bool,
    scan_label: &str,
    toggle_cmd: impl FnOnce(bool) -> Command,
    scan: Command,
    out: &mut Vec<Command>,
) {
    ui.horizontal_wrapped(|ui| {
        let mut on = state.unwrap_or(false);
        if ui
            .add_enabled(state.is_some() && !busy, Checkbox::new(&mut on, label))
            .changed()
        {
            out.push(toggle_cmd(on));
        }
        if ui
            .add_enabled(!busy && state != Some(false), Button::new(scan_label))
            .clicked()
        {
            out.push(scan);
        }
        if state.is_none() {
            msg(ui, p, "Radio unavailable");
        }
    });
    ui.separator();
}
pub fn wifi_panel(
    ui: &mut Ui,
    rect: Rect,
    light: bool,
    radios: &RadioSnapshot,
    list: &WifiList,
    input: &mut PanelInput,
    out: &mut Vec<Command>,
) {
    let (mut ui, p) = panel(ui, rect, light);
    let bounds = rect.shrink(16.);
    header(&mut ui, p, "Wi-Fi", out);
    network_header(
        &mut ui,
        p,
        "Wi-Fi",
        radios.wifi,
        list.busy,
        "Refresh",
        Command::Wifi,
        Command::WifiScan,
        out,
    );
    let privacy = list
        .message
        .as_deref()
        .is_some_and(|s| s.to_lowercase().contains("location"));
    let mut footer = scroll_body(
        &mut ui,
        bounds,
        if privacy { 60. } else { 33. },
        "wifi-scroll-v4",
        |ui| {
            scan_status(
                ui,
                p,
                list.busy,
                list.message.as_deref(),
                "Looking for networks…",
            );
            if let Some(n) = input.wifi_choice.clone() {
                if input.scroll_to_wifi_choice {
                    ui.scroll_to_cursor(Some(Align::TOP));
                    input.scroll_to_wifi_choice = false;
                }
                section(ui, p, &n.name);
                msg(ui, p, n.security.label());
                if n.security != WifiSecurity::Open && n.profile.is_none() {
                    ui.label("Network security key");
                    ui.add(
                        TextEdit::singleline(&mut *input.password)
                            .password(true)
                            .hint_text("Enter password")
                            .desired_width(ui.available_width()),
                    );
                }
                if n.profile.is_none() {
                    ui.checkbox(&mut input.auto_connect, "Connect automatically");
                }
                ui.horizontal_wrapped(|ui| {
                    let enabled = !list.busy
                        && (n.profile.is_some()
                            || n.security == WifiSecurity::Open
                            || !input.password.is_empty());
                    if ui
                        .add_enabled(
                            enabled,
                            Button::new(RichText::new("Connect").color(p.on_accent)).fill(p.accent),
                        )
                        .clicked()
                    {
                        let password = if n.profile.is_none() && n.security != WifiSecurity::Open {
                            Some(WifiPassword(Zeroizing::new(std::mem::take(
                                &mut *input.password,
                            ))))
                        } else {
                            None
                        };
                        out.push(Command::WifiConnect {
                            network: n.clone(),
                            password,
                            auto: input.auto_connect,
                        });
                        input.clear_sensitive();
                    }
                    if ui.button("Cancel").clicked() {
                        input.clear_sensitive();
                    }
                });
                if let Some(profile) = n.profile.clone() {
                    if input.confirm_forget {
                        msg(
                            ui,
                            p,
                            "Remove the saved password and connection preferences?",
                        );
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .add_enabled(!list.busy, Button::new("Forget network"))
                                .clicked()
                            {
                                out.push(Command::WifiForget {
                                    interface: n.interface,
                                    profile,
                                });
                                input.clear_sensitive();
                            }
                            if ui.button("Keep").clicked() {
                                input.confirm_forget = false;
                            }
                        });
                    } else if ui.small_button("Forget saved network…").clicked() {
                        input.confirm_forget = true;
                    }
                }
                ui.separator();
            }
            if radios.wifi == Some(false) {
                msg(ui, p, "Wi-Fi is off. Turn it on to discover networks.");
                return;
            }
            if list.networks.is_empty() && !list.busy {
                msg(ui, p, "No networks found. Refresh to scan again.");
            }
            for n in &list.networks {
                ui.push_id((n.interface, &n.ssid, n.security.label()), |ui| {
                    let Some((r, label, btn)) = row_rects(ui, 49., 96.) else {
                        return;
                    };
                    let mut row = sub_ui(ui, r);
                    if n.connected {
                        row.painter().rect_filled(r, 6., p.tile);
                    }
                    glyph(
                        row.painter(),
                        pos2(r.left() + 17., r.center().y),
                        "wifi",
                        if n.connected { p.accent } else { p.text },
                    );
                    let detail = if n.connected {
                        format!("Connected · {}%", n.signal)
                    } else {
                        format!(
                            "{} · {}%{}",
                            n.security.label(),
                            n.signal,
                            if n.profile.is_some() { " · Saved" } else { "" }
                        )
                    };
                    fitted(row.painter(), line_rect(label, -8.), &n.name, 14., p.text);
                    fitted(row.painter(), line_rect(label, 9.), &detail, 11., p.muted);
                    row.interact(
                        label,
                        Id::new(("network-name", n.interface, &n.ssid)),
                        Sense::hover(),
                    )
                    .on_hover_text(format!(
                        "{}
{}",
                        n.name, detail
                    ));
                    if n.connected {
                        if row.put(btn, Button::new("Disconnect")).clicked() && !list.busy {
                            out.push(Command::WifiDisconnect(n.interface));
                        }
                    } else if n.connectable
                        && (n.profile.is_some() || n.security.can_create_profile())
                    {
                        if row.put(btn, Button::new("Connect")).clicked() && !list.busy {
                            input.clear_sensitive();
                            input.wifi_choice = Some(n.clone());
                            input.auto_connect = true;
                            input.scroll_to_wifi_choice = true;
                        }
                    } else {
                        fitted(row.painter(), btn, "Setup required", 10.5, p.muted);
                    }
                });
            }
        },
    );
    footer.separator();
    if footer.small_button("More network settings").clicked() {
        out.push(Command::Uri("ms-settings:network-wifi"));
    }
    if privacy && footer.small_button("Location privacy settings").clicked() {
        out.push(Command::Uri("ms-settings:privacy-location"));
    }
}
pub fn bluetooth_panel(
    ui: &mut Ui,
    rect: Rect,
    light: bool,
    radios: &RadioSnapshot,
    list: &BluetoothList,
    input: &mut PanelInput,
    out: &mut Vec<Command>,
) {
    let (mut ui, p) = panel(ui, rect, light);
    let bounds = rect.shrink(16.);
    header(&mut ui, p, "Bluetooth", out);
    network_header(
        &mut ui,
        p,
        "Bluetooth",
        radios.bluetooth,
        list.busy,
        "Find devices",
        Command::Bluetooth,
        Command::BluetoothScan,
        out,
    );
    let mut footer = scroll_body(&mut ui, bounds, 47., "bluetooth-scroll-v4", |ui| {
        scan_status(
            ui,
            p,
            list.busy,
            list.message.as_deref(),
            "Looking for nearby devices…",
        );
        if let Some(id) = input.confirm_remove.clone() {
            if input.scroll_to_bluetooth_choice {
                ui.scroll_to_cursor(Some(Align::TOP));
                input.scroll_to_bluetooth_choice = false;
            }
            let name = list
                .devices
                .iter()
                .find(|d| d.id == id)
                .map(|d| d.name.as_str())
                .unwrap_or("this device");
            msg(
                ui,
                p,
                &format!("Remove {name} from Windows paired devices?"),
            );
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(!list.busy, Button::new("Remove device"))
                    .clicked()
                {
                    out.push(Command::BluetoothUnpair(id));
                    input.confirm_remove = None;
                }
                if ui.button("Cancel").clicked() {
                    input.confirm_remove = None;
                }
            });
            ui.separator();
        }
        if radios.bluetooth == Some(false) {
            msg(ui, p, "Bluetooth is off.");
            return;
        }
        for paired in [true, false] {
            section(
                ui,
                p,
                if paired {
                    "Your devices"
                } else {
                    "Nearby devices"
                },
            );
            let mut found = false;
            for d in list.devices.iter().filter(|d| d.paired == paired) {
                found = true;
                ui.push_id(&d.id, |ui| {
                    let Some((r, label, btn)) = row_rects(ui, 48., 84.) else {
                        return;
                    };
                    let mut row = sub_ui(ui, r);
                    if d.connected {
                        row.painter().rect_filled(r, 6., p.tile);
                    }
                    glyph(
                        row.painter(),
                        pos2(r.left() + 17., r.center().y),
                        "bt",
                        if d.connected { p.accent } else { p.text },
                    );
                    let detail = if d.connected {
                        "Connected"
                    } else if d.paired {
                        "Paired"
                    } else {
                        "Available"
                    };
                    fitted(row.painter(), line_rect(label, -8.), &d.name, 14., p.text);
                    fitted(row.painter(), line_rect(label, 9.), detail, 11., p.muted);
                    row.interact(label, Id::new(("device-name", &d.id)), Sense::hover())
                        .on_hover_text(&d.name);
                    if d.paired {
                        if row.put(btn, Button::new("Remove")).clicked() && !list.busy {
                            input.confirm_remove = Some(d.id.clone());
                            input.scroll_to_bluetooth_choice = true;
                        }
                    } else if d.can_pair {
                        if row.put(btn, Button::new("Pair")).clicked() && !list.busy {
                            out.push(Command::BluetoothPair(d.id.clone()));
                        }
                    }
                });
            }
            if !found {
                msg(
                    ui,
                    p,
                    if paired {
                        "No paired devices."
                    } else if list.busy {
                        "Scanning…"
                    } else {
                        "No nearby devices. Put a device in pairing mode."
                    },
                );
            }
        }
    });
    footer.separator();
    if footer.small_button("More Bluetooth settings").clicked() {
        out.push(Command::Uri("ms-settings:bluetooth"));
    }
    msg(&mut footer, p, "Pairing may show a Windows confirmation.");
}

fn launcher_row(
    ui: &mut Ui,
    p: Palette,
    name: &str,
    detail: &str,
    target: &std::path::Path,
    args: &str,
    is_app: bool,
    pinned: bool,
    icons: &HashMap<String, TextureHandle>,
    out: &mut Vec<Command>,
) {
    ui.push_id((key_of(target), is_app), |ui| {
        let Some((r, label, btn)) = row_rects(ui, 42., 76.) else {
            return;
        };
        let mut row = sub_ui(ui, r);
        let open_area = Rect::from_min_max(r.min, pos2(btn.left() - 2., r.bottom()));
        let response = row.interact(open_area, row.make_persistent_id("open"), Sense::click());
        if response.hovered() {
            row.painter().rect_filled(r, 6., p.tile);
        }
        let icon_rect = Rect::from_center_size(pos2(r.left() + 17., r.center().y), vec2(24., 24.));
        if is_app {
            app_icon(&row, p, icon_rect, name, target, icons, out);
        } else if detail.starts_with("Folder ·") {
            row.painter().rect_filled(
                Rect::from_min_size(icon_rect.min + vec2(2., 5.), vec2(20., 16.)),
                3.,
                p.accent.gamma_multiply(0.75),
            );
            row.painter().rect_filled(
                Rect::from_min_size(icon_rect.min + vec2(3., 2.), vec2(9., 7.)),
                2.,
                p.accent,
            );
        } else {
            let sheet = icon_rect.shrink(3.);
            row.painter()
                .rect_stroke(sheet, 3., Stroke::new(1.2_f32, p.muted));
            for y in [7., 11., 15.] {
                row.painter().line_segment(
                    [
                        sheet.min + vec2(3., y),
                        pos2(sheet.right() - 3., sheet.top() + y),
                    ],
                    Stroke::new(1_f32, p.muted),
                );
            }
        }
        fitted(row.painter(), line_rect(label, -7.), name, 13.5, p.text);
        fitted(row.painter(), line_rect(label, 9.), detail, 10.5, p.muted);
        if response.clicked() {
            out.push(Command::Launch {
                target: target.to_owned(),
                args: args.to_owned(),
            });
        }
        response.on_hover_text(format!(
            "{}
{}",
            name,
            target.display()
        ));
        if is_app {
            if row
                .put(btn, Button::new(if pinned { "Unpin" } else { "Pin" }))
                .on_hover_text(if pinned {
                    "Remove from dock"
                } else {
                    "Pin to dock"
                })
                .clicked()
            {
                if pinned {
                    out.push(Command::UnpinApp(target.to_owned()));
                } else {
                    out.push(Command::PinApp {
                        name: name.to_owned(),
                        target: target.to_owned(),
                        args: args.to_owned(),
                    });
                }
            }
        } else if row
            .put(btn, Button::new("Location"))
            .on_hover_text("Show in File Explorer")
            .clicked()
        {
            out.push(Command::ShowInFolder(target.to_owned()));
        }
    });
}

/// Draw the built-in Settings app; no shell icon request or external app launch.
pub fn settings_app_icon(p: &Painter, rect: Rect, light: bool) {
    let c = rect.center();
    let size = rect.width().min(rect.height());
    let tile = if light {
        Color32::from_rgb(222, 225, 231)
    } else {
        Color32::from_rgb(65, 72, 84)
    };
    let fg = if light {
        Color32::from_rgb(64, 74, 90)
    } else {
        Color32::from_rgb(235, 239, 245)
    };
    p.rect_filled(rect, size * 0.23, tile);
    let stroke = Stroke::new((size * 0.055).max(1.), fg);
    p.circle_stroke(c, size * 0.21, stroke);
    p.circle_stroke(c, size * 0.085, stroke);
    for i in 0..8 {
        let a = i as f32 * std::f32::consts::TAU / 8.;
        let d = vec2(a.cos(), a.sin());
        p.line_segment(
            [c + d * size * 0.2, c + d * size * 0.31],
            Stroke::new((size * 0.075).max(1.), fg),
        );
    }
}
fn built_in_settings_row(ui: &mut Ui, p: Palette, light: bool, out: &mut Vec<Command>) {
    let Some((r, label, btn)) = row_rects(ui, 42., 76.) else {
        return;
    };
    let row = sub_ui(ui, r);
    let response = row.interact(
        r,
        row.make_persistent_id("internal-settings-row"),
        Sense::click(),
    );
    if response.hovered() {
        row.painter().rect_filled(r, 6., p.tile);
    }
    settings_app_icon(
        row.painter(),
        Rect::from_center_size(pos2(r.left() + 17., r.center().y), vec2(25., 25.)),
        light,
    );
    fitted(
        row.painter(),
        line_rect(label, -7.),
        "CleanDock Settings",
        13.5,
        p.text,
    );
    fitted(
        row.painter(),
        line_rect(label, 9.),
        "Built-in app",
        10.5,
        p.muted,
    );
    fitted(row.painter(), btn, "Pinned", 11., p.muted);
    if response.clicked() {
        out.push(Command::Settings);
    }
}

pub fn launcher(
    ui: &mut Ui,
    rect: Rect,
    light: bool,
    apps: &[LauncherEntry],
    files: &FileSearchResult,
    settings: &Settings,
    icons: &HashMap<String, TextureHandle>,
    input: &mut PanelInput,
    loading: bool,
    notice: Option<&str>,
    out: &mut Vec<Command>,
) {
    let (mut ui, p) = panel(ui, rect, light);
    let bounds = rect.shrink(16.);
    ui.horizontal(|ui| {
        ui.label(RichText::new("Search").size(20.).strong().color(p.text));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.small_button("Refresh").clicked() {
                out.push(Command::LauncherRefresh);
                if !input.search.trim().is_empty() {
                    out.push(Command::SearchFiles {
                        query: input.search.clone(),
                        refresh: true,
                    });
                }
            }
        });
    });
    let response = ui.add_sized(
        [ui.available_width(), 32.],
        TextEdit::singleline(&mut input.search)
            .id(Id::new("launcher-search"))
            .hint_text("Search apps, files and folders"),
    );
    if input.autofocus {
        response.request_focus();
        input.autofocus = false;
    }
    if response.changed() {
        out.push(Command::SearchFiles {
            query: input.search.clone(),
            refresh: false,
        });
    }
    let query = input.search.trim().to_owned();
    let before = input.search_kind;
    ui.horizontal(|ui| {
        ui.selectable_value(&mut input.search_kind, SearchKind::All, "All");
        ui.selectable_value(&mut input.search_kind, SearchKind::Apps, "Apps");
        ui.selectable_value(&mut input.search_kind, SearchKind::Files, "Files");
    });
    if before != input.search_kind && input.search_kind != SearchKind::Apps && !query.is_empty() {
        out.push(Command::SearchFiles {
            query: query.clone(),
            refresh: false,
        });
    }
    let valid_files = files.query.trim() == query;
    let mut matching = apps
        .iter()
        .filter_map(|e| crate::file_search::app_rank(&e.name, &query).map(|rank| (rank, e)))
        .collect::<Vec<_>>();
    matching.sort_by_cached_key(|e| (e.0, e.1.name.to_lowercase()));
    let settings_match = crate::file_search::app_rank("CleanDock Settings", &query).is_some();
    let show_apps = input.search_kind != SearchKind::Files;
    let show_files = input.search_kind != SearchKind::Apps;
    let mut footer = scroll_body(&mut ui, bounds, 36., "launcher-scroll-v4", |ui| {
        if let Some(n) = notice {
            msg(ui, p, n);
        }
        if show_apps {
            if query.is_empty() {
                section(ui, p, "Pinned to dock");
                built_in_settings_row(ui, p, light, out);
                for pin in &settings.pinned {
                    launcher_row(
                        ui, p, &pin.name, "Pinned", &pin.path, &pin.args, true, true, icons, out,
                    );
                }
            }
            section(
                ui,
                p,
                if query.is_empty() {
                    "All apps"
                } else {
                    "Applications"
                },
            );
            if loading && apps.is_empty() {
                scan_status(ui, p, true, None, "Loading installed apps…");
            }
            if !query.is_empty() && settings_match {
                built_in_settings_row(ui, p, light, out);
            }
            if matching.is_empty() && !loading && !settings_match {
                msg(ui, p, "No matching applications.");
            }
            let max_apps = if query.is_empty() || input.search_kind == SearchKind::Apps {
                usize::MAX
            } else {
                8
            };
            for (_, e) in matching.iter().take(max_apps) {
                let pinned = settings
                    .pinned
                    .iter()
                    .any(|pin| key_of(&pin.path) == key_of(&e.target));
                if query.is_empty() && pinned {
                    continue;
                }
                launcher_row(
                    ui,
                    p,
                    &e.name,
                    if pinned { "Pinned" } else { "Application" },
                    &e.target,
                    &e.args,
                    true,
                    pinned,
                    icons,
                    out,
                );
            }
            if matching.len() > max_apps && ui.small_button("Show all matching apps").clicked() {
                input.search_kind = SearchKind::Apps;
            }
        }
        if show_files && (!query.is_empty() || input.search_kind == SearchKind::Files) {
            section(ui, p, "Files and folders");
            if query.is_empty() {
                msg(
                    ui,
                    p,
                    "Enter a filename or folder name to search your personal folders.",
                );
            } else if !valid_files || files.busy {
                scan_status(ui, p, true, None, "Searching personal folders…");
            } else if files.files.is_empty() {
                msg(ui, p, "No matching files in personal folders.");
            } else {
                for file in &files.files {
                    let parent = file
                        .path
                        .parent()
                        .map(|p| p.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    let detail = format!(
                        "{} · {}",
                        if file.folder { "Folder" } else { "File" },
                        parent
                    );
                    launcher_row(
                        ui, p, &file.name, &detail, &file.path, "", false, false, icons, out,
                    );
                }
            }
            if valid_files && files.limited {
                msg(ui,p,"Search limited to indexed personal folders. Enter an exact local path for other files.");
            }
        }
    });
    if response.has_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && !query.is_empty() {
        if show_apps {
            if settings_match
                && (matching.is_empty()
                    || query.eq_ignore_ascii_case("settings")
                    || query.eq_ignore_ascii_case("cleandock settings"))
            {
                out.push(Command::Settings);
            } else if let Some((_, e)) = matching.first() {
                out.push(Command::Launch {
                    target: e.target.clone(),
                    args: e.args.clone(),
                });
            } else if show_files && valid_files && !files.busy {
                if let Some(f) = files.files.first() {
                    out.push(Command::Launch {
                        target: f.path.clone(),
                        args: String::new(),
                    });
                }
            }
        } else if show_files && valid_files && !files.busy {
            if let Some(f) = files.files.first() {
                out.push(Command::Launch {
                    target: f.path.clone(),
                    args: String::new(),
                });
            }
        }
    }
    footer.separator();
    footer.horizontal_wrapped(|ui| {
        if ui.small_button("Settings").clicked() {
            out.push(Command::Settings);
        }
        if ui.small_button("Windows settings").clicked() {
            out.push(Command::Uri("ms-settings:"));
        }
    });
}
fn app_icon(
    ui: &Ui,
    p: Palette,
    r: Rect,
    name: &str,
    target: &std::path::Path,
    icons: &HashMap<String, TextureHandle>,
    out: &mut Vec<Command>,
) {
    if let Some(icon) = icons.get(&key_of(target)) {
        ui.painter().image(
            icon.id(),
            r,
            Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
            Color32::WHITE,
        );
    } else {
        ui.painter().rect_filled(r, 5., p.tile);
        text(
            ui.painter(),
            r.center(),
            Align2::CENTER_CENTER,
            &name.chars().next().unwrap_or('?').to_string(),
            15.,
            p.text,
        );
        out.push(Command::RequestIcon(target.to_owned()));
    }
}

pub fn extra_panel(
    ui: &mut Ui,
    rect: Rect,
    light: bool,
    page: Page,
    state: State<'_>,
    outputs: &[AudioOutput],
    out: &mut Vec<Command>,
) {
    let (mut ui, p) = panel(ui, rect, light);
    header(
        &mut ui,
        p,
        match page {
            Page::Sound => "Sound output",
            Page::Accessibility => "Accessibility",
            Page::Airplane => "Airplane mode",
            Page::NightLight => "Night light",
            _ => "Display",
        },
        out,
    );
    ui.separator();
    let bounds = rect.shrink(16.);
    let _ = scroll_body(&mut ui, bounds, 0., "extra-panel-scroll", |ui| match page {
        Page::Sound => {
            let mut v = (state.audio.level * 100.).round().clamp(0., 100.) as u8;
            if ui
                .add_enabled(
                    state.audio.available,
                    Slider::new(&mut v, 0..=100).suffix("%").text("Volume"),
                )
                .changed()
            {
                out.push(Command::Volume(v as f32 / 100.));
            }
            if ui
                .add_enabled(
                    state.audio.available,
                    Button::new(if state.audio.muted { "Unmute" } else { "Mute" }),
                )
                .clicked()
            {
                out.push(Command::Mute);
            }
            section(ui, p, "Available outputs");
            {
                for device in outputs {
                    ui.label(format!(
                        "{}{}",
                        if device.current { "●  " } else { "○  " },
                        device.name
                    ));
                }
                if outputs.is_empty() {
                    msg(ui, p, "No output devices found.");
                }
            }
            msg(ui, p, "Windows manages the system default output.");
            if ui.button("Change output in Windows").clicked() {
                out.push(Command::Uri("ms-settings:sound"));
            }
        }
        Page::Accessibility => {
            for (title, shortcut, keys) in [
                ("Narrator", "Win + Ctrl + Enter", &[0x5b, 0x11, 0x0d][..]),
                ("Magnifier", "Win + +", &[0x5b, 0x6b][..]),
                (
                    "On-screen keyboard",
                    "Win + Ctrl + O",
                    &[0x5b, 0x11, 0x4f][..],
                ),
                ("Live captions", "Win + Ctrl + L", &[0x5b, 0x11, 0x4c][..]),
            ] {
                ui.horizontal(|ui| {
                    if ui.button(title).clicked() {
                        out.push(Command::Shortcut(keys));
                    }
                    msg(ui, p, shortcut);
                });
            }
            if ui.button("More accessibility settings").clicked() {
                out.push(Command::Uri("ms-settings:easeofaccess"));
            }
        }
        Page::Airplane => {
            msg(ui,p,"Windows owns the system airplane-mode switch. You can control the individual radios here.");
            toggle(ui, state.radios.wifi, "Wi-Fi", Command::Wifi, out);
            toggle(
                ui,
                state.radios.bluetooth,
                "Bluetooth",
                Command::Bluetooth,
                out,
            );
            if ui.button("Windows airplane-mode settings").clicked() {
                out.push(Command::Uri("ms-settings:network-airplanemode"));
            }
        }
        Page::NightLight => {
            msg(
                ui,
                p,
                "Windows manages the display color temperature and schedule.",
            );
            if ui.button("Night light schedule and strength").clicked() {
                out.push(Command::Uri("ms-settings:nightlight"));
            }
        }
        _ => {
            if let Some(mut v) = state.brightness {
                if ui
                    .add(Slider::new(&mut v, 0..=100).suffix("%").text("Brightness"))
                    .changed()
                {
                    out.push(Command::Brightness(v));
                }
            } else {
                msg(
                    ui,
                    p,
                    "This display does not expose Windows brightness control.",
                );
            }
            if ui.button("More display settings").clicked() {
                out.push(Command::Uri("ms-settings:display"));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    fn simulate_quick(ctx: &Context, events: Vec<Event>, commands: &mut Vec<Command>, light: bool) {
        let rect = Rect::from_min_size(pos2(10., 10.), vec2(WIDTH, QUICK_HEIGHT));
        let battery = PowerState::from_win32(8, 78, 1, 0, u32::MAX);
        let audio = AudioState {
            level: 0.54321,
            muted: false,
            device: "Test speakers".into(),
            available: true,
        };
        let net = NetState {
            ssid: Some("Test network".into()),
            signal: 78,
            internet: true,
        };
        let radios = RadioSnapshot {
            bluetooth: Some(true),
            wifi: Some(true),
            connected: vec!["Test speaker".into()],
        };
        let output = ctx.run(
            RawInput {
                screen_rect: Some(rect.expand(10.)),
                events,
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default()
                    .frame(Frame::none())
                    .show(ctx, |ui| {
                        quick(
                            ui,
                            rect,
                            State {
                                power: &battery,
                                audio: &audio,
                                net: &net,
                                radios: &radios,
                                brightness: Some(70),
                                health: None,
                                notice: None,
                                light,
                            },
                            commands,
                        );
                    });
            },
        );
        assert!(!ctx
            .tessellate(output.shapes, output.pixels_per_point)
            .is_empty());
    }
    #[test]
    fn rendering_never_changes_system_settings() {
        for light in [true, false] {
            let ctx = Context::default();
            let mut commands = vec![];
            simulate_quick(&ctx, vec![], &mut commands, light);
            assert!(commands.is_empty(), "{commands:?}");
        }
    }
    #[test]
    fn buttons_emit_real_action_commands() {
        let ctx = Context::default();
        let mut commands = vec![];
        simulate_quick(&ctx, vec![], &mut commands, false);
        for (position, kind) in [
            (pos2(395., 38.), 0),
            (pos2(352., 373.), 1),
            (pos2(75., 92.), 2),
        ] {
            commands.clear();
            simulate_quick(
                &ctx,
                vec![
                    Event::PointerMoved(position),
                    Event::PointerButton {
                        pos: position,
                        button: PointerButton::Primary,
                        pressed: true,
                        modifiers: Modifiers::NONE,
                    },
                ],
                &mut commands,
                false,
            );
            simulate_quick(
                &ctx,
                vec![Event::PointerButton {
                    pos: position,
                    button: PointerButton::Primary,
                    pressed: false,
                    modifiers: Modifiers::NONE,
                }],
                &mut commands,
                false,
            );
            let found = commands.iter().any(|cmd| match (kind, cmd) {
                (0, Command::Settings)
                | (1, Command::Uri("ms-settings:"))
                | (2, Command::Wifi(false)) => true,
                _ => false,
            });
            assert!(found, "button {kind}: {commands:?}");
        }
    }
    #[test]
    fn details_arrows_open_custom_pages() {
        let ctx = Context::default();
        let mut commands = vec![];
        simulate_quick(&ctx, vec![], &mut commands, false);
        for (position, page) in [
            (pos2(198., 93.), Page::Wifi),
            (pos2(395., 93.), Page::Bluetooth),
        ] {
            commands.clear();
            simulate_quick(
                &ctx,
                vec![
                    Event::PointerMoved(position),
                    Event::PointerButton {
                        pos: position,
                        button: PointerButton::Primary,
                        pressed: true,
                        modifiers: Modifiers::NONE,
                    },
                ],
                &mut commands,
                false,
            );
            simulate_quick(
                &ctx,
                vec![Event::PointerButton {
                    pos: position,
                    button: PointerButton::Primary,
                    pressed: false,
                    modifiers: Modifiers::NONE,
                }],
                &mut commands,
                false,
            );
            assert!(
                commands
                    .iter()
                    .any(|c| matches!(c,Command::View(found) if *found==page)),
                "{commands:?}"
            );
            assert!(!commands.iter().any(|c| matches!(c, Command::Uri(_))));
        }
    }
    #[test]
    fn preferences_render_without_saving() {
        let ctx = Context::default();
        let rect = Rect::from_min_size(pos2(10., 10.), vec2(WIDTH, SETTINGS_HEIGHT));
        let mut commands = vec![];
        let _ = ctx.run(
            RawInput {
                screen_rect: Some(rect.expand(10.)),
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default()
                    .frame(Frame::none())
                    .show(ctx, |ui| {
                        preferences(
                            ui,
                            rect,
                            &Settings::default(),
                            false,
                            2,
                            false,
                            None,
                            &UpdateStatus::Idle,
                            &mut commands,
                        )
                    });
            },
        );
        assert!(commands.is_empty(), "{commands:?}");
    }

    #[test]
    fn update_button_requires_click_and_download_progress_is_bounded() {
        let ctx = Context::default();
        let release = crate::update_state::Release {
            version: "9.0.0".into(),
            tag: "v9.0.0".into(),
            setup_name: "CleanDock-Setup-9.0.0.exe".into(),
            setup_size: 100,
            digest: None,
        };
        let status = UpdateStatus::Available(release.clone());
        let mut commands = Vec::new();
        let mut settings = Settings::default();
        // Capture the exact button rectangle using egui's accessibility/interaction
        // layout via a direct render, then simulate its click in settings.
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(450., 510.));
        ctx.data_mut(|d| d.insert_temp(Id::new("cleandock_settings_tab"), 2_usize));
        let draw = |ctx: &Context, commands: &mut Vec<Command>, settings: &mut Settings| {
            CentralPanel::default()
                .frame(Frame::none())
                .show(ctx, |ui| {
                    updates_ui(ui, Palette::new(false), settings, &status, commands);
                });
        };
        let result = ctx.run(
            RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| draw(ctx, &mut commands, &mut settings),
        );
        assert!(commands.is_empty());
        // Find the rendered button label rather than assuming font-dependent coordinates.
        let mut target = None;
        for shape in result.shapes {
            if let Shape::Text(t) = shape.shape {
                if t.galley.text() == "Download & install" {
                    target = Some(t.pos + t.galley.size() / 2.);
                }
            }
        }
        let pos = target.expect("visible update button");
        for pressed in [true, false] {
            let _ = ctx.run(
                RawInput {
                    screen_rect: Some(screen),
                    events: vec![
                        Event::PointerMoved(pos),
                        Event::PointerButton {
                            pos,
                            button: PointerButton::Primary,
                            pressed,
                            modifiers: Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ctx| draw(ctx, &mut commands, &mut settings),
            );
        }
        assert!(
            commands.iter().any(|c| matches!(c, Command::InstallUpdate)),
            "{commands:?}"
        );
        let downloading = UpdateStatus::Downloading {
            release,
            received: 200,
            total: 100,
        };
        assert!(downloading.busy());
        assert_eq!(downloading.progress(), Some(1.0));
    }

    #[test]
    fn built_in_settings_row_opens_internal_page() {
        let ctx = Context::default();
        let mut commands = Vec::new();
        let pos = pos2(80., 21.);
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        for events in [
            vec![],
            vec![Event::PointerMoved(pos), button(true)],
            vec![button(false)],
        ] {
            let _ = ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400., 80.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default()
                        .frame(Frame::none())
                        .show(ctx, |ui| {
                            built_in_settings_row(ui, Palette::new(false), false, &mut commands);
                        });
                },
            );
        }
        assert_eq!(commands.len(), 1, "{commands:?}");
        assert!(matches!(commands[0], Command::Settings));
    }

    #[test]
    fn launcher_pin_and_unpin_buttons_do_not_open_the_app() {
        let target = std::path::Path::new("calculator.exe");
        for pinned in [false, true] {
            let ctx = Context::default();
            let mut commands = vec![];
            let pos = pos2(359., 21.);
            let button = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            for events in [
                vec![],
                vec![Event::PointerMoved(pos), button(true)],
                vec![button(false)],
            ] {
                let _ = ctx.run(
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400., 80.))),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        CentralPanel::default()
                            .frame(Frame::none())
                            .show(ctx, |ui| {
                                launcher_row(
                                    ui,
                                    Palette::new(false),
                                    "Calculator",
                                    "Application",
                                    target,
                                    "--test",
                                    true,
                                    pinned,
                                    &HashMap::new(),
                                    &mut commands,
                                );
                            });
                    },
                );
            }
            assert!(!commands.iter().any(|c| matches!(c, Command::Launch { .. })));
            assert!(
                commands.iter().any(|c| match c {
                    Command::PinApp {
                        name,
                        target: path,
                        args,
                    } => !pinned && name == "Calculator" && path == target && args == "--test",
                    Command::UnpinApp(path) => pinned && path == target,
                    _ => false,
                }),
                "{commands:?}"
            );
        }
    }

    #[test]
    fn battery_states_are_distinct() {
        assert_eq!(
            battery_label(&PowerState::default()).1,
            "Waiting for Windows power data"
        );
        assert_eq!(
            battery_label(&PowerState {
                percent: Some(100),
                ac_online: true,
                ..Default::default()
            })
            .1,
            "Fully charged"
        );
        assert_eq!(
            battery_label(&PowerState {
                percent: Some(72),
                charging: true,
                ac_online: true,
                ..Default::default()
            })
            .1,
            "Charging"
        );
        assert_eq!(
            battery_label(&PowerState {
                battery_present: Some(false),
                ..Default::default()
            })
            .0,
            "AC power"
        );
    }
}

#[cfg(test)]
mod panel_regressions {
    use super::*;
    fn wifi_fixture() -> WifiList {
        WifiList {
            networks: (0..100)
                .map(|n| WifiNetwork {
                    interface: 1,
                    ssid: format!("network-{n}").into_bytes(),
                    name: format!("Network {n} {}", "W".repeat(48)),
                    profile: None,
                    security: WifiSecurity::Wpa2Personal,
                    signal: 70,
                    connected: false,
                    connectable: true,
                })
                .collect(),
            busy: false,
            message: Some("A long Windows scan status. ".repeat(9)),
        }
    }
    fn bt_fixture() -> BluetoothList {
        BluetoothList {
            devices: (0..100)
                .map(|n| BluetoothEntry {
                    id: n.to_string(),
                    name: format!("Bluetooth device {n} {}", "W".repeat(48)),
                    paired: n < 30,
                    connected: false,
                    can_pair: n >= 30,
                })
                .collect(),
            busy: true,
            message: Some("Searching for nearby devices. ".repeat(8)),
        }
    }
    fn check_paint_bounds(ctx: &Context, output: FullOutput, panel: Rect) {
        for primitive in ctx.tessellate(output.shapes, output.pixels_per_point) {
            if let epaint::Primitive::Mesh(mesh) = primitive.primitive {
                // Check the actual clipped geometry, not just raw offscreen mesh.
                for tri in mesh.indices.chunks_exact(3) {
                    let r = Rect::from_points(&[
                        mesh.vertices[tri[0] as usize].pos,
                        mesh.vertices[tri[1] as usize].pos,
                        mesh.vertices[tri[2] as usize].pos,
                    ])
                    .intersect(primitive.clip_rect);
                    if r.is_positive() {
                        assert!(
                            panel.expand(1.5).contains_rect(r),
                            "paint outside panel: {r:?} vs {panel:?}"
                        );
                    }
                }
            }
        }
    }
    #[test]
    fn crowded_network_panels_clip_all_paint_and_offscreen_clicks() {
        let radio = RadioSnapshot {
            wifi: Some(true),
            bluetooth: Some(true),
            connected: vec![],
        };
        let wifi = wifi_fixture();
        let bt = bt_fixture();
        for light in [false, true] {
            for size in [vec2(418., 484.), vec2(300., 270.)] {
                for bluetooth in [false, true] {
                    let ctx = Context::default();
                    let mut input = PanelInput::default();
                    let mut commands = vec![];
                    let rect = Rect::from_min_size(pos2(10., 10.), size);
                    let outside = pos2(rect.right() - 60., rect.bottom() + 30.);
                    for events in [
                        vec![],
                        vec![
                            Event::PointerMoved(outside),
                            Event::PointerButton {
                                pos: outside,
                                button: PointerButton::Primary,
                                pressed: true,
                                modifiers: Modifiers::NONE,
                            },
                        ],
                        vec![Event::PointerButton {
                            pos: outside,
                            button: PointerButton::Primary,
                            pressed: false,
                            modifiers: Modifiers::NONE,
                        }],
                    ] {
                        let output = ctx.run(
                            RawInput {
                                screen_rect: Some(rect.expand(100.)),
                                events,
                                ..Default::default()
                            },
                            |ctx| {
                                CentralPanel::default()
                                    .frame(Frame::none())
                                    .show(ctx, |ui| {
                                        if bluetooth {
                                            bluetooth_panel(
                                                ui,
                                                rect,
                                                light,
                                                &radio,
                                                &bt,
                                                &mut input,
                                                &mut commands,
                                            );
                                        } else {
                                            wifi_panel(
                                                ui,
                                                rect,
                                                light,
                                                &radio,
                                                &wifi,
                                                &mut input,
                                                &mut commands,
                                            );
                                        }
                                    });
                            },
                        );
                        check_paint_bounds(&ctx, output, rect);
                        assert!(
                            commands.is_empty(),
                            "offscreen input triggered {commands:?}"
                        );
                    }
                }
            }
        }
    }
    #[test]
    fn crowded_launcher_clips_file_results() {
        let ctx = Context::default();
        let mut input = PanelInput::default();
        input.search = "test".into();
        input.search_kind = SearchKind::Files;
        let rect = Rect::from_min_size(pos2(10., 10.), vec2(310., 280.));
        let files = FileSearchResult {
            request: 1,
            query: "test".into(),
            files: (0..100)
                .map(|i| FileEntry {
                    name: format!("Test {i} {}", "W".repeat(60)),
                    path: PathBuf::from(format!("C:/Documents/Test {i}.txt")),
                    folder: false,
                })
                .collect(),
            busy: false,
            limited: true,
        };
        let mut commands = vec![];
        let output = ctx.run(
            RawInput {
                screen_rect: Some(rect.expand(100.)),
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default()
                    .frame(Frame::none())
                    .show(ctx, |ui| {
                        launcher(
                            ui,
                            rect,
                            false,
                            &[],
                            &files,
                            &Settings::default(),
                            &HashMap::new(),
                            &mut input,
                            false,
                            None,
                            &mut commands,
                        );
                    });
            },
        );
        check_paint_bounds(&ctx, output, rect);
        assert!(commands.is_empty());
    }
}