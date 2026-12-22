//! Compact DesktopUI status surface. All coordinates come from the selected
//! monitor's physical bounds; a separate AppBar reserves shortcut space.
use super::*;

const HEIGHT: f32 = 30.0;
const BUTTON: f32 = 31.0;

// Physical layout and battery flags are shared with native/topbar.cpp.
const BATTERY_WIDTH: f32 = 56.0;
const BATTERY_PERCENT_WIDTH: f32 = 42.0;
const BATTERY_INSIDE: u32 = 1;
const BATTERY_CHARGING: u32 = 2;
const BATTERY_AC: u32 = 4;
const BATTERY_ABSENT: u32 = 8;
const BATTERY_ACTION: i32 = 6;
const BATTERY_RIGHT_CLICK: i32 = 9;
const MEDIA_OPEN: i32 = 10;
const MEDIA_PREVIOUS: i32 = 11;
const MEDIA_NEXT: i32 = 12;
const MEDIA_PLAY: i32 = 13;
const MEDIA_PAUSE: i32 = 14;
// Click event only; this is never submitted as a drawable item.
const MEDIA_RETURN: i32 = 15;
// Action-specific flag: MEDIA_OPEN has a cover and a two-line label.
const MEDIA_DETAILS: u32 = 16;
const MEDIA_COVER_SIZE: f32 = 24.0;
const MEDIA_TEXT_INSET: f32 = 34.0;
const MEDIA_MAX_WIDTH: f32 = 480.0;
const MEDIA_MIN_DETAILS_WIDTH: f32 = 94.0;

fn item_slot(action: i32) -> i32 {
    match action {
        5 => 0,
        MEDIA_OPEN..=MEDIA_PAUSE => 2,
        _ => 1,
    }
}

fn item_label(action: i32) -> &'static str {
    match action {
        0 => "Date & Time",
        1 => "Control Center",
        2 => "Search",
        3 | 8 => "Internet",
        4 | MEDIA_PLAY => "Play",
        7 | MEDIA_PAUSE => "Pause",
        5 => "File Explorer",
        BATTERY_ACTION => "Battery",
        MEDIA_OPEN => "Open media application",
        MEDIA_PREVIOUS => "Previous Track",
        MEDIA_NEXT => "Next Track",
        _ => "",
    }
}

#[derive(Clone, Copy)]
enum BatteryClick {
    Placement,
    Visibility,
}

fn change_battery_percentage(settings: &mut Settings, click: BatteryClick) {
    match click {
        BatteryClick::Placement => {
            settings.top_bar_battery_percent_inside = !settings.top_bar_battery_percent_inside;
            settings.top_bar_battery_percent = true;
        }
        BatteryClick::Visibility => {
            settings.top_bar_battery_percent = !settings.top_bar_battery_percent;
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct NativeItem {
    action: i32,
    left: i32,
    right: i32,
    text: [u16; 64],
    charge: i32,
    battery_flags: u32,
    artist: [u16; 64],
}

const _: () = assert!(std::mem::size_of::<NativeItem>() == 276);

// Preserve complete UTF-16 characters when shortening labels for the C ABI.
fn encode_label(label: &str) -> [u16; 64] {
    let mut out = [0u16; 64];
    let mut n = 0;
    for ch in label.chars().filter(|c| !c.is_control()) {
        if n + ch.len_utf16() > 62 {
            out[n] = 0x2026;
            break;
        }
        let end = n + ch.len_utf16();
        ch.encode_utf16(&mut out[n..end]);
        n = end;
    }
    out
}

fn decode_label(label: &[u16; 64]) -> String {
    let len = label.iter().position(|v| *v == 0).unwrap_or(label.len());
    String::from_utf16_lossy(&label[..len])
}

impl NativeItem {
    fn new(action: i32, left: i32, right: i32, label: &str) -> Self {
        Self {
            action,
            left,
            right,
            text: encode_label(label),
            charge: -1,
            battery_flags: 0,
            artist: [0; 64],
        }
    }
}

struct BatteryDisplay {
    text: String,
    charge: i32,
    flags: u32,
    width: f32,
}

impl BatteryDisplay {
    fn new(power: &PowerState, settings: &Settings) -> Self {
        let absent = power.battery_present == Some(false);
        let charge = if absent {
            -1
        } else {
            power.percent.map_or(-1, |p| i32::from(p.min(100)))
        };
        let show = settings.top_bar_battery_percent && charge >= 0;
        let inside = show && settings.top_bar_battery_percent_inside;
        let text = if absent {
            "ARC".to_owned()
        } else if show {
            format!("{charge}%")
        } else {
            String::new()
        };
        let mut flags = 0;
        if inside {
            flags |= BATTERY_INSIDE;
        }
        if power.charging && !absent {
            flags |= BATTERY_CHARGING;
        }
        if power.ac_online {
            flags |= BATTERY_AC;
        }
        if absent {
            flags |= BATTERY_ABSENT;
        }
        Self {
            text,
            charge,
            flags,
            width: BATTERY_WIDTH
                + if show && !inside {
                    BATTERY_PERCENT_WIDTH
                } else {
                    0.0
                },
        }
    }
}

extern "C" {
    fn cd_bar_begin();
    fn cd_bar_end() -> i32;
    fn cd_bar_offer_tooltip(
        owner: isize,
        monitor: isize,
        slot: i32,
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
        label: *const u16,
        label_length: usize,
    );
    fn cd_bar_abort_monitor(monitor: isize);
    fn cd_bar_update(
        monitor: isize,
        slot: i32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        visible: i32,
        items: *const NativeItem,
        count: i32,
        artwork_rgba: *const u8,
        artwork_bytes: usize,
        artwork_width: i32,
        artwork_height: i32,
    ) -> i32;
}

fn bar_rect(mut bounds: RECT, scale: f32) -> RECT {
    bounds.bottom = (bounds.top + (HEIGHT * scale).round().max(1.0) as i32).min(bounds.bottom);
    bounds
}

fn render_bounds(full: RECT, scale: f32, reserved: Option<RECT>) -> RECT {
    // AppBar negotiates a work area, not the dimensions of a render target.
    // Preserve the approved vertical offset while laying out artwork over
    // the complete physical monitor width.
    if let Some(strip) =
        reserved.filter(|r| r.top >= full.top && r.bottom <= full.bottom && r.top < r.bottom)
    {
        RECT {
            top: strip.top,
            bottom: strip.bottom,
            ..full
        }
    } else {
        bar_rect(full, scale)
    }
}

pub(super) fn bar_bounds(mon: Mon) -> RECT {
    render_bounds(
        mon.full,
        mon.scale(),
        platform::topbar_appbar::reserved_rect(mon.full),
    )
}

fn center_media_size(room: i32, scale: f32, text_width: f32) -> Option<(i32, i32)> {
    let px = |dip: f32| (dip * scale).round().max(1.0) as i32;
    let available = room.min(px(MEDIA_MAX_WIDTH));
    if available < px(60.0) {
        return None;
    }
    let transport = px(BUTTON);
    let details = px(MEDIA_MIN_DETAILS_WIDTH);
    // Keep full transport controls when they fit with the details; otherwise
    // keep play/pause, falling back to a compact label on very narrow screens.
    let buttons = if available >= details + 3 * transport {
        3
    } else if available >= px(80.0) {
        1
    } else {
        0
    };
    if available < details + buttons * transport {
        return Some((
            available.min(px(if buttons == 1 { 80.0 } else { 60.0 })),
            buttons,
        ));
    }
    let text_width = if text_width.is_finite() {
        text_width.max(0.0)
    } else {
        0.0
    };
    // Extra padding allows for font metrics and the legibility outline in
    // both DirectWrite and egui. Quantize in logical points, never beyond room.
    let requested =
        ((MEDIA_TEXT_INSET + 4.0 + text_width + 10.0).max(MEDIA_MIN_DETAILS_WIDTH) / 8.0).ceil()
            * 8.0;
    let width = (px(requested.min(MEDIA_MAX_WIDTH)) + buttons * transport).min(available);
    Some((width, buttons))
}

fn native_items(
    w: i32,
    scale: f32,
    settings: &Settings,
    battery: &BatteryDisplay,
    clock: &str,
    wifi_off: bool,
    playing: bool,
    center_title: Option<&str>,
    center_artist: &str,
    center_text_width: f32,
) -> Vec<NativeItem> {
    let px = |dip: f32| (dip * scale).round().max(1.0) as i32;
    let left = px(8.0);
    let mut right = (w - left).max(0);
    let mut items = Vec::new();
    let file_right = left + px(52.0);
    // Give the status controls priority over decorative clock space.
    let mut required = px(32.0);
    for enabled in [
        settings.top_bar_search,
        settings.top_bar_wifi,
        settings.top_bar_media && center_title.is_none(),
    ] {
        if enabled {
            required += px(BUTTON);
        }
    }
    if settings.top_bar_battery {
        required += px(battery.width);
    }
    let file_fits = settings.top_bar_file && right >= file_right + px(2.0) + required;
    let boundary = if file_fits {
        file_right + px(2.0)
    } else {
        left
    };
    if file_fits {
        items.push(NativeItem::new(5, left, file_right, "File"));
    }
    let clock_width = if settings.top_bar_date && settings.show_clock {
        176.0
    } else {
        100.0
    };
    let show_clock = !clock.is_empty() && right - boundary >= required + px(clock_width);
    let mut add = |action: i32, label: &str, width: f32, battery: Option<&BatteryDisplay>| {
        let width = px(width);
        if right - width < boundary {
            return;
        }
        let mut item = NativeItem::new(action, right - width, right, label);
        if let Some(battery) = battery {
            item.charge = battery.charge;
            item.battery_flags = battery.flags;
        }
        items.push(item);
        right -= width;
    };
    if show_clock {
        add(0, clock, clock_width, None);
    }
    add(1, "", 32.0, None);
    if settings.top_bar_search {
        add(2, "", BUTTON, None);
    }
    if settings.top_bar_battery {
        add(BATTERY_ACTION, &battery.text, battery.width, Some(battery));
    }
    if settings.top_bar_wifi {
        add(if wifi_off { 8 } else { 3 }, "", BUTTON, None);
    }
    if settings.top_bar_media && center_title.is_none() {
        add(if playing { 7 } else { 4 }, "", BUTTON, None);
    }
    if let Some(title) = center_title {
        // Reserve only the symmetric space between File and status controls.
        // Never move the player off center to squeeze it into a gap.
        let mid = w / 2;
        let room = 2 * (mid - boundary).min(right - mid).max(0) - px(16.0);
        if let Some((width, buttons)) = center_media_size(room, scale, center_text_width) {
            let mut x = mid - width / 2;
            let end = x + width;
            let transport = px(BUTTON);
            let full = buttons == 3;
            let compact = buttons == 1;
            let text_end = end - buttons * transport;
            let details = text_end - x >= px(MEDIA_MIN_DETAILS_WIDTH);
            let label = if details { title } else { "Media" };
            let mut media = NativeItem::new(MEDIA_OPEN, x, text_end, label);
            if details {
                media.battery_flags = MEDIA_DETAILS;
                media.artist = encode_label(center_artist);
            }
            items.push(media);
            x = text_end;
            if full {
                items.push(NativeItem::new(MEDIA_PREVIOUS, x, x + transport, ""));
                x += transport;
            }
            if full || compact {
                items.push(NativeItem::new(
                    if playing { MEDIA_PAUSE } else { MEDIA_PLAY },
                    x,
                    x + transport,
                    "",
                ));
                x += transport;
            }
            if full {
                items.push(NativeItem::new(MEDIA_NEXT, x, end, ""));
            }
        }
    }
    items
}

// The composition targets have their own origins. Keep the original
// monitor-relative items unchanged for popup placement and action dispatch.
fn native_cluster(items: &[NativeItem], slot: i32) -> Option<(i32, i32, Vec<NativeItem>)> {
    let mut cluster: Vec<_> = items
        .iter()
        .copied()
        .filter(|i| item_slot(i.action) == slot)
        .collect();
    let left = cluster.iter().map(|i| i.left).min()?;
    let right = cluster.iter().map(|i| i.right).max()?;
    for item in &mut cluster {
        item.left -= left;
        item.right -= left;
    }
    Some((left, right - left, cluster))
}

#[cfg(test)]
fn claim(right: &mut f32, left: f32, y: f32, width: f32, height: f32) -> Option<Rect> {
    if *right - width < left {
        return None;
    }
    let rect = Rect::from_min_size(pos2(*right - width, y), vec2(width, height));
    *right -= width;
    Some(rect)
}

/// Record only visible item bounds in the native region. The empty middle
/// of the full-width viewport is neither painted nor a mouse hit target.
fn topbar_region(
    rect: Rect,
    origin: Pos2,
    ppp: f32,
    width: i32,
    height: i32,
) -> crate::geometry::HitRegion {
    crate::geometry::HitRegion::rect(crate::geometry::pixel_rect(
        rect.expand(1.0),
        origin,
        ppp,
        width,
        height,
    ))
}

fn topbar_button(ui: &Ui, rect: Rect, id: Id, label: &str, fg: Color32) -> Response {
    // No filled hover capsule: the only permanent pixels are the artwork.
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
    if response.has_focus() && ui.input(|i| i.key_pressed(Key::Tab)) {
        ui.painter()
            .rect_stroke(rect.shrink(2.0), 4.0, Stroke::new(1.0_f32, fg));
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

fn outlined_text(
    p: &Painter,
    at: Pos2,
    align: Align2,
    text: &str,
    size: f32,
    fg: Color32,
    shadow: Color32,
) {
    // A one-pixel contrast edge, not a background, helps over bright or dark wallpapers.
    for offset in [
        vec2(-1.2, 0.0),
        vec2(1.2, 0.0),
        vec2(0.0, -1.2),
        vec2(0.0, 1.2),
        vec2(-0.9, -0.9),
        vec2(0.9, 0.9),
        vec2(-0.9, 0.9),
        vec2(0.9, -0.9),
    ] {
        p.text(at + offset, align, text, FontId::proportional(size), shadow);
    }
    p.text(at, align, text, FontId::proportional(size), fg);
    p.text(
        at + vec2(0.35, 0.0),
        align,
        text,
        FontId::proportional(size),
        fg,
    );
}

fn fit_media_line(
    p: &Painter,
    rect: Rect,
    value: &str,
    size: f32,
    color: Color32,
    shadow: Color32,
) {
    if !rect.is_positive() {
        return;
    }
    let painter = p.with_clip_rect(rect);
    let font = FontId::proportional(size);
    let chars: Vec<char> = value.chars().collect();
    let width = (rect.width() - 2.0).max(0.0);
    let layout = |n: usize, ellipsis: bool| {
        let mut label: String = chars[..n].iter().collect();
        if ellipsis {
            label.push('…');
        }
        painter.layout_no_wrap(label, font.clone(), color)
    };
    let mut label: String = chars.iter().collect();
    if layout(chars.len(), false).size().x > width {
        let (mut lo, mut hi) = (0, chars.len());
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            if layout(mid, true).size().x <= width {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        label = chars[..lo].iter().collect();
        label.push('…');
    }
    let at = pos2(rect.left() + 1.0, rect.center().y);
    // Keep the two independently clipped lines legible over wallpapers.
    for offset in [
        vec2(-0.8, 0.0),
        vec2(0.8, 0.0),
        vec2(0.0, 0.8),
        vec2(0.0, -0.8),
    ] {
        painter.text(
            at + offset,
            Align2::LEFT_CENTER,
            &label,
            font.clone(),
            shadow,
        );
    }
    painter.text(at, Align2::LEFT_CENTER, &label, font, color);
}

fn paint_media_details(
    p: &Painter,
    rect: Rect,
    item: &NativeItem,
    artwork: Option<&TextureHandle>,
    fg: Color32,
    shadow: Color32,
) {
    let p = p.with_clip_rect(rect);
    // The backing belongs to the cover only; the rest of TopBar is transparent.
    let scale = rect.height() / HEIGHT;
    let side = MEDIA_COVER_SIZE * scale;
    let cover = Rect::from_min_size(
        pos2(rect.left() + 3.0 * scale, rect.center().y - side / 2.0),
        vec2(side, side),
    );
    p.rect_filled(cover, 4.0 * scale, Color32::from_rgb(35, 42, 52));
    if let Some(texture) = artwork {
        let [w, h] = texture.size();
        if w > 0 && h > 0 {
            let factor = side / w.max(h) as f32;
            let fitted =
                Rect::from_center_size(cover.center(), vec2(w as f32 * factor, h as f32 * factor));
            p.image(
                texture.id(),
                fitted,
                Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
    } else {
        let c = cover.center();
        p.circle_filled(c + vec2(-2.5, 4.0) * scale, 2.8 * scale, fg);
        p.line_segment(
            [c + vec2(0.0, 4.0) * scale, c + vec2(0.0, -6.5) * scale],
            Stroke::new(1.7 * scale, fg),
        );
        p.line_segment(
            [c + vec2(0.0, -6.5) * scale, c + vec2(5.0, -3.8) * scale],
            Stroke::new(1.7 * scale, fg),
        );
    }
    let text_left = rect.left() + MEDIA_TEXT_INSET * scale;
    let text_right = rect.right() - 4.0 * scale;
    let title = Rect::from_min_max(
        pos2(text_left, rect.top() + 1.0 * scale),
        pos2(text_right, rect.top() + 15.0 * scale),
    );
    let artist = Rect::from_min_max(
        pos2(text_left, rect.top() + 15.0 * scale),
        pos2(text_right, rect.bottom() - 1.0 * scale),
    );
    fit_media_line(
        &p,
        title,
        &decode_label(&item.text),
        12.0 * scale,
        fg,
        shadow,
    );
    let ink = Color32::from_rgb(224, 227, 234);
    let size = 10.0 * scale;
    let attribution = decode_label(&item.artist);
    let attribution = if let Some((name, source)) = attribution.rsplit_once(" • ") {
        let font = FontId::proportional(size);
        platform::media::fit_artist_source(name, source, |label| {
            p.layout_no_wrap(label.to_owned(), font.clone(), ink)
                .size()
                .x
                <= (artist.width() - 2.0).max(0.0)
        })
    } else {
        attribution
    };
    fit_media_line(&p, artist, &attribution, size, ink, shadow);
}

fn paint_battery(p: &Painter, r: Rect, battery: &BatteryDisplay, fg: Color32, shadow: Color32) {
    // Keep the battery anchored while the percentage moves between modes.
    let c = pos2(r.right() - BATTERY_WIDTH + 20.0, r.center().y);
    let body = Rect::from_center_size(c, vec2(34.0, 16.0));
    let inside = battery.flags & (BATTERY_INSIDE | BATTERY_ABSENT) != 0;
    let charging = battery.flags & BATTERY_CHARGING != 0;
    let ac = battery.flags & BATTERY_AC != 0;
    let green = Color32::from_rgb(64, 217, 140);
    // Only the small battery enclosure has a contrast track. The TopBar
    // itself stays completely transparent.
    p.rect_filled(body, 4.0, Color32::from_rgb(20, 28, 38));
    p.rect_stroke(body, 4.0, Stroke::new(2.6_f32, shadow));
    if battery.charge > 0 {
        let inner = body.shrink(2.0);
        let fill = Rect::from_min_size(
            inner.min,
            vec2(
                inner.width() * battery.charge as f32 / 100.0,
                inner.height(),
            ),
        );
        let color = if charging || (ac && battery.charge == 100) {
            if inside {
                Color32::from_rgb(23, 120, 80)
            } else {
                green
            }
        } else if !ac && battery.charge <= 20 {
            if inside {
                Color32::from_rgb(150, 54, 68)
            } else {
                Color32::from_rgb(246, 97, 105)
            }
        } else if inside {
            Color32::from_rgb(65, 79, 96)
        } else {
            fg
        };
        p.rect_filled(fill, 2.0, color);
    }
    p.rect_stroke(body, 4.0, Stroke::new(1.35_f32, fg));
    let terminal = Rect::from_center_size(c + vec2(20.0, 0.0), vec2(2.5, 5.0));
    p.rect_filled(terminal.expand(0.6), 1.0, shadow);
    p.rect_filled(terminal, 1.0, fg);
    if charging {
        let origin = pos2(r.right() - BATTERY_WIDTH, c.y);
        // Filled, angular lightning silhouette, separate from the number.
        let a = origin + vec2(49.0, -7.0);
        let b = origin + vec2(44.0, 0.5);
        let d = origin + vec2(48.0, 0.5);
        let e = origin + vec2(46.0, 7.0);
        let f = origin + vec2(53.0, -1.0);
        let g = origin + vec2(49.0, -1.0);
        p.add(PathShape::line(
            vec![a, b, d, e, f, g, a],
            Stroke::new(2.0_f32, shadow),
        ));
        // A single mesh avoids antialiased seams between separate polygons.
        let mut bolt = eframe::egui::epaint::Mesh::default();
        for point in [a, b, d, e, f, g] {
            bolt.colored_vertex(point, green);
        }
        for (i, j, k) in [(0, 2, 1), (0, 5, 2), (2, 4, 3), (2, 5, 4)] {
            bolt.add_triangle(i, j, k);
        }
        p.add(Shape::mesh(bolt));
    }
    if !battery.text.is_empty() {
        let at = if inside {
            c
        } else {
            pos2(r.left() + BATTERY_PERCENT_WIDTH / 2.0, c.y)
        };
        let font = FontId::proportional(if inside { 10.5 } else { 12.0 });
        // Subtle single shadow and clean numerals, rather than a heavy outline.
        p.text(
            at + vec2(0.0, 0.75),
            Align2::CENTER_CENTER,
            &battery.text,
            font.clone(),
            shadow,
        );
        p.text(at, Align2::CENTER_CENTER, &battery.text, font, fg);
    }
}

fn media_symbol(p: &Painter, c: Pos2, playing: bool, color: Color32) {
    if playing {
        for x in [-3.0, 3.0] {
            p.rect_filled(
                Rect::from_center_size(c + vec2(x, 0.0), vec2(3.8, 13.0)),
                1.0,
                color,
            );
        }
    } else {
        p.add(Shape::convex_polygon(
            vec![
                c + vec2(-4.0, -6.0),
                c + vec2(6.0, 0.0),
                c + vec2(-4.0, 6.0),
            ],
            color,
            Stroke::NONE,
        ));
    }
}

fn slider_symbol(p: &Painter, c: Pos2, fg: Color32) {
    for (y, x) in [(-4.0, -3.0), (4.0, 3.0)] {
        let track = Rect::from_center_size(c + vec2(0.0, y), vec2(18.0, 5.5));
        p.rect_stroke(track, 3.0, Stroke::new(1.8_f32, fg));
        p.circle_filled(c + vec2(x, y), 2.0, fg);
    }
}

fn search_symbol(p: &Painter, c: Pos2, fg: Color32) {
    p.circle_stroke(c - vec2(2.0, 2.0), 5.5, Stroke::new(2.2_f32, fg));
    p.line_segment(
        [c + vec2(2.0, 2.0), c + vec2(7.0, 7.0)],
        Stroke::new(2.2_f32, fg),
    );
}

// Hover metadata comes from the active media session, never the shortened
// NativeItem fields. Keep the entire ordinary track/artist name and replace
// control characters (including embedded NULs) with harmless spaces.
fn hover_metadata(value: &str, fallback: &str) -> String {
    const MAX_FIELD_UNITS: usize = 4096;
    let mut out = String::new();
    let mut units = 0;
    for ch in value.trim().chars() {
        let ch = if ch.is_control() { ' ' } else { ch };
        if units + ch.len_utf16() > MAX_FIELD_UNITS - 1 {
            out.push('…');
            break;
        }
        out.push(ch);
        units += ch.len_utf16();
    }
    if out.trim().is_empty() {
        fallback.to_owned()
    } else {
        out
    }
}

fn media_hover_text(action: i32, title: &str, artist: &str, source: &str) -> String {
    let title = hover_metadata(title, "Now playing");
    let artist = hover_metadata(artist, "Unknown artist");
    let source = hover_metadata(source, "Unknown app");
    if action == MEDIA_OPEN {
        format!("{title}\nArtist: {artist}\nPlaying on: {source}\nClick to open app · Right-click to move to Dock")
    } else {
        format!(
            "{}\n{title}\nArtist: {artist}\nPlaying on: {source}\nRight-click to move to Dock",
            item_label(action)
        )
    }
}

fn offer_item_tooltips(
    owner: isize,
    monitor: isize,
    place: RECT,
    items: &[NativeItem],
    media: Option<&platform::media::NowPlaying>,
) {
    let mut label = Vec::new();
    for item in items {
        label.clear();
        if let Some(media) = media.filter(|_| item_slot(item.action) == 2) {
            label.extend(
                media_hover_text(item.action, &media.title, &media.artist, &media.source_name)
                    .encode_utf16(),
            );
        } else if item_slot(item.action) == 2 {
            label.extend(
                format!(
                    "{}\nRight-click to move to Dock",
                    if item.action == MEDIA_OPEN {
                        "No active media application"
                    } else {
                        item_label(item.action)
                    }
                )
                .encode_utf16(),
            );
        } else {
            label.extend(item_label(item.action).encode_utf16());
        }
        // SAFETY: the native helper copies the UTF-16 slice synchronously
        // only if the cursor is over the actual visible item.
        unsafe {
            cd_bar_offer_tooltip(
                owner,
                monitor,
                item_slot(item.action),
                place.left + item.left,
                place.top,
                place.left + item.right,
                place.bottom,
                label.as_ptr(),
                label.len(),
            );
        }
    }
}

impl DockApp {
    fn change_topbar_battery_percentage(&mut self, ctx: &Context, click: BatteryClick) {
        if self.safe_mode {
            return;
        }
        change_battery_percentage(&mut self.settings, click);
        if self.save_at.is_none() {
            self.save_at = Some(Instant::now());
        }
        ctx.request_repaint();
    }

    // The preference is effective only when the main TopBar has room.
    // If it is disabled or a narrow display cannot fit the player, the dock
    // retains it rather than leaving playback controls inaccessible.
    pub(in crate::app) fn media_on_topbar_active(&self) -> bool {
        if self.safe_mode
            || self.presentation
            || !self.settings.show_media
            || !self.settings.media_on_topbar
            || !self.settings.top_bar_enabled
            || !self.settings.top_bar_media
        {
            return false;
        }
        let Some(mon) = self.monitors.get(self.settings.monitor).copied() else {
            return false;
        };
        let place = bar_bounds(mon);
        let battery = BatteryDisplay::new(&self.power, &self.settings);
        let clock = if self.settings.show_clock || self.settings.top_bar_date {
            "Clock"
        } else {
            ""
        };
        native_items(
            place.right - place.left,
            (place.bottom - place.top) as f32 / HEIGHT,
            &self.settings,
            &battery,
            clock,
            false,
            false,
            Some("Media"),
            "Artist",
            0.0,
        )
        .iter()
        .any(|i| i.action == MEDIA_OPEN)
    }

    pub(in crate::app) fn change_media_location(&mut self, ctx: &Context, to_top: bool) {
        if self.safe_mode {
            return;
        }
        self.pending_media_open = None;
        if to_top {
            if !self.settings.top_bar_enabled {
                self.notify("Enable TopBar before moving the media player.".into());
                return;
            }
            let old = self.settings.top_bar_media;
            self.settings.top_bar_media = true;
            self.settings.media_on_topbar = true;
            if !self.media_on_topbar_active() {
                self.settings.media_on_topbar = false;
                self.settings.top_bar_media = old;
                self.notify(
                    "There is not enough room in TopBar; the media player stays in the dock."
                        .into(),
                );
                return;
            }
        } else {
            self.settings.media_on_topbar = false;
            // Returning the player removes the transferred TopBar controls.
            self.settings.top_bar_media = false;
            self.settings.show_media = true;
        }
        if self.save_at.is_none() {
            self.save_at = Some(Instant::now());
        }
        ctx.request_repaint();
    }

    // Keep application activation separate from playback and placement actions.
    // The window list is already ordered front-to-back by the shell watcher.
    fn try_open_media_source(&mut self) -> bool {
        let Some(media) = self.media.clone() else {
            return false;
        };
        if self.safe_mode || media.source_id.is_empty() {
            return false;
        }
        let window = [2, 1]
            .into_iter()
            .find_map(|rank| {
                [true, false].into_iter().find_map(|current| {
                    self.snapshot.windows.iter().find(|window| {
                        window.current_desktop == current
                            && media.window_match_rank(window) == rank
                            && shell::window_matches(window)
                    })
                })
            })
            .cloned();
        if let Some(window) = window {
            self.secondary_panel = None;
            if self.quick_open {
                self.close_panel();
            }
            shell::activate_window(&window);
            return true;
        }

        // Exact registered AppIDs beat executable aliases. Use only installed
        // targets, and never pass media metadata or shortcut arguments to an EXE.
        let exact = self
            .launcher_apps
            .iter()
            .find(|entry| media.launcher_match_rank(&entry.target) == 2)
            .map(|entry| entry.target.clone());
        // If several distinct executables match a desktop alias, there is
        // no reliable way to know which installed copy owns the session.
        let executable = {
            let mut candidates = self
                .launcher_apps
                .iter()
                .filter(|entry| media.launcher_match_rank(&entry.target) == 1);
            candidates.next().and_then(|first| {
                let key = key_of(&first.target);
                candidates
                    .all(|entry| key_of(&entry.target) == key)
                    .then(|| first.target.clone())
            })
        };
        let registered = media.registered_shell_target();
        self.secondary_panel = None;
        if self.quick_open {
            self.close_panel();
        }
        // Shell lookup uses the existing AppsFolder/PIDL launcher. A bare
        // desktop executable is never executed directly from the session ID.
        if let Some(target) = exact.as_ref() {
            if launcher::launch(target, "").is_ok() {
                return true;
            }
        }
        if let Some(target) = registered.as_ref() {
            if exact.as_ref() != Some(target) && launcher::launch(target, "").is_ok() {
                return true;
            }
        }
        if let Some(target) = executable.as_ref() {
            if launcher::launch(target, "").is_ok() {
                return true;
            }
        }
        false
    }

    pub(crate) fn open_media_source(&mut self, ctx: &Context, origin: MediaOpenOrigin) {
        self.pending_media_open = None;
        if self.safe_mode
            || !self.settings.show_media
            || self.media_on_topbar_active() != (origin == MediaOpenOrigin::Topbar)
        {
            return;
        }
        let Some(id) = self
            .media
            .as_ref()
            .map(|m| m.source_id.clone())
            .filter(|id| !id.is_empty())
        else {
            self.notify("No active media application to open.".into());
            return;
        };
        if self.try_open_media_source() {
            return;
        }
        // A tray-only desktop app may need the installed-app catalogue.
        // Refresh it on the existing worker, not on the dock render path.
        self.refresh_launcher();
        if self.launcher_loading {
            self.pending_media_open = Some((id, Instant::now(), origin));
            ctx.request_repaint_after(Duration::from_millis(200));
        } else {
            self.notify("Could not locate the active media application.".into());
        }
    }
    pub(crate) fn finish_media_open(&mut self, ctx: &Context) {
        let Some((id, started, origin)) = self.pending_media_open.as_ref() else {
            return;
        };
        // A delayed catalogue lookup must remain tied to the same visible
        // player and session, whether the click came from the dock or TopBar.
        if self.safe_mode
            || !self.settings.show_media
            || self.media_on_topbar_active() != (*origin == MediaOpenOrigin::Topbar)
            || self
                .media
                .as_ref()
                .is_none_or(|media| &media.source_id != id)
        {
            self.pending_media_open = None;
            return;
        }
        if started.elapsed() > Duration::from_secs(5) {
            self.pending_media_open = None;
            self.notify("Could not locate the active media application.".into());
        } else if !self.launcher_loading {
            self.pending_media_open = None;
            if !self.try_open_media_source() {
                self.notify("Could not locate the active media application.".into());
            }
        } else {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
    }

    fn topbar_items(&self, place: RECT, native: bool) -> (Vec<NativeItem>, BatteryDisplay) {
        let now = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        let mut clock = String::new();
        if self.settings.top_bar_date {
            if native {
                clock = format!("{}/{} ", now.wMonth, now.wDay);
            } else {
                let months = [
                    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov",
                    "Dec",
                ];
                if let Some(month) = months.get(usize::from(now.wMonth.saturating_sub(1))) {
                    clock = format!("{month} {} ", now.wDay);
                }
            }
        }
        if self.settings.show_clock {
            clock.push_str(&format_clock(
                now.wHour,
                now.wMinute,
                self.settings.clock_24h,
            ));
        }
        let battery = BatteryDisplay::new(&self.power, &self.settings);
        let title = self
            .media
            .as_ref()
            .and_then(|m| m.title.lines().next())
            .filter(|t| !t.trim().is_empty())
            .unwrap_or("Now playing");
        let moved = self.media_on_topbar_active();
        let artist = if moved {
            self.media.as_ref().map_or_else(
                || "No active player".to_owned(),
                |media| {
                    platform::media::fit_artist_source(&media.artist, &media.source_name, |label| {
                        label.encode_utf16().count() <= 62
                    })
                },
            )
        } else {
            String::new()
        };
        let items = native_items(
            place.right - place.left,
            (place.bottom - place.top) as f32 / HEIGHT,
            &self.settings,
            &battery,
            &clock,
            self.radios.wifi == Some(false),
            self.media.as_ref().is_some_and(|m| m.playing),
            moved.then_some(title),
            &artist,
            self.media_text_widths.topbar,
        );
        (items, battery)
    }

    pub(super) fn top_bar_visible(&self, mon: Mon) -> bool {
        if self.safe_mode
            || self.presentation
            || !self.settings.top_bar_enabled
            || mon.full.right <= mon.full.left
            || mon.full.bottom <= mon.full.top
        {
            return false;
        }
        if self.quick_open && self.page == Page::Launcher {
            return true;
        }
        if self
            .secondary_panel
            .as_ref()
            .is_some_and(|p| p.topbar && p.device == mon.identity())
        {
            return true;
        }
        if self.settings.top_bar_desktop_only {
            return self.top_bar_desktop_visible
                || self.foreground_cache.is_some_and(|(r, _)| {
                    let bar = bar_bounds(mon);
                    r.right <= bar.left
                        || r.left >= bar.right
                        || r.bottom <= bar.top
                        || r.top >= bar.bottom
                });
        }
        self.settings.top_bar_fullscreen
            || !self.foreground_cache.is_some_and(|(r, maximized)| {
                !maximized
                    && (r.left - mon.full.left).abs() <= 3
                    && (r.right - mon.full.right).abs() <= 3
                    && (r.top - mon.full.top).abs() <= 3
                    && (r.bottom - mon.full.bottom).abs() <= 3
            })
    }

    pub(super) fn draw_top_bars(&mut self, ctx: &Context) {
        // Check once for all displays. A focused TopBar-owned search/control
        // flyout is part of the desktop experience, so opening it must not
        // immediately dismiss itself. Other DesktopUI windows are not exempt.
        if !self.presentation
            && self.settings.top_bar_enabled
            && self.settings.top_bar_desktop_only
            && !self.safe_mode
            && !self.startup_restore_pending
            && !self.replacement_pending
        {
            let panel_title = self
                .secondary_panel
                .as_ref()
                .filter(|panel| panel.topbar)
                .map(|panel| format!("DesktopUI TopBar panel {}", panel.device));
            self.top_bar_desktop_visible =
                appearance::desktop_or_topbar_panel_foreground(panel_title.as_deref());
            // Recheck on returning to the desktop even when the dock is idle.
            ctx.request_repaint_after(Duration::from_millis(if self.settings.low_resource_mode {
                300
            } else {
                150
            }));
        } else {
            self.top_bar_desktop_visible = false;
        }
        let mut displays = Vec::new();
        if !self.presentation
            && self.settings.top_bar_enabled
            && !self.safe_mode
            && !self.startup_restore_pending
            && !self.replacement_pending
        {
            if let Some(mon) = self.monitors.get(self.settings.monitor).copied() {
                displays.push(mon);
            }
            if self.settings.top_bar_all_displays {
                displays.extend(selected_monitors(
                    &self.monitors,
                    self.settings.monitor,
                    self.settings.dock_display_count,
                ));
            }
        }
        // Reserve continuously on all enabled monitors. This is independent
        // of the selected renderer, popup focus and momentary bar visibility.
        let reservations: Vec<_> = displays
            .iter()
            .map(|mon| (mon.full, (HEIGHT * mon.scale()).round().max(1.0) as i32))
            .collect();
        platform::topbar_appbar::sync(&reservations);
        if !displays.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
        // Windows usually honors the work area on maximize and Snap. A
        // restored normal window may keep older bounds, so check the active
        // application at a bounded interval and correct real overlap.
        if !displays.is_empty() && !self.settings.top_bar_desktop_only {
            let id = Id::new("topbar-overlap-checked");
            let now = Instant::now();
            let due = ctx.data_mut(|d| {
                if d.get_temp::<Instant>(id)
                    .is_some_and(|at| now.duration_since(at) < Duration::from_millis(250))
                {
                    false
                } else {
                    d.insert_temp(id, now);
                    true
                }
            });
            if due {
                let active = appearance::foreground_window()
                    .and_then(|hwnd| self.snapshot.windows.iter().find(|w| w.hwnd == hwnd));
                let target = active.and_then(|window| {
                    displays
                        .iter()
                        .find(|m| m.handle.0 as isize == window.monitor_handle)
                        .filter(|mon| self.top_bar_visible(**mon))
                        .map(|mon| (window, *mon))
                });
                if let Some((window, mon)) = target {
                    // If the Shell has not accepted the reservation yet, the
                    // rendered bar still occupies this physical strip.
                    if platform::topbar_appbar::avoid_overlap(
                        self.hwnd,
                        window,
                        mon.full,
                        bar_bounds(mon),
                    ) {
                        ctx.request_repaint();
                    }
                } else {
                    platform::topbar_appbar::reset_overlap_attempt();
                }
            }
        }
        if self.secondary_panel.as_ref().is_some_and(|panel| {
            panel.topbar
                && !displays
                    .iter()
                    .any(|mon| mon.identity() == panel.device && self.top_bar_visible(*mon))
        }) {
            self.secondary_panel = None;
        }
        if !self.settings.top_bar_native_beta {
            for mon in &self.monitors {
                let id = Id::new(("topbar-native-failed", mon.identity()));
                ctx.data_mut(|d| d.insert_temp(id, false));
            }
        }
        unsafe {
            cd_bar_begin();
        }
        for mon in displays {
            let primary = self
                .monitors
                .get(self.settings.monitor)
                .is_some_and(|m| m.handle == mon.handle);
            if !primary
                && self.settings.suspend_inactive_displays
                && self.activity.dormant(mon.handle.0 as isize)
                && !self
                    .secondary_panel
                    .as_ref()
                    .is_some_and(|p| p.device == mon.identity())
            {
                continue;
            }
            let desired = self.top_bar_visible(mon);
            let id = Id::new(("topbar-visibility", mon.identity()));
            let now = std::time::Instant::now();
            let visible = ctx.data_mut(|d| {
                let (mut shown, mut pending, mut since) = d
                    .get_temp::<(bool, bool, std::time::Instant)>(id)
                    .unwrap_or((desired, desired, now));
                if pending != desired {
                    pending = desired;
                    since = now;
                }
                if now.duration_since(since) >= Duration::from_millis(350) {
                    shown = pending;
                }
                d.insert_temp(id, (shown, pending, since));
                shown
            });
            let failed_id = Id::new(("topbar-native-failed", mon.identity()));
            if self.settings.top_bar_native_beta
                && !ctx.data_mut(|d| d.get_temp::<bool>(failed_id).unwrap_or(false))
            {
                if self.draw_native_top_bar(ctx, mon, visible) {
                    // An unsubmitted compatibility viewport is retired by eframe.
                    // Never send commands to a viewport that may no longer exist.
                    continue;
                }
                // Avoid recreating both window types repeatedly if a GPU/driver
                // cannot keep a native bar alive. Toggling beta off resets this.
                ctx.data_mut(|d| d.insert_temp(failed_id, true));
            }
            self.draw_top_bar(ctx, mon, visible);
        }
        if unsafe { cd_bar_end() } != 0 {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
    }

    fn draw_native_top_bar(&mut self, ctx: &Context, mon: Mon, visible: bool) -> bool {
        let place = bar_bounds(mon);
        let w = place.right - place.left;
        let h = place.bottom - place.top;
        if w <= 0 || h <= 0 {
            return false;
        }
        let monitor = mon.handle.0 as isize;
        let (items, _) = self.topbar_items(place, true);
        let submit = |slot: i32| -> i32 {
            let Some((left, width, local)) = native_cluster(&items, slot) else {
                return if slot == 1 { -1 } else { 0 };
            };
            let artwork = if visible
                && slot == 2
                && local
                    .iter()
                    .any(|i| i.action == MEDIA_OPEN && i.battery_flags & MEDIA_DETAILS != 0)
            {
                self.media
                    .as_ref()
                    .and_then(|m| m.artwork.as_deref())
                    .filter(|a| {
                        let [w, h] = a.size;
                        w > 0 && h > 0 && w <= 256 && h <= 256 && a.rgba.len() == w * h * 4
                    })
            } else {
                None
            };
            let (rgba, bytes, aw, ah) = artwork.map_or((std::ptr::null(), 0, 0, 0), |a| {
                (
                    a.rgba.as_ptr(),
                    a.rgba.len(),
                    a.size[0] as i32,
                    a.size[1] as i32,
                )
            });
            // SAFETY: local items and the Arc-backed artwork stay alive for
            // this synchronous call. The native renderer copies changed pixels
            // into its own bounded cache and never retains Rust pointers.
            unsafe {
                cd_bar_update(
                    monitor,
                    slot,
                    place.left + left,
                    place.top,
                    width,
                    h,
                    if visible { 1 } else { 0 },
                    local.as_ptr(),
                    local.len() as i32,
                    rgba,
                    bytes,
                    aw,
                    ah,
                )
            }
        };
        let right = submit(1);
        let left = if right >= 0 { submit(0) } else { -1 };
        let center = if left >= 0 { submit(2) } else { -1 };
        if right < 0 || left < 0 || center < 0 {
            unsafe {
                cd_bar_abort_monitor(monitor);
            }
            tracing::warn!(
                monitor,
                right,
                left,
                center,
                "Native TopBar failed; using compatibility renderer"
            );
            return false;
        }
        if visible && right == 0 && left == 0 && center == 0 {
            offer_item_tooltips(0, monitor, place, &items, self.media.as_ref());
        }
        for result in [right, left, center] {
            if result > 0 {
                self.handle_topbar_action(ctx, mon, place, &items, result);
            }
        }
        true
    }

    fn handle_topbar_action(
        &mut self,
        ctx: &Context,
        mon: Mon,
        place: RECT,
        items: &[NativeItem],
        result: i32,
    ) {
        if result == BATTERY_ACTION {
            self.change_topbar_battery_percentage(ctx, BatteryClick::Placement);
        } else if result == BATTERY_RIGHT_CLICK {
            self.change_topbar_battery_percentage(ctx, BatteryClick::Visibility);
        } else if result == MEDIA_OPEN {
            self.open_media_source(ctx, MediaOpenOrigin::Topbar);
        } else if result == MEDIA_RETURN {
            self.pending_media_open = None;
            self.change_media_location(ctx, false);
        } else if result == MEDIA_PREVIOUS {
            self.media_shortcut(crate::shortcuts::ShortcutAction::Previous);
        } else if result == MEDIA_NEXT {
            self.media_shortcut(crate::shortcuts::ShortcutAction::Next);
        } else if matches!(result, 4 | 7 | MEDIA_PLAY | MEDIA_PAUSE) {
            self.media_shortcut(crate::shortcuts::ShortcutAction::PlayPause);
        } else if result == 5 {
            self.secondary_panel = None;
            let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
            self.control(
                Control::Launch {
                    target: PathBuf::from(root).join("explorer.exe"),
                    args: String::new(),
                },
                ctx,
            );
        } else if let Some(page) = match result {
            1 => Some(Page::Quick),
            2 => Some(Page::Launcher),
            3 | 8 => Some(Page::Wifi),
            _ => None,
        } {
            let name = mon.identity();
            if let Some(item) = items.iter().find(|item| item.action == result) {
                let anchor = RECT {
                    left: place.left + item.left,
                    right: place.left + item.right,
                    top: place.top,
                    bottom: place.bottom,
                };
                if self
                    .secondary_panel
                    .as_ref()
                    .is_some_and(|p| p.topbar && p.device == name && p.page == page)
                {
                    self.secondary_panel = None;
                } else {
                    if self.quick_open {
                        self.close_panel();
                    }
                    self.start_secondary_panel(name, page, anchor, DockEdge::Top);
                    if let Some(panel) = &mut self.secondary_panel {
                        panel.topbar = true;
                    }
                    if page == Page::Wifi {
                        self.scan_wifi();
                    }
                }
            }
        }
        ctx.request_repaint();
    }

    fn draw_top_bar(&mut self, ctx: &Context, mon: Mon, visible: bool) {
        let name = mon.identity();
        let title = format!("DesktopUI TopBar {name}");
        let place = bar_bounds(mon);
        let scale = mon.scale();
        let mut clicked = 0;
        let (items, battery) = self.topbar_items(place, false);
        let mut hit_regions = Vec::new();
        let mut rendered = false;
        let mut pointer_down = false;
        let viewport_id = ViewportId::from_hash_of(("desktopui-topbar", &name));
        let previous = appearance::foreground_window();
        let mut repaint_child = false;
        ctx.show_viewport_immediate(
            viewport_id,
            viewport_builder(&title, place, scale)
                .with_transparent(false)
                .with_active(false)
                .with_visible(visible),
            |child, class| {
                if class == ViewportClass::Embedded || !visible {
                    return;
                }
                if child.input(|i| i.viewport().close_requested()) {
                    child.send_viewport_cmd(ViewportCommand::CancelClose);
                }
                CentralPanel::default()
                    .frame(Frame::none().fill(Color32::BLACK))
                    .show(child, |ui| {
                        rendered = true;
                        pointer_down = child.input(|i| i.pointer.any_down());
                        let rect = ui.max_rect();
                        // White artwork with a dark contrast edge stays readable
                        // independently of the application's light/dark theme.
                        let fg = Color32::from_rgb(250, 250, 250);
                        let shadow = Color32::from_rgb(18, 18, 18);
                        let p = ui.painter();
                        let ppp = child.pixels_per_point();
                        for item in &items {
                            let r = Rect::from_min_max(
                                rect.min + vec2(item.left as f32 / ppp, 0.0),
                                rect.min + vec2(item.right as f32 / ppp, rect.height()),
                            );
                            let region = topbar_region(
                                r,
                                rect.min,
                                ppp,
                                place.right - place.left,
                                place.bottom - place.top,
                            );
                            if region.is_positive() {
                                hit_regions.push(region);
                            }
                            if item.action != 0 {
                                let response = topbar_button(
                                    ui,
                                    r,
                                    Id::new(("topbar-item", item.action)),
                                    item_label(item.action),
                                    fg,
                                );
                                if response.secondary_clicked() && item.action == BATTERY_ACTION {
                                    clicked = BATTERY_RIGHT_CLICK;
                                } else if response.secondary_clicked()
                                    && item_slot(item.action) == 2
                                {
                                    clicked = MEDIA_RETURN;
                                } else if response.clicked() {
                                    clicked = item.action;
                                }
                            }
                            let c = r.center();
                            match item.action {
                                MEDIA_OPEN if item.battery_flags & MEDIA_DETAILS != 0 => {
                                    paint_media_details(
                                        p,
                                        r,
                                        item,
                                        self.media_artwork.as_ref(),
                                        fg,
                                        shadow,
                                    );
                                }
                                0 | 5 | MEDIA_OPEN => {
                                    let text = decode_label(&item.text);
                                    let clipped = p.with_clip_rect(r.shrink(1.0));
                                    outlined_text(
                                        &clipped,
                                        c,
                                        Align2::CENTER_CENTER,
                                        &text,
                                        13.0,
                                        fg,
                                        shadow,
                                    );
                                }
                                BATTERY_ACTION => paint_battery(p, r, &battery, fg, shadow),
                                3 | 8 => {
                                    for offset in [
                                        vec2(-1.0, 0.0),
                                        vec2(1.0, 0.0),
                                        vec2(0.0, -1.0),
                                        vec2(0.0, 1.0),
                                    ] {
                                        draw_wifi(
                                            p,
                                            c + vec2(0.0, 6.0) + offset,
                                            self.net.signal,
                                            self.net.ssid.is_some(),
                                            self.radios.wifi,
                                            self.net.internet,
                                            shadow,
                                        );
                                    }
                                    draw_wifi(
                                        p,
                                        c + vec2(0.0, 6.0),
                                        self.net.signal,
                                        self.net.ssid.is_some(),
                                        self.radios.wifi,
                                        self.net.internet,
                                        fg,
                                    );
                                }
                                1 | 2 => {
                                    let symbol: fn(&Painter, Pos2, Color32) = if item.action == 1 {
                                        slider_symbol
                                    } else {
                                        search_symbol
                                    };
                                    for offset in [
                                        vec2(-1.2, 0.0),
                                        vec2(1.2, 0.0),
                                        vec2(0.0, -1.2),
                                        vec2(0.0, 1.2),
                                    ] {
                                        symbol(p, c + offset, shadow);
                                    }
                                    symbol(p, c, fg);
                                }
                                4 | 7 | MEDIA_PLAY | MEDIA_PAUSE => {
                                    let playing = matches!(item.action, 7 | MEDIA_PAUSE);
                                    let available =
                                        self.media.as_ref().is_some_and(|m| m.can_play_pause);
                                    media_symbol(p, c + vec2(0.8, 0.8), playing, shadow);
                                    media_symbol(
                                        p,
                                        c,
                                        playing,
                                        if available {
                                            fg
                                        } else {
                                            fg.gamma_multiply(0.55)
                                        },
                                    );
                                }
                                MEDIA_PREVIOUS | MEDIA_NEXT => {
                                    let previous = item.action == MEDIA_PREVIOUS;
                                    let dir = if previous { -1.0 } else { 1.0 };
                                    let available = self.media.as_ref().is_some_and(|m| {
                                        if previous {
                                            m.can_previous
                                        } else {
                                            m.can_next
                                        }
                                    });
                                    let color = if available {
                                        fg
                                    } else {
                                        fg.gamma_multiply(0.55)
                                    };
                                    for (offset, tint) in
                                        [(vec2(0.8, 0.8), shadow), (Vec2::ZERO, color)]
                                    {
                                        let c = c + offset;
                                        p.add(Shape::convex_polygon(
                                            vec![
                                                c + vec2(-dir * 4.0, -6.0),
                                                c + vec2(dir * 5.0, 0.0),
                                                c + vec2(-dir * 4.0, 6.0),
                                            ],
                                            tint,
                                            Stroke::NONE,
                                        ));
                                        p.rect_filled(
                                            Rect::from_center_size(
                                                c + vec2(dir * 7.0, 0.0),
                                                vec2(2.0, 12.0),
                                            ),
                                            1.0,
                                            tint,
                                        );
                                    }
                                }
                                _ => {}
                            }
                        }
                    });
            },
        );
        if let Some(hwnd) = appearance::owned_viewport(&title) {
            let state_id = Id::new(("topbar-hwnd", &name));
            let fresh = ctx.data_mut(|d| {
                let current = hwnd.0 as isize;
                let fresh = d.get_temp::<isize>(state_id) != Some(current);
                d.insert_temp(state_id, current);
                fresh
            });
            if fresh {
                appearance::style_window(hwnd);
                if let Some(previous) = previous {
                    appearance::restore_foreground(hwnd, previous);
                }
            }
            if !pointer_down {
                appearance::place_if_changed(hwnd, place);
            }
            // Refresh z-order without activating the desktop or stealing focus.
            if visible {
                appearance::ensure_topmost(hwnd);
            }
            let alpha_id = Id::new(("topbar-alpha", &name));
            let alpha_ready =
                ctx.data_mut(|d| d.get_temp::<isize>(alpha_id)) == Some(hwnd.0 as isize);
            if fresh || !alpha_ready || !appearance::topbar_color_key_active(hwnd) {
                if appearance::enable_topbar_alpha(hwnd) {
                    ctx.data_mut(|d| d.insert_temp(alpha_id, hwnd.0 as isize));
                    ctx.request_repaint_of(viewport_id);
                } else {
                    ctx.request_repaint_after(Duration::from_millis(500));
                }
            }
            if visible && appearance::topbar_color_key_active(hwnd) {
                appearance::show_topbar_without_activation(hwnd);
                if rendered && !pointer_down && clicked == 0 {
                    offer_item_tooltips(
                        hwnd.0 as isize,
                        mon.handle.0 as isize,
                        place,
                        &items,
                        self.media.as_ref(),
                    );
                }
            }
            if rendered {
                let region_id = Id::new(("topbar-region", &name));
                let signature = (
                    hwnd.0 as isize,
                    (place.left, place.top, place.right, place.bottom),
                    hit_regions,
                );
                let old = ctx.data_mut(|d| {
                    d.get_temp::<(isize, (i32, i32, i32, i32), Vec<crate::geometry::HitRegion>)>(
                        region_id,
                    )
                });
                // Cache successful native regions; update after DPI, item or
                // clock-width changes. The unused desktop area stays clickable.
                if !signature.2.is_empty()
                    && (fresh || (!pointer_down && old.as_ref() != Some(&signature)))
                {
                    if appearance::set_topbar_hit_regions(hwnd, &signature.2) {
                        ctx.data_mut(|d| d.insert_temp(region_id, signature));
                        // A region change can expose pixels clipped in the previous frame.
                        // Repaint the child explicitly; never wait for mouse input.
                        repaint_child = true;
                        appearance::refresh_topbar(hwnd);
                        ctx.request_repaint_of(viewport_id);
                        ctx.request_repaint_after(Duration::from_millis(16));
                    } else {
                        // Keep the last working region and retry next frame.
                        // An empty native region makes the entire TopBar disappear.
                        ctx.request_repaint_after(Duration::from_millis(150));
                    }
                }
            }
        }
        if clicked > 0 {
            self.handle_topbar_action(ctx, mon, place, &items, clicked);
            repaint_child = true;
        }
        if repaint_child {
            ctx.request_repaint_of(viewport_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn battery_clicks_change_percentage_without_affecting_charge() {
        let power = PowerState {
            percent: Some(85),
            battery_present: Some(true),
            charging: true,
            ac_online: true,
            ..Default::default()
        };
        let mut settings = Settings::default();
        let outside = BatteryDisplay::new(&power, &settings);
        assert_eq!(outside.text, "85%");
        assert_eq!(outside.flags, BATTERY_CHARGING | BATTERY_AC);
        assert_eq!(outside.width, BATTERY_WIDTH + BATTERY_PERCENT_WIDTH);
        change_battery_percentage(&mut settings, BatteryClick::Placement);
        let inside = BatteryDisplay::new(&power, &settings);
        assert_eq!(inside.flags, BATTERY_INSIDE | BATTERY_CHARGING | BATTERY_AC);
        assert_eq!(inside.width, BATTERY_WIDTH);
        change_battery_percentage(&mut settings, BatteryClick::Placement);
        assert_eq!(BatteryDisplay::new(&power, &settings).flags, outside.flags);
        change_battery_percentage(&mut settings, BatteryClick::Visibility);
        let hidden = BatteryDisplay::new(&power, &settings);
        assert!(hidden.text.is_empty());
        assert_eq!(hidden.width, BATTERY_WIDTH);
        assert_eq!(hidden.charge, 85);
        assert_eq!(hidden.flags & BATTERY_CHARGING, BATTERY_CHARGING);
        change_battery_percentage(&mut settings, BatteryClick::Visibility);
        assert_eq!(BatteryDisplay::new(&power, &settings).width, outside.width);
        change_battery_percentage(&mut settings, BatteryClick::Placement);
        change_battery_percentage(&mut settings, BatteryClick::Visibility);
        change_battery_percentage(&mut settings, BatteryClick::Visibility);
        assert_eq!(BatteryDisplay::new(&power, &settings).flags, inside.flags);
        // A left-click on a hidden percentage reveals the alternate position.
        change_battery_percentage(&mut settings, BatteryClick::Visibility);
        change_battery_percentage(&mut settings, BatteryClick::Placement);
        assert!(settings.top_bar_battery_percent);
        assert!(!settings.top_bar_battery_percent_inside);
        let absent = BatteryDisplay::new(
            &PowerState {
                battery_present: Some(false),
                ..power
            },
            &settings,
        );
        assert_eq!(absent.text, "ARC");
        assert_eq!(absent.charge, -1);
        assert_eq!(absent.flags & BATTERY_CHARGING, 0);
    }

    #[test]
    fn native_status_cluster_is_complete_at_all_common_dpis() {
        let mut settings = Settings::default();
        settings.top_bar_file = true;
        settings.top_bar_search = true;
        settings.top_bar_battery = true;
        settings.top_bar_wifi = true;
        settings.top_bar_media = true;
        settings.show_clock = true;
        settings.top_bar_date = true;
        let battery = BatteryDisplay::new(
            &PowerState {
                percent: Some(100),
                ..Default::default()
            },
            &settings,
        );
        for height in [30, 38, 45, 60, 90] {
            let scale = height as f32 / HEIGHT;
            for width in [1024, 1920, 3840, 7680] {
                let items = native_items(
                    width,
                    scale,
                    &settings,
                    &battery,
                    "12/21 12:34 PM",
                    false,
                    false,
                    None,
                    "",
                    0.0,
                );
                // Test at widths where all controls and File can fit; small
                // widths prioritize controls ahead of the clock and File.
                assert!(items.iter().any(|i| i.action == 1));
                let (offset, length, local) = native_cluster(&items, 1).unwrap();
                assert!(offset >= 0 && offset + length <= width);
                assert!(local
                    .iter()
                    .all(|i| i.left >= 0 && i.right <= length && i.left < i.right));
                assert!(local.iter().any(|i| i.action == BATTERY_ACTION));
                assert!(local.iter().any(|i| i.action == 2));
                assert!(local.iter().any(|i| i.action == 3));
                assert!(local.iter().any(|i| i.action == 4));
                if width >= 1920 {
                    assert_eq!(local.len(), 6);
                    let (file_offset, file_length, file_items) = native_cluster(&items, 0).unwrap();
                    assert!(file_offset + file_length <= offset);
                    assert_eq!(file_items[0].action, 5);
                    assert_eq!(file_items[0].left, 0);
                }
            }
        }
    }

    #[test]
    fn moved_player_centered_without_overlapping_status_and_file() {
        let settings = Settings::default();
        let battery = BatteryDisplay::new(&PowerState::default(), &settings);
        for (width, scale) in [(1920, 1.0), (2560, 1.5), (3840, 2.0), (1280, 1.25)] {
            let items = native_items(
                width,
                scale,
                &settings,
                &battery,
                "Clock",
                false,
                true,
                Some("Track"),
                "Artist",
                70.0,
            );
            let (offset, length, center) = native_cluster(&items, 2).unwrap();
            assert!((offset * 2 + length - width).abs() <= 2);
            assert!(center.iter().any(|i| i.action == MEDIA_OPEN));
            for a in &items {
                for b in &items {
                    if a.action != b.action {
                        assert!(a.right <= b.left || b.right <= a.left);
                    }
                }
            }
            assert!(!items.iter().any(|i| matches!(i.action, 4 | 7)));
        }
        assert_eq!(item_label(1), "Control Center");
        assert_eq!(item_label(2), "Search");
        assert_eq!(item_label(8), "Internet");
        assert_eq!(item_label(BATTERY_ACTION), "Battery");
    }

    #[test]
    fn cover_artist_and_controls_share_the_center_without_collisions() {
        let mut settings = Settings::default();
        settings.top_bar_file = true;
        settings.top_bar_search = true;
        settings.top_bar_battery = true;
        settings.top_bar_wifi = true;
        settings.top_bar_media = true;
        settings.top_bar_date = true;
        settings.show_clock = true;
        for h in [30, 38, 45, 60, 90] {
            let scale = h as f32 / HEIGHT;
            for width in (480..=3840).step_by(20) {
                for inside in [false, true] {
                    settings.top_bar_battery_percent_inside = inside;
                    let battery = BatteryDisplay::new(
                        &PowerState {
                            percent: Some(100),
                            ..Default::default()
                        },
                        &settings,
                    );
                    let items = native_items(
                        width,
                        scale,
                        &settings,
                        &battery,
                        "12/21 12:34 PM",
                        false,
                        true,
                        Some("A very long track name"),
                        "The performing artist",
                        190.0,
                    );
                    for (i, a) in items.iter().enumerate() {
                        assert!(a.left >= 0 && a.right <= width && a.left < a.right);
                        for b in items.iter().skip(i + 1) {
                            assert!(a.right <= b.left || b.right <= a.left);
                        }
                    }
                    if let Some((left, length, center)) = native_cluster(&items, 2) {
                        assert!((2 * left + length - width).abs() <= 2);
                        let edge = left + length;
                        for item in items.iter().filter(|i| item_slot(i.action) != 2) {
                            assert!(
                                item.right + (7.0 * scale).floor() as i32 <= left
                                    || edge + (7.0 * scale).floor() as i32 <= item.left
                            );
                        }
                        let info = center.iter().find(|i| i.action == MEDIA_OPEN).unwrap();
                        if info.battery_flags & MEDIA_DETAILS != 0 {
                            assert!(
                                info.right - info.left
                                    >= (MEDIA_MIN_DETAILS_WIDTH * scale).round() as i32
                            );
                            assert_eq!(decode_label(&info.artist), "The performing artist");
                        }
                    }
                    if width >= (1920.0 * scale).round() as i32 {
                        let info = items.iter().find(|i| i.action == MEDIA_OPEN).unwrap();
                        assert_ne!(info.battery_flags & MEDIA_DETAILS, 0);
                        assert!(items.iter().any(|i| i.action == MEDIA_PREVIOUS));
                        assert!(items.iter().any(|i| i.action == MEDIA_NEXT));
                    }
                }
            }
        }
    }

    #[test]
    fn adaptive_center_player_follows_text_without_using_status_space() {
        for scale in [1.0, 1.25, 1.5, 2.0, 3.0] {
            let roomy = (800.0 * scale) as i32;
            let (small, short_controls) = center_media_size(roomy, scale, 45.0).unwrap();
            let (large, long_controls) = center_media_size(roomy, scale, 320.0).unwrap();
            assert!(large > small && short_controls == 3 && long_controls == 3);
            for room in 0..roomy {
                for measured in [0.0, 40.0, 200.0, 2000.0] {
                    if let Some((width, buttons)) = center_media_size(room, scale, measured) {
                        let button = (BUTTON * scale).round() as i32;
                        assert!(width > buttons * button && width <= room);
                        assert!(width <= (MEDIA_MAX_WIDTH * scale).round() as i32);
                        assert!(matches!(buttons, 0 | 1 | 3));
                    }
                }
            }
        }
        let settings = Settings::default();
        let battery = BatteryDisplay::new(&PowerState::default(), &settings);
        for width in (480..=3840).step_by(19) {
            for measured in [35.0, 130.0, 200.0, 1000.0] {
                let items = native_items(
                    width,
                    1.0,
                    &settings,
                    &battery,
                    "Clock",
                    false,
                    true,
                    Some("Track"),
                    "Artist • Spotify",
                    measured,
                );
                for (index, item) in items.iter().enumerate() {
                    assert!(item.left >= 0 && item.right <= width && item.left < item.right);
                    for other in &items[index + 1..] {
                        assert!(item.right <= other.left || other.right <= item.left);
                    }
                }
                if let Some((left, length, _)) = native_cluster(&items, 2) {
                    assert!((2 * left + length - width).abs() <= 2);
                }
            }
        }
    }

    #[test]
    fn hover_uses_full_unshortened_title_and_artist() {
        let title = "A long track title with extended metadata ".repeat(7);
        let artist = "A particularly long performing artist ".repeat(8);
        let title = title.trim();
        let artist = artist.trim();
        assert!(title.encode_utf16().count() > 96);
        for action in [
            MEDIA_OPEN,
            MEDIA_PREVIOUS,
            MEDIA_NEXT,
            MEDIA_PLAY,
            MEDIA_PAUSE,
        ] {
            let text = media_hover_text(action, title, artist, "Spotify");
            assert!(text.contains(title));
            assert!(text.contains(artist));
            assert!(text.contains("Playing on: Spotify"));
            assert!(text.contains('\n'));
        }
        let safe = media_hover_text(MEDIA_OPEN, "Song\0 name", "Artist\r\nName", "Spotify");
        assert!(!safe.contains('\0'));
        assert!(safe.contains("Artist  Name"));
        assert!(media_hover_text(MEDIA_OPEN, "", "", "").contains("Unknown artist"));
        assert!(media_hover_text(MEDIA_OPEN, "Track", "Artist", "Spotify")
            .contains("Click to open app"));
        assert!(media_hover_text(MEDIA_OPEN, "Track", "Artist", "Spotify")
            .contains("Right-click to move to Dock"));
        assert_ne!(MEDIA_OPEN, MEDIA_RETURN);
        assert_eq!(item_slot(MEDIA_OPEN), 2);
        assert_ne!(item_slot(MEDIA_RETURN), 2);
    }

    #[test]
    fn artist_and_title_encoding_never_splits_surrogate_pairs() {
        let label = "🎵".repeat(80);
        let encoded = encode_label(&label);
        let decoded = decode_label(&encoded);
        assert!(!decoded.contains('�'));
        assert!(decoded.ends_with('…'));
        assert_eq!(encoded[63], 0);
    }

    #[test]
    fn narrow_appbar_rect_does_not_reduce_native_monitor_width() {
        let full = RECT {
            left: -1920,
            top: -200,
            right: 0,
            bottom: 880,
        };
        let shell = RECT {
            left: -1920,
            top: -170,
            right: -1800,
            bottom: -125,
        };
        let bounds = render_bounds(full, 1.5, Some(shell));
        assert_eq!(
            bounds,
            RECT {
                top: -170,
                bottom: -125,
                ..full
            }
        );
    }

    #[test]
    fn physical_top_bar_uses_monitor_origin_and_dpi() {
        let monitor = RECT {
            left: -2560,
            top: -200,
            right: 0,
            bottom: 1240,
        };
        let fitted = bar_rect(monitor, 1.5);
        assert_eq!(fitted.left, monitor.left);
        assert_eq!(fitted.right, monitor.right);
        assert_eq!(fitted.top, monitor.top);
        assert_eq!(fitted.bottom, -155);
    }

    #[test]
    fn empty_middle_is_outside_topbar_hit_regions() {
        let left = Rect::from_min_size(pos2(8.0, 1.0), vec2(52.0, 28.0));
        let right = Rect::from_min_size(pos2(1100.0, 1.0), vec2(90.0, 28.0));
        let regions = [
            topbar_region(left, Pos2::ZERO, 1.5, 1800, 45),
            topbar_region(right, Pos2::ZERO, 1.5, 1800, 45),
        ];
        assert!(regions.iter().all(|r| r.is_positive()));
        assert!(regions[0].bounds.2 < 900 && regions[1].bounds.0 > 900);
        assert!(regions.iter().all(|r| r.bounds.3 <= 45));
    }

    #[test]
    fn optional_items_cannot_overlap() {
        let mut edge = 90.0;
        assert!(claim(&mut edge, 8.0, 0.0, 31.0, HEIGHT).is_some());
        assert!(claim(&mut edge, 8.0, 0.0, 31.0, HEIGHT).is_some());
        assert!(claim(&mut edge, 8.0, 0.0, 31.0, HEIGHT).is_none());
        assert_eq!(edge, 28.0);
    }
}
