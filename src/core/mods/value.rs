//! Values across the boundary of `rusty-luau.dll`: the compact binary encoding of
//! `mods/engine/rusty_luau.h`, and the model the host works with.
//!
//! The encoding, all integers little-endian:
//!
//! ```text
//! 0 nil | 1 false | 2 true | 3 number (f64) | 4 string (u32 len + bytes)
//! 5 list (u32 count + values) | 6 map (u32 count + (key, value)*) | 7 function (u32 handle)
//! ```
//!
//! A map key is a bare string (u32 length + bytes, no tag). A call's arguments are one list.
//! Nesting is limited to [`MAX_DEPTH`] levels. The decoder is strict: every byte must be used,
//! strings must be UTF-8, map keys must be unique, and a count can never promise more entries
//! than the input has bytes. So `decode` followed by `encode` gives back the same bytes.

use std::fmt;

/// Deepest nesting of lists and maps, in either direction (the header's limit).
pub const MAX_DEPTH: usize = 32;
/// Largest encoded value, in bytes. Covers the largest text a mod may copy (1 MiB) with room.
pub const MAX_BYTES: usize = 2 * 1024 * 1024;

const NIL: u8 = 0;
const FALSE: u8 = 1;
const TRUE: u8 = 2;
const NUMBER: u8 = 3;
const STRING: u8 = 4;
const LIST: u8 = 5;
const MAP: u8 = 6;
const FUNCTION: u8 = 7;

/// A value that crosses the boundary.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Nil,
    Bool(bool),
    Number(f64),
    Str(String),
    List(Vec<Value>),
    /// Pairs in order. Keys are unique after decoding.
    Map(Vec<(String, Value)>),
    /// A Lua function, held by the engine under this handle until it is released.
    Function(u32),
}

/// Why a value could not be encoded or decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueError {
    /// The input ends in the middle of a value.
    Truncated,
    /// A tag that the encoding does not define.
    UnknownTag(u8),
    /// Nested deeper than [`MAX_DEPTH`].
    TooDeep,
    /// Larger than [`MAX_BYTES`].
    TooLarge,
    /// A count promises more entries than the bytes left could hold.
    BadCount,
    /// A string is not UTF-8.
    NotUtf8,
    /// Two entries of one map have the same key.
    DuplicateKey,
    /// Bytes are left over after the value.
    Trailing,
    /// The argument list is not a list.
    NotAList,
}

impl fmt::Display for ValueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ValueError::Truncated => write!(f, "value ends too early"),
            ValueError::UnknownTag(tag) => write!(f, "unknown value tag {tag}"),
            ValueError::TooDeep => write!(f, "value nested more than {MAX_DEPTH} levels"),
            ValueError::TooLarge => write!(f, "value larger than {MAX_BYTES} bytes"),
            ValueError::BadCount => write!(f, "count larger than the value"),
            ValueError::NotUtf8 => write!(f, "string is not UTF-8"),
            ValueError::DuplicateKey => write!(f, "duplicate map key"),
            ValueError::Trailing => write!(f, "bytes after the value"),
            ValueError::NotAList => write!(f, "arguments are not a list"),
        }
    }
}

/// Encodes one value.
pub fn encode(value: &Value) -> Result<Vec<u8>, ValueError> {
    let mut out = Writer { bytes: Vec::new() };
    out.value(value, 0)?;
    Ok(out.bytes)
}

/// Encodes an argument list (the form `rl_call` takes).
pub fn encode_args(args: &[Value]) -> Result<Vec<u8>, ValueError> {
    let mut out = Writer { bytes: Vec::new() };
    out.put(&[LIST])?;
    out.count(args.len())?;
    for arg in args {
        out.value(arg, 1)?;
    }
    Ok(out.bytes)
}

/// Decodes exactly one value; the whole input must be that value.
pub fn decode(bytes: &[u8]) -> Result<Value, ValueError> {
    let mut reader = Reader::new(bytes)?;
    let value = reader.value(0)?;
    reader.finish()?;
    Ok(value)
}

/// Decodes an argument list; the whole input must be one list.
pub fn decode_args(bytes: &[u8]) -> Result<Vec<Value>, ValueError> {
    let mut reader = Reader::new(bytes)?;
    let tag = reader.byte()?;
    if tag != LIST {
        return Err(ValueError::NotAList);
    }
    let count = reader.count(1)?;
    let mut args = Vec::with_capacity(count);
    for _ in 0..count {
        args.push(reader.value(1)?);
    }
    reader.finish()?;
    Ok(args)
}

struct Writer {
    bytes: Vec<u8>,
}

impl Writer {
    fn put(&mut self, bytes: &[u8]) -> Result<(), ValueError> {
        if self.bytes.len() + bytes.len() > MAX_BYTES {
            return Err(ValueError::TooLarge);
        }
        self.bytes.extend_from_slice(bytes);
        Ok(())
    }

    fn count(&mut self, n: usize) -> Result<(), ValueError> {
        let n = u32::try_from(n).map_err(|_| ValueError::TooLarge)?;
        self.put(&n.to_le_bytes())
    }

    fn string(&mut self, s: &str) -> Result<(), ValueError> {
        let len = u32::try_from(s.len()).map_err(|_| ValueError::TooLarge)?;
        self.put(&len.to_le_bytes())?;
        self.put(s.as_bytes())
    }

    fn value(&mut self, value: &Value, depth: usize) -> Result<(), ValueError> {
        if depth > MAX_DEPTH {
            return Err(ValueError::TooDeep);
        }
        match value {
            Value::Nil => self.put(&[NIL]),
            Value::Bool(false) => self.put(&[FALSE]),
            Value::Bool(true) => self.put(&[TRUE]),
            Value::Number(n) => {
                self.put(&[NUMBER])?;
                self.put(&n.to_le_bytes())
            }
            Value::Str(s) => {
                self.put(&[STRING])?;
                self.string(s)
            }
            Value::List(items) => {
                self.put(&[LIST])?;
                self.count(items.len())?;
                items
                    .iter()
                    .try_for_each(|item| self.value(item, depth + 1))
            }
            Value::Map(pairs) => {
                self.put(&[MAP])?;
                self.count(pairs.len())?;
                for (key, item) in pairs {
                    self.string(key)?;
                    self.value(item, depth + 1)?;
                }
                Ok(())
            }
            Value::Function(handle) => {
                self.put(&[FUNCTION])?;
                self.put(&handle.to_le_bytes())
            }
        }
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Result<Reader<'a>, ValueError> {
        if bytes.len() > MAX_BYTES {
            return Err(ValueError::TooLarge);
        }
        Ok(Reader { bytes, pos: 0 })
    }

    fn left(&self) -> usize {
        self.bytes.len() - self.pos
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], ValueError> {
        if self.left() < n {
            return Err(ValueError::Truncated);
        }
        let slice = &self.bytes[self.pos..self.pos + n];
        self.pos += n;
        Ok(slice)
    }

    fn byte(&mut self) -> Result<u8, ValueError> {
        Ok(self.take(1)?[0])
    }

    fn u32(&mut self) -> Result<u32, ValueError> {
        let raw = self.take(4)?;
        Ok(u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]))
    }

    /// A count of entries that take at least `min_size` bytes each.
    fn count(&mut self, min_size: usize) -> Result<usize, ValueError> {
        let n = self.u32()? as usize;
        if n > self.left() / min_size {
            return Err(ValueError::BadCount);
        }
        Ok(n)
    }

    fn text(&mut self) -> Result<String, ValueError> {
        let len = self.u32()? as usize;
        let raw = self.take(len)?;
        std::str::from_utf8(raw)
            .map(str::to_owned)
            .map_err(|_| ValueError::NotUtf8)
    }

    fn value(&mut self, depth: usize) -> Result<Value, ValueError> {
        if depth > MAX_DEPTH {
            return Err(ValueError::TooDeep);
        }
        match self.byte()? {
            NIL => Ok(Value::Nil),
            FALSE => Ok(Value::Bool(false)),
            TRUE => Ok(Value::Bool(true)),
            NUMBER => {
                let raw = self.take(8)?;
                let mut bits = [0u8; 8];
                bits.copy_from_slice(raw);
                Ok(Value::Number(f64::from_le_bytes(bits)))
            }
            STRING => Ok(Value::Str(self.text()?)),
            LIST => {
                let count = self.count(1)?;
                let mut items = Vec::with_capacity(count);
                for _ in 0..count {
                    items.push(self.value(depth + 1)?);
                }
                Ok(Value::List(items))
            }
            MAP => {
                // A key takes at least 4 bytes (its length) and a value at least 1.
                let count = self.count(5)?;
                let mut pairs: Vec<(String, Value)> = Vec::with_capacity(count);
                for _ in 0..count {
                    let key = self.text()?;
                    let item = self.value(depth + 1)?;
                    pairs.push((key, item));
                }
                let mut keys: Vec<&str> = pairs.iter().map(|(key, _)| key.as_str()).collect();
                keys.sort_unstable();
                if keys.iter().zip(keys.iter().skip(1)).any(|(a, b)| a == b) {
                    return Err(ValueError::DuplicateKey);
                }
                Ok(Value::Map(pairs))
            }
            FUNCTION => {
                let raw = self.take(4)?;
                Ok(Value::Function(u32::from_le_bytes([
                    raw[0], raw[1], raw[2], raw[3],
                ])))
            }
            tag => Err(ValueError::UnknownTag(tag)),
        }
    }

    fn finish(&self) -> Result<(), ValueError> {
        if self.left() == 0 {
            Ok(())
        } else {
            Err(ValueError::Trailing)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(n: f64) -> Value {
        Value::Number(n)
    }

    #[test]
    fn scalars_have_the_bytes_the_header_documents() {
        assert_eq!(encode(&Value::Nil).unwrap(), [0]);
        assert_eq!(encode(&Value::Bool(false)).unwrap(), [1]);
        assert_eq!(encode(&Value::Bool(true)).unwrap(), [2]);
        let mut one_and_a_half = vec![NUMBER];
        one_and_a_half.extend_from_slice(&1.5f64.to_le_bytes());
        assert_eq!(encode(&number(1.5)).unwrap(), one_and_a_half);
        assert_eq!(
            encode(&Value::Str("ab".into())).unwrap(),
            [4, 2, 0, 0, 0, b'a', b'b']
        );
        assert_eq!(encode(&Value::Str(String::new())).unwrap(), [4, 0, 0, 0, 0]);
        assert_eq!(encode(&Value::Function(7)).unwrap(), [7, 7, 0, 0, 0]);
    }

    #[test]
    fn containers_have_the_bytes_the_header_documents() {
        assert_eq!(encode(&Value::List(vec![])).unwrap(), [5, 0, 0, 0, 0]);
        assert_eq!(
            encode(&Value::List(vec![Value::Nil, Value::Bool(true)])).unwrap(),
            [5, 2, 0, 0, 0, 0, 2]
        );
        // A map key is a bare string: no tag before its length.
        assert_eq!(
            encode(&Value::Map(vec![("k".into(), Value::Nil)])).unwrap(),
            [6, 1, 0, 0, 0, 1, 0, 0, 0, b'k', 0]
        );
    }

    #[test]
    fn argument_lists_are_one_list_value() {
        let args = [Value::Str("x".into()), number(2.0)];
        let as_value = encode(&Value::List(args.to_vec())).unwrap();
        assert_eq!(encode_args(&args).unwrap(), as_value);
        assert_eq!(decode_args(&as_value).unwrap(), args);
        assert_eq!(encode_args(&[]).unwrap(), [5, 0, 0, 0, 0]);
    }

    fn sample() -> Value {
        Value::Map(vec![
            ("name".into(), Value::Str("héllo ✓ 😀".into())),
            (
                "nums".into(),
                Value::List(vec![number(0.0), number(-0.0), number(f64::INFINITY)]),
            ),
            ("empty".into(), Value::Map(vec![])),
            (
                "flags".into(),
                Value::List(vec![Value::Bool(true), Value::Bool(false), Value::Nil]),
            ),
            ("handle".into(), Value::Function(u32::MAX)),
        ])
    }

    #[test]
    fn values_round_trip() {
        let value = sample();
        let encoded = encode(&value).unwrap();
        assert_eq!(decode(&encoded).unwrap(), value);
        assert_eq!(encode(&decode(&encoded).unwrap()).unwrap(), encoded);
    }

    #[test]
    fn numbers_keep_their_bit_pattern() {
        for n in [
            0.0,
            -0.0,
            f64::MIN_POSITIVE,
            f64::MAX,
            f64::INFINITY,
            f64::NEG_INFINITY,
        ] {
            let back = decode(&encode(&number(n)).unwrap()).unwrap();
            match back {
                Value::Number(m) => assert_eq!(m.to_bits(), n.to_bits(), "{n}"),
                other => panic!("{other:?}"),
            }
        }
        let nan = f64::from_bits(0x7ff8_0000_0000_1234);
        match decode(&encode(&number(nan)).unwrap()).unwrap() {
            Value::Number(m) => assert_eq!(m.to_bits(), nan.to_bits()),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn nesting_up_to_the_limit_is_fine_and_one_more_level_is_not() {
        let nest = |levels: usize| {
            let mut value = Value::Nil;
            for _ in 0..levels {
                value = Value::List(vec![value]);
            }
            value
        };
        // The top-level value is depth 0; MAX_DEPTH nested lists fit, one more does not.
        let ok = nest(MAX_DEPTH);
        assert_eq!(decode(&encode(&ok).unwrap()).unwrap(), ok);
        assert_eq!(encode(&nest(MAX_DEPTH + 1)), Err(ValueError::TooDeep));
        let mut deep_bytes = [LIST, 1, 0, 0, 0].repeat(MAX_DEPTH + 2);
        deep_bytes.push(NIL);
        assert_eq!(decode(&deep_bytes), Err(ValueError::TooDeep));
    }

    #[test]
    fn oversized_values_are_refused_both_ways() {
        let big = Value::Str("x".repeat(MAX_BYTES));
        assert_eq!(encode(&big), Err(ValueError::TooLarge));
        let fits = Value::Str("x".repeat(MAX_BYTES - 5));
        let encoded = encode(&fits).unwrap();
        assert_eq!(encoded.len(), MAX_BYTES);
        assert_eq!(decode(&encoded).unwrap(), fits);
        assert_eq!(decode(&vec![NIL; MAX_BYTES + 1]), Err(ValueError::TooLarge));
    }

    #[test]
    fn truncated_input_is_an_error_at_every_cut() {
        let encoded = encode(&sample()).unwrap();
        for cut in 0..encoded.len() {
            assert!(decode(&encoded[..cut]).is_err(), "cut at {cut}");
        }
    }

    #[test]
    fn malformed_input_is_refused_with_a_reason() {
        assert_eq!(decode(&[]), Err(ValueError::Truncated));
        assert_eq!(decode(&[9]), Err(ValueError::UnknownTag(9)));
        assert_eq!(decode(&[3, 0, 0]), Err(ValueError::Truncated));
        assert_eq!(decode(&[4, 5, 0, 0, 0, b'a']), Err(ValueError::Truncated));
        assert_eq!(decode(&[4, 1, 0, 0, 0, 0xff]), Err(ValueError::NotUtf8));
        assert_eq!(decode(&[7, 1, 0, 0]), Err(ValueError::Truncated));
        assert_eq!(decode(&[0, 0]), Err(ValueError::Trailing));
        // A list of 2^32-1 values cannot fit in a few bytes: refused before any allocation.
        assert_eq!(
            decode(&[5, 0xff, 0xff, 0xff, 0xff]),
            Err(ValueError::BadCount)
        );
        assert_eq!(
            decode(&[6, 0xff, 0xff, 0xff, 0xff]),
            Err(ValueError::BadCount)
        );
        // Two entries, but only room for one.
        assert_eq!(
            decode(&[6, 2, 0, 0, 0, 1, 0, 0, 0, b'a', 0]),
            Err(ValueError::BadCount)
        );
    }

    #[test]
    fn duplicate_map_keys_are_refused() {
        let twice = [6, 2, 0, 0, 0, 1, 0, 0, 0, b'a', 0, 1, 0, 0, 0, b'a', 2];
        assert_eq!(decode(&twice), Err(ValueError::DuplicateKey));
        let distinct = [6, 2, 0, 0, 0, 1, 0, 0, 0, b'a', 0, 1, 0, 0, 0, b'b', 2];
        assert!(decode(&distinct).is_ok());
    }

    #[test]
    fn arguments_must_be_a_list() {
        assert_eq!(decode_args(&[0]), Err(ValueError::NotAList));
        // One element promised, no byte left for it.
        assert_eq!(decode_args(&[5, 1, 0, 0, 0]), Err(ValueError::BadCount));
        assert_eq!(
            decode_args(&[5, 1, 0, 0, 0, 2]),
            Ok(vec![Value::Bool(true)])
        );
        assert_eq!(decode_args(&[5, 0, 0, 0, 0, 0]), Err(ValueError::Trailing));
    }

    #[test]
    fn decoding_never_panics_and_only_accepts_what_it_can_reproduce() {
        // Deterministic pseudo-random inputs (a linear congruential generator).
        let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
        let mut next = move || {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as u32
        };
        let seeds = [
            encode(&sample()).unwrap(),
            encode(&Value::List(vec![Value::Str("ab".into()), number(1.0)])).unwrap(),
        ];
        let mut accepted = 0usize;
        for round in 0..20_000 {
            let mut input: Vec<u8> = if round % 2 == 0 {
                (0..next() % 48).map(|_| next() as u8).collect()
            } else {
                seeds[round % seeds.len()].clone()
            };
            if round % 2 == 1 && !input.is_empty() {
                let at = next() as usize % input.len();
                input[at] = next() as u8;
            }
            if let Ok(value) = decode(&input) {
                accepted += 1;
                assert_eq!(encode(&value).unwrap(), input, "round {round}");
            }
        }
        assert!(accepted > 0);
    }
}
