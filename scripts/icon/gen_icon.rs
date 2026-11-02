//! Generates the Rusty icons (`res/rterm-rusted.ico` and `res/rterm-forged.ico`): an original "rust" mark (a metal plate with a `>_`
//! prompt in the Rusty Dark palette; no logo, letter or animal of any other product). Std only, no external tools. The output is committed, so builds never run it.
//!
//! ```text
//! rustc --edition 2021 -O scripts/icon/gen_icon.rs -o /tmp/gen_icon
//! /tmp/gen_icon <a|b|c> <out.ico> [preview.png] [sheet.png]
//! rustc --edition 2021 --test scripts/icon/gen_icon.rs -o /tmp/gen_icon_test && /tmp/gen_icon_test
//! ```
//!
//! Variants (committed: `a` = `res/rterm-rusted.ico`, the default, group 1; `b` = `res/rterm-forged.ico`, group 2):
//! - `a`: riveted oxidised plate: oxide-red to bright-rust gradient, bevelled edge, rust streaks,
//!   four rivets, warm off-white prompt with a drop shadow.
//! - `b`: forged iron: charred plate with a heat glow and cracks, glowing rust rim, prompt that
//!   looks white-hot with a bloom.
//! - `c`: minimal flat rust-orange with a bold dark cut-out prompt.
//!
//! Everything is analytic: signed distance fields in pixel units give one coverage value per
//! pixel (no supersampling). Texture is smooth value noise at low frequency (blotches and
//! streaks, never per-pixel noise) and is faded out below 48 px, where only the plate colour
//! and a bold prompt remain; the prompt geometry of the 16..32 px sizes is snapped to the pixel
//! grid so its strokes are crisp. Every size (16..48 px and 256 px) is stored as a PNG frame (8-bit
//! RGBA, straight alpha; PNG frames in `.ico` files are supported since Windows Vista and the
//! target is Windows 10 1809+). The IDAT uses adaptive row filters (small frames also try each
//! fixed filter and keep the smallest) and a deflate written here: cost-based optimal LZ77
//! parsing (a few refinement passes, in the spirit of zopfli) + one dynamic-Huffman block. That
//! is ~12% smaller than a greedy parse, and small frames as PNG are ~55% smaller than 32-bit
//! DIBs, which matters because both icons are embedded in rterm.exe. The tests decode every
//! frame back and compare it with the 32-bit DIB of the same pixels.

use std::env;
use std::fs;

const SIZES: [u32; 6] = [16, 20, 24, 32, 48, 256];

type V2 = (f32, f32);
type Rgb = [f32; 3];

fn hex(c: u32) -> Rgb {
    [
        (c >> 16 & 255) as f32,
        (c >> 8 & 255) as f32,
        (c & 255) as f32,
    ]
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn add(a: Rgb, b: Rgb, k: f32) -> Rgb {
    [a[0] + b[0] * k, a[1] + b[1] * k, a[2] + b[2] * k]
}

fn smooth(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Piecewise-linear colour ramp over `stops` = (position, colour), positions ascending.
fn ramp(stops: &[(f32, Rgb)], t: f32) -> Rgb {
    let t = t.clamp(stops[0].0, stops[stops.len() - 1].0);
    for w in stops.windows(2) {
        if t <= w[1].0 {
            return mix(w[0].1, w[1].1, (t - w[0].0) / (w[1].0 - w[0].0));
        }
    }
    stops[stops.len() - 1].1
}

// ---------------------------------------------------------------------------------------------
// Noise: smooth value noise on a hashed lattice

fn hash(ix: i32, iy: i32, seed: u32) -> f32 {
    let mut h = (ix as u32).wrapping_mul(0x9E37_79B1)
        ^ (iy as u32).wrapping_mul(0x85EB_CA6B)
        ^ seed.wrapping_mul(0xC2B2_AE35);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    (h & 0xFFFF) as f32 / 65535.0
}

fn vnoise(x: f32, y: f32, seed: u32) -> f32 {
    let (ix, iy) = (x.floor(), y.floor());
    let (fx, fy) = (x - ix, y - iy);
    let (sx, sy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
    let (ix, iy) = (ix as i32, iy as i32);
    let a = hash(ix, iy, seed);
    let b = hash(ix + 1, iy, seed);
    let c = hash(ix, iy + 1, seed);
    let d = hash(ix + 1, iy + 1, seed);
    (a + (b - a) * sx) + ((c + (d - c) * sx) - (a + (b - a) * sx)) * sy
}

/// Two octaves, 0..1, centred on 0.5.
fn fbm(x: f32, y: f32, seed: u32) -> f32 {
    vnoise(x, y, seed) * 0.65 + vnoise(x * 2.1 + 5.2, y * 2.1 + 1.3, seed + 1) * 0.35
}

// ---------------------------------------------------------------------------------------------
// Geometry (pixel units)

fn dist_segment(p: V2, a: V2, b: V2) -> f32 {
    let (px, py) = (p.0 - a.0, p.1 - a.1);
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t = ((px * dx + py * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    ((px - t * dx).powi(2) + (py - t * dy).powi(2)).sqrt()
}

/// The `>_` prompt: the chevron's two strokes and the underscore, as centre lines.
struct Prompt {
    segs: [(V2, V2); 3],
    radius: f32,
}

impl Prompt {
    fn new(size: u32) -> Prompt {
        let n = size as f32;
        let unit = [
            (0.265, 0.315),
            (0.495, 0.50),
            (0.265, 0.685),
            (0.555, 0.705),
            (0.775, 0.705),
        ];
        let mut pts = unit.map(|(x, y)| (x * n, y * n));
        let mut radius = 0.078 * n;
        if size <= 32 {
            // Whole-pixel stroke widths, centre lines on the grid that makes the edges crisp
            // (integers for even widths, half integers for odd ones).
            let w = match size {
                16 => 2.0,
                20 => 3.0,
                24 => 3.0,
                _ => 4.0,
            };
            radius = w / 2.0;
            let snap = |v: f32| {
                if w % 2.0 == 0.0 {
                    v.round()
                } else {
                    (v - 0.5).round() + 0.5
                }
            };
            pts = pts.map(|(x, y)| (snap(x), snap(y)));
            // Keep the chevron symmetric and the underscore level after snapping.
            pts[2].1 = 2.0 * pts[1].1 - pts[0].1;
            pts[4].1 = pts[3].1;
        }
        Prompt {
            segs: [(pts[0], pts[1]), (pts[1], pts[2]), (pts[3], pts[4])],
            radius,
        }
    }

    /// Signed distance to the stroked prompt (negative inside).
    fn sd(&self, p: V2) -> f32 {
        self.segs
            .iter()
            .map(|&(a, b)| dist_segment(p, a, b))
            .fold(f32::MAX, f32::min)
            - self.radius
    }
}

struct Plate {
    half: f32,
    radius: f32,
    centre: f32,
}

impl Plate {
    fn new(size: u32) -> Plate {
        let n = size as f32;
        let margin = if size <= 32 { 0.0 } else { n * 0.016 };
        Plate {
            half: n / 2.0 - margin,
            radius: n * 0.205,
            centre: n / 2.0,
        }
    }

    /// Signed distance (negative inside).
    fn sd(&self, p: V2) -> f32 {
        let (qx, qy) = (
            (p.0 - self.centre).abs() - self.half + self.radius,
            (p.1 - self.centre).abs() - self.half + self.radius,
        );
        (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - self.radius
    }

    /// Outward unit normal from a central difference.
    fn normal(&self, p: V2) -> V2 {
        let e = 0.5;
        let gx = self.sd((p.0 + e, p.1)) - self.sd((p.0 - e, p.1));
        let gy = self.sd((p.0, p.1 + e)) - self.sd((p.0, p.1 - e));
        let l = (gx * gx + gy * gy).sqrt().max(1e-6);
        (gx / l, gy / l)
    }
}

// ---------------------------------------------------------------------------------------------
// Variants

const DARK_OXIDE: u32 = 0x4A1A0C;
const BURNT: u32 = 0xB8461A;
const RUST: u32 = 0xE8743B;
const SHADOW: u32 = 0x2A0D05;
const LIGHT_L: V2 = (-0.62, -0.78);

/// Per-size drawing context shared by the variants.
struct Ctx {
    n: f32,
    /// Texture strength: 0 up to 32 px, 0.5 at 48 px, 1 at 256 px.
    tex: f32,
    plate: Plate,
    prompt: Prompt,
}

fn render(variant: char, size: u32) -> Vec<u8> {
    let tex = match size {
        0..=32 => 0.0,
        48 => 0.5,
        _ => 1.0,
    };
    let ctx = Ctx {
        n: size as f32,
        tex,
        plate: Plate::new(size),
        prompt: Prompt::new(size),
    };
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let p = (x as f32 + 0.5, y as f32 + 0.5);
            let d = ctx.plate.sd(p);
            let alpha = (0.5 - d).clamp(0.0, 1.0);
            let rgb = match variant {
                'a' => shade_a(&ctx, p, -d),
                'b' => shade_b(&ctx, p, -d),
                _ => shade_c(&ctx, p, -d),
            };
            out.extend(rgb.map(|c| c.clamp(0.0, 255.0).round() as u8));
            out.push((alpha * 255.0).round() as u8);
        }
    }
    out
}

fn coverage(sd: f32) -> f32 {
    (0.5 - sd).clamp(0.0, 1.0)
}

/// Bevel lighting of the plate edge: `inside` is the distance from the edge in px.
fn bevel(c: &Ctx, p: V2, inside: f32, color: Rgb, hi: Rgb, lo: Rgb, strength: f32) -> Rgb {
    let bw = (c.n * 0.04).max(1.0);
    let f = 1.0 - smooth(0.0, bw, inside);
    let nrm = c.plate.normal(p);
    let lit = nrm.0 * LIGHT_L.0 + nrm.1 * LIGHT_L.1;
    let mut out = mix(color, hi, strength * f * lit.max(0.0));
    out = mix(out, lo, strength * f * (-lit).max(0.0));
    out
}

/// A: riveted oxidised plate.
fn shade_a(c: &Ctx, p: V2, inside: f32) -> Rgb {
    let u = (p.0 / c.n, p.1 / c.n);
    let stops = [
        (0.0, hex(DARK_OXIDE)),
        (0.5, hex(BURNT)),
        (1.0, hex(RUST)),
        (1.18, hex(0xF6A06A)),
    ];
    // Light from the top-left: bright rust there, deep oxide bottom-right.
    let mut t = 0.18 + 0.78 * (1.0 - 0.5 * (u.0 + u.1));
    t += c.tex * (fbm(u.0 * 2.6, u.1 * 2.6, 11) - 0.5) * 0.85;
    // Drips: noise stretched along y, darkens in vertical streaks.
    t -= c.tex * 0.26 * smooth(0.52, 0.85, vnoise(u.0 * 13.0, u.1 * 1.7, 23));
    // Patina patches: slightly lighter, desaturated blotches.
    let patch = smooth(0.66, 0.82, vnoise(u.0 * 7.5 + 3.0, u.1 * 7.5, 37));
    t -= c.tex * 0.10 * patch;
    // The edges are the most corroded part.
    t -= 0.16 * (1.0 - smooth(0.0, c.n * 0.16, inside)) * (0.4 + 0.6 * c.tex);
    let mut rgb = ramp(&stops, t);
    rgb = mix(rgb, [150.0, 90.0, 60.0], c.tex * 0.35 * patch);
    // Soft sheen from the top-left light.
    let sheen = (-((u.0 - 0.22).powi(2) + (u.1 - 0.16).powi(2)).sqrt() / 0.38).exp();
    rgb = add(rgb, hex(0xFFB88A), 0.20 * sheen * (0.5 + 0.5 * c.tex));
    rgb = bevel(c, p, inside, rgb, hex(0xFFB27A), hex(SHADOW), 0.65);
    if c.tex > 0.0 {
        // Groove just inside the bevel and a thin dark outline at the very edge.
        let bw = (c.n * 0.04).max(1.0);
        let g = (-((inside - bw * 1.25) / (c.n * 0.004 + 0.6)).powi(2)).exp();
        rgb = mix(rgb, hex(SHADOW), 0.35 * g);
    }
    rgb = mix(rgb, hex(SHADOW), 0.45 * (1.0 - smooth(0.0, 1.1, inside)));
    if c.tex >= 0.5 {
        for (cx, cy) in [
            (0.152, 0.152),
            (0.848, 0.152),
            (0.152, 0.848),
            (0.848, 0.848),
        ] {
            rgb = rivet(c, p, (cx * c.n, cy * c.n), rgb);
        }
    }
    // Prompt: drop shadow, faint warm bloom, off-white fill.
    let (off, blur, k) = if c.n <= 32.0 {
        ((0.0, 1.0), 0.6, 0.5)
    } else {
        ((c.n * 0.012, c.n * 0.018), (c.n * 0.02).max(1.2), 0.62)
    };
    let sh = 1.0 - smooth(-blur * 0.6, blur, c.prompt.sd((p.0 - off.0, p.1 - off.1)));
    rgb = mix(rgb, hex(SHADOW), k * sh);
    let sd = c.prompt.sd(p);
    rgb = add(
        rgb,
        hex(0xFFB070),
        0.18 * (-sd.max(0.0) / (c.n * 0.03).max(1.5)).exp(),
    );
    let fill = mix(hex(0xFFF6EA), hex(0xFFDDBE), p.1 / c.n);
    mix(rgb, fill, coverage(sd))
}

/// One domed rivet centred at `c0` over `under`.
fn rivet(c: &Ctx, p: V2, c0: V2, under: Rgb) -> Rgb {
    let r = c.n * 0.034;
    let (dx, dy) = (p.0 - c0.0, p.1 - c0.1);
    let dist = (dx * dx + dy * dy).sqrt();
    let mut out = under;
    // Drop shadow towards the bottom-right.
    let sd_shadow = ((dx - r * 0.45).powi(2) + (dy - r * 0.6).powi(2)).sqrt() - r * 1.05;
    out = mix(
        out,
        hex(SHADOW),
        0.55 * (1.0 - smooth(-r * 0.2, r * 0.6, sd_shadow)),
    );
    let hl = (1.0 - ((dx + r * 0.35).powi(2) + (dy + r * 0.4).powi(2)).sqrt() / (r * 1.3))
        .clamp(0.0, 1.0);
    let dome = mix(hex(0x7A2B12), hex(0xF4AC7E), hl.powf(1.4));
    let ring = smooth(r * 0.7, r, dist);
    let dome = mix(dome, hex(SHADOW), 0.6 * ring);
    mix(out, dome, coverage(dist - r))
}

/// B: forged iron with a heat glow and a white-hot prompt.
fn shade_b(c: &Ctx, p: V2, inside: f32) -> Rgb {
    let u = (p.0 / c.n, p.1 / c.n);
    let mut rgb = mix(hex(0x3A1C12), hex(0x140A08), u.1);
    rgb = mix(
        rgb,
        rgb.map(|v| v * (0.78 + 0.5 * fbm(u.0 * 3.0, u.1 * 3.0, 5))),
        c.tex.max(0.4),
    );
    // Rust blooming on the iron: soft red-orange blotches, strongest towards the edges.
    let blotch = smooth(0.52, 0.78, fbm(u.0 * 3.4 + 2.0, u.1 * 3.4, 31));
    let edge = 1.0 - smooth(0.0, c.n * 0.22, inside);
    rgb = add(
        rgb,
        hex(BURNT),
        (0.17 * blotch * c.tex + 0.14 * edge * (0.5 + 0.5 * c.tex)) * 0.8,
    );
    // Heat rising from the bottom centre.
    let hd = ((u.0 - 0.5).powi(2) * 0.8 + (u.1 - 1.12).powi(2)).sqrt();
    let heat = (1.0 - hd / 0.85).clamp(0.0, 1.0).powi(2);
    rgb = add(rgb, hex(BURNT), 0.62 * heat);
    if c.tex > 0.0 {
        // Cracks: thin ridges of a warped noise, brighter near the heat.
        let wx = u.0 * 4.2 + 1.8 * (vnoise(u.0 * 3.0, u.1 * 3.0, 9) - 0.5);
        let wy = u.1 * 4.2 + 1.8 * (vnoise(u.0 * 3.0 + 7.0, u.1 * 3.0, 13) - 0.5);
        let ridge = 1.0 - (2.0 * vnoise(wx, wy, 17) - 1.0).abs();
        let crack = smooth(0.93, 0.99, ridge) * (1.3 * heat - 0.04).max(0.0) * c.tex;
        rgb = add(rgb, hex(0xE8541A), crack.min(1.0) * 0.9);
    }
    // Glowing rust rim, hotter at the bottom.
    let rw = (c.n * 0.045).max(1.4);
    let rim_heat = 0.30 + 0.70 * smooth(0.15, 1.0, u.1);
    let rim_col = mix(hex(0x7A2A10), hex(0xFF8A3D), rim_heat);
    let f = 1.0 - smooth(rw * 0.35, rw, inside);
    rgb = mix(rgb, rim_col, f * 0.95);
    rgb = mix(rgb, hex(SHADOW), 0.35 * (1.0 - smooth(0.0, 1.0, inside)));
    // Bloom first (additive), then the white-hot fill.
    let sd = c.prompt.sd(p);
    let small = c.n <= 24.0;
    let near = if small { 0.9 } else { (c.n * 0.032).max(1.3) };
    let g = (-sd.max(0.0) / near).exp();
    let g2 = (-sd.max(0.0) / (near * 3.2)).exp();
    let (k1, k2) = if small { (0.40, 0.10) } else { (0.62, 0.30) };
    rgb = add(rgb, hex(0xFF6A1E), k1 * g + k2 * g2);
    let fill = mix(hex(0xFFF3DA), hex(0xFFB866), smooth(0.35, 0.8, u.1));
    // Slightly darker core edge keeps the fill crisp against the bloom.
    mix(rgb, fill, coverage(sd))
}

/// C: minimal flat rust-orange, bold cut-out prompt.
fn shade_c(c: &Ctx, p: V2, inside: f32) -> Rgb {
    let u = p.1 / c.n;
    let mut rgb = mix(hex(0xF0834B), hex(0xD25D2A), u);
    // 1 px lit top-left edge and darker bottom-right edge (only where it is at least 1 px).
    let nrm = c.plate.normal(p);
    let lit = nrm.0 * LIGHT_L.0 + nrm.1 * LIGHT_L.1;
    let edge = 1.0 - smooth(0.0, 1.3, inside);
    rgb = mix(rgb, hex(0xFFB38A), 0.55 * edge * lit.max(0.0));
    rgb = mix(rgb, hex(0x8E3314), 0.55 * edge * (-lit).max(0.0));
    // Emboss: the cut-out catches light on its lower edge.
    let off = (c.n * 0.010).max(0.8);
    let hi = coverage(c.prompt.sd((p.0 - off * 0.7, p.1 - off)));
    rgb = mix(rgb, hex(0xFFC9A3), 0.6 * hi);
    mix(rgb, hex(0x16181D), coverage(c.prompt.sd(p)))
}

// ---------------------------------------------------------------------------------------------
// Preview sheet

fn blend(dst: &mut [u8], src: &[u8]) {
    let a = src[3] as f32 / 255.0;
    for i in 0..3 {
        dst[i] = (dst[i] as f32 * (1.0 - a) + src[i] as f32 * a).round() as u8;
    }
}

/// Rows: upscaled on dark, upscaled on light, then actual size on dark|light. 256 px cells.
fn sheet(variant: char) -> (u32, u32, Vec<u8>) {
    let (cell, rows) = (256u32, 3u32);
    let (w, h) = (cell * SIZES.len() as u32, cell * rows);
    let mut img = vec![255u8; (w * h * 4) as usize];
    let bgs = [[0x20u8, 0x20, 0x24], [0xF2, 0xF2, 0xF0]];
    for (ci, &s) in SIZES.iter().enumerate() {
        let px = render(variant, s);
        let scale = (cell / s).max(1);
        for row in 0..rows {
            for y in 0..cell {
                for x in 0..cell {
                    let bg = if row < 2 {
                        bgs[row as usize]
                    } else {
                        bgs[(x >= cell / 2) as usize]
                    };
                    let o = (((row * cell + y) * w + ci as u32 * cell + x) * 4) as usize;
                    img[o..o + 3].copy_from_slice(&bg);
                    img[o + 3] = 255;
                    if row == 2 && s > 128 {
                        continue;
                    }
                    let (sx, sy) = if row < 2 {
                        let side = s * scale;
                        let (ox, oy) = ((cell - side) / 2, (cell - side) / 2);
                        if x < ox || y < oy || x >= ox + side || y >= oy + side {
                            continue;
                        }
                        ((x - ox) / scale, (y - oy) / scale)
                    } else {
                        let (cx, cy) = (cell / 4 + (x >= cell / 2) as u32 * (cell / 2), cell / 2);
                        let (ox, oy) = (cx - s / 2, cy - s / 2);
                        if x < ox || y < oy || x >= ox + s || y >= oy + s {
                            continue;
                        }
                        (x - ox, y - oy)
                    };
                    let i = ((sy * s + sx) * 4) as usize;
                    let mut dst = [img[o], img[o + 1], img[o + 2]];
                    blend(&mut dst, &px[i..i + 4]);
                    img[o..o + 3].copy_from_slice(&dst);
                }
            }
        }
    }
    (w, h, img)
}

// ---------------------------------------------------------------------------------------------
// ICO container

fn le16(v: &mut Vec<u8>, x: u16) {
    v.extend_from_slice(&x.to_le_bytes());
}

fn le32(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&x.to_le_bytes());
}

/// A 32-bit ICO DIB: BITMAPINFOHEADER (height doubled), bottom-up BGRA, then a 1-bit AND mask
/// (all zero: transparency comes from the alpha channel). The committed icons store PNG frames
/// (see the module docs); this is the reference the tests compare them against.
#[cfg(test)]
fn dib(size: u32, rgba: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    le32(&mut v, 40);
    le32(&mut v, size);
    le32(&mut v, size * 2);
    le16(&mut v, 1);
    le16(&mut v, 32);
    for _ in 0..6 {
        le32(&mut v, 0);
    }
    for y in (0..size).rev() {
        for x in 0..size {
            let i = ((y * size + x) * 4) as usize;
            v.extend_from_slice(&[rgba[i + 2], rgba[i + 1], rgba[i], rgba[i + 3]]);
        }
    }
    let mask_row = size.div_ceil(32) * 4;
    v.resize(v.len() + (mask_row * size) as usize, 0);
    v
}

/// ICONDIR + ICONDIRENTRYs + image data. Width/height 256 is stored as 0.
fn ico(images: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let mut v = Vec::new();
    le16(&mut v, 0);
    le16(&mut v, 1);
    le16(&mut v, images.len() as u16);
    let mut offset = 6 + 16 * images.len() as u32;
    for (size, data) in images {
        let dim = if *size >= 256 { 0 } else { *size as u8 };
        v.extend_from_slice(&[dim, dim, 0, 0]);
        le16(&mut v, 1); // planes
        le16(&mut v, 32); // bit count
        le32(&mut v, data.len() as u32);
        le32(&mut v, offset);
        offset += data.len() as u32;
    }
    for (_, data) in images {
        v.extend_from_slice(data);
    }
    v
}

// ---------------------------------------------------------------------------------------------
// PNG

fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (!(crc & 1)).wrapping_add(1));
        }
    }
    !crc
}

pub(crate) fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &x in data {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

pub(crate) fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let mut body = kind.to_vec();
    body.extend_from_slice(data);
    out.extend_from_slice(&body);
    out.extend_from_slice(&crc32(&body).to_be_bytes());
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let (ia, ib, ic) = (a as i32, b as i32, c as i32);
    let p = ia + ib - ic;
    let (pa, pb, pc) = ((p - ia).abs(), (p - ib).abs(), (p - ic).abs());
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

/// Applies PNG filter `f` to `row` given the previous row (`bpp` bytes per pixel).
pub(crate) fn filter_row(f: u8, row: &[u8], prev: &[u8], bpp: usize) -> Vec<u8> {
    (0..row.len())
        .map(|i| {
            let a = if i >= bpp { row[i - bpp] } else { 0 };
            let b = prev[i];
            let c = if i >= bpp { prev[i - bpp] } else { 0 };
            let pred = match f {
                0 => 0,
                1 => a,
                2 => b,
                3 => ((a as u16 + b as u16) / 2) as u8,
                _ => paeth(a, b, c),
            };
            row[i].wrapping_sub(pred)
        })
        .collect()
}

/// Filtered scanlines of an RGBA image: `fixed` forces one filter type for every row, `None`
/// picks per row the filter with the smallest sum of absolute residuals.
fn filtered_rows(w: u32, rgba: &[u8], fixed: Option<u8>) -> Vec<u8> {
    let stride = (w * 4) as usize;
    let mut raw = Vec::with_capacity((stride + 1) * (rgba.len() / stride));
    let mut prev = vec![0u8; stride];
    for row in rgba.chunks(stride) {
        let (best_f, best) = (0u8..5)
            .filter(|f| fixed.is_none_or(|x| x == *f))
            .map(|f| (f, filter_row(f, row, &prev, 4)))
            .min_by_key(|(_, r)| {
                r.iter()
                    .map(|&b| (b as i8).unsigned_abs() as u32)
                    .sum::<u32>()
            })
            .expect("filters");
        raw.push(best_f);
        raw.extend_from_slice(&best);
        prev = row.to_vec();
    }
    raw
}

/// 8-bit RGBA PNG, no interlacing. Images up to 64 px try the adaptive choice and every fixed
/// filter and keep the smallest deflate; larger ones use the adaptive choice only (the others
/// measured worse, and the search is slow).
pub(crate) fn png(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
    let mut strategies: Vec<Option<u8>> = vec![None];
    if w <= 64 {
        strategies.extend((0..5).map(Some));
    }
    let (raw, z) = strategies
        .into_iter()
        .map(|f| {
            let raw = filtered_rows(w, rgba, f);
            let z = deflate(&raw);
            (raw, z)
        })
        .min_by_key(|(_, z)| z.len())
        .expect("strategies");
    let mut zlib = vec![0x78, 0xDA];
    zlib.extend(z);
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &zlib);
    chunk(&mut out, b"IEND", &[]);
    out
}

// ---------------------------------------------------------------------------------------------
// Deflate: optimal LZ77 parse + one dynamic-Huffman block

/// LSB-first bit writer as used by deflate.
struct Bits {
    out: Vec<u8>,
    acc: u32,
    n: u32,
}

impl Bits {
    fn put(&mut self, value: u32, count: u32) {
        self.acc |= value << self.n;
        self.n += count;
        while self.n >= 8 {
            self.out.push(self.acc as u8);
            self.acc >>= 8;
            self.n -= 8;
        }
    }

    /// Huffman codes go out most significant bit first.
    fn put_code(&mut self, code: u32, len: u32) {
        if len > 0 {
            self.put(code.reverse_bits() >> (32 - len), len);
        }
    }
}

const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEN_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];
const CL_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

#[derive(Clone, Copy)]
enum Token {
    Lit(u8),
    Match { len: u16, dist: u16 },
}

fn len_index(len: u16) -> usize {
    LEN_BASE.partition_point(|&b| b <= len) - 1
}

fn dist_index(dist: u16) -> usize {
    DIST_BASE.partition_point(|&b| b <= dist) - 1
}

const HASH_BITS: u32 = 15;
/// Candidates examined per position when searching for matches.
const CHAIN: usize = 2048;

fn hash3(data: &[u8], i: usize) -> usize {
    let v = (data[i] as u32) << 16 | (data[i + 1] as u32) << 8 | data[i + 2] as u32;
    (v.wrapping_mul(0x9E37_79B1) >> (32 - HASH_BITS)) as usize
}

/// For every position, the useful matches as `(length, distance)` with increasing length: each
/// entry is the nearest distance that reaches that length, so it covers all shorter lengths
/// down to the previous entry's length + 1 (and 3 for the first).
fn find_matches(data: &[u8]) -> Vec<Vec<(u16, u16)>> {
    let mut head = vec![usize::MAX; 1 << HASH_BITS];
    let mut prev = vec![usize::MAX; data.len()];
    let mut all = vec![Vec::new(); data.len()];
    for i in 0..data.len().saturating_sub(2) {
        let h = hash3(data, i);
        let max = (data.len() - i).min(258);
        let (mut cand, mut tries, mut best) = (head[h], CHAIN, 2usize);
        while cand != usize::MAX && i - cand <= 32768 && tries > 0 {
            let mut l = 0;
            while l < max && data[cand + l] == data[i + l] {
                l += 1;
            }
            if l > best {
                best = l;
                all[i].push((l as u16, (i - cand) as u16));
                if l == max {
                    break;
                }
            }
            cand = prev[cand];
            tries -= 1;
        }
        prev[i] = head[h];
        head[h] = i;
    }
    all
}

/// Bit costs of the literal/length and distance alphabets, from symbol counts (add-half
/// smoothing so symbols unseen so far stay available to the next pass).
struct Costs {
    lit: Vec<f32>,
    dist: Vec<f32>,
}

impl Costs {
    fn from_tokens(tokens: &[Token]) -> Costs {
        let mut lit = vec![0f32; 286];
        let mut dist = vec![0f32; 30];
        lit[256] = 1.0;
        for t in tokens {
            match *t {
                Token::Lit(b) => lit[b as usize] += 1.0,
                Token::Match { len, dist: d } => {
                    lit[257 + len_index(len)] += 1.0;
                    dist[dist_index(d)] += 1.0;
                }
            }
        }
        let bits = |counts: &mut Vec<f32>| {
            let total: f32 = counts.iter().map(|c| c + 0.5).sum();
            for c in counts.iter_mut() {
                *c = (total / (*c + 0.5)).log2();
            }
        };
        bits(&mut lit);
        bits(&mut dist);
        Costs { lit, dist }
    }
}

/// Cheapest parse for the given costs (shortest path over positions).
fn optimal_parse(data: &[u8], matches: &[Vec<(u16, u16)>], costs: &Costs) -> Vec<Token> {
    let n = data.len();
    let mut cost = vec![f32::INFINITY; n + 1];
    // Step taken to reach each position: (length, distance), length 1 = literal.
    let mut from = vec![(1u16, 0u16); n + 1];
    cost[0] = 0.0;
    for i in 0..n {
        let here = cost[i];
        let lit = here + costs.lit[data[i] as usize];
        if lit < cost[i + 1] {
            cost[i + 1] = lit;
            from[i + 1] = (1, 0);
        }
        let mut first = 3usize;
        for &(top, d) in &matches[i] {
            let dist_cost = here + costs.dist[dist_index(d)] + DIST_EXTRA[dist_index(d)] as f32;
            for len in first..=top as usize {
                let li = len_index(len as u16);
                let c = dist_cost + costs.lit[257 + li] + LEN_EXTRA[li] as f32;
                if c < cost[i + len] {
                    cost[i + len] = c;
                    from[i + len] = (len as u16, d);
                }
            }
            first = top as usize + 1;
        }
    }
    let mut tokens = Vec::new();
    let mut at = n;
    while at > 0 {
        let (len, d) = from[at];
        if len == 1 {
            tokens.push(Token::Lit(data[at - 1]));
            at -= 1;
        } else {
            tokens.push(Token::Match { len, dist: d });
            at -= len as usize;
        }
    }
    tokens.reverse();
    tokens
}

/// Greedy first parse, then repeated cost-based parses fed by the previous result's symbol
/// statistics; the smallest encoded block wins.
fn best_parse(data: &[u8]) -> Vec<Token> {
    let matches = find_matches(data);
    // Seed: take the longest match at every position, skipping what it covers.
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < data.len() {
        match matches[i].last() {
            Some(&(len, dist)) => {
                tokens.push(Token::Match { len, dist });
                i += len as usize;
            }
            None => {
                tokens.push(Token::Lit(data[i]));
                i += 1;
            }
        }
    }
    let mut best = encode_block(&tokens);
    let mut best_tokens = tokens.clone();
    for _ in 0..PASSES {
        tokens = optimal_parse(data, &matches, &Costs::from_tokens(&tokens));
        let block = encode_block(&tokens);
        if block.len() < best.len() {
            best = block;
            best_tokens = tokens.clone();
        }
    }
    best_tokens
}

const PASSES: usize = 12;

/// Huffman code lengths (at most `limit` bits) for `freq`. Always gives at least two symbols a
/// code so that every alphabet is a valid prefix code.
fn code_lengths(freq: &[u32], limit: usize) -> Vec<u8> {
    let mut f = freq.to_vec();
    let used = f.iter().filter(|&&x| x > 0).count();
    if used < 2 {
        let mut k = 0;
        while used + k < 2 {
            let idx = f.iter().position(|&x| x == 0).expect("free symbol");
            f[idx] = 1;
            k += 1;
        }
    }
    // Build the tree: nodes 0..n are leaves; merge the two lightest repeatedly.
    let mut syms: Vec<usize> = (0..f.len()).filter(|&i| f[i] > 0).collect();
    syms.sort_by_key(|&i| (f[i], i));
    let n = syms.len();
    let mut weight: Vec<u64> = syms.iter().map(|&i| f[i] as u64).collect();
    let mut parent = vec![usize::MAX; 2 * n];
    let (mut leaf, mut node) = (0usize, n);
    let pick = |weight: &Vec<u64>, leaf: &mut usize, node: &mut usize, total: usize| -> usize {
        let take_leaf = *leaf < n && (*node >= total || weight[*leaf] <= weight[*node]);
        if take_leaf {
            *leaf += 1;
            *leaf - 1
        } else {
            *node += 1;
            *node - 1
        }
    };
    let mut made = n;
    // Internal nodes are appended to `weight` in creation order, so the two queues stay sorted.
    for _ in 0..n - 1 {
        let a = pick(&weight, &mut leaf, &mut node, made);
        let b = pick(&weight, &mut leaf, &mut node, made);
        weight.push(weight[a] + weight[b]);
        parent[a] = made;
        parent[b] = made;
        made += 1;
    }
    let mut depth = vec![0usize; made];
    for i in (0..made - 1).rev() {
        depth[i] = depth[parent[i]] + 1;
    }
    let mut lens = vec![0u8; freq.len()];
    for (k, &sym) in syms.iter().enumerate() {
        lens[sym] = depth[k].min(limit) as u8;
    }
    if depth.iter().take(n).any(|&d| d > limit) {
        limit_lengths(&mut lens, &f, limit);
    }
    lens
}

/// Repairs clamped lengths so the Kraft sum is exactly 1 again: first lengthen the deepest codes
/// that still can grow until the code fits, then shorten the most frequent ones to fill the gap.
fn limit_lengths(lens: &mut [u8], freq: &[u32], limit: usize) {
    let full = 1u64 << limit;
    let weight = |l: u8| 1u64 << (limit - l as usize);
    let mut kraft: u64 = lens.iter().filter(|&&l| l > 0).map(|&l| weight(l)).sum();
    while kraft > full {
        let i = (0..lens.len())
            .filter(|&i| lens[i] > 0 && (lens[i] as usize) < limit)
            .max_by_key(|&i| (lens[i], std::cmp::Reverse(freq[i])))
            .expect("a code that can grow");
        kraft -= weight(lens[i]) / 2;
        lens[i] += 1;
    }
    loop {
        let gap = full - kraft;
        let best = (0..lens.len())
            .filter(|&i| lens[i] > 1 && weight(lens[i]) <= gap)
            .max_by_key(|&i| freq[i]);
        let Some(i) = best else { break };
        kraft += weight(lens[i]);
        lens[i] -= 1;
    }
}

/// Canonical codes for `lens` (RFC 1951 3.2.2).
fn canonical(lens: &[u8]) -> Vec<u32> {
    let mut bl_count = [0u32; 16];
    for &l in lens {
        bl_count[l as usize] += 1;
    }
    bl_count[0] = 0;
    let mut next = [0u32; 16];
    let mut code = 0;
    for bits in 1..16 {
        code = (code + bl_count[bits - 1]) << 1;
        next[bits] = code;
    }
    lens.iter()
        .map(|&l| {
            if l == 0 {
                return 0;
            }
            next[l as usize] += 1;
            next[l as usize] - 1
        })
        .collect()
}

/// Run-length tokens (symbol, extra bits value, extra bit count) for the code-length alphabet.
fn rle_lengths(lens: &[u8]) -> Vec<(usize, u32, u32)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < lens.len() {
        let v = lens[i];
        let mut run = 1;
        while i + run < lens.len() && lens[i + run] == v {
            run += 1;
        }
        let mut left = run;
        if v == 0 {
            while left >= 11 {
                let k = left.min(138);
                out.push((18, (k - 11) as u32, 7));
                left -= k;
            }
            if left >= 3 {
                out.push((17, (left - 3) as u32, 3));
                left = 0;
            }
        } else if left >= 4 {
            out.push((v as usize, 0, 0));
            left -= 1;
            while left >= 3 {
                let k = left.min(6);
                out.push((16, (k - 3) as u32, 2));
                left -= k;
            }
        }
        for _ in 0..left {
            out.push((v as usize, 0, 0));
        }
        i += run;
    }
    out
}

pub(crate) fn deflate(data: &[u8]) -> Vec<u8> {
    encode_block(&best_parse(data))
}

/// One final dynamic-Huffman block holding `tokens` (splitting into several blocks with their
/// own tables was tried and saved under 10 bytes).
fn encode_block(tokens: &[Token]) -> Vec<u8> {
    let mut bits = Bits {
        out: Vec::new(),
        acc: 0,
        n: 0,
    };
    write_block(&mut bits, tokens, true);
    bits.put(0, 7); // flush: pads the last byte with zeros
    bits.out
}

fn write_block(bits: &mut Bits, tokens: &[Token], last: bool) {
    let mut lit_freq = vec![0u32; 286];
    let mut dist_freq = vec![0u32; 30];
    lit_freq[256] = 1;
    for t in tokens {
        match *t {
            Token::Lit(b) => lit_freq[b as usize] += 1,
            Token::Match { len, dist } => {
                lit_freq[257 + len_index(len)] += 1;
                dist_freq[dist_index(dist)] += 1;
            }
        }
    }
    let lit_lens = code_lengths(&lit_freq, 15);
    let dist_lens = code_lengths(&dist_freq, 15);
    let lit_codes = canonical(&lit_lens);
    let dist_codes = canonical(&dist_lens);
    let hlit = lit_lens.iter().rposition(|&l| l > 0).unwrap().max(256) + 1;
    let hdist = dist_lens.iter().rposition(|&l| l > 0).unwrap().max(0) + 1;
    let mut all = lit_lens[..hlit].to_vec();
    all.extend_from_slice(&dist_lens[..hdist]);
    let rle = rle_lengths(&all);
    let mut cl_freq = vec![0u32; 19];
    for &(s, _, _) in &rle {
        cl_freq[s] += 1;
    }
    let cl_lens = code_lengths(&cl_freq, 7);
    let cl_codes = canonical(&cl_lens);
    let hclen = CL_ORDER
        .iter()
        .rposition(|&s| cl_lens[s] > 0)
        .unwrap()
        .max(3)
        + 1;

    bits.put(last as u32, 1); // BFINAL
    bits.put(2, 2); // BTYPE = dynamic Huffman
    bits.put((hlit - 257) as u32, 5);
    bits.put((hdist - 1) as u32, 5);
    bits.put((hclen - 4) as u32, 4);
    for &s in &CL_ORDER[..hclen] {
        bits.put(cl_lens[s] as u32, 3);
    }
    for &(s, extra, nbits) in &rle {
        bits.put_code(cl_codes[s], cl_lens[s] as u32);
        bits.put(extra, nbits);
    }
    for t in tokens {
        match *t {
            Token::Lit(b) => bits.put_code(lit_codes[b as usize], lit_lens[b as usize] as u32),
            Token::Match { len, dist } => {
                let li = len_index(len);
                bits.put_code(lit_codes[257 + li], lit_lens[257 + li] as u32);
                bits.put((len - LEN_BASE[li]) as u32, LEN_EXTRA[li] as u32);
                let di = dist_index(dist);
                bits.put_code(dist_codes[di], dist_lens[di] as u32);
                bits.put((dist - DIST_BASE[di]) as u32, DIST_EXTRA[di] as u32);
            }
        }
    }
    bits.put_code(lit_codes[256], lit_lens[256] as u32);
}

// ---------------------------------------------------------------------------------------------

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let variant = args
        .first()
        .and_then(|v| v.chars().next())
        .filter(|c| "abc".contains(*c));
    let (Some(variant), Some(out)) = (variant, args.get(1)) else {
        eprintln!("usage: gen_icon <a|b|c> <out.ico> [preview.png] [sheet.png]");
        std::process::exit(2);
    };
    let images: Vec<(u32, Vec<u8>)> = SIZES
        .iter()
        .map(|&s| {
            let rgba = render(variant, s);
            (s, png(s, s, &rgba))
        })
        .collect();
    fs::write(out, ico(&images)).expect("write ico");
    if let Some(p) = args.get(2) {
        fs::write(p, &images.last().expect("sizes").1).expect("write preview");
    }
    if let Some(p) = args.get(3) {
        let (w, h, px) = sheet(variant);
        fs::write(p, png(w, h, &px)).expect("write sheet");
    }
    let total: usize = images.iter().map(|i| i.1.len()).sum();
    println!(
        "variant {variant}: wrote {out}: {} images, {total} bytes of image data",
        images.len()
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksums_match_reference_values() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
    }

    #[test]
    fn ico_layout_is_consistent() {
        let images: Vec<(u32, Vec<u8>)> = [16u32, 32]
            .iter()
            .map(|&s| (s, png(s, s, &render('a', s))))
            .collect();
        let f = ico(&images);
        assert_eq!(&f[..6], &[0, 0, 1, 0, 2, 0]);
        let off = u32::from_le_bytes(f[6 + 16 + 12..6 + 16 + 16].try_into().unwrap()) as usize;
        let len = u32::from_le_bytes(f[6 + 16 + 8..6 + 16 + 12].try_into().unwrap()) as usize;
        assert_eq!(off + len, f.len());
        assert_eq!(&f[off + 1..off + 4], b"PNG");
    }

    #[test]
    fn every_variant_has_transparent_corners_and_opaque_centre() {
        for v in ['a', 'b', 'c'] {
            for s in SIZES {
                let px = render(v, s);
                assert_eq!(px[3], 0, "{v} {s} corner");
                let c = (((s / 2) * s + s / 2) * 4 + 3) as usize;
                assert_eq!(px[c], 255, "{v} {s} centre");
            }
        }
    }

    #[test]
    fn huffman_lengths_form_a_complete_prefix_code() {
        let mut freq = vec![0u32; 40];
        for (i, f) in freq.iter_mut().enumerate() {
            *f = 1 << (i % 20); // wide range forces the 15-bit limit repair
        }
        let lens = code_lengths(&freq, 15);
        assert!(lens.iter().all(|&l| l <= 15 && l > 0));
        let kraft: f64 = lens.iter().map(|&l| 0.5f64.powi(l as i32)).sum();
        assert!((kraft - 1.0).abs() < 1e-9, "kraft sum {kraft}");
    }

    /// Minimal inflate for the dynamic-Huffman blocks `deflate` writes (test-only).
    fn inflate(z: &[u8]) -> Vec<u8> {
        struct R<'a>(&'a [u8], usize);
        impl R<'_> {
            fn bit(&mut self) -> u32 {
                let b = (self.0[self.1 / 8] >> (self.1 % 8)) & 1;
                self.1 += 1;
                b as u32
            }
            fn bits(&mut self, n: u32) -> u32 {
                (0..n).map(|i| self.bit() << i).sum()
            }
            fn sym(&mut self, lens: &[u8]) -> usize {
                let codes = canonical(lens);
                let (mut code, mut len) = (0u32, 0u8);
                loop {
                    code = code << 1 | self.bit();
                    len += 1;
                    if let Some(i) = (0..lens.len()).find(|&i| lens[i] == len && codes[i] == code) {
                        return i;
                    }
                    assert!(len < 16, "bad code");
                }
            }
        }
        let mut r = R(z, 0);
        let mut out = Vec::new();
        loop {
            let last = r.bit();
            assert_eq!(r.bits(2), 2, "dynamic blocks only");
            let hlit = r.bits(5) as usize + 257;
            let hdist = r.bits(5) as usize + 1;
            let hclen = r.bits(4) as usize + 4;
            let mut cl = [0u8; 19];
            for &s in &CL_ORDER[..hclen] {
                cl[s] = r.bits(3) as u8;
            }
            let mut lens: Vec<u8> = Vec::new();
            while lens.len() < hlit + hdist {
                match r.sym(&cl) {
                    s @ 0..=15 => lens.push(s as u8),
                    16 => {
                        let (v, n) = (*lens.last().unwrap(), 3 + r.bits(2));
                        lens.extend((0..n).map(|_| v));
                    }
                    17 => lens.extend((0..3 + r.bits(3)).map(|_| 0)),
                    _ => lens.extend((0..11 + r.bits(7)).map(|_| 0)),
                }
            }
            let (lit, dist) = lens.split_at(hlit);
            loop {
                let s = r.sym(lit);
                if s < 256 {
                    out.push(s as u8);
                } else if s == 256 {
                    break;
                } else {
                    let li = s - 257;
                    let len = LEN_BASE[li] as usize + r.bits(LEN_EXTRA[li] as u32) as usize;
                    let di = r.sym(dist);
                    let d = DIST_BASE[di] as usize + r.bits(DIST_EXTRA[di] as u32) as usize;
                    for _ in 0..len {
                        out.push(out[out.len() - d]);
                    }
                }
            }
            if last == 1 {
                return out;
            }
        }
    }

    #[test]
    fn deflate_round_trips_text_with_long_and_overlapping_matches() {
        let mut data = Vec::new();
        for i in 0..300u32 {
            data.extend_from_slice(format!("row {} ", i % 37).as_bytes());
            data.extend(std::iter::repeat(b'z').take((i % 90) as usize));
        }
        data.extend((0..1000u32).map(|i| (i.wrapping_mul(2654435761) >> 24) as u8));
        assert_eq!(inflate(&deflate(&data)), data);
        assert_eq!(inflate(&deflate(b"a")), b"a");
        assert_eq!(inflate(&deflate(&[7u8; 1000])), vec![7u8; 1000]);
        assert!(deflate(&data).len() < data.len() / 3);
    }

    #[test]
    fn png_idat_decodes_to_the_filtered_rows() {
        let px = render('a', 48);
        let image = png(48, 48, &px);
        // IDAT is the chunk after the 8-byte signature and the 25-byte IHDR.
        let len = u32::from_be_bytes(image[33..37].try_into().unwrap()) as usize;
        assert_eq!(&image[37..41], b"IDAT");
        let z = &image[41..41 + len];
        let raw = inflate(&z[2..z.len() - 4]);
        assert_eq!(raw.len(), (48 * 4 + 1) * 48);
        assert_eq!(adler32(&raw).to_be_bytes(), z[z.len() - 4..]);
    }

    /// Decodes an 8-bit RGBA PNG made by `png` (one IDAT, no interlacing) back to pixels.
    fn decode_png(image: &[u8]) -> (u32, Vec<u8>) {
        assert_eq!(
            &image[..8],
            &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]
        );
        let w = u32::from_be_bytes(image[16..20].try_into().unwrap());
        let h = u32::from_be_bytes(image[20..24].try_into().unwrap());
        assert_eq!(&image[24..29], &[8, 6, 0, 0, 0], "8-bit RGBA, no interlace");
        let len = u32::from_be_bytes(image[33..37].try_into().unwrap()) as usize;
        let z = &image[41..41 + len];
        assert_eq!(&image[37..41], b"IDAT");
        assert_eq!(&image[41 + len + 8..41 + len + 12], b"IEND");
        let raw = inflate(&z[2..z.len() - 4]);
        let stride = (w * 4) as usize;
        let mut px: Vec<u8> = Vec::new();
        for y in 0..h as usize {
            let row = &raw[y * (stride + 1)..(y + 1) * (stride + 1)];
            let prev = if y == 0 {
                vec![0u8; stride]
            } else {
                px[(y - 1) * stride..y * stride].to_vec()
            };
            let mut out = vec![0u8; stride];
            for i in 0..stride {
                let a = if i >= 4 { out[i - 4] } else { 0 };
                let c = if i >= 4 { prev[i - 4] } else { 0 };
                let pred = match row[0] {
                    0 => 0,
                    1 => a,
                    2 => prev[i],
                    3 => ((a as u16 + prev[i] as u16) / 2) as u8,
                    _ => paeth(a, prev[i], c),
                };
                out[i] = row[1 + i].wrapping_add(pred);
            }
            px.extend_from_slice(&out);
        }
        (w, px)
    }

    /// Every PNG frame decodes to exactly the pixels the 32-bit DIB of the same size carries
    /// (BGRA, bottom-up), for both committed variants.
    #[test]
    fn png_frames_decode_to_the_pixels_of_the_dib_frames() {
        for v in ['a', 'b'] {
            for s in SIZES {
                let rgba = render(v, s);
                let (w, px) = decode_png(&png(s, s, &rgba));
                assert_eq!(w, s);
                assert_eq!(px, rgba, "variant {v} size {s}");
                let d = dib(s, &rgba);
                for y in 0..s as usize {
                    for x in 0..s as usize {
                        let at = 40 + ((s as usize - 1 - y) * s as usize + x) * 4;
                        let i = (y * s as usize + x) * 4;
                        assert_eq!(
                            [d[at + 2], d[at + 1], d[at], d[at + 3]],
                            px[i..i + 4],
                            "variant {v} size {s} pixel ({x}, {y})"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn prompt_is_centred_at_every_size() {
        for s in SIZES {
            let p = Prompt::new(s);
            let left = p.segs[0].0 .0 - p.radius;
            let right = p.segs[2].1 .0 + p.radius;
            let centre = (left + right) / 2.0 / s as f32;
            assert!((centre - 0.5).abs() < 0.05, "size {s}: centre {centre}");
        }
    }
}
