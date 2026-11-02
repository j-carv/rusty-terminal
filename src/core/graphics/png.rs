//! PNG decoder: every color type and bit depth, filters 0 to 4, Adam7 interlacing, `tRNS`.
//! The result is 8-bit RGBA (16-bit samples keep their high byte).
//!
//! The input is untrusted: the dimensions are checked against `max_pixels` before anything is
//! allocated, the zlib output is capped at the size the header promises, and chunk CRCs are
//! not verified (the zlib Adler-32 already guards the pixel data).

use super::inflate;

const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
/// Largest width or height accepted.
pub const MAX_SIDE: u32 = 16_384;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Not a PNG, or a chunk is cut short.
    Format,
    /// Dimensions of zero, past [`MAX_SIDE`] or past the pixel limit.
    Size,
    /// A color type / bit depth / interlace combination the format does not allow.
    Unsupported,
    /// The compressed pixel data is bad or does not match the header.
    Data,
}

pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

struct Header {
    width: usize,
    height: usize,
    depth: u8,
    color: u8,
    interlaced: bool,
}

impl Header {
    /// Samples per pixel.
    fn channels(&self) -> usize {
        match self.color {
            0 | 3 => 1,
            4 => 2,
            2 => 3,
            _ => 4,
        }
    }

    fn bits_per_pixel(&self) -> usize {
        self.channels() * usize::from(self.depth)
    }

    fn row_bytes(&self, width: usize) -> usize {
        (width * self.bits_per_pixel()).div_ceil(8)
    }
}

/// Decodes `data`; images over `max_pixels` pixels are refused.
pub fn decode(data: &[u8], max_pixels: usize) -> Result<Image, Error> {
    if data.get(..8) != Some(&SIGNATURE) {
        return Err(Error::Format);
    }
    let mut pos = 8;
    let mut header: Option<Header> = None;
    let mut palette: Vec<u8> = Vec::new();
    let mut trns: Vec<u8> = Vec::new();
    let mut idat: Vec<u8> = Vec::new();
    let mut seen_end = false;
    while pos + 8 <= data.len() && !seen_end {
        let len =
            u32::from_be_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]) as usize;
        let kind = &data[pos + 4..pos + 8];
        let body = data.get(pos + 8..pos + 8 + len).ok_or(Error::Format)?;
        pos += 8 + len + 4;
        match kind {
            b"IHDR" => header = Some(parse_header(body, max_pixels)?),
            _ if header.is_none() => return Err(Error::Format),
            b"PLTE" => palette = body.to_vec(),
            b"tRNS" => trns = body.to_vec(),
            b"IDAT" => idat.extend_from_slice(body),
            b"IEND" => seen_end = true,
            _ => {}
        }
    }
    let h = header.ok_or(Error::Format)?;
    if idat.is_empty() {
        return Err(Error::Format);
    }
    if h.color == 3
        && (palette.is_empty() || !palette.len().is_multiple_of(3) || palette.len() > 768)
    {
        return Err(Error::Data);
    }
    let expected = raw_size(&h);
    let raw = inflate::zlib_decompress(&idat, expected).map_err(|_| Error::Data)?;
    if raw.len() != expected {
        return Err(Error::Data);
    }
    drop(idat);
    let rgba = to_rgba(&h, raw, &palette, &trns);
    Ok(Image {
        width: h.width as u32,
        height: h.height as u32,
        rgba,
    })
}

fn parse_header(b: &[u8], max_pixels: usize) -> Result<Header, Error> {
    if b.len() != 13 {
        return Err(Error::Format);
    }
    let width = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
    let height = u32::from_be_bytes([b[4], b[5], b[6], b[7]]);
    if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
        return Err(Error::Size);
    }
    if (width as usize).saturating_mul(height as usize) > max_pixels {
        return Err(Error::Size);
    }
    let (depth, color, method, filter, interlace) = (b[8], b[9], b[10], b[11], b[12]);
    let depth_ok = match color {
        0 => matches!(depth, 1 | 2 | 4 | 8 | 16),
        3 => matches!(depth, 1 | 2 | 4 | 8),
        2 | 4 | 6 => matches!(depth, 8 | 16),
        _ => false,
    };
    if !depth_ok || method != 0 || filter != 0 || interlace > 1 {
        return Err(Error::Unsupported);
    }
    Ok(Header {
        width: width as usize,
        height: height as usize,
        depth,
        color,
        interlaced: interlace == 1,
    })
}

/// Adam7 passes: first column, first row, column step, row step.
const PASSES: [(usize, usize, usize, usize); 7] = [
    (0, 0, 8, 8),
    (4, 0, 8, 8),
    (0, 4, 4, 8),
    (2, 0, 4, 4),
    (0, 2, 2, 4),
    (1, 0, 2, 2),
    (0, 1, 1, 2),
];

/// Width and height of a pass (zero when the pass has no pixels).
fn pass_size(h: &Header, p: usize) -> (usize, usize) {
    if !h.interlaced {
        return (h.width, h.height);
    }
    let (x0, y0, dx, dy) = PASSES[p];
    let w = if h.width > x0 {
        (h.width - x0).div_ceil(dx)
    } else {
        0
    };
    let hh = if h.height > y0 {
        (h.height - y0).div_ceil(dy)
    } else {
        0
    };
    (w, hh)
}

fn pass_count(h: &Header) -> usize {
    if h.interlaced {
        7
    } else {
        1
    }
}

/// Bytes of filtered scanlines (with their filter byte) the header promises.
fn raw_size(h: &Header) -> usize {
    (0..pass_count(h))
        .map(|p| {
            let (w, hh) = pass_size(h, p);
            if w == 0 || hh == 0 {
                0
            } else {
                hh * (1 + h.row_bytes(w))
            }
        })
        .sum()
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let p = i32::from(a) + i32::from(b) - i32::from(c);
    let (pa, pb, pc) = (
        (p - i32::from(a)).abs(),
        (p - i32::from(b)).abs(),
        (p - i32::from(c)).abs(),
    );
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

/// Undoes the filter of one scanline in place; `prev` is the unfiltered line above (zeros for
/// the first line), `bpp` the bytes per complete pixel (at least 1).
fn unfilter(kind: u8, line: &mut [u8], prev: &[u8], bpp: usize) -> Result<(), Error> {
    match kind {
        0 => {}
        1 => {
            for i in bpp..line.len() {
                line[i] = line[i].wrapping_add(line[i - bpp]);
            }
        }
        2 => {
            for i in 0..line.len() {
                line[i] = line[i].wrapping_add(prev[i]);
            }
        }
        3 => {
            for i in 0..line.len() {
                let left = if i >= bpp {
                    u16::from(line[i - bpp])
                } else {
                    0
                };
                line[i] = line[i].wrapping_add(((left + u16::from(prev[i])) / 2) as u8);
            }
        }
        4 => {
            for i in 0..line.len() {
                let (a, c) = if i >= bpp {
                    (line[i - bpp], prev[i - bpp])
                } else {
                    (0, 0)
                };
                line[i] = line[i].wrapping_add(paeth(a, prev[i], c));
            }
        }
        _ => return Err(Error::Data),
    }
    Ok(())
}

/// Sample `i` of a scanline as a value of `depth` bits.
fn sample(line: &[u8], i: usize, depth: u8) -> u16 {
    match depth {
        8 => u16::from(line[i]),
        16 => u16::from(line[2 * i]) << 8 | u16::from(line[2 * i + 1]),
        d => {
            let per = 8 / usize::from(d);
            let shift = 8 - usize::from(d) * (i % per + 1);
            u16::from(line[i / per] >> shift) & ((1 << d) - 1)
        }
    }
}

/// Scales a sample of `depth` bits to 0..=255.
fn to_byte(v: u16, depth: u8) -> u8 {
    match depth {
        16 => (v >> 8) as u8,
        8 => v as u8,
        d => (u32::from(v) * 255 / ((1 << d) - 1)) as u8,
    }
}

#[allow(clippy::needless_range_loop)]
fn to_rgba(h: &Header, mut raw: Vec<u8>, palette: &[u8], trns: &[u8]) -> Vec<u8> {
    let mut rgba = vec![0u8; h.width * h.height * 4];
    let bpp = h.bits_per_pixel().div_ceil(8).max(1);
    let mut offset = 0;
    for p in 0..pass_count(h) {
        let (pw, ph) = pass_size(h, p);
        if pw == 0 || ph == 0 {
            continue;
        }
        let stride = h.row_bytes(pw);
        let mut prev = vec![0u8; stride];
        for y in 0..ph {
            let at = offset + y * (1 + stride);
            let kind = raw[at];
            let line = &mut raw[at + 1..at + 1 + stride];
            // A bad filter byte leaves the line as it is (it decodes to noise, not a crash).
            let _ = unfilter(kind, line, &prev, bpp);
            prev.copy_from_slice(line);
            let (x0, y0, dx, dy) = if h.interlaced {
                PASSES[p]
            } else {
                (0, 0, 1, 1)
            };
            let row = y0 + y * dy;
            for x in 0..pw {
                let col = x0 + x * dx;
                let px = pixel(h, line, x, palette, trns);
                let o = (row * h.width + col) * 4;
                rgba[o..o + 4].copy_from_slice(&px);
            }
        }
        offset += ph * (1 + stride);
    }
    rgba
}

/// The RGBA value of pixel `x` of an unfiltered scanline.
fn pixel(h: &Header, line: &[u8], x: usize, palette: &[u8], trns: &[u8]) -> [u8; 4] {
    let d = h.depth;
    let key = |vals: &[u16]| -> bool {
        trns.len() >= 2 * vals.len()
            && vals
                .iter()
                .enumerate()
                .all(|(i, &v)| u16::from_be_bytes([trns[2 * i], trns[2 * i + 1]]) == v)
    };
    match h.color {
        0 => {
            let v = sample(line, x, d);
            let g = to_byte(v, d);
            [g, g, g, if key(&[v]) { 0 } else { 255 }]
        }
        2 => {
            let s = [
                sample(line, 3 * x, d),
                sample(line, 3 * x + 1, d),
                sample(line, 3 * x + 2, d),
            ];
            [
                to_byte(s[0], d),
                to_byte(s[1], d),
                to_byte(s[2], d),
                if key(&s) { 0 } else { 255 },
            ]
        }
        3 => {
            let i = usize::from(sample(line, x, d));
            let c = palette.get(3 * i..3 * i + 3).unwrap_or(&[0, 0, 0]);
            [c[0], c[1], c[2], trns.get(i).copied().unwrap_or(255)]
        }
        4 => {
            let g = to_byte(sample(line, 2 * x, d), d);
            [g, g, g, to_byte(sample(line, 2 * x + 1, d), d)]
        }
        _ => [
            to_byte(sample(line, 4 * x, d), d),
            to_byte(sample(line, 4 * x + 1, d), d),
            to_byte(sample(line, 4 * x + 2, d), d),
            to_byte(sample(line, 4 * x + 3, d), d),
        ],
    }
}
