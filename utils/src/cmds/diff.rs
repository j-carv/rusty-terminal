//! `diff`: normal and unified (`-u`, `-U N`) output from a Myers shortest edit script, `-q -s -i -w
//! -b -B -r -N -a --label --strip-trailing-cr -x`. Exit status 0 (same), 1 (different), 2 (trouble).

use crate::collate;
use crate::ctx::Ctx;
use crate::fsx::{self, Time};
use crate::glob;
use crate::opts::{self, flag, long, optval, val, Arg, Opt};
use crate::time as tm;
use std::collections::HashMap;
use std::fs;
use std::io::Read;

const SPEC: &[Opt] = &[
    flag('u', ""),
    val('U', ""),
    long('\u{100}', "unified", Arg::Opt),
    flag('q', "brief"),
    flag('s', "report-identical-files"),
    flag('i', "ignore-case"),
    flag('w', "ignore-all-space"),
    flag('b', "ignore-space-change"),
    flag('B', "ignore-blank-lines"),
    flag('r', "recursive"),
    flag('N', "new-file"),
    flag('a', "text"),
    long('\u{101}', "label", Arg::Req),
    long('\u{102}', "strip-trailing-cr", Arg::No),
    val('x', "exclude"),
    flag('d', "minimal"),
    optval('\u{103}', "color"),
    flag('c', ""),
    flag('e', ""),
];

#[derive(Clone)]
struct Cfg {
    unified: Option<usize>,
    brief: bool,
    report_same: bool,
    icase: bool,
    no_space: bool,
    space_change: bool,
    blank_lines: bool,
    recursive: bool,
    new_file: bool,
    text: bool,
    strip_cr: bool,
    labels: Vec<String>,
    exclude: Vec<String>,
    /// Option letters echoed in the `diff ...` line of recursive output.
    echo: String,
}

/// One input: its lines (with terminators) and a modification time for the headers.
struct Input {
    name: String,
    data: Vec<u8>,
    mtime: Time,
}

fn split_lines(data: &[u8]) -> Vec<&[u8]> {
    let mut v = Vec::new();
    let mut start = 0;
    for (i, &b) in data.iter().enumerate() {
        if b == b'\n' {
            v.push(&data[start..=i]);
            start = i + 1;
        }
    }
    if start < data.len() {
        v.push(&data[start..]);
    }
    v
}

/// The text of a line as compared (after the `-i -w -b` normalisation).
fn key_of(line: &[u8], cfg: &Cfg) -> Vec<u8> {
    let mut l = line;
    if cfg.strip_cr {
        if let Some(r) = l.strip_suffix(b"\n") {
            l = r.strip_suffix(b"\r").unwrap_or(r);
        }
    }
    let mut out: Vec<u8> = Vec::with_capacity(l.len());
    let mut in_space = false;
    for &b in l {
        let ws = b == b' ' || b == b'\t' || b == b'\r' || b == 0x0b || b == 0x0c;
        if cfg.no_space && ws {
            continue;
        }
        if cfg.space_change && ws {
            if !in_space {
                out.push(b' ');
            }
            in_space = true;
            continue;
        }
        in_space = false;
        out.push(if cfg.icase { b.to_ascii_lowercase() } else { b });
    }
    if cfg.no_space || cfg.space_change {
        // Trailing blanks and a missing final newline do not count as differences.
        if out.last() == Some(&b'\n') {
            out.pop();
        }
        while cfg.space_change && out.last() == Some(&b' ') {
            out.pop();
        }
    }
    out
}

/// Longest common subsequence of two id sequences as matched index pairs (Myers, with the
/// common prefix and suffix trimmed first).
fn lcs(a: &[usize], b: &[usize]) -> Vec<(usize, usize)> {
    let mut pre = 0;
    while pre < a.len() && pre < b.len() && a[pre] == b[pre] {
        pre += 1;
    }
    let mut suf = 0;
    while suf < a.len() - pre && suf < b.len() - pre && a[a.len() - 1 - suf] == b[b.len() - 1 - suf]
    {
        suf += 1;
    }
    let (ma, mb) = (&a[pre..a.len() - suf], &b[pre..b.len() - suf]);
    let mut pairs: Vec<(usize, usize)> = (0..pre).map(|i| (i, i)).collect();
    pairs.extend(myers(ma, mb).into_iter().map(|(x, y)| (x + pre, y + pre)));
    pairs.extend((0..suf).map(|k| (a.len() - suf + k, b.len() - suf + k)));
    pairs
}

fn myers(a: &[usize], b: &[usize]) -> Vec<(usize, usize)> {
    let (n, m) = (a.len() as isize, b.len() as isize);
    if n == 0 || m == 0 {
        return Vec::new();
    }
    let max = (n + m) as usize;
    let offset = max as isize;
    let mut v = vec![0isize; 2 * max + 2];
    let mut trace: Vec<Vec<isize>> = Vec::new();
    let mut found = None;
    'outer: for d in 0..=max as isize {
        trace.push(v.clone());
        let mut k = -d;
        while k <= d {
            let idx = (k + offset) as usize;
            let mut x = if k == -d || (k != d && v[idx - 1] < v[idx + 1]) {
                v[idx + 1]
            } else {
                v[idx - 1] + 1
            };
            let mut y = x - k;
            while x < n && y < m && a[x as usize] == b[y as usize] {
                x += 1;
                y += 1;
            }
            v[idx] = x;
            if x >= n && y >= m {
                found = Some(d);
                break 'outer;
            }
            k += 2;
        }
    }
    let Some(d_end) = found else {
        return Vec::new();
    };
    // Walk back through the trace collecting the diagonal (matching) runs.
    let mut pairs = Vec::new();
    let (mut x, mut y) = (n, m);
    for d in (0..=d_end).rev() {
        let vd = &trace[d as usize];
        let k = x - y;
        let idx = (k + offset) as usize;
        let prev_k = if k == -d || (k != d && vd[idx - 1] < vd[idx + 1]) {
            k + 1
        } else {
            k - 1
        };
        let prev_x = vd[(prev_k + offset) as usize];
        let prev_y = prev_x - prev_k;
        while x > prev_x && y > prev_y && d > 0 {
            x -= 1;
            y -= 1;
            pairs.push((x as usize, y as usize));
        }
        if d == 0 {
            while x > 0 && y > 0 {
                x -= 1;
                y -= 1;
                pairs.push((x as usize, y as usize));
            }
        }
        x = prev_x;
        y = prev_y;
    }
    pairs.reverse();
    pairs
}

/// A changed block: `a[a0..a1]` became `b[b0..b1]`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Block {
    a0: usize,
    a1: usize,
    b0: usize,
    b1: usize,
}

fn blocks(pairs: &[(usize, usize)], na: usize, nb: usize) -> Vec<Block> {
    let mut out = Vec::new();
    let (mut ai, mut bi) = (0, 0);
    for &(x, y) in pairs.iter().chain(std::iter::once(&(na, nb))) {
        if x > ai || y > bi {
            out.push(Block {
                a0: ai,
                a1: x,
                b0: bi,
                b1: y,
            });
        }
        ai = x + 1;
        bi = y + 1;
    }
    out
}

fn range_text(start: usize, len: usize, unified: bool) -> String {
    match len {
        0 => format!("{start},0"),
        1 => format!("{}", start + 1),
        n if unified => format!("{},{n}", start + 1),
        n => format!("{},{}", start + 1, start + n),
    }
}

fn push_line(out: &mut Vec<u8>, prefix: &str, line: &[u8]) {
    out.extend_from_slice(prefix.as_bytes());
    out.extend_from_slice(line);
    if !line.ends_with(b"\n") {
        out.extend_from_slice(b"\n\\ No newline at end of file\n");
    }
}

fn normal_format(a: &[&[u8]], b: &[&[u8]], bl: &[Block]) -> Vec<u8> {
    let mut out = Vec::new();
    for k in bl {
        let (al, bl2) = (k.a1 - k.a0, k.b1 - k.b0);
        let kind = if al == 0 {
            'a'
        } else if bl2 == 0 {
            'd'
        } else {
            'c'
        };
        let ra = if al == 0 {
            format!("{}", k.a0)
        } else {
            range_normal(k.a0, al)
        };
        let rb = if bl2 == 0 {
            format!("{}", k.b0)
        } else {
            range_normal(k.b0, bl2)
        };
        out.extend_from_slice(format!("{ra}{kind}{rb}\n").as_bytes());
        for l in &a[k.a0..k.a1] {
            push_line(&mut out, "< ", l);
        }
        if kind == 'c' {
            out.extend_from_slice(b"---\n");
        }
        for l in &b[k.b0..k.b1] {
            push_line(&mut out, "> ", l);
        }
    }
    out
}

fn range_normal(start: usize, len: usize) -> String {
    if len == 1 {
        format!("{}", start + 1)
    } else {
        format!("{},{}", start + 1, start + len)
    }
}

fn unified_format(a: &[&[u8]], b: &[&[u8]], bl: &[Block], ctx: usize, head: &str) -> Vec<u8> {
    let mut out = head.as_bytes().to_vec();
    let mut i = 0;
    while i < bl.len() {
        let mut j = i;
        while j + 1 < bl.len() && bl[j + 1].a0 - bl[j].a1 <= 2 * ctx {
            j += 1;
        }
        let (first, last) = (bl[i], bl[j]);
        let before = ctx.min(first.a0);
        let after = ctx.min(a.len() - last.a1);
        let (a_start, b_start) = (first.a0 - before, first.b0 - before);
        let (a_end, b_end) = (last.a1 + after, last.b1 + after);
        out.extend_from_slice(
            format!(
                "@@ -{} +{} @@\n",
                range_text(a_start, a_end - a_start, true),
                range_text(b_start, b_end - b_start, true)
            )
            .as_bytes(),
        );
        let mut ai = a_start;
        for k in &bl[i..=j] {
            for l in &a[ai..k.a0] {
                push_line(&mut out, " ", l);
            }
            for l in &a[k.a0..k.a1] {
                push_line(&mut out, "-", l);
            }
            for l in &b[k.b0..k.b1] {
                push_line(&mut out, "+", l);
            }
            ai = k.a1;
        }
        for l in &a[ai..a_end] {
            push_line(&mut out, " ", l);
        }
        i = j + 1;
    }
    out
}

fn header_time(t: Time) -> String {
    tm::format("%Y-%m-%d %H:%M:%S.%N %z", &tm::local(t.secs), t.nanos)
}

/// Compares two inputs and appends the report; returns whether they differ.
fn diff_inputs(cfg: &Cfg, a: &Input, b: &Input, out: &mut Vec<u8>, c: &mut Ctx) -> bool {
    let binary = !cfg.text && (a.data.contains(&0) || b.data.contains(&0));
    let (la, lb) = (split_lines(&a.data), split_lines(&b.data));
    let mut ids: HashMap<Vec<u8>, usize> = HashMap::new();
    let mut id_of = |l: &[u8]| {
        let next = ids.len();
        *ids.entry(key_of(l, cfg)).or_insert(next)
    };
    let (ia, ib): (Vec<usize>, Vec<usize>) = (
        la.iter().map(|l| id_of(l)).collect(),
        lb.iter().map(|l| id_of(l)).collect(),
    );
    let pairs = lcs(&ia, &ib);
    let mut bl = blocks(&pairs, la.len(), lb.len());
    if cfg.blank_lines {
        bl.retain(|k| {
            !(la[k.a0..k.a1]
                .iter()
                .chain(&lb[k.b0..k.b1])
                .all(|l| l.iter().all(u8::is_ascii_whitespace)))
        });
    }
    if bl.is_empty() {
        if cfg.report_same {
            out.extend_from_slice(
                format!("Files {} and {} are identical\n", a.name, b.name).as_bytes(),
            );
        }
        return false;
    }
    if binary || cfg.brief {
        let what = if binary && !cfg.brief {
            "Binary files"
        } else {
            "Files"
        };
        out.extend_from_slice(format!("{what} {} and {} differ\n", a.name, b.name).as_bytes());
        return true;
    }
    let _ = c;
    match cfg.unified {
        Some(ctx) => {
            let la_name = cfg
                .labels
                .first()
                .cloned()
                .unwrap_or_else(|| format!("{}\t{}", a.name, header_time(a.mtime)));
            let lb_name = cfg
                .labels
                .get(1)
                .cloned()
                .unwrap_or_else(|| format!("{}\t{}", b.name, header_time(b.mtime)));
            out.extend_from_slice(&unified_format(
                &la,
                &lb,
                &bl,
                ctx,
                &format!("--- {la_name}\n+++ {lb_name}\n"),
            ));
        }
        None => out.extend_from_slice(&normal_format(&la, &lb, &bl)),
    }
    true
}

fn load(path: &str) -> std::io::Result<Input> {
    if path == "-" {
        let mut data = Vec::new();
        std::io::stdin().lock().read_to_end(&mut data)?;
        return Ok(Input {
            name: "-".into(),
            data,
            mtime: Time::now(),
        });
    }
    let info = fsx::stat(path)?;
    let data = fsx::open(path).and_then(|mut f| {
        let mut v = Vec::new();
        f.read_to_end(&mut v).map(|_| v)
    })?;
    Ok(Input {
        name: path.to_string(),
        data,
        mtime: info.mtime,
    })
}

pub fn run(c: &mut Ctx, args: Vec<String>) -> i32 {
    let p = match opts::parse(SPEC, &args, true) {
        Ok(p) => p,
        Err(e) => return c.usage(e, 2),
    };
    let mut unified = None;
    if p.has('u') {
        unified = Some(3);
    }
    if let Some(n) = p.value('U') {
        match n.parse() {
            Ok(n) => unified = Some(n),
            Err(_) => return c.usage(format_args!("invalid context length '{n}'"), 2),
        }
    }
    if p.has('\u{100}') {
        unified = Some(p.value('\u{100}').and_then(|v| v.parse().ok()).unwrap_or(3));
    }
    if p.has('c') || p.has('e') {
        return c.usage("this output format is not supported", 2);
    }
    // The option words as typed (operands removed), echoed in the `diff ...` line of directory reports.
    let operand_idx: Vec<usize> = p.operands.iter().map(|(i, _)| *i).collect();
    let echo: String = args
        .iter()
        .enumerate()
        .filter(|(i, _)| !operand_idx.contains(i))
        .map(|(_, a)| a.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    let cfg = Cfg {
        unified,
        brief: p.has('q'),
        report_same: p.has('s'),
        icase: p.has('i'),
        no_space: p.has('w'),
        space_change: p.has('b'),
        blank_lines: p.has('B'),
        recursive: p.has('r'),
        new_file: p.has('N'),
        text: p.has('a'),
        strip_cr: p.has('\u{102}'),
        labels: p.values('\u{101}').into_iter().map(String::from).collect(),
        exclude: p.values('x').into_iter().map(String::from).collect(),
        echo,
    };
    let ops = p.operand_strings();
    if ops.len() != 2 {
        return c.usage(
            if ops.len() < 2 {
                format!(
                    "missing operand after '{}'",
                    ops.first().map_or("diff", String::as_str)
                )
            } else {
                format!("extra operand '{}'", ops[2])
            },
            2,
        );
    }
    let mut out = Vec::new();
    let status = compare_paths(c, &cfg, &ops[0], &ops[1], &mut out, true);
    c.out.bytes(&out);
    status
}

/// Compares two paths (files or directories). `top` is true for the command-line operands.
fn compare_paths(c: &mut Ctx, cfg: &Cfg, a: &str, b: &str, out: &mut Vec<u8>, top: bool) -> i32 {
    if a == "-" || b == "-" {
        return compare_files(c, cfg, a, b, out, true);
    }
    let (sa, sb) = (fsx::stat(a), fsx::stat(b));
    let (ia, ib) = match (&sa, &sb) {
        (Ok(x), Ok(y)) => (x.clone(), y.clone()),
        _ if cfg.new_file && (sa.is_ok() || sb.is_ok()) => {
            // -N: a missing file is an empty one.
            return compare_with_missing(c, cfg, a, b, &sa, &sb, out);
        }
        _ => {
            for (path, r) in [(a, &sa), (b, &sb)] {
                if let Err(e) = r {
                    c.error(format_args!("{path}: {}", fsx::err_text(e)));
                }
            }
            return 2;
        }
    };
    match (ia.is_dir(), ib.is_dir()) {
        (true, true) => compare_dirs(c, cfg, a, b, out, top),
        (true, false) if top && a != "-" => {
            compare_paths(c, cfg, &fsx::join_path(a, fsx::base_name(b)), b, out, true)
        }
        (false, true) if top && b != "-" => {
            compare_paths(c, cfg, a, &fsx::join_path(b, fsx::base_name(a)), out, true)
        }
        (true, false) | (false, true) => {
            let (ka, kb) = (kind_name(ia.is_dir()), kind_name(ib.is_dir()));
            out.extend_from_slice(
                format!("File {a} is a {ka} while file {b} is a {kb}\n").as_bytes(),
            );
            1
        }
        (false, false) => compare_files(c, cfg, a, b, out, top),
    }
}

fn kind_name(dir: bool) -> &'static str {
    if dir {
        "directory"
    } else {
        "regular file"
    }
}

fn compare_with_missing(
    c: &mut Ctx,
    cfg: &Cfg,
    a: &str,
    b: &str,
    sa: &std::io::Result<fsx::Info>,
    sb: &std::io::Result<fsx::Info>,
    out: &mut Vec<u8>,
) -> i32 {
    let empty = |name: &str| Input {
        name: name.to_string(),
        data: Vec::new(),
        mtime: Time::default(),
    };
    let ia = if sa.is_ok() { load(a) } else { Ok(empty(a)) };
    let ib = if sb.is_ok() { load(b) } else { Ok(empty(b)) };
    match (ia, ib) {
        (Ok(x), Ok(y)) => {
            if cfg.recursive {
                out.extend_from_slice(diff_line(cfg, a, b).as_bytes());
            }
            i32::from(diff_inputs(cfg, &x, &y, out, c))
        }
        _ => 2,
    }
}

/// The `diff [OPTIONS] A B` line that introduces each file pair of a directory report.
fn diff_line(cfg: &Cfg, a: &str, b: &str) -> String {
    if cfg.echo.is_empty() {
        format!("diff {a} {b}\n")
    } else {
        format!("diff {} {a} {b}\n", cfg.echo)
    }
}

fn compare_files(c: &mut Ctx, cfg: &Cfg, a: &str, b: &str, out: &mut Vec<u8>, top: bool) -> i32 {
    let (x, y) = match (load(a), load(b)) {
        (Ok(x), Ok(y)) => (x, y),
        (ra, rb) => {
            for (path, r) in [(a, ra.err()), (b, rb.err())] {
                if let Some(e) = r {
                    c.error(format_args!("{path}: {}", fsx::err_text(&e)));
                }
            }
            return 2;
        }
    };
    let mut body = Vec::new();
    let differs = diff_inputs(cfg, &x, &y, &mut body, c);
    if differs && !top && !cfg.brief {
        out.extend_from_slice(diff_line(cfg, a, b).as_bytes());
    }
    out.extend_from_slice(&body);
    i32::from(differs)
}

fn compare_dirs(c: &mut Ctx, cfg: &Cfg, a: &str, b: &str, out: &mut Vec<u8>, top: bool) -> i32 {
    let _ = top;
    let list = |dir: &str| -> Vec<String> {
        let mut v = fsx::dir_names_raw(dir).unwrap_or_default();
        v.retain(|n| {
            !cfg.exclude
                .iter()
                .any(|p| glob::matches(p, n, cfg!(windows)))
        });
        v
    };
    let (na, nb) = (list(a), list(b));
    let mut names: Vec<&String> = na.iter().chain(nb.iter()).collect();
    names.sort_by(|x, y| collate::cmp(x, y));
    names.dedup();
    let mut status = 0;
    for n in names {
        let (pa, pb) = (fsx::join_path(a, n), fsx::join_path(b, n));
        let (in_a, in_b) = (na.contains(n), nb.contains(n));
        if in_a && in_b {
            let both_dirs = fs::metadata(&pa).is_ok_and(|m| m.is_dir())
                && fs::metadata(&pb).is_ok_and(|m| m.is_dir());
            if both_dirs && !cfg.recursive {
                out.extend_from_slice(format!("Common subdirectories: {pa} and {pb}\n").as_bytes());
                continue;
            }
            status = status.max(compare_paths(c, cfg, &pa, &pb, out, false));
        } else if cfg.new_file {
            status = status.max(compare_paths(c, cfg, &pa, &pb, out, false));
        } else {
            let (side, name) = if in_a { (a, n) } else { (b, n) };
            out.extend_from_slice(
                format!(
                    "Only in {}: {name}\n",
                    side.trim_end_matches(['/', '\\']).to_string() + ""
                )
                .as_bytes(),
            );
            status = status.max(1);
        }
    }
    status
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(s: &str) -> Vec<usize> {
        s.bytes().map(|b| b as usize).collect()
    }

    #[test]
    fn lcs_is_a_common_subsequence_of_maximal_length() {
        for (a, b, len) in [
            ("abcabba", "cbabac", 4),
            ("", "abc", 0),
            ("abc", "abc", 3),
            ("abc", "xyz", 0),
            ("aXb", "ab", 2),
            ("kitten", "sitting", 4),
        ] {
            let (x, y) = (ids(a), ids(b));
            let pairs = lcs(&x, &y);
            assert_eq!(pairs.len(), len, "{a} vs {b}");
            assert!(pairs.windows(2).all(|w| w[0].0 < w[1].0 && w[0].1 < w[1].1));
            assert!(pairs.iter().all(|&(i, j)| x[i] == y[j]));
        }
    }

    #[test]
    fn blocks_cover_the_changes() {
        let (x, y) = (ids("abcd"), ids("axcdy"));
        let bl = blocks(&lcs(&x, &y), 4, 5);
        assert_eq!(
            bl,
            [
                Block {
                    a0: 1,
                    a1: 2,
                    b0: 1,
                    b1: 2
                },
                Block {
                    a0: 4,
                    a1: 4,
                    b0: 4,
                    b1: 5
                }
            ]
        );
    }

    #[test]
    fn range_texts() {
        assert_eq!(range_text(0, 0, true), "0,0");
        assert_eq!(range_text(4, 1, true), "5");
        assert_eq!(range_text(4, 3, true), "5,3");
        assert_eq!(range_normal(4, 3), "5,7");
    }

    #[test]
    fn whitespace_options() {
        let cfg = Cfg {
            unified: None,
            brief: false,
            report_same: false,
            icase: true,
            no_space: false,
            space_change: true,
            blank_lines: false,
            recursive: false,
            new_file: false,
            text: false,
            strip_cr: false,
            labels: vec![],
            exclude: vec![],
            echo: String::new(),
        };
        assert_eq!(key_of(b"A   b\t c  \n", &cfg), b"a b c");
    }
}
