//! Wildcard matching and expansion (`*`, `?`, `[...]`, and `**` as a whole path component).
//!
//! Windows shells do not expand wildcards, so the program does it (see `args.rs`). Both `/` and
//! `\` separate path components; the expansion keeps the separators exactly as typed.
//! Names starting with `.` are only matched by a component that starts with `.`, like in a
//! POSIX shell. A pattern that matches nothing expands to nothing (the caller keeps it literal).

use crate::collate;
use std::fs;

/// True if the text contains an active wildcard character.
pub fn has_magic(s: &str) -> bool {
    s.contains(['*', '?', '['])
}

fn fold(c: char, ci: bool) -> char {
    if ci {
        c.to_lowercase().next().unwrap_or(c)
    } else {
        c
    }
}

/// Matches one path component (or any string) against a pattern.
pub fn matches(pat: &str, name: &str, ci: bool) -> bool {
    let p: Vec<char> = pat.chars().collect();
    let n: Vec<char> = name.chars().collect();
    match_at(&p, &n, ci)
}

fn match_at(p: &[char], n: &[char], ci: bool) -> bool {
    // Iterative matcher with single-star backtracking (linear in practice, no recursion blowup).
    let (mut pi, mut ni) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while ni < n.len() {
        let step = match p.get(pi) {
            Some('*') => {
                star = Some((pi, ni));
                pi += 1;
                continue;
            }
            Some('?') => Some(1),
            Some('[') => match class_len(p, pi) {
                Some((end, neg, set)) => (class_match(&set, n[ni], ci) != neg).then_some(end - pi),
                None => (n[ni] == '[').then_some(1),
            },
            Some(&c) => (fold(c, ci) == fold(n[ni], ci)).then_some(1),
            None => None,
        };
        match step {
            Some(k) => {
                pi += k;
                ni += 1;
            }
            None => match star {
                Some((sp, sn)) => {
                    pi = sp + 1;
                    ni = sn + 1;
                    star = Some((sp, sn + 1));
                }
                None => return false,
            },
        }
    }
    while p.get(pi) == Some(&'*') {
        pi += 1;
    }
    pi == p.len()
}

/// Parses the bracket expression starting at `p[at] == '['`: returns the index after `]`,
/// whether it is negated and the set items (ranges as `(lo, hi)`).
#[allow(clippy::type_complexity)]
fn class_len(p: &[char], at: usize) -> Option<(usize, bool, Vec<(char, char)>)> {
    let mut i = at + 1;
    let neg = matches!(p.get(i), Some('!') | Some('^'));
    if neg {
        i += 1;
    }
    let mut set = Vec::new();
    let mut first = true;
    loop {
        let c = *p.get(i)?;
        if c == ']' && !first {
            return Some((i + 1, neg, set));
        }
        first = false;
        if c == '[' && p.get(i + 1) == Some(&':') {
            if let Some(close) =
                (i + 2..p.len().saturating_sub(1)).find(|&k| p[k] == ':' && p[k + 1] == ']')
            {
                let name: String = p[i + 2..close].iter().collect();
                set.extend(posix_class(&name));
                i = close + 2;
                continue;
            }
        }
        if p.get(i + 1) == Some(&'-') && p.get(i + 2).is_some_and(|&e| e != ']') {
            set.push((c, p[i + 2]));
            i += 3;
        } else {
            set.push((c, c));
            i += 1;
        }
    }
}

fn posix_class(name: &str) -> Vec<(char, char)> {
    match name {
        "alpha" => vec![('a', 'z'), ('A', 'Z')],
        "digit" => vec![('0', '9')],
        "alnum" => vec![('a', 'z'), ('A', 'Z'), ('0', '9')],
        "upper" => vec![('A', 'Z')],
        "lower" => vec![('a', 'z')],
        "space" => vec![(' ', ' '), ('\t', '\r')],
        "punct" => vec![('!', '/'), (':', '@'), ('[', '`'), ('{', '~')],
        "xdigit" => vec![('0', '9'), ('a', 'f'), ('A', 'F')],
        _ => Vec::new(),
    }
}

fn class_match(set: &[(char, char)], c: char, ci: bool) -> bool {
    let hit = |c: char| set.iter().any(|&(lo, hi)| lo <= c && c <= hi);
    hit(c) || (ci && (hit(fold(c, true)) || c.to_uppercase().next().is_some_and(hit)))
}

/// Splits a pattern into its root prefix and `(component, separator-as-typed)` pairs.
fn split(pattern: &str) -> (String, Vec<(String, String)>) {
    let bytes = pattern.as_bytes();
    let mut i = 0;
    if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
        i = 2;
    }
    while i < bytes.len() && (bytes[i] == b'/' || bytes[i] == b'\\') {
        i += 1;
    }
    let prefix = pattern[..i].to_string();
    let mut comps = Vec::new();
    let mut cur = String::new();
    let mut chars = pattern[i..].chars().peekable();
    while let Some(c) = chars.next() {
        if c == '/' || c == '\\' {
            let mut sep = c.to_string();
            while matches!(chars.peek(), Some('/') | Some('\\')) {
                sep.push(chars.next().unwrap());
            }
            comps.push((std::mem::take(&mut cur), sep));
        } else {
            cur.push(c);
        }
    }
    if !cur.is_empty() {
        comps.push((cur, String::new()));
    }
    (prefix, comps)
}

/// Expands `pattern` against the file system. `ci` makes name matching case-insensitive.
pub fn expand(pattern: &str, ci: bool) -> Vec<String> {
    let (prefix, comps) = split(pattern);
    let mut out = Vec::new();
    walk(&prefix, &comps, 0, ci, &mut out);
    out
}

fn dir_arg(base: &str) -> &str {
    if base.is_empty() {
        "."
    } else {
        base
    }
}

fn walk(base: &str, comps: &[(String, String)], i: usize, ci: bool, out: &mut Vec<String>) {
    let Some((comp, sep)) = comps.get(i) else {
        if fs::symlink_metadata(dir_arg(base)).is_ok() {
            out.push(base.to_string());
        }
        return;
    };
    let last = i + 1 == comps.len();
    if comp == "**" && !last {
        walk(base, comps, i + 1, ci, out);
        for d in subdirs(base) {
            walk(&format!("{base}{d}{sep}"), comps, i, ci, out);
        }
        return;
    }
    if !has_magic(comp) {
        walk(&format!("{base}{comp}{sep}"), comps, i + 1, ci, out);
        return;
    }
    let mut names = list_names(base, comp, ci);
    names.sort_by(|a, b| collate::cmp(a, b));
    for name in names {
        let path = format!("{base}{name}{sep}");
        if last && sep.is_empty() {
            out.push(format!("{base}{name}"));
        } else if fs::metadata(path.trim_end_matches(['/', '\\'])).is_ok_and(|m| m.is_dir()) {
            walk(&path, comps, i + 1, ci, out);
        }
    }
}

fn list_names(base: &str, pat: &str, ci: bool) -> Vec<String> {
    let Ok(rd) = fs::read_dir(dir_arg(base)) else {
        return Vec::new();
    };
    let dots = pat.starts_with('.');
    rd.flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| (dots || !n.starts_with('.')) && matches(pat, n, ci))
        .collect()
}

fn subdirs(base: &str) -> Vec<String> {
    let Ok(rd) = fs::read_dir(dir_arg(base)) else {
        return Vec::new();
    };
    let mut v: Vec<String> = rd
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| !n.starts_with('.'))
        .collect();
    v.sort_by(|a, b| collate::cmp(a, b));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matching() {
        assert!(matches("*.rs", "main.rs", false));
        assert!(!matches("*.rs", "main.rc", false));
        assert!(matches("a?c", "abc", false));
        assert!(matches("[a-c]x", "bx", false));
        assert!(!matches("[!a-c]x", "bx", false));
        assert!(matches("[[:digit:]]*", "9lives", false));
        assert!(matches("*a*b*", "xxaxxbxx", false));
        assert!(!matches("*a*b*", "xxbxxaxx", false));
        assert!(matches("README*", "readme.md", true));
        assert!(!matches("README*", "readme.md", false));
        assert!(matches("[]]", "]", false));
        assert!(matches("[", "[", false));
    }

    #[test]
    fn splitting_keeps_separators() {
        let (p, c) = split(r"C:\src/*.rs");
        assert_eq!(p, r"C:\");
        assert_eq!(c, [("src".into(), "/".into()), ("*.rs".into(), "".into())]);
        let (p, _) = split("/usr/*");
        assert_eq!(p, "/");
    }

    #[test]
    fn expansion_on_disk() {
        let dir = std::env::temp_dir().join(format!("rusty-glob-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("sub/deep")).unwrap();
        for f in [
            "a.txt",
            "b.txt",
            ".hidden.txt",
            "c.rs",
            "sub/d.txt",
            "sub/deep/e.txt",
        ] {
            fs::write(dir.join(f), "x").unwrap();
        }
        let d = dir.to_str().unwrap().replace('\\', "/");
        assert_eq!(
            expand(&format!("{d}/*.txt"), false),
            [format!("{d}/a.txt"), format!("{d}/b.txt")]
        );
        assert_eq!(
            expand(&format!("{d}/.*.txt"), false),
            [format!("{d}/.hidden.txt")]
        );
        assert_eq!(
            expand(&format!("{d}/*/d.txt"), false),
            [format!("{d}/sub/d.txt")]
        );
        assert_eq!(expand(&format!("{d}/*/"), false), [format!("{d}/sub/")]);
        assert_eq!(
            expand(&format!("{d}/**/*.txt"), false),
            [
                format!("{d}/a.txt"),
                format!("{d}/b.txt"),
                format!("{d}/sub/d.txt"),
                format!("{d}/sub/deep/e.txt")
            ]
        );
        assert!(expand(&format!("{d}/*.zip"), false).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}
