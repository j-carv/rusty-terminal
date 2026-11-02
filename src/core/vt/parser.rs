//! VT state machine, Paul Williams style (<https://vt100.net/emu/dec_ansi_parser>).
//!
//! The parser is byte oriented and keeps all its state between calls, so input can be
//! split anywhere (inside UTF-8 sequences and inside escape sequences). In the ground
//! state it decodes UTF-8 (invalid input yields U+FFFD, one per maximal invalid prefix,
//! like `String::from_utf8_lossy`). Decoded C1 controls (U+0080..U+009F) act as 8-bit
//! controls; raw 0x80..0x9F bytes are never controls because they are UTF-8 continuation bytes.

/// Most parameter values (including subparameters) kept for one sequence; extras are dropped.
pub const MAX_PARAMS: usize = 32;
/// Most intermediate bytes (including a private marker) kept; more makes the sequence ignored.
pub const MAX_INTERMEDIATES: usize = 3;
/// Longest OSC payload kept, in bytes; the rest is dropped.
pub const MAX_OSC_LEN: usize = 1 << 20;
/// Parts an OSC string is split into at `;`. The last one keeps the rest of the string, `;`
/// included (the handlers join what follows their fixed parameters anyway): a megabyte of
/// separators would otherwise be a list of a million slices.
pub const MAX_OSC_PARTS: usize = 64;

/// CSI / DCS parameters: groups separated by `;`, each holding one or more values
/// separated by `:` (subparameters). Missing values read as 0. Values saturate at 65535.
#[derive(Clone, Debug)]
pub struct Params {
    values: [u16; MAX_PARAMS],
    starts: [u8; MAX_PARAMS],
    used: usize,
    groups: usize,
}

impl Default for Params {
    fn default() -> Self {
        Self::new()
    }
}

impl Params {
    pub const fn new() -> Self {
        Params {
            values: [0; MAX_PARAMS],
            starts: [0; MAX_PARAMS],
            used: 0,
            groups: 0,
        }
    }

    fn clear(&mut self) {
        self.used = 0;
        self.groups = 0;
    }

    #[inline(always)]
    fn push_group(&mut self, v: u16) {
        if self.used < MAX_PARAMS {
            self.values[self.used] = v;
            self.starts[self.groups] = self.used as u8;
            self.used += 1;
            self.groups += 1;
        }
    }

    fn push_sub(&mut self, v: u16) {
        if self.groups == 0 {
            self.push_group(v);
        } else if self.used < MAX_PARAMS {
            self.values[self.used] = v;
            self.used += 1;
        }
    }

    /// Number of `;`-separated groups.
    pub fn len(&self) -> usize {
        self.groups
    }

    pub fn is_empty(&self) -> bool {
        self.groups == 0
    }

    /// Values of group `i` (first value, then subparameters); empty if there is no such group.
    #[inline(always)]
    pub fn group(&self, i: usize) -> &[u16] {
        if i >= self.groups {
            return &[];
        }
        let start = self.starts[i] as usize;
        let end = if i + 1 < self.groups {
            self.starts[i + 1] as usize
        } else {
            self.used
        };
        &self.values[start..end]
    }

    pub fn iter(&self) -> impl Iterator<Item = &[u16]> {
        (0..self.groups).map(|i| self.group(i))
    }

    /// First value of group `i`, 0 when missing.
    #[inline(always)]
    pub fn raw(&self, i: usize) -> u16 {
        self.group(i).first().copied().unwrap_or(0)
    }

    /// First value of group `i`, or `default` when missing or 0 (the usual VT convention).
    #[inline(always)]
    pub fn arg(&self, i: usize, default: usize) -> usize {
        match self.raw(i) {
            0 => default,
            v => v as usize,
        }
    }
}

/// Receiver of parser actions.
pub trait Perform {
    /// A printable character (already UTF-8 decoded).
    fn print(&mut self, c: char);
    /// A run of printable ASCII bytes (0x20..=0x7E), equivalent to calling `print` for each
    /// one. The parser uses it in the ground state so a receiver can handle the whole run
    /// at once.
    fn print_ascii(&mut self, run: &[u8]) {
        for &b in run {
            self.print(b as char);
        }
    }
    /// A C0 control (or a decoded C1 control is routed through `esc_dispatch`).
    fn execute(&mut self, byte: u8);
    /// A complete CSI sequence. A private marker (`<=>?`) is the first intermediate.
    fn csi_dispatch(&mut self, params: &Params, intermediates: &[u8], action: u8);
    fn esc_dispatch(&mut self, intermediates: &[u8], byte: u8);
    /// `params` is the OSC payload split on `;`.
    fn osc_dispatch(&mut self, params: &[&[u8]], bell_terminated: bool);
    fn dcs_hook(&mut self, _params: &Params, _intermediates: &[u8], _action: u8) {}
    fn dcs_put(&mut self, _byte: u8) {}
    fn dcs_unhook(&mut self) {}
    /// An APC string starts (`ESC _`); its bytes follow through `apc_put`.
    fn apc_start(&mut self) {}
    fn apc_put(&mut self, _byte: u8) {}
    /// The APC string ended; `cancelled` is true for CAN / SUB.
    fn apc_end(&mut self, _cancelled: bool) {}
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Ground,
    Escape,
    EscapeIntermediate,
    CsiEntry,
    CsiParam,
    CsiIntermediate,
    CsiIgnore,
    DcsEntry,
    DcsParam,
    DcsIntermediate,
    DcsPassthrough,
    DcsIgnore,
    OscString,
    SosPmApcString,
    ApcString,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sep {
    Group,
    Sub,
}

pub struct Parser {
    state: State,
    params: Params,
    /// Value being accumulated and whether any digit / separator was seen for this sequence.
    acc: u32,
    started: bool,
    next_sep: Sep,
    inter: [u8; MAX_INTERMEDIATES],
    n_inter: usize,
    /// Set when the sequence must not be dispatched (too many intermediates).
    ignore: bool,
    osc: Vec<u8>,
    /// The previous byte inside a sequence was 0xC2, the lead of U+0080..U+009F: a following
    /// 0x9C is the UTF-8 form of ST, which ends any string.
    c2: bool,
    /// A 0xC2 inside an APC string was not passed on yet (see `apc_byte`).
    apc_c2: bool,
    // UTF-8 decoder (WHATWG algorithm).
    needed: u8,
    seen: u8,
    cp: u32,
    lower: u8,
    upper: u8,
}

/// Decodes the multi-byte UTF-8 character at the start of `bytes` (same acceptance rules
/// as the byte-wise decoder: no overlong forms, surrogates or values above U+10FFFF).
/// Returns the code point and its length, or `None` when it is not a complete valid one.
fn decode_whole(bytes: &[u8]) -> Option<(u32, usize)> {
    let cont = |i: usize, lo: u8, hi: u8| bytes.get(i).filter(|b| (lo..=hi).contains(b));
    let tail = |i: usize| cont(i, 0x80, 0xBF).map(|b| u32::from(b & 0x3F));
    match *bytes.first()? {
        b @ 0xC2..=0xDF => Some((u32::from(b & 0x1F) << 6 | tail(1)?, 2)),
        b @ 0xE0..=0xEF => {
            let (lo, hi) = match b {
                0xE0 => (0xA0, 0xBF),
                0xED => (0x80, 0x9F),
                _ => (0x80, 0xBF),
            };
            let second = u32::from(cont(1, lo, hi)? & 0x3F);
            Some(((u32::from(b & 0x0F) << 12) | second << 6 | tail(2)?, 3))
        }
        b @ 0xF0..=0xF4 => {
            let (lo, hi) = match b {
                0xF0 => (0x90, 0xBF),
                0xF4 => (0x80, 0x8F),
                _ => (0x80, 0xBF),
            };
            let second = u32::from(cont(1, lo, hi)? & 0x3F);
            let cp = (u32::from(b & 0x07) << 18) | second << 12 | tail(2)? << 6 | tail(3)?;
            Some((cp, 4))
        }
        _ => None,
    }
}

/// Length of the leading run of printable ASCII (0x20..=0x7E).
fn ascii_run_len(bytes: &[u8]) -> usize {
    const ONES: u64 = 0x0101_0101_0101_0101;
    const HIGH: u64 = 0x8080_8080_8080_8080;
    let mut i = 0;
    // Eight bytes at a time. In `x`, a byte is flagged (its high bit set in `bad`) when it is
    // below 0x20 (the subtraction wraps to 0xE0 or more and the byte has no high bit) or when
    // it is 0x7F or more (0x80 or more have the high bit; 0x7F plus one has it). A borrow or a
    // carry only reaches bytes above one that is already flagged, so the lowest flagged byte
    // is exact.
    while let Some(chunk) = bytes.get(i..i + 8) {
        let x = u64::from_le_bytes(chunk.try_into().expect("eight bytes"));
        let bad = ((x.wrapping_sub(ONES * 0x20) & !x) | x | x.wrapping_add(ONES)) & HIGH;
        if bad != 0 {
            return i + (bad.trailing_zeros() / 8) as usize;
        }
        i += 8;
    }
    while i < bytes.len() && (0x20..=0x7E).contains(&bytes[i]) {
        i += 1;
    }
    i
}

impl Default for Parser {
    fn default() -> Self {
        Self::new()
    }
}

impl Parser {
    pub fn new() -> Self {
        Parser {
            state: State::Ground,
            params: Params::new(),
            acc: 0,
            started: false,
            next_sep: Sep::Group,
            inter: [0; MAX_INTERMEDIATES],
            n_inter: 0,
            ignore: false,
            osc: Vec::new(),
            c2: false,
            apc_c2: false,
            needed: 0,
            seen: 0,
            cp: 0,
            lower: 0x80,
            upper: 0xBF,
        }
    }

    pub fn state(&self) -> State {
        self.state
    }

    /// Feeds bytes; actions go to `p`. State persists across calls.
    pub fn advance<P: Perform>(&mut self, bytes: &[u8], p: &mut P) {
        let mut i = 0;
        while i < bytes.len() {
            if self.state == State::Ground && self.needed == 0 {
                let run = ascii_run_len(&bytes[i..]);
                if run > 0 {
                    p.print_ascii(&bytes[i..i + run]);
                    i += run;
                    continue;
                }
                if let Some(n) = self.whole_char(&bytes[i..], p) {
                    i += n;
                    continue;
                }
            }
            self.byte(bytes[i], p);
            i += 1;
        }
    }

    /// Fast path of the ground state: decodes a complete, valid multi-byte character at
    /// the start of `bytes` without going through the byte-wise decoder. Returns the bytes
    /// consumed, or `None` (nothing consumed) when the input is not such a character, so
    /// the byte-wise decoder handles it, including every invalid or split sequence.
    fn whole_char<P: Perform>(&mut self, bytes: &[u8], p: &mut P) -> Option<usize> {
        let (cp, n) = decode_whole(bytes)?;
        if (0x80..=0x9F).contains(&cp) {
            self.c1(cp as u8, p);
        } else {
            p.print(char::from_u32(cp)?);
        }
        Some(n)
    }

    fn clear(&mut self) {
        self.params.clear();
        self.acc = 0;
        self.started = false;
        self.next_sep = Sep::Group;
        self.n_inter = 0;
        self.ignore = false;
    }

    fn collect(&mut self, b: u8) {
        if self.n_inter < MAX_INTERMEDIATES {
            self.inter[self.n_inter] = b;
            self.n_inter += 1;
        } else {
            self.ignore = true;
        }
    }

    #[inline(always)]
    fn commit_param(&mut self) {
        let v = self.acc.min(u16::MAX as u32) as u16;
        match self.next_sep {
            Sep::Group => self.params.push_group(v),
            Sep::Sub => self.params.push_sub(v),
        }
        self.acc = 0;
    }

    /// Handles `0-9 ; :` in a parameter state.
    #[inline(always)]
    fn param(&mut self, b: u8) {
        self.started = true;
        match b {
            b'0'..=b'9' => self.acc = (self.acc * 10 + (b - b'0') as u32).min(u16::MAX as u32),
            b';' => {
                self.commit_param();
                self.next_sep = Sep::Group;
            }
            _ => {
                self.commit_param();
                self.next_sep = Sep::Sub;
            }
        }
    }

    /// Finishes the parameter list before a dispatch.
    #[inline(always)]
    fn finish_params(&mut self) {
        if self.started {
            self.commit_param();
        }
    }

    fn byte<P: Perform>(&mut self, b: u8, p: &mut P) {
        if self.state == State::Ground {
            self.c2 = false;
            self.ground(b, p);
            return;
        }
        let after_c2 = std::mem::replace(&mut self.c2, b == 0xC2);
        match b {
            0x18 | 0x1A => {
                self.leave_string(p, false);
                self.state = State::Ground;
            }
            0x1B => {
                self.leave_string(p, true);
                self.clear();
                self.state = State::Escape;
            }
            0x9C if after_c2 && self.in_string() => {
                // U+009C (ST). The lead byte went into the OSC buffer already (unless it was full).
                if self.state == State::OscString && self.osc.last() == Some(&0xC2) {
                    self.osc.pop();
                }
                self.leave_string(p, true);
                self.state = State::Ground;
            }
            _ => self.in_sequence(b, p),
        }
    }

    /// DCS, OSC, SOS, PM and APC states: the ones a string terminator ends.
    fn in_string(&self) -> bool {
        matches!(
            self.state,
            State::OscString
                | State::DcsEntry
                | State::DcsParam
                | State::DcsIntermediate
                | State::DcsPassthrough
                | State::DcsIgnore
                | State::SosPmApcString
                | State::ApcString
        )
    }

    /// Exit actions of the string states. `finish` dispatches the OSC (ESC \ terminator);
    /// CAN / SUB abandon it.
    fn leave_string<P: Perform>(&mut self, p: &mut P, finish: bool) {
        match self.state {
            State::OscString => {
                if finish {
                    self.dispatch_osc(p, false);
                } else {
                    self.reset_osc();
                }
            }
            State::DcsPassthrough => p.dcs_unhook(),
            State::ApcString => p.apc_end(!finish),
            _ => {}
        }
    }

    fn reset_osc(&mut self) {
        if self.osc.capacity() > 1 << 16 {
            self.osc = Vec::new();
        } else {
            self.osc.clear();
        }
    }

    fn dispatch_osc<P: Perform>(&mut self, p: &mut P, bell: bool) {
        let parts: Vec<&[u8]> = self.osc.splitn(MAX_OSC_PARTS, |&b| b == b';').collect();
        p.osc_dispatch(&parts, bell);
        drop(parts);
        self.reset_osc();
    }

    // ----- ground state and UTF-8 -----

    fn ground<P: Perform>(&mut self, b: u8, p: &mut P) {
        if self.needed == 0 {
            match b {
                0x00..=0x7F => self.ascii(b, p),
                0xC2..=0xDF => self.start_utf8(1, b & 0x1F),
                0xE0..=0xEF => {
                    if b == 0xE0 {
                        self.lower = 0xA0;
                    } else if b == 0xED {
                        self.upper = 0x9F;
                    }
                    self.start_utf8(2, b & 0x0F);
                }
                0xF0..=0xF4 => {
                    if b == 0xF0 {
                        self.lower = 0x90;
                    } else if b == 0xF4 {
                        self.upper = 0x8F;
                    }
                    self.start_utf8(3, b & 0x07);
                }
                _ => p.print('\u{FFFD}'),
            }
            return;
        }
        if b < self.lower || b > self.upper {
            self.reset_utf8();
            p.print('\u{FFFD}');
            self.ground(b, p);
            return;
        }
        self.lower = 0x80;
        self.upper = 0xBF;
        self.cp = (self.cp << 6) | (b & 0x3F) as u32;
        self.seen += 1;
        if self.seen == self.needed {
            let cp = self.cp;
            self.reset_utf8();
            // The ranges checked above guarantee a valid scalar value.
            let c = char::from_u32(cp).unwrap_or('\u{FFFD}');
            if (0x80..=0x9F).contains(&cp) {
                self.c1(cp as u8, p);
            } else {
                p.print(c);
            }
        }
    }

    fn start_utf8(&mut self, needed: u8, cp: u8) {
        self.needed = needed;
        self.seen = 0;
        self.cp = cp as u32;
    }

    fn reset_utf8(&mut self) {
        self.needed = 0;
        self.seen = 0;
        self.cp = 0;
        self.lower = 0x80;
        self.upper = 0xBF;
    }

    fn ascii<P: Perform>(&mut self, b: u8, p: &mut P) {
        match b {
            0x1B => {
                self.clear();
                self.state = State::Escape;
            }
            0x20..=0x7E => p.print(b as char),
            0x7F | 0x18 | 0x1A => {}
            _ => p.execute(b),
        }
    }

    /// A decoded C1 control (U+0080..U+009F) in the ground state.
    fn c1<P: Perform>(&mut self, c: u8, p: &mut P) {
        self.c2 = false;
        match c {
            0x90 => {
                self.clear();
                self.state = State::DcsEntry;
            }
            0x9B => {
                self.clear();
                self.state = State::CsiEntry;
            }
            0x9D => {
                self.reset_osc();
                self.state = State::OscString;
            }
            0x9F => self.start_apc(p),
            0x98 | 0x9E => self.state = State::SosPmApcString,
            0x84 => p.esc_dispatch(&[], b'D'),
            0x85 => p.esc_dispatch(&[], b'E'),
            0x88 => p.esc_dispatch(&[], b'H'),
            0x8D => p.esc_dispatch(&[], b'M'),
            _ => {}
        }
    }

    // ----- escape sequences -----

    fn in_sequence<P: Perform>(&mut self, b: u8, p: &mut P) {
        match self.state {
            State::Escape => self.escape(b, p),
            State::EscapeIntermediate => self.escape_intermediate(b, p),
            State::CsiEntry => self.csi_entry(b, p),
            State::CsiParam => self.csi_param(b, p),
            State::CsiIntermediate => self.csi_intermediate(b, p),
            State::CsiIgnore => match b {
                0x00..=0x17 | 0x19 | 0x1C..=0x1F => p.execute(b),
                0x40..=0x7E => self.state = State::Ground,
                _ => {}
            },
            State::DcsEntry | State::DcsParam | State::DcsIntermediate => self.dcs_setup(b, p),
            State::DcsPassthrough => {
                if b != 0x7F {
                    p.dcs_put(b);
                }
            }
            State::DcsIgnore | State::SosPmApcString => {}
            State::ApcString => self.apc_byte(b, p),
            State::OscString => self.osc_byte(b, p),
            State::Ground => {}
        }
    }

    fn escape<P: Perform>(&mut self, b: u8, p: &mut P) {
        match b {
            0x00..=0x17 | 0x19 | 0x1C..=0x1F => p.execute(b),
            0x20..=0x2F => {
                self.collect(b);
                self.state = State::EscapeIntermediate;
            }
            0x50 => self.state = State::DcsEntry,
            0x5F => self.start_apc(p),
            0x58 | 0x5E => self.state = State::SosPmApcString,
            0x5B => self.state = State::CsiEntry,
            0x5D => {
                self.reset_osc();
                self.state = State::OscString;
            }
            0x30..=0x7E => self.esc_dispatch(b, p),
            0x7F => {}
            _ => {
                // A stray non-ASCII byte: drop the escape and treat it as text.
                self.state = State::Ground;
                self.ground(b, p);
            }
        }
    }

    fn escape_intermediate<P: Perform>(&mut self, b: u8, p: &mut P) {
        match b {
            0x00..=0x17 | 0x19 | 0x1C..=0x1F => p.execute(b),
            0x20..=0x2F => self.collect(b),
            0x30..=0x7E => self.esc_dispatch(b, p),
            0x7F => {}
            _ => {
                self.state = State::Ground;
                self.ground(b, p);
            }
        }
    }

    fn esc_dispatch<P: Perform>(&mut self, b: u8, p: &mut P) {
        if !self.ignore {
            p.esc_dispatch(&self.inter[..self.n_inter], b);
        }
        self.state = State::Ground;
    }

    // ----- CSI -----

    fn csi_dispatch<P: Perform>(&mut self, b: u8, p: &mut P) {
        self.finish_params();
        if !self.ignore {
            p.csi_dispatch(&self.params, &self.inter[..self.n_inter], b);
        }
        self.state = State::Ground;
    }

    fn csi_entry<P: Perform>(&mut self, b: u8, p: &mut P) {
        match b {
            0x00..=0x17 | 0x19 | 0x1C..=0x1F => p.execute(b),
            0x20..=0x2F => {
                self.collect(b);
                self.state = State::CsiIntermediate;
            }
            0x30..=0x3B => {
                self.param(b);
                self.state = State::CsiParam;
            }
            0x3C..=0x3F => {
                self.collect(b);
                self.state = State::CsiParam;
            }
            0x40..=0x7E => self.csi_dispatch(b, p),
            0x7F => {}
            _ => self.state = State::CsiIgnore,
        }
    }

    fn csi_param<P: Perform>(&mut self, b: u8, p: &mut P) {
        match b {
            0x00..=0x17 | 0x19 | 0x1C..=0x1F => p.execute(b),
            0x20..=0x2F => {
                self.collect(b);
                self.state = State::CsiIntermediate;
            }
            0x30..=0x3B => self.param(b),
            0x3C..=0x3F => self.state = State::CsiIgnore,
            0x40..=0x7E => self.csi_dispatch(b, p),
            0x7F => {}
            _ => self.state = State::CsiIgnore,
        }
    }

    fn csi_intermediate<P: Perform>(&mut self, b: u8, p: &mut P) {
        match b {
            0x00..=0x17 | 0x19 | 0x1C..=0x1F => p.execute(b),
            0x20..=0x2F => self.collect(b),
            0x30..=0x3F => self.state = State::CsiIgnore,
            0x40..=0x7E => self.csi_dispatch(b, p),
            0x7F => {}
            _ => self.state = State::CsiIgnore,
        }
    }

    // ----- DCS (passed to the handler, which ignores it) -----

    fn dcs_setup<P: Perform>(&mut self, b: u8, p: &mut P) {
        match (self.state, b) {
            (_, 0x00..=0x17 | 0x19 | 0x1C..=0x1F | 0x7F) => {}
            (State::DcsEntry | State::DcsParam, 0x30..=0x3B) => {
                self.param(b);
                self.state = State::DcsParam;
            }
            (State::DcsEntry, 0x3C..=0x3F) => {
                self.collect(b);
                self.state = State::DcsParam;
            }
            (State::DcsParam | State::DcsIntermediate, 0x3C..=0x3F)
            | (State::DcsIntermediate, 0x30..=0x3B) => self.state = State::DcsIgnore,
            (_, 0x20..=0x2F) => {
                self.collect(b);
                self.state = State::DcsIntermediate;
            }
            (_, 0x40..=0x7E) => {
                self.finish_params();
                if self.ignore {
                    self.state = State::DcsIgnore;
                } else {
                    p.dcs_hook(&self.params, &self.inter[..self.n_inter], b);
                    self.state = State::DcsPassthrough;
                }
            }
            _ => self.state = State::DcsIgnore,
        }
    }

    // ----- APC (the kitty graphics protocol) -----

    fn start_apc<P: Perform>(&mut self, p: &mut P) {
        self.apc_c2 = false;
        self.state = State::ApcString;
        p.apc_start();
    }

    /// A byte of an APC string. A 0xC2 is held back one byte: followed by 0x9C it is the
    /// UTF-8 form of ST and not data.
    fn apc_byte<P: Perform>(&mut self, b: u8, p: &mut P) {
        if std::mem::take(&mut self.apc_c2) {
            p.apc_put(0xC2);
        }
        if b == 0xC2 {
            self.apc_c2 = true;
        } else {
            p.apc_put(b);
        }
    }

    // ----- OSC -----

    fn osc_byte<P: Perform>(&mut self, b: u8, p: &mut P) {
        match b {
            0x07 => {
                self.dispatch_osc(p, true);
                self.state = State::Ground;
            }
            0x00..=0x1F | 0x7F => {}
            _ => {
                if self.osc.len() < MAX_OSC_LEN {
                    self.osc.push(b);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The byte-at-a-time definition `ascii_run_len` replaces.
    fn ascii_run_len_reference(bytes: &[u8]) -> usize {
        bytes
            .iter()
            .position(|&b| !(0x20..=0x7E).contains(&b))
            .unwrap_or(bytes.len())
    }

    #[test]
    fn ascii_run_len_matches_the_byte_loop_for_every_byte_everywhere() {
        // Every byte value at every offset of runs of every length up to 20 (so the 8-byte
        // chunks, their boundaries and the tail all see it), over printable filler.
        for len in 0..=20usize {
            for at in 0..len {
                for b in 0..=255u8 {
                    let mut v = vec![b'a'; len];
                    v[at] = b;
                    assert_eq!(
                        ascii_run_len(&v),
                        ascii_run_len_reference(&v),
                        "{len} {at} {b}"
                    );
                }
            }
            let v = vec![b'~'; len];
            assert_eq!(ascii_run_len(&v), len);
        }
        // Bytes that carry borrows and carries into their neighbours, and pseudo-random mixes.
        for a in [0x00u8, 0x1F, 0x20, 0x7E, 0x7F, 0x80, 0xFF] {
            for b in [0x00u8, 0x1F, 0x20, 0x21, 0x7E, 0x7F, 0x80, 0xFF] {
                for c in [0x00u8, 0x20, 0x7E, 0xFF] {
                    let v = [b'x', a, b, c, b' ', a, c, b, b'y', a, b, c, b'z'];
                    for from in 0..v.len() {
                        assert_eq!(
                            ascii_run_len(&v[from..]),
                            ascii_run_len_reference(&v[from..])
                        );
                    }
                }
            }
        }
        let mut seed = 0x1234_5678_9ABC_DEF0u64;
        for _ in 0..20_000 {
            let len = (seed >> 60) as usize + 8;
            let v: Vec<u8> = (0..len)
                .map(|_| {
                    seed = seed
                        .wrapping_mul(6364136223846793005)
                        .wrapping_add(1442695040888963407);
                    // Mostly printable, sometimes anything.
                    if seed >> 61 == 0 {
                        (seed >> 33) as u8
                    } else {
                        0x20 + ((seed >> 33) % 0x5F) as u8
                    }
                })
                .collect();
            assert_eq!(ascii_run_len(&v), ascii_run_len_reference(&v));
        }
    }

    #[derive(Debug, PartialEq, Clone)]
    enum Ev {
        Print(char),
        Exec(u8),
        Csi(Vec<Vec<u16>>, Vec<u8>, u8),
        Esc(Vec<u8>, u8),
        Osc(Vec<Vec<u8>>, bool),
        Hook(Vec<Vec<u16>>, Vec<u8>, u8),
        Put(u8),
        Unhook,
    }

    #[derive(Default)]
    struct Rec(Vec<Ev>);

    impl Perform for Rec {
        fn print(&mut self, c: char) {
            self.0.push(Ev::Print(c));
        }
        fn execute(&mut self, b: u8) {
            self.0.push(Ev::Exec(b));
        }
        fn csi_dispatch(&mut self, p: &Params, i: &[u8], a: u8) {
            let groups = p.iter().map(|g| g.to_vec()).collect();
            self.0.push(Ev::Csi(groups, i.to_vec(), a));
        }
        fn esc_dispatch(&mut self, i: &[u8], b: u8) {
            self.0.push(Ev::Esc(i.to_vec(), b));
        }
        fn osc_dispatch(&mut self, p: &[&[u8]], bell: bool) {
            self.0
                .push(Ev::Osc(p.iter().map(|s| s.to_vec()).collect(), bell));
        }
        fn dcs_hook(&mut self, p: &Params, i: &[u8], a: u8) {
            let groups = p.iter().map(|g| g.to_vec()).collect();
            self.0.push(Ev::Hook(groups, i.to_vec(), a));
        }
        fn dcs_put(&mut self, b: u8) {
            self.0.push(Ev::Put(b));
        }
        fn dcs_unhook(&mut self) {
            self.0.push(Ev::Unhook);
        }
    }

    fn run(bytes: &[u8]) -> (Vec<Ev>, State) {
        let mut parser = Parser::new();
        let mut rec = Rec::default();
        parser.advance(bytes, &mut rec);
        (rec.0, parser.state())
    }

    fn run_split(bytes: &[u8], at: usize) -> Vec<Ev> {
        let mut parser = Parser::new();
        let mut rec = Rec::default();
        parser.advance(&bytes[..at], &mut rec);
        parser.advance(&bytes[at..], &mut rec);
        rec.0
    }

    fn csi(params: &[&[u16]], inter: &[u8], a: u8) -> Ev {
        Ev::Csi(
            params.iter().map(|g| g.to_vec()).collect(),
            inter.to_vec(),
            a,
        )
    }

    #[test]
    fn plain_text_and_controls() {
        let (ev, st) = run(b"a\x07b\r\n");
        assert_eq!(
            ev,
            [
                Ev::Print('a'),
                Ev::Exec(7),
                Ev::Print('b'),
                Ev::Exec(13),
                Ev::Exec(10)
            ]
        );
        assert_eq!(st, State::Ground);
    }

    #[test]
    fn csi_basic_and_defaults() {
        assert_eq!(run(b"\x1b[5A").0, [csi(&[&[5]], b"", b'A')]);
        assert_eq!(run(b"\x1b[m").0, [csi(&[], b"", b'm')]);
        // Trailing and leading empty parameters count as 0.
        assert_eq!(run(b"\x1b[;5H").0, [csi(&[&[0], &[5]], b"", b'H')]);
        assert_eq!(run(b"\x1b[1;H").0, [csi(&[&[1], &[0]], b"", b'H')]);
    }

    #[test]
    fn csi_subparams() {
        assert_eq!(
            run(b"\x1b[38:2::1:2:3;4m").0,
            [csi(&[&[38, 2, 0, 1, 2, 3], &[4]], b"", b'm')]
        );
        assert_eq!(run(b"\x1b[4:3m").0, [csi(&[&[4, 3]], b"", b'm')]);
    }

    #[test]
    fn csi_private_and_intermediates() {
        assert_eq!(run(b"\x1b[?25h").0, [csi(&[&[25]], b"?", b'h')]);
        assert_eq!(run(b"\x1b[2 q").0, [csi(&[&[2]], b" ", b'q')]);
        assert_eq!(run(b"\x1b[?2026$p").0, [csi(&[&[2026]], b"?$", b'p')]);
        assert_eq!(run(b"\x1b[!p").0, [csi(&[], b"!", b'p')]);
    }

    #[test]
    fn too_many_intermediates_is_ignored() {
        let (ev, st) = run(b"\x1b[ !\"#m");
        assert!(ev.is_empty());
        assert_eq!(st, State::Ground);
    }

    #[test]
    fn param_overflow_saturates() {
        assert_eq!(run(b"\x1b[99999999999H").0, [csi(&[&[65535]], b"", b'H')]);
    }

    #[test]
    fn too_many_params_are_clamped() {
        let mut input = b"\x1b[".to_vec();
        for _ in 0..100 {
            input.extend_from_slice(b"1;");
        }
        input.push(b'm');
        let (ev, _) = run(&input);
        match &ev[0] {
            Ev::Csi(groups, _, b'm') => assert_eq!(groups.len(), MAX_PARAMS),
            other => panic!("unexpected {other:?}"),
        }
        // Subparameters count against the same limit.
        let mut input = b"\x1b[1".to_vec();
        for _ in 0..100 {
            input.extend_from_slice(b":2");
        }
        input.push(b'm');
        match &run(&input).0[0] {
            Ev::Csi(groups, _, b'm') => assert_eq!(groups[0].len(), MAX_PARAMS),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn private_marker_after_params_is_ignored_sequence() {
        let (ev, st) = run(b"\x1b[1?2hX");
        assert_eq!(ev, [Ev::Print('X')]);
        assert_eq!(st, State::Ground);
    }

    #[test]
    fn controls_inside_csi_execute() {
        let (ev, _) = run(b"\x1b[1\n;2H");
        assert_eq!(ev, [Ev::Exec(10), csi(&[&[1], &[2]], b"", b'H')]);
    }

    #[test]
    fn can_and_sub_abort_sequences() {
        let (ev, st) = run(b"\x1b[12\x18A");
        assert_eq!(ev, [Ev::Print('A')]);
        assert_eq!(st, State::Ground);
        let (ev, _) = run(b"\x1b]0;title\x1aB");
        assert_eq!(ev, [Ev::Print('B')]);
    }

    #[test]
    fn esc_restarts_a_sequence() {
        let (ev, _) = run(b"\x1b[1\x1b[2J");
        assert_eq!(ev, [csi(&[&[2]], b"", b'J')]);
    }

    #[test]
    fn esc_dispatch_forms() {
        assert_eq!(run(b"\x1b7").0, [Ev::Esc(vec![], b'7')]);
        assert_eq!(run(b"\x1b(0").0, [Ev::Esc(vec![b'('], b'0')]);
        assert_eq!(run(b"\x1b#8").0, [Ev::Esc(vec![b'#'], b'8')]);
        assert_eq!(run(b"\x1bc").0, [Ev::Esc(vec![], b'c')]);
    }

    #[test]
    fn osc_terminators() {
        let osc = |s: &[&[u8]], bell| Ev::Osc(s.iter().map(|x| x.to_vec()).collect(), bell);
        assert_eq!(run(b"\x1b]0;hi\x07").0, [osc(&[b"0", b"hi"], true)]);
        assert_eq!(
            run(b"\x1b]2;hi\x1b\\").0,
            [osc(&[b"2", b"hi"], false), Ev::Esc(vec![], b'\\')]
        );
        // UTF-8 payload passes through untouched.
        assert_eq!(
            run("\x1b]0;h\u{e9}\x07".as_bytes()).0,
            [osc(&[b"0", "h\u{e9}".as_bytes()], true)]
        );
    }

    #[test]
    fn osc_is_capped() {
        let mut input = b"\x1b]52;c;".to_vec();
        input.resize(input.len() + MAX_OSC_LEN + 1000, b'A');
        input.push(0x07);
        match &run(&input).0[0] {
            Ev::Osc(parts, true) => assert_eq!(parts[2].len(), MAX_OSC_LEN - 5),
            other => panic!("unexpected {:?}", other.clone()),
        }
    }

    #[test]
    fn dcs_is_passed_through_until_st() {
        let (ev, st) = run(b"\x1bP1;2$qdata\x1b\\Z");
        assert_eq!(
            ev,
            [
                Ev::Hook(vec![vec![1], vec![2]], vec![b'$'], b'q'),
                Ev::Put(b'd'),
                Ev::Put(b'a'),
                Ev::Put(b't'),
                Ev::Put(b'a'),
                Ev::Unhook,
                Ev::Esc(vec![], b'\\'),
                Ev::Print('Z')
            ]
        );
        assert_eq!(st, State::Ground);
    }

    #[test]
    fn sos_pm_apc_are_swallowed() {
        let (ev, _) = run(b"\x1b_Gsomething\x07 more\x1b\\ok");
        assert_eq!(ev, [Ev::Esc(vec![], b'\\'), Ev::Print('o'), Ev::Print('k')]);
        assert_eq!(run(b"\x1bXjunk\x1b\\").0, [Ev::Esc(vec![], b'\\')]);
    }

    #[test]
    fn c1_controls_from_utf8() {
        // U+009B (C2 9B) is CSI; U+0085 is NEL.
        assert_eq!(run(b"\xc2\x9b5A").0, [csi(&[&[5]], b"", b'A')]);
        assert_eq!(run(b"\xc2\x85").0, [Ev::Esc(vec![], b'E')]);
        // Raw 0x9B is an invalid UTF-8 byte, not CSI.
        assert_eq!(
            run(b"\x9b5A").0,
            [Ev::Print('\u{FFFD}'), Ev::Print('5'), Ev::Print('A')]
        );
    }

    fn printed(ev: &[Ev]) -> String {
        ev.iter()
            .map(|e| match e {
                Ev::Print(c) => *c,
                other => panic!("not a print: {other:?}"),
            })
            .collect()
    }

    #[test]
    fn utf8_split_at_every_boundary() {
        let text = "a\u{e9}\u{4e2d}\u{1F600}z\u{10FFFF}";
        let bytes = text.as_bytes();
        for at in 0..=bytes.len() {
            assert_eq!(printed(&run_split(bytes, at)), text, "split at {at}");
        }
        // Byte by byte, too.
        let mut parser = Parser::new();
        let mut rec = Rec::default();
        for b in bytes {
            parser.advance(&[*b], &mut rec);
        }
        assert_eq!(printed(&rec.0), text);
    }

    #[test]
    fn csi_split_at_every_boundary() {
        let seq = b"x\x1b[38:2::10:20:30;1m\x1b]0;t\x07y";
        let whole = run(seq).0;
        for at in 0..=seq.len() {
            assert_eq!(run_split(seq, at), whole, "split at {at}");
        }
    }

    #[test]
    fn invalid_utf8_matches_lossy_decoding() {
        // Keep away from C0, DEL and C2 (C1 controls): only the decoding is under test.
        let mut rng = 0x2545F4914F6CDD1Du64;
        let mut next = move || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };
        let pool: Vec<u8> = (0x20u8..0x7F)
            .chain(0x80..=0xFF)
            .filter(|&b| b != 0xC2)
            .collect();
        for _ in 0..2000 {
            let len = (next() % 12) as usize + 1;
            let mut bytes: Vec<u8> = (0..len)
                .map(|_| pool[(next() % pool.len() as u64) as usize])
                .collect();
            // A trailing ASCII byte flushes an incomplete sequence, like end of input for lossy.
            bytes.push(b'Z');
            let expect: String = String::from_utf8_lossy(&bytes).into_owned();
            let (ev, _) = run(&bytes);
            assert_eq!(printed(&ev), expect, "input {bytes:02x?}");
        }
    }

    /// The whole-character and ASCII-run fast paths must produce the events the byte-wise
    /// state machine produces, for any mix of text, controls and broken UTF-8.
    #[test]
    fn fast_paths_match_byte_by_byte_feeding() {
        let mut rng = 0x1357_9BDF_2468_ACE0u64;
        let mut next = move || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };
        let pieces: [&[u8]; 18] = [
            b"abc",
            b" ",
            b"\x1b[1m",
            b"\r\n",
            b"\xc3\xa9",
            b"\xe4\xb8\xad",
            b"\xf0\x9f\x98\x80",
            b"\xc2\x9b5A",
            b"\xc2\x85",
            b"\xc3",
            b"\xe4\xb8",
            b"\xf0\x9f",
            b"\x80",
            b"\xff",
            b"\xed\xa0\x80",
            b"\xc0\x80",
            b"\x1b",
            b"\x7f",
        ];
        for _ in 0..3000 {
            let mut input = Vec::new();
            for _ in 0..(next() % 12 + 1) {
                input.extend_from_slice(pieces[(next() % pieces.len() as u64) as usize]);
            }
            let mut parser = Parser::new();
            let mut slow = Rec::default();
            for b in &input {
                parser.advance(&[*b], &mut slow);
            }
            // A byte at a time never sees a run; compare with the whole input at once.
            let (whole, state) = run(&input);
            assert_eq!(whole, slow.0, "input {input:02x?}");
            assert_eq!(state, parser.state());
        }
    }

    /// Every encoding the decoder accepts is the one `char::from_u32` would give, and
    /// every other prefix is left to the byte-wise path.
    #[test]
    fn decode_whole_accepts_exactly_valid_utf8() {
        for cp in (0x80u32..0x110000)
            .step_by(7)
            .chain([0xD7FF, 0xE000, 0x10FFFF])
        {
            let Some(c) = char::from_u32(cp) else {
                continue;
            };
            let mut buf = [0u8; 4];
            let enc = c.encode_utf8(&mut buf).as_bytes();
            assert_eq!(decode_whole(enc), Some((cp, enc.len())), "U+{cp:04X}");
            assert_eq!(decode_whole(&enc[..enc.len() - 1]), None);
        }
        for bad in [
            &b"\xed\xa0\x80"[..],
            b"\xc0\x80",
            b"\xe0\x80\x80",
            b"\xf4\x90\x80\x80",
            b"\xf0\x80\x80\x80",
            b"\xc3(",
        ] {
            assert_eq!(decode_whole(bad), None, "{bad:02x?}");
        }
    }

    #[test]
    fn specific_invalid_utf8() {
        let (ev, _) = run(b"\xc3(");
        assert_eq!(ev, [Ev::Print('\u{FFFD}'), Ev::Print('(')]);
        let (ev, _) = run(b"\xe2\x82");
        assert_eq!(ev, []); // incomplete at the end: still waiting for more input
        let (ev, _) = run(b"\xe2\x82\x1b[A");
        assert_eq!(ev, [Ev::Print('\u{FFFD}'), csi(&[], b"", b'A')]);
        // Overlong, surrogate and out-of-range encodings.
        assert_eq!(printed(&run(b"\xc0\x80").0), "\u{FFFD}\u{FFFD}");
        assert_eq!(printed(&run(b"\xed\xa0\x80").0), "\u{FFFD}\u{FFFD}\u{FFFD}");
        assert_eq!(
            printed(&run(b"\xf4\x90\x80\x80").0),
            "\u{FFFD}\u{FFFD}\u{FFFD}\u{FFFD}"
        );
    }

    #[test]
    fn esc_in_ground_interrupts_utf8() {
        let (ev, _) = run(b"\xe4\xb8\x1b[A");
        assert_eq!(ev[0], Ev::Print('\u{FFFD}'));
        assert_eq!(ev[1], csi(&[], b"", b'A'));
    }

    #[test]
    fn non_ascii_in_csi_discards_the_sequence() {
        let (ev, st) = run("\x1b[1\u{e9}mX".as_bytes());
        assert_eq!(ev, [Ev::Print('X')]);
        assert_eq!(st, State::Ground);
    }

    #[test]
    fn utf8_st_ends_every_kind_of_string() {
        // U+009C is the UTF-8 form of ST (C2 9C); the string openers U+0090 / U+0098 /
        // U+009D / U+009E / U+009F used to swallow the rest of the stream without it.
        for open in [
            "\u{90}q",
            "\u{98}",
            "\u{9d}0;t",
            "\u{9e}",
            "\u{9f}Gx",
            "\x1bPq",
            "\x1b]0;t",
            "\x1b_",
            "\x1b^",
            "\x1bX",
        ] {
            let input = format!("{open}\u{9c}after");
            let (ev, st) = run(input.as_bytes());
            let prints: String = ev
                .iter()
                .filter_map(|e| if let Ev::Print(c) = e { Some(*c) } else { None })
                .collect();
            assert_eq!(prints, "after", "{open:?}: {ev:?}");
            assert_eq!(st, State::Ground, "{open:?}");
            // Cut anywhere (also between C2 and 9C): same events.
            for at in 0..input.len() {
                assert_eq!(run_split(input.as_bytes(), at), ev, "{open:?} cut at {at}");
            }
        }
    }

    #[test]
    fn utf8_st_dispatches_the_osc_without_its_lead_byte() {
        let (ev, _) = run("\x1b]0;title\u{9c}x".as_bytes());
        assert_eq!(
            ev[0],
            Ev::Osc(vec![b"0".to_vec(), b"title".to_vec()], false),
            "{ev:?}"
        );
        // A C2 that is not followed by 9C stays in the string like any other byte.
        let (ev, _) = run("\x1b]0;caf\u{e9}\x07".as_bytes());
        assert_eq!(
            ev[0],
            Ev::Osc(vec![b"0".to_vec(), "caf\u{e9}".as_bytes().to_vec()], true)
        );
    }

    #[test]
    fn a_stale_c2_does_not_end_the_next_string() {
        // ESC C2 goes back to ground; the raw 9C that follows is invalid UTF-8, and the OSC
        // opened after it must not see the old C2.
        let (ev, st) = run(b"\x1b\xc2\x1b]0;a\x9cb\x07z");
        assert_eq!(st, State::Ground);
        assert!(
            ev.contains(&Ev::Osc(vec![b"0".to_vec(), b"a\x9cb".to_vec()], true)),
            "{ev:?}"
        );
    }

    #[test]
    fn an_osc_is_split_into_a_bounded_number_of_parts() {
        let mut input = b"\x1b]7;".to_vec();
        for i in 0..100 {
            input.extend_from_slice(format!("p{i};").as_bytes());
        }
        input.push(7);
        let (ev, _) = run(&input);
        let Ev::Osc(parts, true) = &ev[0] else {
            panic!("{ev:?}")
        };
        assert_eq!(parts.len(), MAX_OSC_PARTS);
        assert_eq!(parts[1], b"p0");
        // The last part is the rest of the string, separators included.
        assert!(
            parts[MAX_OSC_PARTS - 1].starts_with(b"p62;p63;"),
            "{:?}",
            parts[63]
        );
        assert!(parts[MAX_OSC_PARTS - 1].ends_with(b"p99;"));
        // A million separators are still a handful of parts.
        let mut input = b"\x1b]0;".to_vec();
        input.extend(std::iter::repeat_n(b';', 1 << 20));
        input.push(7);
        let (ev, _) = run(&input);
        let Ev::Osc(parts, true) = &ev[0] else {
            panic!("{:?}", ev.len())
        };
        assert_eq!(parts.len(), MAX_OSC_PARTS);
    }
}
