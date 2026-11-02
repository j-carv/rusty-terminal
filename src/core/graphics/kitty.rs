//! The kitty graphics protocol: `ESC _ G <control data> ; <base64 payload> ESC \`.
//!
//! Supported: transmit (`a=t`), transmit and display (`a=T`), display (`a=p`), query (`a=q`)
//! and delete (`a=d`, every `d=` target except animation frames); raw RGB / RGBA (`f=24`,
//! `f=32`) and PNG (`f=100`); zlib compression (`o=z`); chunked transfers (`m=1`); placement
//! by cells (`c`, `r`), source rectangle (`x`, `y`, `w`, `h`), offsets (`X`, `Y`), `C=1`,
//! z-index, quiet modes and image ids / numbers.
//!
//! Not supported, and answered with an error when the client asked for a reply: transmission
//! by file, temporary file or shared memory (`t=f|t|s`), animation (`a=f|a|c`) and unicode
//! placeholders (`U=1`).

use super::{base64, inflate, png, Advance, Anchor, Graphics, Output, PlaceSpec};

/// Longest control data kept; a longer command is ignored.
const MAX_CONTROL: usize = 512;

/// A parsed control data string.
#[derive(Clone, Debug)]
pub(super) struct Cmd {
    pub action: u8,
    pub format: u32,
    pub medium: u8,
    pub compression: u8,
    pub width: u32,
    pub height: u32,
    pub more: bool,
    pub id: u32,
    pub number: u32,
    pub pid: u32,
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub x_off: u32,
    pub y_off: u32,
    pub cols: u32,
    pub rows: u32,
    pub no_cursor: bool,
    pub z: i32,
    pub delete: u8,
    pub quiet: u8,
    pub unicode: bool,
}

impl Default for Cmd {
    fn default() -> Self {
        Cmd {
            action: b't',
            format: 32,
            medium: b'd',
            compression: 0,
            width: 0,
            height: 0,
            more: false,
            id: 0,
            number: 0,
            pid: 0,
            x: 0,
            y: 0,
            w: 0,
            h: 0,
            x_off: 0,
            y_off: 0,
            cols: 0,
            rows: 0,
            no_cursor: false,
            z: 0,
            delete: b'a',
            quiet: 0,
            unicode: false,
        }
    }
}

fn number(v: &[u8]) -> i64 {
    let (neg, digits) = match v.split_first() {
        Some((b'-', rest)) => (true, rest),
        _ => (false, v),
    };
    let mut n: i64 = 0;
    for &b in digits {
        if !b.is_ascii_digit() {
            break;
        }
        n = n.saturating_mul(10).saturating_add(i64::from(b - b'0'));
    }
    if neg {
        -n
    } else {
        n
    }
}

/// Parses `key=value,key=value`; unknown keys and malformed pairs are skipped.
pub(super) fn parse_control(control: &[u8]) -> Cmd {
    let mut c = Cmd::default();
    for pair in control.split(|&b| b == b',') {
        let [key, b'=', value @ ..] = pair else {
            continue;
        };
        let n = number(value);
        let u = n.clamp(0, i64::from(u32::MAX)) as u32;
        let ch = value.first().copied().unwrap_or(0);
        match key {
            b'a' => c.action = ch,
            b'f' => c.format = u,
            b't' => c.medium = ch,
            b'o' => c.compression = ch,
            b's' => c.width = u,
            b'v' => c.height = u,
            b'm' => c.more = u == 1,
            b'i' => c.id = u,
            b'I' => c.number = u,
            b'p' => c.pid = u,
            b'x' => c.x = u,
            b'y' => c.y = u,
            b'w' => c.w = u,
            b'h' => c.h = u,
            b'X' => c.x_off = u,
            b'Y' => c.y_off = u,
            b'c' => c.cols = u,
            b'r' => c.rows = u,
            b'C' => c.no_cursor = u == 1,
            b'z' => c.z = n.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
            b'd' => c.delete = ch,
            b'q' => c.quiet = u.min(2) as u8,
            b'U' => c.unicode = u == 1,
            _ => {}
        }
    }
    c
}

#[derive(Default, PartialEq, Eq)]
enum St {
    #[default]
    Idle,
    Lead,
    Control,
    Payload,
    Skip,
}

/// What the streaming reader hands over at the end of an APC string.
pub(super) struct Raw {
    pub control: Vec<u8>,
    pub data: Vec<u8>,
    pub overflow: bool,
    pub bad_base64: bool,
}

/// Reads one APC string a byte at a time: the control data is kept, the payload is decoded
/// as it arrives (so a large image never exists as base64 text).
#[derive(Default)]
pub(super) struct Apc {
    st: St,
    control: Vec<u8>,
    b64: base64::Decoder,
    data: Vec<u8>,
    overflow: bool,
    limit: usize,
}

impl Apc {
    pub fn start(&mut self, limit: usize) {
        self.st = St::Lead;
        self.control.clear();
        self.b64 = base64::Decoder::new();
        self.data = Vec::new();
        self.overflow = false;
        self.limit = limit;
    }

    pub fn put(&mut self, b: u8) {
        match self.st {
            St::Lead => self.st = if b == b'G' { St::Control } else { St::Skip },
            St::Control => {
                if b == b';' {
                    self.st = St::Payload;
                } else if self.control.len() < MAX_CONTROL {
                    self.control.push(b);
                } else {
                    self.st = St::Skip;
                }
            }
            St::Payload if !self.overflow => {
                self.b64.push_byte(b, &mut self.data);
                if self.data.len() > self.limit {
                    self.overflow = true;
                    self.data = Vec::new();
                }
            }
            _ => {}
        }
    }

    pub fn cancel(&mut self) {
        self.st = St::Idle;
        self.data = Vec::new();
    }

    /// The finished string, or `None` when it was not a kitty graphics command.
    pub fn finish(&mut self) -> Option<Raw> {
        let st = std::mem::take(&mut self.st);
        if !matches!(st, St::Control | St::Payload) {
            self.data = Vec::new();
            return None;
        }
        self.b64.finish(&mut self.data);
        Some(Raw {
            control: std::mem::take(&mut self.control),
            data: std::mem::take(&mut self.data),
            overflow: self.overflow,
            bad_base64: self.b64.is_bad(),
        })
    }
}

/// A chunked transfer waiting for its last chunk.
pub(super) struct Transfer {
    cmd: Cmd,
    data: Vec<u8>,
}

/// Number of bytes per pixel of a raw format.
fn raw_channels(format: u32) -> Option<usize> {
    match format {
        24 => Some(3),
        32 => Some(4),
        _ => None,
    }
}

impl Graphics {
    /// Called at `ESC _`.
    pub fn apc_start(&mut self) {
        let limit = if self.enabled { self.budget } else { 0 };
        self.apc.start(limit);
    }

    pub fn apc_put(&mut self, b: u8) {
        self.apc.put(b);
    }

    /// The string was cancelled (CAN, SUB): nothing runs.
    pub fn apc_cancel(&mut self) {
        self.apc.cancel();
    }

    /// The string ended: runs the command.
    pub fn apc_end(&mut self, a: &Anchor) -> Output {
        let Some(raw) = self.apc.finish() else {
            return Output::default();
        };
        if !self.enabled {
            return Output::default();
        }
        let cmd = parse_control(&raw.control);
        if let Some(mut t) = self.pending.take() {
            // A chunk of the running transfer: only `m` and `q` matter.
            if raw.overflow || raw.bad_base64 || t.data.len() + raw.data.len() > self.budget {
                return self.error(&t.cmd, "EINVAL:Bad or oversized chunk");
            }
            t.data.extend_from_slice(&raw.data);
            if cmd.quiet != 0 {
                t.cmd.quiet = cmd.quiet;
            }
            if cmd.more {
                self.pending = Some(t);
                return Output::default();
            }
            return self.run(t.cmd, t.data, a);
        }
        if raw.overflow {
            return self.error(
                &cmd,
                "ENOMEM:Payload is larger than the graphics memory limit",
            );
        }
        if raw.bad_base64 {
            return self.error(&cmd, "EINVAL:Payload is not valid base64");
        }
        if cmd.more && matches!(cmd.action, b't' | b'T') {
            self.pending = Some(Transfer {
                cmd,
                data: raw.data,
            });
            return Output::default();
        }
        self.run(cmd, raw.data, a)
    }

    fn run(&mut self, cmd: Cmd, data: Vec<u8>, a: &Anchor) -> Output {
        match cmd.action {
            b't' => self.transmit(cmd, data, a, false),
            b'T' => self.transmit(cmd, data, a, true),
            b'p' => self.display(&cmd, a),
            b'q' => self.query(&cmd, data),
            b'd' => {
                self.delete(&cmd, a);
                Output::default()
            }
            _ => self.error(&cmd, "ENOTSUP:Animation is not supported"),
        }
    }

    // ----- replies -----

    fn reply(&self, cmd: &Cmd, id: u32, number: u32, message: &str, ok: bool) -> Output {
        let silenced = if ok { cmd.quiet >= 1 } else { cmd.quiet >= 2 };
        if silenced || (id == 0 && number == 0) {
            return Output::default();
        }
        let mut s = format!("\x1b_Gi={id}");
        if number != 0 {
            s.push_str(&format!(",I={number}"));
        }
        if cmd.pid != 0 {
            s.push_str(&format!(",p={}", cmd.pid));
        }
        s.push(';');
        s.push_str(message);
        s.push_str("\x1b\\");
        Output {
            reply: s.into_bytes(),
            advance: None,
        }
    }

    fn error(&self, cmd: &Cmd, message: &str) -> Output {
        self.reply(cmd, cmd.id, cmd.number, message, false)
    }

    // ----- decoding -----

    /// Decodes the payload of a transmit or query command into `(width, height, rgba)`.
    fn decode(&self, cmd: &Cmd, data: Vec<u8>) -> Result<(u32, u32, Vec<u8>), &'static str> {
        if cmd.medium != b'd' {
            return Err("ENOTSUP:Only direct transmission (t=d) is supported");
        }
        let max_pixels = self.budget / 4;
        let data = if cmd.compression == b'z' {
            // A raw image is as long as its size says; a PNG can not be longer than the limit.
            let cap = match raw_channels(cmd.format) {
                Some(ch) => (cmd.width as usize)
                    .saturating_mul(cmd.height as usize)
                    .saturating_mul(ch)
                    .min(self.budget),
                None => self.budget,
            };
            inflate::zlib_decompress(&data, cap).map_err(|_| "EINVAL:Bad zlib data")?
        } else if cmd.compression != 0 {
            return Err("EINVAL:Unknown compression");
        } else {
            data
        };
        if cmd.format == 100 {
            let img = png::decode(&data, max_pixels).map_err(|e| match e {
                png::Error::Size => "EFBIG:PNG image is too large",
                _ => "EBADPNG:Could not decode the PNG data",
            })?;
            return Ok((img.width, img.height, img.rgba));
        }
        let Some(ch) = raw_channels(cmd.format) else {
            return Err("EINVAL:Unsupported pixel format");
        };
        let (w, h) = (cmd.width as usize, cmd.height as usize);
        if w == 0 || h == 0 || w > png::MAX_SIDE as usize || h > png::MAX_SIDE as usize {
            return Err(
                "EINVAL:The image width and height (s, v) are required and must be at most 16384",
            );
        }
        if w * h > max_pixels {
            return Err("EFBIG:Image is larger than the graphics memory limit");
        }
        let need = w * h * ch;
        if data.len() < need {
            return Err("ENODATA:Not enough image data");
        }
        let rgba = if ch == 4 {
            let mut d = data;
            d.truncate(need);
            d
        } else {
            let mut out = Vec::with_capacity(w * h * 4);
            for px in data[..need].chunks_exact(3) {
                out.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
            out
        };
        Ok((cmd.width, cmd.height, rgba))
    }

    // ----- actions -----

    fn query(&mut self, cmd: &Cmd, data: Vec<u8>) -> Output {
        match self.decode(cmd, data) {
            Ok(_) => self.reply(cmd, cmd.id, cmd.number, "OK", true),
            Err(e) => self.error(cmd, e),
        }
    }

    fn transmit(&mut self, cmd: Cmd, data: Vec<u8>, a: &Anchor, show: bool) -> Output {
        if cmd.id != 0 && cmd.number != 0 {
            return self.error(&cmd, "EINVAL:Cannot specify both i and I");
        }
        if show && cmd.unicode {
            return self.error(&cmd, "ENOTSUP:Unicode placeholders are not supported");
        }
        let (w, h, rgba) = match self.decode(&cmd, data) {
            Ok(v) => v,
            Err(e) => return self.error(&cmd, e),
        };
        let id = if cmd.number != 0 {
            self.id_for_number()
        } else {
            cmd.id
        };
        let img = self.new_image(id, cmd.number, (w, h), rgba);
        let id = img.id;
        if let Err(e) = self.store_image(img) {
            return self.error(&cmd, e);
        }
        let named = cmd.id != 0 || cmd.number != 0;
        let mut out = Output::default();
        if show {
            match self.show(id, &cmd, a) {
                Ok(advance) => out.advance = advance,
                Err(e) => return self.reply(&cmd, id, cmd.number, e, false),
            }
        }
        if named {
            out.reply = self.reply(&cmd, id, cmd.number, "OK", true).reply;
        }
        out
    }

    fn display(&mut self, cmd: &Cmd, a: &Anchor) -> Output {
        if cmd.unicode {
            return self.error(cmd, "ENOTSUP:Unicode placeholders are not supported");
        }
        let id = if cmd.number != 0 && cmd.id == 0 {
            self.images
                .iter()
                .filter(|i| i.number == cmd.number)
                .max_by_key(|i| i.last_used)
                .map(|i| i.id)
        } else {
            self.image(cmd.id).map(|i| i.id)
        };
        let Some(id) = id else {
            return self.error(cmd, "ENOENT:Image not found");
        };
        match self.show(id, cmd, a) {
            Ok(advance) => {
                let mut out = self.reply(cmd, id, cmd.number, "OK", true);
                out.advance = advance;
                out
            }
            Err(e) => self.reply(cmd, id, cmd.number, e, false),
        }
    }

    /// Places image `id` as `cmd` says and returns the cursor movement.
    fn show(&mut self, id: u32, cmd: &Cmd, a: &Anchor) -> Result<Option<Advance>, &'static str> {
        let spec = PlaceSpec {
            image: id,
            id: cmd.pid,
            src: (cmd.x, cmd.y, cmd.w, cmd.h),
            x_off: cmd.x_off,
            y_off: cmd.y_off,
            cols: cmd.cols,
            rows: cmd.rows,
            z: cmd.z,
        };
        let p = self.place(a, &spec)?;
        if cmd.no_cursor {
            return Ok(None);
        }
        Ok(Some(Advance {
            down: p.rows.saturating_sub(1),
            right: Some(p.cols),
        }))
    }

    // ----- delete -----

    fn delete(&mut self, cmd: &Cmd, a: &Anchor) {
        let lower = cmd.delete.to_ascii_lowercase();
        let free = cmd.delete.is_ascii_uppercase();
        let alt = a.alt;
        let (first, last) = (a.top, a.top + u64::from(a.rows).saturating_sub(1));
        let on_screen =
            move |p: &super::Placement| p.alt == alt && p.line <= last && p.last_line() >= first;
        // The image a number names: the newest one.
        let by_number = |g: &Graphics| {
            g.images
                .iter()
                .filter(|i| i.number == cmd.number)
                .max_by_key(|i| i.last_used)
                .map(|i| i.id)
        };
        let cell = |x: u32, y: u32| (a.top + u64::from(y.max(1)) - 1, x.max(1) - 1);
        // Images a deletion by id or number names are freed (`I`, `N`) even without placements.
        let mut touched: Vec<u32> = match lower {
            b'i' => vec![cmd.id],
            b'n' => by_number(self).into_iter().collect(),
            _ => Vec::new(),
        };
        let mut selected: Box<dyn FnMut(&super::Placement) -> bool> = match lower {
            b'a' => Box::new(on_screen),
            b'i' => {
                let (id, pid) = (cmd.id, cmd.pid);
                Box::new(move |p| p.alt == alt && p.image == id && (pid == 0 || p.id == pid))
            }
            b'n' => {
                let (id, pid) = (by_number(self), cmd.pid);
                Box::new(move |p| p.alt == alt && Some(p.image) == id && (pid == 0 || p.id == pid))
            }
            b'c' => {
                let (line, col) = (a.line(), a.col);
                Box::new(move |p| p.alt == alt && p.covers_cell(line, col))
            }
            b'p' => {
                let (line, col) = cell(cmd.x, cmd.y);
                Box::new(move |p| p.alt == alt && p.covers_cell(line, col))
            }
            b'q' => {
                let (line, col) = cell(cmd.x, cmd.y);
                let z = cmd.z;
                Box::new(move |p| p.alt == alt && p.z == z && p.covers_cell(line, col))
            }
            b'x' => {
                let col = cmd.x.max(1) - 1;
                Box::new(move |p| on_screen(p) && (p.col..p.col + p.cols.max(1)).contains(&col))
            }
            b'y' => {
                let line = a.top + u64::from(cmd.y.max(1)) - 1;
                Box::new(move |p| p.alt == alt && (p.line..=p.last_line()).contains(&line))
            }
            b'z' => {
                let z = cmd.z;
                Box::new(move |p| on_screen(p) && p.z == z)
            }
            b'r' => {
                let (lo, hi) = (cmd.x, cmd.y);
                Box::new(move |p| p.alt == alt && p.image >= lo && p.image <= hi)
            }
            _ => return,
        };
        let mut picked: Vec<u64> = Vec::new();
        for p in &self.placements {
            if selected(p) {
                picked.push(p.seq);
                touched.push(p.image);
            }
        }
        // `r` also frees data of images that have no placement at all.
        let ranged = lower == b'r';
        drop(selected);
        if !picked.is_empty() {
            self.remove_placements(|p| picked.contains(&p.seq));
        }
        if free {
            touched.sort_unstable();
            touched.dedup();
            for id in touched {
                if !self.placements.iter().any(|p| p.image == id) {
                    self.remove_image(id);
                }
            }
            if ranged {
                let (lo, hi) = (cmd.x, cmd.y);
                let ids: Vec<u32> = self
                    .images
                    .iter()
                    .filter(|i| {
                        i.id >= lo && i.id <= hi && !self.placements.iter().any(|p| p.image == i.id)
                    })
                    .map(|i| i.id)
                    .collect();
                for id in ids {
                    self.remove_image(id);
                }
            }
        }
    }
}
