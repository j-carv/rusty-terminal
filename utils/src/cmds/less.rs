//! `less`: a small native pager. Alternate screen; arrows, PgUp/PgDn, space, `b`, `d`, `u`, `j`,
//! `k`, Enter, `g`/`G`, Home/End, `/` and `?` searches with `n`/`N`, `q`. Options `-N` (line
//! numbers), `-S` (chop long lines), `-i` (ignore case in searches), `-F` (quit when the text fits
//! one screen), `-R`/`-X`/`-e`/`-E`/`-s` are accepted. Keys come from the console (`CONIN$`) or
//! `/dev/tty`, so the text can arrive on a pipe. When stdout is not a terminal `less` is `cat`.
//!
//! The paging logic (`Pager`) is pure: it takes keys and renders a string, which is what the unit
//! tests drive. Colours (`ESC[...m`) in the text pass through and count as zero width.

use crate::ctx::Ctx;
use crate::fsx;
use crate::opts::{self, flag, Opt};
use std::io::{self, Write};

const SPEC: &[Opt] = &[
    flag('N', "LINE-NUMBERS"),
    flag('S', "chop-long-lines"),
    flag('i', "ignore-case"),
    flag('I', "IGNORE-CASE"),
    flag('F', "quit-if-one-screen"),
    flag('R', "RAW-CONTROL-CHARS"),
    flag('X', "no-init"),
    flag('e', "quit-at-eof"),
    flag('E', "QUIT-AT-EOF"),
    flag('s', "squeeze-blank-lines"),
    flag('r', "raw-control-chars"),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Char(char),
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
    Enter,
    Backspace,
    Esc,
}

/// Decodes the bytes of one read into keys (VT sequences for the special keys).
pub fn parse_keys(bytes: &[u8]) -> Vec<Key> {
    let mut keys = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == 0x1b {
            let rest = &bytes[i + 1..];
            let (key, used) = match rest {
                [b'[', b'A', ..] | [b'O', b'A', ..] => (Key::Up, 2),
                [b'[', b'B', ..] | [b'O', b'B', ..] => (Key::Down, 2),
                [b'[', b'5', b'~', ..] => (Key::PageUp, 3),
                [b'[', b'6', b'~', ..] => (Key::PageDown, 3),
                [b'[', b'H', ..] | [b'O', b'H', ..] => (Key::Home, 2),
                [b'[', b'F', ..] | [b'O', b'F', ..] => (Key::End, 2),
                [b'[', b'1', b'~', ..] | [b'[', b'7', b'~', ..] => (Key::Home, 3),
                [b'[', b'4', b'~', ..] | [b'[', b'8', b'~', ..] => (Key::End, 3),
                [b'[', ..] | [b'O', ..] => {
                    // An unknown sequence: skip it up to its final byte.
                    let n = rest
                        .iter()
                        .skip(1)
                        .position(|c| (0x40..=0x7e).contains(c))
                        .map_or(rest.len(), |p| p + 2);
                    i += 1 + n;
                    continue;
                }
                _ => (Key::Esc, 0),
            };
            keys.push(key);
            i += 1 + used;
            continue;
        }
        let key = match b {
            b'\r' | b'\n' => Key::Enter,
            0x7f | 0x08 => Key::Backspace,
            _ => {
                let len = match b {
                    0xC0..=0xDF => 2,
                    0xE0..=0xEF => 3,
                    0xF0..=0xF7 => 4,
                    _ => 1,
                };
                let end = (i + len).min(bytes.len());
                let ch = std::str::from_utf8(&bytes[i..end])
                    .ok()
                    .and_then(|s| s.chars().next())
                    .unwrap_or('?');
                i = end;
                keys.push(Key::Char(ch));
                continue;
            }
        };
        keys.push(key);
        i += 1;
    }
    keys
}

/// Splits a line into display rows of at most `width` columns (escape sequences have no width).
fn wrap_line(line: &str, width: usize) -> Vec<String> {
    let mut rows = Vec::new();
    let (mut cur, mut w) = (String::new(), 0);
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.peek() == Some(&'[') {
            cur.push(c);
            cur.extend(chars.next());
            for n in chars.by_ref() {
                cur.push(n);
                if ('@'..='~').contains(&n) {
                    break;
                }
            }
            continue;
        }
        let cw = if c == '\t' {
            8 - w % 8
        } else {
            fsx::char_width(c)
        };
        if w + cw > width && w > 0 {
            rows.push(std::mem::take(&mut cur));
            w = 0;
        }
        if c == '\t' {
            cur.extend(std::iter::repeat_n(' ', cw));
        } else {
            cur.push(c);
        }
        w += cw;
    }
    rows.push(cur);
    rows
}

/// Text without escape sequences (for searching).
fn plain(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\x1b' && it.peek() == Some(&'[') {
            it.next();
            for n in it.by_ref() {
                if ('@'..='~').contains(&n) {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

pub struct Pager {
    lines: Vec<String>,
    rows: Vec<(usize, String)>,
    top: usize,
    height: usize,
    width: usize,
    chop: bool,
    numbers: bool,
    icase: bool,
    title: String,
    search: Option<(String, bool)>,
    prompt: Option<(char, String)>,
    message: String,
}

impl Pager {
    pub fn new(
        text: &str,
        title: &str,
        width: usize,
        height: usize,
        chop: bool,
        numbers: bool,
        icase: bool,
    ) -> Pager {
        let mut p = Pager {
            lines: text
                .split('\n')
                .map(|l| l.strip_suffix('\r').unwrap_or(l).to_string())
                .collect(),
            rows: Vec::new(),
            top: 0,
            height: height.saturating_sub(1).max(1),
            width: width.max(1),
            chop,
            numbers,
            icase,
            title: title.to_string(),
            search: None,
            prompt: None,
            message: String::new(),
        };
        if text.ends_with('\n') {
            p.lines.pop();
        }
        p.layout();
        p
    }

    fn num_width(&self) -> usize {
        if self.numbers {
            self.lines.len().to_string().len() + 1
        } else {
            0
        }
    }

    fn layout(&mut self) {
        let avail = self.width.saturating_sub(self.num_width()).max(1);
        self.rows.clear();
        for (n, l) in self.lines.iter().enumerate() {
            if self.chop {
                let first = wrap_line(l, avail).into_iter().next().unwrap_or_default();
                self.rows.push((n, first));
            } else {
                for r in wrap_line(l, avail) {
                    self.rows.push((n, r));
                }
            }
        }
        self.top = self.top.min(self.max_top());
    }

    /// Terminal size changed.
    pub fn resize(&mut self, width: usize, height: usize) {
        let first_line = self.rows.get(self.top).map_or(0, |r| r.0);
        self.width = width.max(1);
        self.height = height.saturating_sub(1).max(1);
        self.layout();
        self.top = self
            .rows
            .iter()
            .position(|r| r.0 == first_line)
            .unwrap_or(0)
            .min(self.max_top());
    }

    fn max_top(&self) -> usize {
        self.rows.len().saturating_sub(self.height)
    }

    pub fn fits_one_screen(&self) -> bool {
        self.rows.len() <= self.height
    }

    fn scroll(&mut self, delta: isize) {
        let t = self.top as isize + delta;
        self.top = t.clamp(0, self.max_top() as isize) as usize;
    }

    fn at_end(&self) -> bool {
        self.top >= self.max_top()
    }

    fn find(&mut self, term: &str, forward: bool, from_row: usize) -> bool {
        let needle = if self.icase {
            term.to_lowercase()
        } else {
            term.to_string()
        };
        let hit = |row: &(usize, String)| {
            let t = plain(&row.1);
            (if self.icase { t.to_lowercase() } else { t }).contains(&needle)
        };
        let n = self.rows.len();
        let found = if forward {
            (from_row..n).find(|&i| hit(&self.rows[i]))
        } else {
            (0..from_row.min(n)).rev().find(|&i| hit(&self.rows[i]))
        };
        match found {
            Some(i) => {
                self.top = i.min(self.max_top());
                self.message.clear();
                true
            }
            None => {
                self.message = "Pattern not found".into();
                false
            }
        }
    }

    /// Applies one key; returns true when the pager should exit.
    pub fn key(&mut self, k: Key) -> bool {
        if let Some((kind, text)) = self.prompt.as_mut() {
            match k {
                Key::Enter => {
                    let (kind, text) = (*kind, std::mem::take(text));
                    self.prompt = None;
                    if !text.is_empty() {
                        self.search = Some((text, kind == '/'));
                    }
                    if let Some((t, fwd)) = self.search.clone() {
                        let from = if fwd { self.top + 1 } else { self.top };
                        self.find(&t, fwd, from);
                    }
                }
                Key::Esc => self.prompt = None,
                Key::Backspace => {
                    if text.pop().is_none() {
                        self.prompt = None;
                    }
                }
                Key::Char(c) => text.push(c),
                _ => {}
            }
            return false;
        }
        self.message.clear();
        let page = self.height as isize;
        match k {
            Key::Char('q' | 'Q') | Key::Esc => return true,
            Key::Char(' ' | 'f') | Key::PageDown => self.scroll(page),
            Key::Char('b') | Key::PageUp => self.scroll(-page),
            Key::Char('d') => self.scroll(page / 2),
            Key::Char('u') => self.scroll(-(page / 2)),
            Key::Char('j' | 'e') | Key::Down | Key::Enter => self.scroll(1),
            Key::Char('k' | 'y') | Key::Up => self.scroll(-1),
            Key::Char('g' | '<') | Key::Home => self.top = 0,
            Key::Char('G' | '>') | Key::End => self.top = self.max_top(),
            Key::Char(c @ ('/' | '?')) => self.prompt = Some((c, String::new())),
            Key::Char('n') => {
                if let Some((t, fwd)) = self.search.clone() {
                    let from = if fwd { self.top + 1 } else { self.top };
                    self.find(&t, fwd, from);
                }
            }
            Key::Char('N') => {
                if let Some((t, fwd)) = self.search.clone() {
                    let from = if fwd { self.top } else { self.top + 1 };
                    self.find(&t, !fwd, from);
                }
            }
            _ => {}
        }
        false
    }

    /// The whole screen as a string (cursor home, rows, status line), `\r\n` separated.
    pub fn render(&self) -> String {
        let mut out = String::from("\x1b[H");
        let nw = self.num_width();
        for i in 0..self.height {
            match self.rows.get(self.top + i) {
                Some((n, text)) => {
                    let first_row_of_line =
                        self.top + i == 0 || self.rows[self.top + i - 1].0 != *n;
                    if self.numbers {
                        if first_row_of_line {
                            out.push_str(&format!("{:>w$} ", n + 1, w = nw - 1));
                        } else {
                            out.push_str(&" ".repeat(nw));
                        }
                    }
                    out.push_str(text);
                    out.push_str("\x1b[0m");
                }
                None => out.push('~'),
            }
            out.push_str("\x1b[K\r\n");
        }
        out.push_str("\x1b[7m");
        let status = match &self.prompt {
            Some((k, t)) => format!("{k}{t}"),
            None if !self.message.is_empty() => self.message.clone(),
            None if self.at_end() => "(END)".to_string(),
            None => {
                let pct = if self.rows.is_empty() {
                    100
                } else {
                    ((self.top + self.height).min(self.rows.len()) * 100) / self.rows.len()
                };
                format!("{} {pct}%", self.title)
            }
        };
        out.push_str(&status);
        out.push_str("\x1b[0m\x1b[K");
        out
    }
}

fn terminal_size() -> (usize, usize) {
    let env = |k: &str| {
        std::env::var(k)
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .filter(|&n| n > 0)
    };
    match crate::sys::term_size() {
        Some(s) => s,
        None => (env("COLUMNS").unwrap_or(80), env("LINES").unwrap_or(24)),
    }
}

pub fn run(c: &mut Ctx, args: Vec<String>) -> i32 {
    let p = match opts::parse(SPEC, &args, true) {
        Ok(p) => p,
        Err(e) => return c.usage(e, 1),
    };
    let files = p.operand_strings();
    let mut text = Vec::new();
    let status = 0;
    let list: Vec<String> = if files.is_empty() {
        vec!["-".into()]
    } else {
        files.clone()
    };
    for f in &list {
        match c.read_input(f) {
            Ok(mut d) => text.append(&mut d),
            // Like GNU less, the message goes to the screen (stdout), not to stderr.
            Err(e) => {
                let msg = format!("{f}: {}\n", fsx::err_text(&e));
                c.out.s(&msg);
            }
        }
    }
    let interactive = crate::color::stdout_is_tty();
    let (w, h) = terminal_size();
    let body = String::from_utf8_lossy(&text).into_owned();
    let title = if files.is_empty() {
        "(standard input)".to_string()
    } else {
        files.join(" ")
    };
    let mut pager = Pager::new(
        &body,
        &title,
        w,
        h,
        p.has('S'),
        p.has('N'),
        p.has('i') || p.has('I'),
    );
    if !interactive || (p.has('F') && pager.fits_one_screen()) {
        c.out.bytes(&text);
        return status;
    }
    let Some(mut keys) = crate::sys::open_keys() else {
        c.out.bytes(&text);
        return status;
    };
    crate::sys::enable_vt();
    c.out.s("\x1b[?1049h");
    c.out.sync();
    let mut buf = [0u8; 64];
    'ui: loop {
        let (w, h) = terminal_size();
        if (w, h.saturating_sub(1).max(1)) != (pager.width, pager.height) {
            pager.resize(w, h);
        }
        c.out.s(&pager.render());
        c.out.sync();
        let n = match keys.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        for k in parse_keys(&buf[..n]) {
            if pager.key(k) {
                break 'ui;
            }
        }
    }
    c.out.s("\x1b[?1049l");
    c.out.sync();
    let _ = io::stdout().flush();
    status
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pager(n: usize) -> Pager {
        let text: String = (1..=n).map(|i| format!("line {i}\n")).collect();
        Pager::new(&text, "t", 20, 6, false, false, false) // 5 text rows + status
    }

    fn rows_shown(p: &Pager) -> Vec<String> {
        p.render()
            .split("\r\n")
            .take(5)
            .map(|r| {
                r.trim_start_matches("\x1b[H")
                    .replace("\x1b[0m\x1b[K", "")
                    .replace("\x1b[K", "")
            })
            .collect()
    }

    #[test]
    fn key_decoding() {
        assert_eq!(parse_keys(b"q"), [Key::Char('q')]);
        assert_eq!(
            parse_keys(b"\x1b[A\x1b[B\x1b[5~\x1b[6~"),
            [Key::Up, Key::Down, Key::PageUp, Key::PageDown]
        );
        assert_eq!(
            parse_keys(b"\x1b[H\x1b[F\x1bOH"),
            [Key::Home, Key::End, Key::Home]
        );
        assert_eq!(
            parse_keys(b"\r/x\x7f"),
            [Key::Enter, Key::Char('/'), Key::Char('x'), Key::Backspace]
        );
        assert_eq!(parse_keys("\u{e9}".as_bytes()), [Key::Char('\u{e9}')]);
        assert_eq!(parse_keys(b"\x1b[12~z"), [Key::Char('z')]);
        assert_eq!(parse_keys(b"\x1b"), [Key::Esc]);
    }

    #[test]
    fn paging() {
        let mut p = pager(20);
        assert_eq!(
            rows_shown(&p),
            ["line 1", "line 2", "line 3", "line 4", "line 5"]
        );
        p.key(Key::Char(' '));
        assert_eq!(rows_shown(&p)[0], "line 6");
        p.key(Key::Char('b'));
        assert_eq!(rows_shown(&p)[0], "line 1");
        p.key(Key::Char('j'));
        p.key(Key::Down);
        assert_eq!(rows_shown(&p)[0], "line 3");
        p.key(Key::Up);
        assert_eq!(rows_shown(&p)[0], "line 2");
        p.key(Key::Char('G'));
        assert_eq!(rows_shown(&p)[4], "line 20");
        assert!(p.render().contains("(END)"));
        p.key(Key::PageDown);
        assert_eq!(rows_shown(&p)[4], "line 20");
        p.key(Key::Char('g'));
        assert_eq!(rows_shown(&p)[0], "line 1");
        p.key(Key::PageUp);
        assert_eq!(rows_shown(&p)[0], "line 1");
        assert!(p.key(Key::Char('q')));
    }

    #[test]
    fn searching() {
        let mut p = pager(30);
        for k in [Key::Char('/'), Key::Char('2'), Key::Char('2'), Key::Enter] {
            p.key(k);
        }
        assert_eq!(rows_shown(&p)[0], "line 22");
        p.key(Key::Char('n'));
        assert_eq!(p.message, "Pattern not found");
        p.key(Key::Char('N'));
        assert_eq!(rows_shown(&p)[0], "line 22");
        for k in [Key::Char('?'), Key::Char('1'), Key::Char('1'), Key::Enter] {
            p.key(k);
        }
        assert_eq!(rows_shown(&p)[0], "line 11");
        p.key(Key::Char('/'));
        p.key(Key::Esc);
        assert!(p.prompt.is_none());
    }

    #[test]
    fn wrapping_numbers_and_colours() {
        let p = Pager::new(
            "abcdefghij\n\x1b[31mred\x1b[0m\n",
            "t",
            6,
            5,
            false,
            false,
            false,
        );
        let r: Vec<&str> = p.rows.iter().map(|r| r.1.as_str()).collect();
        assert_eq!(r, ["abcdef", "ghij", "\x1b[31mred\x1b[0m"]);
        let chopped = Pager::new("abcdefghij\n", "t", 6, 5, true, false, false);
        assert_eq!(chopped.rows[0].1, "abcdef");
        let numbered = Pager::new("a\nb\n", "t", 20, 5, false, true, false);
        assert!(numbered.render().contains("1 a"));
        assert_eq!(plain("\x1b[1mhi\x1b[m"), "hi");
        assert!(Pager::new("short\n", "t", 20, 5, false, false, false).fits_one_screen());
    }

    #[test]
    fn resize_keeps_the_top_line() {
        let text: String = (1..=50)
            .map(|i| format!("a fairly long line number {i}\n"))
            .collect();
        let mut p = Pager::new(&text, "t", 40, 11, false, false, false);
        for _ in 0..4 {
            p.key(Key::Char(' '));
        }
        let before = p.rows[p.top].0;
        p.resize(15, 9);
        assert_eq!(p.rows[p.top].0, before);
    }
}
