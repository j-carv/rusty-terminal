//! Geometry of the glyphs the terminal draws itself: box drawing (U+2500..U+257F), block
//! elements (U+2580..U+259F), Powerline separators (U+E0B0..U+E0BF), Braille patterns
//! (U+2800..U+28FF) and legacy-computing sextants (U+1FB00..U+1FB3B).
//!
//! Every shape is expressed in cell pixels (origin at the top-left corner of the cell), so
//! neighbouring cells line up exactly at any cell size. The module is pure: the platform layer
//! turns [`Shapes::rasterize`] output into filled rectangles.

/// A half-open pixel rectangle: `x0..x1` by `y0..y1`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

/// One filled primitive.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// Pixel-aligned rectangle.
    Rect(Rect),
    /// Simple polygon (any winding, even-odd fill); a pixel is filled when its centre is inside.
    Poly(Vec<(f32, f32)>),
}

/// The drawing of one glyph.
#[derive(Clone, Debug, PartialEq)]
pub struct Shapes {
    pub items: Vec<Shape>,
    /// 255 draws solid foreground; smaller values blend the foreground over the background
    /// (shade characters).
    pub alpha: u8,
}

const BOX: std::ops::RangeInclusive<u32> = 0x2500..=0x257F;
const BLOCK: std::ops::RangeInclusive<u32> = 0x2580..=0x259F;
const POWERLINE: std::ops::RangeInclusive<u32> = 0xE0B0..=0xE0BF;
const BRAILLE: std::ops::RangeInclusive<u32> = 0x2800..=0x28FF;
const SEXTANT: std::ops::RangeInclusive<u32> = 0x1FB00..=0x1FB3B;

/// Whether the terminal draws `ch` itself. The blank Braille pattern U+2800 is excluded on
/// purpose: it draws nothing, so the font's (empty) glyph is as good as ours.
pub fn builtin(ch: char) -> bool {
    let cp = ch as u32;
    BOX.contains(&cp)
        || BLOCK.contains(&cp)
        || POWERLINE.contains(&cp)
        || (BRAILLE.contains(&cp) && cp != 0x2800)
        || SEXTANT.contains(&cp)
}

/// Shapes of `ch` in a `cell_w` x `cell_h` cell with light lines `line_w` pixels thick.
/// Returns empty shapes for characters that are not [`builtin`].
pub fn shapes(ch: char, cell_w: i32, cell_h: i32, line_w: i32) -> Shapes {
    let g = Geo {
        w: cell_w.max(2),
        h: cell_h.max(2),
        t: line_w.max(1),
    };
    let cp = ch as u32;
    let mut s = Shapes {
        items: Vec::new(),
        alpha: 255,
    };
    if BOX.contains(&cp) {
        box_shapes(cp, g, &mut s);
    } else if BLOCK.contains(&cp) {
        block_shapes(cp, g, &mut s);
    } else if POWERLINE.contains(&cp) {
        powerline_shapes(cp, g, &mut s);
    } else if BRAILLE.contains(&cp) && cp != 0x2800 {
        braille_shapes(cp, g, &mut s);
    } else if SEXTANT.contains(&cp) {
        sextant_shapes(cp, g, &mut s);
    }
    s
}

#[derive(Clone, Copy)]
struct Geo {
    w: i32,
    h: i32,
    t: i32,
}

impl Shapes {
    /// Fills the shapes into rectangles (they may overlap) clipped to the `w` x `h` cell. Polygons are
    /// sampled at pixel centres (a sliver that would vanish still keeps one pixel).
    pub fn rasterize(&self, w: i32, h: i32) -> Vec<Rect> {
        let mut out: Vec<Rect> = Vec::new();
        for item in &self.items {
            match item {
                Shape::Rect(r) => {
                    let r = Rect {
                        x0: r.x0.max(0),
                        y0: r.y0.max(0),
                        x1: r.x1.min(w),
                        y1: r.y1.min(h),
                    };
                    if r.x0 < r.x1 && r.y0 < r.y1 {
                        out.push(r);
                    }
                }
                Shape::Poly(pts) => fill_poly(pts, w, h, &mut out),
            }
        }
        out
    }
}

/// Even-odd scanline fill; rows with identical spans are merged into taller rectangles.
fn fill_poly(pts: &[(f32, f32)], w: i32, h: i32, out: &mut Vec<Rect>) {
    let n = pts.len();
    if n < 3 {
        return;
    }
    let mut open: Vec<Rect> = Vec::new();
    let mut xs: Vec<f32> = Vec::new();
    for y in 0..h {
        let yc = y as f32 + 0.5;
        xs.clear();
        for i in 0..n {
            let (ax, ay) = pts[i];
            let (bx, by) = pts[(i + 1) % n];
            if (ay <= yc) != (by <= yc) {
                xs.push(ax + (yc - ay) * (bx - ax) / (by - ay));
            }
        }
        // Insertion sort: a scanline crosses a handful of edges, and the slice sorts would
        // each add several KiB of generic code to the binary.
        for i in 1..xs.len() {
            let mut j = i;
            while j > 0 && xs[j - 1].total_cmp(&xs[j]).is_gt() {
                xs.swap(j - 1, j);
                j -= 1;
            }
        }
        let mut spans: Vec<(i32, i32)> = Vec::new();
        for pair in xs.chunks_exact(2) {
            // Pixels whose centre lies in [start, end], both ends inclusive, so a shape and
            // its mirror image rasterize to mirrored pixels.
            let (mut a, mut b) = (
                (pair[0] - 0.5).ceil() as i32,
                (pair[1] - 0.5).floor() as i32 + 1,
            );
            if a >= b && pair[1] > pair[0] {
                // Keep slivers (tips of arrows) visible.
                a = ((pair[0] + pair[1]) * 0.5).floor() as i32;
                b = a + 1;
            }
            let (a, b) = (a.max(0), b.min(w));
            if a < b {
                spans.push((a, b));
            }
        }
        // Extend rectangles from the previous row where the span is identical.
        let mut next: Vec<Rect> = Vec::new();
        for (a, b) in spans {
            if let Some(pos) = open
                .iter()
                .position(|r| r.x0 == a && r.x1 == b && r.y1 == y)
            {
                let mut r = open.swap_remove(pos);
                r.y1 = y + 1;
                next.push(r);
            } else {
                next.push(Rect {
                    x0: a,
                    y0: y,
                    x1: b,
                    y1: y + 1,
                });
            }
        }
        out.append(&mut open);
        open = next;
    }
    out.append(&mut open);
}

fn rect(s: &mut Shapes, x0: i32, y0: i32, x1: i32, y1: i32) {
    if x0 < x1 && y0 < y1 {
        s.items.push(Shape::Rect(Rect { x0, y0, x1, y1 }));
    }
}

/// A band of thickness `t` along `a`-`b`, with both ends extended by `ext` pixels.
fn stroke(s: &mut Shapes, a: (f32, f32), b: (f32, f32), t: f32, ext: f32) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = (dx * dx + dy * dy).sqrt();
    let (ux, uy) = (dx / len, dy / len);
    let (nx, ny) = (-uy * t * 0.5, ux * t * 0.5);
    let a = (a.0 - ux * ext, a.1 - uy * ext);
    let b = (b.0 + ux * ext, b.1 + uy * ext);
    s.items.push(Shape::Poly(vec![
        (a.0 + nx, a.1 + ny),
        (b.0 + nx, b.1 + ny),
        (b.0 - nx, b.1 - ny),
        (a.0 - nx, a.1 - ny),
    ]));
}

// ---------------------------------------------------------------------------------------------
// Box drawing
// ---------------------------------------------------------------------------------------------

/// Arm styles, as the digits of the tables below.
const NONE: u8 = 0;
const LIGHT: u8 = 1;
const HEAVY: u8 = 2;
const DOUBLE: u8 = 3;

/// Arms (left, right, up, down) of U+250C..U+254B, one four-digit token per character.
const ARMS_250C: &str =
    "0101 0201 0102 0202  1001 2001 1002 2002  0110 0210 0120 0220  1010 2010 1020 2020 \
    0111 0211 0121 0112 0122 0221 0212 0222  1011 2011 1021 1012 1022 2021 2012 2022 \
    1101 2101 1201 2201 1102 2102 1202 2202  1110 2110 1210 2210 1120 2120 1220 2220 \
    1111 2111 1211 2211 1121 1112 1122 2121 1221 2112 1212 2221 2212 2122 1222 2222";
/// Arms of U+2550..U+256C.
const ARMS_2550: &str = "3300 0033  0301 0103 0303 3001 1003 3003  0310 0130 0330 3010 1030 3030 \
    0311 0133 0333 3011 1033 3033  3301 1103 3303 3310 1130 3330  3311 1133 3333";

fn arms_of(table: &str, index: usize) -> [u8; 4] {
    let tok = table
        .split_whitespace()
        .nth(index)
        .unwrap_or("0000")
        .as_bytes();
    [tok[0] - b'0', tok[1] - b'0', tok[2] - b'0', tok[3] - b'0']
}

/// Arm styles of a box-drawing character that is made of straight arms only.
fn box_arms(cp: u32) -> Option<[u8; 4]> {
    Some(match cp {
        0x2500 => [1, 1, 0, 0],
        0x2501 => [2, 2, 0, 0],
        0x2502 => [0, 0, 1, 1],
        0x2503 => [0, 0, 2, 2],
        0x250C..=0x254B => arms_of(ARMS_250C, (cp - 0x250C) as usize),
        0x2550..=0x256C => arms_of(ARMS_2550, (cp - 0x2550) as usize),
        0x2574 => [1, 0, 0, 0],
        0x2575 => [0, 0, 1, 0],
        0x2576 => [0, 1, 0, 0],
        0x2577 => [0, 0, 0, 1],
        0x2578 => [2, 0, 0, 0],
        0x2579 => [0, 0, 2, 0],
        0x257A => [0, 2, 0, 0],
        0x257B => [0, 0, 0, 2],
        0x257C => [1, 2, 0, 0],
        0x257D => [0, 0, 1, 2],
        0x257E => [2, 1, 0, 0],
        0x257F => [0, 0, 2, 1],
        _ => return None,
    })
}

fn box_shapes(cp: u32, g: Geo, s: &mut Shapes) {
    if let Some(arms) = box_arms(cp) {
        arm_rects(arms, g, s);
        return;
    }
    match cp {
        0x2504..=0x250B | 0x254C..=0x254F => dashed(cp, g, s),
        0x256D..=0x2570 => rounded(cp, g, s),
        0x2571..=0x2573 => {
            let (w, h, t) = (g.w as f32, g.h as f32, g.t as f32);
            if cp != 0x2572 {
                stroke(s, (w, 0.0), (0.0, h), t, t);
            }
            if cp != 0x2571 {
                stroke(s, (0.0, 0.0), (w, h), t, t);
            }
        }
        _ => {}
    }
}

/// Thickness in pixels of the arm style `style` (the span of the lines for a double).
fn span(style: u8, t: i32) -> i32 {
    match style {
        NONE => 0,
        LIGHT => t,
        HEAVY => 2 * t,
        _ => 3 * t,
    }
}

/// Rectangles of the four arms. The vertical arms are the horizontal algorithm transposed.
fn arm_rects([l, r, u, d]: [u8; 4], g: Geo, s: &mut Shapes) {
    let mut horiz = Vec::new();
    arms_horizontal([l, r, u, d], g.w, g.h, g.t, &mut horiz);
    for (x0, y0, x1, y1) in horiz {
        rect(s, x0, y0, x1, y1);
    }
    let mut vert = Vec::new();
    arms_horizontal([u, d, l, r], g.h, g.w, g.t, &mut vert);
    for (y0, x0, y1, x1) in vert {
        rect(s, x0, y0, x1, y1);
    }
}

/// Rectangles `(x0, y0, x1, y1)` of the left and right arms in a `w` x `h` cell; `up` and
/// `down` only tell where the arms end.
fn arms_horizontal(
    [l, r, up, down]: [u8; 4],
    w: i32,
    h: i32,
    t: i32,
    out: &mut Vec<(i32, i32, i32, i32)>,
) {
    // Band covered by the vertical arms (zero width when there are none).
    let vs = span(up, t).max(span(down, t));
    let vx0 = (w - vs) / 2;
    let vx1 = vx0 + vs;
    for (arm, left) in [(l, true), (r, false)] {
        if arm == NONE {
            continue;
        }
        // x range shared by every line of this arm, before the per-line adjustment.
        let (far, near) = if left { (0, vx1) } else { (w, vx0) };
        let hs = span(arm, t);
        let y0 = (h - hs) / 2;
        let mut put = |ya: i32, yb: i32, end: i32| {
            let (x0, x1) = if left { (far, end) } else { (end, far) };
            out.push((x0, ya, x1, yb));
        };
        if arm != DOUBLE {
            let end = if vs == 0 { w / 2 } else { near };
            put(y0, y0 + hs, end);
            continue;
        }
        // Double arm: two lines. Where a double vertical arm turns off from it, the line on
        // that side stops at the near vertical line; the other line runs on to the outer edge.
        let both = up == DOUBLE || down == DOUBLE;
        let (inner_up, inner_down) = (up == DOUBLE, down == DOUBLE);
        let stop = if left { vx0 + t } else { vx1 - t };
        let outer = if left { vx1 } else { vx0 };
        let mid = w / 2;
        let end_for = |side_has_arm: bool| {
            if vs == 0 {
                mid
            } else if both && side_has_arm {
                stop
            } else {
                outer
            }
        };
        put(y0, y0 + t, end_for(inner_up));
        put(y0 + 2 * t, y0 + 3 * t, end_for(inner_down));
    }
}

/// Dashed lines: 2, 3 or 4 dashes, light or heavy, horizontal or vertical. Half a gap is left at
/// each end of the cell, so dashes of neighbouring cells keep the rhythm.
fn dashed(cp: u32, g: Geo, s: &mut Shapes) {
    let (n, heavy, vertical) = match cp {
        0x2504..=0x2507 => (3, cp & 1 == 1, cp >= 0x2506),
        0x2508..=0x250B => (4, cp & 1 == 1, cp >= 0x250A),
        _ => (2, cp & 1 == 1, cp >= 0x254E),
    };
    let thick = if heavy { 2 * g.t } else { g.t };
    let (len, cross) = if vertical { (g.h, g.w) } else { (g.w, g.h) };
    let c0 = (cross - thick) / 2;
    let slot = len / n;
    let gap = (slot / 3).max(1);
    for i in 0..n {
        let a = len * i / n + gap / 2;
        let b = (len * (i + 1) / n - (gap - gap / 2)).max(a + 1);
        if vertical {
            rect(s, c0, a, c0 + thick, b);
        } else {
            rect(s, a, c0, b, c0 + thick);
        }
    }
}

/// Quarter ellipse bands for the rounded corners: they leave the cell edges exactly where the
/// straight light lines do.
fn rounded(cp: u32, g: Geo, s: &mut Shapes) {
    let t = g.t as f32;
    let cx = ((g.w - g.t) / 2) as f32 + t / 2.0;
    let cy = ((g.h - g.t) / 2) as f32 + t / 2.0;
    // Corner of the cell the arc is centred on: 256D down+right, 256E down+left, 256F up+left,
    // 2570 up+right.
    let (ox, oy) = match cp {
        0x256D => (g.w as f32, g.h as f32),
        0x256E => (0.0, g.h as f32),
        0x256F => (0.0, 0.0),
        _ => (g.w as f32, 0.0),
    };
    let sx = if ox > 0.0 { -1.0 } else { 1.0 };
    let sy = if oy > 0.0 { -1.0 } else { 1.0 };
    let (rx, ry) = ((ox - cx).abs(), (oy - cy).abs());
    let n = (g.w + g.h).clamp(16, 96) as usize;
    let at = |ex: f32, ey: f32, k: usize| {
        let a = std::f32::consts::FRAC_PI_2 * k as f32 / n as f32;
        (ox + sx * ex * a.cos(), oy + sy * ey * a.sin())
    };
    let mut pts: Vec<(f32, f32)> = (0..=n).map(|k| at(rx + t / 2.0, ry + t / 2.0, k)).collect();
    pts.extend((0..=n).rev().map(|k| at(rx - t / 2.0, ry - t / 2.0, k)));
    s.items.push(Shape::Poly(pts));
}

// ---------------------------------------------------------------------------------------------
// Block elements, sextants, Braille
// ---------------------------------------------------------------------------------------------

/// Position of the `k`/`n` fraction of `len`, rounded.
fn frac(len: i32, k: i32, n: i32) -> i32 {
    (len * k + n / 2) / n
}

fn block_shapes(cp: u32, g: Geo, s: &mut Shapes) {
    let (w, h) = (g.w, g.h);
    let (mx, my) = (frac(w, 1, 2), frac(h, 1, 2));
    match cp {
        0x2580 => rect(s, 0, 0, w, my),
        0x2581..=0x2588 => rect(s, 0, frac(h, 8 - (cp - 0x2580) as i32, 8), w, h),
        0x2589..=0x258F => rect(s, 0, 0, frac(w, (0x2590 - cp) as i32, 8), h),
        0x2590 => rect(s, mx, 0, w, h),
        0x2591..=0x2593 => {
            s.alpha = [64, 128, 192][(cp - 0x2591) as usize];
            rect(s, 0, 0, w, h);
        }
        0x2594 => rect(s, 0, 0, w, frac(h, 1, 8).max(1)),
        0x2595 => rect(s, w - frac(w, 1, 8).max(1), 0, w, h),
        _ => {
            // Quadrants: bit 0 upper left, 1 upper right, 2 lower left, 3 lower right.
            const Q: [u8; 10] = [
                0b0100, 0b1000, 0b0001, 0b1101, 0b1001, 0b0111, 0b1011, 0b0010, 0b0110, 0b1110,
            ];
            let q = Q[(cp - 0x2596) as usize];
            for (bit, (x0, x1, y0, y1)) in [
                (0, mx, 0, my),
                (mx, w, 0, my),
                (0, mx, my, h),
                (mx, w, my, h),
            ]
            .into_iter()
            .enumerate()
            {
                if q >> bit & 1 == 1 {
                    rect(s, x0, y0, x1, y1);
                }
            }
        }
    }
}

fn sextant_shapes(cp: u32, g: Geo, s: &mut Shapes) {
    // The 60 characters are the 2x3 patterns without the empty, left-half, right-half and full
    // ones, in bit order (bit 0 upper left ... bit 5 lower right).
    let mut p = cp - 0x1FB00 + 1;
    if p >= 21 {
        p += 1;
    }
    if p >= 42 {
        p += 1;
    }
    let mx = frac(g.w, 1, 2);
    for bit in 0..6 {
        if p >> bit & 1 == 1 {
            let (col, row) = (bit % 2, bit / 2);
            let (x0, x1) = if col == 0 { (0, mx) } else { (mx, g.w) };
            rect(s, x0, frac(g.h, row, 3), x1, frac(g.h, row + 1, 3));
        }
    }
}

fn braille_shapes(cp: u32, g: Geo, s: &mut Shapes) {
    let bits = cp - 0x2800;
    // Dot number (bit) at [column][row].
    const DOT: [[u32; 4]; 2] = [[0, 1, 2, 6], [3, 4, 5, 7]];
    let d = (g.w / 3).min(g.h / 6).max(1);
    for (col, rows) in DOT.iter().enumerate() {
        for (row, &bit) in rows.iter().enumerate() {
            if bits >> bit & 1 == 0 {
                continue;
            }
            let cx = g.w * (2 * col as i32 + 1) / 4;
            let cy = g.h * (2 * row as i32 + 1) / 8;
            let (x0, y0) = (cx - d / 2, cy - d / 2);
            if d < 3 {
                rect(s, x0, y0, x0 + d, y0 + d);
            } else {
                let (fx, fy, r) = (
                    x0 as f32 + d as f32 / 2.0,
                    y0 as f32 + d as f32 / 2.0,
                    d as f32 / 2.0,
                );
                let pts = (0..16)
                    .map(|k| {
                        let a = std::f32::consts::TAU * k as f32 / 16.0;
                        (fx + r * a.cos(), fy + r * a.sin())
                    })
                    .collect();
                s.items.push(Shape::Poly(pts));
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Powerline
// ---------------------------------------------------------------------------------------------

fn powerline_shapes(cp: u32, g: Geo, s: &mut Shapes) {
    let (w, h, t) = (g.w as f32, g.h as f32, g.t as f32);
    let poly = |s: &mut Shapes, p: &[(f32, f32)]| s.items.push(Shape::Poly(p.to_vec()));
    match cp {
        0xE0B0 => poly(s, &[(0.0, 0.0), (w, h / 2.0), (0.0, h)]),
        0xE0B2 => poly(s, &[(w, 0.0), (0.0, h / 2.0), (w, h)]),
        0xE0B1 | 0xE0B3 => {
            let (a, b, c) = if cp == 0xE0B1 {
                ((0.0, 0.0), (w, h / 2.0), (0.0, h))
            } else {
                ((w, 0.0), (0.0, h / 2.0), (w, h))
            };
            stroke(s, a, b, t, t);
            stroke(s, b, c, t, t);
        }
        0xE0B4..=0xE0B7 => round_separator(cp, g, s),
        0xE0B8 => poly(s, &[(0.0, 0.0), (0.0, h), (w, h)]),
        0xE0BA => poly(s, &[(w, 0.0), (w, h), (0.0, h)]),
        0xE0BC => poly(s, &[(0.0, 0.0), (w, 0.0), (0.0, h)]),
        0xE0BE => poly(s, &[(0.0, 0.0), (w, 0.0), (w, h)]),
        0xE0B9 | 0xE0BF => stroke(s, (0.0, 0.0), (w, h), t, t),
        _ => stroke(s, (w, 0.0), (0.0, h), t, t), // E0BB, E0BD
    }
}

/// Half ellipses on the left or right edge of the cell, solid or as an outline.
fn round_separator(cp: u32, g: Geo, s: &mut Shapes) {
    let (w, h, t) = (g.w as f32, g.h as f32, g.t as f32);
    let right = cp <= 0xE0B5;
    let n = (g.w + g.h).clamp(16, 96) as usize;
    let at = |rx: f32, ry: f32, k: usize| {
        let a = std::f32::consts::PI * k as f32 / n as f32;
        let x = rx * a.sin();
        (if right { x } else { w - x }, h / 2.0 - ry * a.cos())
    };
    let mut pts: Vec<(f32, f32)> = (0..=n).map(|k| at(w, h / 2.0, k)).collect();
    if cp == 0xE0B5 || cp == 0xE0B7 {
        pts.extend((0..=n).rev().map(|k| at(w - t, h / 2.0 - t, k)));
    }
    s.items.push(Shape::Poly(pts));
}

#[cfg(test)]
mod tests;
