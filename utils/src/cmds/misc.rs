//! Small commands: pwd, echo, true, false, clear, yes, seq, sleep, env, basename, dirname,
//! realpath, which.

use crate::ctx::Ctx;
use crate::fsx::{self, is_sep};
use crate::opts::{self, flag, long, val, Arg, Opt};
use crate::proc;
use std::collections::VecDeque;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

pub fn true_(_: &mut Ctx, _: Vec<String>) -> i32 {
    0
}

pub fn false_(_: &mut Ctx, _: Vec<String>) -> i32 {
    1
}

// ---------------------------------------------------------------------------------------- pwd

const PWD_OPTS: &[Opt] = &[flag('L', "logical"), flag('P', "physical")];

pub fn pwd(c: &mut Ctx, args: Vec<String>) -> i32 {
    let p = match opts::parse(PWD_OPTS, &args, true) {
        Ok(p) => p,
        Err(e) => return c.usage(e, 1),
    };
    let logical = p
        .opts
        .iter()
        .rev()
        .find(|(i, _)| *i == 'L' || *i == 'P')
        .is_some_and(|(i, _)| *i == 'L');
    let cwd = match std::env::current_dir() {
        Ok(d) => fsx::strip_verbatim(d.to_string_lossy().into_owned()),
        Err(e) => {
            c.error(format_args!(
                "cannot get current directory: {}",
                fsx::err_text(&e)
            ));
            return 1;
        }
    };
    let mut shown = cwd.clone();
    if logical {
        if let Ok(env_pwd) = std::env::var("PWD") {
            let same = std::fs::canonicalize(&env_pwd).ok() == std::fs::canonicalize(&cwd).ok();
            if same && Path::new(&env_pwd).is_absolute() {
                shown = env_pwd;
            }
        }
    }
    c.out.s(&shown);
    c.out.s("\n");
    0
}

// --------------------------------------------------------------------------------------- echo

/// Interprets the backslash escapes of `echo -e`. Returns false after `\c` (stop all output).
fn echo_escapes(s: &str, out: &mut Vec<u8>) -> bool {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'\\' || i + 1 >= b.len() {
            out.push(b[i]);
            i += 1;
            continue;
        }
        i += 1;
        let c = b[i];
        i += 1;
        match c {
            b'\\' => out.push(b'\\'),
            b'a' => out.push(7),
            b'b' => out.push(8),
            b'c' => return false,
            b'e' => out.push(27),
            b'f' => out.push(12),
            b'n' => out.push(b'\n'),
            b'r' => out.push(b'\r'),
            b't' => out.push(b'\t'),
            b'v' => out.push(11),
            b'0' => {
                let mut v = 0u32;
                let mut n = 0;
                while n < 3 && i < b.len() && (b'0'..=b'7').contains(&b[i]) {
                    v = v * 8 + (b[i] - b'0') as u32;
                    i += 1;
                    n += 1;
                }
                out.push(v as u8);
            }
            b'x' => {
                let (v, n) = hex_run(&b[i..], 2);
                if n == 0 {
                    out.extend_from_slice(b"\\x");
                } else {
                    out.push(v as u8);
                    i += n;
                }
            }
            b'u' | b'U' => {
                let (v, n) = hex_run(&b[i..], if c == b'u' { 4 } else { 8 });
                match char::from_u32(v).filter(|_| n > 0) {
                    Some(ch) => {
                        let mut buf = [0u8; 4];
                        out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                        i += n;
                    }
                    None => {
                        out.push(b'\\');
                        out.push(c);
                    }
                }
            }
            other => {
                out.push(b'\\');
                out.push(other);
            }
        }
    }
    true
}

fn hex_run(b: &[u8], max: usize) -> (u32, usize) {
    let mut v = 0u32;
    let mut n = 0;
    while n < max && n < b.len() && b[n].is_ascii_hexdigit() {
        v = v.wrapping_mul(16) + (b[n] as char).to_digit(16).unwrap_or(0);
        n += 1;
    }
    (v, n)
}

pub fn echo(c: &mut Ctx, args: Vec<String>) -> i32 {
    let (mut newline, mut escapes) = (true, false);
    let mut start = 0;
    for a in &args {
        let body = a.strip_prefix('-').unwrap_or("");
        if body.is_empty() || !body.chars().all(|ch| "neE".contains(ch)) {
            break;
        }
        for ch in body.chars() {
            match ch {
                'n' => newline = false,
                'e' => escapes = true,
                _ => escapes = false,
            }
        }
        start += 1;
    }
    let mut out = Vec::new();
    for (i, a) in args[start..].iter().enumerate() {
        if i > 0 {
            out.push(b' ');
        }
        if escapes {
            if !echo_escapes(a, &mut out) {
                newline = false;
                break;
            }
        } else {
            out.extend_from_slice(a.as_bytes());
        }
    }
    if newline {
        out.push(b'\n');
    }
    c.out.bytes(&out);
    0
}

// -------------------------------------------------------------------------------------- clear

pub fn clear(c: &mut Ctx, args: Vec<String>) -> i32 {
    crate::sys::enable_vt();
    let keep_scrollback = args.iter().any(|a| a == "-x");
    c.out.s(if keep_scrollback {
        "\x1b[H\x1b[2J"
    } else {
        "\x1b[H\x1b[2J\x1b[3J"
    });
    0
}

// ---------------------------------------------------------------------------------------- yes

pub fn yes(c: &mut Ctx, args: Vec<String>) -> i32 {
    let mut line = if args.is_empty() {
        "y".to_string()
    } else {
        args.join(" ")
    };
    line.push('\n');
    let mut block = Vec::with_capacity(1 << 13);
    while block.len() + line.len() <= 1 << 13 {
        block.extend_from_slice(line.as_bytes());
    }
    if block.is_empty() {
        block = line.into_bytes();
    }
    loop {
        c.out.bytes(&block);
    }
}

// ---------------------------------------------------------------------------------------- seq

const SEQ_OPTS: &[Opt] = &[
    val('s', "separator"),
    flag('w', "equal-width"),
    val('f', "format"),
    long('\u{100}', "help", Arg::No),
];

/// Decimal number scaled to an integer: `value / 10^decimals`.
fn parse_decimal(s: &str) -> Option<(i128, usize)> {
    let t = s.strip_prefix('+').unwrap_or(s);
    let (neg, t) = match t.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, t),
    };
    let (int, frac) = t.split_once('.').unwrap_or((t, ""));
    if (int.is_empty() && frac.is_empty())
        || !int.bytes().chain(frac.bytes()).all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let digits = format!("{int}{frac}");
    let v: i128 = digits.parse().ok()?;
    Some((if neg { -v } else { v }, frac.len()))
}

fn scaled(v: (i128, usize), to: usize) -> i128 {
    v.0 * 10i128.pow((to - v.1) as u32)
}

fn fmt_scaled(v: i128, decimals: usize) -> String {
    if decimals == 0 {
        return v.to_string();
    }
    let neg = v < 0;
    let digits = format!("{:0>width$}", v.unsigned_abs(), width = decimals + 1);
    let (i, f) = digits.split_at(digits.len() - decimals);
    format!("{}{i}.{f}", if neg { "-" } else { "" })
}

pub fn seq(c: &mut Ctx, args: Vec<String>) -> i32 {
    // Negative numbers look like options: only real options go to the parser.
    let (mut flags, mut nums) = (Vec::new(), Vec::new());
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        if a == "--" {
            nums.extend(it.by_ref());
        } else if a.starts_with('-') && a.len() > 1 && parse_decimal(&a).is_none() {
            let takes_value = a == "-s" || a == "-f" || a == "--separator" || a == "--format";
            flags.push(a);
            if takes_value {
                flags.extend(it.next());
            }
        } else {
            nums.push(a);
        }
    }
    match opts::parse(SEQ_OPTS, &flags, true) {
        Ok(p) => seq_run(c, &p, nums),
        Err(e) => c.usage(e, 1),
    }
}

fn seq_run(c: &mut Ctx, p: &opts::Parsed, nums: Vec<String>) -> i32 {
    if nums.is_empty() {
        return c.usage("missing operand", 1);
    }
    if nums.len() > 3 {
        return c.usage(format_args!("extra operand '{}'", nums[3]), 1);
    }
    let mut vals = Vec::new();
    for n in &nums {
        match parse_decimal(n) {
            Some(v) => vals.push(v),
            None => return c.usage(format_args!("invalid floating point argument: '{n}'"), 1),
        }
    }
    let one = (1i128, 0usize);
    let (first, incr, last) = match vals.len() {
        1 => (one, one, vals[0]),
        2 => (vals[0], one, vals[1]),
        _ => (vals[0], vals[1], vals[2]),
    };
    if incr.0 == 0 {
        return c.usage(
            format_args!("invalid Zero increment value: '{}'", nums[1]),
            1,
        );
    }
    let decimals = first.1.max(incr.1);
    let q = decimals.max(last.1);
    let (f, i, l) = (scaled(first, q), scaled(incr, q), scaled(last, q));
    let sep = p.value('s').unwrap_or("\n");
    let equal = p.has('w');
    let format = p.value('f');
    let show = |v: i128| fmt_scaled(v / 10i128.pow((q - decimals) as u32), decimals);
    let width = if equal {
        show(f).len().max(show(l).len())
    } else {
        0
    };
    let mut v = f;
    let mut count = 0u64;
    while (i > 0 && v <= l) || (i < 0 && v >= l) {
        if count > 0 {
            c.out.s(sep);
        }
        count += 1;
        let text = match format {
            Some(fm) => format_float(fm, v as f64 / 10f64.powi(q as i32)),
            None => pad_zero(&show(v), width),
        };
        c.out.s(&text);
        v += i;
    }
    if count > 0 {
        c.out.s("\n");
    }
    0
}

fn pad_zero(s: &str, width: usize) -> String {
    if s.len() >= width {
        return s.to_string();
    }
    let (sign, digits) = match s.strip_prefix('-') {
        Some(d) => ("-", d),
        None => ("", s),
    };
    format!("{sign}{}{digits}", "0".repeat(width - s.len()))
}

/// printf-style `%[flags][width][.prec](f|g|e)` with `%%`.
fn format_float(fmt: &str, v: f64) -> String {
    let mut out = String::new();
    let mut it = fmt.chars().peekable();
    while let Some(ch) = it.next() {
        if ch != '%' {
            out.push(ch);
            continue;
        }
        if it.peek() == Some(&'%') {
            it.next();
            out.push('%');
            continue;
        }
        let (mut left, mut zero, mut plus, mut space) = (false, false, false, false);
        while let Some(&f) = it.peek() {
            match f {
                '-' => left = true,
                '0' => zero = true,
                '+' => plus = true,
                ' ' => space = true,
                _ => break,
            }
            it.next();
        }
        let mut width = 0usize;
        while let Some(d) = it.peek().and_then(|c| c.to_digit(10)) {
            width = width * 10 + d as usize;
            it.next();
        }
        let mut prec: Option<usize> = None;
        if it.peek() == Some(&'.') {
            it.next();
            let mut p = 0;
            while let Some(d) = it.peek().and_then(|c| c.to_digit(10)) {
                p = p * 10 + d as usize;
                it.next();
            }
            prec = Some(p);
        }
        let body = match it.next() {
            Some('f' | 'F') => format!("{:.*}", prec.unwrap_or(6), v),
            Some('e' | 'E') => format!("{:.*e}", prec.unwrap_or(6), v),
            Some('g' | 'G') => {
                if v == v.trunc() && v.abs() < 1e15 {
                    format!("{}", v as i64)
                } else {
                    format!("{v}")
                }
            }
            _ => String::from("%"),
        };
        let body = if plus && v >= 0.0 {
            format!("+{body}")
        } else if space && v >= 0.0 {
            format!(" {body}")
        } else {
            body
        };
        let n = body.chars().count();
        if n >= width {
            out.push_str(&body);
        } else if left {
            out.push_str(&body);
            out.push_str(&" ".repeat(width - n));
        } else if zero {
            out.push_str(&pad_zero(&body, width));
        } else {
            out.push_str(&" ".repeat(width - n));
            out.push_str(&body);
        }
    }
    out
}

// -------------------------------------------------------------------------------------- sleep

pub fn sleep(c: &mut Ctx, args: Vec<String>) -> i32 {
    if args.is_empty() {
        return c.usage("missing operand", 1);
    }
    if let Some(bad) = args.iter().find(|a| a.starts_with('-') && a.len() > 1) {
        let ch = bad.chars().nth(1).unwrap_or('-');
        return c.usage(format_args!("invalid option -- '{ch}'"), 1);
    }
    let mut total = 0f64;
    for a in &args {
        let (num, mult) = match a.chars().last() {
            Some('s') => (&a[..a.len() - 1], 1.0),
            Some('m') => (&a[..a.len() - 1], 60.0),
            Some('h') => (&a[..a.len() - 1], 3600.0),
            Some('d') => (&a[..a.len() - 1], 86_400.0),
            _ => (a.as_str(), 1.0),
        };
        match num.parse::<f64>() {
            Ok(v) if v.is_finite() && v >= 0.0 => total += v * mult,
            _ => return c.usage(format_args!("invalid time interval '{a}'"), 1),
        }
    }
    c.out.sync();
    std::thread::sleep(Duration::from_secs_f64(total.min(1e9)));
    0
}

// ----------------------------------------------------------------------------------------- env

const ENV_OPTS: &[Opt] = &[
    flag('i', "ignore-environment"),
    flag('0', "null"),
    val('u', "unset"),
    val('C', "chdir"),
];

pub fn env(c: &mut Ctx, args: Vec<String>) -> i32 {
    let p = match opts::parse(ENV_OPTS, &args, false) {
        Ok(p) => p,
        Err(e) => return c.usage(e, 125),
    };
    let ops = p.operand_strings();
    let split = ops
        .iter()
        .position(|o| !is_assignment(o))
        .unwrap_or(ops.len());
    let (assigns, cmd) = ops.split_at(split);
    let mut vars: Vec<(String, String)> = if p.has('i') {
        Vec::new()
    } else {
        std::env::vars().collect()
    };
    for name in p.values('u') {
        vars.retain(|(k, _)| k != name);
    }
    for a in assigns {
        let (k, v) = a.split_once('=').unwrap_or((a, ""));
        vars.retain(|(n, _)| n != k);
        vars.push((k.to_string(), v.to_string()));
    }
    if cmd.is_empty() {
        let end = if p.has('0') { "\0" } else { "\n" };
        for (k, v) in &vars {
            c.out.s(&format!("{k}={v}{end}"));
        }
        return 0;
    }
    c.out.sync();
    let mut child = proc::command(&cmd[0], &cmd[1..]);
    child.env_clear().envs(vars.iter().cloned());
    if let Some(d) = p.value('C') {
        child.current_dir(d);
    }
    match child.status() {
        Ok(s) => proc::status_code(s),
        Err(e) => {
            c.error(format_args!("'{}': {}", cmd[0], fsx::err_text(&e)));
            if e.kind() == io::ErrorKind::NotFound {
                127
            } else {
                126
            }
        }
    }
}

fn is_assignment(s: &str) -> bool {
    s.find('=').is_some_and(|i| i > 0)
}

// ------------------------------------------------------------------------------- basename etc

const BASENAME_OPTS: &[Opt] = &[flag('a', "multiple"), val('s', "suffix"), flag('z', "zero")];

pub fn basename(c: &mut Ctx, args: Vec<String>) -> i32 {
    let p = match opts::parse(BASENAME_OPTS, &args, true) {
        Ok(p) => p,
        Err(e) => return c.usage(e, 1),
    };
    let mut names = p.operand_strings();
    if names.is_empty() {
        return c.usage("missing operand", 1);
    }
    let multiple = p.has('a') || p.has('s');
    let mut suffix = p.value('s').map(str::to_string);
    if !multiple {
        if names.len() > 2 {
            return c.usage(format_args!("extra operand '{}'", names[2]), 1);
        }
        if names.len() == 2 {
            suffix = names.pop();
        }
    }
    let end = if p.has('z') { "\0" } else { "\n" };
    for n in &names {
        let mut b = fsx::base_name(n).to_string();
        if let Some(s) = &suffix {
            if b.len() > s.len() && b.ends_with(s.as_str()) {
                b.truncate(b.len() - s.len());
            }
        }
        c.out.s(&b);
        c.out.s(end);
    }
    0
}

/// `dirname` of one path (GNU rules; on Windows `\` and drive prefixes count).
pub fn dir_of(path: &str) -> String {
    let drive = if cfg!(windows) && path.len() >= 2 && path.as_bytes()[1] == b':' {
        &path[..2]
    } else {
        ""
    };
    let rest = &path[drive.len()..];
    let trimmed = rest.trim_end_matches(is_sep);
    if trimmed.is_empty() {
        // Empty or only separators.
        return if rest.is_empty() {
            if drive.is_empty() {
                ".".into()
            } else {
                drive.into()
            }
        } else {
            format!("{drive}{}", &rest[..1])
        };
    }
    let Some(i) = trimmed.rfind(is_sep) else {
        return if drive.is_empty() {
            ".".into()
        } else {
            drive.into()
        };
    };
    let head = trimmed[..i].trim_end_matches(is_sep);
    if head.is_empty() {
        format!("{drive}{}", &trimmed[i..=i])
    } else {
        format!("{drive}{head}")
    }
}

pub fn dirname(c: &mut Ctx, args: Vec<String>) -> i32 {
    let p = match opts::parse(&[flag('z', "zero")], &args, true) {
        Ok(p) => p,
        Err(e) => return c.usage(e, 1),
    };
    if p.operands.is_empty() {
        return c.usage("missing operand", 1);
    }
    let end = if p.has('z') { "\0" } else { "\n" };
    for (_, n) in &p.operands {
        c.out.s(&dir_of(n));
        c.out.s(end);
    }
    0
}

// ---------------------------------------------------------------------------------- realpath

const REALPATH_OPTS: &[Opt] = &[
    flag('e', "canonicalize-existing"),
    flag('m', "canonicalize-missing"),
    flag('s', "strip"),
    flag('s', "no-symlinks"),
    flag('q', "quiet"),
    flag('z', "zero"),
    flag('L', "logical"),
    flag('P', "physical"),
    long('\u{100}', "relative-to", Arg::Req),
];

#[derive(Clone, Copy, PartialEq)]
enum Strict {
    /// Every component must exist (`-e`).
    All,
    /// Only the last may be missing (default).
    AllButLast,
    /// Nothing has to exist (`-m`).
    None,
}

/// Resolves `path` to an absolute path, following symlinks unless `follow` is false.
fn resolve_path(path: &str, strict: Strict, follow: bool) -> io::Result<PathBuf> {
    let cwd = std::env::current_dir()?;
    let abs = cwd.join(path);
    let mut cur = PathBuf::new();
    let mut todo: VecDeque<std::ffi::OsString> = VecDeque::new();
    let split = |p: &Path, cur: &mut PathBuf, todo: &mut VecDeque<std::ffi::OsString>| {
        for comp in p.components() {
            match comp {
                Component::Prefix(_) | Component::RootDir => cur.push(comp.as_os_str()),
                Component::CurDir => {}
                Component::ParentDir => todo.push_back("..".into()),
                Component::Normal(n) => todo.push_back(n.to_os_string()),
            }
        }
    };
    split(&abs, &mut cur, &mut todo);
    let mut links = 0;
    while let Some(name) = todo.pop_front() {
        if name == ".." {
            cur.pop();
            continue;
        }
        cur.push(&name);
        let last = todo.is_empty();
        match std::fs::symlink_metadata(&cur) {
            Ok(m) if m.file_type().is_symlink() && follow => {
                links += 1;
                if links > 40 {
                    return Err(io::Error::other("Too many levels of symbolic links"));
                }
                let target = std::fs::read_link(&cur)?;
                cur.pop();
                let mut rest = std::mem::take(&mut todo);
                if target.is_absolute() {
                    cur = PathBuf::new();
                }
                split(&target, &mut cur, &mut todo);
                todo.append(&mut rest);
            }
            Ok(m) => {
                if !last && !m.is_dir() && !m.file_type().is_symlink() && strict != Strict::None {
                    return Err(io::Error::from(io::ErrorKind::NotADirectory));
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                if strict == Strict::All || (strict == Strict::AllButLast && !last) {
                    return Err(e);
                }
            }
            Err(e) => return Err(e),
        }
    }
    Ok(PathBuf::from(fsx::strip_verbatim(
        cur.to_string_lossy().into_owned(),
    )))
}

/// Path of `target` relative to `base` (both absolute and normalised).
fn relative(target: &Path, base: &Path) -> String {
    let t: Vec<_> = target.components().collect();
    let b: Vec<_> = base.components().collect();
    let common = t.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let mut parts: Vec<String> = vec!["..".to_string(); b.len() - common];
    parts.extend(
        t[common..]
            .iter()
            .map(|c| c.as_os_str().to_string_lossy().into_owned()),
    );
    if parts.is_empty() {
        ".".into()
    } else {
        parts.join(if cfg!(windows) { "\\" } else { "/" })
    }
}

pub fn realpath(c: &mut Ctx, args: Vec<String>) -> i32 {
    let p = match opts::parse(REALPATH_OPTS, &args, true) {
        Ok(p) => p,
        Err(e) => return c.usage(e, 1),
    };
    if p.operands.is_empty() {
        return c.usage("missing operand", 1);
    }
    let strict = if p.has('m') {
        Strict::None
    } else if p.has('e') {
        Strict::All
    } else {
        Strict::AllButLast
    };
    let follow = !p.has('s');
    let end = if p.has('z') { "\0" } else { "\n" };
    let base = match p.value('\u{100}') {
        Some(b) => match resolve_path(b, Strict::None, follow) {
            Ok(b) => Some(b),
            Err(e) => {
                c.plain_error(b, &e);
                return 1;
            }
        },
        None => None,
    };
    let mut status = 0;
    for (_, n) in &p.operands {
        match resolve_path(n, strict, follow) {
            Ok(r) => {
                let text = match &base {
                    Some(b) => relative(&r, b),
                    None => r.to_string_lossy().into_owned(),
                };
                c.out.s(&text);
                c.out.s(end);
            }
            Err(e) => {
                if !p.has('q') {
                    c.plain_error(n, &e);
                }
                status = 1;
            }
        }
    }
    status
}

// ----------------------------------------------------------------------------------------- which

pub fn which(c: &mut Ctx, args: Vec<String>) -> i32 {
    let p = match opts::parse(&[flag('a', "all"), flag('s', "silent")], &args, true) {
        Ok(p) => p,
        Err(e) => return c.usage(e, 1),
    };
    let all = p.has('a');
    let silent = p.has('s');
    let mut status = if p.operands.is_empty() { 1 } else { 0 };
    for (_, name) in &p.operands {
        let found = proc::find_all(name);
        if found.is_empty() {
            status = 1;
            continue;
        }
        if silent {
            continue;
        }
        for path in found.iter().take(if all { usize::MAX } else { 1 }) {
            c.out.s(&path.to_string_lossy());
            c.out.s("\n");
        }
    }
    status
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn echo_escape_table() {
        let run = |s: &str| {
            let mut v = Vec::new();
            let go = echo_escapes(s, &mut v);
            (String::from_utf8_lossy(&v).into_owned(), go)
        };
        assert_eq!(run(r"a\tb\\c"), ("a\tb\\c".into(), true));
        assert_eq!(run(r"x\cy"), ("x".into(), false));
        assert_eq!(run(r"\0101\x41é"), ("AA\u{e9}".into(), true));
        assert_eq!(run(r"\q\x"), ("\\q\\x".into(), true));
    }

    #[test]
    fn seq_numbers() {
        assert_eq!(parse_decimal("1.50"), Some((150, 2)));
        assert_eq!(parse_decimal("-3"), Some((-3, 0)));
        assert_eq!(parse_decimal("x"), None);
        assert_eq!(fmt_scaled(-5, 1), "-0.5");
        assert_eq!(fmt_scaled(1234, 2), "12.34");
        assert_eq!(pad_zero("-5", 4), "-005");
    }

    #[test]
    fn float_format() {
        assert_eq!(format_float("%.2f", 1.0), "1.00");
        assert_eq!(format_float("n%03g|%5.1f|%-4g|", 7.0), "n007|  7.0|7   |");
    }

    #[test]
    fn dirnames() {
        assert_eq!(dir_of("/usr/bin/"), "/usr");
        assert_eq!(dir_of("a"), ".");
        assert_eq!(dir_of("/a"), "/");
        assert_eq!(dir_of("a/b//c"), "a/b");
        assert_eq!(dir_of(""), ".");
        assert_eq!(dir_of("///"), "/");
    }
}
