//! Parser for POSIX basic (BRE) and extended (ERE) regular expressions with the GNU extensions
//! `grep` accepts: `\+ \? \|` in BRE, `\w \W \s \S \d \D \b \B \< \>`, bracket classes, intervals,
//! back-references. The result is a small AST (no captures are needed except for back-references).

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Syntax {
    Basic,
    Extended,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Assertion {
    Bol,
    Eol,
    WordBoundary,
    NotWordBoundary,
    WordStart,
    WordEnd,
    /// The previous character is not a word character (used for `grep -w`).
    NoWordBefore,
    /// The next character is not a word character (used for `grep -w`).
    NoWordAfter,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Named {
    Alpha,
    Digit,
    Alnum,
    Upper,
    Lower,
    Space,
    Blank,
    Punct,
    Print,
    Graph,
    Cntrl,
    XDigit,
    Word,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ClassItem {
    Range(char, char),
    Named(Named),
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Class {
    pub neg: bool,
    pub items: Vec<ClassItem>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Node {
    Empty,
    Char(char),
    Any,
    Class(Class),
    Seq(Vec<Node>),
    Alt(Vec<Node>),
    Repeat {
        node: Box<Node>,
        min: u32,
        max: Option<u32>,
    },
    Assert(Assertion),
    /// Capturing group, numbered from 1.
    Group(Box<Node>, usize),
    Backref(usize),
}

impl Node {
    pub fn has_backref(&self) -> bool {
        match self {
            Node::Backref(_) => true,
            Node::Seq(v) | Node::Alt(v) => v.iter().any(Node::has_backref),
            Node::Repeat { node, .. } | Node::Group(node, _) => node.has_backref(),
            _ => false,
        }
    }
}

/// Largest repeat count (`RE_DUP_MAX`).
const DUP_MAX: u32 = 32767;

#[derive(Debug, PartialEq)]
enum Tok {
    End,
    Lit(char),
    Any,
    Star,
    Plus,
    Question,
    Interval,
    Alt,
    Open,
    Close,
    Bol,
    Eol,
    Bracket,
    Node(Node),
}

struct Parser {
    p: Vec<char>,
    i: usize,
    syn: Syntax,
    depth: usize,
    groups: usize,
}

pub fn parse(pattern: &str, syn: Syntax) -> Result<Node, String> {
    let mut ps = Parser {
        p: pattern.chars().collect(),
        i: 0,
        syn,
        depth: 0,
        groups: 0,
    };
    let node = ps.alt()?;
    if ps.i < ps.p.len() {
        return Err("Unmatched ) or \\)".into());
    }
    Ok(node)
}

impl Parser {
    fn ere(&self) -> bool {
        self.syn == Syntax::Extended
    }

    fn peek_char(&self, off: usize) -> Option<char> {
        self.p.get(self.i + off).copied()
    }

    /// Reads the next token without consuming it; returns it with its length in chars.
    fn token(&self, at_start: bool) -> Result<(Tok, usize), String> {
        let Some(c) = self.peek_char(0) else {
            return Ok((Tok::End, 0));
        };
        if c == '\\' {
            let Some(n) = self.peek_char(1) else {
                return Err("Trailing backslash".into());
            };
            return Ok(self.escape(n));
        }
        let t = match c {
            '.' => Tok::Any,
            '[' => Tok::Bracket,
            '*' if self.ere() || !at_start => Tok::Star,
            '^' if self.ere() || at_start => Tok::Bol,
            '$' if self.ere() || self.bre_dollar_is_anchor() => Tok::Eol,
            '+' if self.ere() => Tok::Plus,
            '?' if self.ere() => Tok::Question,
            '{' if self.ere() => Tok::Interval,
            '|' if self.ere() => Tok::Alt,
            '(' if self.ere() => Tok::Open,
            ')' if self.ere() && self.depth > 0 => Tok::Close,
            c => Tok::Lit(c),
        };
        Ok((t, 1))
    }

    /// In a BRE `$` is an anchor only at the end of the pattern or before `\)` or `\|`.
    fn bre_dollar_is_anchor(&self) -> bool {
        matches!(
            (self.peek_char(1), self.peek_char(2)),
            (None, _) | (Some('\\'), Some(')' | '|'))
        )
    }

    /// Token for a backslash sequence (`n` is the char after it).
    fn escape(&self, n: char) -> (Tok, usize) {
        let named = |nm: Named, neg: bool| {
            Tok::Node(Node::Class(Class {
                neg,
                items: vec![ClassItem::Named(nm)],
            }))
        };
        let t = match n {
            'w' => named(Named::Word, false),
            'W' => named(Named::Word, true),
            's' => named(Named::Space, false),
            'S' => named(Named::Space, true),
            'd' => named(Named::Digit, false),
            'D' => named(Named::Digit, true),
            'b' => Tok::Node(Node::Assert(Assertion::WordBoundary)),
            'B' => Tok::Node(Node::Assert(Assertion::NotWordBoundary)),
            '<' => Tok::Node(Node::Assert(Assertion::WordStart)),
            '>' => Tok::Node(Node::Assert(Assertion::WordEnd)),
            '1'..='9' => Tok::Node(Node::Backref(n as usize - '0' as usize)),
            '(' if !self.ere() => Tok::Open,
            ')' if !self.ere() => Tok::Close,
            '{' if !self.ere() => Tok::Interval,
            '|' if !self.ere() => Tok::Alt,
            '+' if !self.ere() => Tok::Plus,
            '?' if !self.ere() => Tok::Question,
            c => Tok::Lit(c),
        };
        (t, 2)
    }

    fn alt(&mut self) -> Result<Node, String> {
        let mut alts = vec![self.seq()?];
        while let (Tok::Alt, n) = self.token(false)? {
            self.i += n;
            alts.push(self.seq()?);
        }
        Ok(if alts.len() == 1 {
            alts.pop().unwrap_or(Node::Empty)
        } else {
            Node::Alt(alts)
        })
    }

    fn seq(&mut self) -> Result<Node, String> {
        let mut items: Vec<Node> = Vec::new();
        let mut at_start = true;
        loop {
            let (tok, n) = self.token(at_start)?;
            let atom = match tok {
                Tok::End | Tok::Alt => break,
                Tok::Close => {
                    if self.depth == 0 {
                        return Err("Unmatched ) or \\)".into());
                    }
                    break;
                }
                Tok::Lit(c) => {
                    self.i += n;
                    Node::Char(c)
                }
                Tok::Any => {
                    self.i += n;
                    Node::Any
                }
                Tok::Bol => {
                    self.i += n;
                    Node::Assert(Assertion::Bol)
                }
                Tok::Eol => {
                    self.i += n;
                    Node::Assert(Assertion::Eol)
                }
                Tok::Node(node) => {
                    self.i += n;
                    node
                }
                Tok::Bracket => {
                    self.i += n;
                    self.bracket()?
                }
                Tok::Open => {
                    self.i += n;
                    self.group()?
                }
                // An operator with nothing to repeat: `*` repeats the empty string in ERE,
                // `{` is an ordinary character.
                Tok::Star | Tok::Plus | Tok::Question => {
                    self.i += n;
                    if self.ere() {
                        at_start = false;
                        continue;
                    }
                    Node::Char(self.p[self.i - n])
                }
                Tok::Interval => {
                    if self.ere() {
                        self.i += n;
                        Node::Char('{')
                    } else {
                        return Err("Invalid preceding regular expression".into());
                    }
                }
            };
            at_start = matches!(atom, Node::Assert(Assertion::Bol)) && !self.ere();
            // In a BRE a `*` right after the leading `^` is an ordinary character.
            let atom = if at_start { atom } else { self.postfix(atom)? };
            items.push(atom);
        }
        Ok(match items.len() {
            0 => Node::Empty,
            1 => items.pop().unwrap_or(Node::Empty),
            _ => Node::Seq(items),
        })
    }

    fn group(&mut self) -> Result<Node, String> {
        self.groups += 1;
        let idx = self.groups;
        self.depth += 1;
        let inner = self.alt()?;
        match self.token(false)? {
            (Tok::Close, n) => self.i += n,
            _ => return Err("Unmatched ( or \\(".into()),
        }
        self.depth -= 1;
        Ok(Node::Group(Box::new(inner), idx))
    }

    /// Applies any number of `* + ? {m,n}` to `atom`.
    fn postfix(&mut self, mut atom: Node) -> Result<Node, String> {
        loop {
            let (tok, n) = self.token(false)?;
            let (min, max) = match tok {
                Tok::Star => (0, None),
                Tok::Plus => (1, None),
                Tok::Question => (0, Some(1)),
                Tok::Interval => {
                    let save = self.i;
                    self.i += n;
                    match self.interval() {
                        Ok(r) => {
                            atom = Node::Repeat {
                                node: Box::new(atom),
                                min: r.0,
                                max: r.1,
                            };
                            continue;
                        }
                        // ERE: a `{` that does not start a valid interval is a literal.
                        Err(None) if self.ere() => {
                            self.i = save;
                            return Ok(atom);
                        }
                        Err(None) if self.i >= self.p.len() => return Err("Unmatched \\{".into()),
                        Err(None) => return Err("Invalid content of \\{\\}".into()),
                        Err(Some(e)) => return Err(e),
                    }
                }
                _ => return Ok(atom),
            };
            self.i += n;
            atom = Node::Repeat {
                node: Box::new(atom),
                min,
                max,
            };
        }
    }

    /// Parses `m`, `m,`, `m,n` or `,n` and the closing `}` (`\}` in BRE); `{` is consumed.
    /// `Err(None)` means the text is not an interval at all (a literal `{` in ERE).
    fn interval(&mut self) -> Result<(u32, Option<u32>), Option<String>> {
        let num = |ps: &mut Parser| -> Option<u32> {
            let start = ps.i;
            let mut v: u64 = 0;
            while let Some(d) = ps.peek_char(0).and_then(|c| c.to_digit(10)) {
                v = (v * 10 + d as u64).min(1 << 20);
                ps.i += 1;
            }
            (ps.i > start).then_some(v as u32)
        };
        let min = num(self);
        let (min, max) = if self.peek_char(0) == Some(',') {
            self.i += 1;
            (min.unwrap_or(0), num(self))
        } else {
            (min.ok_or(None)?, min)
        };
        let closed = if self.ere() {
            self.peek_char(0) == Some('}')
        } else {
            self.peek_char(0) == Some('\\') && self.peek_char(1) == Some('}')
        };
        if !closed {
            return Err(None);
        }
        self.i += if self.ere() { 1 } else { 2 };
        if max.is_some_and(|m| m < min) {
            return Err(Some("Invalid content of \\{\\}".into()));
        }
        if min > DUP_MAX || max.is_some_and(|m| m > DUP_MAX) {
            return Err(Some("Regular expression too big".into()));
        }
        Ok((min, max))
    }

    fn bracket(&mut self) -> Result<Node, String> {
        const UNMATCHED: &str = "Unmatched [, [^, [:, [., or [=";
        if self.i >= self.p.len() {
            return Err("Invalid regular expression".into());
        }
        let neg = self.peek_char(0) == Some('^');
        if neg {
            self.i += 1;
        }
        let mut items = Vec::new();
        let mut first = true;
        loop {
            let c = self.peek_char(0).ok_or(UNMATCHED)?;
            self.i += 1;
            if c == ']' && !first {
                break;
            }
            first = false;
            let lo = if c == '[' && matches!(self.peek_char(0), Some(':' | '=' | '.')) {
                let kind = self.p[self.i];
                self.i += 1;
                let start = self.i;
                let close = (start..self.p.len().saturating_sub(1))
                    .find(|&k| self.p[k] == kind && self.p[k + 1] == ']')
                    .ok_or(UNMATCHED)?;
                let body: String = self.p[start..close].iter().collect();
                self.i = close + 2;
                if kind == ':' {
                    items.push(ClassItem::Named(class_name(&body)?));
                    continue;
                }
                match body.chars().next() {
                    Some(ch) if body.chars().count() == 1 => ch,
                    _ => return Err("Invalid collation character".into()),
                }
            } else {
                c
            };
            if self.peek_char(0) == Some('-') && self.peek_char(1).is_some_and(|n| n != ']') {
                self.i += 1;
                let mut hi = self.peek_char(0).ok_or(UNMATCHED)?;
                self.i += 1;
                if hi == '[' && self.peek_char(0) == Some('.') {
                    let close = (self.i + 1..self.p.len().saturating_sub(1))
                        .find(|&k| self.p[k] == '.' && self.p[k + 1] == ']')
                        .ok_or(UNMATCHED)?;
                    hi = *self.p.get(self.i + 1).ok_or(UNMATCHED)?;
                    self.i = close + 2;
                }
                if hi < lo {
                    return Err("Invalid range end".into());
                }
                items.push(ClassItem::Range(lo, hi));
            } else {
                items.push(ClassItem::Range(lo, lo));
            }
        }
        Ok(Node::Class(Class { neg, items }))
    }
}

fn class_name(name: &str) -> Result<Named, String> {
    Ok(match name {
        "alpha" => Named::Alpha,
        "digit" => Named::Digit,
        "alnum" => Named::Alnum,
        "upper" => Named::Upper,
        "lower" => Named::Lower,
        "space" => Named::Space,
        "blank" => Named::Blank,
        "punct" => Named::Punct,
        "print" => Named::Print,
        "graph" => Named::Graph,
        "cntrl" => Named::Cntrl,
        "xdigit" => Named::XDigit,
        _ => return Err("Invalid character class name".into()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str, syn: Syntax) -> Result<Node, String> {
        parse(s, syn)
    }

    #[test]
    fn ere_basics() {
        assert_eq!(
            p("a|b", Syntax::Extended).unwrap(),
            Node::Alt(vec![Node::Char('a'), Node::Char('b')])
        );
        assert!(matches!(
            p("a{2,3}", Syntax::Extended).unwrap(),
            Node::Repeat {
                min: 2,
                max: Some(3),
                ..
            }
        ));
        // `{` that is not an interval is literal.
        assert_eq!(
            p("a{", Syntax::Extended).unwrap(),
            Node::Seq(vec![Node::Char('a'), Node::Char('{')])
        );
        assert!(p("(", Syntax::Extended).is_err());
        // An unmatched `)` is an ordinary character in ERE.
        assert!(p("a)", Syntax::Extended).is_ok());
    }

    #[test]
    fn bre_rules() {
        // `*` at the start is literal, `+ ? | ( )` are literal, their backslashed forms special.
        assert_eq!(
            p("*a", Syntax::Basic).unwrap(),
            Node::Seq(vec![Node::Char('*'), Node::Char('a')])
        );
        assert_eq!(
            p("a+", Syntax::Basic).unwrap(),
            Node::Seq(vec![Node::Char('a'), Node::Char('+')])
        );
        assert!(matches!(
            p("a\\+", Syntax::Basic).unwrap(),
            Node::Repeat {
                min: 1,
                max: None,
                ..
            }
        ));
        assert!(matches!(p("a\\|b", Syntax::Basic).unwrap(), Node::Alt(_)));
        assert!(matches!(
            p("\\(a\\)\\1", Syntax::Basic).unwrap(),
            Node::Seq(_)
        ));
        // `^` is an anchor only at the start; `$` only at the end.
        assert!(!p("a^b$c", Syntax::Basic).unwrap().has_backref());
        assert_eq!(
            p("a$", Syntax::Basic).unwrap(),
            Node::Seq(vec![Node::Char('a'), Node::Assert(Assertion::Eol)])
        );
        assert_eq!(
            p("a$b", Syntax::Basic).unwrap(),
            Node::Seq(vec![Node::Char('a'), Node::Char('$'), Node::Char('b')])
        );
    }

    #[test]
    fn brackets_and_errors() {
        assert!(p("[]a]", Syntax::Basic).is_ok());
        assert!(p("[^]a]", Syntax::Basic).is_ok());
        assert!(p("[[:alpha:]_]", Syntax::Basic).is_ok());
        assert_eq!(p("[z-a]", Syntax::Basic).unwrap_err(), "Invalid range end");
        assert_eq!(
            p("[[:foo:]]", Syntax::Basic).unwrap_err(),
            "Invalid character class name"
        );
        assert!(p("[a", Syntax::Basic).is_err());
        assert_eq!(p("a\\", Syntax::Basic).unwrap_err(), "Trailing backslash");
        assert_eq!(
            p("a{2,1}", Syntax::Extended).unwrap_err(),
            "Invalid content of \\{\\}"
        );
        assert_eq!(p("a\\{1", Syntax::Basic).unwrap_err(), "Unmatched \\{");
        assert_eq!(
            p("a\\{2,1\\}", Syntax::Basic).unwrap_err(),
            "Invalid content of \\{\\}"
        );
    }
}
