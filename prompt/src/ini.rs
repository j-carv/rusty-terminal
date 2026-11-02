//! The INI-like format shared by themes and the prompt config (same style as Rusty's `config.ini`).
//!
//! - `#` or `;` starts a comment, alone on a line or after a value (after whitespace). A value that
//!   itself starts with `#` is a colour (`#rrggbb`).
//! - `[name]` opens a section; `key = value`.
//! - Values are `"text"` (escapes `\" \\ \n \t \r \e \u{XXXX}`) or bare words, numbers, colours.

use std::fmt;

/// A parse error with its 1-based line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    /// Line number (1-based); 0 when not tied to a line.
    pub line: usize,
    /// What is wrong.
    pub message: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line == 0 {
            write!(f, "{}", self.message)
        } else {
            write!(f, "line {}: {}", self.line, self.message)
        }
    }
}

impl std::error::Error for ParseError {}

/// One `key = value` entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Key, lowercase.
    pub key: String,
    /// Value, unquoted and unescaped.
    pub value: String,
    /// Line it came from (0 when merged from code).
    pub line: usize,
}

/// A `[section]`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Section {
    /// Name, lowercase.
    pub name: String,
    /// Entries in file order.
    pub entries: Vec<Entry>,
}

impl Section {
    /// Last value of `key`.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries
            .iter()
            .rev()
            .find(|e| e.key == key)
            .map(|e| e.value.as_str())
    }
}

/// A parsed file.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Ini {
    /// Sections in file order (a name may appear more than once; lookups merge them).
    pub sections: Vec<Section>,
}

impl Ini {
    /// Parses `text`.
    pub fn parse(text: &str) -> Result<Ini, ParseError> {
        let mut ini = Ini::default();
        let mut current: Option<usize> = None;
        for (i, raw) in text.lines().enumerate() {
            let line_no = i + 1;
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            let err = |message: &str| ParseError {
                line: line_no,
                message: message.to_string(),
            };
            if let Some(rest) = line.strip_prefix('[') {
                let name = rest
                    .strip_suffix(']')
                    .ok_or_else(|| err("section header without `]`"))?;
                let name = name.trim().to_ascii_lowercase();
                if name.is_empty() {
                    return Err(err("empty section name"));
                }
                ini.sections.push(Section {
                    name,
                    entries: Vec::new(),
                });
                current = Some(ini.sections.len() - 1);
                continue;
            }
            let (key, value) = line
                .split_once('=')
                .ok_or_else(|| err("expected `key = value`"))?;
            let key = key.trim().to_ascii_lowercase();
            if key.is_empty()
                || !key
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            {
                return Err(err("invalid key"));
            }
            let value = parse_value(value).map_err(|m| err(&m))?;
            let idx = current.ok_or_else(|| err("key outside of any section"))?;
            ini.sections[idx].entries.push(Entry {
                key,
                value,
                line: line_no,
            });
        }
        Ok(ini)
    }

    /// Last value of `section.key` across all sections with that name.
    pub fn get(&self, section: &str, key: &str) -> Option<&str> {
        self.sections
            .iter()
            .rev()
            .filter(|s| s.name == section)
            .find_map(|s| s.get(key))
    }

    /// Entries of every section called `section`, in order.
    pub fn entries<'a>(&'a self, section: &'a str) -> impl Iterator<Item = &'a Entry> {
        self.sections
            .iter()
            .filter(move |s| s.name == section)
            .flat_map(|s| s.entries.iter())
    }

    /// Appends the sections of `over`, so its values win lookups.
    pub fn merge(&mut self, over: &Ini) {
        self.sections.extend(over.sections.iter().cloned());
    }

    /// Sets (appends) one value programmatically.
    pub fn set(&mut self, section: &str, key: &str, value: &str) {
        self.sections.push(Section {
            name: section.to_string(),
            entries: vec![Entry {
                key: key.to_string(),
                value: value.to_string(),
                line: 0,
            }],
        });
    }
}

/// Parses the right-hand side of `key = value`.
fn parse_value(raw: &str) -> Result<String, String> {
    let raw = raw.trim();
    if let Some(rest) = raw.strip_prefix('"') {
        let mut out = String::new();
        let mut chars = rest.chars();
        loop {
            match chars.next() {
                None => return Err("unterminated string".into()),
                Some('"') => break,
                Some('\\') => out.push(escape(&mut chars)?),
                Some(c) => out.push(c),
            }
        }
        let tail = chars.as_str().trim();
        if !(tail.is_empty() || tail.starts_with('#') || tail.starts_with(';')) {
            return Err("unexpected text after the closing quote".into());
        }
        return Ok(out);
    }
    // A leading `#` is a colour; elsewhere a comment starts at whitespace followed by `#` or `;`.
    let start = usize::from(raw.starts_with('#'));
    let mut end = raw.len();
    let bytes = raw.as_bytes();
    for i in start..raw.len() {
        if (bytes[i] == b'#' || bytes[i] == b';') && i > 0 && bytes[i - 1].is_ascii_whitespace() {
            end = i;
            break;
        }
    }
    Ok(raw[..end].trim_end().to_string())
}

fn escape(chars: &mut std::str::Chars<'_>) -> Result<char, String> {
    match chars.next() {
        Some('n') => Ok('\n'),
        Some('t') => Ok('\t'),
        Some('r') => Ok('\r'),
        Some('e') => Ok('\u{1b}'),
        Some('"') => Ok('"'),
        Some('\\') => Ok('\\'),
        Some('u') => {
            if chars.next() != Some('{') {
                return Err("expected `{` after \\u".into());
            }
            let mut hex = String::new();
            for c in chars.by_ref() {
                if c == '}' {
                    break;
                }
                hex.push(c);
            }
            u32::from_str_radix(&hex, 16)
                .ok()
                .and_then(char::from_u32)
                .ok_or_else(|| format!("bad \\u{{{hex}}} escape"))
        }
        other => Err(format!(
            "unknown escape `\\{}`",
            other.map_or(String::new(), String::from)
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sections_keys_and_comments() {
        let ini = Ini::parse(
            "# top\n[Theme]\nname = rusty ; trailing\nbg = #E8743B\nfg = #112233 # c\nicon = \"a # b\"\nn = 42\n\n[git]\nahead = \"\\u{21e1}\"\n",
        )
        .unwrap();
        assert_eq!(ini.get("theme", "name"), Some("rusty"));
        assert_eq!(ini.get("theme", "bg"), Some("#E8743B"));
        assert_eq!(ini.get("theme", "fg"), Some("#112233"));
        assert_eq!(ini.get("theme", "icon"), Some("a # b"));
        assert_eq!(ini.get("theme", "n"), Some("42"));
        assert_eq!(ini.get("git", "ahead"), Some("\u{21e1}"));
        assert_eq!(ini.get("git", "missing"), None);
    }

    #[test]
    fn escapes() {
        let ini = Ini::parse("[s]\na = \"x\\ty\\n\\\"q\\\"\\\\\\e\"\n").unwrap();
        assert_eq!(ini.get("s", "a"), Some("x\ty\n\"q\"\\\u{1b}"));
    }

    #[test]
    fn errors_carry_the_line() {
        assert_eq!(Ini::parse("[s]\nnonsense\n").unwrap_err().line, 2);
        assert_eq!(Ini::parse("k = v\n").unwrap_err().line, 1);
        assert!(Ini::parse("[s]\na = \"open\n").is_err());
        assert!(Ini::parse("[s\n").is_err());
        assert!(Ini::parse("[s]\na = \"x\\q\"\n").is_err());
        assert!(Ini::parse("[s]\na = \"x\" junk\n").is_err());
    }

    #[test]
    fn merge_lets_the_override_win_per_key() {
        let mut base = Ini::parse("[path]\nmax_length = 20\nicon = a\n").unwrap();
        base.merge(&Ini::parse("[path]\nmax_length = 40\n").unwrap());
        assert_eq!(base.get("path", "max_length"), Some("40"));
        assert_eq!(base.get("path", "icon"), Some("a"));
    }

    #[test]
    fn repeated_sections_are_merged_in_lookups() {
        let ini = Ini::parse("[a]\nx = 1\n[b]\ny = 2\n[a]\nz = 3\n").unwrap();
        assert_eq!(ini.get("a", "x"), Some("1"));
        assert_eq!(ini.get("a", "z"), Some("3"));
        assert_eq!(ini.entries("a").count(), 2);
    }
}
