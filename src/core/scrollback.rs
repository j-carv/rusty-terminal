//! Compact storage for the lines that scrolled off the top of the main screen.
//!
//! Lines are encoded into byte records (see [`Scrollback::push`]): a header with the
//! soft-wrap flag and the style runs, then the cells (ASCII as one byte, other
//! characters as UTF-8, rare cells as an explicit escape). Records are appended to an
//! *open* block; when it holds `BLOCK_LINES` lines (or enough bytes) it is sealed:
//! compressed with a small LZ77 coder and frozen. Whole sealed blocks are freed from the
//! front as the line limit is exceeded, so there is no per-line allocation: a push
//! appends to a reused buffer and, once per block, allocates one compressed slice.
//!
//! # Coordinates
//! `get_line(i, ..)` takes `i` counted from the **oldest** stored line (`0`) to the newest
//! (`len() - 1`). Every line also has an *absolute* number: how many lines were pushed
//! before it since the terminal started. [`Scrollback::first_abs`] is the absolute number
//! of line `0`; it grows when old lines are dropped or cleared, so absolute numbers
//! never change meaning. [`Scrollback::end_abs`] is the number of the next line to be
//! pushed, which is also the absolute number of the top row of the live screen.
//!
//! Decoded lines have their trailing default blanks trimmed (unless soft-wrapped), so a
//! line can be shorter than the screen width.

use std::collections::VecDeque;

use crate::core::grid::{Cell, CELL_SPACER, CELL_WIDE};
use crate::core::width::char_width;

/// Lines per block before it is sealed.
const BLOCK_LINES: usize = 128;
/// Raw bytes per block before it is sealed.
const BLOCK_RAW_MAX: usize = 32 * 1024;
const HASH_BITS: u32 = 12;
const MAX_DISTANCE: usize = 65_535;
const FLAG_MASK: u32 = 15 << 21;
const PAYLOAD_MASK: u32 = (1 << 21) - 1;
const SPACER_CH: u32 = CELL_SPACER | ' ' as u32;

/// Reusable output of [`Scrollback::get_line`]: the decoded cells and the block cache.
#[derive(Clone, Debug, Default)]
pub struct LineBuf {
    pub cells: Vec<Cell>,
    /// The line continues on the next one (soft wrap).
    pub wrapped: bool,
    cache_id: u64,
    cache: Vec<u8>,
}

impl LineBuf {
    pub fn new() -> LineBuf {
        LineBuf::default()
    }
}

#[derive(Clone, Debug)]
struct Block {
    id: u64,
    /// Absolute number of the first line of the block (dropped lines included).
    seq: u64,
    data: Box<[u8]>,
    raw_len: u32,
    compressed: bool,
    count: u16,
    skip: u16,
}

#[derive(Clone, Debug, Default)]
struct Open {
    seq: u64,
    raw: Vec<u8>,
    count: usize,
    skip: usize,
}

#[derive(Clone, Debug)]
pub struct Scrollback {
    blocks: VecDeque<Block>,
    open: Open,
    len: usize,
    limit: usize,
    /// Lines ever pushed (stored or not).
    pushed: u64,
    next_id: u64,
    // Scratch buffers reused by every push / seal.
    rec: Vec<u8>,
    runs: Vec<(u32, u32)>,
    table: Vec<u32>,
    comp: Vec<u8>,
}

impl Scrollback {
    pub fn new(limit: usize) -> Self {
        Scrollback {
            blocks: VecDeque::new(),
            open: Open::default(),
            len: 0,
            limit,
            pushed: 0,
            next_id: 1,
            rec: Vec::new(),
            runs: Vec::new(),
            table: Vec::new(),
            comp: Vec::new(),
        }
    }

    pub fn limit(&self) -> usize {
        self.limit
    }

    /// Changes the line limit, dropping the oldest lines if needed.
    pub fn set_limit(&mut self, limit: usize) {
        self.limit = limit;
        self.trim();
        // A big history that shrinks gives its bookkeeping back too.
        if self.blocks.capacity() > 64 && self.blocks.capacity() > 4 * self.blocks.len() {
            self.blocks.shrink_to_fit();
        }
        if self.open.raw.capacity() > 4 * self.open.raw.len() + 4096 {
            self.open.raw.shrink_to_fit();
        }
    }

    /// Number of stored lines.
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Absolute number of the oldest stored line.
    pub fn first_abs(&self) -> u64 {
        self.pushed - self.len as u64
    }

    /// Absolute number of the next line to be pushed (the top row of the live screen).
    pub fn end_abs(&self) -> u64 {
        self.pushed
    }

    /// Bytes of heap this structure owns (blocks, open buffer and scratch space).
    pub fn heap_bytes(&self) -> usize {
        let blocks: usize = self.blocks.iter().map(|b| b.data.len()).sum();
        blocks
            + self.blocks.capacity() * std::mem::size_of::<Block>()
            + self.open.raw.capacity()
            + self.rec.capacity()
            + self.runs.capacity() * std::mem::size_of::<(u32, u32)>()
            + self.table.capacity() * 4
            + self.comp.capacity()
    }

    /// Drops every line and frees the memory (ED 3). Absolute numbers stay valid.
    pub fn clear(&mut self) {
        let keep = (self.limit, self.pushed, self.next_id);
        *self = Scrollback::new(keep.0);
        self.pushed = keep.1;
        self.next_id = keep.2;
    }

    /// An empty store with the same limit whose numbering starts at this one's oldest line.
    pub(crate) fn empty_like(&self) -> Scrollback {
        let mut n = Scrollback::new(self.limit);
        n.pushed = self.first_abs();
        n.next_id = self.next_id;
        n
    }

    /// Decodes line `i` (0 = oldest). Returns false when `i` is out of range.
    pub fn get_line(&self, i: usize, buf: &mut LineBuf) -> bool {
        if i >= self.len {
            return false;
        }
        self.get_abs(self.first_abs() + i as u64, buf)
    }

    /// Decodes the line with absolute number `abs`. False when it is not stored.
    pub fn get_abs(&self, abs: u64, buf: &mut LineBuf) -> bool {
        if abs < self.first_abs() || abs >= self.pushed {
            return false;
        }
        if self.open.count > 0 && abs >= self.open.seq {
            return decode_nth(&self.open.raw, (abs - self.open.seq) as usize, buf);
        }
        let idx = self
            .blocks
            .partition_point(|b| b.seq + u64::from(b.count) <= abs);
        let Some(b) = self.blocks.get(idx) else {
            return false;
        };
        let n = (abs - b.seq) as usize;
        if !b.compressed {
            return decode_nth(&b.data, n, buf);
        }
        if buf.cache_id != b.id {
            buf.cache_id = 0;
            if !lz_decompress(&b.data, b.raw_len as usize, &mut buf.cache) {
                buf.cells.clear();
                buf.wrapped = false;
                return false;
            }
            buf.cache_id = b.id;
        }
        let LineBuf {
            cells,
            wrapped,
            cache,
            ..
        } = buf;
        match nth_record(cache, n) {
            Some(rec) => {
                *wrapped = decode_record(rec, cells);
                true
            }
            None => false,
        }
    }

    /// Calls `f` for every stored line, oldest first.
    pub fn for_each_line(&self, mut f: impl FnMut(&[Cell], bool)) {
        let mut buf = LineBuf::new();
        for i in 0..self.len {
            if self.get_line(i, &mut buf) {
                f(&buf.cells, buf.wrapped);
            }
        }
    }

    /// Rewrites every stored cell through `f` (used by the style/cluster table GC).
    pub(crate) fn map_cells(&mut self, mut f: impl FnMut(&mut Cell)) {
        let mut new = Scrollback::new(self.limit);
        new.pushed = self.first_abs();
        new.next_id = self.next_id;
        let mut buf = LineBuf::new();
        for i in 0..self.len {
            if self.get_line(i, &mut buf) {
                buf.cells.iter_mut().for_each(&mut f);
                new.push(&buf.cells, buf.wrapped);
            }
        }
        *self = new;
    }

    /// Stores a line that just left the screen. `wrapped` marks a soft-wrapped line.
    pub fn push(&mut self, cells: &[Cell], wrapped: bool) {
        self.pushed += 1;
        if self.limit == 0 {
            return;
        }
        self.encode(cells, wrapped);
        if self.open.count == 0 {
            self.open.seq = self.pushed - 1;
        }
        write_varint(&mut self.open.raw, self.rec.len() as u64);
        self.open.raw.extend_from_slice(&self.rec);
        self.open.count += 1;
        self.len += 1;
        if self.open.count >= BLOCK_LINES || self.open.raw.len() >= BLOCK_RAW_MAX {
            self.seal();
        }
        self.trim();
    }

    /// Drops every line numbered `at` or later (the newest ones); the next push gets
    /// number `at`.
    pub(crate) fn truncate_back(&mut self, at: u64) {
        drop(self.split_off(at));
    }

    /// Moves the lines numbered `at` and later into a new store that keeps their numbers
    /// (and has no line limit). Whole blocks are moved; only the block that holds `at` in
    /// its middle is split, the older half becoming the open block of `self`.
    pub(crate) fn split_off(&mut self, at: u64) -> Scrollback {
        let first = self.first_abs();
        let at = at.clamp(first, self.pushed);
        let mut back = Scrollback::new(usize::MAX);
        back.pushed = self.pushed;
        back.len = (self.pushed - at) as usize;
        back.next_id = self.next_id;
        if self.open.count > 0 && at > self.open.seq {
            let keep = (at - self.open.seq) as usize;
            let n = records_len(&self.open.raw, keep).unwrap_or(self.open.raw.len());
            let count = self.open.count - keep;
            back.open = Open {
                seq: at,
                raw: self.open.raw.split_off(n),
                count,
                skip: 0,
            };
            self.open.count = keep;
        } else {
            back.open = std::mem::take(&mut self.open);
            while let Some(b) = self.blocks.pop_back_if(|b| b.seq >= at) {
                back.blocks.push_front(b);
            }
            self.split_straddling_block(at, &mut back);
        }
        self.pushed = at;
        self.len = (at - first) as usize;
        if self.open.skip >= self.open.count {
            self.open = Open::default();
        }
        back
    }

    /// Splits the newest sealed block when line `at` falls inside it: the older lines are
    /// reopened in `self`, the others go to the front of `back`.
    fn split_straddling_block(&mut self, at: u64, back: &mut Scrollback) {
        let Some(b) = self.blocks.back() else {
            return;
        };
        let keep = (at - b.seq) as usize;
        if keep >= usize::from(b.count) {
            return;
        }
        let (seq, skip, count) = (b.seq, usize::from(b.skip), usize::from(b.count));
        let mut raw = unpack(b);
        self.blocks.pop_back();
        let n = records_len(&raw, keep).unwrap_or(raw.len());
        let newer = raw.split_off(n);
        let block = back.pack(&newer, at, count - keep, 0);
        back.blocks.push_front(block);
        self.open = Open {
            seq,
            raw,
            count: keep,
            skip,
        };
    }

    /// Appends the lines of `other` (oldest first) after the newest line of this store,
    /// numbering them from there. The blocks are moved, not re-encoded.
    pub(crate) fn append(&mut self, mut other: Scrollback) {
        other.drop_skipped();
        if other.len == 0 {
            return;
        }
        self.seal();
        let shift = self.pushed.wrapping_sub(other.first_abs());
        for mut b in other.blocks {
            b.seq = b.seq.wrapping_add(shift);
            b.id = self.next_id;
            self.next_id += 1;
            self.blocks.push_back(b);
        }
        if other.open.count > 0 {
            self.open = other.open;
            self.open.seq = self.open.seq.wrapping_add(shift);
        }
        self.len += other.len;
        self.pushed += other.len as u64;
        self.trim();
    }

    fn trim(&mut self) {
        while self.len > self.limit {
            self.drop_front();
        }
    }

    fn drop_front(&mut self) {
        self.len -= 1;
        if let Some(b) = self.blocks.front_mut() {
            b.skip += 1;
            if b.skip == b.count {
                self.blocks.pop_front();
            }
        } else {
            self.open.skip += 1;
            if self.open.skip == self.open.count {
                self.open.raw.clear();
                self.open.count = 0;
                self.open.skip = 0;
            }
        }
    }

    fn seal(&mut self) {
        if self.open.count == 0 {
            return;
        }
        let raw = std::mem::take(&mut self.open.raw);
        let block = self.pack(&raw, self.open.seq, self.open.count, self.open.skip);
        self.blocks.push_back(block);
        self.open.raw = raw;
        self.open.raw.clear();
        self.open.count = 0;
        self.open.skip = 0;
    }

    /// Compresses `raw` (`count` records, the first `skip` of them dropped) into a block.
    fn pack(&mut self, raw: &[u8], seq: u64, count: usize, skip: usize) -> Block {
        if self.table.is_empty() {
            self.table = vec![0; 1 << HASH_BITS];
        }
        lz_compress(raw, &mut self.comp, &mut self.table);
        let compressed = self.comp.len() < raw.len();
        let data: Box<[u8]> = if compressed { &self.comp[..] } else { raw }.into();
        let id = self.next_id;
        self.next_id += 1;
        Block {
            id,
            seq,
            data,
            raw_len: raw.len() as u32,
            compressed,
            count: count as u16,
            skip: skip as u16,
        }
    }

    /// Removes the dropped lines still stored at the front, so that the first stored line
    /// is also the first of its block.
    fn drop_skipped(&mut self) {
        let Some(b) = self.blocks.front() else {
            let skip = self.open.skip;
            if let Some(n) = records_len(&self.open.raw, skip).filter(|_| skip > 0) {
                self.open.raw.drain(..n);
                self.open.seq += skip as u64;
                self.open.count -= skip;
                self.open.skip = 0;
            }
            return;
        };
        if b.skip == 0 {
            return;
        }
        let (seq, count, skip) = (b.seq, usize::from(b.count), usize::from(b.skip));
        let mut raw = unpack(b);
        self.blocks.pop_front();
        let n = records_len(&raw, skip).unwrap_or(raw.len());
        let rest = raw.split_off(n);
        let block = self.pack(&rest, seq + skip as u64, count - skip, 0);
        self.blocks.push_front(block);
    }

    /// Fast path of [`Self::encode`] for a line of ASCII cells in a single style (what
    /// `cat` of a text file produces). Returns false, leaving `rec` unfinished, otherwise.
    fn encode_plain(&mut self, cells: &[Cell], wrapped: bool) -> bool {
        let style = cells.first().map_or(0, |c| c.style);
        if !cells.iter().all(|c| c.style == style && c.ch < 0x80) {
            return false;
        }
        let rec = &mut self.rec;
        rec.clear();
        let nruns = u64::from(!cells.is_empty());
        write_varint(rec, (nruns << 1) | u64::from(wrapped));
        if nruns == 1 {
            write_varint(rec, u64::from(style));
        }
        rec.extend(cells.iter().map(|c| c.ch as u8));
        true
    }

    /// Builds the record of one line in `self.rec`.
    ///
    /// Record: `varint((nruns << 1) | wrapped)`, then for each style run `varint(style)`
    /// and (except for the last run) `varint(cells)`, then the cells until the record ends:
    /// a byte below 0x80 is an ASCII cell; a UTF-8 lead byte starts a character (width-2
    /// characters expand to a wide lead plus its spacer); `0x80 | flags` is followed by a
    /// varint payload for any other cell (flags: 1 wide, 2 spacer, 4 cluster, 8 wrap filler).
    fn encode(&mut self, cells: &[Cell], wrapped: bool) {
        let mut end = cells.len();
        if !wrapped {
            while end > 0 && cells[end - 1].is_default_blank() {
                end -= 1;
            }
        }
        let cells = &cells[..end];
        if self.encode_plain(cells, wrapped) {
            return;
        }
        self.runs.clear();
        let mut start = 0;
        while start < cells.len() {
            let style = cells[start].style;
            let n = cells[start..]
                .iter()
                .position(|c| c.style != style)
                .unwrap_or(cells.len() - start);
            self.runs.push((n as u32, style));
            start += n;
        }
        let rec = &mut self.rec;
        rec.clear();
        write_varint(rec, ((self.runs.len() as u64) << 1) | u64::from(wrapped));
        for (k, &(n, style)) in self.runs.iter().enumerate() {
            write_varint(rec, u64::from(style));
            if k + 1 < self.runs.len() {
                write_varint(rec, u64::from(n));
            }
        }
        let mut i = 0;
        while i < cells.len() {
            let c = cells[i];
            if c.ch < 0x80 {
                // Plain ASCII is by far the common case: copy the whole stretch at once.
                let n = cells[i..]
                    .iter()
                    .position(|c| c.ch >= 0x80)
                    .unwrap_or(cells.len() - i);
                rec.extend(cells[i..i + n].iter().map(|c| c.ch as u8));
                i += n;
                continue;
            }
            i += 1;
            let flags = (c.ch & FLAG_MASK) >> 21;
            let ch = char::from_u32(c.ch & PAYLOAD_MASK);
            if let (0, Some(ch)) = (flags, ch) {
                if char_width(ch) != 2 {
                    push_utf8(rec, ch);
                    continue;
                }
            } else if let (1, Some(ch)) = (flags, ch) {
                let spacer = cells
                    .get(i)
                    .is_some_and(|n| n.ch == SPACER_CH && n.style == c.style);
                if spacer && char_width(ch) == 2 {
                    push_utf8(rec, ch);
                    i += 1;
                    continue;
                }
            }
            rec.push(0x80 | flags as u8);
            write_varint(rec, u64::from(c.ch & PAYLOAD_MASK));
        }
    }
}

#[inline(always)]
fn push_utf8(out: &mut Vec<u8>, ch: char) {
    let mut tmp = [0u8; 4];
    out.extend_from_slice(ch.encode_utf8(&mut tmp).as_bytes());
}

#[inline(always)]
fn write_varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push((v as u8 & 0x7F) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

/// Reads a varint; a truncated one yields what was read so far.
fn read_varint(buf: &[u8], p: &mut usize) -> u64 {
    let mut v = 0u64;
    let mut shift = 0;
    while let Some(&b) = buf.get(*p) {
        *p += 1;
        if shift < 64 {
            v |= u64::from(b & 0x7F) << shift;
        }
        if b & 0x80 == 0 {
            break;
        }
        shift += 7;
    }
    v
}

/// The raw records of a block (empty when the data is damaged).
fn unpack(b: &Block) -> Vec<u8> {
    if !b.compressed {
        return b.data.to_vec();
    }
    let mut v = Vec::new();
    if !lz_decompress(&b.data, b.raw_len as usize, &mut v) {
        v.clear();
    }
    v
}

/// Byte length of the first `n` records of a raw block.
fn records_len(raw: &[u8], n: usize) -> Option<usize> {
    let mut p = 0;
    for _ in 0..n {
        let len = read_varint(raw, &mut p) as usize;
        p = p.checked_add(len)?;
        if p > raw.len() {
            return None;
        }
    }
    Some(p)
}

/// The `n`-th record (length-prefixed) of a raw block.
fn nth_record(raw: &[u8], n: usize) -> Option<&[u8]> {
    let mut p = 0;
    for _ in 0..n {
        let len = read_varint(raw, &mut p) as usize;
        p = p.checked_add(len)?;
        if p > raw.len() {
            return None;
        }
    }
    let len = read_varint(raw, &mut p) as usize;
    raw.get(p..p.checked_add(len)?)
}

fn decode_nth(raw: &[u8], n: usize, buf: &mut LineBuf) -> bool {
    match nth_record(raw, n) {
        Some(rec) => {
            buf.wrapped = decode_record(rec, &mut buf.cells);
            true
        }
        None => false,
    }
}

/// Decodes one record into `out` (cleared first); returns the wrapped flag.
fn decode_record(rec: &[u8], out: &mut Vec<Cell>) -> bool {
    out.clear();
    let mut p = 0;
    let head = read_varint(rec, &mut p);
    let wrapped = head & 1 == 1;
    let nruns = ((head >> 1) as usize).min(rec.len());
    let mut rp = p;
    for k in 0..nruns {
        read_varint(rec, &mut p);
        if k + 1 < nruns {
            read_varint(rec, &mut p);
        }
    }
    let (mut style, mut left, mut k) = (0u32, 0usize, 0usize);
    while p < rec.len() {
        if left == 0 && k < nruns {
            style = read_varint(rec, &mut rp) as u32;
            left = if k + 1 < nruns {
                read_varint(rec, &mut rp) as usize
            } else {
                usize::MAX
            };
            k += 1;
        }
        let b = rec[p];
        p += 1;
        let before = out.len();
        if b < 0x80 {
            out.push(Cell {
                ch: u32::from(b),
                style,
            });
        } else if b <= 0x8F {
            let payload = read_varint(rec, &mut p) as u32 & PAYLOAD_MASK;
            out.push(Cell {
                ch: (u32::from(b & 15) << 21) | payload,
                style,
            });
        } else if b >= 0xC2 {
            let n = match b {
                0xC2..=0xDF => 2,
                0xE0..=0xEF => 3,
                _ => 4,
            };
            let ch = rec
                .get(p - 1..p - 1 + n)
                .and_then(|s| std::str::from_utf8(s).ok())
                .and_then(|s| s.chars().next());
            p += n - 1;
            match ch {
                Some(ch) if char_width(ch) == 2 => {
                    out.push(Cell {
                        ch: ch as u32 | CELL_WIDE,
                        style,
                    });
                    out.push(Cell {
                        ch: SPACER_CH,
                        style,
                    });
                }
                Some(ch) => out.push(Cell::new(ch, style)),
                None => out.push(Cell::blank(style)),
            }
        } else {
            out.push(Cell::blank(style));
        }
        left = left.saturating_sub(out.len() - before);
    }
    wrapped
}

// ----- LZ77 block coder (LZ4-style sequences) -----

fn write_len_ext(out: &mut Vec<u8>, mut n: usize) {
    while n >= 255 {
        out.push(255);
        n -= 255;
    }
    out.push(n as u8);
}

/// Sequence: token (literal length high nibble, match length - 4 low nibble), optional
/// length extensions, literals, 16-bit offset, optional match extension. The final
/// sequence has literals only.
fn emit(out: &mut Vec<u8>, lits: &[u8], matched: Option<(usize, usize)>) {
    let ll = lits.len();
    let ml = matched.map_or(0, |(_, m)| m - 4);
    out.push(((ll.min(15) as u8) << 4) | ml.min(15) as u8);
    if ll >= 15 {
        write_len_ext(out, ll - 15);
    }
    out.extend_from_slice(lits);
    if let Some((off, _)) = matched {
        out.extend_from_slice(&(off as u16).to_le_bytes());
        if ml >= 15 {
            write_len_ext(out, ml - 15);
        }
    }
}

/// Length of the common prefix of `a` and `b` (`b` is the shorter one, being the tail
/// of the input), compared eight bytes at a time.
fn match_len(a: &[u8], b: &[u8]) -> usize {
    let mut n = 0;
    while n + 8 <= b.len() {
        let x = u64::from_le_bytes(a[n..n + 8].try_into().unwrap_or([0; 8]))
            ^ u64::from_le_bytes(b[n..n + 8].try_into().unwrap_or([0; 8]));
        if x != 0 {
            return n + (x.trailing_zeros() / 8) as usize;
        }
        n += 8;
    }
    while n < b.len() && a[n] == b[n] {
        n += 1;
    }
    n
}

fn lz_compress(src: &[u8], out: &mut Vec<u8>, table: &mut [u32]) {
    out.clear();
    let table: &mut [u32; 1 << HASH_BITS] = table.try_into().expect("hash table size");
    table.fill(0);
    let (mut i, mut anchor) = (0, 0);
    // One range check per position (`get`) instead of one per byte read.
    while let Some(&[b0, b1, b2, b3]) = src.get(i..i + 4) {
        let word = u32::from_le_bytes([b0, b1, b2, b3]);
        let h = (word.wrapping_mul(2_654_435_761) >> (32 - HASH_BITS)) as usize;
        let cand = table[h] as usize;
        table[h] = i as u32 + 1;
        if cand != 0 {
            let c = cand - 1;
            if i - c <= MAX_DISTANCE && src[c..c + 4] == [b0, b1, b2, b3] {
                let m = 4 + match_len(&src[c + 4..], &src[i + 4..]);
                emit(out, &src[anchor..i], Some((i - c, m)));
                i += m;
                anchor = i;
                continue;
            }
        }
        i += 1;
    }
    if anchor < src.len() {
        emit(out, &src[anchor..], None);
    }
}

fn read_len_ext(src: &[u8], p: &mut usize) -> Option<usize> {
    let mut n = 0usize;
    loop {
        let b = *src.get(*p)?;
        *p += 1;
        n = n.checked_add(usize::from(b))?;
        if b != 255 {
            return Some(n);
        }
    }
}

/// Returns false on malformed input or when the output would exceed `raw_len`.
fn lz_decompress(src: &[u8], raw_len: usize, out: &mut Vec<u8>) -> bool {
    out.clear();
    out.reserve(raw_len);
    let mut p = 0;
    while p < src.len() {
        let token = src[p];
        p += 1;
        let mut ll = usize::from(token >> 4);
        if ll == 15 {
            match read_len_ext(src, &mut p) {
                Some(e) => ll += e,
                None => return false,
            }
        }
        let Some(lits) = p.checked_add(ll).and_then(|e| src.get(p..e)) else {
            return false;
        };
        if out.len() + ll > raw_len {
            return false;
        }
        out.extend_from_slice(lits);
        p += ll;
        if p >= src.len() {
            break;
        }
        let Some(off) = src.get(p..p + 2) else {
            return false;
        };
        let off = usize::from(u16::from_le_bytes([off[0], off[1]]));
        p += 2;
        let mut ml = usize::from(token & 15);
        if ml == 15 {
            match read_len_ext(src, &mut p) {
                Some(e) => ml += e,
                None => return false,
            }
        }
        ml += 4;
        if off == 0 || off > out.len() || out.len() + ml > raw_len {
            return false;
        }
        let start = out.len() - off;
        for k in 0..ml {
            out.push(out[start + k]);
        }
    }
    out.len() == raw_len
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::grid::CELL_CLUSTER;

    fn cells(text: &str, style: u32) -> Vec<Cell> {
        let mut v = Vec::new();
        for c in text.chars() {
            if char_width(c) == 2 {
                v.push(Cell {
                    ch: c as u32 | CELL_WIDE,
                    style,
                });
                v.push(Cell {
                    ch: SPACER_CH,
                    style,
                });
            } else {
                v.push(Cell::new(c, style));
            }
        }
        v
    }

    fn get(sb: &Scrollback, i: usize) -> (Vec<Cell>, bool) {
        let mut b = LineBuf::new();
        assert!(sb.get_line(i, &mut b));
        (b.cells.clone(), b.wrapped)
    }

    #[test]
    fn round_trips_styles_wide_clusters_and_wrap() {
        let mut line = cells("héllo ", 0);
        line.extend(cells("中文x", 3));
        line.push(Cell {
            ch: CELL_CLUSTER | 5,
            style: 4,
        });
        line.push(Cell {
            ch: CELL_CLUSTER | CELL_WIDE | 9,
            style: 4,
        });
        line.push(Cell {
            ch: SPACER_CH,
            style: 4,
        });
        // Odd shapes: spacer with another style, plain char whose width is 2, NUL, DEL.
        line.push(Cell {
            ch: '中' as u32 | CELL_WIDE,
            style: 1,
        });
        line.push(Cell {
            ch: SPACER_CH,
            style: 2,
        });
        line.push(Cell::new('中', 7));
        line.push(Cell { ch: 0, style: 0 });
        line.push(Cell { ch: 0x7F, style: 0 });
        line.push(Cell::new('\u{80}', 0));
        line.push(Cell::new('😀', 0));
        line.push(Cell::blank(2));
        let mut sb = Scrollback::new(10);
        sb.push(&line, true);
        sb.push(&line, false);
        assert_eq!(get(&sb, 0), (line.clone(), true));
        assert_eq!(get(&sb, 1), (line, false));
    }

    #[test]
    fn trailing_blanks_trimmed_unless_wrapped() {
        let mut line = cells("ab", 0);
        line.extend([Cell::blank(0); 4]);
        let mut sb = Scrollback::new(10);
        sb.push(&line, false);
        sb.push(&line, true);
        assert_eq!(get(&sb, 0).0.len(), 2);
        assert_eq!(get(&sb, 1).0.len(), 6);
        sb.push(&[], false);
        assert!(get(&sb, 2).0.is_empty());
    }

    #[test]
    fn limit_drops_oldest_and_absolute_numbers_hold() {
        let mut sb = Scrollback::new(300);
        for n in 0..1000u32 {
            sb.push(&cells(&format!("line {n}"), n % 5), n % 7 == 0);
        }
        assert_eq!(sb.len(), 300);
        assert_eq!((sb.first_abs(), sb.end_abs()), (700, 1000));
        let mut b = LineBuf::new();
        assert!(!sb.get_abs(699, &mut b));
        for abs in [700u64, 701, 850, 999] {
            assert!(sb.get_abs(abs, &mut b));
            let want = cells(&format!("line {abs}"), (abs % 5) as u32);
            assert_eq!(b.cells, want);
            assert_eq!(b.wrapped, abs % 7 == 0);
        }
        sb.set_limit(5);
        assert_eq!((sb.len(), sb.first_abs()), (5, 995));
        assert_eq!(get(&sb, 0).0, cells("line 995", 0));
        sb.set_limit(0);
        assert!(sb.is_empty());
        sb.push(&cells("x", 0), false);
        assert!(sb.is_empty());
        assert_eq!(sb.end_abs(), 1001);
        sb.set_limit(3);
        sb.push(&cells("y", 0), false);
        assert_eq!(get(&sb, 0).0, cells("y", 0));
        assert_eq!(sb.first_abs(), 1001);
    }

    #[test]
    fn a_shrinking_limit_gives_the_bookkeeping_back() {
        let mut sb = Scrollback::new(1_000_000);
        for n in 0..200_000 {
            sb.push(&cells(&format!("history line {n}"), 1), false);
        }
        let full = sb.heap_bytes();
        sb.set_limit(10);
        assert_eq!(sb.len(), 10);
        // The block queue and the open buffer shrink with the history: a few KiB, not the
        // ~100 KiB the queue of 1500 blocks would keep.
        assert!(sb.heap_bytes() < 24 * 1024, "{} of {full}", sb.heap_bytes());
        assert_eq!(get(&sb, 9).0, cells("history line 199999", 1));
    }

    #[test]
    fn clear_frees_and_keeps_numbers() {
        let mut sb = Scrollback::new(1000);
        for _ in 0..500 {
            sb.push(&cells("abc", 1), false);
        }
        sb.clear();
        assert!(sb.is_empty());
        assert_eq!(sb.first_abs(), 500);
        assert!(sb.heap_bytes() < 64);
        sb.push(&cells("z", 0), false);
        assert_eq!(get(&sb, 0).0, cells("z", 0));
    }

    #[test]
    fn map_cells_rewrites_everything() {
        let mut sb = Scrollback::new(1000);
        for n in 0..400u32 {
            sb.push(&cells("ab", n % 3 + 1), false);
        }
        sb.map_cells(|c| c.style += 100);
        assert_eq!((sb.len(), sb.first_abs(), sb.end_abs()), (400, 0, 400));
        assert_eq!(get(&sb, 399).0, cells("ab", 101));
    }

    #[test]
    fn lz_round_trip_and_garbage() {
        let mut table = vec![0u32; 1 << HASH_BITS];
        let mut data = Vec::new();
        for i in 0..5000u32 {
            data.extend_from_slice(
                format!("row {} aaaaaaaaaaaaaaaaaaaaaaaaaaaa\n", i % 37).as_bytes(),
            );
        }
        let (mut comp, mut back) = (Vec::new(), Vec::new());
        lz_compress(&data, &mut comp, &mut table);
        assert!(comp.len() < data.len() / 4);
        assert!(lz_decompress(&comp, data.len(), &mut back));
        assert_eq!(back, data);
        // Malformed streams are rejected, never a panic.
        let mut x = 12345u32;
        for _ in 0..2000 {
            let junk: Vec<u8> = (0..40)
                .map(|_| {
                    x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
                    (x >> 16) as u8
                })
                .collect();
            let _ = lz_decompress(&junk, 1000, &mut back);
            let mut cells = Vec::new();
            decode_record(&junk, &mut cells);
        }
    }

    #[test]
    fn match_len_agrees_with_a_byte_loop() {
        let a: Vec<u8> = (0..40u8).collect();
        for len in 0..=40 {
            for diff in 0..=len {
                let mut b = a[..len].to_vec();
                if diff < len {
                    b[diff] ^= 0x55;
                }
                assert_eq!(match_len(&a, &b), diff.min(len), "len {len} diff {diff}");
            }
        }
    }

    #[test]
    fn incompressible_block_is_stored_raw() {
        let mut sb = Scrollback::new(1000);
        let mut x = 7u32;
        for _ in 0..200 {
            let line: Vec<Cell> = (0..80)
                .map(|_| {
                    x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
                    Cell::new(char::from_u32(0x21 + (x >> 16) % 90).unwrap(), 0)
                })
                .collect();
            sb.push(&line, false);
        }
        assert_eq!(get(&sb, 0).0.len(), 80);
        assert_eq!(get(&sb, 199).0.len(), 80);
    }

    /// Deterministic pseudo-text: words from a small dictionary, a few style runs.
    fn text_line(n: u32) -> (String, Vec<u32>) {
        const WORDS: [&str; 16] = [
            "error",
            "warning",
            "compiling",
            "src/core/grid.rs",
            "finished",
            "test",
            "result",
            "ok",
            "failed",
            "running",
            "the",
            "of",
            "terminal",
            "buffer",
            "line",
            "cargo",
        ];
        let mut x = n.wrapping_mul(2_654_435_761).wrapping_add(1);
        let mut s = format!("{n:>6} ");
        while s.len() < 80 {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
            s.push_str(WORDS[(x >> 16) as usize % 16]);
            s.push(' ');
        }
        s.truncate(79);
        s.push('.');
        let styles = (0..80)
            .map(|i| match i {
                0..=5 => 1,
                6..=39 => 0,
                _ => 2,
            })
            .collect();
        (s, styles)
    }

    #[test]
    fn hundred_thousand_lines_fit_in_8_mb() {
        let mut sb = Scrollback::new(100_000);
        let mut line = Vec::with_capacity(80);
        for n in 0..100_000u32 {
            let (s, styles) = text_line(n);
            line.clear();
            line.extend(s.chars().zip(styles).map(|(c, st)| Cell::new(c, st)));
            sb.push(&line, false);
        }
        assert_eq!(sb.len(), 100_000);
        let bytes = sb.heap_bytes();
        eprintln!("100k lines of 80 columns: {bytes} bytes heap");
        assert!(bytes < 8 * 1024 * 1024, "{bytes}");
        let mut b = LineBuf::new();
        for n in [0u32, 1, 63_999, 99_999] {
            assert!(sb.get_line(n as usize, &mut b));
            let (s, _) = text_line(n);
            let got: String = b
                .cells
                .iter()
                .map(|c| char::from_u32(c.ch).unwrap())
                .collect();
            assert_eq!(got, s);
        }
    }

    #[test]
    fn worst_case_random_text_stays_close_to_raw_size() {
        let mut sb = Scrollback::new(100_000);
        let mut x = 99u32;
        let mut line = Vec::new();
        for _ in 0..20_000 {
            line.clear();
            for _ in 0..80 {
                x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
                line.push(Cell::new(char::from_u32(0x21 + (x >> 16) % 90).unwrap(), 0));
            }
            sb.push(&line, false);
        }
        eprintln!("20k random lines: {} bytes", sb.heap_bytes());
        // Incompressible: about 83 bytes per line, never much more.
        assert!(sb.heap_bytes() < 20_000 * 90, "{}", sb.heap_bytes());
    }

    fn numbered(n: usize, limit: usize) -> Scrollback {
        let mut sb = Scrollback::new(limit);
        for i in 0..n {
            sb.push(
                &cells(&format!("line {i} {}", "x".repeat(i % 40)), (i % 3) as u32),
                i.is_multiple_of(5),
            );
        }
        sb
    }

    /// Every stored line, with its absolute number checked against its text.
    fn check_numbers(sb: &Scrollback, first: u64, end: u64) {
        assert_eq!((sb.first_abs(), sb.end_abs()), (first, end));
        assert_eq!(sb.len() as u64, end - first);
        let mut b = LineBuf::new();
        for abs in first..end {
            assert!(sb.get_abs(abs, &mut b), "line {abs} missing");
            let i = abs as usize;
            let want = cells(&format!("line {i} {}", "x".repeat(i % 40)), (i % 3) as u32);
            assert_eq!(
                (&b.cells, b.wrapped),
                (&want, i.is_multiple_of(5)),
                "line {abs}"
            );
        }
        assert!(!sb.get_abs(end, &mut b));
        if first > 0 {
            assert!(!sb.get_abs(first - 1, &mut b));
        }
    }

    #[test]
    fn split_off_and_append_round_trip_at_every_kind_of_boundary() {
        // 1000 lines: sealed blocks of 128 lines and an open block; 300 dropped at the front.
        for (limit, start) in [(usize::MAX, 0u64), (700, 300)] {
            for at in [
                0u64, 1, 127, 128, 129, 300, 301, 383, 384, 640, 896, 897, 999, 1000,
            ] {
                let mut sb = numbered(1000, limit);
                let cut = at.clamp(start, 1000);
                let back = sb.split_off(at);
                check_numbers(&sb, start, cut);
                check_numbers(&back, cut, 1000);
                // Pushing after a split continues at the cut.
                let mut again = numbered(1000, limit);
                again.truncate_back(at);
                check_numbers(&again, start, cut);
                again.push(&cells("tail", 0), false);
                assert_eq!(again.end_abs(), cut + 1);
                // Putting the halves back together restores everything.
                sb.append(back);
                check_numbers(&sb, start, 1000);
            }
        }
    }

    #[test]
    fn append_renumbers_and_moves_blocks_even_when_the_front_was_dropped() {
        let mut front = Scrollback::new(usize::MAX);
        for i in 0..300 {
            front.push(&cells(&format!("f{i}"), 0), false);
        }
        let mut back = numbered(500, 400);
        // `back` holds lines 100..500 numbered from 100; its first block starts earlier.
        front.append(back.clone());
        assert_eq!((front.first_abs(), front.end_abs()), (0, 700));
        let mut b = LineBuf::new();
        assert!(front.get_abs(299, &mut b) && b.cells == cells("f299", 0));
        for k in [0usize, 1, 127, 128, 399] {
            assert!(front.get_abs(300 + k as u64, &mut b));
            let i = 100 + k;
            let want = cells(&format!("line {i} {}", "x".repeat(i % 40)), (i % 3) as u32);
            assert_eq!(b.cells, want, "k={k}");
        }
        // The limit applies to the sum.
        front.set_limit(50);
        assert_eq!((front.first_abs(), front.end_abs()), (650, 700));
        back.drop_skipped();
        assert_eq!(back.len(), 400);
    }

    #[test]
    fn wrap_filler_flag_survives_storage() {
        use crate::core::grid::CELL_PAD;
        let line = vec![
            Cell::new('a', 0),
            Cell {
                ch: CELL_PAD | ' ' as u32,
                style: 2,
            },
        ];
        let mut sb = Scrollback::new(10);
        sb.push(&line, true);
        assert_eq!(get(&sb, 0), (line, true));
    }
}
