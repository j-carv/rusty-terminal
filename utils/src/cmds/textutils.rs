//! `uniq`, `cut`, `tr`, `tee`, `nl`, `rev`.

use crate::ctx::Ctx;
use crate::fsx;
use crate::opts::{self, flag, long, optval, val, Arg, Opt};
use crate::regex::{Options, Regex, Syntax};
use std::fs;
use std::io::{self, Read, Write};

fn lines_of(data: &[u8], term: u8) -> Vec<&[u8]> {
    let mut v: Vec<&[u8]> = data.split(|&b| b == term).collect();
    if v.last().is_some_and(|l| l.is_empty()) {
        v.pop();
    }
    v
}

/// The content of each input (`-` is stdin; none means stdin) and 1 if some could not be read.
fn read_each(c: &mut Ctx, files: &[String]) -> (Vec<Vec<u8>>, i32) {
    let list: Vec<String> = if files.is_empty() {
        vec!["-".into()]
    } else {
        files.to_vec()
    };
    let (mut all, mut status) = (Vec::new(), 0);
    for f in &list {
        match c.read_input(f) {
            Ok(d) => all.push(d),
            Err(e) => {
                c.plain_error(f, &e);
                status = 1;
            }
        }
    }
    (all, status)
}

fn read_all(c: &mut Ctx, files: &[String]) -> (Vec<u8>, i32) {
    let mut data = Vec::new();
    let mut status = 0;
    let list: Vec<String> = if files.is_empty() {
        vec!["-".into()]
    } else {
        files.to_vec()
    };
    for f in &list {
        match c.read_input(f) {
            Ok(mut d) => data.append(&mut d),
            Err(e) => {
                c.plain_error(if f == "-" { "-" } else { f }, &e);
                status = 1;
            }
        }
    }
    (data, status)
}

// ---------------------------------------------------------------------------------------- uniq

const UNIQ_SPEC: &[Opt] = &[
    flag('c', "count"),
    flag('d', "repeated"),
    optval('D', "all-repeated"),
    flag('u', "unique"),
    flag('i', "ignore-case"),
    val('f', "skip-fields"),
    val('s', "skip-chars"),
    val('w', "check-chars"),
    flag('z', "zero-terminated"),
];

/// The part of the line `uniq` compares: after `-f` fields and `-s` chars, at most `-w` chars.
fn uniq_key(line: &[u8], fields: usize, skip: usize, width: Option<usize>, icase: bool) -> String {
    let text = String::from_utf8_lossy(line);
    let mut rest: &str = &text;
    for _ in 0..fields {
        rest = rest.trim_start_matches([' ', '\t']);
        rest = rest.trim_start_matches(|c| c != ' ' && c != '\t');
    }
    let mut it = rest.char_indices().skip(skip);
    let rest = it.next().map_or("", |(i, _)| &rest[i..]);
    let cut: String = match width {
        Some(w) => rest.chars().take(w).collect(),
        None => rest.to_string(),
    };
    if icase {
        cut.to_lowercase()
    } else {
        cut
    }
}

pub fn uniq(c: &mut Ctx, args: Vec<String>) -> i32 {
    let p = match opts::parse(UNIQ_SPEC, &args, true) {
        Ok(p) => p,
        Err(e) => return c.usage(e, 1),
    };
    let num = |c: &mut Ctx, id: char, what: &str| -> Result<Option<usize>, i32> {
        match p.value(id) {
            None => Ok(None),
            Some(v) => v.parse().map(Some).map_err(|_| {
                c.error(format_args!("{v}: invalid number of {what}"));
                1
            }),
        }
    };
    let (fields, skip, width) = match (
        num(c, 'f', "fields to skip"),
        num(c, 's', "bytes to skip"),
        num(c, 'w', "bytes to compare"),
    ) {
        (Ok(f), Ok(s), Ok(w)) => (f.unwrap_or(0), s.unwrap_or(0), w),
        _ => return 1,
    };
    let ops = p.operand_strings();
    let (data, status) = read_all(c, &ops[..ops.len().min(1)]);
    let term = if p.has('z') { 0u8 } else { b'\n' };
    let (count, only_dup, all_dup, only_uniq) = (p.has('c'), p.has('d'), p.has('D'), p.has('u'));
    let mut out = Vec::new();
    let lines = lines_of(&data, term);
    let keys: Vec<String> = lines
        .iter()
        .map(|l| uniq_key(l, fields, skip, width, p.has('i')))
        .collect();
    let method = p.value('D').unwrap_or("none");
    let mut groups_shown = 0;
    let mut i = 0;
    while i < lines.len() {
        let mut j = i + 1;
        while j < lines.len() && keys[j] == keys[i] {
            j += 1;
        }
        let n = j - i;
        let show = if all_dup || only_dup {
            n > 1
        } else if only_uniq {
            n == 1
        } else {
            true
        };
        if show {
            let range = if all_dup { i..j } else { i..i + 1 };
            if all_dup && (method == "prepend" || (method == "separate" && groups_shown > 0)) {
                out.push(term);
            }
            groups_shown += 1;
            for l in &lines[range] {
                if count {
                    out.extend_from_slice(format!("{n:7} ").as_bytes());
                }
                out.extend_from_slice(l);
                out.push(term);
            }
        }
        i = j;
    }
    if let Some(path) = ops.get(1) {
        if let Err(e) = fs::write(path, &out) {
            c.plain_error(path, &e);
            return 1;
        }
    } else {
        c.out.bytes(&out);
    }
    status
}

// ------------------------------------------------------------------------------------------ cut

const CUT_SPEC: &[Opt] = &[
    val('b', "bytes"),
    val('c', "characters"),
    val('f', "fields"),
    val('d', "delimiter"),
    flag('s', "only-delimited"),
    flag('n', ""),
    long('\u{100}', "complement", Arg::No),
    long('\u{101}', "output-delimiter", Arg::Req),
    flag('z', "zero-terminated"),
];

/// Parses `1,3-5,7-,-2` into 1-based inclusive ranges (`usize::MAX` for open ends).
fn parse_ranges(list: &str) -> Result<Vec<(usize, usize)>, String> {
    let mut r = Vec::new();
    for part in list.split(',') {
        let (a, b) = match part.split_once('-') {
            Some((a, b)) => (a, Some(b)),
            None => (part, None),
        };
        let num = |s: &str| {
            s.parse::<usize>()
                .map_err(|_| format!("invalid field value '{s}'"))
        };
        let range = match b {
            None => {
                let n = num(a)?;
                (n, n)
            }
            Some(b) => {
                let lo = if a.is_empty() { 1 } else { num(a)? };
                let hi = if b.is_empty() { usize::MAX } else { num(b)? };
                if a.is_empty() && b.is_empty() {
                    return Err("invalid range with no endpoint: -".into());
                }
                if lo > hi {
                    return Err("invalid decreasing range".into());
                }
                (lo, hi)
            }
        };
        if range.0 == 0 {
            return Err("fields are numbered from 1".into());
        }
        r.push(range);
    }
    r.sort();
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (lo, hi) in r {
        match merged.last_mut() {
            Some(last) if lo <= last.1 => last.1 = last.1.max(hi),
            _ => merged.push((lo, hi)),
        }
    }
    Ok(merged)
}

fn selected(ranges: &[(usize, usize)], n: usize, complement: bool) -> bool {
    ranges.iter().any(|&(lo, hi)| lo <= n && n <= hi) != complement
}

pub fn cut(c: &mut Ctx, args: Vec<String>) -> i32 {
    let p = match opts::parse(CUT_SPEC, &args, true) {
        Ok(p) => p,
        Err(e) => return c.usage(e, 1),
    };
    let modes = ['b', 'c', 'f'].iter().filter(|&&m| p.has(m)).count();
    if modes == 0 {
        return c.usage("you must specify a list of bytes, characters, or fields", 1);
    }
    if modes > 1 {
        return c.usage("only one list may be specified", 1);
    }
    let (mode, list) = ['b', 'c', 'f']
        .iter()
        .find_map(|&m| p.value(m).map(|v| (m, v)))
        .unwrap_or(('f', ""));
    let ranges = match parse_ranges(list) {
        Ok(r) => r,
        Err(e) => return c.usage(e, 1),
    };
    let delim = p.value('d').unwrap_or("\t").to_string();
    if delim.chars().count() != 1 {
        return c.usage("the delimiter must be a single character", 1);
    }
    if mode != 'f' && p.has('d') {
        return c.usage(
            "an input delimiter may be specified only when operating on fields",
            1,
        );
    }
    let out_delim = p.value('\u{101}').map(String::from);
    let (complement, only_delimited) = (p.has('\u{100}'), p.has('s'));
    let ops = p.operand_strings();
    let (datas, status) = read_each(c, &ops);
    let term = if p.has('z') { 0u8 } else { b'\n' };
    let mut out = Vec::new();
    // Each file is cut on its own: a last line without a newline does not join the next file.
    for line in datas.iter().flat_map(|d| lines_of(d, term)) {
        let text = String::from_utf8_lossy(line).into_owned();
        let piece: Option<String> = match mode {
            'f' => cut_fields(
                &text,
                &delim,
                &ranges,
                complement,
                only_delimited,
                out_delim.as_deref(),
            ),
            'c' => Some(cut_units(
                text.chars().map(|ch| ch.to_string()).collect(),
                &ranges,
                complement,
                out_delim.as_deref(),
            )),
            _ => {
                if out_delim.is_none() && line.iter().all(|&b| b < 0x80) {
                    Some(cut_units(
                        text.chars().map(|ch| ch.to_string()).collect(),
                        &ranges,
                        complement,
                        None,
                    ))
                } else {
                    let bytes_out = cut_bytes(line, &ranges, complement, out_delim.as_deref());
                    out.extend_from_slice(&bytes_out);
                    out.push(term);
                    continue;
                }
            }
        };
        if let Some(s) = piece {
            out.extend_from_slice(s.as_bytes());
            out.push(term);
        }
    }
    c.out.bytes(&out);
    status
}

fn cut_fields(
    line: &str,
    delim: &str,
    ranges: &[(usize, usize)],
    comp: bool,
    only: bool,
    out_delim: Option<&str>,
) -> Option<String> {
    if !line.contains(delim) {
        return if only { None } else { Some(line.to_string()) };
    }
    let sep = out_delim.unwrap_or(delim);
    let picked: Vec<&str> = line
        .split(delim)
        .enumerate()
        .filter(|(i, _)| selected(ranges, i + 1, comp))
        .map(|(_, f)| f)
        .collect();
    Some(picked.join(sep))
}

/// Selects units (characters) by position, joining non-adjacent ranges with `out_delim`.
fn cut_units(
    units: Vec<String>,
    ranges: &[(usize, usize)],
    comp: bool,
    out_delim: Option<&str>,
) -> String {
    let mut out = String::new();
    let mut prev: Option<usize> = None;
    for (i, u) in units.iter().enumerate() {
        let n = i + 1;
        if !selected(ranges, n, comp) {
            continue;
        }
        if let (Some(d), Some(p)) = (out_delim, prev) {
            if range_of(ranges, comp, p) != range_of(ranges, comp, n) {
                out.push_str(d);
            }
        }
        out.push_str(u);
        prev = Some(n);
    }
    out
}

/// Index of the range holding `n` (for the complement: 0 before, k between, ...).
fn range_of(ranges: &[(usize, usize)], comp: bool, n: usize) -> usize {
    if comp {
        ranges.iter().filter(|&&(_, hi)| hi < n).count()
    } else {
        ranges
            .iter()
            .position(|&(lo, hi)| lo <= n && n <= hi)
            .unwrap_or(usize::MAX)
    }
}

fn cut_bytes(
    line: &[u8],
    ranges: &[(usize, usize)],
    comp: bool,
    out_delim: Option<&str>,
) -> Vec<u8> {
    let mut out = Vec::new();
    let mut prev: Option<usize> = None;
    for (i, &b) in line.iter().enumerate() {
        let n = i + 1;
        if !selected(ranges, n, comp) {
            continue;
        }
        if let (Some(d), Some(p)) = (out_delim, prev) {
            if range_of(ranges, comp, p) != range_of(ranges, comp, n) {
                out.extend_from_slice(d.as_bytes());
            }
        }
        out.push(b);
        prev = Some(n);
    }
    out
}

// -------------------------------------------------------------------------------------------- tr

const TR_SPEC: &[Opt] = &[
    flag('c', "complement"),
    flag('C', ""),
    flag('d', "delete"),
    flag('s', "squeeze-repeats"),
    flag('t', "truncate-set1"),
];

/// One element of a SET: a character, or `[c*n]` repeated (SET2 only; `n == 0` means "fill").
enum Elem {
    Ch(u32),
    Repeat(u32, usize),
}

fn class_chars(name: &str) -> Option<Vec<u32>> {
    let r = |lo: u8, hi: u8| (lo..=hi).map(u32::from).collect::<Vec<u32>>();
    Some(match name {
        "alpha" => [r(b'A', b'Z'), r(b'a', b'z')].concat(),
        "digit" => r(b'0', b'9'),
        "alnum" => [r(b'0', b'9'), r(b'A', b'Z'), r(b'a', b'z')].concat(),
        "upper" => r(b'A', b'Z'),
        "lower" => r(b'a', b'z'),
        "space" => vec![9, 10, 11, 12, 13, 32],
        "blank" => vec![9, 32],
        "punct" => (33u32..127)
            .filter(|&c| !(c as u8).is_ascii_alphanumeric())
            .collect(),
        "print" => r(32, 126),
        "graph" => r(33, 126),
        "cntrl" => [r(0, 31), vec![127]].concat(),
        "xdigit" => [r(b'0', b'9'), r(b'A', b'F'), r(b'a', b'f')].concat(),
        _ => return None,
    })
}

/// Parses a SET into elements; ranges and classes are expanded.
fn parse_set(s: &str) -> Result<Vec<Elem>, String> {
    let ch: Vec<char> = s.chars().collect();
    let mut i = 0;
    let mut out = Vec::new();
    // One (possibly escaped) character; returns it and the number of chars used.
    let one = |i: usize| -> (u32, usize) {
        if ch[i] != '\\' || i + 1 >= ch.len() {
            return (ch[i] as u32, 1);
        }
        let n = ch[i + 1];
        let simple = match n {
            'a' => Some(7),
            'b' => Some(8),
            'f' => Some(12),
            'n' => Some(10),
            'r' => Some(13),
            't' => Some(9),
            'v' => Some(11),
            '\\' => Some(92),
            _ => None,
        };
        if let Some(v) = simple {
            return (v, 2);
        }
        if ('0'..='7').contains(&n) {
            let (mut v, mut k) = (0u32, 0);
            while k < 3 && i + 1 + k < ch.len() && ('0'..='7').contains(&ch[i + 1 + k]) {
                v = v * 8 + ch[i + 1 + k].to_digit(8).unwrap_or(0);
                k += 1;
            }
            return (v & 0xFF, 1 + k);
        }
        (n as u32, 2)
    };
    while i < ch.len() {
        if ch[i] == '[' && i + 1 < ch.len() {
            if ch[i + 1] == ':' {
                if let Some(end) =
                    (i + 2..ch.len().saturating_sub(1)).find(|&k| ch[k] == ':' && ch[k + 1] == ']')
                {
                    let name: String = ch[i + 2..end].iter().collect();
                    let cs = class_chars(&name)
                        .ok_or_else(|| format!("invalid character class '{name}'"))?;
                    out.extend(cs.into_iter().map(Elem::Ch));
                    i = end + 2;
                    continue;
                }
            }
            if ch[i + 1] == '=' {
                if let Some(end) =
                    (i + 2..ch.len().saturating_sub(1)).find(|&k| ch[k] == '=' && ch[k + 1] == ']')
                {
                    if end == i + 3 {
                        out.push(Elem::Ch(ch[i + 2] as u32));
                        i = end + 2;
                        continue;
                    }
                }
            }
            // [c*n] and [c*]
            let (cv, used) = one(i + 1);
            let star = i + 1 + used;
            if star < ch.len() && ch[star] == '*' {
                if let Some(end) = (star + 1..ch.len()).find(|&k| ch[k] == ']') {
                    let digits: String = ch[star + 1..end].iter().collect();
                    let count = if digits.is_empty() {
                        Some(0)
                    } else if let Some(oct) = digits.strip_prefix('0') {
                        usize::from_str_radix(oct, 8).ok().or(Some(0))
                    } else {
                        digits.parse().ok()
                    };
                    if let Some(n) = count {
                        out.push(Elem::Repeat(cv, n));
                        i = end + 1;
                        continue;
                    }
                }
            }
        }
        let (lo, used) = one(i);
        if i + used + 1 < ch.len() && ch[i + used] == '-' {
            let (hi, used2) = one(i + used + 1);
            if hi < lo {
                let (a, b) = (
                    char::from_u32(lo).unwrap_or('?'),
                    char::from_u32(hi).unwrap_or('?'),
                );
                return Err(format!(
                    "range-endpoints of '{a}-{b}' are in reverse collating sequence order"
                ));
            }
            out.extend((lo..=hi).map(Elem::Ch));
            i += used + 1 + used2;
        } else {
            out.push(Elem::Ch(lo));
            i += used;
        }
    }
    Ok(out)
}

fn flatten(set: &[Elem], fill_to: usize) -> Vec<u32> {
    let fixed: usize = set
        .iter()
        .map(|e| if let Elem::Ch(_) = e { 1 } else { 0 })
        .sum::<usize>()
        + set
            .iter()
            .map(|e| if let Elem::Repeat(_, n) = e { *n } else { 0 })
            .sum::<usize>();
    let mut out = Vec::new();
    for e in set {
        match e {
            Elem::Ch(c) => out.push(*c),
            Elem::Repeat(c, 0) => {
                out.extend(std::iter::repeat_n(*c, fill_to.saturating_sub(fixed)))
            }
            Elem::Repeat(c, n) => out.extend(std::iter::repeat_n(*c, *n)),
        }
    }
    out
}

/// Decodes UTF-8 leniently: invalid bytes become `0x110000 + byte` (written back unchanged).
fn chars_of(data: &[u8]) -> Vec<u32> {
    let mut out = Vec::with_capacity(data.len());
    let mut i = 0;
    while i < data.len() {
        let rest = &data[i..data.len().min(i + 4)];
        let ok = match std::str::from_utf8(rest) {
            Ok(s) => s.chars().next(),
            Err(e) if e.valid_up_to() > 0 => std::str::from_utf8(&rest[..e.valid_up_to()])
                .ok()
                .and_then(|s| s.chars().next()),
            Err(_) => None,
        };
        match ok {
            Some(ch) => {
                out.push(ch as u32);
                i += ch.len_utf8();
            }
            None => {
                out.push(0x11_0000 + data[i] as u32);
                i += 1;
            }
        }
    }
    out
}

fn push_char(out: &mut Vec<u8>, c: u32) {
    if c >= 0x11_0000 {
        out.push((c - 0x11_0000) as u8);
    } else if let Some(ch) = char::from_u32(c) {
        let mut b = [0u8; 4];
        out.extend_from_slice(ch.encode_utf8(&mut b).as_bytes());
    }
}

pub fn tr(c: &mut Ctx, args: Vec<String>) -> i32 {
    let p = match opts::parse(TR_SPEC, &args, true) {
        Ok(p) => p,
        Err(e) => return c.usage(e, 1),
    };
    let (complement, delete, squeeze, truncate) =
        (p.has('c') || p.has('C'), p.has('d'), p.has('s'), p.has('t'));
    let sets = p.operand_strings();
    let (min, max) = match (delete, squeeze) {
        (true, false) => (1, 1),
        (true, true) | (false, false) => (2, 2),
        (false, true) => (1, 2),
    };
    if sets.is_empty() {
        return c.usage("missing operand", 1);
    }
    if sets.len() < min {
        return c.usage(format_args!("missing operand after '{}'", sets[0]), 1);
    }
    if sets.len() > max {
        return c.usage(format_args!("extra operand '{}'", sets[max]), 1);
    }
    let translating = !delete && sets.len() == 2;
    let parsed: Result<Vec<Vec<Elem>>, String> = sets.iter().map(|s| parse_set(s)).collect();
    let parsed = match parsed {
        Ok(v) => v,
        Err(e) => return c.usage(e, 1),
    };
    let set1 = flatten(&parsed[0], 0);
    let set2: Vec<u32> = parsed
        .get(1)
        .map(|s| flatten(s, set1.len()))
        .unwrap_or_default();
    let in_set1 = |ch: u32| set1.contains(&ch) != complement;
    // Squeeze set: SET2 when translating or when two sets are given, else SET1.
    let squeeze_set: Vec<u32> = if sets.len() == 2 {
        set2.clone()
    } else {
        set1.clone()
    };
    let squeeze_complement = complement && sets.len() == 1;
    let (data, _) = read_all_stdin(c);
    let mut out = Vec::with_capacity(data.len());
    let mut last: Option<u32> = None;
    // Translation table for SET1 -> SET2 (non-complement) with SET2 padded with its last char.
    let mapping = |ch: u32| -> u32 {
        if set2.is_empty() {
            return ch;
        }
        if complement {
            if set1.contains(&ch) {
                return ch;
            }
            let rank = (ch as usize).saturating_sub(set1.iter().filter(|&&s| s < ch).count());
            return set2
                .get(rank)
                .copied()
                .unwrap_or(*set2.last().unwrap_or(&ch));
        }
        let limit = if truncate {
            set2.len().min(set1.len())
        } else {
            set1.len()
        };
        match set1.iter().take(limit).rposition(|&s| s == ch) {
            // The last occurrence wins, like GNU tr.
            Some(i) => set2.get(i).copied().unwrap_or(*set2.last().unwrap_or(&ch)),
            None => ch,
        }
    };
    for ch in chars_of(&data) {
        if delete && in_set1(ch) {
            continue;
        }
        let mapped = if translating {
            if in_set1(ch) {
                mapping(ch)
            } else {
                ch
            }
        } else {
            ch
        };
        if squeeze {
            let in_sq = if squeeze_complement {
                !squeeze_set.contains(&mapped)
            } else {
                squeeze_set.contains(&mapped)
            };
            if in_sq && last == Some(mapped) {
                continue;
            }
            last = Some(mapped);
        }
        push_char(&mut out, mapped);
    }
    c.out.bytes(&out);
    0
}

fn read_all_stdin(c: &mut Ctx) -> (Vec<u8>, i32) {
    let mut v = Vec::new();
    match io::stdin().lock().read_to_end(&mut v) {
        Ok(_) => (v, 0),
        Err(e) => {
            c.plain_error("-", &e);
            (v, 1)
        }
    }
}

// ------------------------------------------------------------------------------------------- tee

const TEE_SPEC: &[Opt] = &[
    flag('a', "append"),
    flag('i', "ignore-interrupts"),
    flag('p', ""),
    optval('\u{100}', "output-error"),
];

pub fn tee(c: &mut Ctx, args: Vec<String>) -> i32 {
    let p = match opts::parse(TEE_SPEC, &args, true) {
        Ok(p) => p,
        Err(e) => return c.usage(e, 1),
    };
    let mut status = 0;
    let mut files: Vec<(String, fs::File)> = Vec::new();
    for name in p.operand_strings() {
        let r = fs::OpenOptions::new()
            .create(true)
            .write(true)
            .append(p.has('a'))
            .truncate(!p.has('a'))
            .open(&name);
        match r {
            Ok(f) => files.push((name, f)),
            Err(e) => {
                c.plain_error(&name, &e);
                status = 1;
            }
        }
    }
    let mut buf = vec![0u8; 1 << 16];
    let mut stdin = io::stdin();
    loop {
        let n = match stdin.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => {
                c.plain_error("-", &e);
                return 1;
            }
        };
        c.out.bytes(&buf[..n]);
        // Interactive use: show the data now (a pipeline stage must not hold it back).
        c.out.sync();
        for (name, f) in &mut files {
            if let Err(e) = f.write_all(&buf[..n]) {
                c.plain_error(name, &e);
                status = 1;
            }
        }
    }
    status
}

// -------------------------------------------------------------------------------------------- nl

const NL_SPEC: &[Opt] = &[
    val('b', "body-numbering"),
    val('h', "header-numbering"),
    val('f', "footer-numbering"),
    val('n', "number-format"),
    val('w', "number-width"),
    val('s', "number-separator"),
    val('v', "starting-line-number"),
    val('i', "line-increment"),
    val('l', "join-blank-lines"),
    flag('p', "no-renumber"),
    val('d', "section-delimiter"),
];

enum NlStyle {
    All,
    NonEmpty,
    None,
    Pattern(Regex),
}

fn nl_style(s: &str) -> Result<NlStyle, String> {
    Ok(match s {
        "a" => NlStyle::All,
        "t" => NlStyle::NonEmpty,
        "n" => NlStyle::None,
        _ => match s.strip_prefix('p') {
            Some(re) => NlStyle::Pattern(Regex::new(
                &[re.to_string()],
                &Options {
                    syntax: Syntax::Basic,
                    ..Options::default()
                },
            )?),
            None => return Err(format!("invalid body numbering style: '{s}'")),
        },
    })
}

pub fn nl(c: &mut Ctx, args: Vec<String>) -> i32 {
    let p = match opts::parse(NL_SPEC, &args, true) {
        Ok(p) => p,
        Err(e) => return c.usage(e, 1),
    };
    let style = match nl_style(p.value('b').unwrap_or("t")) {
        Ok(s) => s,
        Err(e) => return c.usage(e, 1),
    };
    let fmt = p.value('n').unwrap_or("rn");
    if !["ln", "rn", "rz"].contains(&fmt) {
        return c.usage(format_args!("invalid line numbering format: '{fmt}'"), 1);
    }
    let int = |c: &mut Ctx, id: char, def: i64, what: &str| -> Result<i64, i32> {
        match p.value(id) {
            None => Ok(def),
            Some(v) => v.parse().map_err(|_| {
                c.error(format_args!("invalid {what}: '{v}'"));
                1
            }),
        }
    };
    let (width, start, inc, join) = match (
        int(c, 'w', 6, "line number field width"),
        int(c, 'v', 1, "starting line number"),
        int(c, 'i', 1, "line number increment"),
        int(c, 'l', 1, "line number of blank lines"),
    ) {
        (Ok(w), Ok(s), Ok(i), Ok(l)) => (w.max(0) as usize, s, i, l.max(1)),
        _ => return 1,
    };
    let sep = p.value('s').unwrap_or("\t").to_string();
    let ops = p.operand_strings();
    let (data, status) = read_all(c, &ops);
    let mut re = match &style {
        NlStyle::Pattern(r) => Some(r.matcher()),
        _ => None,
    };
    let (mut n, mut blank_run) = (start, 0i64);
    let mut out = Vec::new();
    for line in lines_of(&data, b'\n') {
        let blank = line.is_empty();
        if blank {
            blank_run += 1;
        } else {
            blank_run = 0;
        }
        let numbered = match &style {
            NlStyle::All => !blank || blank_run % join == 0,
            NlStyle::NonEmpty => !blank,
            NlStyle::None => false,
            NlStyle::Pattern(_) => re.as_mut().is_some_and(|m| m.is_match(line)),
        };
        if numbered {
            let num = match fmt {
                "ln" => format!("{n:<width$}"),
                "rz" => {
                    let s = n.abs().to_string();
                    let sign = if n < 0 { "-" } else { "" };
                    format!(
                        "{sign}{}{s}",
                        "0".repeat(width.saturating_sub(s.len() + sign.len()))
                    )
                }
                _ => format!("{n:>width$}"),
            };
            out.extend_from_slice(format!("{num}{sep}").as_bytes());
            n += inc;
        } else {
            out.extend_from_slice(" ".repeat(width + sep.chars().count()).as_bytes());
        }
        out.extend_from_slice(line);
        out.push(b'\n');
    }
    c.out.bytes(&out);
    status
}

// ------------------------------------------------------------------------------------------- rev

pub fn rev(c: &mut Ctx, args: Vec<String>) -> i32 {
    let ops: Vec<String> = args.into_iter().filter(|a| a != "--").collect();
    let list: Vec<String> = if ops.is_empty() {
        vec!["-".into()]
    } else {
        ops
    };
    let mut status = 0;
    for f in &list {
        let data = match c.read_input(f) {
            Ok(d) => d,
            Err(e) => {
                c.plain_error(f, &e);
                status = 1;
                continue;
            }
        };
        let mut out = Vec::with_capacity(data.len());
        let lines = lines_of(&data, b'\n');
        for (i, line) in lines.iter().enumerate() {
            match std::str::from_utf8(line) {
                Ok(s) => out.extend(s.chars().rev().collect::<String>().into_bytes()),
                Err(_) => out.extend(line.iter().rev()),
            }
            // A last line without a newline stays without one (per file, like util-linux).
            if i + 1 < lines.len() || data.ends_with(b"\n") {
                out.push(b'\n');
            }
        }
        c.out.bytes(&out);
    }
    let _ = fsx::err_text;
    status
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(s: &str, fill: usize) -> Vec<u32> {
        flatten(&parse_set(s).unwrap(), fill)
    }

    #[test]
    fn tr_sets() {
        assert_eq!(flat("a-c", 0), [97, 98, 99]);
        assert_eq!(flat("a\\-c", 0), [97, 45, 99]);
        assert_eq!(flat("\\101\\n", 0), [65, 10]);
        assert_eq!(flat("[:digit:]x", 0).len(), 11);
        assert_eq!(flat("a[b*3]c", 0), [97, 98, 98, 98, 99]);
        assert_eq!(flat("[x*]", 4), [120, 120, 120, 120]);
        assert!(parse_set("z-a").is_err());
        assert!(parse_set("[:nope:]").is_err());
        assert_eq!(flat("-a-", 0), [45, 97, 45]);
    }

    #[test]
    fn cut_lists() {
        assert_eq!(
            parse_ranges("1,3-5,7-").unwrap(),
            [(1, 1), (3, 5), (7, usize::MAX)]
        );
        assert_eq!(parse_ranges("-2,2-4").unwrap(), [(1, 4)]);
        assert_eq!(parse_ranges("1-2,3-4").unwrap(), [(1, 2), (3, 4)]);
        assert!(parse_ranges("0").is_err());
        assert!(parse_ranges("3-1").is_err());
        assert!(parse_ranges("a").is_err());
        assert_eq!(
            cut_fields("a:b:c", ":", &[(2, 2)], false, false, None).as_deref(),
            Some("b")
        );
        assert_eq!(cut_fields("abc", ":", &[(2, 2)], false, true, None), None);
        assert_eq!(
            cut_fields("a:b:c", ":", &[(2, 2)], true, false, Some("-")).as_deref(),
            Some("a-c")
        );
    }

    #[test]
    fn uniq_keys() {
        assert_eq!(uniq_key(b"a b c", 1, 0, None, false), " b c");
        assert_eq!(uniq_key(b"abcdef", 0, 2, Some(2), false), "cd");
        assert_eq!(uniq_key(b"ABC", 0, 0, None, true), "abc");
    }

    #[test]
    fn lenient_chars() {
        let v = chars_of(b"a\xffz\xc3\xa9");
        assert_eq!(v, [97, 0x11_0000 + 0xff, 122, 0xe9]);
        let mut out = Vec::new();
        for c in v {
            push_char(&mut out, c);
        }
        assert_eq!(out, b"a\xffz\xc3\xa9");
    }
}
