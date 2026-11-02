//! Process arguments, including the wildcard rules for Windows.
//!
//! Windows shells (cmd, PowerShell) pass `*.txt` through untouched, so the program expands
//! wildcards itself, and to know whether the user quoted an argument it parses the raw command
//! line (`GetCommandLineW`) with the MSVCRT/UCRT rules instead of using `std::env::args`:
//!
//! * the argument splitting is the standard one (`2n` backslashes before `"` give `n`
//!   backslashes and toggle quoting, `2n+1` give `n` backslashes and a literal `"`; inside quotes
//!   `""` is a literal `"`; backslashes anywhere else are literal);
//! * a `*`, `?` or `[` is a wildcard only when it was typed outside quotes; wildcards inside
//!   quotes are literal characters. There is no backslash escape (`\` separates paths), quote
//!   the argument instead: `grep "a*b" file`, `ls "*.txt"`;
//! * an expansion that finds nothing leaves the argument as typed (like bash);
//! * results are sorted, keep the separators typed (`src\*.rs` -> `src\a.rs`) and `**` as a
//!   whole component walks directories recursively;
//! * `RUSTY_NOGLOB=1` in the environment turns the expansion off (the tools set it for the
//!   programs they start). PowerShell strips the quotes of `'*.txt'` before starting a native
//!   program, so there use `'"*.txt"'` (or `RUSTY_NOGLOB`) to pass a literal wildcard;
//! * only `ls`-like commands expand every argument: a command's table entry says which
//!   arguments are expressions or patterns (`find -name`, the `grep` pattern) and must stay
//!   untouched, see [`Glob`].

use crate::glob;
use crate::opts::{self, Opt};

/// One argument: its value and, if it had unquoted wildcards, the pattern to expand.
/// In `pattern`, quoted wildcards were turned into one-character classes (`[*]`).
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct RawArg {
    pub text: String,
    pub pattern: Option<String>,
}

/// Parses a Windows command line into arguments (the first one is the program name).
pub fn parse_command_line(line: &str) -> Vec<RawArg> {
    let mut out = Vec::new();
    let mut chars = line.chars().peekable();
    // Program name: up to the first blank, or a quoted string without escapes.
    while matches!(chars.peek(), Some(' ' | '\t')) {
        chars.next();
    }
    let mut prog = String::new();
    if chars.peek() == Some(&'"') {
        chars.next();
        for c in chars.by_ref() {
            if c == '"' {
                break;
            }
            prog.push(c);
        }
    } else {
        while let Some(&c) = chars.peek() {
            if c == ' ' || c == '\t' {
                break;
            }
            prog.push(c);
            chars.next();
        }
    }
    out.push(RawArg {
        text: prog,
        pattern: None,
    });
    let mut cur = Cur::default();
    let mut in_quotes = false;
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                let mut n = 1;
                while chars.peek() == Some(&'\\') {
                    chars.next();
                    n += 1;
                }
                if chars.peek() == Some(&'"') {
                    cur.push_literal_n('\\', n / 2);
                    if n % 2 == 1 {
                        chars.next();
                        cur.push_literal('"');
                    }
                } else {
                    cur.push_literal_n('\\', n);
                }
            }
            '"' => {
                if in_quotes && chars.peek() == Some(&'"') {
                    chars.next();
                    cur.push_literal('"');
                } else {
                    in_quotes = !in_quotes;
                    cur.started = true;
                }
            }
            ' ' | '\t' if !in_quotes => {
                if let Some(a) = cur.finish() {
                    out.push(a);
                }
            }
            c if in_quotes => cur.push_literal(c),
            c => cur.push_active(c),
        }
    }
    if let Some(a) = cur.finish() {
        out.push(a);
    }
    out
}

#[derive(Default)]
struct Cur {
    text: String,
    pat: String,
    magic: bool,
    started: bool,
}

impl Cur {
    fn push_literal(&mut self, c: char) {
        self.started = true;
        self.text.push(c);
        if glob::has_magic(&c.to_string()) {
            self.pat.push('[');
            self.pat.push(c);
            self.pat.push(']');
        } else {
            self.pat.push(c);
        }
    }

    fn push_literal_n(&mut self, c: char, n: usize) {
        for _ in 0..n {
            self.push_literal(c);
        }
    }

    fn push_active(&mut self, c: char) {
        self.started = true;
        self.text.push(c);
        self.pat.push(c);
        self.magic |= glob::has_magic(&c.to_string());
    }

    fn finish(&mut self) -> Option<RawArg> {
        let c = std::mem::take(self);
        c.started.then(|| RawArg {
            pattern: c.magic.then_some(c.pat),
            text: c.text,
        })
    }
}

/// Which arguments of an applet may be expanded.
#[derive(Clone, Copy)]
pub enum Glob {
    /// Every argument.
    All,
    /// None (`tr`, `xargs`, `env`: operands are not file names).
    No,
    /// `find`: file names up to the first expression (`-name`, `(`, `!`).
    Find,
    /// All but the first operand, which is a pattern/script (`grep`, `sed`), unless one of the
    /// given options (`-e`, `-f`) supplies it.
    SkipFirstOperand(&'static [char]),
}

/// True when expansion is disabled by the environment.
fn disabled() -> bool {
    std::env::var_os("RUSTY_NOGLOB").is_some_and(|v| !v.is_empty() && v != "0")
}

/// Turns raw arguments (without the program name) into final strings, expanding wildcards
/// according to `policy`. `spec` is the applet's option table (used by `SkipFirstOperand`).
pub fn finish(raw: Vec<RawArg>, policy: Glob, spec: &[Opt], ci: bool) -> Vec<String> {
    if disabled() || raw.iter().all(|a| a.pattern.is_none()) {
        return raw.into_iter().map(|a| a.text).collect();
    }
    let skip = skip_index(&raw, policy, spec);
    let mut out = Vec::with_capacity(raw.len());
    for (i, a) in raw.into_iter().enumerate() {
        let expandable = match policy {
            Glob::No => false,
            Glob::Find => skip.is_none_or(|s| i < s),
            Glob::All => true,
            Glob::SkipFirstOperand(_) => skip != Some(i),
        };
        match a.pattern.filter(|_| expandable) {
            Some(p) => {
                let found = glob::expand(&p, ci);
                if found.is_empty() {
                    out.push(a.text);
                } else {
                    out.extend(found);
                }
            }
            None => out.push(a.text),
        }
    }
    out
}

/// Index that policy-specific rules single out: for `Find` the first expression argument, for
/// `SkipFirstOperand` the pattern operand.
fn skip_index(raw: &[RawArg], policy: Glob, spec: &[Opt]) -> Option<usize> {
    match policy {
        Glob::Find => raw.iter().position(|a| {
            a.text.starts_with('-') && a.text.len() > 1 || a.text == "(" || a.text == "!"
        }),
        Glob::SkipFirstOperand(unless) => {
            let texts: Vec<String> = raw.iter().map(|a| a.text.clone()).collect();
            let p = opts::parse(spec, &texts, true).ok()?;
            if unless.iter().any(|&c| p.has(c)) {
                return None;
            }
            p.operands.first().map(|(i, _)| *i)
        }
        _ => None,
    }
}

/// The arguments the OS gave us, program name first.
pub fn os_args() -> Vec<RawArg> {
    #[cfg(windows)]
    {
        parse_command_line(&crate::sys::command_line())
    }
    #[cfg(not(windows))]
    {
        std::env::args_os()
            .map(|a| RawArg {
                text: a.to_string_lossy().into_owned(),
                pattern: None,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(line: &str) -> Vec<String> {
        parse_command_line(line)
            .into_iter()
            .map(|a| a.text)
            .collect()
    }

    #[test]
    fn splitting_rules() {
        assert_eq!(texts(r#"prog a "b c" d"#), ["prog", "a", "b c", "d"]);
        assert_eq!(
            texts(r#""C:\Program Files\x.exe" a"#),
            [r"C:\Program Files\x.exe", "a"]
        );
        assert_eq!(texts(r#"p "a\"b" c\\d"#), ["p", r#"a"b"#, r"c\\d"]);
        assert_eq!(texts(r#"p "a\\" b"#), ["p", r"a\", "b"]);
        assert_eq!(texts(r#"p "" x"#), ["p", "", "x"]);
        assert_eq!(texts(r#"p "say ""hi""""#), ["p", r#"say "hi""#]);
        assert_eq!(texts("p   a\tb  "), ["p", "a", "b"]);
    }

    #[test]
    fn quoted_wildcards_are_literal() {
        let a = parse_command_line(r#"p *.txt "*.rs" a"b*"c x?y"#);
        assert_eq!(a[1].pattern.as_deref(), Some("*.txt"));
        assert_eq!(a[2].pattern, None);
        assert_eq!(a[2].text, "*.rs");
        assert_eq!(a[3].pattern, None);
        assert_eq!(a[3].text, "ab*c");
        assert_eq!(a[4].pattern.as_deref(), Some("x?y"));
    }

    #[test]
    fn mixed_quoting_escapes_only_the_quoted_part() {
        let a = parse_command_line(r#"p "a*"*"#);
        assert_eq!(a[1].text, "a**");
        assert_eq!(a[1].pattern.as_deref(), Some("a[*]*"));
    }

    #[test]
    fn find_policy_stops_at_first_expression() {
        let raw = vec![
            RawArg {
                text: ".".into(),
                pattern: None,
            },
            RawArg {
                text: "-name".into(),
                pattern: None,
            },
            RawArg {
                text: "*.rs".into(),
                pattern: Some("*.rs".into()),
            },
        ];
        assert_eq!(skip_index(&raw, Glob::Find, &[]), Some(1));
    }
}
