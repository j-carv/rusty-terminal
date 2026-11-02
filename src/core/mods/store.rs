//! The per-mod key-value store: what a mod keeps between runs, as a model that serializes to a
//! small text file and parses it back.
//!
//! The file starts with a header line, `rusty-store 1`, then one entry per line:
//!
//! ```text
//! t <key> <text>        a string; the rest of the line, escaped
//! n <key> <16 hex>      a number: the bit pattern of its f64
//! b <key> 0|1           a boolean
//! ```
//!
//! Text escapes are `\\`, `\n`, `\r`, `\t`, and `\xHH` for any other control character. A number
//! is stored as its bit pattern, so every finite value (`-0.0` included) comes back exactly and
//! no float formatting is needed. Entries are written sorted by key, so one store always gives
//! the same bytes. An empty file is an empty store.
//!
//! Limits: 256 keys, and 64 KiB counting the bytes of every key and value (a number counts 8, a
//! boolean 1). A key is 1 to 64 ASCII letters, digits, `_`, `-` or `.`.

use std::fmt::{self, Write as _};

/// Most entries a store may hold.
pub const MAX_KEYS: usize = 256;
/// Most bytes a store may hold, counting keys and values.
pub const MAX_BYTES: usize = 64 * 1024;
/// Longest key, in bytes.
pub const MAX_KEY_LEN: usize = 64;

const HEADER: &str = "rusty-store 1";

/// A stored value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Text(String),
    /// Always finite: NaN and the infinities are refused.
    Number(f64),
    Bool(bool),
}

impl Value {
    fn bytes(&self) -> usize {
        match self {
            Value::Text(text) => text.len(),
            Value::Number(_) => 8,
            Value::Bool(_) => 1,
        }
    }
}

/// Why a store or a value was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreError {
    /// The key is empty, too long, or has a character outside the allowed set.
    BadKey,
    /// A number was NaN or infinite.
    NotFinite,
    /// The store already has `MAX_KEYS` keys and the key is new.
    TooManyKeys,
    /// The store would hold more than `MAX_BYTES`.
    TooLarge,
    /// The file is damaged. `line` is 1-based.
    Corrupt { line: usize, reason: &'static str },
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreError::BadKey => write!(f, "invalid key"),
            StoreError::NotFinite => write!(f, "numbers must be finite"),
            StoreError::TooManyKeys => write!(f, "a store holds at most {MAX_KEYS} keys"),
            StoreError::TooLarge => write!(f, "a store holds at most {MAX_BYTES} bytes"),
            StoreError::Corrupt { line, reason } => write!(f, "line {line}: {reason}"),
        }
    }
}

/// One mod's stored data. Entries are kept sorted by key.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Store {
    entries: Vec<(String, Value)>,
    /// Sum of `key.len() + value.bytes()` over all entries.
    bytes: usize,
}

impl Store {
    /// An empty store.
    pub fn new() -> Store {
        Store::default()
    }

    /// Number of entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the store is empty.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Bytes in use, counted as [`MAX_BYTES`] is.
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// The keys, in order.
    pub fn keys(&self) -> impl Iterator<Item = &str> + '_ {
        self.entries.iter().map(|(key, _)| key.as_str())
    }

    /// The value stored under `key`.
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.find(key).ok().map(|at| &self.entries[at].1)
    }

    /// Stores `value` under `key`, replacing any value already there. On error the store is
    /// unchanged.
    pub fn set(&mut self, key: &str, value: Value) -> Result<(), StoreError> {
        check_key(key)?;
        if let Value::Number(n) = value {
            if !n.is_finite() {
                return Err(StoreError::NotFinite);
            }
        }
        let new_cost = key.len() + value.bytes();
        match self.find(key) {
            Ok(at) => {
                let old_cost = key.len() + self.entries[at].1.bytes();
                let total = self.bytes - old_cost + new_cost;
                if total > MAX_BYTES {
                    return Err(StoreError::TooLarge);
                }
                self.bytes = total;
                self.entries[at].1 = value;
            }
            Err(at) => {
                if self.entries.len() >= MAX_KEYS {
                    return Err(StoreError::TooManyKeys);
                }
                if self.bytes + new_cost > MAX_BYTES {
                    return Err(StoreError::TooLarge);
                }
                self.bytes += new_cost;
                self.entries.insert(at, (key.to_string(), value));
            }
        }
        Ok(())
    }

    /// Removes `key`, returning its value if it was there.
    pub fn remove(&mut self, key: &str) -> Option<Value> {
        let at = self.find(key).ok()?;
        let (key, value) = self.entries.remove(at);
        self.bytes -= key.len() + value.bytes();
        Some(value)
    }

    /// The file text for this store.
    pub fn to_text(&self) -> String {
        let mut out = String::from(HEADER);
        out.push('\n');
        for (key, value) in &self.entries {
            match value {
                Value::Text(text) => {
                    let _ = write!(out, "t {key} ");
                    escape_into(text, &mut out);
                }
                Value::Number(n) => {
                    let _ = write!(out, "n {key} {:016x}", n.to_bits());
                }
                Value::Bool(b) => {
                    let _ = write!(out, "b {key} {}", u8::from(*b));
                }
            }
            out.push('\n');
        }
        out
    }

    /// Reads a store from its file text. A damaged file is an error, never a panic.
    pub fn parse(text: &str) -> Result<Store, StoreError> {
        let mut lines = text.lines().enumerate();
        let Some((_, header)) = lines.next() else {
            return Ok(Store::new());
        };
        if header != HEADER {
            return Err(corrupt(
                1,
                "not a rusty store, or a version this build does not read",
            ));
        }
        let mut store = Store::new();
        for (index, line) in lines {
            let line_no = index + 1;
            if line.is_empty() {
                continue;
            }
            let (key, value) = parse_entry(line, line_no)?;
            if store.get(key).is_some() {
                return Err(corrupt(line_no, "key appears twice"));
            }
            store.set(key, value).map_err(|error| match error {
                StoreError::BadKey => corrupt(line_no, "bad key"),
                StoreError::NotFinite => corrupt(line_no, "number is not finite"),
                StoreError::TooManyKeys => corrupt(line_no, "too many keys"),
                StoreError::TooLarge => corrupt(line_no, "store is larger than 64 KiB"),
                StoreError::Corrupt { .. } => error,
            })?;
        }
        Ok(store)
    }

    fn find(&self, key: &str) -> Result<usize, usize> {
        self.entries.binary_search_by(|(k, _)| k.as_str().cmp(key))
    }
}

fn corrupt(line: usize, reason: &'static str) -> StoreError {
    StoreError::Corrupt { line, reason }
}

fn check_key(key: &str) -> Result<(), StoreError> {
    let allowed = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.');
    if key.is_empty() || key.len() > MAX_KEY_LEN || !key.bytes().all(allowed) {
        return Err(StoreError::BadKey);
    }
    Ok(())
}

/// Splits one entry line into its key and value.
fn parse_entry(line: &str, line_no: usize) -> Result<(&str, Value), StoreError> {
    let Some((tag, rest)) = line.split_once(' ') else {
        return Err(corrupt(line_no, "expected `tag key value`"));
    };
    let Some((key, raw)) = rest.split_once(' ') else {
        return Err(corrupt(line_no, "expected `tag key value`"));
    };
    check_key(key).map_err(|_| corrupt(line_no, "bad key"))?;
    let value = match tag {
        "t" => Value::Text(unescape(raw, line_no)?),
        "n" => Value::Number(parse_number(raw, line_no)?),
        "b" => match raw {
            "0" => Value::Bool(false),
            "1" => Value::Bool(true),
            _ => return Err(corrupt(line_no, "boolean is not 0 or 1")),
        },
        _ => return Err(corrupt(line_no, "unknown entry type")),
    };
    Ok((key, value))
}

fn parse_number(raw: &str, line_no: usize) -> Result<f64, StoreError> {
    if raw.len() != 16 || !raw.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(corrupt(line_no, "number is not 16 hex digits"));
    }
    let bits = u64::from_str_radix(raw, 16)
        .map_err(|_| corrupt(line_no, "number is not 16 hex digits"))?;
    let n = f64::from_bits(bits);
    if !n.is_finite() {
        return Err(corrupt(line_no, "number is not finite"));
    }
    Ok(n)
}

fn escape_into(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                let _ = write!(out, "\\x{:02x}", c as u32);
            }
            c => out.push(c),
        }
    }
}

fn unescape(raw: &str, line_no: usize) -> Result<String, StoreError> {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c.is_control() {
            return Err(corrupt(line_no, "control character in text"));
        }
        if c != '\\' {
            out.push(c);
            continue;
        }
        let escaped = match chars.next() {
            Some('\\') => '\\',
            Some('n') => '\n',
            Some('r') => '\r',
            Some('t') => '\t',
            Some('x') => {
                let high = chars.next().and_then(|d| d.to_digit(16));
                let low = chars.next().and_then(|d| d.to_digit(16));
                match (high, low) {
                    (Some(high), Some(low)) => char::from((high * 16 + low) as u8),
                    _ => return Err(corrupt(line_no, "bad \\x escape")),
                }
            }
            _ => return Err(corrupt(line_no, "bad escape in text")),
        };
        out.push(escaped);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_come_out_sorted() {
        let mut store = Store::new();
        for key in ["b", "a", "c"] {
            store.set(key, Value::Bool(true)).unwrap();
        }
        assert_eq!(store.keys().collect::<Vec<_>>(), ["a", "b", "c"]);
    }

    fn text(s: &str) -> Value {
        Value::Text(s.to_string())
    }

    /// Two stores are the same if their entries match bit for bit (so -0.0 and 0.0 differ).
    fn same(a: &Store, b: &Store) -> bool {
        a.len() == b.len()
            && a.entries
                .iter()
                .zip(&b.entries)
                .all(|((ka, va), (kb, vb))| {
                    ka == kb
                        && match (va, vb) {
                            (Value::Number(x), Value::Number(y)) => x.to_bits() == y.to_bits(),
                            _ => va == vb,
                        }
                })
    }

    fn round_trip(store: &Store) -> Store {
        let text = store.to_text();
        let back = Store::parse(&text).unwrap_or_else(|e| panic!("{e} in {text:?}"));
        assert!(same(store, &back), "{text:?}");
        assert_eq!(back.bytes(), store.bytes());
        back
    }

    fn corrupt_at(text: &str, line: usize) {
        match Store::parse(text) {
            Err(StoreError::Corrupt { line: got, .. }) => assert_eq!(got, line, "{text:?}"),
            other => panic!("{text:?}: expected corruption, got {other:?}"),
        }
    }

    #[test]
    fn values_round_trip_through_the_file() {
        let mut store = Store::new();
        store.set("name", text("Ana")).unwrap();
        store.set("count", Value::Number(42.5)).unwrap();
        store.set("on", Value::Bool(true)).unwrap();
        store.set("off", Value::Bool(false)).unwrap();
        let back = round_trip(&store);
        assert_eq!(back.get("name"), Some(&text("Ana")));
        assert_eq!(back.get("count"), Some(&Value::Number(42.5)));
        assert_eq!(back.get("on"), Some(&Value::Bool(true)));
        assert_eq!(back.get("off"), Some(&Value::Bool(false)));
    }

    #[test]
    fn numbers_come_back_exactly() {
        let numbers = [
            0.0,
            -0.0,
            1.0 / 3.0,
            -1e300,
            f64::MIN_POSITIVE,
            f64::MAX,
            f64::from_bits(1),
            -123_456_789.5,
        ];
        let mut store = Store::new();
        for (i, n) in numbers.iter().enumerate() {
            store.set(&format!("n{i}"), Value::Number(*n)).unwrap();
        }
        let back = round_trip(&store);
        for (i, n) in numbers.iter().enumerate() {
            match back.get(&format!("n{i}")) {
                Some(Value::Number(got)) => assert_eq!(got.to_bits(), n.to_bits()),
                other => panic!("n{i}: {other:?}"),
            }
        }
    }

    #[test]
    fn text_with_escapes_and_control_characters_round_trips() {
        let tricky = "back\\slash \n new\r\ttab \u{1b}[31m \u{7f} \u{9f} é 日本 😀 \\n";
        let mut store = Store::new();
        store.set("t", text(tricky)).unwrap();
        store.set("empty", text("")).unwrap();
        store.set("ends", text("trailing \\")).unwrap();
        let back = round_trip(&store);
        assert_eq!(back.get("t"), Some(&text(tricky)));
        assert_eq!(back.get("empty"), Some(&text("")));
        assert_eq!(back.get("ends"), Some(&text("trailing \\")));
    }

    #[test]
    fn the_same_store_always_gives_the_same_bytes() {
        let mut a = Store::new();
        a.set("zeta", Value::Bool(true)).unwrap();
        a.set("alpha", text("x")).unwrap();
        let mut b = Store::new();
        b.set("alpha", text("x")).unwrap();
        b.set("zeta", Value::Bool(true)).unwrap();
        assert_eq!(a.to_text(), b.to_text());
        assert!(a
            .to_text()
            .starts_with("rusty-store 1\nt alpha x\nb zeta 1\n"));
    }

    #[test]
    fn an_empty_store_is_just_the_header() {
        let store = Store::new();
        assert!(store.is_empty());
        assert_eq!(store.to_text(), "rusty-store 1\n");
        assert!(round_trip(&store).is_empty());
    }

    #[test]
    fn an_empty_file_is_an_empty_store() {
        assert!(Store::parse("").unwrap().is_empty());
    }

    #[test]
    fn set_replaces_and_remove_takes_out() {
        let mut store = Store::new();
        store.set("k", text("first")).unwrap();
        store.set("k", text("second")).unwrap();
        assert_eq!(store.len(), 1);
        assert_eq!(store.get("k"), Some(&text("second")));
        assert_eq!(store.remove("k"), Some(text("second")));
        assert_eq!(store.remove("k"), None);
        assert!(store.is_empty());
        assert_eq!(store.bytes(), 0);
    }

    #[test]
    fn bytes_count_keys_and_values_and_follow_replacements() {
        let mut store = Store::new();
        store.set("ab", text("cde")).unwrap();
        assert_eq!(store.bytes(), 5);
        store.set("n", Value::Number(1.0)).unwrap();
        assert_eq!(store.bytes(), 5 + 1 + 8);
        store.set("ab", Value::Bool(true)).unwrap();
        assert_eq!(store.bytes(), 2 + 1 + 1 + 8);
        store.remove("n");
        assert_eq!(store.bytes(), 3);
    }

    #[test]
    fn keys_must_be_short_and_plain() {
        let mut store = Store::new();
        let long = "k".repeat(65);
        for key in ["", " ", "a b", "a/b", "é", "a=b", "tab\t", long.as_str()] {
            assert_eq!(
                store.set(key, Value::Bool(true)),
                Err(StoreError::BadKey),
                "{key:?}"
            );
        }
        store.set(&"k".repeat(64), Value::Bool(true)).unwrap();
        store.set("Mixed-Case_1.x", Value::Bool(true)).unwrap();
        assert!(!store.is_empty());
    }

    #[test]
    fn non_finite_numbers_are_refused() {
        let mut store = Store::new();
        for n in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(store.set("n", Value::Number(n)), Err(StoreError::NotFinite));
        }
        assert!(store.is_empty());
    }

    #[test]
    fn there_are_at_most_256_keys() {
        let mut store = Store::new();
        for i in 0..MAX_KEYS {
            store.set(&format!("k{i}"), Value::Bool(false)).unwrap();
        }
        assert_eq!(
            store.set("one-more", Value::Bool(false)),
            Err(StoreError::TooManyKeys)
        );
        store.set("k0", Value::Bool(true)).unwrap();
        assert_eq!(store.len(), MAX_KEYS);
    }

    #[test]
    fn there_are_at_most_64_kib_and_a_refused_write_changes_nothing() {
        let mut store = Store::new();
        store
            .set("a", text(&"x".repeat(MAX_BYTES - 1 - 1)))
            .unwrap();
        assert_eq!(store.bytes(), MAX_BYTES - 1);
        assert_eq!(store.set("b", text("yy")), Err(StoreError::TooLarge));
        assert_eq!(store.len(), 1);
        assert_eq!(store.bytes(), MAX_BYTES - 1);
        assert_eq!(
            store.set("a", text(&"x".repeat(MAX_BYTES))),
            Err(StoreError::TooLarge)
        );
        assert_eq!(store.get("a").map(|v| v.bytes()), Some(MAX_BYTES - 2));
        assert_eq!(store.set("b", Value::Bool(true)), Err(StoreError::TooLarge));
    }

    #[test]
    fn a_full_store_still_round_trips() {
        let mut store = Store::new();
        for i in 0..MAX_KEYS {
            store
                .set(&format!("key{i:03}"), text(&"v".repeat(200)))
                .unwrap();
        }
        assert!(store.bytes() <= MAX_BYTES);
        round_trip(&store);
    }

    #[test]
    fn damaged_files_are_errors_with_the_line_number() {
        let header = "rusty-store 1\n";
        match Store::parse("rusty-store 2\n") {
            Err(StoreError::Corrupt { line: 1, .. }) => {}
            other => panic!("{other:?}"),
        }
        match Store::parse("hello\n") {
            Err(StoreError::Corrupt { line: 1, .. }) => {}
            other => panic!("{other:?}"),
        }
        corrupt_at(&format!("{header}t\n"), 2);
        corrupt_at(&format!("{header}t key\n"), 2);
        corrupt_at(&format!("{header}x key 1\n"), 2);
        corrupt_at(&format!("{header}t bad/key v\n"), 2);
        corrupt_at(&format!("{header}t key a\\qb\n"), 2);
        corrupt_at(&format!("{header}t key a\\x4\n"), 2);
        corrupt_at(&format!("{header}t key a\\xzz\n"), 2);
        corrupt_at(&format!("{header}t key a\u{1}b\n"), 2);
        corrupt_at(&format!("{header}t key a\\\n"), 2);
        corrupt_at(&format!("{header}n key 4009000000\n"), 2);
        corrupt_at(&format!("{header}n key 400900000000000g\n"), 2);
        corrupt_at(&format!("{header}n key 7ff8000000000000\n"), 2);
        corrupt_at(&format!("{header}n key 7ff0000000000000\n"), 2);
        corrupt_at(&format!("{header}b key 2\n"), 2);
        corrupt_at(&format!("{header}b key true\n"), 2);
        corrupt_at(&format!("{header}t a x\nt a y\n"), 3);
        corrupt_at(&format!("{header}t a x\n\nq a y\n"), 4);
    }

    #[test]
    fn too_many_or_too_big_entries_in_a_file_are_errors() {
        let mut text = String::from("rusty-store 1\n");
        for i in 0..=MAX_KEYS {
            text.push_str(&format!("b k{i} 1\n"));
        }
        match Store::parse(&text) {
            Err(StoreError::Corrupt { reason, .. }) => assert_eq!(reason, "too many keys"),
            other => panic!("{other:?}"),
        }
        let single = format!("rusty-store 1\nt a {}\n", "x".repeat(MAX_BYTES));
        corrupt_at(&single, 2);
        let pair = format!(
            "rusty-store 1\nt a {}\nt b {}\n",
            "x".repeat(60_000),
            "y".repeat(6_000)
        );
        match Store::parse(&pair) {
            Err(StoreError::Corrupt { line: 3, reason }) => {
                assert_eq!(reason, "store is larger than 64 KiB")
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn blank_lines_in_a_file_are_skipped() {
        let store = Store::parse("rusty-store 1\n\nb a 1\n\n").unwrap();
        assert_eq!(store.get("a"), Some(&Value::Bool(true)));
    }

    #[test]
    fn a_text_value_may_be_empty_but_not_missing() {
        let store = Store::parse("rusty-store 1\nt a \n").unwrap();
        assert_eq!(store.get("a"), Some(&text("")));
        corrupt_at("rusty-store 1\nt a\n", 2);
    }

    #[test]
    fn mutated_files_never_panic_and_survivors_round_trip() {
        let mut seed = Store::new();
        seed.set("name", text("Ana \\ \"quoted\"\n")).unwrap();
        seed.set("n", Value::Number(-2.5)).unwrap();
        seed.set("flag", Value::Bool(true)).unwrap();
        let original = seed.to_text().into_bytes();

        // A small deterministic generator, so the run is the same every time.
        let mut state: u64 = 0x2545_f491_4f6c_dd1d;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for _ in 0..20_000 {
            let mut bytes = original.clone();
            let edits = 1 + (next() % 4) as usize;
            for _ in 0..edits {
                let at = (next() as usize) % bytes.len();
                match next() % 3 {
                    0 => bytes[at] = (next() % 128) as u8,
                    1 => bytes.truncate(at),
                    _ => {
                        bytes.remove(at);
                    }
                }
                if bytes.is_empty() {
                    break;
                }
            }
            let Ok(text) = String::from_utf8(bytes) else {
                continue;
            };
            if let Ok(store) = Store::parse(&text) {
                let again = Store::parse(&store.to_text()).expect("a parsed store serializes");
                assert!(same(&store, &again), "{text:?}");
            }
        }
    }

    #[test]
    fn arbitrary_garbage_never_panics() {
        for text in [
            "\u{0}",
            "rusty-store 1\n\u{0}\u{0}\n",
            "rusty-store 1\nt \u{ffff} \\",
            "rusty-store 1\nn a 0000000000000000 extra",
            "rusty-store 1\nt a \\x",
            "rusty-store 1 \n",
            "\n\n\n",
        ] {
            let _ = Store::parse(text);
        }
    }
}
