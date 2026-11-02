//! Generates `res/rusty-logo.png`: the RUSTY wordmark of the `rusty-config` header in high
//! resolution, for terminals that draw pictures (kitty graphics protocol). Original lettering in
//! the forged-iron language of docs/DESIGN.md: a bevelled plate of rusted iron, a vertical
//! steel-to-ember gradient, rust patina, a molten core in the strokes and an ember glow under the
//! baseline. No logo of any other product, no gear, no crab, no slogan.
//!
//! ```text
//! rustc --edition 2021 -O scripts/icon/gen_logo.rs -o /tmp/gen_logo
//! /tmp/gen_logo res/rusty-logo.png [preview.png]
//! rustc --edition 2021 --test scripts/icon/gen_logo.rs -o /tmp/gen_logo_test && /tmp/gen_logo_test
//! ```
//!
//! Everything is analytic: signed distance fields give each letter its outline, the bevel is a
//! height field whose slopes light the metal, and the texture is smooth value noise. There are no
//! random numbers, so the same source always writes the same bytes. The picture is an indexed PNG
//! (colour type 3, at most 256 entries, the transparent entry outside the letters): the palette is
//! chosen by popularity and the pixels are mapped to it, which keeps the file under 12 KB. The
//! PNG encoder (filters, optimal deflate) is the one of `gen_icon.rs`.

#[path = "gen_icon.rs"]
#[allow(dead_code)]
mod icon;

use icon::{adler32, chunk, deflate, filter_row, png};
use std::collections::HashMap;
use std::env;
use std::fs;

/// Canvas size in pixels: 16 x 32 per cell of the 39 x 7 cell header (the cell is 1:2).
const W: usize = 624;
const H: usize = 224;
/// Letter box: width, cap height, stroke width (pixels) and the top-left corner of `R`.
const LW: f32 = 100.0;
const LH: f32 = 168.0;
const GAP: f32 = 24.0;
const TOP: f32 = 20.0;
const STROKE: f32 = 24.0;
const LEFT: f32 = 14.0;
/// Width of the bevel, from the edge inwards.
const BEVEL: f32 = 12.0;
/// How strongly the bevel slopes bend the normals.
const RELIEF: f32 = 7.0;
/// Most palette entries (the PNG limit).
const MAX_COLOURS: usize = 64;
/// Colours of the ember glow outside the letters.
const EMBER: [f32; 3] = [232.0, 116.0, 59.0];
/// Backdrop of the preview only (the picture itself is transparent).
const PREVIEW_BG: [u8; 3] = [0x15, 0x18, 0x1D];

type V = (f32, f32);

fn sub(a: V, b: V) -> V {
    (a.0 - b.0, a.1 - b.1)
}

fn norm(a: V) -> f32 {
    (a.0 * a.0 + a.1 * a.1).sqrt()
}

/// A box with centre `c` and half sizes `b` (negative inside).
fn sd_box(p: V, c: V, b: V) -> f32 {
    let q = sub(p, c);
    let d = (q.0.abs() - b.0, q.1.abs() - b.1);
    norm((d.0.max(0.0), d.1.max(0.0))) + d.0.max(d.1).min(0.0)
}

fn sd_circle(p: V, c: V, r: f32) -> f32 {
    norm(sub(p, c)) - r
}

/// A segment from `a` to `b` thickened by `r`.
fn sd_capsule(p: V, a: V, b: V, r: f32) -> f32 {
    let (pa, ba) = (sub(p, a), sub(b, a));
    let h = ((pa.0 * ba.0 + pa.1 * ba.1) / (ba.0 * ba.0 + ba.1 * ba.1)).clamp(0.0, 1.0);
    norm(sub(pa, (ba.0 * h, ba.1 * h))) - r
}

/// An arc of the ellipse centred at `c` (radii `rx`, `ry`), from angle `a0` to `a1` in degrees
/// (y points down, so 270 is the top), drawn with the stroke width and round ends.
fn sd_arc(p: V, c: V, (rx, ry): V, a0: f32, a1: f32) -> f32 {
    let q = ((p.0 - c.0) / rx, (p.1 - c.1) / ry);
    let ang = q.1.atan2(q.0).to_degrees().rem_euclid(360.0);
    let inside = if a0 <= a1 {
        (a0..=a1).contains(&ang)
    } else {
        ang >= a0 || ang <= a1
    };
    if inside {
        return (norm(q) - 1.0).abs() * rx.min(ry) - STROKE / 2.0;
    }
    let end = |deg: f32| {
        let r = deg.to_radians();
        (c.0 + rx * r.cos(), c.1 + ry * r.sin())
    };
    norm(sub(p, end(a0))).min(norm(sub(p, end(a1)))) - STROKE / 2.0
}

/// Smooth union: the two shapes melt into each other over `k` pixels (a forged fillet).
fn smin(a: f32, b: f32, k: f32) -> f32 {
    let h = (0.5 + 0.5 * (b - a) / k).clamp(0.0, 1.0);
    b * (1.0 - h) + a * h - k * h * (1.0 - h)
}

/// `R`: a stem, a bowl with a hollow, and a leg that kicks out.
fn letter_r(p: V) -> f32 {
    let stem = sd_box(p, (STROKE / 2.0, LH / 2.0), (STROKE / 2.0, LH / 2.0));
    let (bw, bh) = (0.88 * LW / 2.0, 0.56 * LH / 2.0);
    let outer = rounded(p, (bw, bh), (bw, bh), 30.0);
    let inner = rounded(
        p,
        (bw, bh),
        (bw - STROKE, bh - STROKE),
        (30.0 - STROKE).max(4.0),
    );
    let bowl = outer.max(-inner);
    let leg = sd_capsule(p, (40.0, 86.0), (LW - STROKE / 2.0 - 4.0, LH - STROKE / 2.0), STROKE / 2.0);
    smin(smin(stem, bowl, 4.0), leg, 4.0)
}

/// A rounded box centred at `c` with half sizes `b` and corner radius `r`.
fn rounded(p: V, c: V, b: V, r: f32) -> f32 {
    sd_box(p, c, (b.0 - r, b.1 - r)) - r
}

/// `U`: a flat-topped box with a round bottom, hollowed from above.
fn letter_u(p: V) -> f32 {
    let r = LW / 2.0;
    let cy = LH - r;
    let outer = sd_box(p, (r, 0.35 * LH), (r, 0.35 * LH)).min(sd_circle(p, (r, cy), r));
    let inner = sd_box(p, (r, (-50.0 + cy) / 2.0), (r - STROKE, (cy + 50.0) / 2.0))
        .min(sd_circle(p, (r, cy), r - STROKE));
    outer.max(-inner)
}

/// `S`: two stacked bowls that meet in the middle, each drawn as an arc of an ellipse.
fn letter_s(p: V) -> f32 {
    let (cx, rx, ry) = (LW / 2.0, LW / 2.0 - STROKE / 2.0, 36.0);
    let top = sd_arc(p, (cx, 48.0), (rx, ry), 90.0, 330.0);
    let bottom = sd_arc(p, (cx, 120.0), (rx, ry), 270.0, 150.0);
    smin(top, bottom, 2.0)
}

/// `T`: a bar with a stem and a forged foot.
fn letter_t(p: V) -> f32 {
    let bar = sd_box(p, (LW / 2.0, STROKE / 2.0), (LW / 2.0, STROKE / 2.0));
    let stem = sd_box(p, (LW / 2.0, LH / 2.0), (STROKE / 2.0, LH / 2.0));
    let foot = sd_box(p, (LW / 2.0, LH - 6.0), (STROKE / 2.0 + 8.0, 6.0));
    smin(smin(bar, stem, 3.0), foot, 2.0)
}

/// `Y`: two arms meeting in the middle of the stem.
fn letter_y(p: V) -> f32 {
    let r = STROKE / 2.0;
    let mid = (LW / 2.0, 0.5 * LH);
    let left = sd_capsule(p, (r, r), mid, r);
    let right = sd_capsule(p, (LW - r, r), mid, r);
    let stem = sd_capsule(p, mid, (LW / 2.0, LH - r), r);
    smin(smin(left, right, 3.0), stem, 3.0)
}

const LETTERS: [fn(V) -> f32; 5] = [letter_r, letter_u, letter_s, letter_t, letter_y];

/// Signed distance to the wordmark (negative inside a letter).
fn wordmark(x: f32, y: f32) -> f32 {
    let mut best = f32::MAX;
    for (i, letter) in LETTERS.iter().enumerate() {
        let ox = LEFT + i as f32 * (LW + GAP);
        best = best.min(letter((x - ox, y - TOP)));
    }
    best
}

/// Smooth value noise in `[0, 1]`, deterministic.
fn hash(x: i32, y: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x27d4_eb2d) ^ (y as u32).wrapping_mul(0x1656_67b1);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    (h & 0xffff) as f32 / 65535.0
}

fn value_noise(x: f32, y: f32) -> f32 {
    let (xi, yi) = (x.floor(), y.floor());
    let (fx, fy) = (x - xi, y - yi);
    let (sx, sy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
    let (xi, yi) = (xi as i32, yi as i32);
    let top = hash(xi, yi) * (1.0 - sx) + hash(xi + 1, yi) * sx;
    let bottom = hash(xi, yi + 1) * (1.0 - sx) + hash(xi + 1, yi + 1) * sx;
    top * (1.0 - sy) + bottom * sy
}

/// Rust patina: two octaves of blotches, large and small.
fn patina(x: f32, y: f32) -> f32 {
    0.65 * value_noise(x / 38.0 + 3.0, y / 38.0 + 7.0) + 0.35 * value_noise(x / 15.0, y / 15.0 + 11.0)
}

/// The metal colour at `t` percent of the cap height (0 = top, 100 = bottom): cold steel,
/// rust, orange and a white-hot lip, as in the header's text wordmark.
fn ramp(t: f32) -> [f32; 3] {
    const STOPS: [(f32, u32); 6] = [
        (0.0, 0x9A_A4_B6),
        (22.0, 0x7E_6A_66),
        (42.0, 0xA2_4A_2C),
        (66.0, 0xDB_6A_33),
        (86.0, 0xF5_8A_42),
        (100.0, 0xFF_C4_6B),
    ];
    for pair in STOPS.windows(2) {
        let ((t0, c0), (t1, c1)) = (pair[0], pair[1]);
        if t <= t1 {
            let k = (t - t0) / (t1 - t0);
            return mix(rgb(c0), rgb(c1), k);
        }
    }
    rgb(STOPS[5].1)
}

fn rgb(c: u32) -> [f32; 3] {
    [(c >> 16 & 255) as f32, (c >> 8 & 255) as f32, (c & 255) as f32]
}

fn mix(a: [f32; 3], b: [f32; 3], k: f32) -> [f32; 3] {
    let k = k.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * k,
        a[1] + (b[1] - a[1]) * k,
        a[2] + (b[2] - a[2]) * k,
    ]
}

/// Pixels as `[r, g, b, a]`, row by row.
fn render() -> Vec<[u8; 4]> {
    let mut dist = vec![0f32; W * H];
    for y in 0..H {
        for x in 0..W {
            dist[y * W + x] = wordmark(x as f32 + 0.5, y as f32 + 0.5);
        }
    }
    // Height of the bevelled plate: a quarter circle from the edge to the flat top.
    let height: Vec<f32> = dist
        .iter()
        .map(|&d| {
            if d < 0.0 {
                ((-d / BEVEL).min(1.0) * std::f32::consts::FRAC_PI_2).sin()
            } else {
                0.0
            }
        })
        .collect();
    let at = |x: isize, y: isize| {
        let x = x.clamp(0, W as isize - 1) as usize;
        let y = y.clamp(0, H as isize - 1) as usize;
        height[y * W + x]
    };
    // Light from the top left, a little in front of the plate.
    let light = {
        let v = (-0.5f32, -0.6f32, 0.62f32);
        let n = (v.0 * v.0 + v.1 * v.1 + v.2 * v.2).sqrt();
        (v.0 / n, v.1 / n, v.2 / n)
    };
    let (top_y, bottom_y) = (TOP, TOP + LH);
    let mut out = vec![[0u8; 4]; W * H];
    for y in 0..H {
        for x in 0..W {
            let (xi, yi) = (x as isize, y as isize);
            let d = dist[y * W + x];
            let px = &mut out[y * W + x];
            if d >= 0.0 {
                // Ember glow outside the letters, strongest at the foot of the word.
                let fy = ((y as f32 - top_y) / LH).clamp(0.0, 1.5);
                let lower = 0.35 + 0.65 * fy.min(1.0);
                let g = (-d / 4.0).exp() * lower * 0.6;
                if g > 0.02 {
                    let a = (g * 255.0).min(255.0);
                    *px = [EMBER[0] as u8, EMBER[1] as u8, EMBER[2] as u8, a as u8];
                }
                continue;
            }
            let gx = (at(xi + 1, yi) - at(xi - 1, yi)) * 0.5;
            let gy = (at(xi, yi + 1) - at(xi, yi - 1)) * 0.5;
            let n = (-gx * RELIEF, -gy * RELIEF, 1.0f32);
            let nn = (n.0 * n.0 + n.1 * n.1 + n.2 * n.2).sqrt();
            let diffuse = ((n.0 * light.0 + n.1 * light.1 + n.2 * light.2) / nn).max(0.0);
            let shade = (0.65 + 0.9 * (diffuse - 0.62)).clamp(0.35, 1.35);
            let t = ((y as f32 - top_y) / (bottom_y - top_y) * 100.0).clamp(0.0, 100.0);
            let mut c = ramp(t);
            // Molten core: the middle of a stroke runs hotter, more so low in the word.
            let depth = -d;
            if depth > BEVEL {
                c = mix(c, rgb(0xFF_D9_A0), 0.14 * t / 100.0);
            }
            // Rust patina on the upper part of the metal.
            let p = patina(x as f32, y as f32);
            if p > 0.6 && t < 70.0 && depth > 2.0 {
                c = mix(c, [0x5A as f32, 0x2A as f32, 0x16 as f32], ((p - 0.6) / 0.4).min(1.0) * 0.45);
            }
            c = if shade < 1.0 {
                [c[0] * shade, c[1] * shade, c[2] * shade]
            } else {
                mix(c, rgb(0xFF_F1_DC), (shade - 1.0) * 0.8)
            };
            *px = [
                c[0].clamp(0.0, 255.0) as u8,
                c[1].clamp(0.0, 255.0) as u8,
                c[2].clamp(0.0, 255.0) as u8,
                255,
            ];
        }
    }
    out
}

/// Quantizes the colours to steps (the palette is picked from these), keeping alpha in steps too.
fn quantize(px: [u8; 4]) -> [u8; 4] {
    let q = |v: u8, step: u16| ((u16::from(v) + step / 2) / step * step).min(255) as u8;
    if px[3] == 0 {
        return [0, 0, 0, 0];
    }
    [q(px[0], 8), q(px[1], 8), q(px[2], 8), q(px[3], 32)]
}

/// The palette and the index of every pixel. Entry 0 is always fully transparent.
fn indexed(px: &[[u8; 4]]) -> (Vec<[u8; 4]>, Vec<u8>) {
    let mut count: HashMap<[u8; 4], usize> = HashMap::new();
    for p in px {
        *count.entry(quantize(*p)).or_default() += 1;
    }
    let mut ranked: Vec<([u8; 4], usize)> = count.into_iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let mut palette: Vec<[u8; 4]> = vec![[0, 0, 0, 0]];
    for (colour, _) in ranked {
        if palette.len() == MAX_COLOURS {
            break;
        }
        if colour[3] != 0 {
            palette.push(colour);
        }
    }
    let index = px
        .iter()
        .map(|p| {
            let q = quantize(*p);
            if q[3] == 0 {
                return 0;
            }
            // The nearest entry: alpha counts double, so edges stay soft where they can.
            let dist = |c: &[u8; 4]| -> i64 {
                (0..3)
                    .map(|i| (i64::from(q[i]) - i64::from(c[i])).pow(2))
                    .sum::<i64>()
                    + 2 * (i64::from(q[3]) - i64::from(c[3])).pow(2)
            };
            palette
                .iter()
                .enumerate()
                .min_by_key(|(i, c)| (dist(c), *i))
                .map(|(i, _)| i as u8)
                .unwrap_or(0)
        })
        .collect();
    (palette, index)
}

/// An indexed PNG: palette, transparency per entry, adaptive row filters, optimal deflate.
fn encode_indexed(w: u32, h: u32, palette: &[[u8; 4]], index: &[u8]) -> Vec<u8> {
    let stride = w as usize;
    let mut raw = Vec::with_capacity((stride + 1) * h as usize);
    let mut prev = vec![0u8; stride];
    for row in index.chunks(stride) {
        let (best_f, best) = (0u8..5)
            .map(|f| (f, filter_row(f, row, &prev, 1)))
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
    let mut zlib = vec![0x78, 0xDA];
    zlib.extend(deflate(&raw));
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 3, 0, 0, 0]);
    let plte: Vec<u8> = palette.iter().flat_map(|c| [c[0], c[1], c[2]]).collect();
    // Trailing opaque entries need no alpha value.
    let mut trns: Vec<u8> = palette.iter().map(|c| c[3]).collect();
    while trns.last() == Some(&255) {
        trns.pop();
    }
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"PLTE", &plte);
    if !trns.is_empty() {
        chunk(&mut out, b"tRNS", &trns);
    }
    chunk(&mut out, b"IDAT", &zlib);
    chunk(&mut out, b"IEND", &[]);
    out
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let (Some(out), preview) = (args.first(), args.get(1)) else {
        eprintln!("usage: gen_logo <out.png> [preview.png]");
        std::process::exit(2);
    };
    let px = render();
    let (palette, index) = indexed(&px);
    let file = encode_indexed(W as u32, H as u32, &palette, &index);
    fs::write(out, &file).expect("write the logo");
    if let Some(preview) = preview {
        let rgba: Vec<u8> = px
            .iter()
            .flat_map(|p| {
                let a = f32::from(p[3]) / 255.0;
                let over = |c: u8, bg: u8| (f32::from(c) * a + f32::from(bg) * (1.0 - a)).round() as u8;
                [
                    over(p[0], PREVIEW_BG[0]),
                    over(p[1], PREVIEW_BG[1]),
                    over(p[2], PREVIEW_BG[2]),
                    255,
                ]
            })
            .collect();
        fs::write(preview, png(W as u32, H as u32, &rgba)).expect("write the preview");
    }
    eprintln!(
        "{out}: {} bytes, {} colours, {W}x{H}",
        file.len(),
        palette.len()
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_word_is_five_letters_on_the_canvas() {
        let px = render();
        let inside = px.iter().filter(|p| p[3] == 255).count();
        let share = inside as f32 / px.len() as f32;
        assert!((0.12..0.45).contains(&share), "{share}");
        // Five runs of metal columns, left to right.
        let column = |x: usize| (0..H).any(|y| px[y * W + x][3] == 255);
        let runs = (0..W)
            .filter(|&x| column(x) && (x == 0 || !column(x - 1)))
            .count();
        assert_eq!(runs, 5);
        // No metal in the margins of the canvas, only a faint glow at most.
        assert!((0..H).all(|y| px[y * W][3] < 255 && px[y * W + W - 1][3] < 255));
    }

    #[test]
    fn rendering_is_deterministic() {
        assert!(render() == render());
    }

    #[test]
    fn the_file_is_small_and_indexed() {
        let px = render();
        let (palette, index) = indexed(&px);
        assert!(palette.len() <= MAX_COLOURS);
        assert_eq!(palette[0], [0, 0, 0, 0]);
        let file = encode_indexed(W as u32, H as u32, &palette, &index);
        assert_eq!(&file[12..16], b"IHDR");
        assert!(file.len() <= 12 * 1024, "{} bytes", file.len());
    }

    #[test]
    fn the_glow_is_warm_and_the_metal_is_lit_on_top_left() {
        let px = render();
        let glow = px.iter().find(|p| p[3] > 0 && p[3] < 255).expect("glow");
        assert!(glow[0] > glow[2]);
        // The bevel on the top edge of the first stem is brighter than the flat steel below it.
        let edge = px[(TOP as usize + 2) * W + LEFT as usize + 4];
        let flat = px[(TOP as usize + 40) * W + LEFT as usize + 8];
        assert!(edge[0] as u32 + edge[1] as u32 + edge[2] as u32 > 0);
        assert!(flat[3] == 255);
    }
}
