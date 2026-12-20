//! CleanDock's compact control center, launcher and preference editor.
//!
//! Everything here is immediate-mode egui. Panels never perform side effects
//! themselves: they push [`Command`]s into an output list and the caller
//! decides what to do with them. Rendering alone must never change system state.
use crate::{
    settings::{DockEdge, DockStyle, IconShape, Mode, Settings, Theme},
    types::*,
    update_state::{Status as UpdateStatus, REPO},
};
use eframe::egui::*;
use std::{collections::HashMap, f32::consts::TAU, path::Path, path::PathBuf};
use zeroize::{Zeroize, Zeroizing};

#[path = "changelog_ui.rs"]
mod changelog_ui;

// ---------------------------------------------------------------------------
// Public layout constants
// ---------------------------------------------------------------------------

pub const WIDTH: f32 = 418.0;
pub const QUICK_WIDTH: f32 = 366.0;
pub const QUICK_HEIGHT: f32 = 298.0;
pub const QUICK_MEDIA_HEIGHT: f32 = 78.0;
pub const SETTINGS_HEIGHT: f32 = 484.0;
pub const DETAIL_HEIGHT: f32 = 484.0;
pub const LAUNCHER_HEIGHT: f32 = 550.0;
pub const LAUNCHER_WIDTH: f32 = 500.0;

// Private layout constants shared by every panel.
pub(crate) const PANEL_RADIUS: f32 = 16.0;
const PANEL_PAD: f32 = 16.0;
const MAX_LABEL_CHARS: usize = 160;

/// `ms-settings:` deep links used by the panels.
mod uri {
    pub const SETTINGS: &str = "ms-settings:";
    pub const TASKBAR: &str = "ms-settings:taskbar";
    pub const APPS: &str = "ms-settings:appsfeatures";
    pub const WIFI: &str = "ms-settings:network-wifi";
    pub const BLUETOOTH: &str = "ms-settings:bluetooth";
    pub const SOUND: &str = "ms-settings:sound";
    pub const DISPLAY: &str = "ms-settings:display";
    pub const NIGHT_LIGHT: &str = "ms-settings:nightlight";
    pub const AIRPLANE: &str = "ms-settings:network-airplanemode";
    pub const ACCESSIBILITY: &str = "ms-settings:easeofaccess";
    pub const LOCATION_PRIVACY: &str = "ms-settings:privacy-location";
}

/// Windows virtual-key codes for the accessibility shortcuts.
mod vk {
    pub const LWIN: u16 = 0x5b;
    pub const CONTROL: u16 = 0x11;
    pub const RETURN: u16 = 0x0d;
    pub const ADD: u16 = 0x6b;
    pub const L: u16 = 0x4c;
    pub const O: u16 = 0x4f;
}
const LIVE_CAPTIONS: &[u16] = &[vk::LWIN, vk::CONTROL, vk::L];

// ---------------------------------------------------------------------------
// Public types
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Page {
    #[default]
    Quick,
    #[allow(dead_code)]
    Preferences,
    Launcher,
    Wifi,
    Bluetooth,
    Sound,
    // Retained for the existing optional detail page and its tests.
    #[allow(dead_code)]
    Accessibility,
    Display,
    FolderStack,
    Notifications,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SearchKind {
    #[default]
    All,
    Apps,
    Files,
}

/// Transient, per-panel input state. Anything secret is wiped by
/// [`PanelInput::clear_sensitive`].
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

/// An intent produced by the UI for the caller to execute.
#[derive(Clone, Debug)]
pub enum Command {
    Volume(f32),
    Mute,
    Brightness(u8),
    Wifi(bool),
    Bluetooth(bool),
    ToggleNative(crate::platform::native_quick::Switch),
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
    PowerMenu,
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
    NotificationAccess,
    ExportProfile,
    ShowWelcome,
    ShowWhatsNew,
    BackupPreferences,
    RestoreBackup,
    ImportProfile,
    OpenStack(PathBuf),
    ClearBadge(String),
    ClearAllBadges,
    DismissPanel,
    ActivateBadge(String),
    Apply(Settings),
    Refresh,
    CheckUpdates,
    InstallUpdate,
    CancelUpdate,
    Restore,
    Shortcut(&'static [u16]),
}

/// Read-only snapshot of system state for the control center.
pub struct State<'a> {
    // Preserve the full battery snapshot for optional control-center pages.
    #[allow(dead_code)]
    pub power: &'a PowerState,
    pub audio: &'a AudioState,
    pub net: &'a NetState,
    pub radios: &'a RadioSnapshot,
    pub native_switches: crate::platform::native_quick::Switches,
    pub brightness: Option<u8>,
    #[allow(dead_code)]
    pub health: Option<u8>,
    pub notice: Option<&'a str>,
    pub light: bool,
}

// ---------------------------------------------------------------------------
// Theme
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct Palette {
    panel: Color32,
    tile: Color32,
    border: Color32,
    text: Color32,
    muted: Color32,
    accent: Color32,
    on_accent: Color32,
    danger: Color32,
}
impl Palette {
    fn new(light: bool) -> Self {
        if light {
            Self {
                panel: Color32::from_rgb(243, 246, 250),
                tile: Color32::WHITE,
                border: Color32::from_rgb(218, 219, 222),
                text: Color32::from_rgb(29, 30, 34),
                muted: Color32::from_rgb(95, 98, 106),
                accent: Color32::from_rgb(30, 102, 183),
                on_accent: Color32::WHITE,
                danger: Color32::from_rgb(196, 43, 28),
            }
        } else {
            Self {
                panel: Color32::from_rgb(21, 25, 32),
                tile: Color32::from_rgb(33, 39, 48),
                border: Color32::from_rgb(58, 60, 65),
                text: Color32::from_rgb(238, 239, 241),
                muted: Color32::from_rgb(165, 167, 174),
                accent: Color32::from_rgb(122, 178, 241),
                on_accent: Color32::from_rgb(18, 29, 45),
                danger: Color32::from_rgb(245, 107, 99),
            }
        }
    }

    /// Apply this palette to every widget drawn through `ui`.
    fn apply(self, ui: &mut Ui) {
        self.apply_visuals(ui.visuals_mut());
    }

    fn apply_visuals(self, v: &mut Visuals) {
        v.override_text_color = Some(self.text);
        v.selection.bg_fill = self.accent;
        v.selection.stroke = Stroke::new(1.0_f32, self.on_accent);
        v.slider_trailing_fill = true;
        for (state, fill) in [
            (&mut v.widgets.inactive, self.tile),
            (&mut v.widgets.hovered, self.border),
            (&mut v.widgets.active, self.accent),
        ] {
            state.bg_fill = fill;
            state.weak_bg_fill = fill;
            state.rounding = Rounding::same(9.0);
        }
        v.widgets.active.fg_stroke.color = self.on_accent;
        v.window_fill = self.panel;
        v.extreme_bg_color = self.tile;
    }

    /// Use a complete, matching widget theme in the native settings window.
    fn apply_settings(self, ui: &mut Ui, light: bool) {
        *ui.visuals_mut() = self.settings_visuals(light);
        ui.spacing_mut().scroll = style::ScrollStyle::solid();
        ui.spacing_mut().item_spacing = vec2(10.0, 9.0);
        ui.spacing_mut().button_padding = vec2(13.0, 7.0);
        ui.spacing_mut().interact_size.y = 28.0;
    }

    fn settings_visuals(self, light: bool) -> Visuals {
        let mut v = if light {
            Visuals::light()
        } else {
            Visuals::dark()
        };
        self.apply_visuals(&mut v);
        let track = if light {
            Color32::from_rgb(194, 201, 211)
        } else {
            Color32::from_rgb(83, 92, 108)
        };
        let hover = if light {
            Color32::from_rgb(221, 231, 244)
        } else {
            Color32::from_rgb(57, 69, 87)
        };
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, self.text);
        v.widgets.noninteractive.bg_fill = track;
        v.widgets.noninteractive.weak_bg_fill = track;
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, track);
        v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, self.text);
        v.widgets.inactive.bg_fill = track;
        v.widgets.inactive.weak_bg_fill = self.tile;
        v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, track);
        v.widgets.hovered.fg_stroke = Stroke::new(1.5_f32, self.text);
        v.widgets.hovered.bg_fill = hover;
        v.widgets.hovered.weak_bg_fill = hover;
        v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, track);
        v.widgets.active.fg_stroke = Stroke::new(1.5_f32, self.text);
        v.widgets.active.bg_fill = hover;
        v.widgets.active.weak_bg_fill = hover;
        v.widgets.active.bg_stroke = Stroke::new(1.0_f32, self.accent);
        v.widgets.open.fg_stroke = Stroke::new(1.0_f32, self.text);
        v.widgets.open.bg_fill = hover;
        v.widgets.open.weak_bg_fill = hover;
        v.widgets.open.bg_stroke = Stroke::new(1.0_f32, self.accent);
        v.extreme_bg_color = self.tile;
        v.faint_bg_color = hover;
        for state in [
            &mut v.widgets.noninteractive,
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
        ] {
            state.rounding = Rounding::same(9.0);
        }
        v.selection.bg_fill = hover;
        v.selection.stroke = Stroke::new(1.0_f32, self.text);
        v.window_rounding = Rounding::same(12.0);
        v.panel_fill = self.panel;
        v.hyperlink_color = self.accent;
        v
    }

    fn paint_shell(self, painter: &Painter, rect: Rect) {
        painter.rect_filled(rect, PANEL_RADIUS, self.panel);
        painter.rect_stroke(rect, PANEL_RADIUS, Stroke::new(1.0_f32, self.border));
        let inner = rect.shrink(1.0);
        if inner.is_positive() {
            painter.rect_stroke(
                inner,
                PANEL_RADIUS - 1.0,
                Stroke::new(
                    0.6_f32,
                    Color32::from_white_alpha(if quick_light(self) { 130 } else { 15 }),
                ),
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Small drawing helpers
// ---------------------------------------------------------------------------

fn text(p: &Painter, at: Pos2, align: Align2, value: &str, size: f32, color: Color32) {
    p.text(at, align, value, FontId::proportional(size), color);
}

/// Shorten `value` to at most `n` characters, adding an ellipsis when cut.
#[cfg(test)]
fn truncate(value: &str, n: usize) -> String {
    let mut chars = value.chars();
    let mut s: String = chars.by_ref().take(n).collect();
    if chars.next().is_some() {
        s.push('…');
    }
    s
}

/// Paint a single line of text that is guaranteed to fit `rect`, ellipsizing
/// with a binary search over the character count.
fn fitted(p: &Painter, rect: Rect, value: &str, size: f32, color: Color32) {
    if !rect.is_positive() {
        return;
    }
    let painter = p.with_clip_rect(p.clip_rect().intersect(rect));
    let font = FontId::proportional(size);
    let chars: Vec<char> = value.chars().take(MAX_LABEL_CHARS).collect();
    let capped = value.chars().nth(MAX_LABEL_CHARS).is_some();
    let layout = |n: usize, ellipsis: bool| {
        let mut s: String = chars[..n].iter().collect();
        if ellipsis {
            s.push('…');
        }
        painter.layout_no_wrap(s, font.clone(), color)
    };
    let mut galley = layout(chars.len(), capped);
    if galley.size().x > rect.width() {
        // Largest prefix whose ellipsized layout still fits.
        let (mut lo, mut hi) = (0, chars.len());
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            if layout(mid, true).size().x <= rect.width() {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        galley = layout(lo, true);
    }
    painter.galley(
        pos2(rect.left(), rect.center().y - galley.size().y / 2.0),
        galley,
        color,
    );
}

/// A one-line label slot centred in `r`, `offset` pixels above or below centre.
fn line_rect(r: Rect, offset: f32) -> Rect {
    Rect::from_center_size(
        pos2(r.center().x, r.center().y + offset),
        vec2(r.width(), 18.0),
    )
}

/// Child `Ui` clipped to `rect`; nothing drawn in it can escape.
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

/// Focus ring for custom-painted widgets, which egui does not outline itself.
fn focus_ring(painter: &Painter, rect: Rect, rounding: f32, p: Palette) {
    painter.rect_stroke(rect, rounding, Stroke::new(1.5_f32, p.accent));
}

// ---------------------------------------------------------------------------
// Icons
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Icon {
    Wifi,
    Bluetooth,
    Sun,
    Volume,
    Mute,
    Airplane,
    Moon,
    Gear,
    Chevron,
    Power,
    Sliders,
    Refresh,
}

/// `steps + 1` points along an arc starting at `start` radians.
fn arc(center: Pos2, radius: f32, start: f32, sweep: f32, steps: usize) -> Vec<Pos2> {
    (0..=steps)
        .map(|i| {
            let a = start + sweep * i as f32 / steps as f32;
            center + vec2(a.cos(), a.sin()) * radius
        })
        .collect()
}

/// Eight radial ticks between radii `inner` and `outer`.
fn rays(p: &Painter, c: Pos2, inner: f32, outer: f32, stroke: Stroke) {
    for i in 0..8 {
        let a = i as f32 * TAU / 8.0;
        let d = vec2(a.cos(), a.sin());
        p.line_segment([c + d * inner, c + d * outer], stroke);
    }
}

fn glyph(p: &Painter, c: Pos2, icon: Icon, color: Color32) {
    let s = Stroke::new(1.7_f32, color);
    let line = |a: Vec2, b: Vec2| p.line_segment([c + a, c + b], s);
    let poly = |pts: &[Vec2]| pts.iter().map(|v| c + *v).collect::<Vec<_>>();
    match icon {
        Icon::Wifi => {
            let origin = c + vec2(0.0, 5.0);
            for r in [5.0, 9.0, 13.0] {
                p.add(Shape::line(arc(origin, r, -2.45, 1.76, 12), s));
            }
            p.circle_filled(origin, 1.6, color);
        }
        Icon::Bluetooth => {
            p.add(Shape::line(
                poly(&[
                    vec2(-6.0, -6.0),
                    vec2(5.0, 5.0),
                    vec2(0.0, 10.0),
                    vec2(0.0, -10.0),
                    vec2(5.0, -5.0),
                    vec2(-6.0, 6.0),
                ]),
                s,
            ));
        }
        Icon::Sun => {
            p.circle_stroke(c, 4.5, s);
            rays(p, c, 7.0, 10.5, s);
        }
        Icon::Volume | Icon::Mute => {
            p.add(Shape::convex_polygon(
                poly(&[
                    vec2(-10.0, -3.0),
                    vec2(-6.0, -3.0),
                    vec2(-1.0, -8.0),
                    vec2(-1.0, 8.0),
                    vec2(-6.0, 3.0),
                    vec2(-10.0, 3.0),
                ]),
                color,
                Stroke::NONE,
            ));
            if icon == Icon::Mute {
                line(vec2(3.0, -4.0), vec2(9.0, 4.0));
                line(vec2(9.0, -4.0), vec2(3.0, 4.0));
            } else {
                for r in [5.0, 9.0] {
                    p.add(Shape::line(arc(c, r, -0.85, 1.7, 8), s));
                }
            }
        }
        Icon::Airplane => {
            // A balanced, filled top-down aircraft silhouette.
            p.add(Shape::convex_polygon(
                poly(&[
                    vec2(0., -11.),
                    vec2(2.3, -6.),
                    vec2(2.3, 8.),
                    vec2(0., 10.5),
                    vec2(-2.3, 8.),
                    vec2(-2.3, -6.),
                ]),
                color,
                Stroke::NONE,
            ));
            for side in [-1., 1.] {
                p.add(Shape::convex_polygon(
                    poly(&[
                        vec2(0., -4.),
                        vec2(side * 10.5, 2.),
                        vec2(side * 10.5, 4.5),
                        vec2(0., 2.),
                    ]),
                    color,
                    Stroke::NONE,
                ));
                p.add(Shape::convex_polygon(
                    poly(&[
                        vec2(0., 5.),
                        vec2(side * 5., 8.),
                        vec2(side * 5., 10.),
                        vec2(0., 8.),
                    ]),
                    color,
                    Stroke::NONE,
                ));
            }
        }
        Icon::Moon => {
            // Fill the crescent as a strip of triangles rather than relying
            // on a platform font or drawing a concave polygon as convex.
            let outer = arc(c, 9.6, -1.18, -4.71, 24);
            let a = outer[0];
            let b = outer[24];
            let control = c + vec2(-8., 7.);
            let inner = |i: usize| {
                let t = i as f32 / 24.;
                let u = 1. - t;
                Pos2::ZERO
                    + a.to_vec2() * (u * u)
                    + control.to_vec2() * (2. * u * t)
                    + b.to_vec2() * (t * t)
            };
            let mut mesh = epaint::Mesh::default();
            for i in 0..=24 {
                mesh.colored_vertex(outer[i], color);
                mesh.colored_vertex(inner(i), color);
            }
            for i in 0..24u32 {
                let j = i * 2;
                if i != 23 {
                    mesh.add_triangle(j, j + 2, j + 3);
                }
                if i != 0 {
                    mesh.add_triangle(j, j + 3, j + 1);
                }
            }
            p.add(Shape::mesh(mesh));
            let mut outline = outer;
            outline.extend((1..24).rev().map(inner));
            outline.push(outline[0]);
            p.add(Shape::line(outline, Stroke::new(0.65_f32, color)));
        }
        Icon::Gear => {
            p.circle_stroke(c, 6.3, s);
            p.circle_stroke(c, 2.5, s);
            rays(p, c, 6.0, 9.0, s);
        }
        Icon::Power => {
            p.add(Shape::line(arc(c, 8.0, -0.95, 5.04, 24), s));
            line(vec2(0.0, -10.0), vec2(0.0, -1.5));
        }
        Icon::Sliders => {
            for (y, x) in [(-7.0, -3.0), (0.0, 4.0), (7.0, -1.0)] {
                line(vec2(-10.0, y), vec2(x - 3.0, y));
                line(vec2(x + 3.0, y), vec2(10.0, y));
                p.circle_stroke(c + vec2(x, y), 2.6, s);
            }
        }
        Icon::Refresh => {
            p.add(Shape::line(arc(c, 8.0, -0.8, 4.8, 24), s));
            line(vec2(5.5, -5.7), vec2(5.5, -10.0));
            line(vec2(5.5, -5.7), vec2(10.0, -5.7));
        }
        Icon::Chevron => {
            line(vec2(-3.0, -5.0), vec2(3.0, 0.0));
            line(vec2(3.0, 0.0), vec2(-3.0, 5.0));
        }
    }
}

// ---------------------------------------------------------------------------
// Battery
// ---------------------------------------------------------------------------

/// Return a factual `(headline, detail)` battery status.
/// "Unknown" and "absent" are deliberately distinct states.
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

// ---------------------------------------------------------------------------
// Control center
// ---------------------------------------------------------------------------

/// A toggle row with an optional separate detail action. The connectivity
/// group shares a background: no nested cards, borders or decorative badges.
struct Tile<'a> {
    id: &'a str,
    icon: Icon,
    name: &'a str,
    subtitle: &'a str,
    active: bool,
    enabled: bool,
    main: Command,
    details: Option<Command>,
}

const TILE_DETAIL_W: f32 = 29.0;
pub(crate) const QUICK_RADIUS: f32 = 16.0;
const MODULE_RADIUS: f32 = 12.0;

fn quick_light(p: Palette) -> bool {
    p.text.r() < 128
}

fn quick_hover(p: Palette) -> Color32 {
    if quick_light(p) {
        Color32::from_black_alpha(11)
    } else {
        Color32::from_white_alpha(12)
    }
}

fn quick_icon_background(p: Palette) -> Color32 {
    if quick_light(p) {
        Color32::from_black_alpha(17)
    } else {
        Color32::from_white_alpha(25)
    }
}

fn quick_module(painter: &Painter, rect: Rect, p: Palette) {
    painter.rect_filled(rect, MODULE_RADIUS, p.tile);
}

fn tile(ui: &mut Ui, rect: Rect, p: Palette, t: Tile<'_>, out: &mut Vec<Command>) {
    let Tile {
        id,
        icon,
        name,
        subtitle,
        active,
        enabled,
        main,
        details,
    } = t;
    let main_rect = if details.is_some() {
        Rect::from_min_max(rect.min, pos2(rect.right() - TILE_DETAIL_W, rect.bottom()))
    } else {
        rect
    };
    let response = ui.interact(
        main_rect,
        Id::new(("control-tile", id)),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    response.widget_info(|| {
        WidgetInfo::labeled(WidgetType::Button, enabled, format!("{name}, {subtitle}"))
    });
    let painter = ui.painter();
    if enabled && response.hovered() {
        painter.rect_filled(main_rect.shrink(3.), 9., quick_hover(p));
    }
    if response.has_focus() && enabled {
        focus_ring(painter, main_rect.shrink(2.), 9., p);
    }
    let c = pos2(rect.left() + 22., rect.center().y);
    let accent = match icon {
        Icon::Airplane | Icon::Moon => Color32::from_rgb(190, 99, 27),
        _ => p.accent,
    };
    let fill = if active {
        accent
    } else {
        quick_icon_background(p)
    };
    painter.circle_filled(c, 15.5, fill);
    glyph(
        painter,
        c,
        icon,
        if active { Color32::WHITE } else { p.text },
    );
    let labels = Rect::from_min_max(
        pos2(rect.left() + 43., rect.top()),
        pos2(main_rect.right() - 7., rect.bottom()),
    );
    let title_size = if rect.width() < 155. { 12.0 } else { 13.0 };
    fitted(painter, line_rect(labels, -7.), name, title_size, p.text);
    fitted(painter, line_rect(labels, 8.), subtitle, 10.5, p.muted);
    if enabled && response.clicked() {
        out.push(main);
    }
    if enabled {
        response
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(format!("{name} · {subtitle}"));
    } else {
        response.on_hover_text(format!("{name} · {subtitle}"));
    }

    if let Some(cmd) = details {
        let hit = Rect::from_min_max(pos2(rect.right() - TILE_DETAIL_W, rect.top()), rect.max);
        let response = ui.interact(hit, Id::new(("control-detail", id)), Sense::click());
        response.widget_info(|| {
            WidgetInfo::labeled(WidgetType::Button, true, format!("{name} details"))
        });
        let button = Rect::from_center_size(hit.center(), vec2(23., 27.));
        if response.hovered() {
            ui.painter().rect_filled(button, 7., quick_hover(p));
        }
        if response.has_focus() {
            focus_ring(ui.painter(), button, 7., p);
        }
        glyph(
            ui.painter(),
            button.center(),
            Icon::Chevron,
            if response.hovered() { p.text } else { p.muted },
        );
        if response.clicked() {
            out.push(cmd);
        }
        response
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(format!("{name} details"));
    }
}

/// Flat icon button used only in Control Center. A background appears on
/// hover/focus, not around every icon. Disabled controls are non-interactive.
fn quick_icon_button(
    ui: &mut Ui,
    rect: Rect,
    p: Palette,
    id: &str,
    icon: Icon,
    enabled: bool,
    tip: &str,
) -> bool {
    let response = ui.interact(
        rect,
        Id::new(("quick-icon", id)),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, tip));
    let painter = ui.painter();
    if enabled && response.hovered() {
        painter.circle_filled(
            rect.center(),
            rect.height().min(rect.width()) / 2.,
            quick_hover(p),
        );
    }
    if enabled && response.has_focus() {
        focus_ring(painter, rect, 8., p);
    }
    glyph(
        painter,
        rect.center(),
        icon,
        if enabled { p.text } else { p.muted },
    );
    let clicked = enabled && response.clicked();
    if enabled {
        response
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(tip);
    } else {
        response.on_hover_text(tip);
    }
    clicked
}

fn tiny_button(ui: &mut Ui, rect: Rect, p: Palette, id: &str, icon: Icon, tip: &str) -> bool {
    let res = ui.interact(rect, Id::new(id), Sense::click());
    res.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, tip));
    let painter = ui.painter();
    painter.rect_filled(rect, 9.0, if res.hovered() { p.tile } else { p.panel });
    if res.has_focus() {
        focus_ring(painter, rect, 9.0, p);
    }
    glyph(painter, rect.center(), icon, p.text);
    let clicked = res.clicked();
    res.on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tip);
    clicked
}

// ---------------------------------------------------------------------------
// Now playing
// ---------------------------------------------------------------------------

/// The reservation includes eight points of separation from the app icons.
/// Narrow screens progressively hide metadata, then artwork/skip buttons,
/// rather than consuming the space required by the dock's other controls.
pub(crate) fn media_slot_width(room: f32) -> f32 {
    if room >= 268.0 {
        268.0
    } else if room >= 144.0 {
        144.0
    } else if room >= 52.0 {
        52.0
    } else {
        0.0
    }
}

struct MediaLayout {
    artwork: Option<Rect>,
    title: Option<Rect>,
    artist: Option<Rect>,
    previous: Option<Rect>,
    play_pause: Rect,
    next: Option<Rect>,
}
impl MediaLayout {
    fn new(rect: Rect) -> Option<Self> {
        Self::with_artwork(rect, 36.)
    }
    fn with_artwork(rect: Rect, artwork_limit: f32) -> Option<Self> {
        if rect.width() < 42.0 || rect.height() < 26.0 {
            return None;
        }
        let cy = rect.center().y;
        let button = (rect.height() - 4.0).clamp(22.0, 29.0);
        let play_only = rect.width() < 120.0;
        if play_only {
            return Some(Self {
                artwork: None,
                title: None,
                artist: None,
                previous: None,
                play_pause: Rect::from_center_size(rect.center(), vec2(button, button)),
                next: None,
            });
        }
        let next = Rect::from_center_size(
            pos2(rect.right() - 3.0 - button / 2.0, cy),
            vec2(button, button),
        );
        let play_pause = next.translate(vec2(-button - 2.0, 0.0));
        let previous = play_pause.translate(vec2(-button - 2.0, 0.0));
        let size = (rect.height() - 8.0)
            .min(artwork_limit)
            .min((previous.left() - rect.left() - 8.0).max(1.0));
        let artwork =
            Rect::from_center_size(pos2(rect.left() + 4.0 + size / 2.0, cy), vec2(size, size));
        let left = artwork.right() + 7.0;
        let right = previous.left() - 5.0;
        let metadata = rect.width() >= 220.0 && right - left >= 40.0;
        let lines = metadata && rect.height() >= 36.0;
        let title = metadata.then(|| {
            Rect::from_min_max(
                pos2(left, cy - if lines { 14.0 } else { 8.0 }),
                pos2(right, cy + if lines { 1.0 } else { 8.0 }),
            )
        });
        let artist =
            lines.then(|| Rect::from_min_max(pos2(left, cy + 2.0), pos2(right, cy + 15.0)));
        Some(Self {
            artwork: Some(artwork),
            title,
            artist,
            previous: Some(previous),
            play_pause,
            next: Some(next),
        })
    }
}

fn media_glyph(
    painter: &Painter,
    center: Pos2,
    action: crate::platform::media::Action,
    color: Color32,
) {
    use crate::platform::media::Action;
    let triangle = |points: [Vec2; 3]| {
        painter.add(Shape::convex_polygon(
            points.into_iter().map(|v| center + v).collect(),
            color,
            Stroke::NONE,
        ));
    };
    match action {
        Action::Previous => {
            triangle([vec2(7., -8.), vec2(7., 8.), vec2(-6., 0.)]);
            painter.rect_filled(
                Rect::from_center_size(center + vec2(-9., 0.), vec2(3., 16.)),
                1.,
                color,
            );
        }
        Action::Next => {
            triangle([vec2(-7., -8.), vec2(-7., 8.), vec2(6., 0.)]);
            painter.rect_filled(
                Rect::from_center_size(center + vec2(9., 0.), vec2(3., 16.)),
                1.,
                color,
            );
        }
        Action::Play => triangle([vec2(-6., -10.), vec2(-6., 10.), vec2(10., 0.)]),
        Action::Pause => {
            for x in [-4.5, 4.5] {
                painter.rect_filled(
                    Rect::from_center_size(center + vec2(x, 0.), vec2(5., 18.)),
                    1.5,
                    color,
                );
            }
        }
    }
}

fn transport_button(
    ui: &mut Ui,
    rect: Rect,
    palette: Palette,
    action: crate::platform::media::Action,
    enabled: bool,
    primary: bool,
    tip: &str,
) -> bool {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let key = match action {
        crate::platform::media::Action::Previous => "previous",
        crate::platform::media::Action::Next => "next",
        _ => "play-pause",
    };
    let response = ui.interact(rect, Id::new(("media-transport", key)), sense);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, tip));
    let painter = ui.painter();
    let hot = enabled && response.hovered();
    let (fill, foreground) = if !enabled {
        (Color32::TRANSPARENT, palette.muted.gamma_multiply(0.45))
    } else if primary {
        (
            if hot {
                palette.border
            } else {
                Color32::TRANSPARENT
            },
            palette.text,
        )
    } else {
        (
            if hot {
                palette.border
            } else {
                Color32::TRANSPARENT
            },
            palette.text,
        )
    };
    let corner = if primary {
        rect.width().min(rect.height()) * 0.5
    } else {
        7.0
    };
    if fill != Color32::TRANSPARENT {
        painter.rect_filled(rect, corner, fill);
    }
    if response.has_focus() && enabled {
        focus_ring(painter, rect.expand(2.), corner + 2., palette);
    }
    media_glyph(painter, rect.center(), action, foreground);
    let clicked = enabled && response.clicked();
    if enabled {
        response
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(tip);
    } else {
        response.on_hover_text(format!("{tip} is unavailable for this player"));
    }
    clicked
}

/// Inline player: live artwork, fitted track details, and real media
/// commands. A compact slot still exposes the current track on hover.
pub fn media_strip(
    ui: &mut Ui,
    rect: Rect,
    light: bool,
    media: &crate::platform::media::NowPlaying,
    artwork: Option<&TextureHandle>,
) -> Option<crate::platform::media::Action> {
    paint_media_strip(ui, rect, light, media, artwork, false)
}

fn paint_media_strip(
    ui: &mut Ui,
    rect: Rect,
    light: bool,
    media: &crate::platform::media::NowPlaying,
    artwork: Option<&TextureHandle>,
    popup: bool,
) -> Option<crate::platform::media::Action> {
    use crate::platform::media::Action;
    let layout = if popup {
        MediaLayout::with_artwork(rect.shrink2(vec2(6., 4.)), 48.)?
    } else {
        MediaLayout::new(rect)?
    };
    let palette = if popup {
        quick_palette(light)
    } else {
        Palette::new(light)
    };
    let mut child = sub_ui(ui, rect);
    let painter = child.painter();
    if popup {
        quick_module(painter, rect, palette);
    } else {
        let radius = (rect.height() * 0.45).min(20.0);
        painter.rect_filled(
            rect,
            radius,
            if light {
                Color32::from_rgb(242, 242, 247)
            } else {
                Color32::from_rgb(44, 44, 48)
            },
        );
        painter.rect_stroke(
            rect,
            radius,
            Stroke::new(0.7_f32, palette.border.gamma_multiply(0.65)),
        );
    }

    let title = media
        .title
        .lines()
        .next()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("Now playing");
    let artist = media
        .artist
        .lines()
        .next()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(media.source_name.as_str());
    if let Some(area) = layout.artwork {
        painter.rect_filled(area, 7.0, palette.tile);
        if let Some(texture) = artwork {
            let [w, h] = texture.size();
            let scale = (area.width() / w.max(1) as f32).min(area.height() / h.max(1) as f32);
            let image =
                Rect::from_center_size(area.center(), vec2(w as f32 * scale, h as f32 * scale));
            painter.image(
                texture.id(),
                image,
                Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        } else {
            let c = area.center();
            let k = area.width().min(area.height()) / 36.0;
            painter.circle_filled(c + vec2(-3., 6.) * k, 4.0 * k, palette.muted);
            painter.line_segment(
                [c + vec2(0., 6.) * k, c + vec2(0., -8.) * k],
                Stroke::new(2.3 * k, palette.muted),
            );
            painter.line_segment(
                [c + vec2(0., -8.) * k, c + vec2(8., -5.) * k],
                Stroke::new(2.3 * k, palette.muted),
            );
        }
    }
    if let Some(r) = layout.title {
        fitted(painter, r, title, 13.0, palette.text);
    }
    if let Some(r) = layout.artist {
        fitted(painter, r, artist, 10.5, palette.muted);
    }

    let previous = layout.previous.is_some_and(|r| {
        transport_button(
            &mut child,
            r,
            palette,
            Action::Previous,
            media.can_previous,
            false,
            "Previous track",
        )
    });
    let toggle = if media.playing {
        Action::Pause
    } else {
        Action::Play
    };
    let label = format!(
        "{} · {}",
        if media.playing { "Pause" } else { "Play" },
        title
    );
    let play_pause = transport_button(
        &mut child,
        layout.play_pause,
        palette,
        toggle,
        media.can_play_pause,
        true,
        &label,
    );
    let next = layout.next.is_some_and(|r| {
        transport_button(
            &mut child,
            r,
            palette,
            Action::Next,
            media.can_next,
            false,
            "Next track",
        )
    });
    if previous {
        Some(Action::Previous)
    } else if play_pause {
        Some(toggle)
    } else if next {
        Some(Action::Next)
    } else {
        None
    }
}

/// Shared geometry for paint and hit targets. On unusually narrow displays,
/// switch to one column and scroll; never squish labels or overlap modules.
struct QuickLayout {
    x: f32,
    w: f32,
    y: f32,
    stacked: bool,
}
impl QuickLayout {
    const PAD: f32 = 12.;
    const GAP: f32 = 8.;
    const STACKED_EXTRA: f32 = 112.;
    fn height_for_width(width: f32) -> f32 {
        QUICK_HEIGHT
            + if width < 330. {
                Self::STACKED_EXTRA
            } else {
                0.
            }
    }
    fn new(rect: Rect) -> Self {
        Self {
            x: rect.left() + Self::PAD,
            w: (rect.width() - 2. * Self::PAD).max(1.),
            y: rect.top(),
            stacked: rect.width() < 330.,
        }
    }
    fn header(&self) -> Rect {
        Rect::from_min_size(pos2(self.x, self.y + 10.), vec2(self.w, 24.))
    }
    fn tile_rect(&self, col: usize, row: usize) -> Rect {
        let left_w = (self.w - Self::GAP) * 0.55;
        let (x, w, top, height, step) = match (self.stacked, row) {
            (true, 0) => (self.x, self.w, 42., 52., 52.),
            (true, _) => (self.x, self.w, 154., 48., 56.),
            (false, 0) => (self.x, left_w, 42., 52., 52.),
            (false, _) => (
                self.x + left_w + Self::GAP,
                self.w - left_w - Self::GAP,
                42.,
                48.,
                56.,
            ),
        };
        Rect::from_min_size(pos2(x, self.y + top + col as f32 * step), vec2(w, height))
    }
    fn slider_card(&self, row: usize) -> Rect {
        let top = 154.
            + row as f32 * 70.
            + if self.stacked {
                Self::STACKED_EXTRA
            } else {
                0.
            };
        Rect::from_min_size(pos2(self.x, self.y + top), vec2(self.w, 62.))
    }
    fn slider_rect(&self, row: usize) -> Rect {
        let card = self.slider_card(row);
        Rect::from_min_max(
            pos2(card.left() + 43., card.top() + 29.),
            pos2(card.right() - 40., card.top() + 56.),
        )
    }
    fn leading_button(&self, row: usize) -> Rect {
        let card = self.slider_card(row);
        Rect::from_center_size(pos2(card.left() + 22., card.top() + 42.5), vec2(29., 29.))
    }
    fn trailing_button(&self, row: usize) -> Rect {
        let card = self.slider_card(row);
        Rect::from_center_size(pos2(card.right() - 21., card.top() + 42.5), vec2(27., 27.))
    }
    fn media_rect(&self, bounds: Rect) -> Rect {
        let top = bounds.top() + Self::height_for_width(bounds.width()) - 4.;
        Rect::from_min_size(pos2(self.x, top), vec2(self.w, QUICK_MEDIA_HEIGHT - 8.))
    }
}

fn quick_palette(light: bool) -> Palette {
    let mut p = Palette::new(light);
    // Neutral material, not the previous opaque blue cards. Near-opaque
    // shell keeps text legible over bright and patterned wallpapers.
    if light {
        p.panel = Color32::from_rgba_unmultiplied(244, 247, 252, 250);
        p.tile = Color32::from_white_alpha(153);
        p.border = Color32::from_black_alpha(42);
        p.text = Color32::from_rgb(32, 32, 35);
        p.muted = Color32::from_rgb(86, 87, 92);
        p.accent = Color32::from_rgb(22, 111, 219);
    } else {
        p.panel = Color32::from_rgba_unmultiplied(26, 32, 42, 250);
        p.tile = Color32::from_white_alpha(23);
        p.border = Color32::from_white_alpha(53);
        p.text = Color32::from_rgb(246, 246, 248);
        p.muted = Color32::from_rgb(181, 182, 188);
        p.accent = Color32::from_rgb(35, 124, 237);
    }
    p.on_accent = Color32::WHITE;
    p
}

fn paint_quick_shell(painter: &Painter, rect: Rect, p: Palette) {
    painter.rect_filled(rect, QUICK_RADIUS, p.panel);
    painter.rect_stroke(rect, QUICK_RADIUS, Stroke::new(1.0_f32, p.border));
    // One quiet edge highlight: no gradient or fake specular streaks.
    let inset = rect.shrink(1.);
    if inset.is_positive() {
        painter.rect_stroke(
            inset,
            QUICK_RADIUS - 1.,
            Stroke::new(
                0.6_f32,
                Color32::from_white_alpha(if quick_light(p) { 120 } else { 14 }),
            ),
        );
    }
}

/// Draw Control Center without side effects unless a control is acted on.
#[cfg(test)]
pub fn quick(ui: &mut Ui, rect: Rect, state: State<'_>, out: &mut Vec<Command>) {
    let _ = quick_with_media(ui, rect, state, false, false, None, None, out);
}

pub fn quick_with_media(
    ui: &mut Ui,
    rect: Rect,
    state: State<'_>,
    native_glass: bool,
    show_media: bool,
    media: Option<&crate::platform::media::NowPlaying>,
    artwork: Option<&TextureHandle>,
    out: &mut Vec<Command>,
) -> Option<crate::platform::media::Action> {
    let media_h = if show_media { QUICK_MEDIA_HEIGHT } else { 0. };
    let height = QuickLayout::height_for_width(rect.width()) + media_h;
    let light = state.light;
    let mut p = quick_palette(light);
    if native_glass {
        // Reduce tint only when a native acrylic surface is underneath.
        p.panel = if light {
            Color32::from_rgba_unmultiplied(240, 246, 255, 155)
        } else {
            Color32::from_rgba_unmultiplied(24, 32, 45, 185)
        };
    }
    paint_quick_shell(ui.painter(), rect, p);
    let mut render = |ui: &mut Ui, bounds: Rect| {
        let l = QuickLayout::new(bounds);
        quick_content(ui, &l, &state, out);
        if !show_media {
            return None;
        }
        let card = l.media_rect(bounds);
        if let Some(media) = media {
            paint_media_strip(ui, card, light, media, artwork, true)
        } else {
            use crate::platform::media::Action;
            quick_module(ui.painter(), card, p);
            if let Some(layout) = MediaLayout::with_artwork(card.shrink2(vec2(6., 4.)), 48.) {
                if let Some(r) = layout.artwork {
                    ui.painter().rect_filled(r, 7., quick_icon_background(p));
                    let center = r.center();
                    ui.painter()
                        .circle_filled(center + vec2(-4., 6.), 4., p.muted);
                    ui.painter().line_segment(
                        [center + vec2(0., 6.), center + vec2(0., -8.)],
                        Stroke::new(2.0_f32, p.muted),
                    );
                    ui.painter().line_segment(
                        [center + vec2(0., -8.), center + vec2(7., -5.)],
                        Stroke::new(2.0_f32, p.muted),
                    );
                }
                if let Some(r) = layout.title {
                    fitted(ui.painter(), r, "Nothing playing", 13., p.muted);
                }
                let dim = p.muted.gamma_multiply(0.55);
                if let Some(r) = layout.previous {
                    media_glyph(ui.painter(), r.center(), Action::Previous, dim);
                }
                media_glyph(ui.painter(), layout.play_pause.center(), Action::Play, dim);
                if let Some(r) = layout.next {
                    media_glyph(ui.painter(), r.center(), Action::Next, dim);
                }
            }
            None
        }
    };
    if rect.height() >= height - 0.5 {
        let mut child = sub_ui(ui, rect);
        return render(&mut child, rect);
    }
    let bounds = rect.shrink(4.);
    let mut body = sub_ui(ui, bounds);
    ScrollArea::vertical()
        .id_salt("quick-small")
        .max_height(bounds.height())
        .auto_shrink([false, false])
        .show(&mut body, |ui| {
            let width = ui.available_width();
            let height = QuickLayout::height_for_width(width) + media_h;
            let (r, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
            let mut child = sub_ui(ui, r);
            render(&mut child, r)
        })
        .inner
}

fn quick_content(ui: &mut Ui, l: &QuickLayout, state: &State<'_>, out: &mut Vec<Command>) {
    let p = quick_palette(state.light);
    let header = l.header();
    let settings = Rect::from_center_size(
        pos2(header.right() - 12., header.center().y),
        vec2(24., 24.),
    );
    let title = Rect::from_min_max(header.min, pos2(settings.left() - 5., header.bottom()));
    if let Some(notice) = state.notice {
        let color = if notice.starts_with("Failed") {
            p.danger
        } else {
            p.text
        };
        fitted(ui.painter(), title, notice, 11.5, color);
        let details = match error_suggestion(notice) {
            Some(hint) => format!("{notice}\n\nWhat to try: {hint}"),
            None => notice.to_owned(),
        };
        ui.interact(title, Id::new("quick-notice"), Sense::hover())
            .on_hover_text(details);
    } else {
        // A single restrained heading; no redundant status chips.
        fitted(ui.painter(), title, "Control Center", 14., p.text);
    }
    if quick_icon_button(
        ui,
        settings,
        p,
        "quick-settings",
        Icon::Gear,
        true,
        "CleanDock Settings",
    ) {
        out.push(Command::Settings);
    }
    quick_tiles(ui, p, l, state, out);
    quick_sliders(ui, p, l, state, out);
}

/// Wi-Fi tile contents: `(name, subtitle)`.
fn wifi_summary(state: &State<'_>) -> (String, String) {
    let name = state.net.ssid.clone().unwrap_or_else(|| "Wi-Fi".into());
    let sub = if state.net.ssid.is_some() {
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
    (name, sub)
}

/// Bluetooth tile contents: `(name, subtitle)`.
fn bluetooth_summary(radios: &RadioSnapshot) -> (String, String) {
    let name = radios
        .connected
        .first()
        .cloned()
        .unwrap_or_else(|| "Bluetooth".into());
    let sub = match radios.connected.len() {
        0 => match radios.bluetooth {
            Some(true) => "On",
            Some(false) => "Off",
            None => "Windows settings",
        }
        .into(),
        1 => "Connected".into(),
        n => format!("{n} connected"),
    };
    (name, sub)
}

fn quick_tiles(
    ui: &mut Ui,
    p: Palette,
    l: &QuickLayout,
    state: &State<'_>,
    out: &mut Vec<Command>,
) {
    let (wifi_name, wifi_sub) = wifi_summary(state);
    let wifi_sub = if wifi_name == "Wi-Fi" {
        wifi_sub
    } else {
        wifi_name
    };
    let (bt_name, bt_sub) = bluetooth_summary(state.radios);
    let bt_sub = if bt_name == "Bluetooth" {
        bt_sub
    } else {
        bt_name
    };
    let wifi_main = state
        .radios
        .wifi
        .map_or(Command::View(Page::Wifi), |on| Command::Wifi(!on));
    let bt_main = state
        .radios
        .bluetooth
        .map_or(Command::View(Page::Bluetooth), |on| Command::Bluetooth(!on));

    let wifi_rect = l.tile_rect(0, 0);
    let bt_rect = l.tile_rect(1, 0);
    quick_module(ui.painter(), wifi_rect.union(bt_rect), p);
    // Fine separator aligned with labels rather than splitting the whole card.
    let separator = if quick_light(p) {
        Color32::from_black_alpha(15)
    } else {
        Color32::from_white_alpha(19)
    };
    ui.painter().line_segment(
        [
            pos2(bt_rect.left() + 43., bt_rect.top()),
            pos2(bt_rect.right() - 12., bt_rect.top()),
        ],
        Stroke::new(1.0_f32, separator),
    );
    for (rect, t) in [
        (
            wifi_rect,
            Tile {
                id: "wifi",
                icon: Icon::Wifi,
                name: "Wi-Fi",
                subtitle: &wifi_sub,
                active: state.radios.wifi == Some(true) || state.net.ssid.is_some(),
                enabled: true,
                main: wifi_main,
                details: Some(Command::View(Page::Wifi)),
            },
        ),
        (
            bt_rect,
            Tile {
                id: "bt",
                icon: Icon::Bluetooth,
                name: "Bluetooth",
                subtitle: &bt_sub,
                active: state.radios.bluetooth == Some(true),
                enabled: true,
                main: bt_main,
                details: Some(Command::View(Page::Bluetooth)),
            },
        ),
    ] {
        tile(ui, rect, p, t, out);
    }
    use crate::platform::native_quick::Switch;
    for (col, id, icon, name, which, status, settings_uri) in [
        (
            0,
            "plane",
            Icon::Airplane,
            "Airplane mode",
            Switch::Airplane,
            state.native_switches.airplane,
            uri::AIRPLANE,
        ),
        (
            1,
            "night",
            Icon::Moon,
            "Night light",
            Switch::NightLight,
            state.native_switches.night_light,
            uri::NIGHT_LIGHT,
        ),
    ] {
        let rect = l.tile_rect(col, 1);
        quick_module(ui.painter(), rect, p);
        let pending = state.native_switches.pending;
        let subtitle = if pending == Some(which) {
            "Applying…"
        } else {
            // Cached status is last verified, not a live OS query. Clicking
            // always rereads the actual Windows state before toggling.
            match status {
                Some(true) => "Last seen on",
                Some(false) => "Last seen off",
                None => "Click to toggle",
            }
        };
        let main = Command::ToggleNative(which);
        tile(
            ui,
            rect,
            p,
            Tile {
                id,
                icon,
                name,
                subtitle,
                active: status == Some(true),
                enabled: pending.is_none(),
                main,
                details: None,
            },
            out,
        );
        if pending.is_none()
            && ui.input(|i| {
                i.pointer.secondary_clicked()
                    && i.pointer
                        .interact_pos()
                        .is_some_and(|pos| rect.contains(pos))
            })
        {
            out.push(Command::Uri(settings_uri));
        }
    }
}

/// Pill-shaped track and thumb with the same geometry for pointer and keyboard
/// input. No native-shell changes: only emit actual user-driven commands.
fn quick_level(
    ui: &mut Ui,
    rect: Rect,
    p: Palette,
    id: &'static str,
    name: &'static str,
    value: Option<u8>,
) -> Option<u8> {
    let enabled = value.is_some();
    let response = ui.interact(
        rect,
        Id::new(("quick-level", id)),
        if enabled {
            Sense::click_and_drag()
        } else {
            Sense::hover()
        },
    );
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Slider, enabled, name));
    let radius = 10.;
    let x0 = rect.left() + radius;
    let x1 = (rect.right() - radius).max(x0 + 1.);
    let current = value.unwrap_or(0).min(100);
    let mut next = current;
    if enabled {
        if response.clicked() || response.drag_started() {
            response.request_focus();
        }
        if response.clicked() || response.dragged() || response.is_pointer_button_down_on() {
            if let Some(pos) = response.interact_pointer_pos() {
                next = (((pos.x - x0) / (x1 - x0)).clamp(0., 1.) * 100.).round() as u8;
            }
        }
        if response.has_focus() {
            let change = ui.input(|i| {
                let up = i.key_pressed(Key::ArrowRight) || i.key_pressed(Key::ArrowUp);
                let down = i.key_pressed(Key::ArrowLeft) || i.key_pressed(Key::ArrowDown);
                if i.key_pressed(Key::Home) {
                    -100
                } else if i.key_pressed(Key::End) {
                    100
                } else if up {
                    5
                } else if down {
                    -5
                } else {
                    0
                }
            });
            next = (next as i16 + change).clamp(0, 100) as u8;
        }
    }
    let painter = ui.painter();
    let cy = rect.center().y;
    let track = Rect::from_min_max(pos2(rect.left(), cy - 8.), pos2(rect.right(), cy + 8.));
    let rail = if quick_light(p) {
        Color32::from_black_alpha(32)
    } else {
        Color32::from_black_alpha(61)
    };
    painter.rect_filled(track, 8., rail);
    if enabled {
        let knob = x0 + (x1 - x0) * (next as f32 / 100.);
        let fill = if quick_light(p) {
            Color32::from_rgb(255, 255, 255)
        } else {
            Color32::from_rgb(223, 224, 228)
        };
        let selected = Rect::from_min_max(track.min, pos2(knob, track.bottom()));
        if selected.is_positive() {
            painter.rect_filled(selected, 8., fill);
        }
        let c = pos2(knob, cy);
        painter.circle_filled(
            c + vec2(0., 1.),
            radius + 0.4,
            Color32::from_black_alpha(20),
        );
        painter.circle_filled(c, radius, Color32::WHITE);
        painter.circle_stroke(
            c,
            radius,
            Stroke::new(0.65_f32, Color32::from_black_alpha(32)),
        );
        if response.has_focus() {
            focus_ring(painter, rect, 13., p);
        }
        response
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(format!("{name}: {next}%"));
    } else {
        fitted(
            painter,
            rect.shrink2(vec2(8., 0.)),
            "Unavailable",
            10.5,
            p.muted,
        );
        response.on_hover_text(format!("{name} is unavailable on this device"));
    }
    enabled.then_some(next)
}

fn quick_sliders(
    ui: &mut Ui,
    p: Palette,
    l: &QuickLayout,
    state: &State<'_>,
    out: &mut Vec<Command>,
) {
    let audio = state.audio;
    let volume = audio
        .available
        .then(|| (audio.level * 100.).round().clamp(0., 100.) as u8);
    for (row, title, id, current, icon, details, tip) in [
        (
            0,
            "Display",
            "brightness",
            state.brightness,
            Icon::Sun,
            Page::Display,
            "Display settings",
        ),
        (
            1,
            "Sound",
            "volume",
            volume,
            if audio.muted {
                Icon::Mute
            } else {
                Icon::Volume
            },
            Page::Sound,
            "Choose audio output",
        ),
    ] {
        let card = l.slider_card(row);
        quick_module(ui.painter(), card, p);
        let title_rect = Rect::from_min_max(
            pos2(card.left() + 12., card.top() + 6.),
            pos2(card.right() - 63., card.top() + 25.),
        );
        fitted(ui.painter(), title_rect, title, 13., p.text);
        if row == 0 {
            glyph(
                ui.painter(),
                l.leading_button(row).center(),
                icon,
                if current.is_some() { p.text } else { p.muted },
            );
        } else if quick_icon_button(
            ui,
            l.leading_button(row),
            p,
            "mute",
            icon,
            audio.available,
            if audio.muted { "Unmute" } else { "Mute" },
        ) {
            out.push(Command::Mute);
        }
        let next = quick_level(ui, l.slider_rect(row), p, id, title, current);
        if next != current {
            if let Some(n) = next {
                if row == 0 {
                    out.push(Command::Brightness(n));
                } else {
                    out.push(Command::Volume(n as f32 / 100.));
                }
            }
        }
        // Values sit in the module's title line, never on the draggable track.
        if let Some(n) = next {
            text(
                ui.painter(),
                pos2(card.right() - 12., card.top() + 15.5),
                Align2::RIGHT_CENTER,
                &format!("{n}%"),
                11.,
                p.muted,
            );
        }
        let output_tip = if row == 1 && !audio.device.trim().is_empty() {
            format!("{tip} · {}", audio.device)
        } else {
            tip.to_owned()
        };
        if quick_icon_button(
            ui,
            l.trailing_button(row),
            p,
            if row == 0 {
                "display-details"
            } else {
                "sound-details"
            },
            Icon::Chevron,
            true,
            &output_tip,
        ) {
            out.push(Command::View(details));
        }
    }
}

// ---------------------------------------------------------------------------
// CleanDock settings
// ---------------------------------------------------------------------------

fn mb(bytes: u64) -> f64 {
    bytes as f64 / 1_048_576.0
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
enum InfoPage {
    #[default]
    Home,
    First,
    Second,
    Fourth,
    Fifth,
}

fn required_artwork() -> [(&'static str, &'static [u8]); 10] {
    [
        (
            "Start",
            include_bytes!(concat!(env!("OUT_DIR"), "/cleandock-startmenu.ico")).as_slice(),
        ),
        ("Settings light", settings_app_artwork(true).1),
        ("Settings dark", settings_app_artwork(false).1),
        (
            "General",
            include_bytes!(concat!(env!("OUT_DIR"), "/SettingsGeneral-Icon.ico")).as_slice(),
        ),
        (
            "Updates",
            include_bytes!(concat!(env!("OUT_DIR"), "/SettingsSoftware-Icon.ico")).as_slice(),
        ),
        (
            "About",
            include_bytes!(concat!(env!("OUT_DIR"), "/SettingAbout-Icon.ico")).as_slice(),
        ),
        (
            "Check light",
            include_bytes!(concat!(env!("OUT_DIR"), "/CheckForUpdsBlack.ico")).as_slice(),
        ),
        (
            "Check dark",
            include_bytes!(concat!(env!("OUT_DIR"), "/CheckForUpdsIconWhite.ico")).as_slice(),
        ),
        (
            "Desktop light",
            include_bytes!(concat!(env!("OUT_DIR"), "/DesktopDockDark.ico")).as_slice(),
        ),
        (
            "Desktop dark",
            include_bytes!(concat!(env!("OUT_DIR"), "/DesktopDockWhite.ico")).as_slice(),
        ),
    ]
}

pub(crate) fn invalid_embedded_artwork() -> &'static [&'static str] {
    static INVALID: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
    INVALID
        .get_or_init(|| {
            required_artwork()
                .into_iter()
                .filter_map(|(name, bytes)| {
                    ::image::load_from_memory_with_format(bytes, ::image::ImageFormat::Ico)
                        .is_err()
                        .then_some(name)
                })
                .collect()
        })
        .as_slice()
}

#[cfg(test)]
#[test]
fn required_release_artwork_decodes() {
    if option_env!("CLEANDOCK_REQUIRE_ICONS") == Some("1") {
        assert!(
            invalid_embedded_artwork().is_empty(),
            "{:?}",
            invalid_embedded_artwork()
        );
    }
}

#[cfg(test)]
#[test]
fn known_conflict_names_are_matched_exactly() {
    assert_eq!(conflicting_app(Path::new("TaskbarX.exe")), Some("TaskbarX"));
    assert_eq!(conflicting_app(Path::new("NotTaskbarX.exe")), None);
}

fn themed_settings_icon(p: Palette, desktop: bool) -> (&'static str, &'static [u8]) {
    match (desktop, quick_light(p)) {
        (true, true) => (
            "desktop-light",
            include_bytes!(concat!(env!("OUT_DIR"), "/DesktopDockDark.ico")),
        ),
        (true, false) => (
            "desktop-dark",
            include_bytes!(concat!(env!("OUT_DIR"), "/DesktopDockWhite.ico")),
        ),
        (false, true) => (
            "check-update-light",
            include_bytes!(concat!(env!("OUT_DIR"), "/CheckForUpdsBlack.ico")),
        ),
        (false, false) => (
            "check-update-dark",
            include_bytes!(concat!(env!("OUT_DIR"), "/CheckForUpdsIconWhite.ico")),
        ),
    }
}

fn paint_themed_settings_icon(painter: &Painter, rect: Rect, p: Palette, desktop: bool) -> bool {
    let (key, bytes) = themed_settings_icon(p, desktop);
    paint_embedded_icon(painter, rect, key, bytes)
        || (desktop
            && paint_embedded_icon(
                painter,
                rect,
                "desktop-legacy",
                include_bytes!(concat!(env!("OUT_DIR"), "/SettingsDesktop-Icon.ico")),
            ))
}

fn info_navigation(
    ui: &mut Ui,
    p: Palette,
    key: &str,
    title: &str,
    description: &str,
    artwork: &[u8],
    entries: &[(InfoPage, &str, Icon)],
    animate: bool,
) -> InfoPage {
    let id = Id::new(key);
    let previous = ui
        .ctx()
        .data_mut(|d| d.get_temp::<InfoPage>(id).unwrap_or_default());
    let mut page = previous;
    if page != InfoPage::Home && ui.button(format!("‹ {title}")).clicked() {
        page = InfoPage::Home;
    }
    if page == InfoPage::Home {
        ui.vertical_centered(|ui| {
            ui.add_space(12.0);
            let (rect, _) = ui.allocate_exact_size(vec2(82.0, 82.0), Sense::hover());
            if !paint_embedded_icon(ui.painter(), rect, title, artwork) {
                ui.painter().rect_filled(rect, 18.0, p.tile);
                glyph(ui.painter(), rect.center(), Icon::Gear, p.text);
            }
            ui.label(RichText::new(title).size(28.0).strong().color(p.text));
            ui.label(RichText::new(description).size(13.0).color(p.muted));
            ui.add_space(18.0);
        });
        for &(target, label, icon) in entries {
            if settings_nav_row(ui, p, label, icon) {
                page = target;
                ui.ctx().request_repaint();
            }
        }
    }
    let now = ui.ctx().input(|i| i.time);
    let started = ui.ctx().data_mut(|d| {
        let started = if previous != page {
            now
        } else {
            d.get_temp::<f64>(id.with("transition")).unwrap_or(now)
        };
        d.insert_temp(id.with("transition"), started);
        d.insert_temp(id, page);
        started
    });
    if previous != page {
        ui.ctx().request_repaint();
    }
    if animate && page != InfoPage::Home {
        let progress = ((now - started) / 0.16).clamp(0.0, 1.0) as f32;
        ui.set_opacity(0.75 + 0.25 * progress);
        if progress < 1.0 {
            ui.ctx().request_repaint();
        }
    }
    // Draw a newly selected page on the next frame, not beneath the home buttons.
    if previous == InfoPage::Home {
        InfoPage::Home
    } else {
        page
    }
}

fn update_status_ui(ui: &mut Ui, p: Palette, update: &UpdateStatus, out: &mut Vec<Command>) {
    ui.label(
        RichText::new(format!("Installed version {}", env!("CARGO_PKG_VERSION")))
            .size(14.0)
            .color(p.muted),
    );
    Frame::none()
        .fill(p.panel)
        .stroke(Stroke::new(1.0_f32, p.border))
        .rounding(10.0)
        .inner_margin(14.0)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            match update {
                UpdateStatus::Idle => {
                    ui.label(
                        RichText::new("Ready to check for updates")
                            .size(20.0)
                            .strong()
                            .color(p.text),
                    );
                    msg(ui, p, "Check for the latest stable version of CleanDock.");
                }
                UpdateStatus::Unconfigured => {
                    ui.label(
                        RichText::new("Updates not configured")
                            .size(20.0)
                            .strong()
                            .color(p.text),
                    );
                    msg(ui, p, "Set the GitHub repository when building CleanDock.");
                }
                UpdateStatus::Checking => {
                    ui.horizontal(|ui| {
                        ui.add(Spinner::new().size(26.0).color(p.accent));
                        ui.label(
                            RichText::new("Checking for updates…")
                                .size(20.0)
                                .strong()
                                .color(p.text),
                        );
                    });
                    msg(ui, p, "Looking for a newer stable release.");
                }
                UpdateStatus::Current => {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::hover());
                        let green = if p.text == Color32::BLACK {
                            Color32::from_rgb(26, 125, 68)
                        } else {
                            Color32::from_rgb(91, 210, 143)
                        };
                        ui.painter()
                            .circle_stroke(r.center(), 11.0, Stroke::new(1.8_f32, green));
                        ui.painter().add(Shape::line(
                            vec![
                                r.center() + vec2(-5., 0.),
                                r.center() + vec2(-1., 4.),
                                r.center() + vec2(6., -4.),
                            ],
                            Stroke::new(2.0_f32, green),
                        ));
                        ui.label(
                            RichText::new("You're up to date")
                                .size(21.0)
                                .strong()
                                .color(p.text),
                        );
                    });
                    msg(ui, p, "You have the latest stable release.");
                }
                UpdateStatus::Available(release) => {
                    ui.label(
                        RichText::new(format!("Version {} is available", release.version))
                            .size(20.0)
                            .strong()
                            .color(p.accent),
                    );
                    msg(
                        ui,
                        p,
                        &format!("{:.1} MB · Windows installer", mb(release.setup_size)),
                    );
                    if ui.button("Update Now…").clicked() {
                        out.push(Command::InstallUpdate);
                    }
                    msg(
                        ui,
                        p,
                        "Your settings and pinned apps are kept when setup finishes.",
                    );
                }
                UpdateStatus::Downloading {
                    release,
                    received,
                    total,
                } => {
                    ui.label(
                        RichText::new(format!("Downloading version {}", release.version))
                            .strong()
                            .color(p.text),
                    );
                    ui.add(ProgressBar::new(update.progress().unwrap_or(0.0)).show_percentage());
                    msg(
                        ui,
                        p,
                        &format!("{:.1} / {:.1} MB", mb(*received), mb(*total)),
                    );
                    if ui.button("Cancel download").clicked() {
                        out.push(Command::CancelUpdate);
                    }
                }
                UpdateStatus::Cancelling => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Cancelling download…");
                    });
                }
                UpdateStatus::InstallerOpen => {
                    ui.label("Installer open. Follow the setup instructions to finish.");
                }
                UpdateStatus::Finished(message) => {
                    ui.label(message);
                }
                UpdateStatus::Failed(message) => {
                    ui.label(
                        RichText::new("Couldn't check or install updates")
                            .strong()
                            .color(p.danger),
                    );
                    ui.label(message);
                    show_error_suggestion(ui, p, message);
                }
            }
        });
    ui.add_space(6.0);
    let can_check = !update.busy() && !REPO.is_empty();
    ui.horizontal(|ui| {
        let (icon_rect, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
        if !paint_themed_settings_icon(ui.painter(), icon_rect, p, false) {
            glyph(ui.painter(), icon_rect.center(), Icon::Refresh, p.text);
        }
        if ui
            .add_enabled(can_check, Button::new("Check for updates"))
            .clicked()
        {
            out.push(Command::CheckUpdates);
        }
    });
    ui.label(
        RichText::new("Downloads are checked against the release SHA-256 before setup opens.")
            .small()
            .color(p.muted),
    );
}

fn updates_ui(
    ui: &mut Ui,
    p: Palette,
    settings: &mut Settings,
    update: &UpdateStatus,
    out: &mut Vec<Command>,
) {
    let page = info_navigation(
        ui,
        p,
        "updates-subpage",
        "Software Updates",
        "Keep CleanDock up to date.",
        include_bytes!(concat!(env!("OUT_DIR"), "/SettingsSoftware-Icon.ico")),
        &[
            (InfoPage::First, "Check for Updates", Icon::Refresh),
            (InfoPage::Second, "Update preferences", Icon::Sliders),
            (InfoPage::Fourth, "Release Notes", Icon::Chevron),
        ],
        settings.animations && !settings.reduced_motion && !settings.low_resource_mode,
    );
    match page {
        InfoPage::First => update_status_ui(ui, p, update, out),
        InfoPage::Second => {
            settings_card(ui, p, "Automatic updates", |ui| {
                resettable_switch(
                    ui,
                    p,
                    &mut settings.auto_check_updates,
                    factory_settings().auto_check_updates,
                    "Automatically check for updates",
                );
                msg(
                    ui,
                    p,
                    "Dock update alerts are managed in General → Notifications.",
                );
            });
            settings_card(ui, p, "Update channel", |ui| {
                ui.add_enabled_ui(!update.busy(), |ui| {
            setting_heading(ui, p, &mut settings.beta_updates, factory_settings().beta_updates, "Release channel");
            ui.radio_value(&mut settings.beta_updates, false, "Stable (recommended)");
            ui.radio_value(&mut settings.beta_updates, true, "Preview / beta");
            if settings.beta_updates {
                msg(ui, p, "Preview releases may contain bugs. Downloads still require verified installers and checksums.");
            }
            if ui.button("Reset update preferences").clicked() {
                settings.beta_updates = false;
                settings.auto_check_updates = Settings::default().auto_check_updates;
                settings.update_notifications = Settings::default().update_notifications;
            }
        });
                msg(ui, p, "A local preferences backup is created before installation. Changing channels requires a new update check.");
            });
            if ui.button("Manage installed apps").clicked() {
                out.push(Command::Uri(uri::APPS));
            }
            ui.label(
                RichText::new(
                    "Downloads are checked against the release SHA-256 before setup opens.",
                )
                .small()
                .color(p.muted),
            );
        }
        InfoPage::Fourth => {
            changelog_ui::show(ui, p, update);
            ui.separator();
            if !REPO.is_empty() {
                ui.hyperlink_to(
                    "View GitHub releases",
                    format!("https://github.com/{REPO}/releases"),
                );
            }
        }
        _ => {}
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum SettingsTab {
    #[default]
    System,
    Appearance,
    Updates,
    About,
}
impl SettingsTab {
    const ALL: [Self; 4] = [Self::System, Self::Appearance, Self::Updates, Self::About];
    fn label(self) -> &'static str {
        match self {
            Self::System => "General",
            Self::Appearance => "Desktop & Dock",
            Self::Updates => "Software Updates",
            Self::About => "About",
        }
    }

    fn description(self) -> &'static str {
        match self {
            Self::System => "Broad system-wide preferences",
            Self::Appearance => "Core interface/layout settings",
            Self::Updates => "App updates",
            Self::About => "Information about CleanDock & more.",
        }
    }
}

/// Read-only device summary, collected once off the UI thread.
fn device_summary() -> Option<&'static Vec<(String, String)>> {
    use std::sync::{Once, OnceLock};
    static START: Once = Once::new();
    static DATA: OnceLock<Vec<(String, String)>> = OnceLock::new();
    START.call_once(|| {
        std::thread::spawn(|| {
            let mut rows = Vec::new();
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                let script = r#"$ErrorActionPreference='Stop'; $c=Get-CimInstance Win32_ComputerSystem; $o=Get-CimInstance Win32_OperatingSystem; $p=Get-CimInstance Win32_Processor | Select-Object -First 1; $g=Get-CimInstance Win32_VideoController | Select-Object -ExpandProperty Name; $d=Get-CimInstance Win32_LogicalDisk -Filter ("DeviceID='"+$env:SystemDrive+"'"); [ordered]@{'Device name'=$c.Name;'Model'=($c.Manufacturer+' '+$c.Model);'Processor'=$p.Name;'Graphics'=($g -join ', ');'Memory'=('{0:N1} GB' -f ($c.TotalPhysicalMemory/1GB));'Windows'=($o.Caption+' (build '+$o.BuildNumber+')');'System type'=$o.OSArchitecture;'System drive'=('{0:N1} GB available of {1:N1} GB' -f ($d.FreeSpace/1GB),($d.Size/1GB))} | ConvertTo-Json -Compress"#;
                let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
                let powershell = std::path::PathBuf::from(root)
                    .join("System32/WindowsPowerShell/v1.0/powershell.exe");
                if let Ok(output) = std::process::Command::new(powershell)
                    .args(["-NoProfile", "-NonInteractive", "-Command", script])
                    .creation_flags(0x08000000).output() {
                    if output.status.success() {
                        if let Ok(data) = serde_json::from_slice::<serde_json::Value>(&output.stdout) {
                            for key in ["Device name", "Model", "Processor", "Graphics", "Memory", "Windows", "System type", "System drive"] {
                                if let Some(value) = data.get(key).and_then(|v| v.as_str()) {
                                    rows.push((key.to_owned(), value.to_owned()));
                                }
                            }
                        }
                    }
                }
            }
            let _ = DATA.set(rows);
        });
    });
    DATA.get()
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Compatibility {
    pub brightness: bool,
    pub acrylic: Option<bool>,
    pub airplane: Option<bool>,
    pub night_light: Option<bool>,
    pub safe_mode: bool,
    pub monitors: usize,
}

pub(crate) fn set_compatibility(ctx: &Context, value: Compatibility) {
    ctx.data_mut(|d| d.insert_temp(Id::new("cleandock-compatibility"), value));
}

static DIAGNOSTIC_LOGGING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
static STARTED_AT: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
static WORKERS_READY: std::sync::OnceLock<std::time::Duration> = std::sync::OnceLock::new();
static FIRST_FRAME: std::sync::OnceLock<std::time::Duration> = std::sync::OnceLock::new();
static CONFLICTS: std::sync::Mutex<ConflictSources> = std::sync::Mutex::new(ConflictSources {
    windows: Vec::new(),
    background: Vec::new(),
});

pub(crate) fn start_measurement() {
    let _ = STARTED_AT.set(std::time::Instant::now());
}

pub(crate) fn record_workers_ready() {
    if let Some(start) = STARTED_AT.get() {
        let _ = WORKERS_READY.set(start.elapsed());
    }
}

pub(crate) fn record_first_frame() {
    if let Some(start) = STARTED_AT.get() {
        let _ = FIRST_FRAME.set(start.elapsed());
    }
}

pub(crate) fn set_diagnostic_logging(enabled: bool) {
    use std::sync::atomic::Ordering;
    if DIAGNOSTIC_LOGGING.swap(enabled, Ordering::Relaxed) && !enabled {
        diagnostics_log()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }
}

fn conflicting_app(exe: &Path) -> Option<&'static str> {
    crate::platform::compatibility::process_name(exe.file_name()?.to_str()?)
}

#[derive(Default)]
struct ConflictSources {
    windows: Vec<&'static str>,
    background: Vec<&'static str>,
}
impl ConflictSources {
    fn combined(&self) -> Vec<&'static str> {
        let mut found: Vec<_> = self
            .windows
            .iter()
            .chain(&self.background)
            .copied()
            .collect();
        found.sort_unstable();
        found.dedup();
        found
    }
}

fn set_conflict_source(found: Vec<&'static str>, background: bool) -> Option<String> {
    let mut state = CONFLICTS.lock().unwrap_or_else(|e| e.into_inner());
    let previous = state.combined();
    if background {
        state.background = found;
    } else {
        state.windows = found;
    }
    let current = state.combined();
    if previous == current || current.is_empty() {
        None
    } else {
        Some(format!("Possible taskbar conflict: {}. Consider Floating mode or disabling overlapping features.", current.join(", ")))
    }
}

pub(crate) fn update_conflict_warning(windows: &[AppWindow]) -> Option<String> {
    set_conflict_source(
        windows
            .iter()
            .filter_map(|w| conflicting_app(&w.exe))
            .collect(),
        false,
    )
}

pub(crate) fn update_background_conflicts(found: Vec<&'static str>) -> Option<String> {
    set_conflict_source(found, true)
}

pub(crate) fn has_conflict_warning() -> bool {
    let state = CONFLICTS.lock().unwrap_or_else(|e| e.into_inner());
    !state.windows.is_empty() || !state.background.is_empty()
}

fn conflict_warning() -> Option<String> {
    let found = CONFLICTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .combined();
    (!found.is_empty()).then(|| {
        format!(
            "Possible taskbar conflict: {}. Use Floating mode or disable overlapping features.",
            found.join(", ")
        )
    })
}

fn startup_summary() -> String {
    let duration = |value: Option<&std::time::Duration>| {
        value
            .map(|d| format!("{:.0} ms", d.as_secs_f64() * 1000.0))
            .unwrap_or_else(|| "Not recorded".into())
    };
    format!(
        "Startup to worker launch: {}\nStartup to first dock UI frame: {}",
        duration(WORKERS_READY.get()),
        duration(FIRST_FRAME.get())
    )
}

fn diagnostics_log() -> &'static std::sync::Mutex<std::collections::VecDeque<String>> {
    static LOG: std::sync::OnceLock<std::sync::Mutex<std::collections::VecDeque<String>>> =
        std::sync::OnceLock::new();
    LOG.get_or_init(|| std::sync::Mutex::new(std::collections::VecDeque::new()))
}
fn diagnostic_category(message: &str) -> Option<&'static str> {
    let lower = message.to_ascii_lowercase();
    if !(lower.contains("failed")
        || lower.contains("unavailable")
        || lower.contains("error")
        || lower.starts_with("recovery:")
        || lower.starts_with("possible taskbar conflict:"))
    {
        return None;
    }
    // Allowlist categories rather than attempting to strip secrets from free
    // text (paths, filenames, URLs and usernames can be hard to recognize).
    Some(if lower.contains("checksum") || lower.contains("digest") {
        "Update integrity check failed"
    } else if lower.contains("installer") || lower.contains("update") {
        "Update or installation issue"
    } else if lower.contains("watchdog") || lower.contains("taskbar") || lower.contains("explorer")
    {
        "Taskbar integration or recovery event"
    } else if lower.contains("safe mode") {
        "Safe mode active"
    } else if lower.contains("settings") || lower.contains("preferences") {
        "Preferences issue"
    } else if lower.contains("artwork") || lower.contains("icon") {
        "Artwork or icon issue"
    } else if lower.contains("wireless")
        || lower.contains("wi-fi")
        || lower.contains("bluetooth")
        || lower.contains("network")
    {
        "Connectivity issue"
    } else if lower.contains("audio") || lower.contains("brightness") || lower.contains("radio") {
        "System control issue"
    } else if lower.contains("notification") {
        "Notification integration issue"
    } else {
        "Other local reliability event"
    })
}

pub(crate) fn record_diagnostic(message: &str) {
    if !DIAGNOSTIC_LOGGING.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let Some(category) = diagnostic_category(message) else {
        return;
    };
    let mut log = diagnostics_log().lock().unwrap_or_else(|e| e.into_inner());
    if log.len() >= 20 {
        log.pop_front();
    }
    log.push_back(category.to_owned());
}

fn compatibility_rows(info: Compatibility) -> [(&'static str, &'static str); 5] {
    let switch = |v: Option<bool>| match v {
        Some(true) => "Confirmed on",
        Some(false) => "Confirmed off",
        None => "Not yet verified",
    };
    [
        (
            "Display brightness",
            if info.brightness {
                "Control available"
            } else {
                "Unavailable / not detected"
            },
        ),
        (
            "Control Center acrylic",
            match info.acrylic {
                Some(true) => "Native surface accepted",
                Some(false) => "Tint fallback",
                None => "Not yet tested",
            },
        ),
        ("Airplane mode", switch(info.airplane)),
        ("Night light", switch(info.night_light)),
        (
            "Notification counts",
            "Requires Windows permission and app support",
        ),
    ]
}

fn diagnostics_card(ui: &mut Ui, p: Palette) {
    let info = ui.ctx().data_mut(|d| {
        d.get_temp::<Compatibility>(Id::new("cleandock-compatibility"))
            .unwrap_or_default()
    });
    settings_card(ui, p, "Compatibility", |ui| {
        for (name, status) in compatibility_rows(info) {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(name).strong().color(p.text));
                ui.label(RichText::new(status).color(p.muted));
            });
        }
        msg(ui, p, "Brightness, acrylic and native switch support are detected at runtime. Unknown does not mean unsupported.");
    });
    settings_card(ui, p, "Diagnostics & support", |ui| {
        let mut report = format!(
            "CleanDock {}\nSafe mode: {}\nDisplays: {}\n",
            env!("CARGO_PKG_VERSION"),
            info.safe_mode,
            info.monitors
        );
        report.push_str(&format!(
            "Automatic safe mode: {}\n",
            crate::startup_health::automatic_safe_mode()
        ));
        let invalid = invalid_embedded_artwork();
        report.push_str(&format!(
            "Built-in artwork check: {}\n",
            if invalid.is_empty() {
                "OK".to_owned()
            } else {
                format!("Fallback active for {}", invalid.join(", "))
            }
        ));
        report.push_str(&format!(
            "Known taskbar conflict detected: {}\n",
            has_conflict_warning()
        ));
        for (name, status) in compatibility_rows(info) {
            report.push_str(&format!("{name}: {status}\n"));
        }
        report.push_str(&format!(
            "Build revision: {}\nBuild profile: {}\n{}\n",
            env!("CLEANDOCK_BUILD_REVISION"),
            if cfg!(debug_assertions) {
                "Debug"
            } else {
                "Release"
            },
            startup_summary()
        ));
        let log = diagnostics_log().lock().unwrap_or_else(|e| e.into_inner());
        report.push_str("\nRecent session diagnostics:\n");
        if log.is_empty() {
            report.push_str("None recorded.\n");
        } else {
            for line in log.iter() {
                report.push_str(line);
                report.push('\n');
            }
        }
        drop(log);
        ui.add(Label::new(RichText::new("Only allowlisted status categories are included; no usernames, file paths, device identifiers, notification messages or raw errors. Review before sharing. Nothing is uploaded automatically.").small().color(p.muted)).wrap());
        ui.label(startup_summary());
        if info.safe_mode && crate::startup_health::automatic_safe_mode() {
            msg(ui, p, "Startup recovery is active. If runtime-health.toml is unreadable, close CleanDock and rename that file; do not remove taskbar recovery journals.");
        }
        if let Some(warning) = conflict_warning() {
            ui.label(RichText::new(warning).color(p.danger));
        }
        ui.collapsing("View diagnostic report", |ui| {
            ui.add(Label::new(RichText::new(&report).monospace().small()).wrap());
        });
        ui.horizontal_wrapped(|ui| {
            if ui.button("Copy diagnostics").clicked() {
                ui.output_mut(|o| o.copied_text = report.clone());
            }
            if ui.button("Export diagnostics").clicked() {
                let path = crate::settings::dir().join("CleanDock-diagnostics.txt");
                let status = match crate::settings::write_atomic(&path, report.as_bytes()) {
                    Ok(()) => {
                        "Saved CleanDock-diagnostics.txt in your CleanDock preferences folder."
                            .to_owned()
                    }
                    Err(_) => {
                        "Could not save report. Check available space or use Copy diagnostics."
                            .to_owned()
                    }
                };
                ui.ctx()
                    .data_mut(|d| d.insert_temp(Id::new("diagnostic-export-status"), status));
            }
            if !REPO.is_empty() {
                ui.hyperlink_to(
                    "Report a problem",
                    format!("https://github.com/{REPO}/issues/new"),
                );
            }
        });
        if let Some(status) = ui
            .ctx()
            .data_mut(|d| d.get_temp::<String>(Id::new("diagnostic-export-status")))
        {
            msg(ui, p, &status);
        }
    });
}

pub(crate) fn welcome_window(
    ctx: &Context,
    settings: &Settings,
    light: bool,
    show_next: &mut bool,
) -> (bool, bool) {
    let p = Palette::new(light);
    let mut done = false;
    let mut open_settings = false;
    CentralPanel::default().frame(Frame::none().fill(p.panel).inner_margin(22.0)).show(ctx, |ui| {
        p.apply_settings(ui, light);
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.vertical_centered(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(80.0, 80.0), Sense::hover());
                settings_app_icon(ui.painter(), r.shrink(5.0), light, settings.icon_shape);
                ui.label(RichText::new("Welcome to CleanDock").size(28.0).strong().color(p.text));
                ui.label(RichText::new(format!("Version {}", env!("CARGO_PKG_VERSION"))).color(p.muted));
            });
            ui.add_space(8.0);
            settings_card(ui, p, "Make your desktop yours", |ui| {
                ui.label(RichText::new("Floating mode").strong().color(p.text));
                msg(ui, p, "Keep the Windows taskbar alongside your dock.");
                ui.label(RichText::new("Replacement mode").strong().color(p.text));
                msg(ui, p, "Choose this in Settings when you're ready to replace the Windows taskbar.");
                msg(ui, p, "Customize your dock, reveal it on hover, and explore Control Center.");
            });
            settings_switch(ui, p, show_next, "Show welcome screen when I open CleanDock");
            ui.horizontal_wrapped(|ui| {
                if ui.button("Continue").clicked() { done = true; }
                if ui.button("Open Settings").clicked() { open_settings = true; }
            });
        });
    });
    (done, open_settings)
}

pub(crate) fn open_release_notes(ctx: &Context) {
    ctx.data_mut(|d| d.insert_temp(Id::new("updates-subpage"), InfoPage::Fourth));
}

pub(crate) fn whats_new_window(ctx: &Context, settings: &Settings, light: bool) -> (bool, bool) {
    let p = Palette::new(light);
    ctx.set_visuals(p.settings_visuals(light));
    let mut done = false;
    let mut notes = false;
    TopBottomPanel::bottom("whats-new-actions")
        .frame(Frame::none().fill(p.tile).inner_margin(14.0))
        .show(ctx, |ui| {
            p.apply_settings(ui, light);
            ui.horizontal_wrapped(|ui| {
                if ui.button("Full release notes").clicked() {
                    notes = true;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add(
                            Button::new(
                                RichText::new("Continue to CleanDock")
                                    .strong()
                                    .color(p.on_accent),
                            )
                            .fill(p.accent),
                        )
                        .clicked()
                    {
                        done = true;
                    }
                });
            });
        });
    CentralPanel::default()
        .frame(Frame::none().fill(p.panel).inner_margin(20.0))
        .show(ctx, |ui| {
            p.apply_settings(ui, light);
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.vertical_centered(|ui| {
                        let (rect, _) = ui.allocate_exact_size(vec2(70.0, 70.0), Sense::hover());
                        settings_app_icon(ui.painter(), rect, light, settings.icon_shape);
                        ui.label(
                            RichText::new("What's new in CleanDock")
                                .size(25.0)
                                .strong()
                                .color(p.text),
                        );
                        ui.label(
                            RichText::new(format!("Version {} · Beta", env!("CARGO_PKG_VERSION")))
                                .color(p.muted),
                        );
                    });
                    ui.add_space(10.0);
                    changelog_ui::installed_highlights(ui, p);
                });
        });
    (done, notes)
}

fn about_tab(ui: &mut Ui, p: Palette, settings: &Settings, out: &mut Vec<Command>) {
    let page = info_navigation(
        ui,
        p,
        "about-subpage",
        "About",
        "Learn more about CleanDock.",
        include_bytes!(concat!(env!("OUT_DIR"), "/SettingAbout-Icon.ico")),
        &[
            (InfoPage::First, "Application Information", Icon::Gear),
            (InfoPage::Second, "System Information", Icon::Sliders),
            (InfoPage::Fourth, "Help & Support", Icon::Chevron),
            (InfoPage::Fifth, "Legal & Privacy", Icon::Gear),
        ],
        settings.animations && !settings.reduced_motion && !settings.low_resource_mode,
    );
    match page {
        InfoPage::First => {
            settings_card(ui, p, "CleanDock", |ui| {
                ui.label(format!("Version {}", env!("CARGO_PKG_VERSION")));
                ui.label(format!(
                    "Build: {} · {}",
                    if cfg!(debug_assertions) {
                        "Debug"
                    } else {
                        "Release"
                    },
                    env!("CLEANDOCK_BUILD_REVISION")
                ));
                ui.label("Windows desktop enhancement");
                if ui.button("What's new").clicked() {
                    out.push(Command::ShowWhatsNew);
                }
                ui.hyperlink_to("Source code", "https://github.com/CleanDock-Org/CleanDock");
            });
        }
        InfoPage::Second => {
            settings_card(ui, p, "Device information", |ui| {
                match device_summary() {
                    None => {
                        ui.spinner();
                        ui.label("Reading device information…");
                        ui.ctx()
                            .request_repaint_after(std::time::Duration::from_millis(500));
                    }
                    Some(rows) if rows.is_empty() => {
                        msg(
                            ui,
                            p,
                            "Device information is unavailable. Open Windows About for details.",
                        );
                    }
                    Some(rows) => {
                        for (name, value) in rows {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new(name).strong().color(p.text));
                                ui.label(RichText::new(value).color(p.muted));
                            });
                            ui.separator();
                        }
                    }
                }
                if ui.button("More information…").clicked() {
                    out.push(Command::Uri("ms-settings:about"));
                }
            });
        }
        InfoPage::Fourth => diagnostics_card(ui, p),
        InfoPage::Fifth => settings_card(ui, p, "Legal & Privacy", |ui| {
            ui.hyperlink_to("Terms of Service", "https://cleandock-web.web.app/Terms");
            ui.hyperlink_to(
                "Privacy Policy",
                "https://cleandock-web.web.app/Privacy-Policy",
            );
            ui.label("Independent project. Not affiliated with Apple or Microsoft.");
        }),
        _ => {}
    }
}

/// A compact settings group. The old embedded settings view can use the
/// same groups at its narrower width without maintaining duplicate controls.
fn settings_card(ui: &mut Ui, p: Palette, title: &str, body: impl FnOnce(&mut Ui)) {
    ui.label(RichText::new(title).size(17.0).strong().color(p.text));
    Frame::none()
        .fill(p.tile)
        .stroke(Stroke::new(0.8_f32, p.border))
        .rounding(15.0)
        .inner_margin(16.0)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            body(ui);
        });
    ui.add_space(12.0);
}

fn settings_nav_row(ui: &mut Ui, p: Palette, label: &str, icon: Icon) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 54.0), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
    ui.painter().rect_filled(
        rect,
        13.0,
        if response.hovered() { p.panel } else { p.tile },
    );
    ui.painter().rect_stroke(
        rect,
        13.0,
        Stroke::new(
            0.8_f32,
            if response.hovered() {
                p.accent
            } else {
                p.border
            },
        ),
    );
    let center = pos2(rect.left() + 25.0, rect.center().y);
    let tile = Rect::from_center_size(center, vec2(34.0, 34.0));
    if label != "Check for Updates"
        || !paint_themed_settings_icon(ui.painter(), tile.shrink(3.0), p, false)
    {
        ui.painter()
            .rect_filled(tile, 10.0, p.accent.gamma_multiply(0.12));
        glyph(ui.painter(), center, icon, p.accent);
    }
    fitted(
        ui.painter(),
        Rect::from_min_max(
            pos2(rect.left() + 51.0, rect.top()),
            pos2(rect.right() - 30.0, rect.bottom()),
        ),
        label,
        14.5,
        p.text,
    );
    text(
        ui.painter(),
        pos2(rect.right() - 16.0, rect.center().y),
        Align2::CENTER_CENTER,
        "›",
        20.0,
        p.muted,
    );
    if response.has_focus() {
        focus_ring(ui.painter(), rect, 13.0, p);
    }
    let clicked = settings_activated(ui, &response);
    response.on_hover_cursor(CursorIcon::PointingHand);
    clicked
}

fn settings_motion_enabled(settings: &Settings) -> bool {
    settings.animations && !settings.reduced_motion && !settings.low_resource_mode
}

fn settings_activated(ui: &Ui, response: &Response) -> bool {
    ui.is_enabled()
        && (response.clicked()
            || (response.has_focus()
                && ui.input_mut(|input| {
                    input.consume_key(Modifiers::NONE, Key::Space)
                        || input.consume_key(Modifiers::NONE, Key::Enter)
                })))
}

fn settings_switch(ui: &mut Ui, p: Palette, value: &mut bool, label: &str) -> Response {
    let width = ui.available_width().max(1.0);
    let color = if ui.is_enabled() { p.text } else { p.muted };
    let galley = ui.painter().layout(
        label.to_owned(),
        FontId::proportional(13.5),
        color,
        (width - 59.0).max(1.0),
    );
    let height = (galley.size().y + 14.0).max(36.0);
    let (rect, mut response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    if settings_activated(ui, &response) {
        *value = !*value;
        response.mark_changed();
    }
    response
        .widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, ui.is_enabled(), *value, label));
    if response.hovered() && ui.is_enabled() {
        ui.painter().rect_filled(rect, 9.0, quick_hover(p));
    }
    let track =
        Rect::from_center_size(pos2(rect.right() - 23.0, rect.center().y), vec2(44.0, 25.0));
    ui.painter().galley(
        pos2(rect.left() + 3.0, rect.center().y - galley.size().y / 2.0),
        galley,
        color,
    );
    let animated = ui.ctx().data_mut(|d| {
        d.get_temp::<bool>(Id::new("settings-motion-enabled"))
            .unwrap_or(true)
    });
    let fraction = if animated {
        ui.ctx().animate_bool(response.id, *value)
    } else if *value {
        1.0
    } else {
        0.0
    };
    let active = if *value {
        p.accent
    } else if quick_light(p) {
        Color32::from_rgb(107, 119, 137)
    } else {
        Color32::from_rgb(105, 117, 135)
    };
    ui.painter().rect_filled(
        track,
        13.0,
        if ui.is_enabled() {
            active
        } else {
            active.gamma_multiply(0.45)
        },
    );
    ui.painter().circle_filled(
        pos2(track.left() + 12.5 + 19.0 * fraction, track.center().y),
        9.0,
        if *value { p.on_accent } else { Color32::WHITE },
    );
    if response.has_focus() {
        focus_ring(ui.painter(), rect.shrink(1.0), 9.0, p);
    }
    response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(label)
}

// Defaults are immutable for the session and reset actions affect only the
// selected preference. The existing Apply path still validates and persists it.
fn factory_settings() -> &'static Settings {
    static DEFAULTS: std::sync::OnceLock<Settings> = std::sync::OnceLock::new();
    DEFAULTS.get_or_init(Settings::default)
}

fn resettable_switch(
    ui: &mut Ui,
    p: Palette,
    value: &mut bool,
    default: bool,
    label: &str,
) -> Response {
    ui.horizontal(|ui| {
        let width = (ui.available_width() - 60.0).max(90.0);
        let mut response = ui
            .allocate_ui_with_layout(vec2(width, 0.0), Layout::top_down(Align::Min), |ui| {
                settings_switch(ui, p, value, label)
            })
            .inner;
        let reset = ui
            .add_enabled(*value != default, Button::new("Reset").small())
            .on_hover_text(format!("Reset {label} only"));
        reset.widget_info(|| {
            WidgetInfo::labeled(
                WidgetType::Button,
                ui.is_enabled() && *value != default,
                format!("Reset {label}"),
            )
        });
        if reset.clicked() {
            *value = default;
            response.mark_changed();
        }
        response
    })
    .inner
}

fn setting_heading<T: Copy + PartialEq>(
    ui: &mut Ui,
    p: Palette,
    value: &mut T,
    default: T,
    label: &str,
) {
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(label).strong().color(p.text));
        let reset = ui
            .add_enabled(*value != default, Button::new("Reset").small())
            .on_hover_text(format!("Reset {label} only"));
        reset.widget_info(|| {
            WidgetInfo::labeled(
                WidgetType::Button,
                ui.is_enabled() && *value != default,
                format!("Reset {label}"),
            )
        });
        if reset.clicked() {
            *value = default;
        }
    });
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
enum GeneralPage {
    #[default]
    Home,
    Taskbar,
    Notifications,
    Startup,
}

fn system_tab(ui: &mut Ui, p: Palette, next: &mut Settings, startup: bool, out: &mut Vec<Command>) {
    let id = Id::new("general-subpage");
    let mut page = ui
        .ctx()
        .data_mut(|d| d.get_temp::<GeneralPage>(id).unwrap_or_default());
    if page != GeneralPage::Home && ui.button("‹ General").clicked() {
        page = GeneralPage::Home;
    }
    let previous = ui
        .ctx()
        .data_mut(|d| d.get_temp::<GeneralPage>(id).unwrap_or_default());
    let now = ui.ctx().input(|i| i.time);
    let transition = id.with("transition");
    let started = ui.ctx().data_mut(|d| {
        let started = if previous != page {
            now
        } else {
            d.get_temp::<f64>(transition).unwrap_or(now)
        };
        d.insert_temp(transition, started);
        started
    });
    if next.animations && !next.reduced_motion && !next.low_resource_mode {
        let progress = ((now - started) / 0.16).clamp(0.0, 1.0) as f32;
        ui.set_opacity(0.75 + 0.25 * progress);
        if progress < 1.0 {
            ui.ctx().request_repaint();
        }
    }
    match page {
        GeneralPage::Home => {
            ui.vertical_centered(|ui| {
                ui.add_space(12.0);
                let (rect, _) = ui.allocate_exact_size(vec2(82.0, 82.0), Sense::hover());
                if !paint_embedded_icon(
                    ui.painter(),
                    rect,
                    "General",
                    include_bytes!(concat!(env!("OUT_DIR"), "/SettingsGeneral-Icon.ico")),
                ) {
                    ui.painter().rect_filled(rect, 18.0, p.tile);
                    glyph(ui.painter(), rect.center(), Icon::Gear, p.text);
                }
                ui.label(RichText::new("General").size(28.0).strong().color(p.text));
                ui.label(
                    RichText::new("Broad system-wide preferences")
                        .size(13.0)
                        .color(p.muted),
                );
                ui.add_space(12.0);
            });
            for (target, label, icon) in [
                (GeneralPage::Taskbar, "Taskbar Integration", Icon::Sliders),
                (GeneralPage::Notifications, "Notifications", Icon::Gear),
                (GeneralPage::Startup, "Startup & Maintenance", Icon::Refresh),
            ] {
                if settings_nav_row(ui, p, label, icon) {
                    page = target;
                    ui.ctx().request_repaint();
                }
            }
        }
        GeneralPage::Taskbar => {
            settings_card(ui, p, "Taskbar integration", |ui| {
                if let Some(warning) = conflict_warning() {
                    ui.label(RichText::new(warning).color(p.danger));
                }
                msg(ui, p, "Compatibility checks known apps and Explorer modules. Unknown or inaccessible customizations may still be missed.");
                setting_heading(
                    ui,
                    p,
                    &mut next.mode,
                    factory_settings().mode,
                    "Taskbar mode",
                );
                ui.radio_value(&mut next.mode, Mode::Floating, "Floating");
                msg(ui, p, "Keep the Windows taskbar alongside CleanDock.");
                ui.radio_value(&mut next.mode, Mode::Replacement, "Replacement");
                msg(ui, p, "Use CleanDock instead of the Windows taskbar.");
                ui.separator();
                ui.add_enabled_ui(next.mode == Mode::Replacement, |ui| {
                    resettable_switch(
                        ui,
                        p,
                        &mut next.hide_native_taskbar,
                        factory_settings().hide_native_taskbar,
                        "Prevent native taskbar edge reveal",
                    );
                    msg(
                        ui,
                        p,
                        "Ctrl + Windows opens the CleanDock launcher in Replacement mode.",
                    );
                });
                msg(ui, p, "Dock visibility and screen space are under Desktop & Dock → Display & Position.");
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Windows taskbar settings").clicked() {
                        out.push(Command::Uri(uri::TASKBAR));
                    }
                    if ui.button("Restore taskbar").clicked() {
                        out.push(Command::Restore);
                    }
                });
            });
        }
        GeneralPage::Notifications => {
            settings_card(ui, p, "Notifications", |ui| {
                resettable_switch(
                    ui,
                    p,
                    &mut next.show_notification_badges,
                    factory_settings().show_notification_badges,
                    "App notification badges",
                );
                msg(ui, p, "Red attention indicators clear when you open the app. Exact counts require Windows notification access.");
                if ui
                    .add_enabled(
                        next.show_notification_badges,
                        Button::new("Allow Windows notification counts"),
                    )
                    .clicked()
                {
                    out.push(Command::NotificationAccess);
                }
                resettable_switch(
                    ui,
                    p,
                    &mut next.do_not_disturb,
                    factory_settings().do_not_disturb,
                    "Quiet dock notifications",
                );
                resettable_switch(
                    ui,
                    p,
                    &mut next.update_notifications,
                    factory_settings().update_notifications,
                    "Show CleanDock update notifications",
                );
                resettable_switch(
                    ui,
                    p,
                    &mut next.custom_notification_center,
                    factory_settings().custom_notification_center,
                    "CleanDock notification center",
                );
                CollapsingHeader::new("Activity and attention effects").show(ui, |ui| {
                    resettable_switch(
                        ui,
                        p,
                        &mut next.notification_history,
                        factory_settings().notification_history,
                        "Keep session activity",
                    );
                    ui.add_enabled_ui(next.show_notification_badges, |ui| {
                        resettable_switch(
                            ui,
                            p,
                            &mut next.notification_bounce,
                            factory_settings().notification_bounce,
                            "Flash attention badges",
                        );
                        resettable_switch(
                            ui,
                            p,
                            &mut next.notification_wiggle,
                            factory_settings().notification_wiggle,
                            "Wiggle icons requesting attention",
                        );
                        setting_heading(
                            ui,
                            p,
                            &mut next.notification_bounce_secs,
                            factory_settings().notification_bounce_secs,
                            "Flash duration",
                        );
                        ui.add_enabled(
                            next.notification_bounce,
                            Slider::new(&mut next.notification_bounce_secs, 1..=15).suffix(" s"),
                        );
                    });
                });
                if !next.muted_apps.is_empty() && ui.button("Unmute all apps").clicked() {
                    next.muted_apps.clear();
                }
                msg(ui, p, "Only app names and notification IDs are read; notification messages are not collected.");
            });
        }
        GeneralPage::Startup => {
            settings_card(ui, p, "Startup", |ui| {
                let mut startup = startup;
                if settings_switch(ui, p, &mut startup, "Launch when I sign in").changed() {
                    out.push(Command::Startup(startup));
                }
                msg(
                    ui,
                    p,
                    "Start CleanDock automatically when you sign in to Windows.",
                );
                resettable_switch(
                    ui,
                    p,
                    &mut next.show_welcome,
                    factory_settings().show_welcome,
                    "Show welcome screen on manual launch",
                );
                if ui.button("Show welcome screen").clicked() {
                    out.push(Command::ShowWelcome);
                }
                msg(
                    ui,
                    p,
                    "The welcome screen never delays automatic sign-in startup.",
                );
            });
            settings_card(ui, p, "Maintenance", |ui| {
                resettable_switch(
                    ui,
                    p,
                    &mut next.emergency_restore,
                    factory_settings().emergency_restore,
                    "Emergency restore shortcut",
                );
                msg(
                    ui,
                    p,
                    "Ctrl + Alt + Shift + D restores the Windows taskbar.",
                );
                CollapsingHeader::new("Diagnostics and backups").show(ui, |ui| {
                    resettable_switch(ui, p, &mut next.diagnostic_logging, factory_settings().diagnostic_logging, "Keep session diagnostic log");
                    msg(ui, p, "Recent errors and recovery events stay in memory; nothing is uploaded.");
                    ui.label(startup_summary());
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Export preferences").clicked() { out.push(Command::ExportProfile); }
                        if ui.button("Import preferences").clicked() { out.push(Command::ImportProfile); }
                        if ui.button("Create backup").clicked() { out.push(Command::BackupPreferences); }
                        if ui.button("Restore update backup").clicked() { out.push(Command::RestoreBackup); }
                        if ui.button("Previous releases").clicked() { out.push(Command::Uri("https://github.com/CleanDock-Org/CleanDock/releases")); }
                    });
                    if ui.button("Reset General preferences").clicked() { reset_general(next); }
                    msg(ui, p, "Reset preserves taskbar mode, startup registration, pins and update channel.");
                });
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Refresh system status").clicked() {
                        out.push(Command::Refresh);
                    }
                    if ui
                        .button(RichText::new("Quit CleanDock").color(p.danger))
                        .clicked()
                    {
                        out.push(Command::Quit);
                    }
                });
            });
        }
    }
    if page != previous {
        ui.ctx().data_mut(|d| d.insert_temp(transition, now));
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, page));
}

fn reset_general(next: &mut Settings) {
    let d = Settings::default();
    next.intelligent_hide = d.intelligent_hide;
    next.avoid_window_overlap = d.avoid_window_overlap;
    next.fullscreen_hide = d.fullscreen_hide;
    next.hide_delay_ms = d.hide_delay_ms;
    next.reveal_delay_ms = d.reveal_delay_ms;
    next.notification_bounce = d.notification_bounce;
    next.notification_wiggle = d.notification_wiggle;
    next.notification_history = d.notification_history;
    next.diagnostic_logging = d.diagnostic_logging;
    next.update_notifications = d.update_notifications;
    next.custom_notification_center = d.custom_notification_center;
    next.notification_bounce_secs = d.notification_bounce_secs;
    next.do_not_disturb = d.do_not_disturb;
    // Preserve explicit per-app mutes and notification access choice.
    next.emergency_restore = d.emergency_restore;
    next.show_welcome = d.show_welcome;
}

/// Reset only the appearance-related fields, leaving everything else intact.
fn reset_appearance(next: &mut Settings) {
    let d = Settings::default();
    next.theme = d.theme;
    next.icon_size = d.icon_size;
    next.icon_shape = d.icon_shape;
    next.dock_size = d.dock_size;
    next.dock_roundness = d.dock_roundness;
    next.icon_spacing = d.icon_spacing;
    next.magnification = d.magnification;
    next.opacity = d.opacity;
    next.liquid_glass = d.liquid_glass;
    next.control_center_blur = d.control_center_blur;
    next.dock_style = d.dock_style;
    next.classic_reflections = d.classic_reflections;
    next.launch_bounce = d.launch_bounce;
    next.live_previews = d.live_previews;
    next.animations = d.animations;
    next.low_resource_mode = d.low_resource_mode;
    next.compact_rendering = d.compact_rendering;
    next.show_running = d.show_running;
    next.show_tooltips = d.show_tooltips;
    next.show_clock = d.show_clock;
    next.clock_24h = d.clock_24h;
    next.show_widgets = d.show_widgets;
    next.show_media = d.show_media;
    next.adaptive_glass = d.adaptive_glass;
    next.custom_tint = d.custom_tint;
    next.tint = d.tint;
    next.indicator_style = d.indicator_style;
    next.animation_speed = d.animation_speed;
    next.animation_profile = d.animation_profile;
    next.classic_settings_ui = d.classic_settings_ui;
    next.reduced_motion = d.reduced_motion;
    next.battery_saver_mode = d.battery_saver_mode;
    next.show_recent_apps = d.show_recent_apps;
    next.folder_stacks = d.folder_stacks;
    next.folder_stack_list = d.folder_stack_list;
    next.spring_loaded_folders = d.spring_loaded_folders;
    next.show_recycle_bin = d.show_recycle_bin;
    next.show_minimized_windows = d.show_minimized_windows;
    next.show_separators = d.show_separators;
    next.task_view_button = d.task_view_button;
    next.application_overview = d.application_overview;
    next.double_click_minimize = d.double_click_minimize;
    next.minimize_feedback = d.minimize_feedback;
    next.quick_calculator = d.quick_calculator;
    next.quick_commands = d.quick_commands;
    next.recent_documents = d.recent_documents;
    next.ensure_dock_fit();
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
enum DesktopPage {
    #[default]
    Home,
    Personalization,
    DockIcons,
    Motion,
    Contents,
    Launcher,
    Display,
}

/// A lightweight, local illustration rather than a desktop capture. Use the
/// draft values so it updates during slider drags, without creating windows.
fn dock_appearance_preview(ui: &mut Ui, p: Palette, settings: &Settings) {
    ui.label(RichText::new("Live dock preview").strong().color(p.text));
    let light = match settings.theme {
        Theme::Light => true,
        Theme::Dark => false,
        Theme::System => quick_light(p),
    };
    let palette = Palette::new(light);
    let vertical = settings.dock_edge.vertical();
    let (scene, _) = ui.allocate_exact_size(
        vec2(
            ui.available_width().max(1.0),
            if vertical { 220.0 } else { 138.0 },
        ),
        Sense::hover(),
    );
    let painter = ui.painter().with_clip_rect(scene);
    let backdrop = if light {
        Color32::from_rgb(211, 226, 244)
    } else {
        Color32::from_rgb(30, 49, 73)
    };
    painter.rect_filled(scene, 12.0, backdrop);
    // Abstract desktop colors behind the translucent dock, not captured wallpaper.
    painter.circle_filled(
        scene.left_top() + vec2(scene.width() * 0.23, 18.0),
        70.0,
        if light {
            Color32::from_rgb(182, 208, 238)
        } else {
            Color32::from_rgb(47, 77, 109)
        },
    );
    let along = if vertical {
        scene.height()
    } else {
        scene.width()
    };
    let across = if vertical {
        scene.width()
    } else {
        scene.height()
    };
    let size = settings.icon_size.max(1.0);
    let magnified = size * settings.magnification;
    let length = size * 2.0 + magnified + settings.icon_spacing * 2.0 + 18.0;
    let thickness = settings.dock_size.max(size + 12.0);
    let envelope = thickness + (magnified - size).max(0.0);
    let scale = ((along - 16.0) / length)
        .min((across - 16.0) / envelope)
        .min(1.0)
        .max(0.01);
    let (length, thickness) = (length * scale, thickness * scale);
    let dock_size = if vertical {
        vec2(thickness, length)
    } else {
        vec2(length, thickness)
    };
    let center = match settings.dock_edge {
        DockEdge::Top => pos2(scene.center().x, scene.top() + thickness / 2.0 + 8.0),
        DockEdge::Bottom => pos2(scene.center().x, scene.bottom() - thickness / 2.0 - 8.0),
        DockEdge::Left => pos2(scene.left() + thickness / 2.0 + 8.0, scene.center().y),
        DockEdge::Right => pos2(scene.right() - thickness / 2.0 - 8.0, scene.center().y),
    };
    let dock = Rect::from_center_size(center, dock_size);
    let radius = crate::geometry::dock_corner_radius(dock, settings.effective_roundness());
    let base = if settings.custom_tint {
        Color32::from_rgb(settings.tint[0], settings.tint[1], settings.tint[2])
    } else if settings.dock_style == DockStyle::Retro {
        if light {
            Color32::from_rgb(210, 214, 220)
        } else {
            Color32::from_rgb(53, 58, 65)
        }
    } else {
        palette.panel
    };
    let alpha = (settings.opacity as f32 * 2.55).round() as u8;
    painter.rect_filled(
        dock,
        radius,
        Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), alpha),
    );
    painter.rect_stroke(
        dock,
        radius,
        Stroke::new(
            1.0_f32,
            if settings.effective_glass() {
                Color32::from_white_alpha(170)
            } else {
                palette.border
            },
        ),
    );
    let gap = settings.icon_spacing * scale;
    let mut cursor = -length / 2.0 + 9.0 * scale;
    for (i, icon) in [Icon::Sliders, Icon::Gear, Icon::Sun]
        .into_iter()
        .enumerate()
    {
        let side = if i == 1 {
            magnified * scale
        } else {
            size * scale
        };
        let at = cursor + side / 2.0;
        let zoom_offset = (side - size * scale).max(0.0) / 2.0;
        let inward = match settings.dock_edge {
            DockEdge::Top => vec2(0.0, zoom_offset),
            DockEdge::Bottom => vec2(0.0, -zoom_offset),
            DockEdge::Left => vec2(zoom_offset, 0.0),
            DockEdge::Right => vec2(-zoom_offset, 0.0),
        };
        let c = center
            + if vertical {
                vec2(0.0, at)
            } else {
                vec2(at, 0.0)
            }
            + inward;
        let tile = Rect::from_center_size(c, vec2(side, side));
        if i == 1 {
            let artwork = icon_tile(&painter, tile, settings.icon_shape, light, 1.0);
            settings_app_icon(&painter, artwork, light, IconShape::Native);
        } else {
            let fill = if i == 0 {
                Color32::from_rgb(56, 117, 194)
            } else {
                Color32::from_rgb(38, 139, 122)
            };
            painter.rect_filled(tile, settings.icon_shape.radius(side), fill);
            if side >= 23.0 {
                glyph(&painter, c, icon, Color32::WHITE);
            }
        }
        cursor += side + gap;
        if i == 1 && settings.indicator_style != crate::settings::IndicatorStyle::None {
            let dot = match settings.dock_edge {
                DockEdge::Top => pos2(c.x, dock.top() + 3.0),
                DockEdge::Bottom => pos2(c.x, dock.bottom() - 3.0),
                DockEdge::Left => pos2(dock.left() + 3.0, c.y),
                DockEdge::Right => pos2(dock.right() - 3.0, c.y),
            };
            use crate::settings::IndicatorStyle;
            match settings.indicator_style {
                IndicatorStyle::Bars => {
                    let size = if vertical {
                        vec2(3.0, 12.0)
                    } else {
                        vec2(12.0, 3.0)
                    };
                    painter.rect_filled(Rect::from_center_size(dot, size), 1.5, palette.accent);
                }
                IndicatorStyle::Glow => {
                    painter.circle_filled(dot, 6.0, palette.accent.gamma_multiply(0.3));
                    painter.circle_filled(dot, 2.5, palette.accent);
                }
                _ => {
                    painter.circle_filled(dot, 2.0, palette.accent);
                }
            }
        }
    }
    msg(
        ui,
        p,
        "Illustrative preview · desktop blur and running apps may differ.",
    );
}

fn appearance_tab(ui: &mut Ui, p: Palette, next: &mut Settings, monitors: usize) {
    let id = Id::new("desktop-subpage");
    let mut page = ui
        .ctx()
        .data_mut(|d| d.get_temp::<DesktopPage>(id).unwrap_or_default());
    if page != DesktopPage::Home && ui.button("‹ Desktop & Dock").clicked() {
        page = DesktopPage::Home;
    }
    let previous = ui
        .ctx()
        .data_mut(|d| d.get_temp::<DesktopPage>(id).unwrap_or_default());
    let now = ui.ctx().input(|i| i.time);
    let transition = id.with("transition");
    let started = ui.ctx().data_mut(|d| {
        let started = if previous != page {
            now
        } else {
            d.get_temp::<f64>(transition).unwrap_or(now)
        };
        d.insert_temp(transition, started);
        started
    });
    if next.animations && !next.reduced_motion && !next.low_resource_mode {
        let progress = ((now - started) / 0.16).clamp(0.0, 1.0) as f32;
        ui.set_opacity(0.75 + 0.25 * progress);
        if progress < 1.0 {
            ui.ctx().request_repaint();
        }
    }
    match page {
        DesktopPage::Home => {
            ui.vertical_centered(|ui| {
                ui.add_space(12.0);
                let (rect, _) = ui.allocate_exact_size(vec2(82.0, 82.0), Sense::hover());
                if !paint_themed_settings_icon(ui.painter(), rect, p, true) {
                    ui.painter().rect_filled(rect, 18.0, p.tile);
                    glyph(ui.painter(), rect.center(), Icon::Gear, p.text);
                }
                ui.label(
                    RichText::new("Desktop & Dock")
                        .size(28.0)
                        .strong()
                        .color(p.text),
                );
                ui.label(
                    RichText::new("Customize your desktop, dock, and application experience.")
                        .size(13.0)
                        .color(p.muted),
                );
                ui.add_space(12.0);
            });
            for (target, label, icon) in [
                (DesktopPage::Personalization, "Personalization", Icon::Sun),
                (DesktopPage::DockIcons, "Dock & Icons", Icon::Sliders),
                (DesktopPage::Motion, "Motion & Performance", Icon::Refresh),
                (DesktopPage::Contents, "Dock Contents", Icon::Gear),
                (DesktopPage::Launcher, "Launcher", Icon::Chevron),
                (DesktopPage::Display, "Display & Position", Icon::Sliders),
            ] {
                if settings_nav_row(ui, p, label, icon) {
                    page = target;
                    ui.ctx().request_repaint();
                }
            }
        }
        DesktopPage::Personalization => {
            settings_card(ui, p, "Personalization", |ui| {
                setting_heading(
                    ui,
                    p,
                    &mut next.theme,
                    factory_settings().theme,
                    "Color theme",
                );
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut next.theme, Theme::System, "System");
                    ui.selectable_value(&mut next.theme, Theme::Light, "Light");
                    ui.selectable_value(&mut next.theme, Theme::Dark, "Dark");
                });
                ui.spacing_mut().slider_width = (ui.available_width() - 85.0).clamp(72.0, 300.0);
                setting_heading(
                    ui,
                    p,
                    &mut next.dock_style,
                    factory_settings().dock_style,
                    "Dock style",
                );
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut next.dock_style, DockStyle::Classic, "Classic shelf");
                    ui.selectable_value(&mut next.dock_style, DockStyle::Modern, "Modern");
                    ui.selectable_value(&mut next.dock_style, DockStyle::Retro, "Retro");
                    ui.selectable_value(&mut next.dock_style, DockStyle::Glass, "Glass");
                });
                let modern = next.dock_style == DockStyle::Modern;
                resettable_switch(
                    ui,
                    p,
                    &mut next.control_center_blur,
                    factory_settings().control_center_blur,
                    "Frosted glass for flyouts",
                )
                .on_hover_text(
                    "Windows acrylic for Control Center and Notifications, with a tinted fallback.",
                );
                setting_heading(
                    ui,
                    p,
                    &mut next.opacity,
                    factory_settings().opacity,
                    "Dock opacity",
                );
                ui.add(Slider::new(&mut next.opacity, crate::settings::OPACITY).suffix("%"));
                CollapsingHeader::new("Advanced appearance").show(ui, |ui| {
                    setting_heading(
                        ui,
                        p,
                        &mut next.classic_settings_ui,
                        factory_settings().classic_settings_ui,
                        "Settings layout",
                    );
                    ui.horizontal_wrapped(|ui| {
                        ui.selectable_value(&mut next.classic_settings_ui, false, "Modern");
                        ui.selectable_value(&mut next.classic_settings_ui, true, "Classic");
                    });
                    ui.add_enabled_ui(modern, |ui| {
                        resettable_switch(
                            ui,
                            p,
                            &mut next.liquid_glass,
                            factory_settings().liquid_glass,
                            "Liquid Glass highlights",
                        );
                    });
                    ui.add_enabled_ui(!modern, |ui| {
                        resettable_switch(
                            ui,
                            p,
                            &mut next.classic_reflections,
                            factory_settings().classic_reflections,
                            "Classic icon reflections",
                        );
                    });
                    ui.add_enabled_ui(
                        matches!(next.dock_style, DockStyle::Modern | DockStyle::Glass),
                        |ui| {
                            resettable_switch(
                                ui,
                                p,
                                &mut next.adaptive_glass,
                                factory_settings().adaptive_glass,
                                "Adaptive glass tint",
                            );
                        },
                    );
                    resettable_switch(
                        ui,
                        p,
                        &mut next.custom_tint,
                        factory_settings().custom_tint,
                        "Custom dock tint",
                    );
                    ui.add_enabled_ui(next.custom_tint, |ui| {
                        setting_heading(
                            ui,
                            p,
                            &mut next.tint,
                            factory_settings().tint,
                            "Tint color",
                        );
                        ui.color_edit_button_srgb(&mut next.tint);
                    });
                    setting_heading(
                        ui,
                        p,
                        &mut next.dock_roundness,
                        factory_settings().dock_roundness,
                        "Corner roundness",
                    );
                    ui.add_enabled(
                        modern,
                        Slider::new(&mut next.dock_roundness, crate::settings::DOCK_ROUNDNESS)
                            .suffix("%"),
                    );
                });
                dock_appearance_preview(ui, p, next);
            });
        }
        DesktopPage::DockIcons => {
            settings_card(ui, p, "Dock & Icons", |ui| {
                ui.spacing_mut().slider_width = (ui.available_width() - 85.0).clamp(72.0, 300.0);
                setting_heading(
                    ui,
                    p,
                    &mut next.icon_shape,
                    factory_settings().icon_shape,
                    "Icon shape",
                );
                ui.horizontal_wrapped(|ui| {
                    for shape in IconShape::ALL {
                        ui.selectable_value(&mut next.icon_shape, shape, shape.label());
                    }
                });
                ui.separator();
                setting_heading(
                    ui,
                    p,
                    &mut next.icon_size,
                    factory_settings().icon_size,
                    "Icon size",
                );
                ui.add(
                    Slider::new(&mut next.icon_size, crate::settings::ICON_SIZE)
                        .integer()
                        .suffix(" px"),
                );
                next.ensure_dock_fit();
                let minimum_height = next.minimum_dock_height();
                setting_heading(
                    ui,
                    p,
                    &mut next.dock_size,
                    factory_settings().dock_size.max(minimum_height),
                    "Dock height",
                );
                ui.add(
                    Slider::new(&mut next.dock_size, minimum_height..=99.0)
                        .integer()
                        .suffix(" px"),
                );
                msg(ui, p, "The dock stays tall enough to fit its icons.");
                if ui.button("Fit dock to icons").clicked() {
                    next.dock_size = 40.0_f32.max(minimum_height);
                }
                setting_heading(
                    ui,
                    p,
                    &mut next.icon_spacing,
                    factory_settings().icon_spacing,
                    "Icon spacing",
                );
                ui.add(
                    Slider::new(&mut next.icon_spacing, crate::settings::ICON_SPACING)
                        .integer()
                        .suffix(" px"),
                );
                setting_heading(
                    ui,
                    p,
                    &mut next.magnification,
                    factory_settings().magnification,
                    "Hover magnification",
                );
                ui.add(
                    Slider::new(&mut next.magnification, crate::settings::MAGNIFICATION)
                        .step_by(0.05)
                        .max_decimals(2)
                        .suffix("×"),
                );
                dock_appearance_preview(ui, p, next);
            });
        }
        DesktopPage::Motion => {
            settings_card(ui, p, "Motion & Performance", |ui| {
                resettable_switch(
                    ui,
                    p,
                    &mut next.low_resource_mode,
                    factory_settings().low_resource_mode,
                    "Low-resource mode",
                );
                msg(ui, p, "Pause decorative motion, live previews and native acrylic; poll background audio, radio and power state less often. Taskbar protection stays enabled.");
                let current = if !next.animations {
                    0u8
                } else if next.reduced_motion {
                    1
                } else {
                    2
                };
                let mut choice = current;
                let defaults = factory_settings();
                let default_choice = if !defaults.animations {
                    0
                } else if defaults.reduced_motion {
                    1
                } else {
                    2
                };
                setting_heading(ui, p, &mut choice, default_choice, "Animation level");
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut choice, 0, "Off");
                    ui.selectable_value(&mut choice, 1, "Reduced");
                    ui.selectable_value(&mut choice, 2, "Full");
                });
                if choice != current {
                    next.animations = choice != 0;
                    next.reduced_motion = choice == 1;
                }
                ui.add_enabled_ui(
                    next.animations && !next.reduced_motion && !next.low_resource_mode,
                    |ui| {
                        use crate::settings::AnimationProfile::*;
                        setting_heading(
                            ui,
                            p,
                            &mut next.animation_profile,
                            factory_settings().animation_profile,
                            "Motion profile",
                        );
                        ui.horizontal_wrapped(|ui| {
                            for (profile, name) in [
                                (Fast, "Fast"),
                                (Smooth, "Smooth"),
                                (Playful, "Playful"),
                                (Minimal, "Minimal"),
                            ] {
                                ui.selectable_value(&mut next.animation_profile, profile, name);
                            }
                        });
                    },
                );
                resettable_switch(
                    ui,
                    p,
                    &mut next.live_previews,
                    factory_settings().live_previews,
                    "Live window previews",
                );
                CollapsingHeader::new("Advanced performance").show(ui, |ui| {
                    resettable_switch(
                        ui,
                        p,
                        &mut next.battery_saver_mode,
                        factory_settings().battery_saver_mode,
                        "Reduce motion in Windows battery saver",
                    );
                    ui.add_enabled_ui(settings_motion_enabled(next), |ui| {
                        setting_heading(
                            ui,
                            p,
                            &mut next.animation_speed,
                            factory_settings().animation_speed,
                            "Animation speed",
                        );
                        ui.add(Slider::new(&mut next.animation_speed, 0.5..=2.0).suffix("×"));
                        resettable_switch(
                            ui,
                            p,
                            &mut next.launch_bounce,
                            factory_settings().launch_bounce,
                            "Launch bounce",
                        );
                        resettable_switch(
                            ui,
                            p,
                            &mut next.minimize_feedback,
                            factory_settings().minimize_feedback,
                            "Minimize feedback animation",
                        );
                    });
                    resettable_switch(
                        ui,
                        p,
                        &mut next.compact_rendering,
                        factory_settings().compact_rendering,
                        "Compact rendering",
                    )
                    .on_hover_text("Reduces GPU work by rendering only the dock and open panel.");
                });
            });
        }
        DesktopPage::Contents => {
            settings_card(ui, p, "Dock Contents", |ui| {
                resettable_switch(
                    ui,
                    p,
                    &mut next.show_running,
                    factory_settings().show_running,
                    "Show unpinned running apps",
                );
                resettable_switch(
                    ui,
                    p,
                    &mut next.show_recent_apps,
                    factory_settings().show_recent_apps,
                    "Recent applications",
                );
                resettable_switch(
                    ui,
                    p,
                    &mut next.folder_stacks,
                    factory_settings().folder_stacks,
                    "Pinned folder stacks",
                );
                ui.add_enabled_ui(next.folder_stacks, |ui| {
                    resettable_switch(
                        ui,
                        p,
                        &mut next.folder_stack_list,
                        factory_settings().folder_stack_list,
                        "Folder list instead of grid",
                    );
                    resettable_switch(
                        ui,
                        p,
                        &mut next.spring_loaded_folders,
                        factory_settings().spring_loaded_folders,
                        "Open a folder when dragging files over its icon",
                    );
                });
                resettable_switch(
                    ui,
                    p,
                    &mut next.show_recycle_bin,
                    factory_settings().show_recycle_bin,
                    "Recycle Bin",
                );
                resettable_switch(
                    ui,
                    p,
                    &mut next.show_minimized_windows,
                    factory_settings().show_minimized_windows,
                    "Separate minimized windows",
                );
                resettable_switch(
                    ui,
                    p,
                    &mut next.show_separators,
                    factory_settings().show_separators,
                    "Section separators",
                );
                resettable_switch(
                    ui,
                    p,
                    &mut next.task_view_button,
                    factory_settings().task_view_button,
                    "Windows Task View shortcut",
                );
                resettable_switch(
                    ui,
                    p,
                    &mut next.application_overview,
                    factory_settings().application_overview,
                    "Show window picker for apps with multiple windows",
                );
                resettable_switch(
                    ui,
                    p,
                    &mut next.double_click_minimize,
                    factory_settings().double_click_minimize,
                    "Double-click to minimize all app windows",
                );
            });
            settings_card(ui, p, "Indicators & status", |ui| {
                setting_heading(
                    ui,
                    p,
                    &mut next.indicator_style,
                    factory_settings().indicator_style,
                    "Running indicator",
                );
                ui.horizontal_wrapped(|ui| {
                    use crate::settings::IndicatorStyle::*;
                    for (style, label) in [
                        (Automatic, "Auto"),
                        (Dots, "Dots"),
                        (Bars, "Bars"),
                        (Glow, "Glow"),
                        (None, "None"),
                    ] {
                        ui.selectable_value(&mut next.indicator_style, style, label);
                    }
                });
                resettable_switch(
                    ui,
                    p,
                    &mut next.show_tooltips,
                    factory_settings().show_tooltips,
                    "App name tooltips",
                );
                resettable_switch(
                    ui,
                    p,
                    &mut next.show_clock,
                    factory_settings().show_clock,
                    "Show clock",
                );
                resettable_switch(
                    ui,
                    p,
                    &mut next.show_media,
                    factory_settings().show_media,
                    "Show media player in dock",
                );
                msg(
                    ui,
                    p,
                    "When off, playback controls appear in Control Center.",
                );
                ui.add_enabled_ui(next.show_clock, |ui| {
                    setting_heading(
                        ui,
                        p,
                        &mut next.clock_24h,
                        factory_settings().clock_24h,
                        "Time format",
                    );
                    ui.horizontal_wrapped(|ui| {
                        ui.selectable_value(&mut next.clock_24h, false, "12-hour");
                        ui.selectable_value(&mut next.clock_24h, true, "24-hour");
                    });
                });
                resettable_switch(ui, p, &mut next.show_widgets, factory_settings().show_widgets, "Show Windows Widgets button")
                        .on_hover_text("Reserves space for Windows Widgets when the Windows taskbar Widgets setting is enabled.");
            });
        }
        DesktopPage::Launcher => {
            settings_card(ui, p, "Launcher", |ui| {
                resettable_switch(
                    ui,
                    p,
                    &mut next.quick_calculator,
                    factory_settings().quick_calculator,
                    "Calculator and unit conversions",
                );
                resettable_switch(
                    ui,
                    p,
                    &mut next.quick_commands,
                    factory_settings().quick_commands,
                    "Quick system commands",
                );
                resettable_switch(
                    ui,
                    p,
                    &mut next.recent_documents,
                    factory_settings().recent_documents,
                    "Recent documents from Windows",
                );
            });
        }
        DesktopPage::Display => {
            settings_card(ui, p, "Display & Position", |ui| {
                let previous = if next.intelligent_hide {
                    1u8
                } else if next.avoid_window_overlap {
                    2
                } else {
                    0
                };
                let mut policy = previous;
                let defaults = factory_settings();
                let default_policy = if defaults.intelligent_hide {
                    1
                } else if defaults.avoid_window_overlap {
                    2
                } else {
                    0
                };
                setting_heading(ui, p, &mut policy, default_policy, "Dock visibility");
                ui.radio_value(&mut policy, 0, "Keep dock visible");
                ui.radio_value(&mut policy, 1, "Auto-hide when overlapped");
                ui.radio_value(&mut policy, 2, "Reserve entire screen edge");
                if policy != previous {
                    next.intelligent_hide = policy == 1;
                    next.avoid_window_overlap = policy == 2;
                }
                resettable_switch(
                    ui,
                    p,
                    &mut next.fullscreen_hide,
                    factory_settings().fullscreen_hide,
                    "Hide over fullscreen apps",
                );
                if next.intelligent_hide || next.fullscreen_hide {
                    CollapsingHeader::new("Hide and reveal timing").show(ui, |ui| {
                        setting_heading(
                            ui,
                            p,
                            &mut next.reveal_delay_ms,
                            factory_settings().reveal_delay_ms,
                            "Reveal delay",
                        );
                        ui.add(Slider::new(&mut next.reveal_delay_ms, 0..=1000).suffix(" ms"));
                        setting_heading(
                            ui,
                            p,
                            &mut next.hide_delay_ms,
                            factory_settings().hide_delay_ms,
                            "Hide delay",
                        );
                        ui.add(Slider::new(&mut next.hide_delay_ms, 0..=1500).suffix(" ms"));
                    });
                }
            });
            settings_card(ui, p, "Display & position", |ui| {
                resettable_switch(
                    ui,
                    p,
                    &mut next.remember_display_positions,
                    factory_settings().remember_display_positions,
                    "Remember position for each display",
                );
                ui.horizontal_wrapped(|ui| {
                    ui.label("Display");
                    ComboBox::from_id_salt("display_pref")
                        .selected_text(format!("Display {}", next.monitor + 1))
                        .show_ui(ui, |ui| {
                            for n in 0..monitors.max(1) {
                                let suffix = if n == 0 { " (primary)" } else { "" };
                                ui.selectable_value(
                                    &mut next.monitor,
                                    n,
                                    format!("Display {}{suffix}", n + 1),
                                );
                            }
                        });
                });
                ui.label("Screen edge");
                ui.horizontal_wrapped(|ui| {
                    for edge in DockEdge::ALL {
                        if ui
                            .selectable_label(next.dock_edge == edge, edge.label())
                            .clicked()
                        {
                            next.dock_edge = edge;
                            (next.dock_x, next.dock_y) = edge.anchor(0.5);
                        }
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Reset dock position").clicked() {
                        next.dock_edge = DockEdge::Bottom;
                        (next.dock_x, next.dock_y) = DockEdge::Bottom.anchor(0.5);
                    }
                    if ui.button("Reset Desktop & Dock preferences").clicked() {
                        reset_appearance(next);
                    }
                });
                dock_appearance_preview(ui, p, next);
            });
        }
    }
    if page != previous {
        ui.ctx().data_mut(|d| d.insert_temp(transition, now));
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, page));
}

// Keep the four-category navigation, but let search find the actual
// destination rather than requiring the category's name.
fn settings_search_route(tab: SettingsTab, query: &str) -> bool {
    if query.is_empty() {
        return true;
    }
    let has = |words: &str| words.contains(query);
    has(&tab.label().to_lowercase()) || has(&tab.description().to_lowercase()) || match tab {
        SettingsTab::System => has("taskbar integration floating replacement restore notifications notification badges quiet attention wiggle flash startup maintenance diagnostics backup export import welcome"),
        SettingsTab::Appearance => has("personalization theme dark light glass tint opacity classic settings layout dock icons size shape magnification spacing motion animation performance low-resource preview rendering contents folders recycle clock media widgets running indicators launcher calculator documents display position auto-hide fullscreen reserve"),
        SettingsTab::Updates => has("check for updates automatic updates update preferences beta preview channel release notes"),
        SettingsTab::About => has("application information version build device system help support diagnostics legal privacy terms credits source code"),
    }
}

fn route_settings_search(ctx: &Context, tab: SettingsTab, query: &str) {
    let has = |words: &str| !query.is_empty() && words.contains(query);
    ctx.data_mut(|d| {
        d.insert_temp(Id::new("general-subpage"), if tab == SettingsTab::System {
            if has("taskbar integration floating replacement restore") { GeneralPage::Taskbar }
            else if has("notifications badges quiet attention wiggle flash") { GeneralPage::Notifications }
            else if has("startup maintenance diagnostics backup export import welcome") { GeneralPage::Startup }
            else { GeneralPage::Home }
        } else { GeneralPage::Home });
        d.insert_temp(Id::new("desktop-subpage"), if tab == SettingsTab::Appearance {
            if has("personalization theme dark light glass tint opacity classic settings layout appearance preview live dock preview") { DesktopPage::Personalization }
            else if has("dock icons icon size shape magnification spacing height") { DesktopPage::DockIcons }
            else if has("motion animation performance low-resource preview rendering") { DesktopPage::Motion }
            else if has("contents folders recycle clock media widgets running indicators") { DesktopPage::Contents }
            else if has("launcher calculator documents") { DesktopPage::Launcher }
            else if has("display position auto-hide fullscreen reserve") { DesktopPage::Display }
            else { DesktopPage::Home }
        } else { DesktopPage::Home });
        d.insert_temp(Id::new("updates-subpage"), if tab == SettingsTab::Updates {
            if has("check for updates") { InfoPage::First }
            else if has("automatic updates update preferences beta preview channel") { InfoPage::Second }
            else if has("release notes") { InfoPage::Fourth }
            else { InfoPage::Home }
        } else { InfoPage::Home });
        d.insert_temp(Id::new("about-subpage"), if tab == SettingsTab::About {
            if has("application information version build credits source code") { InfoPage::First }
            else if has("device system information") { InfoPage::Second }
            else if has("help support diagnostics") { InfoPage::Fourth }
            else if has("legal privacy terms") { InfoPage::Fifth }
            else { InfoPage::Home }
        } else { InfoPage::Home });
    });
}

/// Native settings viewport: reuse the original section renderers and commands.
#[allow(clippy::too_many_arguments)]
pub(crate) fn settings_window(
    ctx: &Context,
    settings: &Settings,
    light: bool,
    monitors: usize,
    startup: bool,
    notice: Option<&str>,
    update: &UpdateStatus,
    tab: &mut SettingsTab,
    out: &mut Vec<Command>,
) {
    let mut p = Palette::new(light);
    let modern = !settings.classic_settings_ui;
    if light {
        p.panel = Color32::from_rgb(246, 246, 246);
        p.tile = Color32::WHITE;
        p.border = Color32::from_rgb(219, 223, 230);
        p.text = Color32::BLACK;
        p.muted = Color32::from_rgb(82, 88, 100);
    } else {
        p.panel = Color32::from_rgb(30, 30, 32);
        p.tile = Color32::from_rgb(44, 44, 46);
        p.border = Color32::from_rgb(60, 65, 74);
        p.text = Color32::WHITE;
        p.muted = Color32::from_rgb(173, 181, 195);
    }
    if modern {
        p.panel = if light {
            Color32::from_rgb(243, 246, 250)
        } else {
            Color32::from_rgb(22, 26, 33)
        };
        p.tile = if light {
            Color32::WHITE
        } else {
            Color32::from_rgb(32, 38, 47)
        };
        p.border = if light {
            Color32::from_rgb(213, 223, 235)
        } else {
            Color32::from_rgb(56, 64, 77)
        };
    }
    // Popups and child widgets must inherit the same base theme.
    ctx.set_visuals(p.settings_visuals(light));
    ctx.data_mut(|d| {
        d.insert_temp(
            Id::new("settings-motion-enabled"),
            settings_motion_enabled(settings),
        )
    });
    let mut next = settings.clone();
    let sidebar = if modern {
        p.tile
    } else if light {
        Color32::from_rgb(233, 233, 235)
    } else {
        Color32::from_rgb(37, 37, 39)
    };
    let background = p.panel;
    // Custom window chrome replaces the native Windows caption buttons.
    TopBottomPanel::top("settings-titlebar")
        .exact_height(46.0)
        .frame(Frame::none().fill(sidebar))
        .show(ctx, |ui| {
            p.apply_settings(ui, light);
            let rect = ui.max_rect();
            let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
            let drag_rect = Rect::from_min_max(pos2(rect.left() + 88.0, rect.top()), rect.max);
            let drag = ui.interact(
                drag_rect,
                Id::new("settings-title-drag"),
                Sense::click_and_drag(),
            );
            if drag.double_clicked() {
                ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
            } else if drag.drag_started() {
                ctx.send_viewport_cmd(ViewportCommand::StartDrag);
            }
            let buttons = [
                ("close", "Close Settings", Color32::from_rgb(255, 95, 87)),
                (
                    "minimize",
                    "Minimize Settings",
                    Color32::from_rgb(254, 188, 46),
                ),
                (
                    "maximize",
                    if maximized {
                        "Restore Settings"
                    } else {
                        "Maximize Settings"
                    },
                    Color32::from_rgb(40, 200, 64),
                ),
            ];
            for (index, (id, hint, color)) in buttons.into_iter().enumerate() {
                let center = pos2(rect.left() + 20.0 + index as f32 * 23.0, rect.center().y);
                let hit = Rect::from_center_size(center, vec2(22.0, 28.0));
                let response =
                    ui.interact(hit, Id::new(("settings-window-button", id)), Sense::click());
                response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, hint));
                let hovered = response.hovered();
                let amount = if settings_motion_enabled(settings) {
                    ctx.animate_bool(response.id, hovered)
                } else if hovered {
                    1.0
                } else {
                    0.0
                };
                let radius = 6.5 + amount * 0.75;
                // No caption glyphs, even on hover. Tooltips name each action.
                ui.painter().circle_filled(center, radius, color);
                if response.has_focus() {
                    ui.painter().circle_stroke(
                        center,
                        radius + 2.5,
                        Stroke::new(1.0_f32, p.accent),
                    );
                }
                if settings_activated(ui, &response) {
                    match id {
                        "close" => ctx.send_viewport_cmd(ViewportCommand::Close),
                        "minimize" => ctx.send_viewport_cmd(ViewportCommand::Minimized(true)),
                        _ => ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized)),
                    }
                }
                response.on_hover_text(hint);
            }
            text(
                ui.painter(),
                rect.center(),
                Align2::CENTER_CENTER,
                "CleanDock Settings",
                13.0,
                p.muted,
            );
            // This label reflects the application's overall beta status,
            // independent of the user's selected update channel.
            let beta = Rect::from_center_size(
                pos2(rect.right() - 44.0, rect.center().y),
                vec2(58.0, 23.0),
            );
            let (beta_fill, beta_border, beta_text) = if light {
                (
                    Color32::from_rgb(255, 243, 214),
                    Color32::from_rgb(230, 192, 114),
                    Color32::from_rgb(133, 79, 15),
                )
            } else {
                (
                    Color32::from_rgb(62, 45, 25),
                    Color32::from_rgb(125, 87, 39),
                    Color32::from_rgb(255, 203, 116),
                )
            };
            ui.painter().rect_filled(beta, 11.5, beta_fill);
            ui.painter()
                .rect_stroke(beta, 11.5, Stroke::new(1.0_f32, beta_border));
            text(
                ui.painter(),
                beta.center(),
                Align2::CENTER_CENTER,
                "BETA",
                11.0,
                beta_text,
            );
            ui.painter().line_segment(
                [rect.left_bottom(), rect.right_bottom()],
                Stroke::new(1.0_f32, p.border),
            );
        });
    let compact = ctx.input(|i| i.screen_rect().width()) < 720.0;
    if compact {
        TopBottomPanel::top("settings-compact-navigation")
            .frame(Frame::none().fill(sidebar).inner_margin(10.0))
            .show(ctx, |ui| {
                p.apply_settings(ui, light);
                let mut search = ctx.data_mut(|d| {
                    d.get_temp::<String>(Id::new("settings-search"))
                        .unwrap_or_default()
                });
                ui.add(
                    TextEdit::singleline(&mut search)
                        .desired_width(ui.available_width())
                        .hint_text("Search settings"),
                );
                ctx.data_mut(|d| d.insert_temp(Id::new("settings-search"), search.clone()));
                let query = search.trim().to_lowercase();
                ui.horizontal_wrapped(|ui| {
                    for t in SettingsTab::ALL {
                        if settings_search_route(t, &query)
                            && ui.selectable_label(*tab == t, t.label()).clicked()
                        {
                            *tab = t;
                            route_settings_search(ctx, t, &query);
                        }
                    }
                });
            });
    } else {
        SidePanel::left("settings-navigation")
            .exact_width(if modern { 218.0 } else { 244.0 })
            .resizable(false)
            .frame(Frame::none().fill(sidebar).inner_margin(16.0))
            .show(ctx, |ui| {
                p.apply_settings(ui, light);
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
                    settings_app_icon(ui.painter(), r, light, IconShape::Native);
                    ui.label(RichText::new("Settings").size(20.0).strong().color(p.text));
                });
                ui.add_space(10.0);
                let mut search = ctx.data_mut(|d| {
                    d.get_temp::<String>(Id::new("settings-search"))
                        .unwrap_or_default()
                });
                ui.add(TextEdit::singleline(&mut search).hint_text("Search settings"));
                ctx.data_mut(|d| d.insert_temp(Id::new("settings-search"), search.clone()));
                ui.add_space(8.0);
                let query = search.trim().to_lowercase();
                let nav_height = (ui.available_height() - 54.0).max(40.0);
                ScrollArea::vertical()
                    .id_salt("settings-navigation-scroll")
                    .max_height(nav_height)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for t in SettingsTab::ALL {
                            if !settings_search_route(t, &query) {
                                continue;
                            }
                            let (rect, response) = ui.allocate_exact_size(
                                vec2(ui.available_width(), if modern { 46.0 } else { 54.0 }),
                                Sense::click(),
                            );
                            response.widget_info(|| {
                                WidgetInfo::labeled(
                                    WidgetType::Button,
                                    true,
                                    format!("{}: {}", t.label(), t.description()),
                                )
                            });
                            if settings_activated(ui, &response) {
                                *tab = t;
                                route_settings_search(ctx, t, &query);
                            }
                            let selected = *tab == t;
                            let amount = if settings_motion_enabled(settings) {
                                ctx.animate_bool(response.id.with("selected"), selected)
                            } else if selected {
                                1.0
                            } else {
                                0.0
                            };
                            let hover = if settings_motion_enabled(settings) {
                                ctx.animate_bool(response.id.with("hover"), response.hovered())
                            } else if response.hovered() {
                                1.0
                            } else {
                                0.0
                            };
                            let fill = |c: Color32, alpha: f32| {
                                Color32::from_rgba_unmultiplied(
                                    c.r(),
                                    c.g(),
                                    c.b(),
                                    (alpha.clamp(0.0, 1.0) * 255.0) as u8,
                                )
                            };
                            ui.painter().rect_filled(
                                rect,
                                9.0,
                                fill(
                                    p.accent,
                                    0.10 * hover
                                        + if modern { 0.14 * amount } else { 0.85 * amount },
                                ),
                            );
                            if modern && selected {
                                ui.painter().rect_filled(
                                    Rect::from_min_size(
                                        pos2(rect.left(), rect.top() + 10.0),
                                        vec2(3.0, rect.height() - 20.0),
                                    ),
                                    2.0,
                                    p.accent,
                                );
                            }
                            let icon = match t {
                                SettingsTab::System => Icon::Gear,
                                SettingsTab::Appearance => Icon::Sliders,
                                SettingsTab::Updates => Icon::Refresh,
                                SettingsTab::About => Icon::Gear,
                            };
                            let center = pos2(rect.left() + 19.0, rect.center().y);
                            let icon_color = match t {
                                SettingsTab::Appearance => Color32::from_rgb(106, 92, 201),
                                SettingsTab::Updates => Color32::from_rgb(45, 128, 222),
                                _ => Color32::from_rgb(119, 123, 132),
                            };
                            let artwork: &[u8] = match t {
                                SettingsTab::System => include_bytes!(concat!(
                                    env!("OUT_DIR"),
                                    "/SettingsGeneral-Icon.ico"
                                )),
                                SettingsTab::Updates => include_bytes!(concat!(
                                    env!("OUT_DIR"),
                                    "/SettingsSoftware-Icon.ico"
                                )),
                                SettingsTab::About => {
                                    include_bytes!(concat!(
                                        env!("OUT_DIR"),
                                        "/SettingAbout-Icon.ico"
                                    ))
                                }
                                SettingsTab::Appearance => include_bytes!(concat!(
                                    env!("OUT_DIR"),
                                    "/SettingsDesktop-Icon.ico"
                                )),
                            };
                            let icon_rect = Rect::from_center_size(center, vec2(27.0, 27.0));
                            let painted = if t == SettingsTab::Appearance {
                                paint_themed_settings_icon(ui.painter(), icon_rect, p, true)
                            } else {
                                paint_embedded_icon(ui.painter(), icon_rect, t.label(), artwork)
                            };
                            if !painted {
                                ui.painter().rect_filled(icon_rect, 6.0, icon_color);
                                glyph(ui.painter(), center, icon, Color32::WHITE);
                            }
                            text(
                                ui.painter(),
                                pos2(rect.left() + 46.0, rect.center().y),
                                Align2::LEFT_CENTER,
                                t.label(),
                                14.0,
                                if selected && !modern {
                                    p.on_accent
                                } else {
                                    p.text
                                },
                            );
                            if response.has_focus() {
                                ui.painter()
                                    .rect_stroke(rect, 9.0, Stroke::new(1.0_f32, p.accent));
                            }
                            ui.add_space(2.0);
                        }
                    });
                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    ui.label(
                        RichText::new(format!("Version {}", env!("CARGO_PKG_VERSION")))
                            .small()
                            .color(p.muted),
                    );
                });
            });
    }
    let transition_id = Id::new("settings-page-transition");
    let now = ctx.input(|i| i.time);
    let started = ctx.data_mut(|d| {
        let (previous, started) = d
            .get_temp::<(SettingsTab, f64)>(transition_id)
            .unwrap_or((*tab, now));
        let started = if previous != *tab { now } else { started };
        d.insert_temp(transition_id, (*tab, started));
        started
    });
    let progress = if settings.animations && !settings.reduced_motion && !settings.low_resource_mode
    {
        ((now - started) / (0.18 / settings.animation_profile.speed() as f64)).clamp(0.0, 1.0)
            as f32
    } else {
        1.0
    };
    if progress < 1.0 {
        ctx.request_repaint();
    }
    let compatibility = ctx.data_mut(|d| {
        d.get_temp::<Compatibility>(Id::new("cleandock-compatibility"))
            .unwrap_or_default()
    });
    if compatibility.safe_mode {
        TopBottomPanel::bottom("settings-safe-mode")
            .frame(Frame::none().fill(p.tile).inner_margin(10.0))
            .show(ctx, |ui| {
                p.apply_settings(ui, light);
                ui.label(RichText::new("Safe mode · read-only preferences").strong().color(p.danger));
                msg(ui, p, "Native taskbar replacement and automatic updates are off. Quit and restart normally to retry. If the problem persists, review Help & Support.");
            });
    }
    if let Some(message) = notice {
        TopBottomPanel::bottom("settings-feedback")
            .frame(Frame::none().fill(p.tile).inner_margin(12.0))
            .show(ctx, |ui| {
                p.apply_settings(ui, light);
                let failed =
                    message.starts_with("Failed") || message.to_lowercase().contains("failed");
                ui.label(RichText::new(message).color(if failed { p.danger } else { p.accent }));
                if failed {
                    show_error_suggestion(ui, p, message);
                }
            });
    }
    CentralPanel::default()
        .frame(
            Frame::none()
                .fill(background)
                .inner_margin(if compact { 12.0 } else { 24.0 }),
        )
        .show(ctx, |ui| {
            p.apply_settings(ui, light);
            ui.spacing_mut().item_spacing = vec2(9.0, 12.0);
            ui.spacing_mut().button_padding = vec2(13.0, 7.0);
            ScrollArea::vertical()
                .id_salt(("settings-window-scroll", *tab))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    if modern {
                        ui.set_opacity(0.65 + 0.35 * progress);
                    } else {
                        ui.add_space(8.0 * (1.0 - progress).powi(2));
                    }
                    match *tab {
                        SettingsTab::System => system_tab(ui, p, &mut next, startup, out),
                        SettingsTab::About => about_tab(ui, p, &next, out),
                        SettingsTab::Appearance => appearance_tab(ui, p, &mut next, monitors),
                        SettingsTab::Updates => updates_ui(ui, p, &mut next, update, out),
                    }
                });
        });
    if next != *settings {
        out.push(Command::Apply(next));
    }
}

#[allow(clippy::too_many_arguments)]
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
    p.paint_shell(ui.painter(), rect);
    let mut next = settings.clone();
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(rect.shrink(17.0))
            .layout(Layout::top_down(Align::Min)),
    );
    child.set_clip_rect(ui.clip_rect().intersect(rect.shrink(10.0)));
    p.apply_settings(&mut child, light);
    child.ctx().data_mut(|d| {
        d.insert_temp(
            Id::new("settings-motion-enabled"),
            settings_motion_enabled(settings),
        )
    });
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
        .data_mut(|d| d.get_temp::<SettingsTab>(tab_id).unwrap_or_default());
    let tab_w = (child.available_width() - 24.0) / 2.0;
    child.horizontal_wrapped(|ui| {
        for t in SettingsTab::ALL {
            let chosen = tab == t;
            let button = Button::new(RichText::new(t.label()).strong().color(if chosen {
                p.on_accent
            } else {
                p.text
            }))
            .fill(if chosen { p.accent } else { p.tile });
            if ui.add_sized([tab_w, 32.0], button).clicked() {
                tab = t;
                ui.ctx().data_mut(|d| {
                    d.insert_temp(Id::new("general-subpage"), GeneralPage::Home);
                    d.insert_temp(Id::new("desktop-subpage"), DesktopPage::Home);
                    d.insert_temp(Id::new("updates-subpage"), InfoPage::Home);
                    d.insert_temp(Id::new("about-subpage"), InfoPage::Home);
                });
            }
        }
    });
    child.ctx().data_mut(|d| d.insert_temp(tab_id, tab));
    child.add_space(3.0);

    let height = (rect.bottom() - child.cursor().top() - 38.0).max(45.0);
    ScrollArea::vertical()
        .id_salt(("preferences-scroll", tab))
        .max_height(height)
        .auto_shrink([false, false])
        .show(&mut child, |ui| {
            ui.set_min_width(ui.available_width());
            if let Some(s) = notice {
                ui.label(RichText::new(s).small().color(p.accent));
                show_error_suggestion(ui, p, s);
            }
            match tab {
                SettingsTab::System => system_tab(ui, p, &mut next, startup, out),
                SettingsTab::About => about_tab(ui, p, &next, out),
                SettingsTab::Appearance => appearance_tab(ui, p, &mut next, monitors),
                SettingsTab::Updates => updates_ui(ui, p, &mut next, update, out),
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

// ---------------------------------------------------------------------------
// Shared panel scaffolding
// ---------------------------------------------------------------------------

/// Flat shell for the launcher and drill-down panels.
fn panel(ui: &mut Ui, rect: Rect, light: bool) -> (Ui, Palette) {
    panel_with_glass(ui, rect, light, false)
}

fn panel_with_glass(ui: &mut Ui, rect: Rect, light: bool, native_glass: bool) -> (Ui, Palette) {
    let mut p = Palette::new(light);
    if native_glass {
        p.panel = if light {
            Color32::from_rgba_unmultiplied(240, 246, 255, 180)
        } else {
            Color32::from_rgba_unmultiplied(24, 32, 45, 205)
        };
    }
    p.paint_shell(ui.painter(), rect);
    let mut inner = ui.new_child(
        UiBuilder::new()
            .max_rect(rect.shrink(PANEL_PAD))
            .layout(Layout::top_down(Align::Min)),
    );
    inner.set_clip_rect(ui.clip_rect().intersect(rect.shrink(5.0)));
    p.apply(&mut inner);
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

fn error_suggestion(message: &str) -> Option<&'static str> {
    let m = message.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| m.contains(word));
    if has(&[
        "checksum",
        "sha-256",
        "digest",
        "installer size",
        "size mismatch",
        "installer larger",
        "installer smaller",
        "truncated",
    ]) {
        Some("Do not run the installer. Check for updates again; if the problem persists, report the release to CleanDock support.")
    } else if has(&[
        "404",
        "no public",
        "no stable",
        "no matching windows installer",
    ]) {
        Some("Check the selected update channel. If this is a new release, wait for its Windows installer and checksums to finish publishing.")
    } else if has(&["download cancelled"]) {
        Some("Nothing was installed. Check for updates when you are ready to download again.")
    } else if has(&["403", "429", "rate limit"]) {
        Some("GitHub may be limiting requests. Wait a few minutes, then check again.")
    } else if has(&[
        "timed out",
        "timeout",
        "connection",
        "network",
        "error sending request",
        "dns",
    ]) {
        Some("Check your internet connection and try again. If using a proxy, verify that it allows GitHub downloads.")
    } else if has(&[
        "access denied",
        "permission denied",
        "os error 5",
        "failed to save",
        "disk full",
    ]) {
        Some("Close other CleanDock instances and check available disk space and access to the installation or preferences folder.")
    } else if has(&["taskbar", "explorer"]) && has(&["fail", "error", "could not", "unable"]) {
        Some("Switch to Floating mode and use Restore taskbar in General → Taskbar Integration. Keep recovery files intact.")
    } else if has(&["brightness", "bluetooth", "wi-fi", "radio", "audio"])
        && has(&["fail", "unavailable", "not available", "unable"])
    {
        Some("Try the equivalent control in Windows Settings and check your device is connected and supported.")
    } else if has(&["setup cancelled", "installer", "installation failed"]) {
        Some("Close any open CleanDock installer, then check for updates again and follow the setup prompts.")
    } else if has(&["failed", "couldn't", "could not", "unable", "error"]) {
        Some("Try the action again. If it still fails, use Help & Support in About and include the error shown above.")
    } else {
        None
    }
}

fn show_error_suggestion(ui: &mut Ui, p: Palette, message: &str) {
    if let Some(suggestion) = error_suggestion(message) {
        ui.label(RichText::new("What to try").strong().color(p.text));
        msg(ui, p, suggestion);
    }
}

fn msg(ui: &mut Ui, p: Palette, message: &str) {
    ui.label(RichText::new(message).size(12.0).color(p.muted));
}

fn section(ui: &mut Ui, p: Palette, text: &str) {
    ui.label(RichText::new(text).size(13.0).strong().color(p.text));
}

/// Allocate a fixed scroll viewport once; rows and status text never expand
/// the native flyout. Returns a separate clipped `Ui` for the footer.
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

/// The three clipped regions of one list row.
struct RowRects {
    row: Rect,
    label: Rect,
    action: Rect,
}

/// Stable per-row bounds, or `None` when the row is scrolled out of view.
/// Do not replace a ScrollArea's clip rectangle.
fn row_rects(ui: &mut Ui, height: f32, action_w: f32) -> Option<RowRects> {
    let (r, _) =
        ui.allocate_exact_size(vec2(ui.available_width().max(1.0), height), Sense::hover());
    if !ui.is_rect_visible(r) {
        return None;
    }
    let action_w = action_w.min((r.width() * 0.4).max(32.0));
    let action = Rect::from_center_size(
        pos2(r.right() - action_w / 2.0 - 3.0, r.center().y),
        vec2(action_w, 28.0),
    );
    let label = Rect::from_min_max(
        pos2(r.left() + 36.0, r.top()),
        pos2((action.left() - 5.0).max(r.left() + 36.0), r.bottom()),
    );
    Some(RowRects {
        row: r,
        label,
        action,
    })
}

fn scan_status(ui: &mut Ui, p: Palette, busy: bool, message: Option<&str>, default: &str) {
    if !busy && message.is_none() {
        return;
    }
    ui.horizontal_top(|ui| {
        if busy {
            ui.spinner();
        }
        ui.add(
            Label::new(
                RichText::new(message.unwrap_or(default))
                    .size(12.0)
                    .color(p.muted),
            )
            .wrap(),
        );
    });
}

/// Header strip shared by the Wi-Fi and Bluetooth pages: radio toggle + scan.
struct RadioHeader<'a> {
    label: &'a str,
    state: Option<bool>,
    busy: bool,
    scan_label: &'a str,
    toggle: fn(bool) -> Command,
    scan: Command,
}

fn network_header(ui: &mut Ui, p: Palette, h: RadioHeader<'_>, out: &mut Vec<Command>) {
    ui.horizontal_wrapped(|ui| {
        let mut on = h.state.unwrap_or(false);
        let toggled = ui
            .add_enabled(
                h.state.is_some() && !h.busy,
                Checkbox::new(&mut on, h.label),
            )
            .changed();
        if toggled {
            out.push((h.toggle)(on));
        }
        if ui
            .add_enabled(!h.busy && h.state != Some(false), Button::new(h.scan_label))
            .clicked()
        {
            out.push(h.scan);
        }
        if h.state.is_none() {
            msg(ui, p, "Radio unavailable");
        }
    });
    ui.separator();
}

// ---------------------------------------------------------------------------
// Wi-Fi
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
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
    let bounds = rect.shrink(PANEL_PAD);
    header(&mut ui, p, "Wi-Fi", out);
    network_header(
        &mut ui,
        p,
        RadioHeader {
            label: "Wi-Fi",
            state: radios.wifi,
            busy: list.busy,
            scan_label: "Refresh",
            toggle: Command::Wifi,
            scan: Command::WifiScan,
        },
        out,
    );
    let privacy = list
        .message
        .as_deref()
        .is_some_and(|s| s.to_lowercase().contains("location"));
    let mut footer = scroll_body(
        &mut ui,
        bounds,
        if privacy { 60.0 } else { 33.0 },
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
                wifi_choice_card(ui, p, &n, list.busy, input, out);
            }
            if radios.wifi == Some(false) {
                msg(ui, p, "Wi-Fi is off. Turn it on to discover networks.");
                return;
            }
            if list.networks.is_empty() && !list.busy {
                msg(ui, p, "No networks found. Refresh to scan again.");
            }
            for n in &list.networks {
                wifi_row(ui, p, n, list.busy, input, out);
            }
        },
    );
    footer.separator();
    if footer.small_button("More network settings").clicked() {
        out.push(Command::Uri(uri::WIFI));
    }
    if privacy && footer.small_button("Location privacy settings").clicked() {
        out.push(Command::Uri(uri::LOCATION_PRIVACY));
    }
}

/// Connect / forget card for the network the user picked.
fn wifi_choice_card(
    ui: &mut Ui,
    p: Palette,
    n: &WifiNetwork,
    busy: bool,
    input: &mut PanelInput,
    out: &mut Vec<Command>,
) {
    if input.scroll_to_wifi_choice {
        ui.scroll_to_cursor(Some(Align::TOP));
        input.scroll_to_wifi_choice = false;
    }
    section(ui, p, &n.name);
    msg(ui, p, n.security.label());
    let needs_password = n.security != WifiSecurity::Open && n.profile.is_none();
    if needs_password {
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
        let enabled = !busy && (!needs_password || !input.password.is_empty());
        let connect = Button::new(RichText::new("Connect").color(p.on_accent)).fill(p.accent);
        if ui.add_enabled(enabled, connect).clicked() {
            let password = needs_password
                .then(|| WifiPassword(Zeroizing::new(std::mem::take(&mut *input.password))));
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
                    .add_enabled(!busy, Button::new("Forget network"))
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

fn wifi_row(
    ui: &mut Ui,
    p: Palette,
    n: &WifiNetwork,
    busy: bool,
    input: &mut PanelInput,
    out: &mut Vec<Command>,
) {
    ui.push_id((n.interface, &n.ssid, n.security.label()), |ui| {
        let Some(RowRects {
            row: r,
            label,
            action,
        }) = row_rects(ui, 49.0, 96.0)
        else {
            return;
        };
        let mut row = sub_ui(ui, r);
        if n.connected {
            row.painter().rect_filled(r, 6.0, p.tile);
        }
        glyph(
            row.painter(),
            pos2(r.left() + 17.0, r.center().y),
            Icon::Wifi,
            if n.connected { p.accent } else { p.text },
        );
        let detail = if n.connected {
            format!("Connected · {}%", n.signal)
        } else {
            let saved = if n.profile.is_some() { " · Saved" } else { "" };
            format!("{} · {}%{saved}", n.security.label(), n.signal)
        };
        fitted(row.painter(), line_rect(label, -8.0), &n.name, 14.0, p.text);
        fitted(row.painter(), line_rect(label, 9.0), &detail, 11.0, p.muted);
        row.interact(
            label,
            Id::new(("network-name", n.interface, &n.ssid)),
            Sense::hover(),
        )
        .on_hover_text(format!("{}\n{detail}", n.name));

        if n.connected {
            if row.put(action, Button::new("Disconnect")).clicked() && !busy {
                out.push(Command::WifiDisconnect(n.interface));
            }
        } else if n.connectable && (n.profile.is_some() || n.security.can_create_profile()) {
            if row.put(action, Button::new("Connect")).clicked() && !busy {
                input.clear_sensitive();
                input.wifi_choice = Some(n.clone());
                input.auto_connect = true;
                input.scroll_to_wifi_choice = true;
            }
        } else {
            fitted(row.painter(), action, "Setup required", 10.5, p.muted);
        }
    });
}

// ---------------------------------------------------------------------------
// Bluetooth
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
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
    let bounds = rect.shrink(PANEL_PAD);
    header(&mut ui, p, "Bluetooth", out);
    network_header(
        &mut ui,
        p,
        RadioHeader {
            label: "Bluetooth",
            state: radios.bluetooth,
            busy: list.busy,
            scan_label: "Find devices",
            toggle: Command::Bluetooth,
            scan: Command::BluetoothScan,
        },
        out,
    );
    let mut footer = scroll_body(&mut ui, bounds, 47.0, "bluetooth-scroll-v4", |ui| {
        scan_status(
            ui,
            p,
            list.busy,
            list.message.as_deref(),
            "Looking for nearby devices…",
        );
        if let Some(id) = input.confirm_remove.clone() {
            bluetooth_remove_card(ui, p, list, id, input, out);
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
                bluetooth_row(ui, p, d, list.busy, input, out);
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
        out.push(Command::Uri(uri::BLUETOOTH));
    }
    msg(&mut footer, p, "Pairing may show a Windows confirmation.");
}

fn bluetooth_remove_card(
    ui: &mut Ui,
    p: Palette,
    list: &BluetoothList,
    id: String,
    input: &mut PanelInput,
    out: &mut Vec<Command>,
) {
    if input.scroll_to_bluetooth_choice {
        ui.scroll_to_cursor(Some(Align::TOP));
        input.scroll_to_bluetooth_choice = false;
    }
    let name = list
        .devices
        .iter()
        .find(|d| d.id == id)
        .map_or("this device", |d| d.name.as_str());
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

fn bluetooth_row(
    ui: &mut Ui,
    p: Palette,
    d: &BluetoothEntry,
    busy: bool,
    input: &mut PanelInput,
    out: &mut Vec<Command>,
) {
    ui.push_id(&d.id, |ui| {
        let Some(RowRects {
            row: r,
            label,
            action,
        }) = row_rects(ui, 48.0, 84.0)
        else {
            return;
        };
        let mut row = sub_ui(ui, r);
        if d.connected {
            row.painter().rect_filled(r, 6.0, p.tile);
        }
        glyph(
            row.painter(),
            pos2(r.left() + 17.0, r.center().y),
            Icon::Bluetooth,
            if d.connected { p.accent } else { p.text },
        );
        let detail = match (d.connected, d.paired) {
            (true, _) => "Connected",
            (false, true) => "Paired",
            (false, false) => "Available",
        };
        fitted(row.painter(), line_rect(label, -8.0), &d.name, 14.0, p.text);
        fitted(row.painter(), line_rect(label, 9.0), detail, 11.0, p.muted);
        row.interact(label, Id::new(("device-name", &d.id)), Sense::hover())
            .on_hover_text(&d.name);
        if d.paired {
            if row.put(action, Button::new("Remove")).clicked() && !busy {
                input.confirm_remove = Some(d.id.clone());
                input.scroll_to_bluetooth_choice = true;
            }
        } else if d.can_pair && row.put(action, Button::new("Pair")).clicked() && !busy {
            out.push(Command::BluetoothPair(d.id.clone()));
        }
    });
}

// ---------------------------------------------------------------------------
// Launcher
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EntryKind {
    App { pinned: bool },
    File,
    Folder,
}

struct Entry<'a> {
    name: &'a str,
    detail: &'a str,
    target: &'a Path,
    args: &'a str,
    kind: EntryKind,
}

fn paint_file_icon(painter: &Painter, icon_rect: Rect, p: Palette, folder: bool) {
    if folder {
        painter.rect_filled(
            Rect::from_min_size(icon_rect.min + vec2(2.0, 5.0), vec2(20.0, 16.0)),
            3.0,
            p.accent.gamma_multiply(0.75),
        );
        painter.rect_filled(
            Rect::from_min_size(icon_rect.min + vec2(3.0, 2.0), vec2(9.0, 7.0)),
            2.0,
            p.accent,
        );
    } else {
        let sheet = icon_rect.shrink(3.0);
        painter.rect_stroke(sheet, 3.0, Stroke::new(1.2_f32, p.muted));
        for y in [7.0, 11.0, 15.0] {
            painter.line_segment(
                [
                    sheet.min + vec2(3.0, y),
                    pos2(sheet.right() - 3.0, sheet.top() + y),
                ],
                Stroke::new(1.0_f32, p.muted),
            );
        }
    }
}

fn launcher_row(
    ui: &mut Ui,
    p: Palette,
    e: &Entry<'_>,
    icons: &HashMap<String, TextureHandle>,
    shape: IconShape,
    out: &mut Vec<Command>,
) {
    let is_app = matches!(e.kind, EntryKind::App { .. });
    ui.push_id((key_of(e.target), is_app), |ui| {
        let Some(RowRects {
            row: r,
            label,
            action,
        }) = row_rects(ui, 42.0, 76.0)
        else {
            return;
        };
        let mut row = sub_ui(ui, r);
        let open_area = Rect::from_min_max(r.min, pos2(action.left() - 2.0, r.bottom()));
        let response = row.interact(open_area, row.make_persistent_id("open"), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, e.name));
        if response.hovered() {
            row.painter().rect_filled(r, 6.0, p.tile);
        }
        if response.has_focus() {
            focus_ring(row.painter(), r, 6.0, p);
        }
        let icon_rect =
            Rect::from_center_size(pos2(r.left() + 17.0, r.center().y), vec2(24.0, 24.0));
        match e.kind {
            EntryKind::App { .. } => {
                app_icon(&row, p, icon_rect, e.name, e.target, icons, shape, out)
            }
            EntryKind::Folder => paint_file_icon(row.painter(), icon_rect, p, true),
            EntryKind::File => paint_file_icon(row.painter(), icon_rect, p, false),
        }
        fitted(row.painter(), line_rect(label, -7.0), e.name, 13.5, p.text);
        fitted(
            row.painter(),
            line_rect(label, 9.0),
            e.detail,
            10.5,
            p.muted,
        );
        if response.clicked() {
            out.push(Command::Launch {
                target: e.target.to_owned(),
                args: e.args.to_owned(),
            });
        }
        response
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(format!("{}\n{}", e.name, e.target.display()));

        match e.kind {
            EntryKind::App { pinned } => {
                let (label, tip) = if pinned {
                    ("Unpin", "Remove from dock")
                } else {
                    ("Pin", "Pin to dock")
                };
                if row
                    .put(action, Button::new(label))
                    .on_hover_text(tip)
                    .clicked()
                {
                    out.push(if pinned {
                        Command::UnpinApp(e.target.to_owned())
                    } else {
                        Command::PinApp {
                            name: e.name.to_owned(),
                            target: e.target.to_owned(),
                            args: e.args.to_owned(),
                        }
                    });
                }
            }
            EntryKind::File | EntryKind::Folder => {
                if row
                    .put(action, Button::new("Location"))
                    .on_hover_text("Show in File Explorer")
                    .clicked()
                {
                    out.push(Command::ShowInFolder(e.target.to_owned()));
                }
            }
        }
    });
}

/// Paint a user-selected icon silhouette and return the inner artwork
/// area. This never crops the original Windows logo or changes its hitbox.
pub(crate) fn icon_tile(
    painter: &Painter,
    rect: Rect,
    shape: IconShape,
    light: bool,
    alpha: f32,
) -> Rect {
    if shape == IconShape::Native {
        return rect;
    }
    let size = rect.width().min(rect.height());
    let palette = Palette::new(light);
    let radius = shape.radius(size);
    painter.rect_filled(rect, radius, palette.tile.gamma_multiply(alpha));
    painter.rect_stroke(
        rect,
        radius,
        Stroke::new(1.0_f32, palette.border.gamma_multiply(alpha)),
    );
    rect.shrink(shape.artwork_inset(size))
}

fn paint_embedded_icon(p: &Painter, rect: Rect, key: &str, bytes: &[u8]) -> bool {
    // Cache the supplied artwork in egui, including for launcher and update pages.
    let id = Id::new(("embedded-icon", key));
    let ctx = p.ctx();
    let cached = ctx.data_mut(|d| d.get_temp::<Option<TextureHandle>>(id));
    let texture = cached.unwrap_or_else(|| {
        let loaded = ::image::load_from_memory_with_format(bytes, ::image::ImageFormat::Ico)
            .ok()
            .map(|image| {
                let rgba = image.into_rgba8();
                ctx.load_texture(
                    key,
                    ColorImage::from_rgba_unmultiplied(
                        [rgba.width() as usize, rgba.height() as usize],
                        rgba.as_raw(),
                    ),
                    TextureOptions::LINEAR,
                )
            });
        ctx.data_mut(|d| d.insert_temp(id, loaded.clone()));
        loaded
    });
    if let Some(texture) = texture {
        p.image(
            texture.id(),
            rect,
            Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
            Color32::WHITE,
        );
        return true;
    }
    false
}

fn settings_app_artwork(light: bool) -> (&'static str, &'static [u8]) {
    if light {
        (
            "settings-artwork-light",
            include_bytes!(concat!(env!("OUT_DIR"), "/CleanDockSettingsIcon-Dark.ico")),
        )
    } else {
        (
            "settings-artwork-dark",
            include_bytes!(concat!(env!("OUT_DIR"), "/CleanDockSettingsIcon-White.ico")),
        )
    }
}

#[cfg(test)]
#[test]
fn settings_artwork_follows_theme() {
    let (light_key, light_bytes) = settings_app_artwork(true);
    let (dark_key, dark_bytes) = settings_app_artwork(false);
    assert_ne!(
        light_key, dark_key,
        "each theme needs its own texture cache"
    );
    assert_eq!(
        light_bytes,
        include_bytes!(concat!(env!("OUT_DIR"), "/CleanDockSettingsIcon-Dark.ico")).as_slice()
    );
    assert_eq!(
        dark_bytes,
        include_bytes!(concat!(env!("OUT_DIR"), "/CleanDockSettingsIcon-White.ico")).as_slice()
    );
}

/// Theme-specific CleanDock settings artwork, with an original drawn gear as fallback.
pub fn settings_app_icon(p: &Painter, rect: Rect, light: bool, shape: IconShape) {
    let (key, bytes) = settings_app_artwork(light);
    if paint_embedded_icon(p, rect, key, bytes) {
        return;
    }
    let size = rect.width().min(rect.height());
    if size <= 0.0 {
        return;
    }
    let c = rect.center();
    let radius = shape.radius(size);
    let (base, edge, steel, highlight, hub) = if light {
        (
            Color32::from_rgb(217, 223, 230),
            Color32::from_rgb(164, 174, 186),
            Color32::from_rgb(77, 91, 108),
            Color32::from_rgb(248, 250, 253),
            Color32::from_rgb(38, 109, 159),
        )
    } else {
        (
            Color32::from_rgb(52, 62, 77),
            Color32::from_rgb(96, 111, 131),
            Color32::from_rgb(195, 208, 224),
            Color32::from_rgb(235, 242, 250),
            Color32::from_rgb(102, 188, 233),
        )
    };
    p.rect_filled(rect, radius, base);
    p.rect_stroke(rect, radius, Stroke::new((size * 0.025).max(0.7), edge));
    let core = size * 0.238;
    let root = size * 0.20;
    let tip = size * 0.326;
    p.circle_filled(c, core, steel);
    // Ten individually drawn trapezoidal teeth form a distinct gear.
    for i in 0..10 {
        let a = i as f32 * TAU / 10.0;
        let at = |angle: f32, r: f32| c + vec2(angle.cos(), angle.sin()) * r;
        p.add(Shape::convex_polygon(
            vec![
                at(a - 0.23, root),
                at(a - 0.12, tip),
                at(a + 0.12, tip),
                at(a + 0.23, root),
            ],
            steel,
            Stroke::NONE,
        ));
    }
    p.circle_filled(c, size * 0.152, base);
    p.circle_stroke(
        c,
        size * 0.163,
        Stroke::new((size * 0.025).max(0.65), highlight),
    );
    p.circle_filled(c, size * 0.083, hub);
}

fn built_in_settings_row(
    ui: &mut Ui,
    p: Palette,
    light: bool,
    shape: IconShape,
    out: &mut Vec<Command>,
) {
    let Some(RowRects {
        row: r,
        label,
        action,
    }) = row_rects(ui, 42.0, 76.0)
    else {
        return;
    };
    let row = sub_ui(ui, r);
    let response = row.interact(
        r,
        row.make_persistent_id("internal-settings-row"),
        Sense::click(),
    );
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "CleanDock Settings"));
    if response.hovered() {
        row.painter().rect_filled(r, 6.0, p.tile);
    }
    if response.has_focus() {
        focus_ring(row.painter(), r, 6.0, p);
    }
    settings_app_icon(
        row.painter(),
        Rect::from_center_size(pos2(r.left() + 17.0, r.center().y), vec2(25.0, 25.0)),
        light,
        shape,
    );
    fitted(
        row.painter(),
        line_rect(label, -7.0),
        "CleanDock Settings",
        13.5,
        p.text,
    );
    fitted(
        row.painter(),
        line_rect(label, 9.0),
        "Built-in app",
        10.5,
        p.muted,
    );
    fitted(row.painter(), action, "Pinned", 11.0, p.muted);
    if response.clicked() {
        out.push(Command::Settings);
    }
}

fn app_icon(
    ui: &Ui,
    p: Palette,
    r: Rect,
    _name: &str,
    target: &Path,
    icons: &HashMap<String, TextureHandle>,
    shape: IconShape,
    out: &mut Vec<Command>,
) {
    let r = icon_tile(ui.painter(), r, shape, p.text.r() < 128, 1.0);
    if let Some(icon) = icons.get(&key_of(target)) {
        ui.painter().image(
            icon.id(),
            r,
            Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        // A neutral application-window placeholder, never a numbered or
        // lettered tile. The actual Shell icon replaces it when available.
        let painter = ui.painter();
        painter.rect_filled(r, 5.0, p.tile);
        let window = r.shrink(4.0);
        painter.rect_stroke(window, 2.0, Stroke::new(1.4_f32, p.muted));
        painter.line_segment(
            [
                window.left_top() + vec2(0.0, 5.0),
                window.right_top() + vec2(0.0, 5.0),
            ],
            Stroke::new(1.2_f32, p.muted),
        );
        out.push(Command::RequestIcon(target.to_owned()));
    }
}

/// Applications matching `query`, best match first, ties broken by name.
fn rank_apps<'a>(apps: &'a [LauncherEntry], query: &str) -> Vec<&'a LauncherEntry> {
    let mut matching: Vec<_> = apps
        .iter()
        .filter_map(|e| {
            crate::file_search::app_rank(&e.name, query)
                .or_else(|| {
                    let exe = e.target.file_stem()?.to_str()?;
                    if e.target.extension()?.eq_ignore_ascii_case("exe") {
                        crate::file_search::app_rank(exe, query)
                    } else {
                        None
                    }
                })
                .map(|rank| (rank, e))
        })
        .collect();
    matching.sort_by_cached_key(|(rank, e)| (*rank, e.name.to_lowercase()));
    matching.into_iter().map(|(_, e)| e).collect()
}

/// What pressing Enter in the search box should do.
fn enter_command(
    show_apps: bool,
    show_files: bool,
    query: &str,
    settings_match: bool,
    matching: &[&LauncherEntry],
    files: &FileSearchResult,
    valid_files: bool,
) -> Option<Command> {
    let first_file = || {
        if !(show_files && valid_files && !files.busy) {
            return None;
        }
        files.files.first().map(|f| Command::Launch {
            target: f.path.clone(),
            args: String::new(),
        })
    };
    if !show_apps {
        return first_file();
    }
    let wants_settings = settings_match
        && (matching.is_empty()
            || query.eq_ignore_ascii_case("settings")
            || query.eq_ignore_ascii_case("cleandock settings"));
    if wants_settings {
        Some(Command::Settings)
    } else if let Some(e) = matching.first() {
        Some(Command::Launch {
            target: e.target.clone(),
            args: e.args.clone(),
        })
    } else {
        first_file()
    }
}

/// Everything the launcher's result list needs, computed once per frame.
struct LauncherView<'a> {
    query: &'a str,
    kind: SearchKind,
    matching: &'a [&'a LauncherEntry],
    settings_match: bool,
    valid_files: bool,
}

#[allow(clippy::too_many_arguments)]
fn launcher_apps_section(
    ui: &mut Ui,
    p: Palette,
    light: bool,
    v: &LauncherView<'_>,
    loading: bool,
    apps_empty: bool,
    settings: &Settings,
    icons: &HashMap<String, TextureHandle>,
    _input: &mut PanelInput,
    out: &mut Vec<Command>,
) {
    let query_empty = v.query.is_empty();
    if query_empty {
        section(ui, p, "Pinned");
        let columns = ((ui.available_width() + 6.0) / 75.0)
            .floor()
            .clamp(2.0, 6.0) as usize;
        let width = ((ui.available_width() - (columns - 1) as f32 * 6.0) / columns as f32).max(1.0);
        let count = settings.pinned.len() + 1;
        for base in (0..count).step_by(columns) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for index in base..(base + columns).min(count) {
                    let (rect, response) =
                        ui.allocate_exact_size(vec2(width, 73.0), Sense::click());
                    let painter = ui.painter();
                    if response.hovered() {
                        painter.rect_filled(rect, 9.0, p.tile);
                    }
                    if response.has_focus() {
                        focus_ring(painter, rect, 9.0, p);
                    }
                    let image = Rect::from_center_size(
                        pos2(rect.center().x, rect.top() + 23.0),
                        vec2(33.0, 33.0),
                    );
                    let label_rect = Rect::from_min_max(
                        pos2(rect.left() + 3.0, rect.top() + 47.0),
                        pos2(rect.right() - 3.0, rect.bottom() - 4.0),
                    );
                    if index == 0 {
                        settings_app_icon(painter, image, light, settings.icon_shape);
                        fitted(painter, label_rect, "Settings", 11.5, p.text);
                        response.widget_info(|| {
                            WidgetInfo::labeled(WidgetType::Button, true, "CleanDock Settings")
                        });
                        if response.clicked() {
                            out.push(Command::Settings);
                        }
                        response.on_hover_text("CleanDock Settings");
                    } else {
                        let pin = &settings.pinned[index - 1];
                        app_icon(
                            ui,
                            p,
                            image,
                            &pin.name,
                            &pin.path,
                            icons,
                            settings.icon_shape,
                            out,
                        );
                        fitted(painter, label_rect, &pin.name, 11.5, p.text);
                        response.widget_info(|| {
                            WidgetInfo::labeled(WidgetType::Button, true, pin.name.as_str())
                        });
                        if response.clicked() {
                            out.push(Command::Launch {
                                target: pin.path.clone(),
                                args: pin.args.clone(),
                            });
                        }
                        response.context_menu(|ui| {
                            if ui.button("Unpin").clicked() {
                                out.push(Command::UnpinApp(pin.path.clone()));
                                ui.close_menu();
                            }
                        });
                        response.on_hover_text(pin.name.as_str());
                    }
                }
            });
        }
        ui.add_space(8.0);
    }
    section(
        ui,
        p,
        if query_empty {
            "All apps"
        } else {
            "Applications"
        },
    );
    if loading && apps_empty {
        scan_status(ui, p, true, None, "Loading installed apps…");
    }
    if !query_empty && v.settings_match {
        built_in_settings_row(ui, p, light, settings.icon_shape, out);
    }
    if v.matching.is_empty() && !loading && !v.settings_match {
        msg(ui, p, "No matching applications.");
    }
    for e in v.matching {
        let pinned = settings
            .pinned
            .iter()
            .any(|pin| key_of(&pin.path) == key_of(&e.target));
        if query_empty && pinned {
            continue;
        }
        launcher_row(
            ui,
            p,
            &Entry {
                name: &e.name,
                detail: if pinned { "Pinned" } else { "Application" },
                target: &e.target,
                args: &e.args,
                kind: EntryKind::App { pinned },
            },
            icons,
            settings.icon_shape,
            out,
        );
    }
}

fn launcher_files_section(
    ui: &mut Ui,
    p: Palette,
    v: &LauncherView<'_>,
    files: &FileSearchResult,
    icons: &HashMap<String, TextureHandle>,
    out: &mut Vec<Command>,
) {
    section(ui, p, "Files and folders");
    if v.query.is_empty() {
        msg(
            ui,
            p,
            "Enter a filename or folder name to search your personal folders.",
        );
    } else if !v.valid_files || files.busy {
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
            let kind_label = if file.folder { "Folder" } else { "File" };
            launcher_row(
                ui,
                p,
                &Entry {
                    name: &file.name,
                    detail: &format!("{kind_label} · {parent}"),
                    target: &file.path,
                    args: "",
                    kind: if file.folder {
                        EntryKind::Folder
                    } else {
                        EntryKind::File
                    },
                },
                icons,
                IconShape::Native,
                out,
            );
        }
    }
    if v.valid_files && files.limited {
        msg(
            ui,
            p,
            "Search limited to indexed personal folders. Enter an exact local path for other files.",
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub fn launcher(
    ui: &mut Ui,
    rect: Rect,
    light: bool,
    apps: &[LauncherEntry],
    files: &FileSearchResult,
    recent: &[crate::platform::dock_extras::Entry],
    settings: &Settings,
    icons: &HashMap<String, TextureHandle>,
    input: &mut PanelInput,
    loading: bool,
    notice: Option<&str>,
    out: &mut Vec<Command>,
) {
    let (mut ui, p) = panel(ui, rect, light);
    let bounds = rect.shrink(PANEL_PAD);
    ui.horizontal(|ui| {
        ui.label(RichText::new("Search").size(20.0).strong().color(p.text));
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
        [ui.available_width(), 32.0],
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

    let matching = rank_apps(apps, &query);
    let view = LauncherView {
        query: &query,
        kind: input.search_kind,
        matching: &matching,
        settings_match: crate::file_search::app_rank("CleanDock Settings", &query).is_some(),
        valid_files: files.query.trim() == query,
    };
    let show_apps = view.kind != SearchKind::Files;
    let show_files = view.kind != SearchKind::Apps;

    let mut footer = scroll_body(&mut ui, bounds, 46.0, "launcher-scroll-v4", |ui| {
        if let Some(n) = notice {
            msg(ui, p, n);
        }
        if settings.quick_calculator {
            if let Some(result) = crate::dock_features::quick_result(&query) {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&result).size(23.).strong());
                    if ui.button("Copy").clicked() {
                        ui.output_mut(|o| o.copied_text = result.clone());
                    }
                });
            }
        }
        if settings.quick_commands && !query.is_empty() {
            let lower = query.to_lowercase();
            for (label, cmd) in [
                ("Display settings", Command::View(Page::Display)),
                ("Sound settings", Command::View(Page::Sound)),
                ("Bluetooth", Command::View(Page::Bluetooth)),
                ("Wi-Fi", Command::View(Page::Wifi)),
                ("Task View", Command::Shortcut(&[0x5b, 0x09])),
                ("Notification center", Command::View(Page::Notifications)),
                ("Recycle Bin", Command::Uri("shell:RecycleBinFolder")),
            ] {
                if label.to_lowercase().contains(&lower) && ui.button(label).clicked() {
                    out.push(cmd);
                }
            }
        }
        if settings.recent_documents && query.is_empty() && show_files && !recent.is_empty() {
            section(ui, p, "Recent documents");
            for entry in recent.iter().take(8) {
                if ui.button(&entry.name).clicked() {
                    out.push(Command::Launch {
                        target: entry.path.clone(),
                        args: String::new(),
                    });
                }
            }
        }
        if show_apps {
            launcher_apps_section(
                ui,
                p,
                light,
                &view,
                loading,
                apps.is_empty(),
                settings,
                icons,
                input,
                out,
            );
        }
        if show_files && (!query.is_empty() || view.kind == SearchKind::Files) {
            launcher_files_section(ui, p, &view, files, icons, out);
        }
    });

    // A single-line TextEdit surrenders focus when Enter is pressed, so
    // `has_focus()` alone is already false on the frame that matters.
    let submitted =
        (response.has_focus() || response.lost_focus()) && ui.input(|i| i.key_pressed(Key::Enter));
    if submitted
        && !query.is_empty()
        && !(settings.quick_calculator && crate::dock_features::quick_result(&query).is_some())
    {
        out.extend(enter_command(
            show_apps,
            show_files,
            &query,
            view.settings_match,
            &matching,
            files,
            view.valid_files,
        ));
    }

    footer.separator();
    launcher_footer(&mut footer, p, out);
}

fn launcher_footer(ui: &mut Ui, p: Palette, out: &mut Vec<Command>) -> Rect {
    ui.horizontal(|ui| {
        if ui.small_button("Settings").clicked() {
            out.push(Command::Settings);
        }
        if ui.small_button("Windows settings").clicked() {
            out.push(Command::Uri(uri::SETTINGS));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let (r, _) = ui.allocate_exact_size(vec2(34.0, 32.0), Sense::hover());
            if tiny_button(ui, r, p, "launcher-power", Icon::Power, "Power options") {
                out.push(Command::PowerMenu);
            }
            r
        })
        .inner
    })
    .inner
}

// ---------------------------------------------------------------------------
// Detail pages (sound, accessibility, airplane, night light, display)
// ---------------------------------------------------------------------------

fn page_title(page: Page) -> &'static str {
    match page {
        Page::Sound => "Sound output",
        Page::Accessibility => "Accessibility",
        _ => "Display",
    }
}

/// `(title, shown shortcut, keys)` for the accessibility page.
const ACCESSIBILITY_SHORTCUTS: [(&str, &str, &[u16]); 4] = [
    (
        "Narrator",
        "Win + Ctrl + Enter",
        &[vk::LWIN, vk::CONTROL, vk::RETURN],
    ),
    ("Magnifier", "Win + +", &[vk::LWIN, vk::ADD]),
    (
        "On-screen keyboard",
        "Win + Ctrl + O",
        &[vk::LWIN, vk::CONTROL, vk::O],
    ),
    ("Live captions", "Win + Ctrl + L", LIVE_CAPTIONS),
];

#[allow(clippy::too_many_arguments)]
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
    header(&mut ui, p, page_title(page), out);
    ui.separator();
    let bounds = rect.shrink(PANEL_PAD);
    let _ = scroll_body(
        &mut ui,
        bounds,
        0.0,
        "extra-panel-scroll",
        |ui| match page {
            Page::Sound => sound_page(ui, p, &state, outputs, out),
            Page::Accessibility => {
                for (title, shortcut, keys) in ACCESSIBILITY_SHORTCUTS {
                    ui.horizontal(|ui| {
                        if ui.button(title).clicked() {
                            out.push(Command::Shortcut(keys));
                        }
                        msg(ui, p, shortcut);
                    });
                }
                if ui.button("More accessibility settings").clicked() {
                    out.push(Command::Uri(uri::ACCESSIBILITY));
                }
            }
            // `Display` and any page without a bespoke view of its own.
            _ => display_page(ui, p, &state, out),
        },
    );
}

fn sound_page(
    ui: &mut Ui,
    p: Palette,
    state: &State<'_>,
    outputs: &[AudioOutput],
    out: &mut Vec<Command>,
) {
    let mut v = (state.audio.level * 100.0).round().clamp(0.0, 100.0) as u8;
    let slider = Slider::new(&mut v, 0..=100).suffix("%").text("Volume");
    if ui.add_enabled(state.audio.available, slider).changed() {
        out.push(Command::Volume(v as f32 / 100.0));
    }
    let mute_label = if state.audio.muted { "Unmute" } else { "Mute" };
    if ui
        .add_enabled(state.audio.available, Button::new(mute_label))
        .clicked()
    {
        out.push(Command::Mute);
    }
    section(ui, p, "Available outputs");
    for device in outputs {
        let marker = if device.current { "●  " } else { "○  " };
        ui.label(format!("{marker}{}", device.name));
    }
    if outputs.is_empty() {
        msg(ui, p, "No output devices found.");
    }
    msg(ui, p, "Windows manages the system default output.");
    if ui.button("Change output in Windows").clicked() {
        out.push(Command::Uri(uri::SOUND));
    }
}

fn display_page(ui: &mut Ui, p: Palette, state: &State<'_>, out: &mut Vec<Command>) {
    if let Some(mut v) = state.brightness {
        let slider = Slider::new(&mut v, 0..=100).suffix("%").text("Brightness");
        if ui.add(slider).changed() {
            out.push(Command::Brightness(v));
        }
    } else {
        msg(
            ui,
            p,
            "This display does not expose hardware brightness control. External monitors may require DDC/CI to be enabled in their own menu.",
        );
    }
    if ui.button("More display settings").clicked() {
        out.push(Command::Uri(uri::DISPLAY));
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    /// Press and release the primary button at `position`, one frame each.
    fn click(position: Pos2, mut frame: impl FnMut(Vec<Event>)) {
        let button = |pressed| Event::PointerButton {
            pos: position,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(vec![Event::PointerMoved(position), button(true)]);
        frame(vec![button(false)]);
    }

    #[test]
    fn launcher_power_button_is_click_only_in_both_themes() {
        for light in [false, true] {
            let ctx = Context::default();
            let mut commands = Vec::new();
            let screen = Rect::from_min_size(Pos2::ZERO, vec2(418.0, 80.0));
            let frame = |events: Vec<Event>, commands: &mut Vec<Command>| {
                let mut button = Rect::NOTHING;
                let _ = ctx.run(
                    RawInput {
                        screen_rect: Some(screen),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        CentralPanel::default()
                            .frame(Frame::none())
                            .show(ctx, |ui| {
                                button = launcher_footer(ui, Palette::new(light), commands);
                            });
                    },
                );
                button
            };
            let r = frame(vec![], &mut commands);
            assert!(commands.is_empty());
            frame(vec![Event::PointerMoved(r.center())], &mut commands);
            assert!(commands.is_empty());
            click(r.center(), |events| {
                frame(events, &mut commands);
            });
            assert!(matches!(commands.as_slice(), [Command::PowerMenu]));
        }
    }

    fn simulate_quick(ctx: &Context, events: Vec<Event>, commands: &mut Vec<Command>, light: bool) {
        simulate_quick_with_switches(ctx, events, commands, light, Default::default());
    }

    fn simulate_quick_with_switches(
        ctx: &Context,
        events: Vec<Event>,
        commands: &mut Vec<Command>,
        light: bool,
        switches: crate::platform::native_quick::Switches,
    ) {
        let rect = Rect::from_min_size(pos2(10., 10.), vec2(QUICK_WIDTH, QUICK_HEIGHT));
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
                                native_switches: switches,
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
    fn settings_switch_changes_only_on_click_and_respects_disabled() {
        let ctx = Context::default();
        let mut value = false;
        let mut frame = |events: Vec<Event>, enabled: bool| {
            let mut hit = Rect::NOTHING;
            let _ = ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(500., 200.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        ui.add_enabled_ui(enabled, |ui| {
                            hit = settings_switch(ui, Palette::new(false), &mut value, "Test").rect;
                        });
                    });
                },
            );
            hit
        };
        let hit = frame(vec![], true);
        click(hit.center(), |events| {
            frame(events, true);
        });
        click(hit.center(), |events| {
            frame(events, false);
        });
        drop(frame);
        assert!(value);
    }

    #[test]
    fn individual_switch_reset_leaves_other_preferences_unchanged() {
        let ctx = Context::default();
        let mut settings = Settings {
            show_clock: !factory_settings().show_clock,
            opacity: 71,
            ..Settings::default()
        };
        let mut frame = |events: Vec<Event>| {
            let mut hit = Rect::NOTHING;
            let _ = ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(500.0, 200.0))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        hit = resettable_switch(
                            ui,
                            Palette::new(false),
                            &mut settings.show_clock,
                            factory_settings().show_clock,
                            "Show clock",
                        )
                        .rect;
                    });
                },
            );
            hit
        };
        let hit = frame(vec![]);
        // The native Reset button is the next item, outside the switch hit box.
        click(pos2(hit.right() + 23.0, hit.center().y), |events| {
            frame(events);
        });
        drop(frame);
        assert_eq!(settings.show_clock, factory_settings().show_clock);
        assert_eq!(settings.opacity, 71);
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
    fn inline_media_controls_have_distinct_hit_targets_and_respect_capabilities() {
        use crate::platform::media::{Action, NowPlaying};
        let rect = Rect::from_min_size(pos2(10., 10.), vec2(260.0, 48.0));
        let layout = MediaLayout::new(rect).unwrap();
        for r in [
            layout.artwork,
            layout.title,
            layout.artist,
            layout.previous,
            Some(layout.play_pause),
            layout.next,
        ]
        .into_iter()
        .flatten()
        {
            assert!(rect.contains_rect(r));
        }
        assert!(!layout.previous.unwrap().intersects(layout.play_pause));
        assert!(!layout.next.unwrap().intersects(layout.play_pause));
        let ctx = Context::default();
        let mut media = NowPlaying {
            title: "A very long song title ".repeat(20),
            artist: "Artist".into(),
            source_name: "Spotify".into(),
            can_previous: true,
            can_play_pause: true,
            can_next: false,
            ..Default::default()
        };
        let mut actions = Vec::new();
        let draw = |events, media: &NowPlaying, actions: &mut Vec<Action>| {
            let _ = ctx.run(
                RawInput {
                    screen_rect: Some(rect.expand(10.)),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default()
                        .frame(Frame::none())
                        .show(ctx, |ui| {
                            if let Some(action) = media_strip(ui, rect, false, media, None) {
                                actions.push(action);
                            }
                        });
                },
            );
        };
        draw(vec![], &media, &mut actions);
        assert!(actions.is_empty());
        click(layout.previous.unwrap().center(), |events| {
            draw(events, &media, &mut actions)
        });
        click(layout.play_pause.center(), |events| {
            draw(events, &media, &mut actions)
        });
        click(layout.next.unwrap().center(), |events| {
            draw(events, &media, &mut actions)
        });
        assert_eq!(actions, [Action::Previous, Action::Play]);
        media.playing = true;
        media.can_next = true;
        actions.clear();
        draw(vec![], &media, &mut actions);
        assert!(actions.is_empty());
        click(layout.play_pause.center(), |events| {
            draw(events, &media, &mut actions)
        });
        click(layout.next.unwrap().center(), |events| {
            draw(events, &media, &mut actions)
        });
        assert_eq!(actions, [Action::Pause, Action::Next]);
    }

    #[test]
    fn media_strip_compacts_without_overlap() {
        for height in [28.0, 48.0, 86.0] {
            for room in [52.0, 144.0, 268.0] {
                let reserved = media_slot_width(room);
                let rect = Rect::from_min_size(Pos2::ZERO, vec2(reserved - 8.0, height));
                let layout = MediaLayout::new(rect).unwrap();
                let parts: Vec<Rect> = [
                    layout.artwork,
                    layout.title,
                    layout.artist,
                    layout.previous,
                    Some(layout.play_pause),
                    layout.next,
                ]
                .into_iter()
                .flatten()
                .collect();
                for (i, r) in parts.iter().enumerate() {
                    assert!(r.is_positive() && rect.contains_rect(*r));
                    for other in &parts[i + 1..] {
                        assert!(!r.intersects(*other));
                    }
                }
            }
        }
        assert_eq!(media_slot_width(51.0), 0.0);
        assert_eq!(media_slot_width(143.0), 52.0);
    }

    #[test]
    fn buttons_emit_real_action_commands() {
        let ctx = Context::default();
        let mut commands = vec![];
        simulate_quick(&ctx, vec![], &mut commands, false);
        let lay = QuickLayout::new(Rect::from_min_size(
            pos2(10., 10.),
            vec2(QUICK_WIDTH, QUICK_HEIGHT),
        ));
        click(
            lay.tile_rect(0, 0).left_center() + vec2(40.0, 0.0),
            |events| simulate_quick(&ctx, events, &mut commands, false),
        );
        assert!(matches!(commands.as_slice(), [Command::Wifi(false)]));
    }

    #[test]
    fn airplane_and_night_light_use_supported_actions_only() {
        use crate::platform::native_quick::{Switch, Switches};
        let rect = Rect::from_min_size(pos2(10., 10.), vec2(QUICK_WIDTH, QUICK_HEIGHT));
        let lay = QuickLayout::new(rect);
        for (col, which) in [(0, Switch::Airplane), (1, Switch::NightLight)] {
            let ctx = Context::default();
            let mut commands = vec![];
            simulate_quick(&ctx, vec![], &mut commands, false);
            click(lay.tile_rect(col, 1).center(), |events| {
                simulate_quick(&ctx, events, &mut commands, false)
            });
            assert!(matches!(commands.as_slice(),[Command::ToggleNative(found)] if *found==which));

            commands.clear();
            let ctx = Context::default();
            let switches = Switches {
                airplane: Some(false),
                night_light: Some(true),
                pending: None,
            };
            simulate_quick_with_switches(&ctx, vec![], &mut commands, false, switches);
            click(lay.tile_rect(col, 1).center(), |events| {
                simulate_quick_with_switches(&ctx, events, &mut commands, false, switches)
            });
            assert!(matches!(commands.as_slice(),[Command::ToggleNative(found)] if *found==which));
        }
    }

    #[test]
    fn compact_control_center_layout_has_no_overlapping_modules_or_hit_targets() {
        for width in [200., 260., 329., 330., QUICK_WIDTH, 418.] {
            let base_height = QuickLayout::height_for_width(width);
            let panel = Rect::from_min_size(
                pos2(10., 10.),
                vec2(width, base_height + QUICK_MEDIA_HEIGHT),
            );
            let l = QuickLayout::new(panel);
            let modules = [
                l.tile_rect(0, 0).union(l.tile_rect(1, 0)),
                l.tile_rect(0, 1),
                l.tile_rect(1, 1),
                l.slider_card(0),
                l.slider_card(1),
                l.media_rect(panel),
            ];
            for (i, r) in modules.iter().enumerate() {
                assert!(r.is_positive() && panel.contains_rect(*r), "{width}: {r:?}");
                for other in &modules[i + 1..] {
                    assert!(
                        !r.intersect(*other).is_positive(),
                        "{width}: {r:?} & {other:?}"
                    );
                }
            }
            for row in [0, 1] {
                let card = l.slider_card(row);
                let controls = [
                    l.leading_button(row),
                    l.slider_rect(row),
                    l.trailing_button(row),
                ];
                for (i, r) in controls.iter().enumerate() {
                    assert!(card.contains_rect(*r));
                    for other in &controls[i + 1..] {
                        assert!(!r.intersect(*other).is_positive());
                    }
                }
            }
        }
    }

    #[test]
    fn control_center_settings_and_sliders_emit_commands_only_on_click() {
        let ctx = Context::default();
        let mut commands = Vec::new();
        let l = QuickLayout::new(Rect::from_min_size(
            pos2(10., 10.),
            vec2(QUICK_WIDTH, QUICK_HEIGHT),
        ));
        simulate_quick(&ctx, vec![], &mut commands, true);
        let header = l.header();
        click(pos2(header.right() - 12., header.center().y), |events| {
            simulate_quick(&ctx, events, &mut commands, true)
        });
        assert!(matches!(commands.as_slice(), [Command::Settings]));
        commands.clear();
        for (row, expected) in [(0, 20u8), (1, 80u8)] {
            let slider = l.slider_rect(row);
            let x = slider.left() + 10. + (slider.width() - 20.) * expected as f32 / 100.;
            let at = pos2(x, slider.center().y);
            let ctx = Context::default();
            simulate_quick(&ctx, vec![], &mut commands, true);
            simulate_quick(&ctx, vec![Event::PointerMoved(at)], &mut commands, true);
            assert!(commands.is_empty());
            click(at, |events| {
                simulate_quick(&ctx, events, &mut commands, true)
            });
            assert!(!commands.is_empty());
            assert!(
                commands.iter().all(|cmd| match (row, cmd) {
                    (0, Command::Brightness(n)) => n.abs_diff(expected) <= 1,
                    (1, Command::Volume(n)) => ((n * 100.) - expected as f32).abs() <= 1.,
                    _ => false,
                }),
                "{commands:?}"
            );
            commands.clear();
        }
    }

    #[test]
    fn quick_panel_paint_remains_clipped_in_both_themes() {
        for light in [false, true] {
            for size in [
                vec2(QUICK_WIDTH, QUICK_HEIGHT + QUICK_MEDIA_HEIGHT),
                vec2(250., 220.),
            ] {
                let ctx = Context::default();
                let rect = Rect::from_min_size(pos2(10., 10.), size);
                let audio = AudioState::default();
                let net = NetState::default();
                let radios = RadioSnapshot::default();
                let power = PowerState::default();
                let mut commands = Vec::new();
                let output = ctx.run(
                    RawInput {
                        screen_rect: Some(rect.expand(10.)),
                        ..Default::default()
                    },
                    |ctx| {
                        CentralPanel::default()
                            .frame(Frame::none())
                            .show(ctx, |ui| {
                                let _ = quick_with_media(
                                    ui,
                                    rect,
                                    State {
                                        power: &power,
                                        audio: &audio,
                                        net: &net,
                                        radios: &radios,
                                        native_switches: Default::default(),
                                        brightness: None,
                                        health: None,
                                        notice: None,
                                        light,
                                    },
                                    false,
                                    true,
                                    None,
                                    None,
                                    &mut commands,
                                );
                            });
                    },
                );
                super::panel_regressions::check_paint_bounds(&ctx, output, rect);
                assert!(commands.is_empty());
            }
        }
    }

    #[test]
    fn details_arrows_open_custom_pages() {
        let ctx = Context::default();
        let mut commands = vec![];
        simulate_quick(&ctx, vec![], &mut commands, false);
        let lay = QuickLayout::new(Rect::from_min_size(
            pos2(10., 10.),
            vec2(QUICK_WIDTH, QUICK_HEIGHT),
        ));
        for (position, page) in [
            (
                lay.tile_rect(0, 0).right_center() - vec2(TILE_DETAIL_W / 2.0, 0.0),
                Page::Wifi,
            ),
            (
                lay.tile_rect(1, 0).right_center() - vec2(TILE_DETAIL_W / 2.0, 0.0),
                Page::Bluetooth,
            ),
        ] {
            commands.clear();
            click(position, |events| {
                simulate_quick(&ctx, events, &mut commands, false)
            });
            assert!(
                commands
                    .iter()
                    .any(|c| matches!(c, Command::View(found) if *found == page)),
                "{commands:?}"
            );
            assert!(!commands.iter().any(|c| matches!(c, Command::Uri(_))));
        }
    }

    #[test]
    fn short_quick_panel_scrolls_without_emitting_commands() {
        let ctx = Context::default();
        let rect = Rect::from_min_size(pos2(10., 10.), vec2(WIDTH, 250.));
        let power = PowerState::default();
        let audio = AudioState::default();
        let net = NetState::default();
        let radios = RadioSnapshot::default();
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
                        quick(
                            ui,
                            rect,
                            State {
                                power: &power,
                                audio: &audio,
                                net: &net,
                                radios: &radios,
                                native_switches: Default::default(),
                                brightness: None,
                                health: Some(91),
                                notice: Some("Brightness is not available on this display"),
                                light: false,
                            },
                            &mut commands,
                        );
                    });
            },
        );
        assert!(commands.is_empty(), "{commands:?}");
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
    fn settings_navigation_order_and_descriptions() {
        assert_eq!(
            SettingsTab::ALL.map(|tab| (tab.label(), tab.description())),
            [
                ("General", "Broad system-wide preferences"),
                ("Desktop & Dock", "Core interface/layout settings"),
                ("Software Updates", "App updates"),
                ("About", "Information about CleanDock & more."),
            ]
        );
    }

    #[test]
    fn every_settings_tab_renders_without_saving() {
        for tab in SettingsTab::ALL {
            let ctx = Context::default();
            ctx.data_mut(|d| d.insert_temp(Id::new("cleandock_settings_tab"), tab));
            let rect = Rect::from_min_size(pos2(10., 10.), vec2(WIDTH, SETTINGS_HEIGHT));
            let mut commands = vec![];
            for _ in 0..2 {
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
                                    true,
                                    3,
                                    true,
                                    Some("Saved"),
                                    &UpdateStatus::Current,
                                    &mut commands,
                                )
                            });
                    },
                );
            }
            assert!(commands.is_empty(), "{tab:?}: {commands:?}");
        }
    }

    #[test]
    fn native_settings_renders_every_tab_in_both_themes_without_commands() {
        for light in [false, true] {
            for size in [vec2(480.0, 370.0), vec2(600.0, 400.0), vec2(920.0, 650.0)] {
                for mut tab in SettingsTab::ALL {
                    let ctx = Context::default();
                    let mut commands = Vec::new();
                    let settings = Settings::default();
                    for _ in 0..2 {
                        let _ = ctx.run(
                            RawInput {
                                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                                ..Default::default()
                            },
                            |ctx| {
                                settings_window(
                                    ctx,
                                    &settings,
                                    light,
                                    2,
                                    false,
                                    None,
                                    &UpdateStatus::Current,
                                    &mut tab,
                                    &mut commands,
                                );
                            },
                        );
                    }
                    assert!(commands.is_empty(), "{tab:?} {light}: {commands:?}");
                }
            }
        }
    }

    #[test]
    fn reset_general_preserves_mode_pins_and_channel() {
        let mut settings = Settings {
            mode: Mode::Replacement,
            beta_updates: true,
            show_welcome: false,
            intelligent_hide: false,
            ..Settings::default()
        };
        let pins = settings.pinned.clone();
        reset_general(&mut settings);
        assert!(settings.show_welcome && settings.intelligent_hide && settings.beta_updates);
        assert_eq!(settings.mode, Mode::Replacement);
        assert_eq!(settings.pinned, pins);
    }

    #[test]
    fn reset_appearance_only_touches_appearance() {
        let mut s = Settings {
            theme: Theme::Dark,
            icon_size: 70.0,
            dock_roundness: 100,
            icon_shape: IconShape::Circle,
            show_media: false,
            show_clock: false,
            monitor: 2,
            dock_x: 0.1,
            ..Settings::default()
        };
        reset_appearance(&mut s);
        let d = Settings::default();
        assert_eq!(s.theme, d.theme);
        assert_eq!(s.icon_size, d.icon_size);
        assert_eq!(s.dock_roundness, d.dock_roundness);
        assert_eq!(s.icon_shape, d.icon_shape);
        assert_eq!(s.show_media, d.show_media);
        assert_eq!(s.show_clock, d.show_clock);
        assert_eq!(
            (s.monitor, s.dock_x),
            (2, 0.1),
            "layout fields must survive"
        );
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
            notes: "Example release notes".into(),
        };
        let status = UpdateStatus::Available(release.clone());
        let mut commands = Vec::new();
        let mut settings = Settings::default();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(450., 510.));
        let draw = |ctx: &Context, commands: &mut Vec<Command>, _settings: &mut Settings| {
            CentralPanel::default()
                .frame(Frame::none())
                .show(ctx, |ui| {
                    update_status_ui(ui, Palette::new(false), &status, commands);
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
        // Find the rendered label rather than assuming font-dependent coordinates.
        let mut target = None;
        for shape in result.shapes {
            if let Shape::Text(t) = shape.shape {
                if t.galley.text() == "Update Now…" {
                    target = Some(t.pos + t.galley.size() / 2.);
                }
            }
        }
        let pos = target.expect("visible update button");
        click(pos, |events| {
            let _ = ctx.run(
                RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ctx| draw(ctx, &mut commands, &mut settings),
            );
        });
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
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(400., 80.));
        let mut frame = |events: Vec<Event>| {
            let _ = ctx.run(
                RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default()
                        .frame(Frame::none())
                        .show(ctx, |ui| {
                            built_in_settings_row(
                                ui,
                                Palette::new(false),
                                false,
                                IconShape::Native,
                                &mut commands,
                            );
                        });
                },
            );
        };
        frame(vec![]);
        click(pos2(80., 21.), &mut frame);
        assert_eq!(commands.len(), 1, "{commands:?}");
        assert!(matches!(commands[0], Command::Settings));
    }

    #[test]
    fn launcher_pin_and_unpin_buttons_do_not_open_the_app() {
        let target = Path::new("calculator.exe");
        for pinned in [false, true] {
            let ctx = Context::default();
            let mut commands = vec![];
            let screen = Rect::from_min_size(Pos2::ZERO, vec2(400., 80.));
            let icons = HashMap::new();
            let mut frame = |events: Vec<Event>| {
                let _ = ctx.run(
                    RawInput {
                        screen_rect: Some(screen),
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
                                    &Entry {
                                        name: "Calculator",
                                        detail: "Application",
                                        target,
                                        args: "--test",
                                        kind: EntryKind::App { pinned },
                                    },
                                    &icons,
                                    IconShape::Native,
                                    &mut commands,
                                );
                            });
                    },
                );
            };
            frame(vec![]);
            click(pos2(359., 21.), &mut frame);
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

    #[test]
    fn battery_time_remaining_formats_hours_and_minutes() {
        let on_battery = PowerState {
            percent: Some(40),
            secs_remaining: Some(2 * 3600 + 5 * 60),
            ..Default::default()
        };
        assert_eq!(battery_label(&on_battery).1, "2h 05m remaining");
    }

    #[test]
    fn truncate_counts_characters_not_bytes() {
        assert_eq!(truncate("abc", 5), "abc");
        assert_eq!(truncate("abcdef", 3), "abc…");
        assert_eq!(truncate("héllo wörld", 5), "héllo…");
        assert_eq!(truncate("", 3), "");
    }

    #[test]
    fn fitted_text_never_exceeds_its_rect() {
        let ctx = Context::default();
        let rect = Rect::from_min_size(pos2(10., 10.), vec2(90., 20.));
        let output = ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(200., 100.))),
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default()
                    .frame(Frame::none())
                    .show(ctx, |ui| {
                        fitted(ui.painter(), rect, &"W".repeat(300), 14., Color32::WHITE);
                    });
            },
        );
        let mut seen = false;
        for shape in output.shapes {
            if let Shape::Text(t) = shape.shape {
                seen = true;
                assert!(
                    t.galley.size().x <= rect.width() + 0.5,
                    "{:?}",
                    t.galley.size()
                );
                assert!(t.galley.text().ends_with('…'));
            }
        }
        assert!(seen, "no text painted");
    }

    #[test]
    fn rank_apps_orders_prefix_before_substring_and_filters() {
        let entry = |n: &str| LauncherEntry {
            name: n.into(),
            target: PathBuf::from(format!("{n}.exe")),
            args: String::new(),
        };
        let apps = vec![entry("Super Calc"), entry("Calculator"), entry("Notepad")];
        let names: Vec<_> = rank_apps(&apps, "calc")
            .iter()
            .map(|e| e.name.clone())
            .collect();
        assert_eq!(names, ["Calculator", "Super Calc"]);
    }

    fn enter_fixture() -> (LauncherEntry, FileSearchResult) {
        (
            LauncherEntry {
                name: "Calculator".into(),
                target: PathBuf::from("calc.exe"),
                args: "--x".into(),
            },
            FileSearchResult {
                query: "calc".into(),
                files: vec![FileEntry {
                    name: "calc.txt".into(),
                    path: PathBuf::from("C:/calc.txt"),
                    folder: false,
                }],
                ..Default::default()
            },
        )
    }

    #[test]
    fn enter_prefers_apps_then_files_and_never_launches_stale_results() {
        let (app, files) = enter_fixture();
        let launch_target = |c: Option<Command>| match c {
            Some(Command::Launch { target, .. }) => Some(target),
            _ => None,
        };
        // Apps first.
        let c = enter_command(true, true, "calc", false, &[&app], &files, true);
        assert_eq!(launch_target(c), Some(PathBuf::from("calc.exe")));
        // No app match -> first file.
        let c = enter_command(true, true, "calc", false, &[], &files, true);
        assert_eq!(launch_target(c), Some(PathBuf::from("C:/calc.txt")));
        // Files-only tab ignores apps.
        let c = enter_command(false, true, "calc", false, &[&app], &files, true);
        assert_eq!(launch_target(c), Some(PathBuf::from("C:/calc.txt")));
        // Results for an older query must not be launched.
        assert!(enter_command(false, true, "calc", false, &[], &files, false).is_none());
        // ...nor while a search is still running.
        let busy = FileSearchResult {
            busy: true,
            ..files.clone()
        };
        assert!(enter_command(false, true, "calc", false, &[], &busy, true).is_none());
    }

    #[test]
    fn enter_opens_builtin_settings_when_asked_for_by_name() {
        let (app, files) = enter_fixture();
        let c = enter_command(true, true, "Settings", true, &[&app], &files, true);
        assert!(matches!(c, Some(Command::Settings)));
        let c = enter_command(true, true, "cleandock settings", true, &[], &files, true);
        assert!(matches!(c, Some(Command::Settings)));
        // A partial settings match must not hijack a real app match.
        let c = enter_command(true, true, "set", true, &[&app], &files, true);
        assert!(matches!(c, Some(Command::Launch { .. })));
    }

    /// Regression: egui's single-line TextEdit drops focus on Enter, so the
    /// launcher must also look at `lost_focus()`.
    #[test]
    fn pressing_enter_in_the_search_box_launches_the_top_match() {
        let ctx = Context::default();
        let mut input = PanelInput {
            search: "calc".into(),
            autofocus: true,
            ..Default::default()
        };
        let (app, files) = enter_fixture();
        let apps = vec![app];
        let rect = Rect::from_min_size(pos2(10., 10.), vec2(LAUNCHER_WIDTH, LAUNCHER_HEIGHT));
        let mut commands = vec![];
        for frame in 0..4 {
            let events = if frame == 3 {
                vec![Event::Key {
                    key: Key::Enter,
                    physical_key: Some(Key::Enter),
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }]
            } else {
                vec![]
            };
            commands.clear();
            let _ = ctx.run(
                RawInput {
                    screen_rect: Some(rect.expand(10.)),
                    events,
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
                                &apps,
                                &files,
                                &[],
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
        }
        assert!(
            commands.iter().any(
                |c| matches!(c, Command::Launch { target, .. } if target == Path::new("calc.exe"))
            ),
            "{commands:?}"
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

    /// Every painted triangle, after clipping, must stay inside `panel`.
    pub(super) fn check_paint_bounds(ctx: &Context, output: FullOutput, panel: Rect) {
        for primitive in ctx.tessellate(output.shapes, output.pixels_per_point) {
            if let epaint::Primitive::Mesh(mesh) = primitive.primitive {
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
                    let button = |pressed| Event::PointerButton {
                        pos: outside,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    };
                    for events in [
                        vec![],
                        vec![Event::PointerMoved(outside), button(true)],
                        vec![button(false)],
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
        let mut input = PanelInput {
            search: "test".into(),
            search_kind: SearchKind::Files,
            ..Default::default()
        };
        let rect = Rect::from_min_size(pos2(10., 10.), vec2(310., 280.));
        let files = FileSearchResult {
            request: 1,
            query: "test".into(),
            files: (0..100)
                .map(|i| FileEntry {
                    name: format!("Test {i} {}", "W".repeat(60)),
                    path: PathBuf::from(format!("C:/Documents/Test {i}.txt")),
                    folder: i % 7 == 0,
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
                            &[],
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

    #[test]
    fn detail_pages_render_without_side_effects() {
        let power = PowerState::default();
        let audio = AudioState {
            level: 0.4,
            muted: true,
            device: "Speakers".into(),
            available: true,
        };
        let net = NetState::default();
        let radios = RadioSnapshot {
            wifi: Some(true),
            bluetooth: None,
            connected: vec![],
        };
        let outputs = vec![
            AudioOutput {
                name: "Speakers".into(),
                current: true,
            },
            AudioOutput {
                name: "Headphones".into(),
                current: false,
            },
        ];
        for page in [Page::Sound, Page::Accessibility, Page::Display] {
            let ctx = Context::default();
            let rect = Rect::from_min_size(pos2(10., 10.), vec2(WIDTH, DETAIL_HEIGHT));
            let mut commands = vec![];
            let output = ctx.run(
                RawInput {
                    screen_rect: Some(rect.expand(10.)),
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default()
                        .frame(Frame::none())
                        .show(ctx, |ui| {
                            extra_panel(
                                ui,
                                rect,
                                false,
                                page,
                                State {
                                    power: &power,
                                    audio: &audio,
                                    net: &net,
                                    radios: &radios,
                                    native_switches: Default::default(),
                                    brightness: None,
                                    health: None,
                                    notice: None,
                                    light: false,
                                },
                                &outputs,
                                &mut commands,
                            );
                        });
                },
            );
            check_paint_bounds(&ctx, output, rect);
            assert!(commands.is_empty(), "{page:?}: {commands:?}");
        }
    }
}

pub fn folder_stack(
    ui: &mut Ui,
    rect: Rect,
    light: bool,
    path: Option<&Path>,
    entries: &[crate::platform::dock_extras::Entry],
    error: Option<&str>,
    list: bool,
    progress: f32,
    out: &mut Vec<Command>,
) {
    let (mut ui, p) = panel(ui, rect, light);
    let title = path
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Folder".into());
    header(&mut ui, p, &title, out);
    ui.horizontal_wrapped(|ui| {
        if let Some(path) = path {
            if let Some(parent) = path.parent() {
                if ui.button("Up").clicked() {
                    out.push(Command::OpenStack(parent.to_owned()));
                }
            }
            if ui.button("Open in Explorer").clicked() {
                out.push(Command::Launch {
                    target: path.to_owned(),
                    args: String::new(),
                });
            }
            if ui.button("Refresh").clicked() {
                out.push(Command::OpenStack(path.to_owned()));
            }
        }
    });
    let _ = scroll_body(&mut ui, rect.shrink(PANEL_PAD), 0., "stack-grid", |ui| {
        if let Some(error) = error {
            msg(ui, p, error);
        } else if entries.is_empty() {
            msg(
                ui,
                p,
                "No entries yet. This folder may be empty or loading.",
            );
        }
        if progress < 1.0 {
            ui.ctx().request_repaint();
        }
        let draw_entries = |ui: &mut Ui| {
            for (index, entry) in entries.iter().enumerate() {
                let reveal = (progress * 1.35 - (index.min(12) as f32 * 0.025)).clamp(0.0, 1.0);
                ui.set_opacity(0.15 + 0.85 * reveal);
                let prefix = if entry.folder { "Folder" } else { "File" };
                let name: String = entry.name.chars().take(26).collect();
                let button_size = if list {
                    [ui.available_width(), 32.]
                } else {
                    [112., 54.]
                };
                let label = if list {
                    format!("{prefix}  {name}")
                } else {
                    format!("{prefix}\n{name}")
                };
                if ui
                    .add_sized(button_size, Button::new(label))
                    .on_hover_text(&entry.name)
                    .clicked()
                {
                    if entry.folder {
                        out.push(Command::OpenStack(entry.path.clone()));
                    } else {
                        out.push(Command::Launch {
                            target: entry.path.clone(),
                            args: String::new(),
                        });
                    }
                }
                ui.set_opacity(1.0);
            }
        };
        if list {
            ui.vertical(draw_entries);
        } else {
            ui.horizontal_wrapped(draw_entries);
        }
    });
}
// A compact empty panel and larger scroll viewport only when there is activity.
pub(crate) fn notification_height(
    rows: usize,
    history: usize,
    update: bool,
    warning: bool,
    quiet: bool,
) -> f32 {
    let content = if rows == 0 && history == 0 && !update && !warning {
        152.0
    } else {
        rows.min(5) as f32 * 82.0
            + history.min(5) as f32 * 40.0
            + if update { 155.0 } else { 0.0 }
            + if warning { 145.0 } else { 0.0 }
            + if history > 0 { 28.0 } else { 0.0 }
    };
    (content + 118.0 + if quiet { 28.0 } else { 0.0 }).clamp(270.0, DETAIL_HEIGHT)
}

fn notification_bell(painter: &Painter, center: Pos2, color: Color32, scale: f32) {
    let point = |x: f32, y: f32| center + vec2(x, y) * scale;
    let stroke = Stroke::new(1.7 * scale, color);
    painter.add(Shape::line(
        vec![
            point(-9.0, 5.0),
            point(-7.0, 2.0),
            point(-7.0, -3.0),
            point(-6.0, -7.0),
            point(-3.0, -10.0),
            point(3.0, -10.0),
            point(6.0, -7.0),
            point(7.0, -3.0),
            point(7.0, 2.0),
            point(9.0, 5.0),
            point(-9.0, 5.0),
        ],
        stroke,
    ));
    painter.circle_filled(point(0.0, 9.0), 1.7 * scale, color);
}

fn notification_age(at: std::time::Instant) -> String {
    let seconds = at.elapsed().as_secs();
    match seconds {
        0..=59 => "Just now".into(),
        60..=3599 => format!("{}m ago", seconds / 60),
        3600..=86399 => format!("{}h ago", seconds / 3600),
        _ => format!("{}d ago", seconds / 86400),
    }
}

fn notification_card(ui: &mut Ui, p: Palette, highlighted: bool, body: impl FnOnce(&mut Ui)) {
    Frame::none()
        .fill(p.tile)
        .stroke(Stroke::new(
            1.0_f32,
            if highlighted {
                p.accent.gamma_multiply(0.65)
            } else {
                p.border
            },
        ))
        .rounding(13.0)
        .inner_margin(12.0)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            body(ui);
        });
}

pub(crate) fn update_notification_visible(update: Option<&UpdateStatus>) -> bool {
    matches!(
        update,
        Some(
            UpdateStatus::Available(_)
                | UpdateStatus::Downloading { .. }
                | UpdateStatus::Cancelling
                | UpdateStatus::InstallerOpen
                | UpdateStatus::Failed(_)
        )
    )
}

// Group by stable dock application identity, not the display name (two
// different programs can have the same name). The bounded history remains local.
pub(crate) type NotificationActivity = (String, String, String, std::time::Instant);

fn notification_groups(
    history: &[NotificationActivity],
) -> Vec<(&str, &str, Vec<(&str, std::time::Instant)>)> {
    let mut groups: Vec<(&str, &str, Vec<(&str, std::time::Instant)>)> = Vec::new();
    for (key, name, detail, at) in history {
        if let Some(index) = groups.iter().position(|group| group.0 == key.as_str()) {
            groups[index].2.push((detail.as_str(), *at));
        } else {
            groups.push((key.as_str(), name.as_str(), vec![(detail.as_str(), *at)]));
        }
    }
    groups
}

pub(crate) fn notification_group_count(history: &[NotificationActivity]) -> usize {
    history
        .iter()
        .map(|event| event.0.as_str())
        .collect::<std::collections::HashSet<_>>()
        .len()
}

fn grouped_activity(ui: &mut Ui, p: Palette, events: &[(&str, std::time::Instant)]) {
    if events.is_empty() {
        return;
    }
    CollapsingHeader::new(format!(
        "{} recent event{}",
        events.len(),
        if events.len() == 1 { "" } else { "s" }
    ))
    .id_salt("group-activity")
    .show(ui, |ui| {
        for (detail, at) in events {
            msg(ui, p, &format!("{detail} · {}", notification_age(*at)));
        }
    });
}

pub fn notification_panel(
    ui: &mut Ui,
    rect: Rect,
    light: bool,
    rows: &[(String, String, crate::platform::notifications::Badge)],
    icons: &HashMap<String, TextureHandle>,
    history: &[NotificationActivity],
    quiet: bool,
    native_glass: bool,
    animate: bool,
    update: Option<&UpdateStatus>,
    out: &mut Vec<Command>,
) {
    let (mut ui, p) = panel_with_glass(ui, rect, light, native_glass);
    ui.spacing_mut().item_spacing = vec2(8.0, 9.0);
    ui.horizontal(|ui| {
        let (icon, _) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::hover());
        ui.painter()
            .rect_filled(icon, 10.0, p.accent.gamma_multiply(0.15));
        notification_bell(ui.painter(), icon.center(), p.accent, 0.9);
        ui.vertical(|ui| {
            ui.label(
                RichText::new("Notifications")
                    .size(20.0)
                    .strong()
                    .color(p.text),
            );
            if !rows.is_empty() {
                ui.label(
                    RichText::new(format!(
                        "{} app{}",
                        rows.len(),
                        if rows.len() == 1 { "" } else { "s" }
                    ))
                    .size(11.0)
                    .color(p.muted),
                );
            }
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .add_sized([28.0, 28.0], Button::new("×"))
                .on_hover_text("Close notifications")
                .clicked()
            {
                out.push(Command::DismissPanel);
            }
            if ui
                .add_sized([28.0, 28.0], Button::new("‹"))
                .on_hover_text("Back to Control Center")
                .clicked()
            {
                out.push(Command::Quick);
            }
        });
    });
    if quiet {
        ui.label(
            RichText::new("Quiet mode · dock alerts paused")
                .size(12.0)
                .color(p.muted),
        );
    }
    ui.add_space(4.0);
    let warning = conflict_warning();
    let has_update = update_notification_visible(update);
    let now = ui.ctx().input(|i| i.time);
    let arrivals = ui.ctx().data_mut(|d| {
        let id = Id::new("notification-card-arrivals");
        let mut seen = d.get_temp::<HashMap<String, f64>>(id).unwrap_or_default();
        seen.retain(|key, _| rows.iter().any(|row| &row.0 == key));
        for (key, _, _) in rows {
            seen.entry(key.clone()).or_insert(now);
        }
        d.insert_temp(id, seen.clone());
        seen
    });
    let groups = notification_groups(history);
    let mut footer = scroll_body(
        &mut ui,
        rect.shrink(PANEL_PAD),
        43.0,
        "notification-list",
        |ui| {
            if has_update {
                notification_card(ui, p, true, |ui| {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
                        ui.painter()
                            .rect_filled(r, 9.0, p.accent.gamma_multiply(0.16));
                        if !paint_themed_settings_icon(ui.painter(), r.shrink(4.0), p, false) {
                            glyph(ui.painter(), r.center(), Icon::Refresh, p.accent);
                        }
                        ui.label(RichText::new("CleanDock").strong().color(p.text));
                    });
                    match update {
                        Some(UpdateStatus::Available(release)) => {
                            ui.label(
                                RichText::new("Software update available")
                                    .size(16.0)
                                    .strong(),
                            );
                            msg(
                                ui,
                                p,
                                &format!("Version {} is ready to install.", release.version),
                            );
                            if ui
                                .add_sized(
                                    [ui.available_width(), 32.0],
                                    Button::new(
                                        RichText::new("Update now").strong().color(p.on_accent),
                                    )
                                    .fill(p.accent),
                                )
                                .clicked()
                            {
                                out.push(Command::InstallUpdate);
                            }
                        }
                        Some(UpdateStatus::Downloading {
                            received, total, ..
                        }) => {
                            ui.label(RichText::new("Downloading update").strong());
                            ui.add(
                                ProgressBar::new(
                                    (*received as f64 / (*total).max(1) as f64).clamp(0.0, 1.0)
                                        as f32,
                                )
                                .show_percentage(),
                            );
                            if ui.button("Cancel download").clicked() {
                                out.push(Command::CancelUpdate);
                            }
                        }
                        Some(UpdateStatus::Cancelling) => msg(ui, p, "Cancelling download…"),
                        Some(UpdateStatus::InstallerOpen) => {
                            msg(ui, p, "Installer open. Follow the setup instructions.")
                        }
                        Some(UpdateStatus::Failed(message)) => {
                            ui.label(RichText::new("Update failed").strong().color(p.danger));
                            msg(ui, p, message);
                            show_error_suggestion(ui, p, message);
                            if ui.button("Check again").clicked() {
                                out.push(Command::CheckUpdates);
                            }
                        }
                        _ => {}
                    }
                });
            }
            if let Some(warning) = &warning {
                notification_card(ui, p, false, |ui| {
                    ui.label(
                        RichText::new("Taskbar compatibility")
                            .strong()
                            .color(p.danger),
                    );
                    msg(ui, p, warning);
                    if ui.button("Open Settings").clicked() {
                        out.push(Command::Settings);
                    }
                });
            }
            if rows.is_empty() && history.is_empty() && !has_update && warning.is_none() {
                ui.vertical_centered(|ui| {
                    ui.add_space(18.0);
                    let (r, _) = ui.allocate_exact_size(vec2(56.0, 56.0), Sense::hover());
                    ui.painter()
                        .circle_filled(r.center(), 28.0, p.accent.gamma_multiply(0.13));
                    notification_bell(ui.painter(), r.center(), p.accent, 1.5);
                    ui.add_space(5.0);
                    ui.label(
                        RichText::new(if quiet {
                            "Alerts are paused"
                        } else {
                            "You're all caught up"
                        })
                        .size(17.0)
                        .strong()
                        .color(p.text),
                    );
                    msg(ui, p, "No new dock notifications.");
                });
            }
            if !rows.is_empty() {
                section(ui, p, "App activity");
            }
            for (key, name, badge) in rows {
                ui.push_id(key, |ui| {
                    if animate {
                        let elapsed = (now - arrivals.get(key).copied().unwrap_or(now)) / 0.15;
                        let progress = elapsed.clamp(0.0, 1.0) as f32;
                        ui.set_opacity(0.45 + 0.55 * progress);
                        if progress < 1.0 {
                            ui.ctx().request_repaint();
                        }
                    }
                    notification_card(ui, p, false, |ui| {
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
                            if let Some(texture) = icons.get(key) {
                                ui.painter().image(
                                    texture.id(),
                                    r.shrink(2.0),
                                    Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
                                    Color32::WHITE,
                                );
                            } else {
                                ui.painter()
                                    .rect_filled(r, 10.0, p.accent.gamma_multiply(0.14));
                                notification_bell(ui.painter(), r.center(), p.accent, 0.9);
                            }
                            let label_width = (ui.available_width() - 36.0).max(24.0);
                            ui.allocate_ui_with_layout(
                                vec2(label_width, 0.0),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    let (label_rect, _) = ui.allocate_exact_size(
                                        vec2(label_width, 18.0),
                                        Sense::hover(),
                                    );
                                    fitted(ui.painter(), label_rect, name, 14.0, p.text);
                                    let detail = if badge.count > 0 {
                                        format!(
                                            "{} notification{}",
                                            badge.count,
                                            if badge.count == 1 { "" } else { "s" }
                                        )
                                    } else {
                                        "Requests attention".into()
                                    };
                                    msg(ui, p, &detail);
                                    if let Some(at) = badge.pulse {
                                        msg(ui, p, &notification_age(at));
                                    }
                                },
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .add_sized([26.0, 27.0], Button::new("×"))
                                    .on_hover_text("Dismiss dock badge")
                                    .clicked()
                                {
                                    out.push(Command::ClearBadge(key.clone()));
                                }
                            });
                        });
                        if ui.button("Open app").clicked() {
                            out.push(Command::ActivateBadge(key.clone()));
                        }
                        if let Some((_, _, events)) =
                            groups.iter().find(|group| group.0 == key.as_str())
                        {
                            grouped_activity(ui, p, events);
                        }
                    });
                });
            }
            let archived: Vec<_> = groups
                .iter()
                .filter(|group| !rows.iter().any(|row| row.0.as_str() == group.0))
                .collect();
            if !archived.is_empty() {
                section(ui, p, "Recent activity");
                for (key, name, events) in archived {
                    ui.push_id(key, |ui| {
                        notification_card(ui, p, false, |ui| {
                            ui.label(RichText::new(*name).strong().color(p.text));
                            if let Some((detail, at)) = events.first() {
                                msg(ui, p, &format!("{detail} · {}", notification_age(*at)));
                            }
                            grouped_activity(ui, p, events);
                        });
                    });
                }
            }
        },
    );
    footer.add_space(5.0);
    footer.horizontal(|ui| {
        if ui.button("Clear all").on_hover_text("Clear local app badges and activity. This does not dismiss Windows notifications or software updates.").clicked() {
            out.push(Command::ClearAllBadges);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.button("Windows notifications").on_hover_text("Open the Windows notification center").clicked() {
                out.push(Command::Shortcut(&[0x5b, 0x4e]));
            }
        });
    });
}

#[cfg(test)]
#[test]
fn notification_height_is_compact_and_bounded() {
    assert_eq!(notification_height(0, 0, false, false, false), 270.0);
    assert!(notification_height(1, 0, true, false, false) > 270.0);
    assert_eq!(
        notification_height(100, 100, true, true, true),
        DETAIL_HEIGHT
    );
}

#[cfg(test)]
#[test]
fn settings_search_finds_subpages() {
    assert!(settings_search_route(SettingsTab::System, "notifications"));
    assert!(settings_search_route(
        SettingsTab::Appearance,
        "low-resource"
    ));
    assert!(settings_search_route(SettingsTab::Updates, "channel"));
    assert!(!settings_search_route(SettingsTab::Updates, "calculator"));
    let ctx = Context::default();
    route_settings_search(&ctx, SettingsTab::Appearance, "auto-hide");
    assert_eq!(
        ctx.data_mut(|d| d.get_temp::<DesktopPage>(Id::new("desktop-subpage"))),
        Some(DesktopPage::Display)
    );
}

#[cfg(test)]
#[test]
fn notifications_render_without_dispatching_actions() {
    use crate::platform::notifications::Badge;
    let release = crate::update_state::Release {
        version: "9.0.0".into(),
        tag: "v9.0.0".into(),
        setup_name: "CleanDock-Setup-9.0.0.exe".into(),
        setup_size: 100,
        digest: None,
        notes: String::new(),
    };
    let now = std::time::Instant::now();
    let rows = vec![(
        "demo".into(),
        "Example app".into(),
        Badge {
            count: 3,
            attention: false,
            pulse: Some(now),
        },
    )];
    let history = vec![(
        "demo".into(),
        "Example app".into(),
        "3 notifications".into(),
        now,
    )];
    for light in [true, false] {
        for status in [
            UpdateStatus::Idle,
            UpdateStatus::Available(release.clone()),
            UpdateStatus::Downloading {
                release: release.clone(),
                received: 50,
                total: 100,
            },
        ] {
            let ctx = Context::default();
            let rect = Rect::from_min_size(pos2(10.0, 10.0), vec2(WIDTH, DETAIL_HEIGHT));
            let mut actions = Vec::new();
            let result = ctx.run(
                RawInput {
                    screen_rect: Some(rect.expand(10.0)),
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default()
                        .frame(Frame::none())
                        .show(ctx, |ui| {
                            notification_panel(
                                ui,
                                rect,
                                light,
                                &rows,
                                &HashMap::new(),
                                &history,
                                false,
                                false,
                                false,
                                Some(&status),
                                &mut actions,
                            );
                        });
                },
            );
            assert!(actions.is_empty());
            assert!(!result.shapes.is_empty());
        }
    }
}

#[cfg(test)]
#[test]
fn grouped_notification_activity_preserves_distinct_app_ids() {
    let now = std::time::Instant::now();
    let history = vec![
        ("a".into(), "Same name".into(), "new".into(), now),
        ("b".into(), "Same name".into(), "other".into(), now),
        ("a".into(), "Same name".into(), "older".into(), now),
    ];
    let groups = notification_groups(&history);
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0].2.len(), 2);
    assert_eq!(groups[0].2[0].0, "new");
    assert_eq!(groups[1].0, "b");
}

#[cfg(test)]
#[test]
fn suggestions_keep_update_integrity_and_recovery_safe() {
    assert!(error_suggestion("Installer checksum mismatch")
        .unwrap()
        .contains("Do not run"));
    assert!(error_suggestion("Update check failed: HTTP 404")
        .unwrap()
        .contains("channel"));
    assert!(error_suggestion("Failed to restore taskbar")
        .unwrap()
        .contains("Floating"));
    assert!(error_suggestion("Settings saved").is_none());
}

#[cfg(test)]
#[test]
fn live_appearance_preview_renders_narrow_and_wide_without_changing_preferences() {
    for edge in DockEdge::ALL {
        for light in [true, false] {
            let settings = Settings {
                dock_edge: edge,
                icon_size: 80.0,
                magnification: 1.8,
                ..Settings::default()
            };
            for width in [220.0, 450.0] {
                let ctx = Context::default();
                let result = ctx.run(
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 340.0))),
                        ..Default::default()
                    },
                    |ctx| {
                        CentralPanel::default().show(ctx, |ui| {
                            dock_appearance_preview(ui, Palette::new(light), &settings)
                        });
                    },
                );
                assert!(!result.shapes.is_empty());
            }
        }
    }
}

#[cfg(test)]
#[test]
fn diagnostic_categories_do_not_include_raw_paths_or_secrets() {
    let category =
        diagnostic_category(r"Update failed: C:\Users\Example\secret.txt?token=private").unwrap();
    assert_eq!(category, "Update or installation issue");
    assert!(!category.contains("Example"));
    assert_eq!(diagnostic_category("Successfully saved"), None);
}
