//! `wc` with `-l -w -m -c -L`. Column widths follow GNU: the number of digits of the summed
//! sizes of the regular-file inputs, 7 when an input is not a regular file, none at all for a
//! single count of a single input.

use crate::ctx::Ctx;
use crate::fsx;
use crate::opts::{self, flag, Opt};
use std::io::{self, Read};

const OPTS: &[Opt] = &[
    flag('l', "lines"),
    flag('w', "words"),
    flag('m', "chars"),
    flag('c', "bytes"),
    flag('L', "max-line-length"),
];

#[derive(Default, Clone, Copy)]
struct Counts {
    lines: u64,
    words: u64,
    chars: u64,
    bytes: u64,
    max_line: u64,
}

impl Counts {
    fn add(&mut self, o: &Counts) {
        self.lines += o.lines;
        self.words += o.words;
        self.chars += o.chars;
        self.bytes += o.bytes;
        self.max_line = self.max_line.max(o.max_line);
    }
}

/// Which columns to print, in output order.
struct Cols {
    lines: bool,
    words: bool,
    chars: bool,
    bytes: bool,
    max_line: bool,
}

impl Cols {
    fn count(&self) -> usize {
        [
            self.lines,
            self.words,
            self.chars,
            self.bytes,
            self.max_line,
        ]
        .iter()
        .filter(|&&b| b)
        .count()
    }
}

fn count_stream(r: &mut dyn Read) -> io::Result<Counts> {
    let mut c = Counts::default();
    let mut buf = vec![0u8; 1 << 16];
    let (mut in_word, mut pos) = (false, 0u64);
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        c.bytes += n as u64;
        for &b in &buf[..n] {
            if b & 0xC0 != 0x80 {
                c.chars += 1;
            }
            let space = matches!(b, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r');
            if space {
                in_word = false;
            } else if !in_word {
                in_word = true;
                c.words += 1;
            }
            match b {
                b'\n' => {
                    c.lines += 1;
                    c.max_line = c.max_line.max(pos);
                    pos = 0;
                }
                b'\r' | 0x0c => {
                    c.max_line = c.max_line.max(pos);
                    pos = 0;
                }
                b'\t' => pos = (pos / 8 + 1) * 8,
                b if b & 0xC0 == 0x80 => {}
                b if b >= 0x20 && b != 0x7f => pos += 1,
                _ => {}
            }
        }
    }
    c.max_line = c.max_line.max(pos);
    Ok(c)
}

fn digits(mut n: u64) -> usize {
    let mut w = 1;
    while n >= 10 {
        n /= 10;
        w += 1;
    }
    w
}

fn width_for(files: &[String]) -> usize {
    let (mut total, mut min) = (0u64, 1usize);
    for f in files {
        let info = if f == "-" {
            stdin_info()
        } else {
            fsx::stat(f).ok()
        };
        match info {
            Some(i) if i.is_file() => total += i.size,
            Some(_) => min = 7,
            None => {}
        }
    }
    digits(total).max(min)
}

#[cfg(unix)]
fn stdin_info() -> Option<fsx::Info> {
    fsx::stat("/dev/stdin").ok()
}

#[cfg(not(unix))]
fn stdin_info() -> Option<fsx::Info> {
    None
}

pub fn run(c: &mut Ctx, args: Vec<String>) -> i32 {
    let p = match opts::parse(OPTS, &args, true) {
        Ok(p) => p,
        Err(e) => return c.usage(e, 1),
    };
    let any = ['l', 'w', 'm', 'c', 'L'].iter().any(|&o| p.has(o));
    let cols = Cols {
        lines: p.has('l') || !any,
        words: p.has('w') || !any,
        chars: p.has('m'),
        bytes: p.has('c') || !any,
        max_line: p.has('L'),
    };
    let mut files = p.operand_strings();
    let explicit = !files.is_empty();
    if !explicit {
        files.push("-".into());
    }
    let width = if files.len() == 1 && cols.count() == 1 {
        0
    } else {
        width_for(&files)
    };
    let mut total = Counts::default();
    let mut status = 0;
    for name in &files {
        let res = if name == "-" {
            count_stream(&mut io::stdin())
        } else {
            fsx::open(name).and_then(|mut f| count_stream(&mut f))
        };
        let counts = match res {
            Ok(k) => k,
            Err(e) => {
                c.plain_error(name, &e);
                status = 1;
                if e.kind() != io::ErrorKind::IsADirectory {
                    continue;
                }
                Counts::default()
            }
        };
        total.add(&counts);
        print_line(c, &counts, &cols, width, explicit.then_some(name.as_str()));
    }
    if files.len() > 1 {
        print_line(c, &total, &cols, width, Some("total"));
    }
    status
}

fn print_line(c: &mut Ctx, k: &Counts, cols: &Cols, width: usize, name: Option<&str>) {
    let mut parts = Vec::new();
    for (on, v) in [
        (cols.lines, k.lines),
        (cols.words, k.words),
        (cols.chars, k.chars),
        (cols.bytes, k.bytes),
        (cols.max_line, k.max_line),
    ] {
        if on {
            parts.push(format!("{v:>width$}"));
        }
    }
    let mut line = parts.join(" ");
    if let Some(n) = name {
        line.push(' ');
        line.push_str(n);
    }
    line.push('\n');
    c.out.s(&line);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counting() {
        let k = count_stream(&mut &b"ab cd\n\tx\r\n"[..]).unwrap();
        assert_eq!((k.lines, k.words, k.bytes, k.chars), (2, 3, 10, 10));
        assert_eq!(k.max_line, 9);
        assert_eq!(digits(0), 1);
        assert_eq!(digits(12345), 5);
    }
}
