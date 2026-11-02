//! Compiler to a Thompson NFA program and a Pike-style simulation that finds the leftmost-longest
//! match (POSIX semantics) in time proportional to `haystack * program`, with no backtracking.
//!
//! Text is UTF-8 read leniently: an invalid byte is its own "character" (`0xDC00 + byte`), which
//! only matches itself through `Char` and never a `.` or a bracket expression.

use super::parse::{Assertion, Class, ClassItem, Named, Node};

#[derive(Debug, Clone)]
pub enum Inst {
    Char(u32),
    Any,
    Class(usize),
    Split(usize, usize),
    Jmp(usize),
    Assert(Assertion),
    Match,
}

pub struct Prog {
    pub insts: Vec<Inst>,
    pub classes: Vec<Class>,
    pub icase: bool,
    /// First byte every match must start with (when it is known and case matters).
    pub first_byte: Option<u8>,
}

/// Upper bound for the program size (`a{1000}{1000}` style blow-ups are refused).
const MAX_INSTS: usize = 400_000;

pub fn compile(node: &Node, icase: bool) -> Result<Prog, String> {
    let mut p = Prog {
        insts: Vec::new(),
        classes: Vec::new(),
        icase,
        first_byte: None,
    };
    emit(&mut p, node)?;
    p.insts.push(Inst::Match);
    if !icase {
        p.first_byte = first_char(node).map(|c| {
            let mut b = [0u8; 4];
            c.encode_utf8(&mut b);
            b[0]
        });
    }
    Ok(p)
}

fn first_char(n: &Node) -> Option<char> {
    match n {
        Node::Char(c) => Some(*c),
        Node::Seq(v) => v.first().and_then(first_char),
        Node::Repeat { node, min, .. } if *min >= 1 => first_char(node),
        Node::Group(inner, _) => first_char(inner),
        _ => None,
    }
}

fn emit(p: &mut Prog, n: &Node) -> Result<(), String> {
    if p.insts.len() > MAX_INSTS {
        return Err("Regular expression too big".into());
    }
    match n {
        Node::Empty => {}
        Node::Char(c) => p.insts.push(Inst::Char(*c as u32)),
        Node::Any => p.insts.push(Inst::Any),
        Node::Class(c) => {
            p.classes.push(c.clone());
            p.insts.push(Inst::Class(p.classes.len() - 1));
        }
        Node::Seq(v) => {
            for x in v {
                emit(p, x)?;
            }
        }
        Node::Group(inner, _) => emit(p, inner)?,
        Node::Backref(_) => return Err("back-references need the backtracking matcher".into()),
        Node::Assert(a) => p.insts.push(Inst::Assert(*a)),
        Node::Alt(v) => {
            let mut jumps = Vec::new();
            for (i, alt) in v.iter().enumerate() {
                if i + 1 < v.len() {
                    let split = p.insts.len();
                    p.insts.push(Inst::Split(split + 1, 0));
                    emit(p, alt)?;
                    jumps.push(p.insts.len());
                    p.insts.push(Inst::Jmp(0));
                    let next = p.insts.len();
                    p.insts[split] = Inst::Split(split + 1, next);
                } else {
                    emit(p, alt)?;
                }
            }
            let end = p.insts.len();
            for j in jumps {
                p.insts[j] = Inst::Jmp(end);
            }
        }
        Node::Repeat { node, min, max } => {
            for _ in 0..*min {
                emit(p, node)?;
            }
            match max {
                None => {
                    let split = p.insts.len();
                    p.insts.push(Inst::Split(split + 1, 0));
                    emit(p, node)?;
                    p.insts.push(Inst::Jmp(split));
                    let end = p.insts.len();
                    p.insts[split] = Inst::Split(split + 1, end);
                }
                Some(mx) => {
                    let mut splits = Vec::new();
                    for _ in *min..*mx {
                        splits.push(p.insts.len());
                        p.insts.push(Inst::Split(0, 0));
                        emit(p, node)?;
                    }
                    let end = p.insts.len();
                    for s in splits {
                        p.insts[s] = Inst::Split(s + 1, end);
                    }
                }
            }
        }
    }
    Ok(())
}

/// Decodes the character at `i`: `(code, length)`; an invalid byte gives `0xDC00 + byte`.
pub fn decode(h: &[u8], i: usize) -> (u32, usize) {
    let b = h[i];
    if b < 0x80 {
        return (b as u32, 1);
    }
    let (len, init) = match b {
        0xC2..=0xDF => (2, (b & 0x1F) as u32),
        0xE0..=0xEF => (3, (b & 0x0F) as u32),
        0xF0..=0xF4 => (4, (b & 0x07) as u32),
        _ => return (0xDC00 + b as u32, 1),
    };
    if i + len > h.len() {
        return (0xDC00 + b as u32, 1);
    }
    let mut c = init;
    for &x in &h[i + 1..i + len] {
        if x & 0xC0 != 0x80 {
            return (0xDC00 + b as u32, 1);
        }
        c = (c << 6) | (x & 0x3F) as u32;
    }
    match char::from_u32(c) {
        Some(_) if !(len == 3 && c < 0x800) && !(len == 4 && c < 0x10000) => (c, len),
        _ => (0xDC00 + b as u32, 1),
    }
}

/// The character ending at `i` (exclusive), as `decode` would see it.
fn decode_before(h: &[u8], i: usize) -> u32 {
    let mut s = i - 1;
    while s > 0 && i - s < 4 && h[s] & 0xC0 == 0x80 {
        s -= 1;
    }
    let (c, l) = decode(h, s);
    if s + l == i {
        c
    } else {
        0xDC00 + h[i - 1] as u32
    }
}

pub fn is_word(c: u32) -> bool {
    char::from_u32(c).is_some_and(|ch| ch.is_alphanumeric() || ch == '_')
}

pub fn holds(a: Assertion, h: &[u8], at: usize) -> bool {
    let before = (at > 0).then(|| decode_before(h, at));
    let after = (at < h.len()).then(|| decode(h, at).0);
    let wb = before.is_some_and(is_word);
    let wa = after.is_some_and(is_word);
    match a {
        Assertion::Bol => at == 0,
        Assertion::Eol => at == h.len(),
        Assertion::WordBoundary => wb != wa,
        Assertion::NotWordBoundary => wb == wa,
        Assertion::WordStart => !wb && wa,
        Assertion::WordEnd => wb && !wa,
        Assertion::NoWordBefore => !wb,
        Assertion::NoWordAfter => !wa,
    }
}

fn fold(c: u32) -> u32 {
    match char::from_u32(c) {
        Some(ch) if ch.is_ascii() => ch.to_ascii_lowercase() as u32,
        Some(ch) => ch.to_lowercase().next().map_or(c, |l| l as u32),
        None => c,
    }
}

pub fn chars_equal(a: u32, b: u32, icase: bool) -> bool {
    a == b || (icase && fold(a) == fold(b))
}

fn named_matches(n: Named, c: char) -> bool {
    match n {
        Named::Alpha => c.is_alphabetic(),
        Named::Digit => c.is_ascii_digit(),
        Named::Alnum => c.is_alphanumeric(),
        Named::Upper => c.is_uppercase(),
        Named::Lower => c.is_lowercase(),
        Named::Space => c.is_whitespace(),
        Named::Blank => c == ' ' || c == '\t',
        Named::Punct => c.is_ascii_punctuation(),
        Named::Print => !c.is_control(),
        Named::Graph => !c.is_control() && !c.is_whitespace(),
        Named::Cntrl => c.is_control(),
        Named::XDigit => c.is_ascii_hexdigit(),
        Named::Word => c.is_alphanumeric() || c == '_',
    }
}

pub fn class_matches(cl: &Class, code: u32, icase: bool) -> bool {
    let Some(c) = char::from_u32(code) else {
        return false;
    };
    let hit = |c: char| {
        cl.items.iter().any(|it| match it {
            ClassItem::Range(lo, hi) => *lo <= c && c <= *hi,
            ClassItem::Named(n) => named_matches(*n, c),
        })
    };
    let mut found = hit(c);
    if !found && icase {
        found = c.to_lowercase().any(hit) || c.to_uppercase().any(hit);
    }
    found != cl.neg
}

/// Sparse set of program counters with the start position of the thread that owns each.
struct List {
    dense: Vec<(usize, usize)>,
    mark: Vec<u32>,
    gen: u32,
}

impl List {
    fn new(n: usize) -> List {
        List {
            dense: Vec::new(),
            mark: vec![0; n],
            gen: 1,
        }
    }

    fn clear(&mut self) {
        self.dense.clear();
        self.gen += 1;
    }
}

pub struct Matcher<'a> {
    prog: &'a Prog,
    clist: List,
    nlist: List,
    stack: Vec<usize>,
}

impl<'a> Matcher<'a> {
    pub fn new(prog: &'a Prog) -> Matcher<'a> {
        let n = prog.insts.len();
        Matcher {
            prog,
            clist: List::new(n),
            nlist: List::new(n),
            stack: Vec::new(),
        }
    }

    /// Adds the thread at `pc` and everything reachable without consuming input at `at`.
    fn add(
        prog: &Prog,
        stack: &mut Vec<usize>,
        list: &mut List,
        pc: usize,
        start: usize,
        h: &[u8],
        at: usize,
    ) {
        stack.push(pc);
        while let Some(pc) = stack.pop() {
            if list.mark[pc] == list.gen {
                continue;
            }
            list.mark[pc] = list.gen;
            match &prog.insts[pc] {
                Inst::Jmp(t) => stack.push(*t),
                Inst::Split(a, b) => {
                    stack.push(*b);
                    stack.push(*a);
                }
                Inst::Assert(k) => {
                    if holds(*k, h, at) {
                        stack.push(pc + 1);
                    }
                }
                _ => list.dense.push((pc, start)),
            }
        }
    }

    /// Leftmost-longest match starting at or after `from`. With `any` set, returns as soon
    /// as some match is known (the span is then not the leftmost-longest one).
    fn run(&mut self, h: &[u8], from: usize, any: bool) -> Option<(usize, usize)> {
        let prog = self.prog;
        self.clist.clear();
        let mut best: Option<(usize, usize)> = None;
        let mut pos = from;
        loop {
            if best.is_none() {
                if self.clist.dense.is_empty() {
                    // Forget marks left by start threads that died at an earlier position.
                    self.clist.clear();
                    if let Some(fb) = prog.first_byte {
                        pos += h[pos.min(h.len())..].iter().position(|&b| b == fb)?;
                    }
                }
                Self::add(prog, &mut self.stack, &mut self.clist, 0, pos, h, pos);
            }
            if self.clist.dense.is_empty() {
                if best.is_some() || pos >= h.len() {
                    break;
                }
                pos += decode(h, pos).1;
                continue;
            }
            let (ch, clen) = if pos < h.len() {
                decode(h, pos)
            } else {
                (0, 0)
            };
            self.nlist.clear();
            for k in 0..self.clist.dense.len() {
                let (pc, start) = self.clist.dense[k];
                if best.is_some_and(|(bs, _)| start > bs) {
                    continue;
                }
                let advance = match &prog.insts[pc] {
                    Inst::Match => {
                        if best.is_none_or(|(bs, be)| start < bs || (start == bs && pos > be)) {
                            best = Some((start, pos));
                        }
                        if any {
                            return best;
                        }
                        false
                    }
                    Inst::Char(c) => clen > 0 && chars_equal(*c, ch, prog.icase),
                    Inst::Any => clen > 0 && char::from_u32(ch).is_some(),
                    Inst::Class(i) => clen > 0 && class_matches(&prog.classes[*i], ch, prog.icase),
                    _ => false,
                };
                if advance {
                    Self::add(
                        prog,
                        &mut self.stack,
                        &mut self.nlist,
                        pc + 1,
                        start,
                        h,
                        pos + clen,
                    );
                }
            }
            std::mem::swap(&mut self.clist, &mut self.nlist);
            if clen == 0 {
                break;
            }
            pos += clen;
        }
        best
    }

    pub fn find_at(&mut self, h: &[u8], from: usize) -> Option<(usize, usize)> {
        self.run(h, from, false)
    }

    pub fn is_match(&mut self, h: &[u8]) -> bool {
        self.run(h, 0, true).is_some()
    }
}
