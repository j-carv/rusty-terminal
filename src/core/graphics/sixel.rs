//! Sixel graphics: `DCS P1 ; P2 ; P3 q <data> ST`.
//!
//! Supported: raster attributes (`"`), color registers defined as RGB or HLS (`#`), repeat
//! (`!`), carriage return (`$`) and next band (`-`), P2 = 1 for a transparent background (any
//! other P2 paints the unset pixels with register 0). The pixel aspect (P1) is read and
//! ignored: pixels are square. The image is placed at the cursor, and the cursor ends at the
//! start of the line below it (xterm's sixel scrolling mode, which is always on; DECSDM is not
//! tracked).

use super::{Advance, Anchor, Graphics, Output, PlaceSpec};

/// Color registers (xterm reports 256 for XTSMGRAPHICS).
pub const REGISTERS: usize = 256;
/// Widest and tallest image accepted, in pixels.
pub const MAX_SIDE: usize = 8192;

/// VT340 default colors for the first 16 registers, in percent.
const DEFAULT_PALETTE: [(u8, u8, u8); 16] = [
    (0, 0, 0),
    (20, 20, 80),
    (80, 13, 13),
    (20, 80, 20),
    (80, 20, 80),
    (20, 80, 80),
    (80, 80, 20),
    (53, 53, 53),
    (26, 26, 26),
    (33, 33, 60),
    (60, 26, 26),
    (33, 60, 33),
    (60, 33, 60),
    (33, 60, 60),
    (60, 60, 33),
    (80, 80, 80),
];

fn percent(v: u32) -> u32 {
    v.min(100) * 255 / 100
}

/// `0xRRGGBB` from percentages.
fn rgb_pct(r: u32, g: u32, b: u32) -> u32 {
    percent(r) << 16 | percent(g) << 8 | percent(b)
}

/// HLS (DEC hue: 0 = blue, 120 = red, 240 = green; lightness and saturation in percent).
fn hls(h: u32, l: u32, s: u32) -> u32 {
    let h = (h % 360 + 240) % 360;
    let (l, s) = (l.min(100) as f32 / 100.0, s.min(100) as f32 / 100.0);
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h as f32 / 60.0) % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match h / 60 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let byte = |v: f32| crate::core::clamp_to((v + m) * 255.0 + 0.5, 0.0, 255.0) as u32;
    byte(r) << 16 | byte(g) << 8 | byte(b)
}

/// What the numbers being read belong to.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Cmd {
    None,
    Raster,
    Color,
    Repeat,
}

pub(super) struct Decoder {
    palette: [u32; REGISTERS],
    color: usize,
    /// One `Vec` per pixel row; `0` = not painted, otherwise `0xFF000000 | rgb`.
    rows: Vec<Vec<u32>>,
    x: usize,
    /// Top row of the band being painted.
    y: usize,
    width: usize,
    cmd: Cmd,
    nums: [u32; 5],
    n_nums: usize,
    cur: Option<u32>,
    repeat: usize,
    raster: (usize, usize),
    transparent: bool,
    /// Most pixels allowed (the memory budget).
    max_pixels: usize,
    pixels: usize,
    overflow: bool,
}

impl Decoder {
    fn new(transparent: bool, max_pixels: usize) -> Decoder {
        let mut palette = [0u32; REGISTERS];
        for (p, &(r, g, b)) in palette.iter_mut().zip(DEFAULT_PALETTE.iter()) {
            *p = rgb_pct(u32::from(r), u32::from(g), u32::from(b));
        }
        Decoder {
            palette,
            color: 0,
            rows: Vec::new(),
            x: 0,
            y: 0,
            width: 0,
            cmd: Cmd::None,
            nums: [0; 5],
            n_nums: 0,
            cur: None,
            repeat: 1,
            raster: (0, 0),
            transparent,
            max_pixels,
            pixels: 0,
            overflow: false,
        }
    }

    fn put(&mut self, b: u8) {
        match b {
            b'0'..=b'9' => {
                let v = self.cur.unwrap_or(0);
                self.cur = Some(
                    v.saturating_mul(10)
                        .saturating_add(u32::from(b - b'0'))
                        .min(1 << 24),
                );
            }
            b';' => self.push_number(),
            _ => {
                self.finish_command();
                self.command(b);
            }
        }
    }

    fn push_number(&mut self) {
        if self.n_nums < self.nums.len() {
            self.nums[self.n_nums] = self.cur.unwrap_or(0);
            self.n_nums += 1;
        }
        self.cur = None;
    }

    /// Applies the command whose numbers were just read.
    fn finish_command(&mut self) {
        if self.cur.is_some() || self.n_nums > 0 {
            self.push_number();
        }
        let n = self.nums;
        match self.cmd {
            Cmd::Raster => self.raster = (n[2] as usize, n[3] as usize),
            Cmd::Color => {
                let idx = n[0] as usize % REGISTERS;
                if self.n_nums >= 5 {
                    let rgb = match n[1] {
                        1 => hls(n[2], n[3], n[4]),
                        2 => rgb_pct(n[2], n[3], n[4]),
                        _ => self.palette[idx],
                    };
                    self.palette[idx] = rgb;
                }
                self.color = idx;
            }
            Cmd::Repeat => self.repeat = (n[0] as usize).max(1),
            Cmd::None => {}
        }
        self.cmd = Cmd::None;
        self.nums = [0; 5];
        self.n_nums = 0;
        self.cur = None;
    }

    fn command(&mut self, b: u8) {
        match b {
            b'"' => self.cmd = Cmd::Raster,
            b'#' => self.cmd = Cmd::Color,
            b'!' => self.cmd = Cmd::Repeat,
            b'$' => self.x = 0,
            b'-' => {
                self.x = 0;
                self.y += 6;
            }
            b'?'..=b'~' => {
                let n = std::mem::replace(&mut self.repeat, 1);
                self.paint(b - 63, n);
            }
            _ => {}
        }
    }

    /// Paints `bits` (one sixel) `count` times to the right.
    fn paint(&mut self, bits: u8, count: usize) {
        if self.overflow {
            return;
        }
        let end = self.x.saturating_add(count);
        if end > MAX_SIDE || self.y + 6 > MAX_SIDE {
            self.overflow = true;
            return;
        }
        if bits != 0 {
            self.ensure_rows(self.y + 6);
            if self.overflow {
                return;
            }
            let color = 0xFF00_0000 | self.palette[self.color];
            for bit in 0..6 {
                if bits >> bit & 1 == 0 {
                    continue;
                }
                let row = &mut self.rows[self.y + bit];
                if row.len() < end {
                    self.pixels += end - row.len();
                    row.resize(end, 0);
                }
                row[self.x..end].fill(color);
            }
            if self.pixels > self.max_pixels {
                self.overflow = true;
                return;
            }
        }
        self.x = end;
        self.width = self.width.max(end);
    }

    fn ensure_rows(&mut self, n: usize) {
        while self.rows.len() < n {
            self.rows.push(Vec::new());
        }
    }

    /// The picture as `(width, height, rgba)`; `None` when it is empty or was too large.
    fn into_image(mut self) -> Option<(u32, u32, Vec<u8>)> {
        self.finish_command();
        if self.overflow {
            return None;
        }
        let used_rows = self
            .rows
            .iter()
            .rposition(|r| !r.is_empty())
            .map_or(0, |i| i + 1);
        let width = self.width.max(self.raster.0).min(MAX_SIDE);
        let height = used_rows.max(self.raster.1).min(MAX_SIDE);
        if width == 0 || height == 0 || width * height > self.max_pixels {
            return None;
        }
        let background = if self.transparent {
            None
        } else {
            Some(0xFF00_0000 | self.palette[0])
        };
        let mut rgba = vec![0u8; width * height * 4];
        for (y, out) in rgba.chunks_exact_mut(width * 4).enumerate() {
            let row: &[u32] = self.rows.get(y).map_or(&[], |r| r.as_slice());
            for (x, px) in out.chunks_exact_mut(4).enumerate() {
                let v = match row.get(x) {
                    Some(&v) if v != 0 => Some(v),
                    _ => background,
                };
                if let Some(v) = v {
                    px.copy_from_slice(&[(v >> 16) as u8, (v >> 8) as u8, v as u8, 255]);
                }
            }
        }
        Some((width as u32, height as u32, rgba))
    }
}

impl Graphics {
    /// A `DCS ... q` string starts; `p2` is the background-select parameter.
    pub fn sixel_start(&mut self, p2: u16) {
        if !self.enabled {
            return;
        }
        let max_pixels = self.budget / 4;
        self.sixel = Some(Box::new(Decoder::new(p2 == 1, max_pixels)));
    }

    pub fn sixel_put(&mut self, b: u8) {
        if let Some(d) = self.sixel.as_mut() {
            d.put(b);
        }
    }

    /// The string ended: stores the image and places it at the cursor.
    pub fn sixel_end(&mut self, a: &Anchor) -> Output {
        let Some(dec) = self.sixel.take() else {
            return Output::default();
        };
        let Some((w, h, rgba)) = dec.into_image() else {
            return Output::default();
        };
        let img = self.new_image(0, 0, (w, h), rgba);
        let id = img.id;
        if self.store_image(img).is_err() {
            return Output::default();
        }
        let spec = PlaceSpec {
            image: id,
            id: 0,
            src: (0, 0, 0, 0),
            x_off: 0,
            y_off: 0,
            cols: 0,
            rows: 0,
            z: 0,
        };
        let Ok(p) = self.place(a, &spec) else {
            return Output::default();
        };
        Output {
            reply: Vec::new(),
            advance: Some(Advance {
                down: p.rows,
                right: None,
            }),
        }
    }

    /// Answers `CSI ? Pi ; Pa ; Pv S` (XTSMGRAPHICS).
    pub fn report_graphics_attribute(&self, item: u16, action: u16) -> Vec<u8> {
        let side = MAX_SIDE;
        let status = |s: u16, rest: String| format!("\x1b[?{item};{s}{rest}S").into_bytes();
        match (item, action) {
            (1, 1 | 2 | 4) => status(0, format!(";{REGISTERS}")),
            (2, 1 | 2 | 4) => status(0, format!(";{side};{side}")),
            (1 | 2, 3) => status(3, String::new()),
            _ => status(1, String::new()),
        }
    }
}
