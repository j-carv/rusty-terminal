//! `head` and `tail` (`-n -c -q -v`, obsolete `-NUM`, `tail -f -F -s`).

use crate::ctx::Ctx;
use crate::fsx;
use crate::opts::{self, flag, long, val, Arg, Opt};
use std::fs::File;
use std::io::{self, Cursor, Read, Seek, SeekFrom};
use std::time::Duration;

const HEAD_OPTS: &[Opt] = &[
    val('n', "lines"),
    val('c', "bytes"),
    flag('q', "quiet"),
    flag('q', "silent"),
    flag('v', "verbose"),
];

const TAIL_OPTS: &[Opt] = &[
    val('n', "lines"),
    val('c', "bytes"),
    flag('q', "quiet"),
    flag('q', "silent"),
    flag('v', "verbose"),
    flag('f', ""),
    flag('F', ""),
    long('\u{101}', "follow", Arg::Opt),
    val('s', "sleep-interval"),
    long('\u{102}', "retry", Arg::No),
];

/// Parses `5`, `+5`, `-5` with the size suffixes `b`, `kB`, `K`, `MB`, `M`, ... Returns
/// `(magnitude, sign)` where sign is `Some('+')`, `Some('-')` or `None`.
pub fn parse_count(s: &str) -> Option<(u64, Option<char>)> {
    let (sign, body) = match s.chars().next()? {
        c @ ('+' | '-') => (Some(c), &s[1..]),
        _ => (None, s),
    };
    let digits = body.bytes().take_while(u8::is_ascii_digit).count();
    let n: u64 = body[..digits].parse().ok()?;
    let mult: u64 = match &body[digits..] {
        "" => 1,
        "b" => 512,
        "kB" => 1000,
        "k" | "K" | "KiB" => 1024,
        "MB" => 1_000_000,
        "M" | "MiB" => 1 << 20,
        "GB" => 1_000_000_000,
        "G" | "GiB" => 1 << 30,
        _ => return None,
    };
    Some((n.checked_mul(mult)?, sign))
}

/// Rewrites a leading obsolete `-NUM` (and `+NUM` for tail) into `-n NUM`.
fn obsolete(args: &mut Vec<String>) {
    if let Some(first) = args.first() {
        let b = first.as_bytes();
        let digits_only = b.len() > 1 && b[0] == b'-' && b[1..].iter().all(u8::is_ascii_digit);
        if digits_only {
            let n = first[1..].to_string();
            args.splice(0..1, ["-n".to_string(), n]);
        }
    }
}

#[derive(Clone, Copy)]
enum Unit {
    Lines,
    Bytes,
}

struct Common {
    unit: Unit,
    count: u64,
    sign: Option<char>,
    quiet: bool,
    verbose: bool,
}

fn common(c: &mut Ctx, p: &opts::Parsed, default_plus: bool) -> Result<Common, i32> {
    let _ = default_plus;
    let (unit, text) = match (p.value('c'), p.value('n')) {
        (Some(b), _)
            if p.opts.iter().rposition(|(i, _)| *i == 'c')
                > p.opts.iter().rposition(|(i, _)| *i == 'n') =>
        {
            (Unit::Bytes, b)
        }
        (_, Some(n)) => (Unit::Lines, n),
        (Some(b), None) => (Unit::Bytes, b),
        (None, None) => (Unit::Lines, "10"),
    };
    let Some((count, sign)) = parse_count(text) else {
        let what = if matches!(unit, Unit::Bytes) {
            "number of bytes"
        } else {
            "number of lines"
        };
        c.error(format_args!("invalid {what}: '{text}'"));
        return Err(1);
    };
    Ok(Common {
        unit,
        count,
        sign,
        quiet: p.has('q'),
        verbose: p.has('v'),
    })
}

fn header(c: &mut Ctx, name: &str, first: &mut bool) {
    if !*first {
        c.out.s("\n");
    }
    *first = false;
    c.out.s(&format!("==> {name} <==\n"));
}

fn open_named(c: &mut Ctx, cmd: &str, name: &str) -> Option<Box<dyn Read>> {
    if name == "-" {
        return Some(Box::new(io::stdin()));
    }
    match fsx::open(name) {
        Ok(f) => Some(Box::new(f)),
        Err(e) => {
            c.error(format_args!(
                "cannot open '{name}' for reading: {}",
                fsx::err_text(&e)
            ));
            let _ = cmd;
            None
        }
    }
}

// ----------------------------------------------------------------------------------------- head

pub fn head(c: &mut Ctx, mut args: Vec<String>) -> i32 {
    obsolete(&mut args);
    let p = match opts::parse(HEAD_OPTS, &args, true) {
        Ok(p) => p,
        Err(e) => return c.usage(e, 1),
    };
    let cm = match common(c, &p, false) {
        Ok(cm) => cm,
        Err(s) => return s,
    };
    let mut files = p.operand_strings();
    if files.is_empty() {
        files.push("-".into());
    }
    let show = (files.len() > 1 && !cm.quiet) || cm.verbose;
    let (mut first, mut status) = (true, 0);
    for name in &files {
        let Some(mut r) = open_named(c, "head", name) else {
            status = 1;
            continue;
        };
        if show {
            header(
                c,
                if name == "-" { "standard input" } else { name },
                &mut first,
            );
        }
        if let Err(e) = head_one(c, &mut r, &cm) {
            c.plain_error(name, &e);
            status = 1;
        }
    }
    status
}

fn head_one(c: &mut Ctx, r: &mut dyn Read, cm: &Common) -> io::Result<()> {
    if cm.sign == Some('-') {
        let mut data = Vec::new();
        r.read_to_end(&mut data)?;
        let end = match cm.unit {
            Unit::Bytes => data.len().saturating_sub(cm.count as usize),
            Unit::Lines => {
                start_of_last_lines(&mut Cursor::new(&data), data.len() as u64, cm.count)? as usize
            }
        };
        c.out.bytes(&data[..end]);
        return Ok(());
    }
    let mut left = cm.count;
    let mut buf = vec![0u8; 1 << 16];
    while left > 0 {
        let n = r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        let chunk = &buf[..n];
        match cm.unit {
            Unit::Bytes => {
                let take = (left as usize).min(n);
                c.out.bytes(&chunk[..take]);
                left -= take as u64;
            }
            Unit::Lines => {
                let mut end = n;
                for (i, &b) in chunk.iter().enumerate() {
                    if b == b'\n' {
                        left -= 1;
                        if left == 0 {
                            end = i + 1;
                            break;
                        }
                    }
                }
                c.out.bytes(&chunk[..end]);
            }
        }
    }
    Ok(())
}

// ----------------------------------------------------------------------------------------- tail

/// Offset where the last `n` lines of the stream begin (a final newline ends the last line).
fn start_of_last_lines<R: Read + Seek + ?Sized>(r: &mut R, size: u64, n: u64) -> io::Result<u64> {
    if n == 0 {
        return Ok(size);
    }
    let mut pos = size;
    let mut count = 0u64;
    let mut buf = vec![0u8; 1 << 16];
    while pos > 0 {
        let take = pos.min(buf.len() as u64) as usize;
        pos -= take as u64;
        r.seek(SeekFrom::Start(pos))?;
        r.read_exact(&mut buf[..take])?;
        for i in (0..take).rev() {
            let g = pos + i as u64;
            if buf[i] == b'\n' && g != size - 1 {
                count += 1;
                if count == n {
                    return Ok(g + 1);
                }
            }
        }
    }
    Ok(0)
}

/// Offset just after the `skip`-th newline (for `tail -n +N`, skip = N - 1).
fn skip_lines(data: &[u8], skip: u64) -> usize {
    if skip == 0 {
        return 0;
    }
    let mut seen = 0;
    for (i, &b) in data.iter().enumerate() {
        if b == b'\n' {
            seen += 1;
            if seen == skip {
                return i + 1;
            }
        }
    }
    data.len()
}

pub fn tail(c: &mut Ctx, mut args: Vec<String>) -> i32 {
    obsolete(&mut args);
    let p = match opts::parse(TAIL_OPTS, &args, true) {
        Ok(p) => p,
        Err(e) => return c.usage(e, 1),
    };
    let cm = match common(c, &p, true) {
        Ok(cm) => cm,
        Err(s) => return s,
    };
    let follow = p.has('f') || p.has('F') || p.has('\u{101}');
    let by_name = p.has('F') || p.value('\u{101}') == Some("name");
    let interval = match p.value('s') {
        Some(s) => s.parse::<f64>().unwrap_or(1.0).clamp(0.01, 3600.0),
        None => 0.25,
    };
    let mut files = p.operand_strings();
    if files.is_empty() {
        files.push("-".into());
    }
    let show = (files.len() > 1 && !cm.quiet) || cm.verbose;
    let (mut first, mut status) = (true, 0);
    let mut followed: Vec<Follow> = Vec::new();
    for name in &files {
        let shown = if name == "-" {
            "standard input"
        } else {
            name.as_str()
        };
        let mut hdr = |c: &mut Ctx| {
            if show {
                header(c, shown, &mut first);
            }
        };
        match tail_one(c, name, &cm, &mut hdr) {
            Ok(pos) => {
                if follow && name != "-" {
                    followed.push(Follow::new(name, pos));
                }
            }
            Err(e) => {
                c.error(format_args!(
                    "cannot open '{name}' for reading: {}",
                    fsx::err_text(&e)
                ));
                status = 1;
                if by_name {
                    followed.push(Follow::new(name, 0));
                }
            }
        }
    }
    if follow && !followed.is_empty() {
        follow_loop(c, followed, show, by_name, interval);
    }
    status
}

/// Prints the wanted tail of one file; returns the offset where following should start.
fn tail_one(
    c: &mut Ctx,
    name: &str,
    cm: &Common,
    hdr: &mut dyn FnMut(&mut Ctx),
) -> io::Result<u64> {
    let mut data;
    let size;
    let mut file;
    let reader: &mut dyn ReadSeek = if name == "-" {
        data = Cursor::new(Vec::new());
        io::stdin().lock().read_to_end(data.get_mut())?;
        size = data.get_ref().len() as u64;
        &mut data
    } else {
        file = fsx::open(name)?;
        size = file.metadata()?.len();
        &mut file
    };
    let start = match (cm.unit, cm.sign) {
        (Unit::Bytes, Some('+')) => cm.count.saturating_sub(1).min(size),
        (Unit::Bytes, _) => size.saturating_sub(cm.count),
        (Unit::Lines, Some('+')) => {
            let mut all = Vec::new();
            reader.seek(SeekFrom::Start(0))?;
            reader.read_to_end(&mut all)?;
            skip_lines(&all, cm.count.saturating_sub(1)) as u64
        }
        (Unit::Lines, _) => start_of_last_lines(reader, size, cm.count)?,
    };
    reader.seek(SeekFrom::Start(start))?;
    hdr(c);
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        c.out.bytes(&buf[..n]);
    }
    Ok(size)
}

trait ReadSeek: Read + Seek {}
impl<T: Read + Seek> ReadSeek for T {}

/// One file being followed.
struct Follow {
    name: String,
    file: Option<File>,
    pos: u64,
    /// Identity of the open file, to notice a replaced file under `-F`.
    id: Option<u64>,
}

impl Follow {
    fn new(name: &str, pos: u64) -> Follow {
        let file = File::open(name).ok();
        let id = file.as_ref().and_then(file_id);
        Follow {
            name: name.to_string(),
            file,
            pos,
            id,
        }
    }
}

fn file_id(f: &File) -> Option<u64> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        f.metadata().ok().map(|m| m.ino())
    }
    #[cfg(windows)]
    {
        crate::sys::file_ids(f).map(|(_, idx)| idx)
    }
}

/// Polls the files forever (until killed or the output pipe closes). Sleeps between polls.
fn follow_loop(c: &mut Ctx, mut files: Vec<Follow>, show: bool, by_name: bool, interval: f64) {
    let mut last_shown = files.len().saturating_sub(1);
    let mut buf = vec![0u8; 1 << 16];
    loop {
        c.out.sync();
        std::thread::sleep(Duration::from_secs_f64(interval));
        for (i, f) in files.iter_mut().enumerate() {
            if by_name {
                reopen_if_replaced(c, f);
            }
            let Some(file) = f.file.as_mut() else {
                continue;
            };
            let len = file.metadata().map(|m| m.len()).unwrap_or(f.pos);
            if len < f.pos {
                c.error(format_args!("{}: file truncated", f.name));
                f.pos = 0;
            }
            if len == f.pos {
                continue;
            }
            if file.seek(SeekFrom::Start(f.pos)).is_err() {
                continue;
            }
            let mut wrote_header = false;
            loop {
                let n = file.read(&mut buf).unwrap_or(0);
                if n == 0 {
                    break;
                }
                if show && !wrote_header && last_shown != i {
                    c.out.s(&format!("\n==> {} <==\n", f.name));
                    last_shown = i;
                    wrote_header = true;
                }
                f.pos += n as u64;
                c.out.bytes(&buf[..n]);
            }
        }
    }
}

fn reopen_if_replaced(c: &mut Ctx, f: &mut Follow) {
    let now = File::open(&f.name).ok();
    let now_id = now.as_ref().and_then(file_id);
    match (&f.file, now) {
        (Some(_), None) => {
            c.error(format_args!(
                "'{}' has become inaccessible: No such file or directory",
                f.name
            ));
            f.file = None;
            f.id = None;
        }
        (None, Some(n)) => {
            c.error(format_args!(
                "'{}' has appeared;  following new file",
                f.name
            ));
            f.file = Some(n);
            f.id = now_id;
            f.pos = 0;
        }
        (Some(_), Some(n)) if now_id != f.id => {
            c.error(format_args!(
                "'{}' has been replaced;  following new file",
                f.name
            ));
            f.file = Some(n);
            f.id = now_id;
            f.pos = 0;
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts() {
        assert_eq!(parse_count("5"), Some((5, None)));
        assert_eq!(parse_count("+3"), Some((3, Some('+'))));
        assert_eq!(parse_count("-2K"), Some((2048, Some('-'))));
        assert_eq!(parse_count("1kB"), Some((1000, None)));
        assert_eq!(parse_count("x"), None);
        assert_eq!(parse_count("5q"), None);
    }

    #[test]
    fn last_lines_offsets() {
        let data = b"a\nbb\nccc\n".to_vec();
        let s = data.len() as u64;
        let at = |n| start_of_last_lines(&mut Cursor::new(&data), s, n).unwrap();
        assert_eq!(at(1), 5);
        assert_eq!(at(2), 2);
        assert_eq!(at(9), 0);
        let no_nl = b"a\nbb".to_vec();
        assert_eq!(
            start_of_last_lines(&mut Cursor::new(&no_nl), 4, 1).unwrap(),
            2
        );
        assert_eq!(skip_lines(&data, 2), 5);
    }

    #[test]
    fn obsolete_form() {
        let mut a = vec!["-5".to_string(), "f".to_string()];
        obsolete(&mut a);
        assert_eq!(a, ["-n", "5", "f"]);
    }
}
