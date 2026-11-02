//! `cat` with `-n -b -s -E -T -v -A -e -t -u`.

use crate::ctx::Ctx;
use crate::fsx;
use crate::opts::{self, flag, Opt};
use std::io::{self, Read};

const OPTS: &[Opt] = &[
    flag('A', "show-all"),
    flag('b', "number-nonblank"),
    flag('e', ""),
    flag('E', "show-ends"),
    flag('n', "number"),
    flag('s', "squeeze-blank"),
    flag('t', ""),
    flag('T', "show-tabs"),
    flag('u', ""),
    flag('v', "show-nonprinting"),
];

#[derive(Default)]
struct Fmt {
    number: bool,
    number_nonblank: bool,
    squeeze: bool,
    ends: bool,
    tabs: bool,
    nonprinting: bool,
}

impl Fmt {
    fn plain(&self) -> bool {
        !(self.number
            || self.number_nonblank
            || self.squeeze
            || self.ends
            || self.tabs
            || self.nonprinting)
    }
}

/// Line state that continues across files.
struct State {
    line_no: u64,
    at_start: bool,
    /// Previous line was empty (for `-s`).
    prev_blank: bool,
    /// A `\r` was seen under `-E` and waits to learn whether `\n` follows (shown as `^M`).
    pending_cr: bool,
}

pub fn run(c: &mut Ctx, args: Vec<String>) -> i32 {
    let p = match opts::parse(OPTS, &args, true) {
        Ok(p) => p,
        Err(e) => return c.usage(e, 1),
    };
    let mut f = Fmt::default();
    for (id, _) in &p.opts {
        match id {
            'A' => (f.nonprinting, f.ends, f.tabs) = (true, true, true),
            'e' => (f.nonprinting, f.ends) = (true, true),
            't' => (f.nonprinting, f.tabs) = (true, true),
            'b' => f.number_nonblank = true,
            'n' => f.number = true,
            's' => f.squeeze = true,
            'E' => f.ends = true,
            'T' => f.tabs = true,
            'v' => f.nonprinting = true,
            _ => {}
        }
    }
    if f.number_nonblank {
        f.number = false;
    }
    let mut files = p.operand_strings();
    if files.is_empty() {
        files.push("-".into());
    }
    let mut st = State {
        line_no: 0,
        at_start: true,
        prev_blank: false,
        pending_cr: false,
    };
    let mut status = 0;
    for name in &files {
        if let Err(e) = cat_one(c, name, &f, &mut st) {
            c.plain_error(if name == "-" { "-" } else { name }, &e);
            status = 1;
        }
    }
    status
}

fn cat_one(c: &mut Ctx, name: &str, f: &Fmt, st: &mut State) -> io::Result<()> {
    let mut reader: Box<dyn Read> = if name == "-" {
        Box::new(io::stdin())
    } else {
        Box::new(fsx::open(name)?)
    };
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            if st.pending_cr {
                st.pending_cr = false;
                c.out.bytes(b"\r");
            }
            return Ok(());
        }
        if f.plain() {
            c.out.bytes(&buf[..n]);
        } else {
            format_chunk(c, &buf[..n], f, st);
        }
    }
}

fn format_chunk(c: &mut Ctx, chunk: &[u8], f: &Fmt, st: &mut State) {
    let mut out = Vec::with_capacity(chunk.len() + 16);
    for &b in chunk {
        if st.pending_cr {
            st.pending_cr = false;
            out.extend_from_slice(if b == b'\n' { b"^M" } else { b"\r" });
        }
        if st.at_start {
            let blank = b == b'\n';
            if f.squeeze && blank && st.prev_blank {
                continue;
            }
            if f.number || (f.number_nonblank && !blank) {
                st.line_no += 1;
                out.extend_from_slice(format!("{:6}\t", st.line_no).as_bytes());
            }
            st.prev_blank = blank;
            st.at_start = false;
        }
        if b == b'\n' {
            if f.ends {
                out.push(b'$');
            }
            out.push(b'\n');
            st.at_start = true;
        } else if b == b'\r' && f.ends {
            st.pending_cr = true;
        } else if b == b'\t' {
            if f.tabs {
                out.extend_from_slice(b"^I");
            } else {
                out.push(b'\t');
            }
        } else if f.nonprinting {
            push_visible(&mut out, b);
        } else {
            out.push(b);
        }
    }
    c.out.bytes(&out);
}

/// `cat -v` notation: `^X` for controls, `^?` for DEL, `M-` prefix for bytes >= 128.
fn push_visible(out: &mut Vec<u8>, mut b: u8) {
    if b >= 128 {
        out.extend_from_slice(b"M-");
        b -= 128;
    }
    match b {
        0..=31 => {
            out.push(b'^');
            out.push(b + 64);
        }
        127 => out.extend_from_slice(b"^?"),
        _ => out.push(b),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_notation() {
        let mut v = Vec::new();
        for b in [1u8, 127, 200, b'a', 0x8a] {
            push_visible(&mut v, b);
        }
        assert_eq!(String::from_utf8(v).unwrap(), "^A^?M-HaM-^J");
    }
}
