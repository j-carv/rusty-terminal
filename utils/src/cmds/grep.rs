//! `grep` on the in-house regex engine (`crate::regex`): BRE (default), ERE (`-E`), fixed strings
//! (`-F`), context, recursion with include/exclude, colours (`GREP_COLORS`: `ms mc fn ln bn se ne`).
//!
//! On Windows a `\r` before the newline is not part of the line for matching (CRLF files), but
//! it is printed back unchanged.

use crate::color;
use crate::ctx::Ctx;
use crate::fsx::{self, join_path as join};
use crate::glob;
use crate::opts::{self, flag, long, optval, val, Arg, Opt};
use crate::regex::{Matcher, Options, Regex, Syntax};
use std::collections::VecDeque;
use std::fs;
use std::io::{self, BufRead, BufReader, Read};

pub const SPEC: &[Opt] = &[
    flag('E', "extended-regexp"),
    flag('F', "fixed-strings"),
    flag('G', "basic-regexp"),
    flag('P', "perl-regexp"),
    val('e', "regexp"),
    val('f', "file"),
    flag('i', "ignore-case"),
    flag('y', ""),
    long('\u{100}', "no-ignore-case", Arg::No),
    flag('v', "invert-match"),
    flag('w', "word-regexp"),
    flag('x', "line-regexp"),
    flag('c', "count"),
    long('\u{101}', "color", Arg::Opt),
    long('\u{101}', "colour", Arg::Opt),
    flag('L', "files-without-match"),
    flag('l', "files-with-matches"),
    val('m', "max-count"),
    flag('o', "only-matching"),
    flag('q', "quiet"),
    flag('q', "silent"),
    flag('s', "no-messages"),
    flag('b', "byte-offset"),
    flag('H', "with-filename"),
    flag('h', "no-filename"),
    long('\u{102}', "label", Arg::Req),
    flag('n', "line-number"),
    flag('Z', "null"),
    val('A', "after-context"),
    val('B', "before-context"),
    val('C', "context"),
    flag('a', "text"),
    flag('I', ""),
    long('\u{103}', "binary-files", Arg::Req),
    val('d', "directories"),
    flag('r', "recursive"),
    flag('R', "dereference-recursive"),
    long('\u{104}', "include", Arg::Req),
    long('\u{105}', "exclude", Arg::Req),
    long('\u{106}', "exclude-dir", Arg::Req),
    long('\u{107}', "exclude-from", Arg::Req),
    flag('U', "binary"),
    long('\u{108}', "line-buffered", Arg::No),
    optval('\u{109}', "unix-byte-offsets"),
];

struct Colors {
    ms: String,
    mc: String,
    fname: String,
    ln: String,
    bn: String,
    se: String,
    erase: bool,
}

impl Colors {
    fn from_env() -> Colors {
        let mut c = Colors {
            ms: "01;31".into(),
            mc: "01;31".into(),
            fname: "35".into(),
            ln: "32".into(),
            bn: "32".into(),
            se: "36".into(),
            erase: true,
        };
        if let Ok(v) = std::env::var("GREP_COLORS") {
            for item in v.split(':') {
                let (k, val) = item.split_once('=').unwrap_or((item, ""));
                match k {
                    "mt" => (c.ms, c.mc) = (val.into(), val.into()),
                    "ms" => c.ms = val.into(),
                    "mc" => c.mc = val.into(),
                    "fn" => c.fname = val.into(),
                    "ln" => c.ln = val.into(),
                    "bn" => c.bn = val.into(),
                    "se" => c.se = val.into(),
                    "ne" => c.erase = false,
                    _ => {}
                }
            }
        }
        c
    }

    fn wrap(&self, code: &str, text: &str) -> String {
        if code.is_empty() {
            return text.to_string();
        }
        let k = if self.erase { "\x1b[K" } else { "" };
        format!("\x1b[{code}m{k}{text}\x1b[m{k}")
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Dirs {
    Read,
    Skip,
    Recurse,
}

#[derive(Clone, Copy, PartialEq)]
enum Binary {
    Default,
    Text,
    WithoutMatch,
}

struct G {
    invert: bool,
    count: bool,
    list: bool,
    list_none: bool,
    quiet: bool,
    no_messages: bool,
    only: bool,
    /// Show file names: more than one operand or `-H` (a directory walk also shows them).
    with_name: bool,
    no_name: bool,
    line_no: bool,
    byte_off: bool,
    null: bool,
    max: Option<u64>,
    before: usize,
    after: usize,
    ctx: bool,
    binary: Binary,
    dirs: Dirs,
    follow: bool,
    include: Vec<String>,
    exclude: Vec<String>,
    exclude_dir: Vec<String>,
    colors: Option<Colors>,
    line_buffered: bool,
    label: String,
}

/// State shared by all files of one run.
struct Run {
    /// Inside a directory walk: names are shown unless `-h`.
    in_walk: bool,
    printed_any: bool,
    matched: bool,
    error: bool,
}

pub fn run(c: &mut Ctx, args: Vec<String>) -> i32 {
    let args = context_shorthand(args);
    let p = match opts::parse(SPEC, &args, true) {
        Ok(p) => p,
        Err(e) => return c.usage(e, 2),
    };
    let mut patterns: Vec<String> = Vec::new();
    let mut have_patterns = false;
    for (id, v) in &p.opts {
        match (id, v) {
            ('e', Some(v)) => {
                have_patterns = true;
                patterns.extend(v.split('\n').map(String::from));
            }
            ('f', Some(f)) => {
                have_patterns = true;
                match c.read_input(f) {
                    Ok(b) => {
                        let text = String::from_utf8_lossy(&b).into_owned();
                        let body = text.strip_suffix('\n').unwrap_or(&text);
                        if !text.is_empty() {
                            patterns.extend(
                                body.split('\n')
                                    .map(|l| l.strip_suffix('\r').unwrap_or(l).to_string()),
                            );
                        }
                    }
                    Err(e) => {
                        c.plain_error(f, &e);
                        return 2;
                    }
                }
            }
            _ => {}
        }
    }
    let mut operands = p.operand_strings();
    if !have_patterns {
        if operands.is_empty() {
            c.out.sync();
            eprintln!("Usage: grep [OPTION]... PATTERNS [FILE]...");
            return 2;
        }
        patterns.extend(operands.remove(0).split('\n').map(String::from));
    }
    if p.has('P') {
        c.error("Perl matching not supported in a --disable-perl-regexp build");
        return 2;
    }
    let mut syntax = Syntax::Basic;
    let mut fixed = false;
    for (id, _) in &p.opts {
        match id {
            'E' => (syntax, fixed) = (Syntax::Extended, false),
            'G' => (syntax, fixed) = (Syntax::Basic, false),
            'F' => fixed = true,
            _ => {}
        }
    }
    let icase = (p.has('i') || p.has('y'))
        && !p
            .opts
            .iter()
            .rev()
            .find(|(i, _)| matches!(i, 'i' | 'y' | '\u{100}'))
            .is_some_and(|(i, _)| *i == '\u{100}');
    let re = match Regex::new(
        &patterns,
        &Options {
            syntax,
            fixed,
            icase,
            word: p.has('w'),
            line: p.has('x'),
        },
    ) {
        Ok(r) => r,
        Err(e) => {
            c.error(e);
            return 2;
        }
    };
    let g = match build(c, &p, operands.len()) {
        Ok(g) => g,
        Err(s) => return s,
    };
    let recursive_no_operand = g.dirs == Dirs::Recurse && operands.is_empty();
    if operands.is_empty() {
        operands.push(if g.dirs == Dirs::Recurse {
            ".".into()
        } else {
            "-".into()
        });
    }
    let mut m = re.matcher();
    let mut st = Run {
        in_walk: false,
        printed_any: false,
        matched: false,
        error: false,
    };
    for f in &operands {
        if search_operand(c, &g, &mut m, &mut st, f, recursive_no_operand) {
            break;
        }
    }
    if st.error && !(g.quiet && st.matched) {
        2
    } else if st.matched {
        0
    } else {
        1
    }
}

/// Rewrites `-NUM` (context shorthand) into `-C NUM`.
fn context_shorthand(args: Vec<String>) -> Vec<String> {
    let mut out = Vec::with_capacity(args.len());
    let mut after_dd = false;
    for a in args {
        if after_dd {
            out.push(a);
        } else if a == "--" {
            after_dd = true;
            out.push(a);
        } else if a.len() > 1 && a.starts_with('-') && a[1..].bytes().all(|b| b.is_ascii_digit()) {
            out.push("-C".into());
            out.push(a[1..].to_string());
        } else {
            out.push(a);
        }
    }
    out
}

fn build(c: &mut Ctx, p: &opts::Parsed, operands: usize) -> Result<G, i32> {
    let num = |c: &mut Ctx, id: char, what: &str| -> Result<Option<u64>, i32> {
        match p.value(id) {
            None => Ok(None),
            Some(v) => v.parse::<u64>().map(Some).map_err(|_| {
                if what == "max count" {
                    c.error("invalid max count");
                } else {
                    c.error(format_args!("{v}: {what}"));
                }
                2
            }),
        }
    };
    let ctx_all = num(c, 'C', "invalid context length argument")?;
    let after = num(c, 'A', "invalid context length argument")?
        .or(ctx_all)
        .unwrap_or(0) as usize;
    let before = num(c, 'B', "invalid context length argument")?
        .or(ctx_all)
        .unwrap_or(0) as usize;
    let max = num(c, 'm', "max count")?;
    let mut dirs = Dirs::Read;
    if p.has('r') || p.has('R') {
        dirs = Dirs::Recurse;
    }
    if let Some(d) = p.value('d') {
        dirs = match d {
            "read" => Dirs::Read,
            "skip" => Dirs::Skip,
            "recurse" => Dirs::Recurse,
            _ => {
                c.error("invalid argument for --directories");
                return Err(2);
            }
        };
    }
    let mut binary = Binary::Default;
    if p.has('a') {
        binary = Binary::Text;
    }
    if p.has('I') {
        binary = Binary::WithoutMatch;
    }
    match p.value('\u{103}') {
        Some("text") => binary = Binary::Text,
        Some("without-match") => binary = Binary::WithoutMatch,
        Some("binary") | None => {}
        Some(_) => {
            c.error("unknown binary-files type");
            return Err(2);
        }
    }
    let mut exclude: Vec<String> = p.values('\u{105}').into_iter().map(String::from).collect();
    for f in p.values('\u{107}') {
        match fs::read_to_string(f) {
            Ok(t) => exclude.extend(t.lines().filter(|l| !l.is_empty()).map(String::from)),
            Err(e) => {
                c.plain_error(f, &e);
                return Err(2);
            }
        }
    }
    // `--color` alone means `auto` here (unlike `ls`).
    let mode = match color::parse_mode(p.value('\u{101}').or(Some("auto"))) {
        Ok(m) if p.has('\u{101}') => m,
        Ok(_) => color::Mode::Never,
        Err(e) => {
            c.error(e);
            return Err(2);
        }
    };
    let last_name_flag = p
        .opts
        .iter()
        .rev()
        .find(|(i, _)| matches!(i, 'H' | 'h'))
        .map(|(i, _)| *i);
    let no_name = last_name_flag == Some('h');
    let with_name = last_name_flag == Some('H') || (operands > 1 && !no_name);
    Ok(G {
        invert: p.has('v'),
        count: p.has('c'),
        list: p.has('l'),
        list_none: p.has('L'),
        quiet: p.has('q'),
        no_messages: p.has('s'),
        only: p.has('o'),
        with_name,
        no_name,
        line_no: p.has('n'),
        byte_off: p.has('b'),
        null: p.has('Z'),
        max,
        before,
        after,
        ctx: p.value('A').is_some() || p.value('B').is_some() || p.value('C').is_some(),
        binary,
        dirs,
        follow: p.has('R'),
        include: p.values('\u{104}').into_iter().map(String::from).collect(),
        exclude,
        exclude_dir: p.values('\u{106}').into_iter().map(String::from).collect(),
        colors: color::enabled(mode).then(Colors::from_env),
        line_buffered: p.has('\u{108}'),
        label: p.value('\u{102}').unwrap_or("(standard input)").to_string(),
    })
}

/// True when `pat` matches `path` or a suffix of it that starts after a `/` (or `\`).
fn suffix_match(pat: &str, path: &str) -> bool {
    let ci = cfg!(windows);
    if glob::matches(pat, path, ci) {
        return true;
    }
    path.char_indices()
        .filter(|&(_, ch)| ch == '/' || (cfg!(windows) && ch == '\\'))
        .any(|(i, _)| glob::matches(pat, &path[i + 1..], ci))
}

fn excluded_file(g: &G, path: &str, cmdline: bool) -> bool {
    let name = fsx::base_name(path);
    let hit = |p: &String| {
        if cmdline {
            suffix_match(p, path)
        } else {
            glob::matches(p, name, cfg!(windows))
        }
    };
    g.exclude.iter().any(hit) || (!g.include.is_empty() && !g.include.iter().any(hit))
}

/// Searches one command-line operand. Returns true when the whole run should stop (`-q` hit).
fn search_operand(
    c: &mut Ctx,
    g: &G,
    m: &mut Matcher,
    st: &mut Run,
    path: &str,
    bare_recursive: bool,
) -> bool {
    if path == "-" {
        let name = g.label.clone();
        return search_reader(c, g, m, st, &name, Box::new(io::stdin()));
    }
    let meta = fs::metadata(path);
    match meta {
        Err(e) => {
            if !g.no_messages {
                c.plain_error(path, &e);
            }
            st.error = true;
            false
        }
        Ok(md) if md.is_dir() => match g.dirs {
            Dirs::Skip => false,
            Dirs::Read => {
                if !g.no_messages {
                    c.error(format_args!("{path}: Is a directory"));
                }
                st.error = true;
                false
            }
            Dirs::Recurse => {
                if g.exclude_dir
                    .iter()
                    .any(|p| suffix_match(p, path.trim_end_matches(['/', '\\'])))
                    && path != "."
                {
                    return false;
                }
                st.in_walk = true;
                let stop = walk(c, g, m, st, path, bare_recursive);
                st.in_walk = false;
                stop
            }
        },
        Ok(_) => {
            if excluded_file(g, path, true) {
                return false;
            }
            search_file(c, g, m, st, path, path)
        }
    }
}

fn walk(c: &mut Ctx, g: &G, m: &mut Matcher, st: &mut Run, dir: &str, bare: bool) -> bool {
    let rd = match fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(e) => {
            if !g.no_messages {
                c.plain_error(dir, &e);
            }
            st.error = true;
            return false;
        }
    };
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        // A bare `grep -r` (no operand) prints names without the "./" prefix.
        let path = if bare && dir == "." {
            name.clone()
        } else {
            join(dir, &name)
        };
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        let is_link = ft.is_symlink();
        if is_link && !g.follow {
            continue;
        }
        let is_dir = if is_link {
            fs::metadata(&path).is_ok_and(|m| m.is_dir())
        } else {
            ft.is_dir()
        };
        if is_dir {
            if g.exclude_dir
                .iter()
                .any(|p| glob::matches(p, &name, cfg!(windows)))
            {
                continue;
            }
            if walk(c, g, m, st, &path, bare) {
                return true;
            }
        } else {
            if excluded_file(g, &path, false) {
                continue;
            }
            if search_file(c, g, m, st, &path, &path) {
                return true;
            }
        }
    }
    false
}

fn search_file(c: &mut Ctx, g: &G, m: &mut Matcher, st: &mut Run, path: &str, shown: &str) -> bool {
    match fs::File::open(path) {
        Ok(f) => search_reader(c, g, m, st, shown, Box::new(f)),
        Err(e) => {
            if !g.no_messages {
                c.plain_error(path, &e);
            }
            st.error = true;
            false
        }
    }
}

/// One output line being assembled for a file.
struct Printer<'a> {
    g: &'a G,
    name: &'a str,
    with_name: bool,
}

impl Printer<'_> {
    fn sep(&self, ch: char) -> String {
        match &self.g.colors {
            Some(col) => col.wrap(&col.se, &ch.to_string()),
            None => ch.to_string(),
        }
    }

    fn num(&self, code_of: fn(&Colors) -> &str, n: u64) -> String {
        match &self.g.colors {
            Some(col) => col.wrap(code_of(col), &n.to_string()),
            None => n.to_string(),
        }
    }

    fn file_name(&self) -> String {
        match &self.g.colors {
            Some(col) => col.wrap(&col.fname, self.name),
            None => self.name.to_string(),
        }
    }

    /// `name:line:offset:` with `sep` being `:` for selected lines and `-` for context.
    fn prefix(&self, lineno: u64, offset: u64, sep: char) -> String {
        let mut s = String::new();
        if self.with_name {
            s.push_str(&self.file_name());
            if self.g.null {
                s.push('\0');
            } else {
                s.push_str(&self.sep(sep));
            }
        }
        if self.g.line_no {
            s.push_str(&self.num(|c| &c.ln, lineno));
            s.push_str(&self.sep(sep));
        }
        if self.g.byte_off {
            s.push_str(&self.num(|c| &c.bn, offset));
            s.push_str(&self.sep(sep));
        }
        s
    }
}

struct Line {
    no: u64,
    offset: u64,
    text: Vec<u8>,
}

/// The line without its terminator (and, on Windows, without a `\r` before it).
fn content(raw: &[u8]) -> &[u8] {
    let t = raw.strip_suffix(b"\n").unwrap_or(raw);
    if cfg!(windows) {
        t.strip_suffix(b"\r").unwrap_or(t)
    } else {
        t
    }
}

fn emit_line(
    c: &mut Ctx,
    pr: &Printer,
    m: &mut Matcher,
    l: &Line,
    sep: char,
    colour_matches: bool,
) {
    let body = content(&l.text);
    let mut out = pr.prefix(l.no, l.offset, sep).into_bytes();
    match (&pr.g.colors, colour_matches) {
        (Some(col), true) => {
            let code = if sep == ':' { &col.ms } else { &col.mc };
            let (mut pos, mut from) = (0, 0);
            while from <= body.len() {
                let Some((s, e)) = m.find_at(body, from) else {
                    break;
                };
                if e == s {
                    from = s + 1;
                    continue;
                }
                out.extend_from_slice(&body[pos..s]);
                out.extend_from_slice(
                    col.wrap(code, &String::from_utf8_lossy(&body[s..e]))
                        .as_bytes(),
                );
                pos = e;
                from = e;
            }
            out.extend_from_slice(&body[pos..]);
        }
        _ => out.extend_from_slice(body),
    }
    out.extend_from_slice(&l.text[body.len()..]);
    if !l.text.ends_with(b"\n") {
        out.push(b'\n');
    }
    c.out.bytes(&out);
}

/// `-o`: one line per non-empty match.
fn emit_matches(c: &mut Ctx, pr: &Printer, m: &mut Matcher, l: &Line) {
    let body = content(&l.text);
    let mut from = 0;
    while from <= body.len() {
        let Some((s, e)) = m.find_at(body, from) else {
            break;
        };
        if e == s {
            from = s + 1;
            continue;
        }
        let text = String::from_utf8_lossy(&body[s..e]).into_owned();
        let shown = match &pr.g.colors {
            Some(col) => col.wrap(&col.ms, &text),
            None => text,
        };
        let line = format!("{}{shown}\n", pr.prefix(l.no, l.offset + s as u64, ':'));
        c.out.s(&line);
        from = e;
    }
}

fn group_separator(c: &mut Ctx, g: &G) {
    let line = match &g.colors {
        Some(col) => format!("{}\n", col.wrap(&col.se, "--")),
        None => "--\n".to_string(),
    };
    c.out.s(&line);
}

/// Streams `reader` line by line. Returns true when the whole run should stop (`-q` and a match).
fn search_reader(
    c: &mut Ctx,
    g: &G,
    m: &mut Matcher,
    st: &mut Run,
    name: &str,
    reader: Box<dyn Read>,
) -> bool {
    let mut r = BufReader::with_capacity(1 << 16, reader);
    let is_binary = g.binary != Binary::Text && r.fill_buf().is_ok_and(|b| b.contains(&0));
    if is_binary && g.binary == Binary::WithoutMatch {
        return false;
    }
    let pr = Printer {
        g,
        name,
        with_name: g.with_name || (st.in_walk && !g.no_name),
    };
    let (mut count, mut line_no, mut offset) = (0u64, 0u64, 0u64);
    let mut last_printed: Option<u64> = None;
    let mut after_left = 0usize;
    let mut before: VecDeque<Line> = VecDeque::new();
    let mut buf = Vec::new();
    let quiet_output = g.count || g.list || g.list_none || g.quiet;
    let mut stop_after_context = false;
    loop {
        buf.clear();
        match r.read_until(b'\n', &mut buf) {
            Ok(0) => break,
            Ok(_) => {}
            Err(e) => {
                if !g.no_messages {
                    c.plain_error(name, &e);
                }
                st.error = true;
                break;
            }
        }
        line_no += 1;
        let this = Line {
            no: line_no,
            offset,
            text: std::mem::take(&mut buf),
        };
        offset += this.text.len() as u64;
        if stop_after_context {
            if after_left == 0 {
                break;
            }
            after_left -= 1;
            emit_ctx(c, g, &pr, m, &this, &mut last_printed);
            continue;
        }
        let selected = m.is_match(content(&this.text)) != g.invert;
        if selected {
            count += 1;
            st.matched = true;
            if g.quiet {
                return true;
            }
            if g.list || g.list_none {
                break;
            }
            if !g.count {
                if is_binary {
                    c.error(format_args!("{name}: binary file matches"));
                    break;
                }
                if g.ctx {
                    let first = before.front().map_or(this.no, |b| b.no);
                    if st.printed_any && last_printed.is_none_or(|lp| first > lp + 1) {
                        group_separator(c, g);
                    }
                    while let Some(b) = before.pop_front() {
                        emit_ctx(c, g, &pr, m, &b, &mut last_printed);
                    }
                }
                if g.only {
                    if !g.invert {
                        emit_matches(c, &pr, m, &this);
                    }
                } else {
                    emit_line(c, &pr, m, &this, ':', !g.invert);
                }
                st.printed_any = true;
                last_printed = Some(this.no);
                after_left = g.after;
                if g.line_buffered {
                    c.out.sync();
                }
            }
            if g.max.is_some_and(|mx| count >= mx) {
                if g.after == 0 || g.count {
                    break;
                }
                stop_after_context = true;
            }
        } else if after_left > 0 && !quiet_output {
            after_left -= 1;
            emit_ctx(c, g, &pr, m, &this, &mut last_printed);
        } else if g.before > 0 && !quiet_output {
            if before.len() == g.before {
                before.pop_front();
            }
            before.push_back(this);
        }
    }
    if g.count {
        let prefix = if pr.with_name {
            format!(
                "{}{}",
                pr.file_name(),
                if g.null {
                    "\0".to_string()
                } else {
                    pr.sep(':')
                }
            )
        } else {
            String::new()
        };
        c.out.s(&format!("{prefix}{count}\n"));
    }
    if (g.list && count > 0) || (g.list_none && count == 0) {
        let end = if g.null { "\0" } else { "\n" };
        c.out.s(&format!("{}{end}", pr.file_name()));
    }
    false
}

/// A context line (`-o` prints no context, but the separators still follow the lines).
fn emit_ctx(c: &mut Ctx, g: &G, pr: &Printer, m: &mut Matcher, l: &Line, last: &mut Option<u64>) {
    if !g.only {
        emit_line(c, pr, m, l, '-', g.invert);
    }
    *last = Some(l.no);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_numbers() {
        let a = context_shorthand(vec!["-2".into(), "x".into(), "--".into(), "-3".into()]);
        assert_eq!(a, ["-C", "2", "x", "--", "-3"]);
    }

    #[test]
    fn suffix_matching() {
        assert!(suffix_match("*.c", "dir/sub/a.c"));
        assert!(suffix_match("sub/a.c", "dir/sub/a.c"));
        assert!(!suffix_match("ub/a.c", "dir/sub/a.c"));
        assert!(suffix_match("a.c", "dir/a.c"));
    }

    #[test]
    fn terminators() {
        assert_eq!(content(b"abc\n"), b"abc");
        assert_eq!(content(b"abc"), b"abc");
    }
}
