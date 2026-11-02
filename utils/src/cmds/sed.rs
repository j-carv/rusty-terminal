//! `sed`: `-n -e -f -E -r -i[SUFFIX] -s -z` and the commands `s y d D p P n N g G h H x q Q a i c =
//! b t T : { }` with addresses (`N`, `$`, `/re/`, `\cREc`, `first~step`, `a,b`, `a,+N`, `a,~N`,
//! `0,/re/`, `!`). Regular expressions come from `crate::regex`; `\1`-`\9` in the replacement use
//! the budgeted backtracking matcher to recover the groups of the match.

use crate::ctx::Ctx;
use crate::fsx;
use crate::opts::{self, flag, long, optval, val, Arg, Opt};
use crate::regex::{Options, Regex, Syntax};
use std::fs;
use std::rc::Rc;

pub const SPEC: &[Opt] = &[
    flag('n', "quiet"),
    flag('n', "silent"),
    val('e', "expression"),
    val('f', "file"),
    flag('E', "regexp-extended"),
    flag('r', ""),
    optval('i', "in-place"),
    flag('s', "separate"),
    flag('z', "null-data"),
    long('\u{100}', "posix", Arg::No),
    long('\u{101}', "debug", Arg::No),
    flag('u', "unbuffered"),
    flag('l', ""),
];

#[derive(Clone)]
enum Addr {
    Line(usize),
    Last,
    /// `None` is the empty regex: the last one used.
    Re(Option<Rc<Regex>>),
    Step(usize, usize),
}

#[derive(Clone)]
enum End {
    Addr(Addr),
    Plus(usize),
    Multiple(usize),
}

#[derive(Clone)]
enum Piece {
    Lit(Vec<u8>),
    Group(usize),
    Case(char),
}

#[derive(Clone)]
struct Subst {
    re: Option<Rc<Regex>>,
    repl: Vec<Piece>,
    global: bool,
    print: bool,
    nth: usize,
    uses_groups: bool,
}

#[derive(Clone)]
enum Kind {
    Block(usize),
    EndBlock,
    Subst(Subst),
    Y(Vec<(char, char)>),
    Delete,
    DeleteFirst,
    Print,
    PrintFirst,
    Next,
    NextAppend,
    Get,
    GetAppend,
    Hold,
    HoldAppend,
    Exchange,
    Quit(i32),
    QuitSilent(i32),
    Append(Vec<u8>),
    Insert(Vec<u8>),
    Change(Vec<u8>),
    LineNumber,
    Branch(Option<usize>),
    BranchIf(Option<usize>),
    BranchIfNot(Option<usize>),
    Label,
}

#[derive(Clone)]
struct Command {
    a1: Option<Addr>,
    a2: Option<End>,
    negate: bool,
    kind: Kind,
    label: String,
}

struct Script {
    cmds: Vec<Command>,
}

// ------------------------------------------------------------------------------------ parsing

struct P<'a> {
    s: &'a [u8],
    i: usize,
    ere: bool,
    cmds: Vec<Command>,
    blocks: Vec<usize>,
}

fn is_blank(b: u8) -> bool {
    b == b' ' || b == b'\t'
}

impl P<'_> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    fn skip_blanks(&mut self) {
        while self.peek().is_some_and(is_blank) {
            self.i += 1;
        }
    }

    fn skip_separators(&mut self) {
        while self
            .peek()
            .is_some_and(|b| is_blank(b) || b == b'\n' || b == b';')
        {
            self.i += 1;
        }
    }

    fn number(&mut self) -> Option<usize> {
        let start = self.i;
        while self.peek().is_some_and(|b| b.is_ascii_digit()) {
            self.i += 1;
        }
        std::str::from_utf8(&self.s[start..self.i])
            .ok()?
            .parse()
            .ok()
    }

    /// Text up to an unescaped `delim`; `\delim` becomes `delim`, other escapes stay.
    fn delimited(&mut self, delim: u8, what: &str) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        loop {
            let Some(b) = self.peek() else {
                return Err(format!("unterminated {what}"));
            };
            self.i += 1;
            if b == delim {
                return Ok(out);
            }
            if b == b'\\' {
                let Some(n) = self.peek() else {
                    return Err(format!("unterminated {what}"));
                };
                self.i += 1;
                if n == delim && delim != b'\n' {
                    out.push(delim);
                } else if n == b'\n' {
                    out.push(b'\n');
                } else {
                    out.push(b'\\');
                    out.push(n);
                }
            } else {
                out.push(b);
            }
        }
    }

    fn regex(&mut self, pat: &[u8], icase: bool) -> Result<Option<Rc<Regex>>, String> {
        if pat.is_empty() {
            return Ok(None);
        }
        let text = sed_pattern(&String::from_utf8_lossy(pat));
        let o = Options {
            syntax: if self.ere {
                Syntax::Extended
            } else {
                Syntax::Basic
            },
            icase,
            ..Options::default()
        };
        Regex::new(&[text], &o).map(|r| Some(Rc::new(r)))
    }

    fn address(&mut self) -> Result<Option<Addr>, String> {
        match self.peek() {
            Some(b) if b.is_ascii_digit() => {
                let n = self.number().unwrap_or(0);
                if self.peek() == Some(b'~') {
                    self.i += 1;
                    let step = self.number().unwrap_or(0);
                    return Ok(Some(Addr::Step(n, step)));
                }
                Ok(Some(Addr::Line(n)))
            }
            Some(b'$') => {
                self.i += 1;
                Ok(Some(Addr::Last))
            }
            Some(b'/') | Some(b'\\') => {
                let delim = if self.peek() == Some(b'\\') {
                    self.i += 1;
                    self.peek().ok_or("unexpected `,'")?
                } else {
                    b'/'
                };
                self.i += 1;
                let pat = self.delimited(delim, "address regex")?;
                let mut icase = false;
                while let Some(f @ (b'I' | b'M')) = self.peek() {
                    icase |= f == b'I';
                    self.i += 1;
                }
                Ok(Some(Addr::Re(self.regex(&pat, icase)?)))
            }
            _ => Ok(None),
        }
    }

    fn parse(&mut self) -> Result<(), String> {
        loop {
            self.skip_separators();
            let Some(_) = self.peek() else {
                break;
            };
            if self.peek() == Some(b'#') {
                while self.peek().is_some_and(|b| b != b'\n') {
                    self.i += 1;
                }
                continue;
            }
            let a1 = self.address()?;
            let mut a2 = None;
            if a1.is_some() {
                self.skip_blanks();
                if self.peek() == Some(b',') {
                    self.i += 1;
                    self.skip_blanks();
                    a2 = Some(match self.peek() {
                        Some(b'+') => {
                            self.i += 1;
                            End::Plus(self.number().ok_or("expected number after +")?)
                        }
                        Some(b'~') => {
                            self.i += 1;
                            End::Multiple(self.number().ok_or("expected number after ~")?)
                        }
                        _ => End::Addr(self.address()?.ok_or("unexpected `,'")?),
                    });
                }
            }
            self.skip_blanks();
            let mut negate = false;
            while self.peek() == Some(b'!') {
                negate = true;
                self.i += 1;
                self.skip_blanks();
            }
            let Some(c) = self.peek() else {
                return Err("missing command".into());
            };
            self.i += 1;
            let mut label = String::new();
            let kind = match c {
                b'{' => {
                    self.blocks.push(self.cmds.len());
                    Kind::Block(0)
                }
                b'}' => {
                    let open = self.blocks.pop().ok_or("unexpected `}'")?;
                    let here = self.cmds.len();
                    self.cmds[open].kind = Kind::Block(here);
                    Kind::EndBlock
                }
                b's' => Kind::Subst(self.subst()?),
                b'y' => Kind::Y(self.translit()?),
                b'd' => Kind::Delete,
                b'D' => Kind::DeleteFirst,
                b'p' => Kind::Print,
                b'P' => Kind::PrintFirst,
                b'n' => Kind::Next,
                b'N' => Kind::NextAppend,
                b'g' => Kind::Get,
                b'G' => Kind::GetAppend,
                b'h' => Kind::Hold,
                b'H' => Kind::HoldAppend,
                b'x' => Kind::Exchange,
                b'=' => Kind::LineNumber,
                b'q' | b'Q' => {
                    self.skip_blanks();
                    let code = self.number().unwrap_or(0) as i32;
                    if c == b'q' {
                        Kind::Quit(code)
                    } else {
                        Kind::QuitSilent(code)
                    }
                }
                b'a' | b'i' | b'c' => {
                    let text = self.text()?;
                    match c {
                        b'a' => Kind::Append(text),
                        b'i' => Kind::Insert(text),
                        _ => Kind::Change(text),
                    }
                }
                b':' => {
                    label = self.label_name();
                    if label.is_empty() {
                        return Err("\":\" lacks a label".into());
                    }
                    Kind::Label
                }
                b'b' | b't' | b'T' => {
                    let name = self.label_name();
                    // The target is resolved after parsing; park the name in `label`.
                    label = name;
                    match c {
                        b'b' => Kind::Branch(None),
                        b't' => Kind::BranchIf(None),
                        _ => Kind::BranchIfNot(None),
                    }
                }
                other => return Err(format!("unknown command: `{}'", other as char)),
            };
            let is_block = matches!(kind, Kind::Block(_));
            self.cmds.push(Command {
                a1,
                a2,
                negate,
                kind,
                label,
            });
            self.skip_blanks();
            if is_block {
                continue;
            }
            match self.peek() {
                None | Some(b'\n') | Some(b';') | Some(b'}') | Some(b'#') => {}
                Some(_) if matches!(self.cmds.last().map(|c| &c.kind), Some(Kind::Label)) => {}
                Some(_) => {
                    let skip = matches!(
                        self.cmds.last().map(|c| &c.kind),
                        Some(
                            Kind::Subst(_)
                                | Kind::Y(_)
                                | Kind::Append(_)
                                | Kind::Insert(_)
                                | Kind::Change(_)
                        )
                    );
                    if !skip {
                        return Err("extra characters after command".into());
                    }
                }
            }
            if self.peek() == Some(b'#') {
                while self.peek().is_some_and(|b| b != b'\n') {
                    self.i += 1;
                }
            }
        }
        if !self.blocks.is_empty() {
            return Err("unmatched `{'".into());
        }
        Ok(())
    }

    fn label_name(&mut self) -> String {
        self.skip_blanks();
        let start = self.i;
        while self
            .peek()
            .is_some_and(|b| b != b'\n' && b != b';' && b != b'}')
        {
            self.i += 1;
        }
        String::from_utf8_lossy(&self.s[start..self.i])
            .trim()
            .to_string()
    }

    /// Text of `a`, `i` and `c`: after `\` and a newline, or the rest of the line.
    fn text(&mut self) -> Result<Vec<u8>, String> {
        self.skip_blanks();
        if self.peek() == Some(b'\\') {
            self.i += 1;
            self.skip_blanks();
            if self.peek() == Some(b'\n') {
                self.i += 1;
            }
        }
        let mut out = Vec::new();
        while let Some(b) = self.peek() {
            self.i += 1;
            match b {
                b'\\' => match self.peek() {
                    Some(n) => {
                        self.i += 1;
                        out.push(n);
                    }
                    None => break,
                },
                b'\n' => break,
                _ => out.push(b),
            }
        }
        if out.is_empty() {
            return Err("expected \\ after `a', `c' or `i'".into());
        }
        out.push(b'\n');
        Ok(out)
    }

    fn subst(&mut self) -> Result<Subst, String> {
        let delim = self.peek().ok_or("unterminated `s' command")?;
        self.i += 1;
        let pat = self.delimited(delim, "`s' command")?;
        let repl = self.delimited(delim, "`s' command")?;
        let (mut global, mut print, mut icase, mut nth) = (false, false, false, 0usize);
        loop {
            match self.peek() {
                Some(b'g') => global = true,
                Some(b'p') => print = true,
                Some(b'i' | b'I') => icase = true,
                Some(b'm' | b'M' | b'e') => {}
                Some(b) if b.is_ascii_digit() => {
                    nth = self
                        .number()
                        .ok_or("number option to `s' command may not be zero")?;
                    if nth == 0 {
                        return Err("number option to `s' command may not be zero".into());
                    }
                    continue;
                }
                _ => break,
            }
            self.i += 1;
        }
        let pieces = parse_replacement(&repl);
        let uses_groups = pieces
            .iter()
            .any(|p| matches!(p, Piece::Group(n) if *n > 0));
        Ok(Subst {
            re: self.regex(&pat, icase)?,
            repl: pieces,
            global,
            print,
            nth: nth.max(1),
            uses_groups,
        })
    }

    fn translit(&mut self) -> Result<Vec<(char, char)>, String> {
        let delim = self.peek().ok_or("unterminated `y' command")?;
        self.i += 1;
        let a = self.delimited(delim, "`y' command")?;
        let b = self.delimited(delim, "`y' command")?;
        let unescape = |v: Vec<u8>| -> Vec<char> {
            let s = String::from_utf8_lossy(&v).into_owned();
            let mut out = Vec::new();
            let mut it = s.chars();
            while let Some(c) = it.next() {
                if c == '\\' {
                    match it.next() {
                        Some('n') => out.push('\n'),
                        Some('t') => out.push('\t'),
                        Some('\\') => out.push('\\'),
                        Some(o) => out.push(o),
                        None => out.push('\\'),
                    }
                } else {
                    out.push(c);
                }
            }
            out
        };
        let (from, to) = (unescape(a), unescape(b));
        if from.len() != to.len() {
            return Err("strings for `y' command are different lengths".into());
        }
        Ok(from.into_iter().zip(to).collect())
    }
}

/// `\n` and `\t` in a pattern mean newline and tab (GNU extension).
fn sed_pattern(p: &str) -> String {
    let mut out = String::new();
    let mut it = p.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.peek() {
                Some('n') => {
                    it.next();
                    out.push('\n');
                }
                Some('t') => {
                    it.next();
                    out.push('\t');
                }
                Some(&n) => {
                    it.next();
                    out.push('\\');
                    out.push(n);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn parse_replacement(r: &[u8]) -> Vec<Piece> {
    let s = String::from_utf8_lossy(r).into_owned();
    let mut out: Vec<Piece> = Vec::new();
    let mut lit = String::new();
    let flush = |lit: &mut String, out: &mut Vec<Piece>| {
        if !lit.is_empty() {
            out.push(Piece::Lit(std::mem::take(lit).into_bytes()));
        }
    };
    let mut it = s.chars();
    while let Some(c) = it.next() {
        match c {
            '&' => {
                flush(&mut lit, &mut out);
                out.push(Piece::Group(0));
            }
            '\\' => match it.next() {
                Some(d @ '0'..='9') => {
                    flush(&mut lit, &mut out);
                    out.push(Piece::Group(d as usize - '0' as usize));
                }
                Some('n') => lit.push('\n'),
                Some('t') => lit.push('\t'),
                Some(k @ ('U' | 'L' | 'E' | 'u' | 'l')) => {
                    flush(&mut lit, &mut out);
                    out.push(Piece::Case(k));
                }
                Some('\n') => lit.push('\n'),
                Some(o) => lit.push(o),
                None => lit.push('\\'),
            },
            c => lit.push(c),
        }
    }
    flush(&mut lit, &mut out);
    out
}

fn compile(parts: &[(String, bool)], ere: bool) -> Result<Script, String> {
    let mut all: Vec<u8> = Vec::new();
    for (i, (p, _)) in parts.iter().enumerate() {
        if i > 0 {
            all.push(b'\n');
        }
        all.extend_from_slice(p.as_bytes());
    }
    let mut ps = P {
        s: &all,
        i: 0,
        ere,
        cmds: Vec::new(),
        blocks: Vec::new(),
    };
    ps.parse()?;
    let mut cmds = ps.cmds;
    // Resolve branch targets (`None` after the last command means "end of script").
    let labels: Vec<(String, usize)> = cmds
        .iter()
        .enumerate()
        .filter(|(_, c)| matches!(c.kind, Kind::Label))
        .map(|(i, c)| (c.label.clone(), i))
        .collect();
    for c in cmds.iter_mut() {
        if let Kind::Branch(t) | Kind::BranchIf(t) | Kind::BranchIfNot(t) = &mut c.kind {
            *t = if c.label.is_empty() {
                None
            } else {
                Some(
                    labels
                        .iter()
                        .find(|(n, _)| *n == c.label)
                        .map(|(_, i)| *i)
                        .ok_or_else(|| format!("!can't find label for jump to `{}'", c.label))?,
                )
            };
        }
    }
    Ok(Script { cmds })
}

// ----------------------------------------------------------------------------------- execution

struct Input {
    /// Lines of the current stream with their terminators.
    lines: Vec<Vec<u8>>,
    pos: usize,
}

struct State<'a> {
    script: &'a Script,
    quiet: bool,
    sep: u8,
    out: Vec<u8>,
    pattern: Vec<u8>,
    hold: Vec<u8>,
    line_no: usize,
    ranges: Vec<RangeState>,
    last_re: Option<Rc<Regex>>,
    appended: Vec<Vec<u8>>,
    subst_done: bool,
    quit: Option<i32>,
    /// The last line read had no terminator.
    no_newline: bool,
    /// The last output line was written without its terminator.
    missing_nl: bool,
}

#[derive(Clone, Default)]
struct RangeState {
    active: bool,
    end_line: usize,
}

fn lines_of(data: &[u8], sep: u8) -> Vec<Vec<u8>> {
    let mut v = Vec::new();
    let mut start = 0;
    for (i, &b) in data.iter().enumerate() {
        if b == sep {
            v.push(data[start..=i].to_vec());
            start = i + 1;
        }
    }
    if start < data.len() {
        v.push(data[start..].to_vec());
    }
    v
}

impl State<'_> {
    fn is_last(&self, input: &Input) -> bool {
        input.pos >= input.lines.len()
    }

    fn regex_of(&mut self, r: &Option<Rc<Regex>>) -> Option<Rc<Regex>> {
        match r {
            Some(re) => {
                self.last_re = Some(re.clone());
                Some(re.clone())
            }
            None => self.last_re.clone(),
        }
    }

    fn addr_matches(&mut self, a: &Addr, input: &Input) -> bool {
        match a {
            Addr::Line(n) => self.line_no == *n,
            Addr::Last => self.is_last(input),
            Addr::Step(first, step) => {
                if *step == 0 {
                    self.line_no == *first
                } else {
                    self.line_no >= *first && (self.line_no - first).is_multiple_of(*step)
                }
            }
            Addr::Re(r) => match self.regex_of(r) {
                Some(re) => re.matcher().is_match(&self.pattern),
                None => false,
            },
        }
    }

    fn selected(&mut self, idx: usize, input: &Input) -> bool {
        let cmd = &self.script.cmds[idx];
        let (a1, a2, negate) = (cmd.a1.clone(), cmd.a2.clone(), cmd.negate);
        let hit = match (&a1, &a2) {
            (None, _) => true,
            (Some(a), None) => self.addr_matches(a, input),
            (Some(a), Some(end)) => self.range_matches(idx, a, end, input),
        };
        hit != negate
    }

    fn range_matches(&mut self, idx: usize, a: &Addr, end: &End, input: &Input) -> bool {
        if self.ranges[idx].active {
            let finished = match end {
                End::Addr(Addr::Line(n)) => self.line_no >= *n,
                End::Addr(e) => self.addr_matches(e, input),
                End::Plus(_) | End::Multiple(_) => self.line_no >= self.ranges[idx].end_line,
            };
            if finished {
                self.ranges[idx].active = false;
            }
            return true;
        }
        // `0,/re/`: the range is already open before the first line.
        let zero_start = matches!(a, Addr::Line(0))
            && self.line_no == 1
            && matches!(end, End::Addr(Addr::Re(_)));
        if !(zero_start || self.addr_matches(a, input)) {
            return false;
        }
        let line = self.line_no;
        match end {
            End::Addr(Addr::Line(n)) => self.ranges[idx].active = *n > line,
            End::Addr(Addr::Last) => self.ranges[idx].active = !self.is_last(input),
            End::Addr(Addr::Re(_)) => {
                self.ranges[idx].active = !(zero_start && self.addr_matches_end(end, input));
            }
            End::Addr(Addr::Step(..)) => self.ranges[idx].active = true,
            End::Plus(n) => {
                self.ranges[idx].end_line = line + n;
                self.ranges[idx].active = *n > 0;
            }
            End::Multiple(n) => {
                let end_line = if *n == 0 { line } else { line + n - line % n };
                self.ranges[idx].end_line = end_line;
                self.ranges[idx].active = end_line > line;
            }
        }
        true
    }

    fn addr_matches_end(&mut self, end: &End, input: &Input) -> bool {
        match end {
            End::Addr(a) => {
                let a = a.clone();
                self.addr_matches(&a, input)
            }
            _ => false,
        }
    }

    /// Appends output, first completing a previous line that was written without its terminator.
    fn put(&mut self, data: &[u8]) {
        if self.missing_nl {
            self.out.push(self.sep);
            self.missing_nl = false;
        }
        self.out.extend_from_slice(data);
    }

    fn emit(&mut self, data: &[u8], newline: bool) {
        self.put(data);
        if newline {
            self.out.push(self.sep);
        } else {
            self.missing_nl = true;
        }
    }

    /// The pattern space as output (with a terminator unless the input lacked one).
    fn print_pattern(&mut self, last_line: bool) {
        let p = std::mem::take(&mut self.pattern);
        self.emit(&p, !(last_line && self.no_newline));
        self.pattern = p;
    }

    fn flush_appended(&mut self) {
        let items = std::mem::take(&mut self.appended);
        for a in items {
            self.put(&a);
        }
    }

    fn read_line(&mut self, input: &mut Input) -> bool {
        let Some(l) = input.lines.get(input.pos) else {
            return false;
        };
        let mut line = l.clone();
        input.pos += 1;
        self.no_newline = line.last() != Some(&self.sep);
        if !self.no_newline {
            line.pop();
        }
        self.pattern = line;
        self.line_no += 1;
        true
    }

    fn substitute(&mut self, s: &Subst) -> bool {
        let Some(re) = self.regex_of(&s.re) else {
            return false;
        };
        let h = std::mem::take(&mut self.pattern);
        let mut m = re.matcher();
        let (mut out, mut last, mut pos, mut count) = (Vec::new(), 0usize, 0usize, 0usize);
        let mut prev_end: Option<usize> = None;
        let mut replaced = false;
        while pos <= h.len() {
            let Some((a, b)) = m.find_at(&h, pos) else {
                break;
            };
            if a == b && prev_end == Some(a) {
                // An empty match right after a previous match does not count.
                match step_char(&h, a) {
                    Some(n) => {
                        pos = n;
                        continue;
                    }
                    None => break,
                }
            }
            count += 1;
            out.extend_from_slice(&h[last..a]);
            if count >= s.nth {
                let caps = if s.uses_groups {
                    re.captures_at(&h, a, b)
                } else {
                    None
                };
                out.extend_from_slice(&expand(&s.repl, &h, (a, b), caps.as_deref()));
                replaced = true;
            } else {
                out.extend_from_slice(&h[a..b]);
            }
            last = b;
            prev_end = Some(b);
            if replaced && !s.global {
                break;
            }
            if a == b {
                match step_char(&h, a) {
                    Some(n) => {
                        out.extend_from_slice(&h[a..n]);
                        last = n;
                        pos = n;
                    }
                    None => break,
                }
            } else {
                pos = b;
            }
        }
        out.extend_from_slice(&h[last..]);
        self.pattern = if replaced { out } else { h };
        replaced
    }
}

/// Index after the character at `i` (`None` at the end).
fn step_char(h: &[u8], i: usize) -> Option<usize> {
    if i >= h.len() {
        return None;
    }
    let mut n = i + 1;
    while n < h.len() && h[n] & 0xC0 == 0x80 {
        n += 1;
    }
    Some(n)
}

/// Builds the replacement text, applying `\U \L \E \u \l`.
fn expand(
    pieces: &[Piece],
    h: &[u8],
    whole: (usize, usize),
    caps: Option<&[Option<(usize, usize)>]>,
) -> Vec<u8> {
    let mut out = String::new();
    let (mut mode, mut once) = ('E', ' ');
    let push = |text: &str, out: &mut String, mode: char, once: &mut char| {
        for ch in text.chars() {
            let mapped: String = match (*once, mode) {
                ('u', _) => ch.to_uppercase().collect(),
                ('l', _) => ch.to_lowercase().collect(),
                (_, 'U') => ch.to_uppercase().collect(),
                (_, 'L') => ch.to_lowercase().collect(),
                _ => ch.to_string(),
            };
            *once = ' ';
            out.push_str(&mapped);
        }
    };
    for p in pieces {
        match p {
            Piece::Lit(b) => push(&String::from_utf8_lossy(b), &mut out, mode, &mut once),
            Piece::Group(0) => push(
                &String::from_utf8_lossy(&h[whole.0..whole.1]),
                &mut out,
                mode,
                &mut once,
            ),
            Piece::Group(n) => {
                if let Some(Some((a, b))) = caps.and_then(|c| c.get(*n)).copied() {
                    push(
                        &String::from_utf8_lossy(&h[a..b]),
                        &mut out,
                        mode,
                        &mut once,
                    );
                }
            }
            Piece::Case(k @ ('u' | 'l')) => once = *k,
            Piece::Case(k) => mode = *k,
        }
    }
    out.into_bytes()
}

/// Runs the script over one stream; returns the exit status requested by `q`/`Q`.
/// Runs the script over one stream. `Ok` carries the status requested by `q`/`Q`; `Err` is a fatal
/// run-time error (nothing is output).
fn execute(
    script: &Script,
    quiet: bool,
    sep: u8,
    data: &[u8],
    out: &mut Vec<u8>,
) -> Result<Option<i32>, String> {
    let mut input = Input {
        lines: lines_of(data, sep),
        pos: 0,
    };
    let mut st = State {
        script,
        quiet,
        sep,
        out: Vec::new(),
        pattern: Vec::new(),
        hold: Vec::new(),
        line_no: 0,
        ranges: vec![RangeState::default(); script.cmds.len()],
        last_re: None,
        appended: Vec::new(),
        subst_done: false,
        quit: None,
        no_newline: false,
        missing_nl: false,
    };
    let mut skip_read = false;
    'lines: loop {
        if !skip_read && !st.read_line(&mut input) {
            break;
        }
        skip_read = false;
        st.subst_done = false;
        let mut pc = 0;
        let mut deleted = false;
        while pc < script.cmds.len() {
            if !st.selected(pc, &input) {
                pc = match script.cmds[pc].kind {
                    Kind::Block(end) => end + 1,
                    _ => pc + 1,
                };
                continue;
            }
            let last = st.is_last(&input);
            match &script.cmds[pc].kind {
                Kind::Block(_) | Kind::EndBlock | Kind::Label => {}
                Kind::Subst(s) => {
                    if s.re.is_none() && st.last_re.is_none() {
                        return Err("no previous regular expression".into());
                    }
                    if st.substitute(s) {
                        st.subst_done = true;
                        if s.print {
                            st.print_pattern(last);
                        }
                    }
                }
                Kind::Y(map) => {
                    let text: String = String::from_utf8_lossy(&st.pattern)
                        .chars()
                        .map(|c| map.iter().find(|(f, _)| *f == c).map_or(c, |(_, t)| *t))
                        .collect();
                    st.pattern = text.into_bytes();
                }
                Kind::Delete => {
                    deleted = true;
                    break;
                }
                Kind::DeleteFirst => {
                    match st.pattern.iter().position(|&b| b == b'\n') {
                        None => deleted = true,
                        Some(i) => {
                            st.pattern.drain(..=i);
                            skip_read = true;
                            deleted = true;
                        }
                    }
                    break;
                }
                Kind::Print => st.print_pattern(last),
                Kind::PrintFirst => {
                    let first: Vec<u8> = st
                        .pattern
                        .split(|&b| b == b'\n')
                        .next()
                        .unwrap_or(&[])
                        .to_vec();
                    st.emit(&first, true);
                }
                Kind::Next => {
                    if last {
                        // No next line: GNU prints the pattern space and stops.
                        break;
                    }
                    if !st.quiet {
                        st.print_pattern(false);
                    }
                    st.flush_appended();
                    st.read_line(&mut input);
                }
                Kind::NextAppend => {
                    if last {
                        break;
                    }
                    st.flush_appended();
                    let prev = std::mem::take(&mut st.pattern);
                    st.read_line(&mut input);
                    let mut joined = prev;
                    joined.push(b'\n');
                    joined.extend_from_slice(&st.pattern);
                    st.pattern = joined;
                }
                Kind::Get => st.pattern = st.hold.clone(),
                Kind::GetAppend => {
                    st.pattern.push(b'\n');
                    let h = st.hold.clone();
                    st.pattern.extend_from_slice(&h);
                }
                Kind::Hold => st.hold = st.pattern.clone(),
                Kind::HoldAppend => {
                    st.hold.push(b'\n');
                    let p = st.pattern.clone();
                    st.hold.extend_from_slice(&p);
                }
                Kind::Exchange => std::mem::swap(&mut st.pattern, &mut st.hold),
                Kind::Quit(code) => {
                    st.quit = Some(*code);
                    break;
                }
                Kind::QuitSilent(code) => {
                    st.quit = Some(*code);
                    deleted = true;
                    st.appended.clear();
                    break;
                }
                Kind::Append(t) => st.appended.push(t.clone()),
                Kind::Insert(t) => st.put(t),
                Kind::Change(t) => {
                    let cmd = &script.cmds[pc];
                    // With a range the text is printed once, at its end.
                    let in_range = cmd.a2.is_some() && st.ranges[pc].active && !cmd.negate;
                    if !in_range {
                        st.put(t);
                    }
                    deleted = true;
                    break;
                }
                Kind::LineNumber => {
                    let n = format!("{}\n", st.line_no);
                    st.put(n.as_bytes());
                }
                Kind::Branch(t) => {
                    match t {
                        Some(i) => pc = *i,
                        None => break,
                    }
                    continue;
                }
                Kind::BranchIf(t) | Kind::BranchIfNot(t) => {
                    let want = matches!(script.cmds[pc].kind, Kind::BranchIf(_));
                    if st.subst_done == want {
                        st.subst_done = false;
                        match t {
                            Some(i) => pc = *i,
                            None => break,
                        }
                        continue;
                    }
                }
            }
            pc += 1;
        }
        if !deleted && !st.quiet {
            st.print_pattern(st.is_last(&input));
        }
        st.flush_appended();
        if st.quit.is_some() {
            break 'lines;
        }
    }
    out.extend_from_slice(&st.out);
    Ok(st.quit)
}

pub fn run(c: &mut Ctx, args: Vec<String>) -> i32 {
    let p = match opts::parse(SPEC, &args, true) {
        Ok(p) => p,
        Err(e) => return c.usage(e, 1),
    };
    let mut operands = p.operand_strings();
    let mut parts: Vec<(String, bool)> = Vec::new();
    for (id, v) in &p.opts {
        match (id, v) {
            ('e', Some(s)) => parts.push((s.clone(), false)),
            ('f', Some(f)) => match fs::read_to_string(f) {
                Ok(t) => parts.push((t.trim_end_matches('\n').to_string(), true)),
                Err(e) => {
                    c.error(format_args!(
                        "couldn't open file {f}: {}",
                        fsx::err_text(&e)
                    ));
                    return 4;
                }
            },
            _ => {}
        }
    }
    if parts.is_empty() {
        if operands.is_empty() {
            return c.usage("no script specified", 1);
        }
        parts.push((operands.remove(0), false));
    }
    let script = match compile(&parts, p.has('E') || p.has('r')) {
        Ok(s) => s,
        // A leading `!` marks errors found after parsing (exit status 4, no position).
        Err(e) => match e.strip_prefix('!') {
            Some(msg) => {
                c.error(msg);
                return 4;
            }
            None => {
                c.error(format_args!("-e expression #1, char {}: {e}", 0));
                return 1;
            }
        },
    };
    let quiet = p.has('n');
    let sep = if p.has('z') { 0 } else { b'\n' };
    let in_place = p.has('i');
    let separate = p.has('s') || in_place;
    if operands.is_empty() {
        operands.push("-".into());
    }
    let mut status = 0;
    let mut combined: Vec<u8> = Vec::new();
    let mut quit = None;
    for f in &operands {
        let data = match c.read_input(f) {
            Ok(d) => d,
            Err(e) => {
                c.error(format_args!("can't read {f}: {}", fsx::err_text(&e)));
                status = 2;
                continue;
            }
        };
        if separate {
            let mut out = Vec::new();
            quit = match execute(&script, quiet, sep, &data, &mut out) {
                Ok(q) => q,
                Err(e) => {
                    c.error(e);
                    return 1;
                }
            };
            if in_place && f != "-" {
                if let Some(suffix) = p.value('i').filter(|s| !s.is_empty()) {
                    let backup = if suffix.contains('*') {
                        suffix.replace('*', fsx::base_name(f))
                    } else {
                        format!("{f}{suffix}")
                    };
                    let _ = fs::copy(f, backup);
                }
                if let Err(e) = fs::write(f, &out) {
                    c.error(format_args!("couldn't edit {f}: {}", fsx::err_text(&e)));
                    status = 4;
                }
            } else {
                c.out.bytes(&out);
            }
        } else {
            if !combined.is_empty() && !combined.ends_with(&[sep]) {
                combined.push(sep);
            }
            combined.extend_from_slice(&data);
        }
        if quit.is_some() {
            break;
        }
    }
    if !separate {
        let mut out = Vec::new();
        quit = match execute(&script, quiet, sep, &combined, &mut out) {
            Ok(q) => q,
            Err(e) => {
                c.error(e);
                return 1;
            }
        };
        c.out.bytes(&out);
    }
    match quit {
        Some(code) if code != 0 => code,
        _ => status,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sed(script: &str, input: &str) -> String {
        sed_opts(script, input, false)
    }

    fn sed_opts(script: &str, input: &str, quiet: bool) -> String {
        let s = compile(&[(script.to_string(), false)], false).expect("compile");
        let mut out = Vec::new();
        execute(&s, quiet, b'\n', input.as_bytes(), &mut out).expect("run");
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn substitution() {
        assert_eq!(sed("s/a/X/", "banana\n"), "bXnana\n");
        assert_eq!(sed("s/a/X/g", "banana\n"), "bXnXnX\n");
        assert_eq!(sed("s/a/X/2", "banana\n"), "banXna\n");
        assert_eq!(sed("s/a/X/2g", "banana\n"), "banXnX\n");
        assert_eq!(sed("s/\\(b\\)\\(a\\)/\\2\\1/", "banana\n"), "abnana\n");
        assert_eq!(sed("s/b*/-/g", "abc\n"), "-a-c-\n");
        assert_eq!(sed("s/x*/-/g", "abc\n"), "-a-b-c-\n");
        assert_eq!(sed("s|/|:|g", "a/b/c\n"), "a:b:c\n");
        assert_eq!(sed("s/a/[&]/", "cat\n"), "c[a]t\n");
        assert_eq!(sed("s/A/x/I", "cat\n"), "cxt\n");
        assert_eq!(sed("s/\\(.*\\)/\\U\\1/", "up\n"), "UP\n");
        assert_eq!(
            sed("s/\\w\\+/\\u&/g", "hello big world\n"),
            "Hello Big World\n"
        );
        assert_eq!(sed("s/a/\\n/", "bab\n"), "b\nb\n");
    }

    #[test]
    fn addresses_and_basic_commands() {
        assert_eq!(sed("2d", "a\nb\nc\n"), "a\nc\n");
        assert_eq!(sed("$d", "a\nb\nc\n"), "a\nb\n");
        assert_eq!(sed("/b/d", "a\nb\nc\n"), "a\nc\n");
        assert_eq!(sed("2,3d", "a\nb\nc\nd\n"), "a\nd\n");
        assert_eq!(sed("2,+1d", "a\nb\nc\nd\n"), "a\nd\n");
        assert_eq!(sed("1~2d", "a\nb\nc\nd\n"), "b\nd\n");
        assert_eq!(sed("/b/,/c/d", "a\nb\nx\nc\nd\n"), "a\nd\n");
        assert_eq!(sed("2!d", "a\nb\nc\n"), "b\n");
        assert_eq!(sed("0,/a/d", "a\na\nb\n"), "a\nb\n");
        assert_eq!(sed_opts("2p", "a\nb\nc\n", true), "b\n");
        assert_eq!(sed_opts("/b/,$p", "a\nb\nc\n", true), "b\nc\n");
        assert_eq!(sed("y/abc/xyz/", "aabbcc\n"), "xxyyzz\n");
        assert_eq!(sed("=", "a\nb\n"), "1\na\n2\nb\n");
        assert_eq!(sed("1q", "a\nb\n"), "a\n");
        assert_eq!(sed("1Q", "a\nb\n"), "");
    }

    #[test]
    fn text_commands_and_hold_space() {
        assert_eq!(sed("1i\\\nhead", "a\nb\n"), "head\na\nb\n");
        assert_eq!(sed("$a tail", "a\nb\n"), "a\nb\ntail\n");
        assert_eq!(sed("2c changed", "a\nb\nc\n"), "a\nchanged\nc\n");
        assert_eq!(sed("2,3c once", "a\nb\nc\nd\n"), "a\nonce\nd\n");
        assert_eq!(sed("1!G;h;$!d", "1\n2\n3\n"), "3\n2\n1\n");
        assert_eq!(sed("x;$!d", "1\n2\n3\n"), "2\n");
        assert_eq!(sed("N;s/\\n/+/", "a\nb\nc\nd\n"), "a+b\nc+d\n");
        assert_eq!(sed(":a;N;$!ba;s/\\n/ /g", "a\nb\nc\n"), "a b c\n");
        assert_eq!(sed("$!N;P;D", "a\nb\nc\n"), "a\nb\nc\n");
        assert_eq!(sed("n;d", "1\n2\n3\n4\n"), "1\n3\n");
        assert_eq!(sed("s/a/b/;t;s/$/!/", "a\nc\n"), "b\nc!\n");
        assert_eq!(sed("/a/{s/a/b/;p}", "a\nc\n"), "b\nb\nc\n");
    }

    #[test]
    fn no_final_newline_is_preserved() {
        assert_eq!(sed("s/a/b/", "a"), "b");
        assert_eq!(sed("p", "a"), "a\na");
        assert_eq!(sed("$!d", "a\nb"), "b");
    }

    #[test]
    fn parse_errors() {
        for bad in [
            "s/a/b",
            "k",
            "{p",
            "}",
            "y/ab/c/",
            "b nolabel",
            "s/a/b/0",
            "1,",
            ":",
        ] {
            assert!(
                compile(&[(bad.to_string(), false)], false).is_err(),
                "{bad}"
            );
        }
    }
}
