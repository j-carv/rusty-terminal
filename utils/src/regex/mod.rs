//! Regular expressions for `grep` and `sed`, written for this project: POSIX BRE/ERE with the
//! GNU extensions, matched by a Thompson NFA simulation (linear time, no catastrophic
//! backtracking). Only patterns with back-references use a (budgeted) backtracking matcher.
//!
//! ```text
//! let re = Regex::new(&["a+b".into()], &Options { syntax: Syntax::Extended, ..Options::default() })?;
//! let mut m = re.matcher();
//! m.find_at(b"xaab", 0) == Some((1, 4))
//! ```

mod backtrack;
mod parse;
mod vm;

pub use parse::Syntax;
use parse::{Assertion, Node};

#[derive(Clone)]
pub struct Options {
    pub syntax: Syntax,
    /// Patterns are plain strings (`grep -F`).
    pub fixed: bool,
    pub icase: bool,
    /// Match whole words only (`grep -w`).
    pub word: bool,
    /// Match whole lines only (`grep -x`).
    pub line: bool,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            syntax: Syntax::Basic,
            fixed: false,
            icase: false,
            word: false,
            line: false,
        }
    }
}

enum Kind {
    /// No patterns at all: nothing matches.
    Never,
    /// A single plain string, case-sensitive, no `-w`/`-x`.
    Literal(Vec<u8>),
    Nfa(vm::Prog),
    Backtrack(Node, usize),
}

pub struct Regex {
    kind: Kind,
    icase: bool,
    /// The parsed pattern, kept to recover capture groups (`sed`'s `\1`).
    node: Option<Node>,
}

fn literal_node(s: &str) -> Node {
    Node::Seq(s.chars().map(Node::Char).collect())
}

fn is_plain(pattern: &str, syn: Syntax) -> bool {
    let special: &[char] = match syn {
        Syntax::Basic => &['\\', '.', '[', '*', '^', '$'],
        Syntax::Extended => &['\\', '.', '[', '*', '^', '$', '+', '?', '{', '|', '(', ')'],
    };
    !pattern.contains(special)
}

impl Regex {
    /// Compiles `patterns` (matching any of them). An empty list never matches; an empty
    /// pattern matches everything.
    pub fn new(patterns: &[String], o: &Options) -> Result<Regex, String> {
        if patterns.is_empty() {
            return Ok(Regex {
                kind: Kind::Never,
                icase: o.icase,
                node: None,
            });
        }
        if patterns.len() == 1
            && !o.icase
            && !o.word
            && !o.line
            && !patterns[0].is_empty()
            && (o.fixed || is_plain(&patterns[0], o.syntax))
        {
            return Ok(Regex {
                kind: Kind::Literal(patterns[0].as_bytes().to_vec()),
                icase: false,
                node: None,
            });
        }
        let mut alts = Vec::new();
        for p in patterns {
            alts.push(if o.fixed {
                literal_node(p)
            } else {
                parse::parse(p, o.syntax)?
            });
        }
        let mut node = if alts.len() == 1 {
            alts.remove(0)
        } else {
            Node::Alt(alts)
        };
        if o.line {
            node = Node::Seq(vec![
                Node::Assert(Assertion::Bol),
                node,
                Node::Assert(Assertion::Eol),
            ]);
        } else if o.word {
            node = Node::Seq(vec![
                Node::Assert(Assertion::NoWordBefore),
                node,
                Node::Assert(Assertion::NoWordAfter),
            ]);
        }
        let kept = node.clone();
        let kind = if node.has_backref() {
            Kind::Backtrack(node, 100)
        } else {
            Kind::Nfa(vm::compile(&node, o.icase)?)
        };
        Ok(Regex {
            kind,
            icase: o.icase,
            node: Some(kept),
        })
    }

    /// Capture groups (1-based index into the vector, position 0 unused) of a match that spans
    /// exactly `start..end` of `h`, found with the budgeted backtracking matcher.
    /// `None` for patterns without groups or when no path ends at `end`.
    pub fn captures_at(
        &self,
        h: &[u8],
        start: usize,
        end: usize,
    ) -> Option<Vec<Option<(usize, usize)>>> {
        let node = self.node.as_ref()?;
        backtrack::Backtracker::new(node, self.icase, 100).captures(h, start, end)
    }

    pub fn matcher(&self) -> Matcher<'_> {
        Matcher {
            re: self,
            nfa: match &self.kind {
                Kind::Nfa(p) => Some(vm::Matcher::new(p)),
                _ => None,
            },
        }
    }
}

/// Reusable search state (allocated once, used for many lines).
pub struct Matcher<'a> {
    re: &'a Regex,
    nfa: Option<vm::Matcher<'a>>,
}

fn find_bytes(h: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() || h.len() < needle.len() || from > h.len() - needle.len() {
        return None;
    }
    let first = needle[0];
    let last_start = h.len() - needle.len();
    let mut i = from;
    while i <= last_start {
        i += h[i..=last_start].iter().position(|&b| b == first)?;
        if &h[i..i + needle.len()] == needle {
            return Some(i);
        }
        i += 1;
    }
    None
}

impl Matcher<'_> {
    /// Leftmost-longest match starting at or after byte offset `from` of `h`.
    pub fn find_at(&mut self, h: &[u8], from: usize) -> Option<(usize, usize)> {
        match &self.re.kind {
            Kind::Never => None,
            Kind::Literal(l) => find_bytes(h, l, from).map(|s| (s, s + l.len())),
            Kind::Nfa(_) => self.nfa.as_mut().and_then(|m| m.find_at(h, from)),
            Kind::Backtrack(n, groups) => {
                backtrack::Backtracker::new(n, self.re.icase, *groups).find_at(h, from)
            }
        }
    }

    pub fn is_match(&mut self, h: &[u8]) -> bool {
        match &self.re.kind {
            Kind::Nfa(_) => self.nfa.as_mut().is_some_and(|m| m.is_match(h)),
            _ => self.find_at(h, 0).is_some(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find(pat: &str, syn: Syntax, h: &str) -> Option<(usize, usize)> {
        let re = Regex::new(
            &[pat.to_string()],
            &Options {
                syntax: syn,
                ..Options::default()
            },
        )
        .unwrap();
        re.matcher().find_at(h.as_bytes(), 0)
    }

    fn ere(pat: &str, h: &str) -> Option<(usize, usize)> {
        find(pat, Syntax::Extended, h)
    }

    #[test]
    fn leftmost_longest() {
        assert_eq!(ere("a|ab|abc", "xabcd"), Some((1, 4)));
        assert_eq!(ere("(a|ab)(c|bcd)", "abcd"), Some((0, 4)));
        assert_eq!(ere("a*", "baaa"), Some((0, 0)));
        assert_eq!(ere("a+", "baaa"), Some((1, 4)));
        assert_eq!(ere("x*y?", "xxyz"), Some((0, 3)));
    }

    #[test]
    fn classes_anchors_and_intervals() {
        assert_eq!(ere("^[[:digit:]]{2,3}$", "123"), Some((0, 3)));
        assert_eq!(ere("^[[:digit:]]{2,3}$", "1234"), None);
        assert_eq!(ere("[^a-c]+", "abxyc"), Some((2, 4)));
        assert_eq!(ere("\\bfoo\\b", "a foo b"), Some((2, 5)));
        assert_eq!(ere("\\bfoo\\b", "afoo b"), None);
        assert_eq!(ere("\\<ab", "xab ab"), Some((4, 6)));
        assert_eq!(ere("ab\\>", "abc ab"), Some((4, 6)));
        assert_eq!(ere("\\d+\\s\\w+", "id 12 ab_"), Some((3, 9)));
        assert_eq!(ere("a.c", "a\u{e9}c"), Some((0, 4)));
        assert_eq!(ere("(ab){2}", "ababab"), Some((0, 4)));
        assert_eq!(find("a\\{2\\}", Syntax::Basic, "caab"), Some((1, 3)));
        assert_eq!(find("^*a", Syntax::Basic, "*a"), Some((0, 2)));
    }

    #[test]
    fn case_insensitive_and_words_and_lines() {
        let o = |w: bool, l: bool, i: bool| Options {
            syntax: Syntax::Extended,
            icase: i,
            word: w,
            line: l,
            ..Options::default()
        };
        let m = |pat: &str, op: Options, h: &str| {
            let re = Regex::new(&[pat.to_string()], &op).unwrap();
            re.matcher().find_at(h.as_bytes(), 0)
        };
        assert_eq!(m("ALPHA", o(false, false, true), "an alpha"), Some((3, 8)));
        assert_eq!(m("foo", o(true, false, false), "foobar foo"), Some((7, 10)));
        assert_eq!(m("foo", o(true, false, false), "foobar"), None);
        assert_eq!(m("a.*", o(true, false, false), "ab"), Some((0, 2)));
        assert_eq!(m("ab", o(false, true, false), "ab"), Some((0, 2)));
        assert_eq!(m("ab", o(false, true, false), "abc"), None);
        assert_eq!(
            m("\u{c9}", o(false, false, true), "caf\u{e9}"),
            Some((3, 5))
        );
    }

    #[test]
    fn multiple_patterns_fixed_and_empty() {
        let o = Options {
            fixed: true,
            ..Options::default()
        };
        let re = Regex::new(&["a.c".into(), "xyz".into()], &o).unwrap();
        let mut m = re.matcher();
        assert_eq!(m.find_at(b"abc a.c", 0), Some((4, 7)));
        assert!(m.is_match(b"--xyz"));
        let re = Regex::new(&[], &o).unwrap();
        assert!(!re.matcher().is_match(b"anything"));
        let re = Regex::new(&["".into()], &Options::default()).unwrap();
        assert_eq!(re.matcher().find_at(b"abc", 0), Some((0, 0)));
        let lit = Regex::new(&["needle".into()], &Options::default()).unwrap();
        assert_eq!(
            lit.matcher().find_at(b"hay needle hay needle", 5),
            Some((15, 21))
        );
    }

    #[test]
    fn invalid_utf8_is_tolerated() {
        let re = Regex::new(&["a.b".into()], &Options::default()).unwrap();
        assert!(!re.matcher().is_match(b"a\xffb"));
        assert!(re.matcher().is_match(b"a\xc3\xa9b"));
        let re = Regex::new(
            &["b".into()],
            &Options {
                icase: true,
                ..Options::default()
            },
        )
        .unwrap();
        assert_eq!(re.matcher().find_at(b"\xff\xfeB", 0), Some((2, 3)));
    }

    #[test]
    fn back_references() {
        assert_eq!(ere("(ab)\\1", "xababy"), Some((1, 5)));
        assert_eq!(ere("(a*)b\\1", "aabaa"), Some((0, 5)));
        assert_eq!(find("\\(.\\)\\1", Syntax::Basic, "abccd"), Some((2, 4)));
        assert_eq!(ere("(a)\\1", "ab"), None);
    }

    #[test]
    fn no_catastrophic_backtracking() {
        // Exponential for a backtracker, linear here.
        let h = "a".repeat(5000) + "b";
        assert_eq!(ere("(a*)*c", &h), None);
        assert_eq!(ere("(a|aa)+$", &"a".repeat(4000)), Some((0, 4000)));
        assert_eq!(ere("(x+x+)+y", &"x".repeat(3000)), None);
    }

    #[test]
    fn capture_groups() {
        let re = Regex::new(&["\\(a*\\)b\\([0-9]\\)".into()], &Options::default()).unwrap();
        let (s, e) = re.matcher().find_at(b"xaab7y", 0).unwrap();
        let caps = re.captures_at(b"xaab7y", s, e).unwrap();
        assert_eq!(caps[1], Some((1, 3)));
        assert_eq!(caps[2], Some((4, 5)));
        let plain = Regex::new(&["abc".into()], &Options::default()).unwrap();
        assert!(plain.captures_at(b"abc", 0, 3).is_none());
    }

    #[test]
    fn program_size_is_bounded() {
        assert!(Regex::new(
            &["a{1000}{1000}".into()],
            &Options {
                syntax: Syntax::Extended,
                ..Options::default()
            }
        )
        .is_err());
    }
}
