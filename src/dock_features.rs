//! Pure dock behavior helpers. No global window manipulation.
use crate::settings::DockEdge;
use eframe::egui::{Pos2, Rect};
use std::time::{Duration, Instant};

/// Smart concealment uses the actual dock footprint, not the full display edge.
/// A revealed dock stays up while the pointer is inside it or an explicit
/// launcher/popup is active. Fullscreen windows win unless the user opens a panel.
#[derive(Default)]
pub struct Visibility {
    pub hidden: bool,
    reveal_since: Option<Instant>,
    hide_since: Option<Instant>,
}

#[derive(Clone, Copy)]
pub struct VisibilityInput {
    pub overlap: bool,
    pub fullscreen: bool,
    pub at_edge: bool,
    pub inside: bool,
    pub hold_open: bool,
    pub reveal_delay: Duration,
    pub hide_delay: Duration,
}
impl Visibility {
    pub fn update(&mut self, i: VisibilityInput, now: Instant) -> bool {
        let old = self.hidden;
        if i.hold_open || (!i.overlap && !i.fullscreen) {
            self.hidden = false;
            self.reveal_since = None;
            self.hide_since = None;
        } else if i.fullscreen {
            self.hidden = true;
            self.reveal_since = None;
            self.hide_since = None;
        } else if self.hidden {
            self.hide_since = None;
            if i.at_edge || i.inside {
                let since = *self.reveal_since.get_or_insert(now);
                if now.saturating_duration_since(since) >= i.reveal_delay {
                    self.hidden = false;
                    self.reveal_since = None;
                }
            } else {
                self.reveal_since = None;
            }
        } else {
            self.reveal_since = None;
            if i.inside || i.at_edge {
                self.hide_since = None;
            } else {
                let since = *self.hide_since.get_or_insert(now);
                if now.saturating_duration_since(since) >= i.hide_delay {
                    self.hidden = true;
                    self.hide_since = None;
                }
            }
        }
        old != self.hidden
    }
}

pub fn reveal_edge(
    screen: Rect,
    dock: Rect,
    edge: DockEdge,
    cursor: Pos2,
    sensitivity: u8,
) -> bool {
    let distance = f32::from(sensitivity.clamp(1, 16));
    if !screen.expand(1.0).contains(cursor) {
        return false;
    }
    match edge {
        DockEdge::Bottom => {
            cursor.y >= screen.bottom() - distance
                && cursor.x >= dock.left() - 12.
                && cursor.x <= dock.right() + 12.
        }
        DockEdge::Top => {
            cursor.y <= screen.top() + distance
                && cursor.x >= dock.left() - 12.
                && cursor.x <= dock.right() + 12.
        }
        DockEdge::Left => {
            cursor.x <= screen.left() + distance
                && cursor.y >= dock.top() - 12.
                && cursor.y <= dock.bottom() + 12.
        }
        DockEdge::Right => {
            cursor.x >= screen.right() - distance
                && cursor.y >= dock.top() - 12.
                && cursor.y <= dock.bottom() + 12.
        }
    }
}

/// Pointer influence in icon-width units, with a smooth falloff.
pub fn magnification(distance: f32, radius_pixels: f32, strength: f32) -> f32 {
    1.0 + strength.max(0.0) * (-(distance / radius_pixels.max(1.0)).powi(2)).exp()
}

/// Limit the animation budget to the actual active display mode. Round *up*
/// to nanoseconds so an integer refresh rate is never exceeded by scheduling.
pub fn frame_budget(display_hz: u32, requested_hz: u32, constrained: bool) -> Duration {
    let display = if display_hz > 1 {
        display_hz.min(crate::settings::MAX_REFRESH_HZ)
    } else {
        crate::settings::UNKNOWN_REFRESH_HZ
    };
    let hz = if requested_hz == 0 {
        display
    } else {
        display.min(requested_hz)
    };
    let hz = if constrained { hz.min(30) } else { hz }.max(1);
    Duration::from_nanos(1_000_000_000_u64.div_ceil(u64::from(hz)))
}

/// Three bounded curves; the existing Gaussian remains the default.
pub fn magnification_curve(distance: f32, radius: f32, strength: f32, curve: u8) -> f32 {
    let x = (distance.abs() / radius.max(1.0)).clamp(0.0, 100.0);
    let falloff = match curve {
        1 => (x.min(1.0) * std::f32::consts::PI).cos() * 0.5 + 0.5,
        2 => (1.0 - x.min(1.0)).powi(2),
        _ => return magnification(distance, radius, strength),
    };
    1.0 + strength.max(0.0) * falloff
}

/// Positive distance from the dock towards the desktop, regardless of edge.
pub fn removal_distance(rect: Rect, edge: DockEdge, cursor: Pos2) -> f32 {
    match edge {
        DockEdge::Bottom => rect.top() - cursor.y,
        DockEdge::Top => cursor.y - rect.bottom(),
        DockEdge::Left => cursor.x - rect.right(),
        DockEdge::Right => rect.left() - cursor.x,
    }
}

/// Dragging towards the desktop makes the dock larger, and vice versa.
pub fn resized_icon(initial: f32, inward_delta: f32) -> f32 {
    (initial + inward_delta * 0.65).clamp(
        *crate::settings::ICON_SIZE.start(),
        *crate::settings::ICON_SIZE.end(),
    )
}

/// Interpolate screen-pixel window bounds with fast initial movement and a
/// gentle arrival. Kept pure for the non-interactive native animation.
pub fn ease_arrival(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

// Bounded arithmetic parser for launcher search; no scripting or evaluation of
// executable code. A conversion must use explicit supported unit names.
pub fn quick_result(query: &str) -> Option<String> {
    let query = query.trim();
    if query.len() > 128 || query.is_empty() {
        return None;
    }
    let parts: Vec<_> = query.split_whitespace().collect();
    if parts.len() == 4 && matches!(parts[2].to_ascii_lowercase().as_str(), "to" | "in") {
        let value: f64 = parts[0].parse().ok()?;
        let from = parts[1].to_ascii_lowercase();
        let to = parts[3].to_ascii_lowercase();
        let (value, dim) = match from.as_str() {
            "mm" => (value / 1000., 0),
            "cm" => (value / 100., 0),
            "m" => (value, 0),
            "km" => (value * 1000., 0),
            "in" => (value * 0.0254, 0),
            "ft" => (value * 0.3048, 0),
            "mi" => (value * 1609.344, 0),
            "kg" => (value, 1),
            "g" => (value / 1000., 1),
            "lb" => (value * 0.45359237, 1),
            "oz" => (value * 0.028349523125, 1),
            "c" | "°c" => (value, 2),
            "f" | "°f" => ((value - 32.) * 5. / 9., 2),
            _ => return None,
        };
        let (n, dest) = match to.as_str() {
            "mm" => (value * 1000., 0),
            "cm" => (value * 100., 0),
            "m" => (value, 0),
            "km" => (value / 1000., 0),
            "in" => (value / 0.0254, 0),
            "ft" => (value / 0.3048, 0),
            "mi" => (value / 1609.344, 0),
            "kg" => (value, 1),
            "g" => (value * 1000., 1),
            "lb" => (value / 0.45359237, 1),
            "oz" => (value / 0.028349523125, 1),
            "c" | "°c" => (value, 2),
            "f" | "°f" => (value * 9. / 5. + 32., 2),
            _ => return None,
        };
        return (dim == dest && n.is_finite())
            .then(|| format!("{} {}", format_number(n), parts[3]));
    }
    if !query.bytes().any(|c| b"+-*/()".contains(&c)) {
        return None;
    }
    let mut p = Parser {
        bytes: query.as_bytes(),
        pos: 0,
    };
    let n = p.expression(0)?;
    p.space();
    (p.pos == p.bytes.len() && n.is_finite()).then(|| format_number(n))
}
fn format_number(n: f64) -> String {
    let s = format!("{n:.8}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}
struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}
impl Parser<'_> {
    fn space(&mut self) {
        while self
            .bytes
            .get(self.pos)
            .is_some_and(|b| b.is_ascii_whitespace())
        {
            self.pos += 1;
        }
    }
    fn take(&mut self, ch: u8) -> bool {
        self.space();
        if self.bytes.get(self.pos) == Some(&ch) {
            self.pos += 1;
            true
        } else {
            false
        }
    }
    fn expression(&mut self, depth: u8) -> Option<f64> {
        if depth > 16 {
            return None;
        }
        let mut n = self.term(depth)?;
        loop {
            if self.take(b'+') {
                n += self.term(depth)?;
            } else if self.take(b'-') {
                n -= self.term(depth)?;
            } else {
                return Some(n);
            }
        }
    }
    fn term(&mut self, depth: u8) -> Option<f64> {
        let mut n = self.factor(depth)?;
        loop {
            if self.take(b'*') {
                n *= self.factor(depth)?;
            } else if self.take(b'/') {
                let d = self.factor(depth)?;
                if d == 0. {
                    return None;
                }
                n /= d;
            } else {
                return Some(n);
            }
        }
    }
    fn factor(&mut self, depth: u8) -> Option<f64> {
        if depth > 16 {
            return None;
        }
        if self.take(b'-') {
            return Some(-self.factor(depth + 1)?);
        }
        if self.take(b'+') {
            return self.factor(depth + 1);
        }
        if self.take(b'(') {
            let n = self.expression(depth + 1)?;
            return self.take(b')').then_some(n);
        }
        self.space();
        let start = self.pos;
        while self
            .bytes
            .get(self.pos)
            .is_some_and(|b| b.is_ascii_digit() || *b == b'.')
        {
            self.pos += 1;
        }
        std::str::from_utf8(&self.bytes[start..self.pos])
            .ok()?
            .parse()
            .ok()
    }
}

/// Colour of the dock's frosted glass: white in light mode, dark otherwise.
pub fn glass_base(light: bool) -> [u8; 3] {
    if light {
        [244, 248, 253]
    } else {
        [15, 17, 23]
    }
}

/// Strength of the tint drawn by the native blur under the dock. Dark glass
/// needs more so white text stays readable over a bright window.
pub fn native_glass_tint(light: bool) -> u8 {
    if light {
        30
    } else {
        52
    }
}

/// Alpha of the dock's own glass fill. `native` means a real blur is behind it;
/// without one the fill stays strong, because nothing softens the background.
pub fn glass_alpha(opacity: u8, transparency: u8, native: bool) -> f32 {
    let clear = f32::from(transparency.min(100)) / 100.0;
    let factor = if native {
        2.55 * (1.0 - clear).powf(1.8)
    } else {
        2.35 - 0.85 * clear
    };
    (f32::from(opacity) * factor).clamp(0.0, 255.0)
}

#[cfg(test)]
mod glass_tests {
    use super::*;

    /// Share of the background hidden by both tint layers together.
    fn cover(light: bool, transparency: u8) -> f32 {
        let fill = glass_alpha(88, transparency, true) / 255.0;
        let tint = f32::from(native_glass_tint(light)) / 255.0;
        1.0 - (1.0 - fill) * (1.0 - tint)
    }

    #[test]
    fn default_glass_lets_the_background_through() {
        assert!((0.25..0.4).contains(&cover(false, 55)));
        assert!((0.25..0.4).contains(&cover(true, 55)));
    }

    #[test]
    fn more_transparency_never_makes_the_glass_thicker() {
        for native in [false, true] {
            for step in 0..100 {
                assert!(glass_alpha(88, step + 1, native) <= glass_alpha(88, step, native));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hide_reveal_and_fullscreen() {
        let now = Instant::now();
        let mut v = Visibility::default();
        let mut i = VisibilityInput {
            overlap: true,
            fullscreen: false,
            at_edge: false,
            inside: false,
            hold_open: false,
            reveal_delay: Duration::from_millis(100),
            hide_delay: Duration::from_millis(100),
        };
        assert!(!v.update(i, now));
        assert!(v.update(i, now + Duration::from_millis(100)) && v.hidden);
        i.at_edge = true;
        v.update(i, now + Duration::from_millis(110));
        assert!(v.update(i, now + Duration::from_millis(220)) && !v.hidden);
        i.fullscreen = true;
        assert!(v.update(i, now + Duration::from_millis(230)) && v.hidden);
        i.hold_open = true;
        assert!(v.update(i, now + Duration::from_millis(240)) && !v.hidden);
        i.hold_open = false;
        i.fullscreen = false;
        i.overlap = false;
        v.update(i, now + Duration::from_millis(250));
        assert!(!v.hidden);
    }
    #[test]
    fn hidden_dock_reveals_over_its_original_footprint() {
        let now = Instant::now();
        let mut v = Visibility {
            hidden: true,
            ..Default::default()
        };
        let i = VisibilityInput {
            overlap: true,
            fullscreen: false,
            at_edge: false,
            inside: true,
            hold_open: false,
            reveal_delay: Duration::ZERO,
            hide_delay: Duration::ZERO,
        };
        assert!(v.update(i, now));
        assert!(!v.hidden);
    }
    #[test]
    fn dock_motion_helpers_have_bounded_geometry() {
        let screen = Rect::from_min_max(Pos2::ZERO, Pos2::new(1000.0, 800.0));
        let dock = Rect::from_min_max(Pos2::new(300.0, 740.0), Pos2::new(700.0, 790.0));
        assert!(!reveal_edge(
            screen,
            dock,
            DockEdge::Bottom,
            Pos2::new(500.0, 792.0),
            3
        ));
        assert!(reveal_edge(
            screen,
            dock,
            DockEdge::Bottom,
            Pos2::new(500.0, 792.0),
            10
        ));
        assert!(!reveal_edge(
            screen,
            dock,
            DockEdge::Bottom,
            Pos2::new(50.0, 799.0),
            10
        ));
        assert_eq!(
            removal_distance(dock, DockEdge::Bottom, Pos2::new(500.0, 700.0)),
            40.0
        );
        assert_eq!(
            removal_distance(dock, DockEdge::Top, Pos2::new(500.0, 830.0)),
            40.0
        );
        assert_eq!(
            removal_distance(dock, DockEdge::Left, Pos2::new(740.0, 760.0)),
            40.0
        );
        assert_eq!(
            removal_distance(dock, DockEdge::Right, Pos2::new(260.0, 760.0)),
            40.0
        );
        assert_eq!(
            resized_icon(50.0, 1000.0),
            *crate::settings::ICON_SIZE.end()
        );
        assert_eq!(
            resized_icon(50.0, -1000.0),
            *crate::settings::ICON_SIZE.start()
        );
        assert!(magnification(0.0, 70.0, 0.4) > magnification(70.0, 70.0, 0.4));
        assert!(magnification(70.0, 120.0, 0.4) > magnification(70.0, 40.0, 0.4));
        assert_eq!(ease_arrival(-1.0), 0.0);
        assert_eq!(ease_arrival(2.0), 1.0);
        assert!(ease_arrival(0.5) > 0.5);
    }

    #[test]
    fn bounded_calculator_and_units() {
        assert_eq!(quick_result("2*(3+4)").as_deref(), Some("14"));
        assert_eq!(quick_result("32 f to c").as_deref(), Some("0 c"));
        assert_eq!(quick_result("1 in to cm").as_deref(), Some("2.54 cm"));
        assert_eq!(quick_result("1/0"), None);
        assert_eq!(quick_result("1 kg to m"), None);
        assert_eq!(quick_result("cmd /c dir"), None);
    }
}

/// Display grouped application windows separately from notification counts.
pub fn window_group_label(count: usize) -> Option<String> {
    match count {
        0 | 1 => None,
        2..=99 => Some(count.to_string()),
        _ => Some("99+".into()),
    }
}

#[cfg(test)]
#[test]
fn window_group_count_is_bounded_and_only_for_multiple_windows() {
    assert_eq!(window_group_label(0), None);
    assert_eq!(window_group_label(1), None);
    assert_eq!(window_group_label(2).as_deref(), Some("2"));
    assert_eq!(window_group_label(1000).as_deref(), Some("99+"));
}

#[cfg(test)]
#[test]
fn display_frame_budget_never_exceeds_refresh() {
    for hz in [24, 30, 59, 60, 75, 120, 144, 165, 240, 360, 500] {
        for requested in [0, 15, 60, 144, 1000] {
            let effective = if requested == 0 {
                hz
            } else {
                hz.min(requested)
            };
            let budget = frame_budget(hz, requested, false);
            assert!(budget.as_nanos() * u128::from(effective) >= 1_000_000_000);
        }
    }
    assert_eq!(frame_budget(120, 0, true), frame_budget(30, 0, false));
    assert_eq!(frame_budget(0, 0, false), frame_budget(30, 0, false));
}
#[cfg(test)]
#[test]
fn all_magnification_curves_are_bounded() {
    for mode in 0..=2 {
        assert!((magnification_curve(0.0, 80.0, 0.6, mode) - 1.6).abs() < 0.001);
        assert!(magnification_curve(400.0, 80.0, 0.6, mode) < 1.01);
        assert!(
            magnification_curve(25.0, 80.0, 0.6, mode) > magnification_curve(70.0, 80.0, 0.6, mode)
        );
    }
}
