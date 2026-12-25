//! Pure pixel helpers that give every dock icon the same visible size and a
//! sharp result. No Win32 calls, so the sizing rules can be unit tested.
use image::{imageops, RgbaImage};

/// Largest icon edge requested from Windows and kept in the caches.
pub const MASTER: u32 = 256;

/// Alpha below this is treated as empty (soft shadows must not shrink an icon).
const VISIBLE: u8 = 20;

/// Crop the transparent border. Artwork ships with anything from no margin to
/// a 48px picture in the middle of a 256px canvas, which is why icons drawn at
/// one nominal size used to look like several different sizes.
pub fn trim(image: RgbaImage) -> RgbaImage {
    let (w, h) = image.dimensions();
    let (mut left, mut top, mut right, mut bottom) = (w, h, 0, 0);
    for (x, y, p) in image.enumerate_pixels() {
        if p[3] >= VISIBLE {
            left = left.min(x);
            top = top.min(y);
            right = right.max(x + 1);
            bottom = bottom.max(y + 1);
        }
    }
    if right <= left || bottom <= top || (left, top, right, bottom) == (0, 0, w, h) {
        return image;
    }
    imageops::crop_imm(&image, left, top, right - left, bottom - top).to_image()
}

/// Windows returns a program's only small (48px or less) icon centred on a large
/// canvas inside a faint five pixel frame. Keep the icon, drop the frame.
pub fn unframe(image: RgbaImage) -> RgbaImage {
    let (w, h) = image.dimensions();
    if w != h || w < 128 {
        return image;
    }
    let band = w / 16;
    let far = w - 1 - w / 128;
    let near = w / 128;
    let framed = [(near, h / 2), (far, h / 2), (w / 2, near), (w / 2, far)]
        .iter()
        .all(|&(x, y)| image.get_pixel(x, y)[3] > 0);
    let faint = image
        .enumerate_pixels()
        .all(|(x, y, p)| p[3] <= 96 || (x >= band && y >= band && x < w - band && y < h - band));
    if !framed || !faint {
        return image;
    }
    let inside = imageops::crop_imm(&image, band, band, w - 2 * band, h - 2 * band).to_image();
    let icon = trim(inside);
    let small = icon.width().max(icon.height()) <= w * 3 / 8;
    if small && icon.pixels().any(|p| p[3] >= VISIBLE) {
        icon
    } else {
        image
    }
}

/// Filled squares look larger than circles and loose shapes of the same width.
fn optical_scale(image: &RgbaImage) -> f32 {
    let (w, h) = image.dimensions();
    let edge = w.max(h).max(1) as f32;
    let visible = image.pixels().filter(|p| p[3] >= VISIBLE).count() as f32;
    let filled = ((visible / (edge * edge) - 0.80) / 0.15).clamp(0.0, 1.0);
    0.98 - 0.08 * filled
}

/// Texture edge for icons painted `rest` physical pixels wide. A power of two
/// multiple makes one mip level match the resting icon exactly, so the GPU
/// copies pixels at rest and only filters while an icon is magnified.
pub fn texture_edge(rest: u32) -> u32 {
    let mut edge = rest.clamp(16, MASTER);
    while edge * 2 <= MASTER {
        edge *= 2;
    }
    edge
}

/// Centre trimmed, premultiplied artwork on a square canvas of `edge` pixels.
pub fn fit(image: &RgbaImage, edge: u32) -> RgbaImage {
    let (w, h) = image.dimensions();
    let mut canvas = RgbaImage::new(edge, edge);
    if w == 0 || h == 0 || edge == 0 {
        return canvas;
    }
    let scale = edge as f32 * optical_scale(image) / w.max(h) as f32;
    let size = |n: u32| ((n as f32 * scale).round() as u32).clamp(1, edge);
    let mut scaled = imageops::resize(image, size(w), size(h), imageops::FilterType::Lanczos3);
    // Lanczos may overshoot; premultiplied colour can never exceed its alpha.
    for p in scaled.pixels_mut() {
        for i in 0..3 {
            p[i] = p[i].min(p[3]);
        }
    }
    let x = (edge - scaled.width()) / 2;
    let y = (edge - scaled.height()) / 2;
    imageops::replace(&mut canvas, &scaled, i64::from(x), i64::from(y));
    canvas
}

pub fn premultiply(image: &mut RgbaImage) {
    for p in image.pixels_mut() {
        let a = u16::from(p[3]);
        for i in 0..3 {
            p[i] = ((u16::from(p[i]) * a + 127) / 255) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn square(canvas: u32, edge: u32) -> RgbaImage {
        let at = (canvas - edge) / 2;
        RgbaImage::from_fn(canvas, canvas, |x, y| {
            if (at..at + edge).contains(&x) && (at..at + edge).contains(&y) {
                Rgba([200, 100, 50, 255])
            } else {
                Rgba([0, 0, 0, 0])
            }
        })
    }
    fn visible_width(image: &RgbaImage) -> u32 {
        trim(image.clone()).width()
    }

    #[test]
    fn faint_shell_frame_is_removed_only_around_small_icons() {
        let framed = |alpha: u8, icon: u32| {
            let from = (256 - icon) / 2;
            RgbaImage::from_fn(256, 256, |x, y| {
                let edge = x.min(y).min(255 - x).min(255 - y);
                let inside = |v: u32| v >= from && v < from + icon;
                if edge < 5 {
                    image::Rgba([0, 0, 0, alpha])
                } else if inside(x) && inside(y) {
                    image::Rgba([200, 40, 40, 255])
                } else {
                    image::Rgba([0; 4])
                }
            })
        };
        assert_eq!(unframe(framed(60, 48)).dimensions(), (48, 48));
        // Real artwork with a solid border or large contents is untouched.
        assert_eq!(unframe(framed(255, 48)).dimensions(), (256, 256));
        assert_eq!(unframe(framed(60, 200)).dimensions(), (256, 256));
        // An empty frame has nothing to keep.
        assert_eq!(unframe(framed(60, 0)).dimensions(), (256, 256));
    }

    #[test]
    fn different_margins_give_the_same_visible_size() {
        let sizes: Vec<_> = [256, 200, 48]
            .map(|edge| visible_width(&fit(&trim(square(256, edge)), 192)))
            .into();
        assert!(sizes.iter().all(|s| s.abs_diff(sizes[0]) <= 1), "{sizes:?}");
    }

    #[test]
    fn faint_shadows_do_not_shrink_artwork() {
        let mut image = square(256, 100);
        image.put_pixel(0, 0, Rgba([0, 0, 0, 8]));
        assert_eq!(trim(image).dimensions(), (100, 100));
    }

    #[test]
    fn empty_and_wide_artwork_is_safe() {
        assert_eq!(trim(RgbaImage::new(8, 8)).dimensions(), (8, 8));
        let wide = RgbaImage::from_pixel(100, 10, Rgba([9, 9, 9, 255]));
        assert_eq!(fit(&wide, 64).dimensions(), (64, 64));
        assert_eq!(fit(&RgbaImage::new(0, 0), 64).dimensions(), (64, 64));
    }

    #[test]
    fn a_mip_level_matches_the_resting_size() {
        for rest in [24, 32, 48, 60, 72, 96, 144, 200] {
            let edge = texture_edge(rest);
            assert!(edge <= MASTER && edge % rest == 0);
            assert!((edge / rest).is_power_of_two());
        }
        assert_eq!(texture_edge(400), MASTER);
    }

    #[test]
    fn scaled_colour_stays_premultiplied() {
        let mut image = square(64, 40);
        image.put_pixel(20, 20, Rgba([255, 255, 255, 128]));
        premultiply(&mut image);
        assert!(fit(&image, 96)
            .pixels()
            .all(|p| p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3]));
    }
}
