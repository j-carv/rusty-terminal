//! zlib / DEFLATE decompression (RFC 1950/1951) for git objects. Small and table-driven, in the
//! style of zlib's `puff`: fast enough for commits and trees, which is all the prompt inflates.

/// Why a stream could not be decoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InflateError {
    /// The input ended before the stream did (a pack read may retry with more bytes).
    Truncated,
    /// The data is not a valid zlib stream.
    Corrupt,
}

const MAX_BITS: usize = 15;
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
const CLEN_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

/// Canonical Huffman code: how many codes of each length and the symbols in code order.
struct Huffman {
    count: [u16; MAX_BITS + 1],
    symbol: Vec<u16>,
}

impl Huffman {
    fn new(lengths: &[u8]) -> Result<Self, InflateError> {
        let mut count = [0u16; MAX_BITS + 1];
        for &l in lengths {
            count[l as usize] += 1;
        }
        let mut offs = [0u16; MAX_BITS + 2];
        for len in 1..=MAX_BITS {
            offs[len + 1] = offs[len] + count[len];
        }
        let mut symbol = vec![0u16; lengths.len()];
        for (sym, &l) in lengths.iter().enumerate() {
            if l != 0 {
                symbol[offs[l as usize] as usize] = sym as u16;
                offs[l as usize] += 1;
            }
        }
        count[0] = 0;
        Ok(Huffman { count, symbol })
    }
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
    bits: u32,
    nbits: u32,
}

impl Reader<'_> {
    fn bit(&mut self) -> Result<u32, InflateError> {
        if self.nbits == 0 {
            let b = *self.data.get(self.pos).ok_or(InflateError::Truncated)?;
            self.pos += 1;
            self.bits = b as u32;
            self.nbits = 8;
        }
        let v = self.bits & 1;
        self.bits >>= 1;
        self.nbits -= 1;
        Ok(v)
    }

    fn take(&mut self, n: u32) -> Result<u32, InflateError> {
        let mut v = 0;
        for i in 0..n {
            v |= self.bit()? << i;
        }
        Ok(v)
    }

    fn decode(&mut self, h: &Huffman) -> Result<u16, InflateError> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for len in 1..=MAX_BITS {
            code |= self.bit()? as i32;
            let count = h.count[len] as i32;
            if code - count < first {
                return Ok(h.symbol[(index + (code - first)) as usize]);
            }
            index += count;
            first += count;
            first <<= 1;
            code <<= 1;
        }
        Err(InflateError::Corrupt)
    }
}

fn fixed_tables() -> Result<(Huffman, Huffman), InflateError> {
    let mut l = [0u8; 288];
    for (i, v) in l.iter_mut().enumerate() {
        *v = match i {
            0..=143 => 8,
            144..=255 => 9,
            256..=279 => 7,
            _ => 8,
        };
    }
    Ok((Huffman::new(&l)?, Huffman::new(&[5u8; 30])?))
}

fn dynamic_tables(r: &mut Reader) -> Result<(Huffman, Huffman), InflateError> {
    let nlen = r.take(5)? as usize + 257;
    let ndist = r.take(5)? as usize + 1;
    let ncode = r.take(4)? as usize + 4;
    if nlen > 286 || ndist > 30 {
        return Err(InflateError::Corrupt);
    }
    let mut lengths = [0u8; 320];
    for &slot in CLEN_ORDER.iter().take(ncode) {
        lengths[slot] = r.take(3)? as u8;
    }
    let clen = Huffman::new(&lengths[..19])?;
    let mut lengths = [0u8; 320];
    let mut i = 0;
    while i < nlen + ndist {
        let sym = r.decode(&clen)?;
        if sym < 16 {
            lengths[i] = sym as u8;
            i += 1;
            continue;
        }
        let (prev, rep) = match sym {
            16 => {
                if i == 0 {
                    return Err(InflateError::Corrupt);
                }
                (lengths[i - 1], 3 + r.take(2)? as usize)
            }
            17 => (0, 3 + r.take(3)? as usize),
            _ => (0, 11 + r.take(7)? as usize),
        };
        if i + rep > nlen + ndist {
            return Err(InflateError::Corrupt);
        }
        lengths[i..i + rep].fill(prev);
        i += rep;
    }
    Ok((
        Huffman::new(&lengths[..nlen])?,
        Huffman::new(&lengths[nlen..nlen + ndist])?,
    ))
}

fn inflate_block(
    r: &mut Reader,
    out: &mut Vec<u8>,
    lit: &Huffman,
    dist: &Huffman,
) -> Result<(), InflateError> {
    loop {
        let sym = r.decode(lit)? as usize;
        match sym {
            0..=255 => out.push(sym as u8),
            256 => return Ok(()),
            _ => {
                let s = sym - 257;
                if s >= 29 {
                    return Err(InflateError::Corrupt);
                }
                let len = LEN_BASE[s] as usize + r.take(LEN_EXTRA[s] as u32)? as usize;
                let ds = r.decode(dist)? as usize;
                if ds >= 30 {
                    return Err(InflateError::Corrupt);
                }
                let d = DIST_BASE[ds] as usize + r.take(DIST_EXTRA[ds] as u32)? as usize;
                if d > out.len() {
                    return Err(InflateError::Corrupt);
                }
                let start = out.len() - d;
                for k in 0..len {
                    let b = out[start + k];
                    out.push(b);
                }
            }
        }
    }
}

/// Decompresses a complete zlib stream (header, DEFLATE data; the Adler-32 trailer is not checked).
pub fn zlib_decompress(input: &[u8], size_hint: usize) -> Result<Vec<u8>, InflateError> {
    if input.len() < 2 {
        return Err(InflateError::Truncated);
    }
    if input[0] & 0x0F != 8 || (u16::from(input[0]) << 8 | u16::from(input[1])) % 31 != 0 {
        return Err(InflateError::Corrupt);
    }
    let mut r = Reader {
        data: input,
        pos: 2,
        bits: 0,
        nbits: 0,
    };
    let mut out = Vec::with_capacity(size_hint);
    loop {
        let last = r.bit()?;
        match r.take(2)? {
            0 => {
                r.nbits = 0;
                let hdr = input.get(r.pos..r.pos + 4).ok_or(InflateError::Truncated)?;
                let len = u16::from_le_bytes([hdr[0], hdr[1]]);
                if len != !u16::from_le_bytes([hdr[2], hdr[3]]) {
                    return Err(InflateError::Corrupt);
                }
                let body = input
                    .get(r.pos + 4..r.pos + 4 + len as usize)
                    .ok_or(InflateError::Truncated)?;
                out.extend_from_slice(body);
                r.pos += 4 + len as usize;
            }
            1 => {
                let (l, d) = fixed_tables()?;
                inflate_block(&mut r, &mut out, &l, &d)?;
            }
            2 => {
                let (l, d) = dynamic_tables(&mut r)?;
                inflate_block(&mut r, &mut out, &l, &d)?;
            }
            _ => return Err(InflateError::Corrupt),
        }
        if last == 1 {
            return Ok(out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Streams produced by Python's zlib (level 0 = stored, 1 and 9 = fixed/dynamic Huffman).
    const HELLO: &[u8] = &[
        0x78, 0x9c, 0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0xe7, 0x02, 0x00, 0x08, 0x4b, 0x02, 0x1f,
    ];
    const STORED: &[u8] = &[
        0x78, 0x01, 0x01, 0x03, 0x00, 0xfc, 0xff, b'a', b'b', b'c', 0x02, 0x4d, 0x01, 0x27,
    ];

    // Level-9 stream of `DYNAMIC_TEXT` repeated three times: a dynamic Huffman block with back references.
    const DYNAMIC: &[u8] = &[
        0x78, 0xda, 0xed, 0x8f, 0x4d, 0x0e, 0x82, 0x30, 0x14, 0x84, 0xf7, 0x3d, 0xc5, 0x3b, 0x80,
        0x92, 0x02, 0xa5, 0x14, 0x63, 0x8c, 0x17, 0x70, 0xe3, 0x0d, 0x5e, 0xdb, 0xc7, 0x8f, 0x02,
        0xc5, 0x52, 0x14, 0x3c, 0xbd, 0xd1, 0xb8, 0x32, 0xf1, 0x00, 0x26, 0xce, 0x66, 0xe6, 0xcb,
        0xac, 0xbe, 0xe0, 0x89, 0x40, 0x68, 0x95, 0x64, 0xd6, 0x48, 0x91, 0x18, 0x2d, 0x49, 0x17,
        0xc8, 0x25, 0xa7, 0x4c, 0xe8, 0x52, 0x59, 0x59, 0x24, 0x4a, 0x95, 0x9a, 0x48, 0x14, 0x5c,
        0xb0, 0x01, 0x3d, 0xf5, 0x01, 0x78, 0x9c, 0xa4, 0x22, 0x93, 0xb9, 0x2a, 0x50, 0x1b, 0x4b,
        0xe5, 0x37, 0x66, 0x38, 0x85, 0xda, 0x79, 0x38, 0x4e, 0x63, 0x58, 0x60, 0xeb, 0x9f, 0xb5,
        0xa7, 0x19, 0xbb, 0xa1, 0xa5, 0xc8, 0xb8, 0x6e, 0x07, 0x71, 0xce, 0xdf, 0x81, 0x35, 0x4f,
        0x39, 0x67, 0xec, 0x10, 0x8b, 0x0d, 0x84, 0x9a, 0xe0, 0x32, 0x35, 0xe6, 0x0c, 0xda, 0xbb,
        0x5b, 0x0f, 0xa5, 0x9b, 0xe1, 0x34, 0x75, 0xc3, 0x08, 0xee, 0x4a, 0xfe, 0x75, 0xb7, 0x78,
        0x5f, 0xc0, 0xba, 0x6a, 0x05, 0x58, 0x61, 0xd3, 0x03, 0xf6, 0xf6, 0x73, 0x45, 0x2c, 0xfc,
        0xed, 0x7e, 0xd6, 0xee, 0x01, 0x16, 0x30, 0xcc, 0x28,
    ];
    const DYNAMIC_TEXT: &str = "tree 4b825dc642cb6eb9a060e54bf8d69288fbee4904\nparent 0123456789abcdef0123456789abcdef01234567\nauthor Rusty <rusty@example.com> 1700000000 -0300\n\nM14: the quick brown fox jumps over the lazy dog, again and again and again.\n";

    #[test]
    fn dynamic_huffman() {
        let want = DYNAMIC_TEXT.repeat(3);
        assert_eq!(zlib_decompress(DYNAMIC, 0).unwrap(), want.as_bytes());
        assert_eq!(
            zlib_decompress(&DYNAMIC[..DYNAMIC.len() - 30], 0),
            Err(InflateError::Truncated)
        );
    }

    #[test]
    fn fixed_huffman() {
        assert_eq!(zlib_decompress(HELLO, 0).unwrap(), b"hello\n");
    }

    #[test]
    fn stored_block() {
        assert_eq!(zlib_decompress(STORED, 0).unwrap(), b"abc");
    }

    #[test]
    fn truncated_and_corrupt_are_told_apart() {
        assert_eq!(
            zlib_decompress(&HELLO[..6], 0),
            Err(InflateError::Truncated)
        );
        assert_eq!(
            zlib_decompress(&[0x00, 0x00, 0x00], 0),
            Err(InflateError::Corrupt)
        );
        assert_eq!(zlib_decompress(&[0x78], 0), Err(InflateError::Truncated));
    }
}
