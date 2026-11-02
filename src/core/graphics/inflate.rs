//! zlib (RFC 1950) and DEFLATE (RFC 1951) decoder: stored, fixed and dynamic Huffman blocks.
//!
//! Input is untrusted, so the output size is capped by the caller (`limit`) and every
//! malformed stream is an `Err`, never a panic. Codes are decoded with one table lookup per
//! symbol; the table of a block has `1 << longest_code` entries.

/// Why a stream was rejected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The input ended inside the stream.
    Truncated,
    /// A bad zlib header (method, window, preset dictionary or check bits).
    Header,
    /// A bad block: reserved type, stored length check or code lengths.
    Block,
    /// A Huffman code that is not in the table, or a symbol out of range.
    Code,
    /// A back reference before the start of the output.
    Distance,
    /// The output would be larger than the limit.
    TooLarge,
    /// The Adler-32 check of the zlib trailer failed.
    Checksum,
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

/// Adler-32 of `data`.
pub fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    // 5552 bytes is the longest run before the sums can overflow a u32.
    for chunk in data.chunks(5552) {
        for &x in chunk {
            a += u32::from(x);
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    (b << 16) | a
}

/// Decompresses a zlib stream (header, DEFLATE data, Adler-32), producing at most `limit` bytes.
pub fn zlib_decompress(data: &[u8], limit: usize) -> Result<Vec<u8>, Error> {
    if data.len() < 2 {
        return Err(Error::Truncated);
    }
    let (cmf, flg) = (data[0], data[1]);
    let check = (u32::from(cmf) << 8 | u32::from(flg)) % 31;
    if cmf & 0x0F != 8 || cmf >> 4 > 7 || flg & 0x20 != 0 || check != 0 {
        return Err(Error::Header);
    }
    let (out, used) = inflate_prefix(&data[2..], limit)?;
    let tail = data.get(2 + used..2 + used + 4).ok_or(Error::Truncated)?;
    let want = u32::from_be_bytes([tail[0], tail[1], tail[2], tail[3]]);
    if adler32(&out) != want {
        return Err(Error::Checksum);
    }
    Ok(out)
}

/// Decompresses a raw DEFLATE stream.
pub fn inflate(data: &[u8], limit: usize) -> Result<Vec<u8>, Error> {
    inflate_prefix(data, limit).map(|(out, _)| out)
}

struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
    buf: u64,
    n: u32,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8]) -> Self {
        Bits {
            data,
            pos: 0,
            buf: 0,
            n: 0,
        }
    }

    fn refill(&mut self) {
        while self.n <= 56 && self.pos < self.data.len() {
            self.buf |= u64::from(self.data[self.pos]) << self.n;
            self.n += 8;
            self.pos += 1;
        }
    }

    /// The next `count` bits (at most 32) without consuming them; missing bits read as zero.
    fn peek(&mut self, count: u32) -> u32 {
        if self.n < count {
            self.refill();
        }
        (self.buf & ((1u64 << count) - 1)) as u32
    }

    fn consume(&mut self, count: u32) -> Result<(), Error> {
        if self.n < count {
            return Err(Error::Truncated);
        }
        self.buf >>= count;
        self.n -= count;
        Ok(())
    }

    fn get(&mut self, count: u32) -> Result<u32, Error> {
        let v = self.peek(count);
        self.consume(count)?;
        Ok(v)
    }

    /// Drops the bits up to the next byte boundary.
    fn align(&mut self) {
        let drop = self.n % 8;
        self.buf >>= drop;
        self.n -= drop;
    }

    /// Bytes consumed so far (a partial byte counts as consumed).
    fn bytes_used(&self) -> usize {
        self.pos - (self.n / 8) as usize
    }
}

/// A canonical Huffman code as a single lookup table: index = the next `bits` stream bits,
/// entry = `symbol << 4 | length` (length 0 = not a code).
struct Table {
    bits: u32,
    entries: Vec<u16>,
}

impl Table {
    fn new(lengths: &[u8]) -> Result<Table, Error> {
        let mut count = [0u32; 16];
        for &l in lengths {
            count[usize::from(l)] += 1;
        }
        count[0] = 0;
        let bits = (1..16).rev().find(|&l| count[l] > 0).unwrap_or(0) as u32;
        // Oversubscribed codes are invalid; incomplete ones are allowed (the unused entries
        // stay empty and error when met).
        let mut left = 1i32;
        for &c in &count[1..] {
            left = (left << 1) - c as i32;
            if left < 0 {
                return Err(Error::Block);
            }
        }
        let mut next = [0u32; 17];
        let mut code = 0u32;
        for l in 1..16 {
            code = (code + count[l - 1]) << 1;
            next[l] = code;
        }
        let mut entries = vec![0u16; 1 << bits];
        for (sym, &l) in lengths.iter().enumerate() {
            if l == 0 {
                continue;
            }
            let l = u32::from(l);
            let c = next[l as usize];
            next[l as usize] += 1;
            let rev = c.reverse_bits() >> (32 - l);
            let entry = (sym as u16) << 4 | l as u16;
            let mut i = rev as usize;
            while i < entries.len() {
                entries[i] = entry;
                i += 1 << l;
            }
        }
        Ok(Table { bits, entries })
    }

    fn decode(&self, bits: &mut Bits) -> Result<usize, Error> {
        let e = self.entries[bits.peek(self.bits) as usize];
        let len = u32::from(e & 15);
        if len == 0 {
            return Err(Error::Code);
        }
        bits.consume(len)?;
        Ok(usize::from(e >> 4))
    }
}

fn fixed_tables() -> Result<(Table, Table), Error> {
    let mut l = [0u8; 288];
    for (i, x) in l.iter_mut().enumerate() {
        *x = match i {
            0..=143 => 8,
            144..=255 => 9,
            256..=279 => 7,
            _ => 8,
        };
    }
    Ok((Table::new(&l)?, Table::new(&[5u8; 30])?))
}

fn dynamic_tables(bits: &mut Bits) -> Result<(Table, Table), Error> {
    let hlit = bits.get(5)? as usize + 257;
    let hdist = bits.get(5)? as usize + 1;
    let hclen = bits.get(4)? as usize + 4;
    if hlit > 286 || hdist > 30 {
        return Err(Error::Block);
    }
    let mut cl = [0u8; 19];
    for &i in &CL_ORDER[..hclen] {
        cl[i] = bits.get(3)? as u8;
    }
    let cl_table = Table::new(&cl)?;
    let mut lens = [0u8; 286 + 30];
    let total = hlit + hdist;
    let mut i = 0;
    while i < total {
        let sym = cl_table.decode(bits)?;
        let (value, repeat) = match sym {
            0..=15 => (sym as u8, 1),
            16 => {
                let prev = i.checked_sub(1).map(|p| lens[p]).ok_or(Error::Block)?;
                (prev, 3 + bits.get(2)? as usize)
            }
            17 => (0, 3 + bits.get(3)? as usize),
            _ => (0, 11 + bits.get(7)? as usize),
        };
        if i + repeat > total {
            return Err(Error::Block);
        }
        lens[i..i + repeat].fill(value);
        i += repeat;
    }
    // The end-of-block code must exist.
    if lens[256] == 0 {
        return Err(Error::Block);
    }
    Ok((Table::new(&lens[..hlit])?, Table::new(&lens[hlit..total])?))
}

/// Inflates one stream; returns the output and how many input bytes it used.
fn inflate_prefix(data: &[u8], limit: usize) -> Result<(Vec<u8>, usize), Error> {
    let mut bits = Bits::new(data);
    let mut out: Vec<u8> = Vec::new();
    loop {
        let last = bits.get(1)? == 1;
        match bits.get(2)? {
            0 => stored(&mut bits, &mut out, limit)?,
            1 => {
                let (lit, dist) = fixed_tables()?;
                block(&mut bits, &mut out, limit, &lit, &dist)?;
            }
            2 => {
                let (lit, dist) = dynamic_tables(&mut bits)?;
                block(&mut bits, &mut out, limit, &lit, &dist)?;
            }
            _ => return Err(Error::Block),
        }
        if last {
            bits.align();
            return Ok((out, bits.bytes_used()));
        }
    }
}

fn stored(bits: &mut Bits, out: &mut Vec<u8>, limit: usize) -> Result<(), Error> {
    bits.align();
    let len = bits.get(16)? as usize;
    let nlen = bits.get(16)? as usize;
    if len != !nlen & 0xFFFF {
        return Err(Error::Block);
    }
    if out.len() + len > limit {
        return Err(Error::TooLarge);
    }
    for _ in 0..len {
        out.push(bits.get(8)? as u8);
    }
    Ok(())
}

fn block(
    bits: &mut Bits,
    out: &mut Vec<u8>,
    limit: usize,
    lit: &Table,
    dist: &Table,
) -> Result<(), Error> {
    loop {
        let sym = lit.decode(bits)?;
        if sym < 256 {
            if out.len() >= limit {
                return Err(Error::TooLarge);
            }
            out.push(sym as u8);
            continue;
        }
        if sym == 256 {
            return Ok(());
        }
        let i = sym - 257;
        if i >= 29 {
            return Err(Error::Code);
        }
        let len = usize::from(LEN_BASE[i]) + bits.get(u32::from(LEN_EXTRA[i]))? as usize;
        let d = dist.decode(bits)?;
        if d >= 30 {
            return Err(Error::Code);
        }
        let distance = usize::from(DIST_BASE[d]) + bits.get(u32::from(DIST_EXTRA[d]))? as usize;
        if distance > out.len() {
            return Err(Error::Distance);
        }
        if out.len() + len > limit {
            return Err(Error::TooLarge);
        }
        let start = out.len() - distance;
        if distance >= len {
            out.extend_from_within(start..start + len);
        } else {
            for k in 0..len {
                out.push(out[start + k]);
            }
        }
    }
}
