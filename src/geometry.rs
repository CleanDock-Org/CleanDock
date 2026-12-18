//! Window/click target geometry is deliberately independent of appearance preferences.
//! The transparent native canvas remains still while the dock is resized.
use eframe::egui::{pos2, vec2, Rect, Vec2};
/// Position is normalized over the free travel of the actual dock rectangle.
/// 0/1 are the safe left/right or top/bottom edges; 0.5 centers it.
pub fn dock_rect(screen: Rect, size: Vec2, x: f32, y: f32) -> Rect {
    let margin = 6.;
    let size = vec2(
        size.x.min((screen.width() - 2. * margin).max(1.)),
        size.y.min((screen.height() - 2. * margin).max(1.)),
    );
    let travel = vec2(
        (screen.width() - size.x - 2. * margin).max(0.),
        (screen.height() - size.y - 2. * margin).max(0.),
    );
    Rect::from_min_size(
        screen.min
            + vec2(
                margin + travel.x * x.clamp(0., 1.),
                margin + travel.y * y.clamp(0., 1.),
            ),
        size,
    )
}
pub fn position_for_center(screen: Rect, size: Vec2, center: eframe::egui::Pos2) -> (f32, f32) {
    let margin = 6.;
    let origin = screen.min + vec2(margin, margin) + size / 2.;
    let travel = screen.size() - size - vec2(margin * 2., margin * 2.);
    let x = if travel.x > 0. {
        ((center.x - origin.x) / travel.x).clamp(0., 1.)
    } else {
        0.5
    };
    let y = if travel.y > 0. {
        ((center.y - origin.y) / travel.y).clamp(0., 1.)
    } else {
        1.
    };
    (x, y)
}
/// Place a fixed-size flyout above or below a frozen dock anchor, fitting it
/// within the selected monitor even when the dock is dragged to an edge.
pub fn dock_popup(screen: Rect, anchor: Rect, x: Option<f32>, width: f32, height: f32) -> Rect {
    let w = width.min((screen.width() - 16.).max(1.));
    let left = x.unwrap_or(anchor.right() - w).clamp(
        screen.left() + 8.,
        (screen.right() - w - 8.).max(screen.left() + 8.),
    );
    // Reserve upward room for changes in icon size while a settings page is open.
    let above = (anchor.top() - 16.).max(screen.top() + 4.);
    let below = (anchor.bottom() + 16.).min(screen.bottom() - 4.);
    let above_space = (above - screen.top() - 4.).max(0.);
    let below_space = (screen.bottom() - 4. - below).max(0.);
    if above_space >= height || above_space >= below_space {
        Rect::from_min_max(
            pos2(left, (above - height).max(screen.top() + 4.)),
            pos2(left + w, above),
        )
    } else {
        Rect::from_min_max(
            pos2(left, below),
            pos2(left + w, (below + height).min(screen.bottom() - 4.)),
        )
    }
}
#[cfg(test)]
mod position_tests {
    use super::*;
    #[test]
    fn appearance_changes_do_not_move_frozen_popup() {
        let screen = Rect::from_min_size(pos2(0., 0.), vec2(1920., 1080.));
        let anchor = dock_rect(screen, vec2(600., 116.), 0.5, 1.);
        let first = dock_popup(screen, anchor, Some(1100.), 418., 484.);
        for icon in [28., 40., 60., 80.] {
            let _new_dock = dock_rect(screen, vec2(icon * 8., icon + 19.), 0.5, 1.);
            assert_eq!(dock_popup(screen, anchor, Some(1100.), 418., 484.), first);
        }
    }
    #[test]
    fn drag_is_clamped_on_every_edge() {
        let screen = Rect::from_min_size(pos2(0., 0.), vec2(1920., 1080.));
        let size = vec2(720., 80.);
        for center in [
            pos2(-500., -300.),
            pos2(3000., 2200.),
            pos2(0., 1080.),
            screen.center(),
        ] {
            let (x, y) = position_for_center(screen, size, center);
            assert!(screen.contains_rect(dock_rect(screen, size, x, y)));
        }
    }
    #[test]
    fn popups_flip_below_a_top_dock_and_above_bottom_dock() {
        let screen = Rect::from_min_size(pos2(0., 0.), vec2(1000., 800.));
        let size = vec2(400., 80.);
        for y in [0., 0.5, 1.] {
            let dock = dock_rect(screen, size, 0.5, y);
            let p = dock_popup(screen, dock, None, 500., 550.);
            assert!(screen.contains_rect(p));
            assert!(!p.intersects(dock));
            assert!(p.height() > 0.);
        }
    }
}
