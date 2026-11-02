//! `.gitignore` matching: patterns, `!` negation, `/` anchoring, `*`, `?`, `[...]`, `**`, directory-only
//! patterns, case folding. Layers (global excludes, `info/exclude`, nested `.gitignore` files) stack
//! with the deepest one winning.

use super::config::{home, Config};
use super::Repo;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Debug, Clone)]
struct Pattern {
    glob: Vec<u8>,
    negate: bool,
    dir_only: bool,
    anchored: bool,
}

/// The patterns of one ignore file, relative to the directory that holds it.
#[derive(Debug, Clone)]
pub struct IgnoreFile {
    base: Vec<u8>,
    patterns: Vec<Pattern>,
    ignore_case: bool,
}

impl IgnoreFile {
    /// Parses `text`; `base` is the directory of the file relative to the work tree root
    /// (empty, or ending with `/`).
    pub fn parse(base: &[u8], text: &str, ignore_case: bool) -> IgnoreFile {
        let patterns = text.lines().filter_map(parse_line).collect();
        IgnoreFile {
            base: base.to_vec(),
            patterns,
            ignore_case,
        }
    }

    /// `Some(true)` when the last matching pattern ignores `rel` (a path relative to the work tree root,
    /// `/`-separated), `Some(false)` when it re-includes it, `None` when no pattern matches.
    pub fn matches(&self, rel: &[u8], is_dir: bool) -> Option<bool> {
        let sub = rel.strip_prefix(self.base.as_slice())?;
        let name = sub.rsplit(|&b| b == b'/').next().unwrap_or(sub);
        self.patterns.iter().rev().find_map(|p| {
            if p.dir_only && !is_dir {
                return None;
            }
            let target = if p.anchored { sub } else { name };
            glob(&p.glob, target, true, self.ignore_case).then_some(!p.negate)
        })
    }

    /// True when the file has no patterns.
    pub fn is_empty(&self) -> bool {
        self.patterns.is_empty()
    }
}

fn parse_line(raw: &str) -> Option<Pattern> {
    let mut line = raw.trim_end_matches('\r');
    // Trailing spaces are dropped unless escaped.
    while line.ends_with(' ') && !line.ends_with("\\ ") {
        line = &line[..line.len() - 1];
    }
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let mut bytes = line.as_bytes();
    let negate = bytes[0] == b'!';
    if negate {
        bytes = &bytes[1..];
    }
    let dir_only = bytes.len() > 1 && bytes.ends_with(b"/");
    if dir_only {
        bytes = &bytes[..bytes.len() - 1];
    }
    let leading_slash = bytes.first() == Some(&b'/');
    if leading_slash {
        bytes = &bytes[1..];
    }
    if bytes.is_empty() {
        return None;
    }
    let anchored = leading_slash || bytes.contains(&b'/');
    Some(Pattern {
        glob: bytes.to_vec(),
        negate,
        dir_only,
        anchored,
    })
}

fn eq(a: u8, b: u8, icase: bool) -> bool {
    if icase {
        a.eq_ignore_ascii_case(&b)
    } else {
        a == b
    }
}

/// Glob match of the whole `t`. `seg_start` tells whether `p` starts at a path-segment boundary (which
/// is where `**` has its special meaning).
fn glob(p: &[u8], t: &[u8], seg_start: bool, icase: bool) -> bool {
    let Some(&c) = p.first() else {
        return t.is_empty();
    };
    match c {
        b'*' => {
            let stars = p.iter().take_while(|&&b| b == b'*').count();
            let rest = &p[stars..];
            if stars >= 2 && seg_start && (rest.is_empty() || rest[0] == b'/') {
                return match rest.first() {
                    None => true,
                    Some(_) => (0..=t.len())
                        .filter(|&i| i == 0 || t[i - 1] == b'/')
                        .any(|i| glob(&rest[1..], &t[i..], true, icase)),
                };
            }
            for i in 0..=t.len() {
                if glob(rest, &t[i..], false, icase) {
                    return true;
                }
                if i < t.len() && t[i] == b'/' {
                    break;
                }
            }
            false
        }
        b'?' => t.first().is_some_and(|&x| x != b'/') && glob(&p[1..], &t[1..], false, icase),
        b'[' => match (class_end(p), t.first()) {
            (Some(end), Some(&x)) => {
                x != b'/'
                    && class_matches(&p[1..end], x, icase)
                    && glob(&p[end + 1..], &t[1..], false, icase)
            }
            (None, Some(&x)) => x == b'[' && glob(&p[1..], &t[1..], false, icase),
            _ => false,
        },
        b'\\' if p.len() > 1 => {
            t.first().is_some_and(|&x| eq(x, p[1], icase)) && glob(&p[2..], &t[1..], false, icase)
        }
        _ => {
            t.first().is_some_and(|&x| eq(x, c, icase)) && glob(&p[1..], &t[1..], c == b'/', icase)
        }
    }
}

/// Index of the `]` closing the class that opens at `p[0] == '['`.
fn class_end(p: &[u8]) -> Option<usize> {
    let mut i = 1;
    if matches!(p.get(i), Some(b'!' | b'^')) {
        i += 1;
    }
    if p.get(i) == Some(&b']') {
        i += 1;
    }
    while i < p.len() {
        match p[i] {
            b']' => return Some(i),
            b'\\' => i += 2,
            _ => i += 1,
        }
    }
    None
}

fn class_matches(body: &[u8], x: u8, icase: bool) -> bool {
    let (negated, body) = match body.first() {
        Some(b'!' | b'^') => (true, &body[1..]),
        _ => (false, body),
    };
    let lower = |b: u8| if icase { b.to_ascii_lowercase() } else { b };
    let x = lower(x);
    let mut hit = false;
    let mut i = 0;
    while i < body.len() {
        let mut lo = body[i];
        if lo == b'\\' && i + 1 < body.len() {
            i += 1;
            lo = body[i];
        }
        if body.get(i + 1) == Some(&b'-') && i + 2 < body.len() {
            let hi = body[i + 2];
            hit |= lower(lo) <= x && x <= lower(hi);
            i += 3;
        } else {
            hit |= lower(lo) == x;
            i += 1;
        }
    }
    hit != negated
}

/// A stack of ignore layers, lowest precedence first.
pub type Layers = Vec<Arc<IgnoreFile>>;

/// Whether `rel` is ignored by the stack: the deepest layer with a matching pattern decides.
pub fn is_ignored(layers: &[Arc<IgnoreFile>], rel: &[u8], is_dir: bool) -> bool {
    layers
        .iter()
        .rev()
        .find_map(|l| l.matches(rel, is_dir))
        .unwrap_or(false)
}

/// The layers that apply everywhere: global excludes file, then `info/exclude`.
pub fn base_layers(repo: &Repo, cfg: &Config, ignore_case: bool) -> Layers {
    let mut layers = Layers::new();
    let mut add = |path: PathBuf| {
        if let Ok(text) = fs::read_to_string(path) {
            let f = IgnoreFile::parse(b"", &text, ignore_case);
            if !f.is_empty() {
                layers.push(Arc::new(f));
            }
        }
    };
    add(global_excludes(cfg));
    add(repo.common_dir.join("info").join("exclude"));
    layers
}

fn global_excludes(cfg: &Config) -> PathBuf {
    if let Some(v) = cfg.get("core", None, "excludesfile") {
        if let Some(rest) = v.strip_prefix("~/") {
            return home().unwrap_or_default().join(rest);
        }
        return PathBuf::from(v);
    }
    let xdg = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| home().map(|h| h.join(".config")));
    xdg.unwrap_or_default().join("git").join("ignore")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(text: &str) -> IgnoreFile {
        IgnoreFile::parse(b"", text, false)
    }

    fn ign(f: &IgnoreFile, p: &str, dir: bool) -> Option<bool> {
        f.matches(p.as_bytes(), dir)
    }

    #[test]
    fn basename_patterns_match_at_any_depth() {
        let f = file("*.log\nbuild\n");
        assert_eq!(ign(&f, "a/b/x.log", false), Some(true));
        assert_eq!(ign(&f, "x.log", false), Some(true));
        assert_eq!(ign(&f, "src/build", true), Some(true));
        assert_eq!(ign(&f, "src/main.rs", false), None);
    }

    #[test]
    fn anchored_and_directory_only() {
        let f = file("/target\ndocs/*.tmp\nout/\n");
        assert_eq!(ign(&f, "target", true), Some(true));
        assert_eq!(ign(&f, "x/target", true), None);
        assert_eq!(ign(&f, "docs/a.tmp", false), Some(true));
        assert_eq!(ign(&f, "docs/sub/a.tmp", false), None);
        assert_eq!(ign(&f, "out", true), Some(true));
        assert_eq!(ign(&f, "out", false), None);
    }

    #[test]
    fn negation_and_last_match_wins() {
        let f = file("*.txt\n!keep.txt\n");
        assert_eq!(ign(&f, "a.txt", false), Some(true));
        assert_eq!(ign(&f, "keep.txt", false), Some(false));
        assert_eq!(ign(&f, "d/keep.txt", false), Some(false));
    }

    #[test]
    fn double_star() {
        let f = file("**/gen\nsrc/**/tmp\ndist/**\n");
        assert_eq!(ign(&f, "gen", true), Some(true));
        assert_eq!(ign(&f, "a/b/gen", true), Some(true));
        assert_eq!(ign(&f, "src/tmp", true), Some(true));
        assert_eq!(ign(&f, "src/a/b/tmp", true), Some(true));
        assert_eq!(ign(&f, "dist/x/y.js", false), Some(true));
        assert_eq!(ign(&f, "dist", true), None);
    }

    #[test]
    fn classes_question_marks_and_escapes() {
        let f = file("file[0-9].c\nab?\n\\#hash\n[!a]x\ntrail\\ \n");
        assert_eq!(ign(&f, "file7.c", false), Some(true));
        assert_eq!(ign(&f, "fileX.c", false), None);
        assert_eq!(ign(&f, "abc", false), Some(true));
        assert_eq!(ign(&f, "#hash", false), Some(true));
        assert_eq!(ign(&f, "bx", false), Some(true));
        assert_eq!(ign(&f, "ax", false), None);
        assert_eq!(ign(&f, "trail ", false), Some(true));
    }

    #[test]
    fn nested_files_are_relative_to_their_directory() {
        let nested = IgnoreFile::parse(b"sub/", "/only-here\n*.o\n", false);
        assert_eq!(nested.matches(b"sub/only-here", false), Some(true));
        assert_eq!(nested.matches(b"other/only-here", false), None);
        assert_eq!(nested.matches(b"sub/deep/a.o", false), Some(true));
    }

    #[test]
    fn deeper_layers_override_shallower() {
        let root = Arc::new(file("*.log\n"));
        let nested = Arc::new(IgnoreFile::parse(b"sub/", "!keep.log\n", false));
        let layers = vec![root, nested];
        assert!(is_ignored(&layers, b"a.log", false));
        assert!(!is_ignored(&layers, b"sub/keep.log", false));
        assert!(is_ignored(&layers, b"sub/other.log", false));
    }

    #[test]
    fn case_insensitive_mode() {
        let f = IgnoreFile::parse(b"", "Build\n*.LOG\n", true);
        assert_eq!(f.matches(b"build", true), Some(true));
        assert_eq!(f.matches(b"x.log", false), Some(true));
    }

    #[test]
    fn comments_blank_lines_and_crlf() {
        let f = file("# comment\n\n*.a\r\n");
        assert_eq!(ign(&f, "x.a", false), Some(true));
        assert!(!f.is_empty());
    }
}
