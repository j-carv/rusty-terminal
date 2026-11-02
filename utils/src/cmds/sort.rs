//! `sort`: `-n -g -h -M -V -d -f -i -b -r -u -s -c -C -k -t -o -z -m`.
//!
//! Keys follow GNU: `-k F[.C][opts][,F[.C][opts]]`; a key without ordering options of its own
//! inherits the global ones; when all keys tie the whole line breaks the tie (unless `-s` or `-u`).

use super::ls::version_cmp;
use crate::collate;
use crate::ctx::Ctx;
use crate::opts::{self, flag, long, val, Arg, Opt};
use std::cmp::Ordering;
use std::fs;
use std::io::Write;

const SPEC: &[Opt] = &[
    flag('b', "ignore-leading-blanks"),
    flag('d', "dictionary-order"),
    flag('f', "ignore-case"),
    flag('g', "general-numeric-sort"),
    flag('h', "human-numeric-sort"),
    flag('i', "ignore-nonprinting"),
    flag('M', "month-sort"),
    flag('n', "numeric-sort"),
    flag('R', "random-sort"),
    flag('r', "reverse"),
    flag('V', "version-sort"),
    flag('c', "check"),
    flag('C', ""),
    long('\u{100}', "check-quiet", Arg::No),
    val('k', "key"),
    flag('m', "merge"),
    val('o', "output"),
    flag('s', "stable"),
    val('t', "field-separator"),
    flag('u', "unique"),
    flag('z', "zero-terminated"),
    val('T', "temporary-directory"),
    val('S', "buffer-size"),
    long('\u{101}', "parallel", Arg::Req),
];

#[derive(Clone, Copy, Default, PartialEq)]
struct Flags {
    numeric: bool,
    general: bool,
    human: bool,
    month: bool,
    version: bool,
    dict: bool,
    fold: bool,
    nonprint: bool,
    blanks: bool,
    reverse: bool,
}

impl Flags {
    fn any_order(&self) -> bool {
        self.numeric
            || self.general
            || self.human
            || self.month
            || self.version
            || self.dict
            || self.fold
            || self.nonprint
            || self.reverse
    }

    fn set(&mut self, c: char) -> bool {
        match c {
            'n' => self.numeric = true,
            'g' => self.general = true,
            'h' => self.human = true,
            'M' => self.month = true,
            'V' => self.version = true,
            'd' => self.dict = true,
            'f' => self.fold = true,
            'i' => self.nonprint = true,
            'b' => self.blanks = true,
            'r' => self.reverse = true,
            'R' => {}
            _ => return false,
        }
        true
    }
}

#[derive(Clone)]
struct Key {
    start_field: usize,
    start_char: usize,
    /// 0 = to the end of the line.
    end_field: usize,
    end_char: usize,
    flags: Flags,
    /// The key had its own ordering options (so it does not inherit the global ones).
    own: bool,
    /// Own `b` flag on the start/end position.
    blanks: bool,
}

fn parse_pos(s: &str) -> Result<(usize, usize, Flags), String> {
    let digits = s.bytes().take_while(u8::is_ascii_digit).count();
    let field: usize = s[..digits]
        .parse()
        .map_err(|_| format!("invalid number at field start: invalid count at start of '{s}'"))?;
    let mut rest = &s[digits..];
    let mut chr = 0;
    if let Some(r) = rest.strip_prefix('.') {
        let d = r.bytes().take_while(u8::is_ascii_digit).count();
        chr = r[..d]
            .parse()
            .map_err(|_| format!("invalid number after '.': invalid count at start of '{r}'"))?;
        rest = &r[d..];
    }
    let mut f = Flags::default();
    for ch in rest.chars() {
        if !f.set(ch) {
            return Err(format!("invalid option -- '{ch}' in key '{s}'"));
        }
    }
    Ok((field, chr, f))
}

fn parse_key(spec: &str) -> Result<Key, String> {
    let (a, b) = match spec.split_once(',') {
        Some((a, b)) => (a, Some(b)),
        None => (spec, None),
    };
    let (sf, sc, f1) = parse_pos(a)?;
    if sf == 0 {
        return Err(format!(
            "field number is zero: invalid field specification '{spec}'"
        ));
    }
    let (mut ef, mut ec, mut f2) = (0, 0, Flags::default());
    if let Some(b) = b {
        let (f, c, fl) = parse_pos(b)?;
        if f == 0 {
            return Err(format!(
                "field number is zero: invalid field specification '{spec}'"
            ));
        }
        (ef, ec, f2) = (f, c, fl);
    }
    let mut flags = f1;
    for (dst, src) in [
        (&mut flags.numeric, f2.numeric),
        (&mut flags.general, f2.general),
        (&mut flags.human, f2.human),
        (&mut flags.month, f2.month),
        (&mut flags.version, f2.version),
        (&mut flags.dict, f2.dict),
        (&mut flags.fold, f2.fold),
        (&mut flags.nonprint, f2.nonprint),
        (&mut flags.reverse, f2.reverse),
    ] {
        *dst |= src;
    }
    let own = flags.any_order();
    Ok(Key {
        start_field: sf,
        start_char: sc,
        end_field: ef,
        end_char: ec,
        flags,
        own,
        blanks: f1.blanks || f2.blanks,
    })
}

fn is_blank(b: u8) -> bool {
    b == b' ' || b == b'\t'
}

struct Ctxt {
    tab: Option<u8>,
    global: Flags,
    keys: Vec<Key>,
    stable: bool,
    unique: bool,
    bytewise: bool,
}

impl Ctxt {
    /// Start offset of the key in `line`.
    fn begin(&self, line: &[u8], k: &Key, blanks: bool) -> usize {
        let lim = line.len();
        let mut p = 0;
        let mut skip = k.start_field - 1;
        match self.tab {
            Some(t) => {
                while p < lim && skip > 0 {
                    skip -= 1;
                    while p < lim && line[p] != t {
                        p += 1;
                    }
                    if p < lim {
                        p += 1;
                    }
                }
            }
            None => {
                while p < lim && skip > 0 {
                    skip -= 1;
                    while p < lim && is_blank(line[p]) {
                        p += 1;
                    }
                    while p < lim && !is_blank(line[p]) {
                        p += 1;
                    }
                }
            }
        }
        if blanks {
            while p < lim && is_blank(line[p]) {
                p += 1;
            }
        }
        if k.start_char > 0 {
            p = (p + k.start_char - 1).min(lim);
        }
        p
    }

    /// End offset (exclusive) of the key in `line`.
    fn limit(&self, line: &[u8], k: &Key, blanks: bool) -> usize {
        let lim = line.len();
        if k.end_field == 0 {
            return lim;
        }
        let mut p = 0;
        let mut eword = k.end_field - 1;
        if k.end_char == 0 {
            eword += 1;
        }
        match self.tab {
            Some(t) => {
                while p < lim && eword > 0 {
                    eword -= 1;
                    while p < lim && line[p] != t {
                        p += 1;
                    }
                    if p < lim && (eword > 0 || k.end_char > 0) {
                        p += 1;
                    }
                }
            }
            None => {
                while p < lim && eword > 0 {
                    eword -= 1;
                    while p < lim && is_blank(line[p]) {
                        p += 1;
                    }
                    while p < lim && !is_blank(line[p]) {
                        p += 1;
                    }
                }
            }
        }
        if k.end_char > 0 {
            if blanks {
                while p < lim && is_blank(line[p]) {
                    p += 1;
                }
            }
            p = (p + k.end_char).min(lim);
        }
        p
    }

    fn compare_keys(&self, a: &[u8], b: &[u8]) -> Ordering {
        if self.keys.is_empty() {
            return self.compare_text(a, b, &self.global);
        }
        for k in &self.keys {
            let f = if k.own { k.flags } else { self.global };
            let blanks = k.blanks || (!k.own && self.global.blanks);
            let slice = |line: &'_ [u8]| -> Vec<u8> {
                let s = self.begin(line, k, blanks);
                let e = self.limit(line, k, blanks).max(s);
                line[s..e].to_vec()
            };
            let ord = self.compare_text(&slice(a), &slice(b), &f);
            if ord != Ordering::Equal {
                return ord;
            }
        }
        Ordering::Equal
    }

    fn compare_text(&self, a: &[u8], b: &[u8], f: &Flags) -> Ordering {
        let (a, b) = if f.blanks && self.keys.is_empty() {
            (trim_blanks(a), trim_blanks(b))
        } else {
            (a, b)
        };
        let ord = if f.numeric {
            cmp_numeric(a, b)
        } else if f.general {
            cmp_general(a, b)
        } else if f.human {
            cmp_human(a, b)
        } else if f.month {
            month_of(a).cmp(&month_of(b))
        } else if f.version {
            version_cmp(&String::from_utf8_lossy(a), &String::from_utf8_lossy(b))
        } else {
            self.cmp_plain(a, b, f)
        };
        if f.reverse {
            ord.reverse()
        } else {
            ord
        }
    }

    fn cmp_plain(&self, a: &[u8], b: &[u8], f: &Flags) -> Ordering {
        if !(f.dict || f.fold || f.nonprint) {
            return self.cmp_bytes(a, b);
        }
        let tr = |s: &[u8]| -> Vec<u8> {
            s.iter()
                .copied()
                .filter(|&c| {
                    (!f.nonprint || (0x20..0x7f).contains(&c) || c >= 0x80)
                        && (!f.dict || c.is_ascii_alphanumeric() || is_blank(c) || c >= 0x80)
                })
                .map(|c| if f.fold { c.to_ascii_uppercase() } else { c })
                .collect()
        };
        self.cmp_bytes(&tr(a), &tr(b))
    }

    fn cmp_bytes(&self, a: &[u8], b: &[u8]) -> Ordering {
        if self.bytewise {
            a.cmp(b)
        } else {
            collate::folded(&String::from_utf8_lossy(a), &String::from_utf8_lossy(b))
        }
    }

    fn compare_lines(&self, a: &[u8], b: &[u8]) -> Ordering {
        let ord = self.compare_keys(a, b);
        if ord != Ordering::Equal || self.stable || self.unique {
            return ord;
        }
        let last = a.cmp(b);
        if self.global.reverse {
            last.reverse()
        } else {
            last
        }
    }
}

fn trim_blanks(s: &[u8]) -> &[u8] {
    let n = s.iter().take_while(|&&b| is_blank(b)).count();
    &s[n..]
}

/// A decimal number read from the start of a line: sign, integer digits without leading
/// zeros, fraction digits without trailing zeros.
struct Num<'a> {
    neg: bool,
    int: &'a [u8],
    frac: &'a [u8],
    rest: &'a [u8],
}

fn parse_num(s: &[u8]) -> Num<'_> {
    let s = trim_blanks(s);
    let (neg, s) = match s.first() {
        Some(b'-') => (true, &s[1..]),
        _ => (false, s),
    };
    let di = s.iter().take_while(|b| b.is_ascii_digit()).count();
    let mut int = &s[..di];
    let mut rest = &s[di..];
    let mut frac: &[u8] = &[];
    if rest.first() == Some(&b'.') {
        let df = rest[1..].iter().take_while(|b| b.is_ascii_digit()).count();
        if di > 0 || df > 0 {
            frac = &rest[1..1 + df];
            rest = &rest[1 + df..];
        }
    }
    while int.first() == Some(&b'0') {
        int = &int[1..];
    }
    while frac.last() == Some(&b'0') {
        frac = &frac[..frac.len() - 1];
    }
    Num {
        neg,
        int,
        frac,
        rest,
    }
}

fn cmp_magnitude(a: &Num, b: &Num) -> Ordering {
    a.int
        .len()
        .cmp(&b.int.len())
        .then_with(|| a.int.cmp(b.int))
        .then_with(|| a.frac.cmp(b.frac))
}

fn cmp_signed(a: &Num, b: &Num) -> Ordering {
    let a_zero = a.int.is_empty() && a.frac.is_empty();
    let b_zero = b.int.is_empty() && b.frac.is_empty();
    let (an, bn) = (a.neg && !a_zero, b.neg && !b_zero);
    match (an, bn) {
        (false, true) => Ordering::Greater,
        (true, false) => Ordering::Less,
        (false, false) => cmp_magnitude(a, b),
        (true, true) => cmp_magnitude(b, a),
    }
}

fn cmp_numeric(a: &[u8], b: &[u8]) -> Ordering {
    cmp_signed(&parse_num(a), &parse_num(b))
}

/// Index of the SI/IEC suffix letter after a number (0 = none).
fn suffix_rank(rest: &[u8]) -> usize {
    match rest.first() {
        Some(b'K' | b'k') => 1,
        Some(b'M') => 2,
        Some(b'G') => 3,
        Some(b'T') => 4,
        Some(b'P') => 5,
        Some(b'E') => 6,
        Some(b'Z') => 7,
        Some(b'Y') => 8,
        _ => 0,
    }
}

fn cmp_human(a: &[u8], b: &[u8]) -> Ordering {
    let (x, y) = (parse_num(a), parse_num(b));
    let (rx, ry) = (suffix_rank(x.rest), suffix_rank(y.rest));
    let zero = |n: &Num| n.int.is_empty() && n.frac.is_empty();
    match (x.neg && !zero(&x), y.neg && !zero(&y)) {
        (false, true) => Ordering::Greater,
        (true, false) => Ordering::Less,
        (false, false) => rx.cmp(&ry).then_with(|| cmp_magnitude(&x, &y)),
        (true, true) => ry.cmp(&rx).then_with(|| cmp_magnitude(&y, &x)),
    }
}

/// `strtod`-like prefix: `None` when the line does not start with a number.
fn parse_general(s: &[u8]) -> Option<f64> {
    let t = String::from_utf8_lossy(trim_blanks(s)).into_owned();
    let b = t.as_bytes();
    let mut i = 0;
    if matches!(b.first(), Some(b'+' | b'-')) {
        i += 1;
    }
    let lower = t[i..].to_ascii_lowercase();
    if lower.starts_with("infinity") {
        return Some(if b.first() == Some(&b'-') {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        });
    }
    if lower.starts_with("inf") {
        return Some(if b.first() == Some(&b'-') {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        });
    }
    if lower.starts_with("nan") {
        return Some(f64::NAN);
    }
    // Hexadecimal integers (`0x1F`), like strtod.
    if let Some(digits) = lower.strip_prefix("0x") {
        let hex: String = digits.chars().take_while(char::is_ascii_hexdigit).collect();
        if let Ok(v) = u128::from_str_radix(&hex, 16) {
            let v = v as f64;
            return Some(if b.first() == Some(&b'-') { -v } else { v });
        }
    }
    let ds = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    if i < b.len() && b[i] == b'.' {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
    }
    if i == ds || (i == ds + 1 && b[ds] == b'.') {
        return None;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        let mut j = i + 1;
        if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
            j += 1;
        }
        let es = j;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        if j > es {
            i = j;
        }
    }
    t[..i].parse().ok()
}

fn cmp_general(a: &[u8], b: &[u8]) -> Ordering {
    let (x, y) = (
        parse_general(a).filter(|v| !v.is_nan()),
        parse_general(b).filter(|v| !v.is_nan()),
    );
    match (x, y) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Less,
        (Some(_), None) => Ordering::Greater,
        (Some(p), Some(q)) => p.partial_cmp(&q).unwrap_or(Ordering::Equal),
    }
}

fn month_of(s: &[u8]) -> usize {
    let t = trim_blanks(s);
    if t.len() < 3 {
        return 0;
    }
    let m = t[..3].to_ascii_uppercase();
    [
        "JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC",
    ]
    .iter()
    .position(|n| n.as_bytes() == m.as_slice())
    .map_or(0, |i| i + 1)
}

fn split_lines(data: &[u8], term: u8) -> Vec<&[u8]> {
    let mut v: Vec<&[u8]> = data.split(|&b| b == term).collect();
    if v.last().is_some_and(|l| l.is_empty()) {
        v.pop();
    }
    v
}

pub fn run(c: &mut Ctx, args: Vec<String>) -> i32 {
    let p = match opts::parse(SPEC, &args, true) {
        Ok(p) => p,
        Err(e) => return c.usage(e, 2),
    };
    let mut global = Flags::default();
    for (id, _) in &p.opts {
        global.set(*id);
    }
    let mut keys = Vec::new();
    for k in p.values('k') {
        match parse_key(k) {
            Ok(k) => keys.push(k),
            Err(e) => return c.usage(e, 2),
        }
    }
    let tab = match p.value('t') {
        None => None,
        Some("\\0") => Some(0),
        Some(t) if t.len() == 1 => Some(t.as_bytes()[0]),
        Some(t) => return c.usage(format_args!("multi-character tab '{t}'"), 2),
    };
    let term = if p.has('z') { 0u8 } else { b'\n' };
    let cx = Ctxt {
        tab,
        global,
        keys,
        stable: p.has('s'),
        unique: p.has('u'),
        bytewise: collate::is_bytewise(),
    };
    let mut files = p.operand_strings();
    if files.is_empty() {
        files.push("-".into());
    }
    let mut data = Vec::new();
    for f in &files {
        match c.read_input(f) {
            Ok(mut d) => {
                if !data.is_empty() && !data.ends_with(&[term]) {
                    data.push(term);
                }
                data.append(&mut d);
            }
            Err(e) => {
                c.error(format_args!(
                    "cannot read: {f}: {}",
                    crate::fsx::err_text(&e)
                ));
                return 2;
            }
        }
    }
    let mut lines = split_lines(&data, term);
    if p.has('c') || p.has('C') || p.has('\u{100}') {
        return check(c, &cx, &lines, &files[0], p.has('C') || p.has('\u{100}'));
    }
    lines.sort_by(|a, b| cx.compare_lines(a, b));
    if cx.unique {
        lines.dedup_by(|b, a| cx.compare_keys(a, b) == Ordering::Equal);
    }
    let mut out = Vec::with_capacity(data.len() + 1);
    for l in &lines {
        out.extend_from_slice(l);
        out.push(term);
    }
    match p.value('o') {
        Some(path) => {
            if let Err(e) = fs::File::create(path).and_then(|mut f| f.write_all(&out)) {
                c.error(format_args!(
                    "open failed: {path}: {}",
                    crate::fsx::err_text(&e)
                ));
                return 2;
            }
        }
        None => c.out.bytes(&out),
    }
    0
}

fn check(c: &mut Ctx, cx: &Ctxt, lines: &[&[u8]], file: &str, quiet: bool) -> i32 {
    for i in 1..lines.len() {
        let ord = cx.compare_lines(lines[i - 1], lines[i]);
        if ord == Ordering::Greater || (cx.unique && ord == Ordering::Equal) {
            if !quiet {
                c.error(format_args!(
                    "{}:{}: disorder: {}",
                    file,
                    i + 1,
                    String::from_utf8_lossy(lines[i])
                ));
            }
            return 1;
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeric_order() {
        assert_eq!(cmp_numeric(b"10", b"9"), Ordering::Greater);
        assert_eq!(cmp_numeric(b"-1", b"-2"), Ordering::Greater);
        assert_eq!(cmp_numeric(b"1.50", b"1.5"), Ordering::Equal);
        assert_eq!(cmp_numeric(b"abc", b"0"), Ordering::Equal);
        assert_eq!(cmp_numeric(b"  7x", b"7"), Ordering::Equal);
        assert_eq!(cmp_numeric(b"-0", b"0"), Ordering::Equal);
        assert_eq!(
            cmp_numeric(b"00012345678901234567890", b"12345678901234567891"),
            Ordering::Less
        );
    }

    #[test]
    fn human_general_month() {
        assert_eq!(cmp_human(b"1K", b"900"), Ordering::Greater);
        assert_eq!(cmp_human(b"2M", b"1G"), Ordering::Less);
        assert_eq!(cmp_human(b"1.5K", b"1.4K"), Ordering::Greater);
        assert_eq!(cmp_general(b"1e3", b"999"), Ordering::Greater);
        assert_eq!(cmp_general(b"x", b"-5"), Ordering::Less);
        assert_eq!(month_of(b" feb"), 2);
        assert_eq!(month_of(b"zzz"), 0);
    }

    #[test]
    fn key_extraction() {
        let cx = Ctxt {
            tab: None,
            global: Flags::default(),
            keys: vec![],
            stable: false,
            unique: false,
            bytewise: true,
        };
        let k = parse_key("2,2").unwrap();
        let line = b"aa  bb cc";
        let (s, e) = (cx.begin(line, &k, false), cx.limit(line, &k, false));
        assert_eq!(&line[s..e], b"  bb");
        let k = parse_key("2.2,3.1").unwrap();
        let (s, e) = (cx.begin(line, &k, false), cx.limit(line, &k, false));
        assert_eq!(&line[s..e], b" bb ");
        let cx = Ctxt {
            tab: Some(b':'),
            ..cx
        };
        let k = parse_key("2,2").unwrap();
        let line = b"a:b:c";
        assert_eq!(
            &line[cx.begin(line, &k, false)..cx.limit(line, &k, false)],
            b"b"
        );
        assert!(parse_key("0").is_err());
        assert!(parse_key("1x").is_err());
    }
}
