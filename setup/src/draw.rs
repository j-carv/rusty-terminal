//! The installer's own drawing: antialiased shapes painted straight into a 32-bit pixel
//! buffer (`0x00RRGGBB`, top row first). Rounded boxes, thick lines with round ends and soft
//! glows are all "how far is this pixel from the shape", so their edges are smooth without
//! any help from the system. The text is not drawn here.

/// A colour, 8 bits per channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

/// How a shape is filled.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Paint {
    Solid(Rgb),
    /// From the first colour at the top of the shape to the second at its bottom.
    Down(Rgb, Rgb),
}

/// A box: left, top, width, height.
pub type Box = (f32, f32, f32, f32);

/// A pixel buffer to draw on.
pub struct Canvas<'a> {
    pub px: &'a mut [u32],
    pub w: usize,
    pub h: usize,
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Rgb(f(a.0, b.0), f(a.1, b.1), f(a.2, b.2))
}

impl Paint {
    /// The colour at `t` of the way down the shape.
    fn at(self, t: f32) -> Rgb {
        match self {
            Paint::Solid(c) => c,
            Paint::Down(a, b) => mix(a, b, t.clamp(0.0, 1.0)),
        }
    }
}

/// Distance from `(px, py)` to the edge of a rounded box (negative inside).
fn box_distance((x, y, w, h): Box, r: f32, px: f32, py: f32) -> f32 {
    let r = r.min(w / 2.0).min(h / 2.0);
    let qx = (px - (x + w / 2.0)).abs() - (w / 2.0 - r);
    let qy = (py - (y + h / 2.0)).abs() - (h / 2.0 - r);
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    outside + qx.max(qy).min(0.0) - r
}

/// Distance from `(px, py)` to the segment `a`-`b`.
fn segment_distance(a: (f32, f32), b: (f32, f32), px: f32, py: f32) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 == 0.0 {
        0.0
    } else {
        (((px - a.0) * dx + (py - a.1) * dy) / len2).clamp(0.0, 1.0)
    };
    ((px - (a.0 + t * dx)).powi(2) + (py - (a.1 + t * dy)).powi(2)).sqrt()
}

impl Canvas<'_> {
    pub fn fill(&mut self, color: Rgb) {
        let v = (color.0 as u32) << 16 | (color.1 as u32) << 8 | color.2 as u32;
        self.px.fill(v);
    }

    /// Lays `color` over the pixel with strength `alpha` (0 nothing, 1 all of it).
    fn blend(&mut self, x: usize, y: usize, color: Rgb, alpha: f32) {
        if alpha <= 0.0 {
            return;
        }
        let p = &mut self.px[y * self.w + x];
        let old = Rgb((*p >> 16) as u8, (*p >> 8) as u8, *p as u8);
        let c = mix(old, color, alpha.min(1.0));
        *p = (c.0 as u32) << 16 | (c.1 as u32) << 8 | c.2 as u32;
    }

    /// Runs `coverage` over the pixels of `area` (clipped) and paints where it is positive.
    /// `coverage` gets the centre of the pixel.
    fn cover(&mut self, area: Box, paint: Paint, coverage: impl Fn(f32, f32) -> f32) {
        let (x, y, w, h) = area;
        let x0 = x.floor().max(0.0) as usize;
        let y0 = y.floor().max(0.0) as usize;
        let x1 = ((x + w).ceil().max(0.0) as usize).min(self.w);
        let y1 = ((y + h).ceil().max(0.0) as usize).min(self.h);
        for py in y0..y1 {
            let cy = py as f32 + 0.5;
            let color = paint.at((cy - y) / h.max(1.0));
            for px in x0..x1 {
                self.blend(px, py, color, coverage(px as f32 + 0.5, cy));
            }
        }
    }

    /// A filled box with corners of radius `r`; `alpha` thins the whole shape.
    pub fn round_box(&mut self, b: Box, r: f32, paint: Paint, alpha: f32) {
        self.cover(b, paint, |x, y| {
            (0.5 - box_distance(b, r, x, y)).clamp(0.0, 1.0) * alpha
        });
    }

    /// The outline of a rounded box, `width` thick, inside its edge.
    pub fn round_outline(&mut self, b: Box, r: f32, width: f32, paint: Paint, alpha: f32) {
        self.cover(b, paint, |x, y| {
            let d = box_distance(b, r, x, y);
            ((0.5 - d).min(d + width + 0.5)).clamp(0.0, 1.0) * alpha
        });
    }

    /// A line from `a` to `b`, `2 * radius` thick, with round ends.
    pub fn line(&mut self, a: (f32, f32), b: (f32, f32), radius: f32, paint: Paint) {
        let area = (
            a.0.min(b.0) - radius - 1.0,
            a.1.min(b.1) - radius - 1.0,
            (a.0 - b.0).abs() + 2.0 * radius + 2.0,
            (a.1 - b.1).abs() + 2.0 * radius + 2.0,
        );
        self.cover(area, paint, |x, y| {
            (radius + 0.5 - segment_distance(a, b, x, y)).clamp(0.0, 1.0)
        });
    }

    /// A soft light around `center`: `strength` there, fading to nothing at `radius`.
    pub fn glow(&mut self, center: (f32, f32), radius: f32, color: Rgb, strength: f32) {
        let area = (
            center.0 - radius,
            center.1 - radius,
            2.0 * radius,
            2.0 * radius,
        );
        self.cover(area, Paint::Solid(color), |x, y| {
            let d = ((x - center.0).powi(2) + (y - center.1).powi(2)).sqrt() / radius;
            let t = (1.0 - d).clamp(0.0, 1.0);
            t * t * strength
        });
    }
}

pub const BACKGROUND: Rgb = Rgb(0x0B, 0x0C, 0x0F);
pub const PANEL: Rgb = Rgb(0x16, 0x18, 0x1D);
pub const HOVER: Rgb = Rgb(0x1F, 0x23, 0x2A);
pub const BORDER: Rgb = Rgb(0x2A, 0x2F, 0x38);
pub const TEXT: Rgb = Rgb(0xE6, 0xE8, 0xEC);
pub const MUTED: Rgb = Rgb(0x8B, 0x93, 0xA1);
pub const ACCENT: Rgb = Rgb(0xE8, 0x74, 0x3B);
pub const ACCENT_HOT: Rgb = Rgb(0xFF, 0xB0, 0x7A);
pub const ON_ACCENT: Rgb = Rgb(0x1A, 0x0D, 0x05);
pub const RED: Rgb = Rgb(0xE5, 0x64, 0x6E);
pub const GREEN: Rgb = Rgb(0x7F, 0xC2, 0x6B);

/// The Rusty mark (a prompt and its cursor, glowing, on a dark plate) in a square of side
/// `size` at `(x, y)`. The numbers are the ones of the logo, drawn on a 120 by 120 grid.
pub fn mark(c: &mut Canvas, x: f32, y: f32, size: f32) {
    let s = size / 120.0;
    let at = |px: f32, py: f32| (x + px * s, y + py * s);
    let plate = (x + 5.0 * s, y + 5.0 * s, 110.0 * s, 110.0 * s);
    c.glow(at(60.0, 70.0), 110.0 * s, ACCENT, 0.35);
    let dark = Paint::Down(Rgb(0x2B, 0x2F, 0x38), Rgb(0x0D, 0x0F, 0x13));
    c.round_box(plate, 28.0 * s, dark, 1.0);
    let edge = Paint::Down(ACCENT_HOT, ACCENT);
    c.round_outline(plate, 28.0 * s, (2.5 * s).max(1.0), edge, 0.7);
    c.glow(at(46.0, 60.0), 34.0 * s, Rgb(0xFF, 0x7A, 0x30), 0.5);
    c.glow(at(78.0, 76.0), 22.0 * s, Rgb(0xFF, 0x7A, 0x30), 0.5);
    let hot = Paint::Down(Rgb(0xFF, 0xE0, 0xC4), Rgb(0xD8, 0x5A, 0x20));
    c.line(at(33.0, 40.0), at(59.0, 60.0), 6.5 * s, hot);
    c.line(
        at(59.0, 60.0),
        at(33.0, 80.0),
        6.5 * s,
        Paint::Down(Rgb(0xFF, 0x8F, 0x4F), Rgb(0xC2, 0x4A, 0x17)),
    );
    let cursor = (x + 66.0 * s, y + 71.0 * s, 24.0 * s, 11.0 * s);
    c.round_box(
        cursor,
        3.5 * s,
        Paint::Down(Rgb(0xFF, 0xA7, 0x69), Rgb(0xD8, 0x5A, 0x20)),
        1.0,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn canvas(w: usize, h: usize, px: &mut Vec<u32>) -> Canvas<'_> {
        px.clear();
        px.resize(w * h, 0);
        Canvas { px, w, h }
    }

    #[test]
    fn a_round_box_fills_its_middle_and_leaves_its_corners() {
        let mut px = Vec::new();
        let mut c = canvas(40, 40, &mut px);
        c.round_box(
            (4.0, 4.0, 32.0, 32.0),
            10.0,
            Paint::Solid(Rgb(255, 255, 255)),
            1.0,
        );
        assert_eq!(c.px[20 * 40 + 20], 0x00FF_FFFF, "the middle is full");
        assert_eq!(c.px[4 * 40 + 4], 0, "the very corner is outside the curve");
        assert_eq!(c.px[2 * 40 + 20], 0, "outside the box nothing is painted");
        let edge = c.px[6 * 40 + 7] & 0xFF;
        assert!(edge > 0 && edge < 255, "the curve is smoothed, got {edge}");
    }

    #[test]
    fn shapes_are_clipped_to_the_canvas() {
        let mut px = Vec::new();
        let mut c = canvas(10, 10, &mut px);
        c.round_box(
            (-20.0, -20.0, 100.0, 100.0),
            8.0,
            Paint::Solid(Rgb(1, 2, 3)),
            1.0,
        );
        c.line((-5.0, 5.0), (50.0, 5.0), 3.0, Paint::Solid(Rgb(9, 9, 9)));
        c.glow((5.0, 5.0), 400.0, Rgb(255, 0, 0), 0.5);
        assert_eq!(c.px.len(), 100);
    }

    #[test]
    fn a_gradient_runs_from_the_top_colour_to_the_bottom_one() {
        let mut px = Vec::new();
        let mut c = canvas(10, 100, &mut px);
        c.round_box(
            (0.0, 0.0, 10.0, 100.0),
            0.0,
            Paint::Down(Rgb(0, 0, 0), Rgb(200, 0, 0)),
            1.0,
        );
        let red = |y: usize| (c.px[y * 10 + 5] >> 16) & 0xFF;
        assert!(red(2) < 10 && red(97) > 190 && red(50) > 90 && red(50) < 110);
    }

    #[test]
    fn the_mark_has_a_dark_plate_and_a_bright_prompt() {
        let mut px = Vec::new();
        let mut c = canvas(120, 120, &mut px);
        c.fill(BACKGROUND);
        mark(&mut c, 0.0, 0.0, 120.0);
        let at = |x: usize, y: usize| c.px[y * 120 + x];
        let red = |v: u32| (v >> 16) & 0xFF;
        assert!(red(at(59, 60)) > 200, "the tip of the prompt glows");
        assert!(red(at(78, 76)) > 200, "the cursor glows");
        assert!(red(at(100, 30)) < 0x40, "the plate is dark");
    }
}
