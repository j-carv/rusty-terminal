//! Streaming base64 decoder (RFC 4648, standard alphabet).
//!
//! The graphics protocol sends payloads in chunks that may end anywhere, so the decoder keeps
//! the partial group between calls. Padding is optional and ends the data; whitespace is
//! skipped; any other byte makes the stream invalid.

#[derive(Default)]
pub struct Decoder {
    acc: u32,
    n: u8,
    done: bool,
    bad: bool,
}

fn value(b: u8) -> Option<u32> {
    match b {
        b'A'..=b'Z' => Some(u32::from(b - b'A')),
        b'a'..=b'z' => Some(u32::from(b - b'a') + 26),
        b'0'..=b'9' => Some(u32::from(b - b'0') + 52),
        b'+' | b'-' => Some(62),
        b'/' | b'_' => Some(63),
        _ => None,
    }
}

impl Decoder {
    pub fn new() -> Decoder {
        Decoder::default()
    }

    /// True when an invalid byte was seen.
    pub fn is_bad(&self) -> bool {
        self.bad
    }

    /// Decodes `bytes`, appending to `out`.
    pub fn push(&mut self, bytes: &[u8], out: &mut Vec<u8>) {
        for &b in bytes {
            self.push_byte(b, out);
        }
    }

    pub fn push_byte(&mut self, b: u8, out: &mut Vec<u8>) {
        match b {
            b' ' | b'\n' | b'\r' | b'\t' => {}
            b'=' => self.done = true,
            _ => match value(b) {
                Some(v) if !self.done => {
                    self.acc = self.acc << 6 | v;
                    self.n += 1;
                    if self.n == 4 {
                        out.extend_from_slice(&[
                            (self.acc >> 16) as u8,
                            (self.acc >> 8) as u8,
                            self.acc as u8,
                        ]);
                        self.acc = 0;
                        self.n = 0;
                    }
                }
                _ => self.bad = true,
            },
        }
    }

    /// Flushes the last partial group (2 or 3 characters make 1 or 2 bytes).
    pub fn finish(&mut self, out: &mut Vec<u8>) {
        match self.n {
            2 => out.push((self.acc >> 4) as u8),
            3 => out.extend_from_slice(&[(self.acc >> 10) as u8, (self.acc >> 2) as u8]),
            1 => self.bad = true,
            _ => {}
        }
        self.acc = 0;
        self.n = 0;
    }
}

/// Decodes a whole string; `None` when it is not valid base64.
pub fn decode(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut d = Decoder::new();
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3 + 3);
    d.push(bytes, &mut out);
    d.finish(&mut out);
    (!d.is_bad()).then_some(out)
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Encodes `bytes` as padded base64.
pub fn encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(chunk.get(1).copied().unwrap_or(0)) << 8)
            | u32::from(chunk.get(2).copied().unwrap_or(0));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(ALPHABET[(n >> (18 - 6 * i)) as usize & 63]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoding_matches_the_rfc_and_round_trips() {
        assert_eq!(encode(b""), "");
        assert_eq!(encode(b"f"), "Zg==");
        assert_eq!(encode(b"fo"), "Zm8=");
        assert_eq!(encode(b"foobar"), "Zm9vYmFy");
        let data: Vec<u8> = (0..=255).cycle().take(1000).collect();
        assert_eq!(decode(encode(&data).as_bytes()).unwrap(), data);
    }

    #[test]
    fn rfc_vectors() {
        assert_eq!(decode(b"").unwrap(), b"");
        assert_eq!(decode(b"Zg==").unwrap(), b"f");
        assert_eq!(decode(b"Zm8=").unwrap(), b"fo");
        assert_eq!(decode(b"Zm9v").unwrap(), b"foo");
        assert_eq!(decode(b"Zm9vYg==").unwrap(), b"foob");
        assert_eq!(decode(b"Zm9vYmE=").unwrap(), b"fooba");
        assert_eq!(decode(b"Zm9vYmFy").unwrap(), b"foobar");
    }

    #[test]
    fn padding_is_optional_and_whitespace_is_skipped() {
        assert_eq!(decode(b"Zm9vYg").unwrap(), b"foob");
        assert_eq!(decode(b"Zm 9v\nYg").unwrap(), b"foob");
    }

    #[test]
    fn invalid_input_is_refused() {
        assert!(decode(b"Zm9v!").is_none());
        assert!(decode(b"Z").is_none());
        assert!(decode(b"Zg==Zg").is_none());
    }

    #[test]
    fn chunks_may_end_anywhere() {
        let whole = b"SGVsbG8sIHdvcmxkIQ==";
        for cut in 0..whole.len() {
            let mut d = Decoder::new();
            let mut out = Vec::new();
            d.push(&whole[..cut], &mut out);
            d.push(&whole[cut..], &mut out);
            d.finish(&mut out);
            assert_eq!(out, b"Hello, world!");
        }
    }
}
