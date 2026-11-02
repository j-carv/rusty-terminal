//! Current-directory display: home as `~`, drive letters, UNC paths and shortened middle segments.

use crate::width::str_width;

/// How much of the path is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathStyle {
    /// Shorten middle segments (`~/s/r/rusty-terminal`) only as far as needed to fit `max_length`.
    Short,
    /// Every segment, never shortened.
    Full,
    /// Only the last folder name.
    Folder,
}

impl PathStyle {
    /// Parses a theme value.
    pub fn parse(s: &str) -> Option<PathStyle> {
        match s {
            "short" => Some(PathStyle::Short),
            "full" => Some(PathStyle::Full),
            "folder" => Some(PathStyle::Folder),
            _ => None,
        }
    }
}

/// A directory split into a root and its segments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathView {
    /// `~`, `C:`, `//server`, or empty for a Unix root or a relative path.
    pub root: String,
    /// Segments below the root.
    pub parts: Vec<String>,
    /// The path starts with a separator (Unix root).
    pub rooted: bool,
}

/// Forward-slash form without Windows verbatim prefixes or a trailing slash.
fn normalize(p: &str) -> String {
    let mut s = p.replace('\\', "/");
    if let Some(rest) = s.strip_prefix("//?/UNC/") {
        s = format!("//{rest}");
    } else if let Some(rest) = s.strip_prefix("//?/") {
        s = rest.to_string();
    }
    while s.len() > 1 && s.ends_with('/') && !s.ends_with(":/") {
        s.pop();
    }
    s
}

fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &s[prefix.len()..])
}

fn split_parts(rest: &str) -> Vec<String> {
    rest.split('/')
        .filter(|p| !p.is_empty())
        .map(str::to_string)
        .collect()
}

/// Splits `cwd` (any separators), replacing `home` with `~`.
pub fn parse(cwd: &str, home: Option<&str>) -> PathView {
    let cwd = normalize(cwd);
    if let Some(home) = home.map(normalize).filter(|h| !h.is_empty() && h != "/") {
        if let Some(rest) = strip_prefix_ci(&cwd, &home) {
            if rest.is_empty() || rest.starts_with('/') {
                return PathView {
                    root: "~".into(),
                    parts: split_parts(rest),
                    rooted: false,
                };
            }
        }
    }
    let b = cwd.as_bytes();
    if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        let drive = format!("{}:", (b[0] as char).to_ascii_uppercase());
        return PathView {
            root: drive,
            parts: split_parts(&cwd[2..]),
            rooted: false,
        };
    }
    if let Some(unc) = cwd.strip_prefix("//") {
        let mut parts = split_parts(unc);
        let server = if parts.is_empty() {
            String::new()
        } else {
            parts.remove(0)
        };
        return PathView {
            root: format!("//{server}"),
            parts,
            rooted: false,
        };
    }
    PathView {
        root: String::new(),
        parts: split_parts(&cwd),
        rooted: cwd.starts_with('/'),
    }
}

/// First character of a segment, keeping a leading dot (`.config` becomes `.c`).
fn abbreviate(part: &str) -> String {
    let mut it = part.chars();
    match (it.next(), it.next()) {
        (Some('.'), Some(c)) => format!(".{c}"),
        (Some(c), _) => c.to_string(),
        _ => String::new(),
    }
}

fn join(view: &PathView, parts: &[String], sep: &str) -> String {
    let mut s = view.root.clone();
    for p in parts {
        if !s.is_empty() || view.rooted || !view.root.is_empty() {
            s.push_str(sep);
        }
        s.push_str(p);
    }
    if parts.is_empty() && (view.rooted || view.root.ends_with(':')) {
        s.push_str(sep);
    }
    s
}

/// The text shown for `view`.
pub fn render(view: &PathView, style: PathStyle, max_length: usize, sep: &str) -> String {
    let n = view.parts.len();
    match style {
        PathStyle::Full => join(view, &view.parts, sep),
        PathStyle::Folder => match view.parts.last() {
            Some(last) => last.clone(),
            None => join(view, &[], sep),
        },
        PathStyle::Short => {
            let mut parts = view.parts.clone();
            let mut i = 0;
            while str_width(&join(view, &parts, sep)) > max_length && i + 1 < n {
                parts[i] = abbreviate(&parts[i]);
                i += 1;
            }
            let shortened = join(view, &parts, sep);
            if str_width(&shortened) <= max_length || n < 2 {
                return shortened;
            }
            // Still too long: keep only the last segment behind an ellipsis.
            let tail = format!("…{sep}{}", parts[n - 1]);
            if str_width(&tail) < str_width(&shortened) {
                tail
            } else {
                shortened
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn short(cwd: &str, home: Option<&str>, max: usize) -> String {
        render(&parse(cwd, home), PathStyle::Short, max, "/")
    }

    #[test]
    fn home_becomes_tilde() {
        assert_eq!(short("/home/u", Some("/home/u"), 40), "~");
        assert_eq!(short("/home/u/src/x", Some("/home/u"), 40), "~/src/x");
        assert_eq!(short("/home/user2/x", Some("/home/u"), 40), "/home/user2/x");
        assert_eq!(
            short("C:\\Users\\Joao\\src", Some("c:\\users\\joao"), 40),
            "~/src"
        );
    }

    #[test]
    fn shortens_leftmost_segments_first_and_only_as_needed() {
        let cwd = "/home/u/src/rust/rusty-terminal";
        assert_eq!(short(cwd, Some("/home/u"), 40), "~/src/rust/rusty-terminal");
        assert_eq!(short(cwd, Some("/home/u"), 23), "~/s/rust/rusty-terminal");
        assert_eq!(short(cwd, Some("/home/u"), 20), "~/s/r/rusty-terminal");
        assert_eq!(short(cwd, Some("/home/u"), 3), "…/rusty-terminal");
    }

    #[test]
    fn dot_directories_keep_their_dot() {
        assert_eq!(
            short("/home/u/.config/nvim/lua/plugins", Some("/home/u"), 16),
            "~/.c/n/l/plugins"
        );
    }

    #[test]
    fn windows_drives_and_unc() {
        assert_eq!(
            short("c:\\Windows\\System32", None, 40),
            "C:/Windows/System32"
        );
        assert_eq!(short("C:\\", None, 40), "C:/");
        assert_eq!(short("\\\\?\\C:\\a\\b", None, 40), "C:/a/b");
        assert_eq!(short("\\\\srv\\share\\dir", None, 40), "//srv/share/dir");
        assert_eq!(
            render(&parse("C:\\a\\b", None), PathStyle::Full, 1, "\\"),
            "C:\\a\\b"
        );
    }

    #[test]
    fn unix_root_and_styles() {
        assert_eq!(short("/", None, 40), "/");
        assert_eq!(short("/usr/lib", None, 40), "/usr/lib");
        let v = parse("/home/u/a/b", Some("/home/u"));
        assert_eq!(render(&v, PathStyle::Folder, 40, "/"), "b");
        assert_eq!(render(&parse("/", None), PathStyle::Folder, 40, "/"), "/");
        assert_eq!(render(&v, PathStyle::Full, 1, "/"), "~/a/b");
    }

    #[test]
    fn wide_characters_count_two_cells() {
        // "~/日本語/ação/x" is 15 cells wide, so the leftmost segment is shortened first.
        let cwd = "/home/u/日本語/ação/x";
        assert_eq!(short(cwd, Some("/home/u"), 13), "~/日/ação/x");
        assert_eq!(short(cwd, Some("/home/u"), 40), "~/日本語/ação/x");
    }
}
