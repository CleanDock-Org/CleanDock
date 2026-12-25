//! Small antialiased painter for the window preview. It keeps real transparency,
//! which GDI shapes and text cannot, so the frosted glass shows through.
use image::RgbaImage;

/// Colour with an opacity from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ink(pub u8, pub u8, pub u8, pub f32);

/// left, top, right, bottom
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area(pub f32, pub f32, pub f32, pub f32);

/// Premultiplied 0xAARRGGBB pixels, top row first.
pub struct Canvas {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    Close,
    Minimize,
    Previous,
    Next,
    CloseAll,
    Minimized,
    NoPreview,
}

fn scale_pixel(pixel: u32, factor: f32) -> u32 {
    [0, 8, 16, 24].into_iter().fold(0, |out, shift| {
        let channel = ((pixel >> shift) & 0xff) as f32 * factor;
        out | ((channel.round().clamp(0.0, 255.0) as u32) << shift)
    })
}

impl Canvas {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            pixels: vec![0; width * height],
        }
    }

    fn over(&mut self, index: usize, source: u32) {
        let alpha = (source >> 24) as f32 / 255.0;
        let below = scale_pixel(self.pixels[index], 1.0 - alpha);
        self.pixels[index] = [0, 8, 16, 24].into_iter().fold(0, |out, shift| {
            let sum = ((below >> shift) & 0xff) + ((source >> shift) & 0xff);
            out | (sum.min(255) << shift)
        });
    }

    pub fn blend(&mut self, x: i32, y: i32, ink: Ink, coverage: f32) {
        let alpha = (ink.3 * coverage).clamp(0.0, 1.0);
        if alpha <= 0.0 || x < 0 || y < 0 || x as usize >= self.width || y as usize >= self.height {
            return;
        }
        let solid =
            0xff00_0000 | (u32::from(ink.0) << 16) | (u32::from(ink.1) << 8) | u32::from(ink.2);
        self.over(
            y as usize * self.width + x as usize,
            scale_pixel(solid, alpha),
        );
    }

    fn each(&mut self, area: Area, ink: Ink, coverage: impl Fn(f32, f32) -> f32) {
        let x0 = area.0.floor().max(0.0) as i32;
        let y0 = area.1.floor().max(0.0) as i32;
        let x1 = (area.2.ceil() as i32).min(self.width as i32);
        let y1 = (area.3.ceil() as i32).min(self.height as i32);
        for y in y0..y1 {
            for x in x0..x1 {
                self.blend(x, y, ink, coverage(x as f32 + 0.5, y as f32 + 0.5));
            }
        }
    }

    pub fn fill(&mut self, area: Area, radius: f32, ink: Ink) {
        self.each(area, ink, |x, y| {
            (0.5 - distance(area, radius, x, y)).clamp(0.0, 1.0)
        });
    }

    /// Outline drawn just inside `area`.
    pub fn stroke(&mut self, area: Area, radius: f32, width: f32, ink: Ink) {
        self.each(area, ink, |x, y| {
            let d = distance(area, radius, x, y);
            (0.5 - d).clamp(0.0, 1.0) - (0.5 - d - width).clamp(0.0, 1.0)
        });
    }

    /// Premultiplied artwork at its own size.
    pub fn image(&mut self, left: i32, top: i32, art: &RgbaImage) {
        for (x, y, p) in art.enumerate_pixels() {
            let (x, y) = (left + x as i32, top + y as i32);
            if x >= 0 && y >= 0 && (x as usize) < self.width && (y as usize) < self.height {
                self.over(
                    y as usize * self.width + x as usize,
                    u32::from_be_bytes([p[3], p[0], p[1], p[2]]),
                );
            }
        }
    }

    /// A line icon `size` pixels wide, centred on `(cx, cy)`.
    pub fn glyph(&mut self, glyph: Glyph, cx: f32, cy: f32, size: f32, ink: Ink) {
        let unit = size / 16.0;
        let paths: Vec<Vec<(f32, f32)>> = outline(glyph)
            .into_iter()
            .map(|path| {
                path.into_iter()
                    .map(|(x, y)| (cx + (x - 8.0) * unit, cy + (y - 8.0) * unit))
                    .collect()
            })
            .collect();
        let half = 0.75 * unit;
        let reach = size / 2.0 + 1.0;
        let area = Area(cx - reach, cy - reach, cx + reach, cy + reach);
        self.each(area, ink, |x, y| {
            let nearest = paths
                .iter()
                .flat_map(|path| path.windows(2))
                .map(|s| to_segment(s[0], s[1], x, y))
                .fold(f32::MAX, f32::min);
            (0.5 + half - nearest).clamp(0.0, 1.0)
        });
    }

    /// Pixels at a lower overall opacity, for fading in and out.
    pub fn faded(&self, opacity: f32) -> Vec<u32> {
        if opacity >= 1.0 {
            return self.pixels.clone();
        }
        self.pixels
            .iter()
            .map(|p| scale_pixel(*p, opacity.max(0.0)))
            .collect()
    }
}

/// Signed distance to a rounded rectangle, negative inside.
fn distance(a: Area, radius: f32, x: f32, y: f32) -> f32 {
    let (hw, hh) = ((a.2 - a.0) / 2.0, (a.3 - a.1) / 2.0);
    let r = radius.min(hw).min(hh).max(0.0);
    let qx = (x - (a.0 + hw)).abs() - hw + r;
    let qy = (y - (a.1 + hh)).abs() - hh + r;
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

fn to_segment(a: (f32, f32), b: (f32, f32), x: f32, y: f32) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let length = (dx * dx + dy * dy).max(f32::EPSILON);
    let t = (((x - a.0) * dx + (y - a.1) * dy) / length).clamp(0.0, 1.0);
    (x - a.0 - t * dx).hypot(y - a.1 - t * dy)
}

fn curve(p: [(f32, f32); 4]) -> Vec<(f32, f32)> {
    (0..=10)
        .map(|i| {
            let t = i as f32 / 10.0;
            let u = 1.0 - t;
            let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
            (
                (0..4).map(|k| w[k] * p[k].0).sum(),
                (0..4).map(|k| w[k] * p[k].1).sum(),
            )
        })
        .collect()
}

/// DesktopUI's own line icons on a 16 by 16 grid.
fn outline(glyph: Glyph) -> Vec<Vec<(f32, f32)>> {
    match glyph {
        Glyph::Close => vec![
            vec![(4.25, 4.25), (11.75, 11.75)],
            vec![(11.75, 4.25), (4.25, 11.75)],
        ],
        Glyph::Minimize => vec![vec![(3.75, 8.0), (12.25, 8.0)]],
        Glyph::Previous => vec![vec![(9.75, 3.75), (5.5, 8.0), (9.75, 12.25)]],
        Glyph::Next => vec![vec![(6.25, 3.75), (10.5, 8.0), (6.25, 12.25)]],
        Glyph::CloseAll => vec![
            vec![(5.25, 2.75), (11.9, 2.75), (13.25, 4.1), (13.25, 10.75)],
            vec![
                (3.75, 5.25),
                (9.75, 5.25),
                (10.75, 6.25),
                (10.75, 12.25),
                (9.75, 13.25),
                (3.75, 13.25),
                (2.75, 12.25),
                (2.75, 6.25),
                (3.75, 5.25),
            ],
            vec![(5.25, 7.75), (8.25, 10.75)],
            vec![(8.25, 7.75), (5.25, 10.75)],
        ],
        Glyph::Minimized => vec![
            vec![(8.0, 2.75), (8.0, 9.0)],
            vec![(5.25, 6.25), (8.0, 9.0), (10.75, 6.25)],
            vec![(3.25, 12.75), (12.75, 12.75)],
        ],
        Glyph::NoPreview => {
            let mut top = vec![(6.6, 4.05)];
            top.extend(curve([(8.0, 3.9), (11.2, 3.9), (13.1, 6.4), (13.75, 8.0)]));
            top.extend([(13.1, 9.3), (12.15, 10.3)]);
            let mut bottom = vec![(4.3, 5.2), (3.1, 6.45)];
            bottom.extend(curve([(2.25, 8.0), (2.9, 9.6), (4.8, 12.1), (8.0, 12.1)]));
            bottom.extend([(9.3, 11.98), (10.5, 11.55)]);
            vec![vec![(2.75, 2.75), (13.25, 13.25)], top, bottom]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounded_fill_keeps_corners_clear_and_colours_premultiplied() {
        let mut c = Canvas::new(40, 40);
        c.fill(Area(0.0, 0.0, 40.0, 40.0), 12.0, Ink(200, 100, 50, 0.5));
        assert_eq!(c.pixels[0], 0);
        assert_eq!(c.pixels[20 * 40 + 20], 0x8064_3219);
        for p in &c.pixels {
            let a = p >> 24;
            assert!([0, 8, 16].iter().all(|s| (p >> s) & 0xff <= a + 1));
        }
        assert_eq!(c.faded(0.0), vec![0; 1600]);
    }

    #[test]
    fn every_icon_draws_inside_its_own_box() {
        for glyph in [
            Glyph::Close,
            Glyph::Minimize,
            Glyph::Previous,
            Glyph::Next,
            Glyph::CloseAll,
            Glyph::Minimized,
            Glyph::NoPreview,
        ] {
            let mut c = Canvas::new(48, 48);
            c.glyph(glyph, 24.0, 24.0, 32.0, Ink(255, 255, 255, 1.0));
            assert!(c.pixels.iter().any(|p| p >> 24 == 255), "{glyph:?}");
            for (i, p) in c.pixels.iter().enumerate() {
                let (x, y) = (i % 48, i / 48);
                let inside = (8..40).contains(&x) && (8..40).contains(&y);
                assert!(inside || *p == 0, "{glyph:?}");
            }
        }
    }
}
