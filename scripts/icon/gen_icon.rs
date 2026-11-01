//! Generates `res/rterm.ico`, the Rusty icon: a dark rounded square with a `>_` prompt.
//! Std only, no external tools. The output is committed, so builds never run this.
//!
//! ```text
//! rustc -O scripts/icon/gen_icon.rs -o /tmp/gen_icon
//! /tmp/gen_icon res/rterm.ico [preview.png]     # preview.png = the 256 px image
//! rustc --test scripts/icon/gen_icon.rs -o /tmp/gen_icon_test && /tmp/gen_icon_test
//! ```
//!
//! The picture is described with signed distance fields in a unit square and rasterized
//! analytically (one coverage value per pixel, no supersampling), so the same description
//! gives every size. Sizes up to 24 px use a heavier stroke so the prompt stays legible.
//! 16..48 px are stored as 32-bit DIBs (what every Windows version understands); 256 px is a
//! PNG, whose IDAT is deflated with a small LZ77 + fixed-Huffman encoder written here.

use std::env;
use std::fs;

const SIZES: [u32; 6] = [16, 20, 24, 32, 48, 256];

type Rgb = [f32; 3];

const BG_TOP: Rgb = [0x2a as f32, 0x2f as f32, 0x45 as f32];
const BG_BOTTOM: Rgb = [0x14 as f32, 0x16 as f32, 0x22 as f32];
const BORDER: Rgb = [0x4a as f32, 0x51 as f32, 0x75 as f32];
const ACCENT: Rgb = [0x3f as f32, 0xe0 as f32, 0xb0 as f32];
const CURSOR: Rgb = [0xe8 as f32, 0xeb as f32, 0xf7 as f32];

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let Some(out) = args.first() else {
        eprintln!("usage: gen_icon <out.ico> [preview.png]");
        std::process::exit(2);
    };
    let images: Vec<(u32, Vec<u8>)> = SIZES
        .iter()
        .map(|&s| {
            let rgba = render(s);
            let data = if s >= 256 { png(s, s, &rgba) } else { dib(s, &rgba) };
            (s, data)
        })
        .collect();
    fs::write(out, ico(&images)).expect("write ico");
    if let Some(p) = args.get(1) {
        let png_data = &images.last().expect("sizes").1;
        fs::write(p, png_data).expect("write preview");
    }
    let total: usize = images.iter().map(|i| i.1.len()).sum();
    println!("wrote {out}: {} images, {total} bytes of image data", images.len());
}

// ---------------------------------------------------------------------------------------------
// Drawing

/// Distance from `p` to the segment `a`-`b`.
fn dist_segment(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (px, py) = (p.0 - a.0, p.1 - a.1);
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t = ((px * dx + py * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    ((px - t * dx).powi(2) + (py - t * dy).powi(2)).sqrt()
}

/// Signed distance to a rounded rectangle centred at (0.5, 0.5) with half size `half`.
fn dist_round_rect(p: (f32, f32), half: f32, radius: f32) -> f32 {
    let (qx, qy) = ((p.0 - 0.5).abs() - half + radius, (p.1 - 0.5).abs() - half + radius);
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    outside + qx.max(qy).min(0.0) - radius
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

/// Renders the icon at `size` px as straight-alpha RGBA, top row first.
fn render(size: u32) -> Vec<u8> {
    let n = size as f32;
    let heavy = size <= 24;
    let half_stroke = if heavy { 0.085 } else { 0.065 };
    let chevron = [(0.24, 0.30), (0.48, 0.50), (0.24, 0.70)];
    let cursor = [(0.55, 0.71), (0.78, 0.71)];
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let p = ((x as f32 + 0.5) / n, (y as f32 + 0.5) / n);
            // Distances are converted to pixels so the edge is one pixel wide at every size.
            let body = dist_round_rect(p, 0.485, 0.21) * n;
            let alpha = (0.5 - body).clamp(0.0, 1.0);
            let mut rgb = mix(BG_TOP, BG_BOTTOM, p.1);
            if size >= 32 {
                let ring = (0.5 - (body + 0.035 * n)).clamp(0.0, 1.0);
                rgb = mix(BORDER, rgb, ring);
            }
            let d_chev = dist_segment(p, chevron[0], chevron[1])
                .min(dist_segment(p, chevron[1], chevron[2]));
            let cov = (0.5 - (d_chev - half_stroke) * n).clamp(0.0, 1.0);
            rgb = mix(rgb, ACCENT, cov);
            let d_cur = dist_segment(p, cursor[0], cursor[1]);
            let cov = (0.5 - (d_cur - half_stroke) * n).clamp(0.0, 1.0);
            rgb = mix(rgb, CURSOR, cov);
            out.extend(rgb.map(|c| c.round() as u8));
            out.push((alpha * 255.0).round() as u8);
        }
    }
    out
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
/// (all zero: transparency comes from the alpha channel).
fn dib(size: u32, rgba: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    le32(&mut v, 40);
    le32(&mut v, size);
    le32(&mut v, size * 2);
    le16(&mut v, 1);
    le16(&mut v, 32);
    le32(&mut v, 0); // BI_RGB
    le32(&mut v, 0);
    le32(&mut v, 0);
    le32(&mut v, 0);
    le32(&mut v, 0);
    le32(&mut v, 0);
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
// PNG + deflate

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

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &x in data {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let mut body = kind.to_vec();
    body.extend_from_slice(data);
    out.extend_from_slice(&body);
    out.extend_from_slice(&crc32(&body).to_be_bytes());
}

/// 8-bit RGBA PNG, no interlacing, filter 0 on every row.
fn png(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity(((w * 4 + 1) * h) as usize);
    for row in rgba.chunks((w * 4) as usize) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut z = vec![0x78, 0xDA];
    z.extend(deflate_fixed(&raw));
    z.extend_from_slice(&adler32(&raw).to_be_bytes());
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

/// LSB-first bit writer as used by deflate.
struct Bits {
    out: Vec<u8>,
    acc: u32,
    n: u32,
}

impl Bits {
    /// Writes the low `count` bits of `value`, least significant first (extra bits, headers).
    fn put(&mut self, value: u32, count: u32) {
        self.acc |= value << self.n;
        self.n += count;
        while self.n >= 8 {
            self.out.push(self.acc as u8);
            self.acc >>= 8;
            self.n -= 8;
        }
    }

    /// Writes a Huffman code: its bits go out most significant first.
    fn put_code(&mut self, code: u32, len: u32) {
        let rev = code.reverse_bits() >> (32 - len);
        self.put(rev, len);
    }

    fn literal(&mut self, sym: u32) {
        // Fixed Huffman table of RFC 1951 3.2.6.
        match sym {
            0..=143 => self.put_code(0x30 + sym, 8),
            144..=255 => self.put_code(0x190 + sym - 144, 9),
            256..=279 => self.put_code(sym - 256, 7),
            _ => self.put_code(0xC0 + sym - 280, 8),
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

/// Raw deflate stream: one final block with fixed Huffman codes and greedy LZ77 matching
/// (hash chains over 3-byte prefixes, 32 KiB window, 64 candidates per position).
fn deflate_fixed(data: &[u8]) -> Vec<u8> {
    const HASH_BITS: u32 = 15;
    let mut head = vec![usize::MAX; 1 << HASH_BITS];
    let mut prev = vec![usize::MAX; data.len()];
    let hash = |i: usize| -> usize {
        let v = (data[i] as u32) << 16 | (data[i + 1] as u32) << 8 | data[i + 2] as u32;
        (v.wrapping_mul(0x9E37_79B1) >> (32 - HASH_BITS)) as usize
    };
    let mut bits = Bits { out: Vec::new(), acc: 0, n: 0 };
    bits.put(1, 1); // BFINAL
    bits.put(1, 2); // BTYPE = fixed Huffman
    let mut i = 0;
    while i < data.len() {
        let (mut best_len, mut best_dist) = (0usize, 0usize);
        if i + 3 <= data.len() {
            let max = (data.len() - i).min(258);
            let mut cand = head[hash(i)];
            let mut tries = 64;
            while cand != usize::MAX && i - cand <= 32768 && tries > 0 {
                let mut l = 0;
                while l < max && data[cand + l] == data[i + l] {
                    l += 1;
                }
                if l > best_len {
                    (best_len, best_dist) = (l, i - cand);
                }
                cand = prev[cand];
                tries -= 1;
            }
        }
        let step = if best_len >= 3 {
            let li = LEN_BASE.iter().rposition(|&b| b as usize <= best_len).unwrap();
            bits.literal(257 + li as u32);
            bits.put((best_len - LEN_BASE[li] as usize) as u32, LEN_EXTRA[li] as u32);
            let di = DIST_BASE.iter().rposition(|&b| b as usize <= best_dist).unwrap();
            bits.put_code(di as u32, 5);
            bits.put((best_dist - DIST_BASE[di] as usize) as u32, DIST_EXTRA[di] as u32);
            best_len
        } else {
            bits.literal(data[i] as u32);
            1
        };
        for k in i..i + step {
            if k + 3 <= data.len() {
                let h = hash(k);
                prev[k] = head[h];
                head[h] = k;
            }
        }
        i += step;
    }
    bits.literal(256);
    bits.put(0, 7); // flush: pads the last byte with zeros
    bits.out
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
        let images: Vec<(u32, Vec<u8>)> =
            [16u32, 32].iter().map(|&s| (s, dib(s, &render(s)))).collect();
        let f = ico(&images);
        assert_eq!(&f[..6], &[0, 0, 1, 0, 2, 0]);
        let off = u32::from_le_bytes(f[6 + 16 + 12..6 + 16 + 16].try_into().unwrap()) as usize;
        let len = u32::from_le_bytes(f[6 + 16 + 8..6 + 16 + 12].try_into().unwrap()) as usize;
        assert_eq!(off + len, f.len());
        // 32 px DIB: header 40 + 32*32*4 pixels + 32 rows of 4-byte mask rows.
        assert_eq!(len, 40 + 32 * 32 * 4 + 32 * 4);
    }

    #[test]
    fn corners_are_transparent_and_centre_is_opaque() {
        let px = render(32);
        assert_eq!(px[3], 0);
        let c = ((16 * 32 + 16) * 4 + 3) as usize;
        assert_eq!(px[c], 255);
    }
}
