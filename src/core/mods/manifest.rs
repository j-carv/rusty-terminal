//! Parser for a mod's `mod.ini` manifest.
//!
//! The syntax is the config file's: `#` or `;` starts a comment line, `key = value` assigns, and
//! a value is either a `"quoted"` string (escapes `\" \\ \n \t \r`) or a bare word that runs to a
//! `#` or `;`, so `permissions = clipboard, spawn` works without quotes. The only sections are
//! `[setting.<key>]`, one per setting the mod declares (`super::settings`). Unknown keys,
//! repeated keys and bad values are errors, each reported with its line, so a typo shows up at
//! install time instead of being ignored.
//!
//! | key | value | default |
//! | --- | --- | --- |
//! | `name` | text, 1 to 48 bytes | required |
//! | `version` | one to three dot-separated numbers, such as `1.2.0` | required |
//! | `author` | text, up to 64 bytes | empty |
//! | `description` | text, up to 200 bytes | empty |
//! | `main` | relative path ending in `.luau`, such as `init.luau` | required |
//! | `api` | `1`, the only API this build provides | required |
//! | `permissions` | comma-separated `clipboard`, `fs_read`, `spawn`, `pane_text` | none |
//! | `memory_mb` | 1 to 64: the memory cap of the mod's VM | 8 |
//! | `time_ms` | 1 to 200: the time budget of one callback | 20 |

use super::actions::{Permission, Permissions};
use super::settings::{self, Setting, SETTINGS_MAX};
use std::fmt;

/// The only API version this build provides.
pub const API_VERSION: u32 = 1;
/// Memory cap when `memory_mb` is absent.
pub const DEFAULT_MEMORY_MB: u32 = 8;
/// Largest value of `memory_mb`.
pub const MAX_MEMORY_MB: u32 = 64;
/// Time budget of one callback when `time_ms` is absent.
pub const DEFAULT_TIME_MS: u32 = 20;
/// Largest value of `time_ms`.
pub const MAX_TIME_MS: u32 = 200;

const NAME_MAX: usize = 48;
const VERSION_MAX: usize = 32;
const AUTHOR_MAX: usize = 64;
const DESCRIPTION_MAX: usize = 200;
const MAIN_MAX: usize = 128;

/// A parsed, validated manifest.
#[derive(Clone, Debug, PartialEq)]
pub struct Manifest {
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    /// Entry script, relative to the mod's folder.
    pub main: String,
    pub api: u32,
    pub permissions: Permissions,
    pub memory_mb: u32,
    pub time_ms: u32,
    /// The settings declared in `[setting.<key>]` sections, in file order.
    pub settings: Vec<Setting>,
}

/// A problem in `mod.ini`. `line` is 1-based; 0 means the file as a whole, as for a missing key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManifestError {
    pub line: usize,
    pub message: String,
}

impl fmt::Display for ManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line == 0 {
            write!(f, "mod.ini: {}", self.message)
        } else {
            write!(f, "mod.ini line {}: {}", self.line, self.message)
        }
    }
}

/// Parses `text` as a manifest. Returns every error found, not only the first.
pub fn parse(text: &str) -> Result<Manifest, Vec<ManifestError>> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut checker = Checker::default();
    for (index, raw) in text.lines().enumerate() {
        checker.line(index + 1, raw.trim());
    }
    checker.finish()
}

/// The keys a manifest may have, with their names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Key {
    Name,
    Version,
    Author,
    Description,
    Main,
    Api,
    Permissions,
    MemoryMb,
    TimeMs,
}

const KEYS: [(&str, Key); 9] = [
    ("name", Key::Name),
    ("version", Key::Version),
    ("author", Key::Author),
    ("description", Key::Description),
    ("main", Key::Main),
    ("api", Key::Api),
    ("permissions", Key::Permissions),
    ("memory_mb", Key::MemoryMb),
    ("time_ms", Key::TimeMs),
];

impl Key {
    fn from_name(name: &str) -> Option<Key> {
        KEYS.iter().find(|(n, _)| *n == name).map(|(_, key)| *key)
    }

    fn name(self) -> &'static str {
        KEYS.iter()
            .find(|(_, key)| *key == self)
            .map_or("?", |(name, _)| *name)
    }
}

/// One assignment that named a known key.
struct Entry {
    key: Key,
    line: usize,
    value: String,
}

/// The lines of one section: line number, name and value.
type Lines = Vec<(usize, String, String)>;

#[derive(Default)]
struct Checker {
    /// Assignments in file order.
    entries: Vec<Entry>,
    errors: Vec<ManifestError>,
    /// The `[setting.<key>]` sections: the key and its `(line, name, value)` assignments.
    sections: Vec<(String, Lines)>,
    /// Lines go to the last section (`false` before the first one and inside a bad one).
    in_section: Option<bool>,
}

impl Checker {
    /// `text` is the line, trimmed.
    fn line(&mut self, number: usize, text: &str) {
        if text.is_empty() || text.starts_with('#') || text.starts_with(';') {
            return;
        }
        if text.starts_with('[') {
            self.in_section = Some(self.section(number, text));
            return;
        }
        match (assignment(text), self.in_section) {
            (Ok((name, value)), None) => self.assign(number, name, value),
            (Ok((name, value)), Some(true)) => {
                if let Some((_, entries)) = self.sections.last_mut() {
                    entries.push((number, name.to_string(), value));
                }
            }
            // The section itself was already reported.
            (Ok(_), Some(false)) => {}
            (Err(message), _) => self.error(number, message),
        }
    }

    /// Opens the section on line `number`. False when it is not a setting that can be read.
    fn section(&mut self, number: usize, text: &str) -> bool {
        let key = text
            .strip_prefix("[setting.")
            .and_then(|rest| rest.strip_suffix(']'));
        let problem = match key {
            None => "the only sections of mod.ini are [setting.<key>]".to_string(),
            Some(key) if !settings::valid_key(key) => format!("`{key}` is not a setting key"),
            Some(key) if self.sections.iter().any(|(k, _)| k == key) => {
                format!("duplicate setting `{key}`")
            }
            Some(_) if self.sections.len() >= SETTINGS_MAX => {
                format!("more than {SETTINGS_MAX} settings")
            }
            Some(key) => {
                self.sections.push((key.to_string(), Vec::new()));
                return true;
            }
        };
        self.error(number, problem);
        false
    }

    fn settings(&mut self) -> Vec<Setting> {
        let mut out = Vec::new();
        for (key, entries) in std::mem::take(&mut self.sections) {
            match settings::build(&key, &entries) {
                Ok(setting) => out.push(setting),
                Err(problems) => {
                    for (line, message) in problems {
                        self.error(line, message);
                    }
                }
            }
        }
        out
    }

    fn assign(&mut self, line: usize, name: &str, value: String) {
        let Some(key) = Key::from_name(name) else {
            self.error(line, format!("unknown key `{name}`"));
            return;
        };
        let first = self.entries.iter().find(|e| e.key == key).map(|e| e.line);
        if let Some(first) = first {
            let message = format!("duplicate key `{name}` (first set on line {first})");
            self.error(line, message);
            return;
        }
        self.entries.push(Entry { key, line, value });
    }

    fn error(&mut self, line: usize, message: String) {
        self.errors.push(ManifestError { line, message });
    }

    fn reject(&mut self, line: usize, key: Key, rule: &str) {
        self.error(line, format!("`{}` {rule}", key.name()));
    }

    fn finish(mut self) -> Result<Manifest, Vec<ManifestError>> {
        let manifest = self.build();
        if self.errors.is_empty() {
            Ok(manifest)
        } else {
            Err(self.errors)
        }
    }

    /// Builds the manifest from the assignments. Bad or missing values are reported and
    /// replaced by defaults, so every problem in the file is found in one pass.
    fn build(&mut self) -> Manifest {
        let name = self.text(Key::Name, true, NAME_MAX).map(|(_, v)| v);
        let version = self.version();
        let author = self.text(Key::Author, false, AUTHOR_MAX).map(|(_, v)| v);
        let description = self
            .text(Key::Description, false, DESCRIPTION_MAX)
            .map(|(_, v)| v);
        let main = self.main();
        let api = self.api();
        let permissions = self.permissions();
        let memory_mb = self.number(Key::MemoryMb, 1, MAX_MEMORY_MB);
        let time_ms = self.number(Key::TimeMs, 1, MAX_TIME_MS);
        let settings = self.settings();
        Manifest {
            name: name.unwrap_or_default(),
            version: version.unwrap_or_default(),
            author: author.unwrap_or_default(),
            description: description.unwrap_or_default(),
            main: main.unwrap_or_default(),
            api: api.unwrap_or(API_VERSION),
            permissions,
            memory_mb: memory_mb.unwrap_or(DEFAULT_MEMORY_MB),
            time_ms: time_ms.unwrap_or(DEFAULT_TIME_MS),
            settings,
        }
    }

    /// The assignment for `key`. A missing required key is an error on line 0.
    fn take(&mut self, key: Key, required: bool) -> Option<(usize, String)> {
        let found = self
            .entries
            .iter()
            .find(|e| e.key == key)
            .map(|e| (e.line, e.value.clone()));
        if found.is_none() && required {
            self.error(0, format!("missing required key `{}`", key.name()));
        }
        found
    }

    /// Text of at most `max` bytes with no control characters. Returns the line with it.
    fn text(&mut self, key: Key, required: bool, max: usize) -> Option<(usize, String)> {
        let (line, value) = self.take(key, required)?;
        let problem = if value.is_empty() && required {
            "must not be empty"
        } else if value.len() > max {
            "is too long"
        } else if value.chars().any(char::is_control) {
            "contains a control character"
        } else {
            return Some((line, value));
        };
        self.reject(line, key, problem);
        None
    }

    fn version(&mut self) -> Option<String> {
        let (line, value) = self.text(Key::Version, true, VERSION_MAX)?;
        if valid_version(&value) {
            Some(value)
        } else {
            let rule = "must be one to three dot-separated numbers, such as 1.2.0";
            self.reject(line, Key::Version, rule);
            None
        }
    }

    fn main(&mut self) -> Option<String> {
        let (line, value) = self.text(Key::Main, true, MAIN_MAX)?;
        match valid_main(&value) {
            Ok(()) => Some(value),
            Err(rule) => {
                self.reject(line, Key::Main, rule);
                None
            }
        }
    }

    fn api(&mut self) -> Option<u32> {
        let (line, n) = self.number_at(Key::Api, true, 0, u32::MAX)?;
        if n == API_VERSION {
            return Some(n);
        }
        let message = format!("unsupported api {n}, this build provides api {API_VERSION}");
        self.error(line, message);
        None
    }

    fn number(&mut self, key: Key, min: u32, max: u32) -> Option<u32> {
        self.number_at(key, false, min, max).map(|(_, n)| n)
    }

    /// A whole number in `min..=max`, with the line it was on.
    fn number_at(&mut self, key: Key, required: bool, min: u32, max: u32) -> Option<(usize, u32)> {
        let (line, value) = self.take(key, required)?;
        match decimal(&value) {
            Some(n) if (min..=max).contains(&n) => Some((line, n)),
            Some(_) => {
                let rule = format!("must be from {min} to {max}");
                self.error(line, format!("`{}` {rule}", key.name()));
                None
            }
            None => {
                self.reject(line, key, "must be a whole number");
                None
            }
        }
    }

    fn permissions(&mut self) -> Permissions {
        let mut granted = Permissions::default();
        let Some((line, value)) = self.take(Key::Permissions, false) else {
            return granted;
        };
        if value.trim().is_empty() {
            return granted;
        }
        for item in value.split(',') {
            let name = item.trim();
            if let Some(permission) = Permission::from_name(name) {
                granted = granted.with(permission);
            } else if name.is_empty() {
                self.reject(line, Key::Permissions, "has an empty permission name");
            } else {
                let known: Vec<&str> = Permission::ALL.iter().map(|p| p.name()).collect();
                let rule = format!(
                    "has an unknown permission `{name}` (known: {})",
                    known.join(", ")
                );
                self.reject(line, Key::Permissions, &rule);
            }
        }
        granted
    }
}

/// Splits `text` (trimmed, not a comment or a section) into its key and value.
fn assignment(text: &str) -> Result<(&str, String), String> {
    let Some((name, rest)) = text.split_once('=') else {
        return Err("expected `key = value`".into());
    };
    let name = name.trim_end();
    if name.is_empty() {
        return Err("missing key before `=`".into());
    }
    Ok((name, value(rest.trim_start())?))
}

/// The value at the start of `s`: a quoted string, or a bare word up to a comment.
fn value(s: &str) -> Result<String, String> {
    if let Some(body) = s.strip_prefix('"') {
        let (text, rest) = quoted(body)?;
        if !is_blank_or_comment(rest) {
            return Err("unexpected text after the value".into());
        }
        return Ok(text);
    }
    let word = s[..comment_start(s)].trim_end();
    if word.is_empty() {
        return Err("missing value".into());
    }
    Ok(word.to_string())
}

/// Where the comment of bare value `s` starts: at a `#` or `;` that begins it or follows a
/// blank. A `#` followed by a hex digit at the very start is a colour (`#e8743b`), not a comment.
fn comment_start(s: &str) -> usize {
    let bytes = s.as_bytes();
    let colour = bytes.first() == Some(&b'#') && bytes.get(1).is_some_and(u8::is_ascii_hexdigit);
    let mut after_blank = !colour;
    for (at, &b) in bytes.iter().enumerate() {
        if after_blank && (b == b'#' || b == b';') {
            return at;
        }
        after_blank = b == b' ' || b == b'\t';
    }
    s.len()
}

/// Reads a quoted string whose opening quote is already consumed. Returns the text and what
/// follows the closing quote.
fn quoted(body: &str) -> Result<(String, &str), String> {
    let mut out = String::new();
    let mut chars = body.char_indices();
    while let Some((at, c)) = chars.next() {
        match c {
            '"' => return Ok((out, &body[at + 1..])),
            '\\' => {
                let Some((_, escaped)) = chars.next() else {
                    break;
                };
                out.push(match escaped {
                    '"' => '"',
                    '\\' => '\\',
                    'n' => '\n',
                    't' => '\t',
                    'r' => '\r',
                    other => return Err(format!("invalid escape `\\{other}`")),
                });
            }
            _ => out.push(c),
        }
    }
    Err("unterminated string".into())
}

fn is_blank_or_comment(rest: &str) -> bool {
    let rest = rest.trim();
    rest.is_empty() || rest.starts_with('#') || rest.starts_with(';')
}

/// One to three dot-separated parts, each a run of at most nine digits.
fn valid_version(version: &str) -> bool {
    version.split('.').count() <= 3
        && version.split('.').all(|part| {
            !part.is_empty() && part.len() <= 9 && part.bytes().all(|b| b.is_ascii_digit())
        })
}

/// A relative, forward-slashed path to a `.luau` file that stays inside the mod's folder.
fn valid_main(path: &str) -> Result<(), &'static str> {
    if !path.ends_with(".luau") || path.len() == ".luau".len() {
        return Err("must be a file name ending in .luau");
    }
    if path.starts_with('/') || path.contains('\\') || path.contains(':') {
        return Err("must be a relative path with forward slashes");
    }
    if path.split('/').any(|part| part.is_empty() || part == "..") {
        return Err("must not contain empty or `..` parts");
    }
    Ok(())
}

/// The file a `require("name")` reads, relative to the mod's folder: `name.luau`. A name is
/// parts of `a-z`, `0-9`, `_` and `-` joined by `/`, at most 64 bytes, with no empty part. Anything
/// else (a dot, a `..`, a backslash) is refused, so a require stays inside the folder.
pub fn module_file(name: &str) -> Option<String> {
    let allowed = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-';
    let ok = name.len() <= 64
        && name
            .split('/')
            .all(|part| !part.is_empty() && part.bytes().all(allowed));
    ok.then(|| format!("{name}.luau"))
}

/// Digits only, at most nine of them, so the value always fits in a `u32`.
fn decimal(text: &str) -> Option<u32> {
    if text.is_empty() || text.len() > 9 || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The four keys every manifest needs.
    const REQUIRED: &str = "name = \"Git\"\nversion = \"1.0\"\nmain = init.luau\napi = 1\n";

    fn with(extra: &str) -> String {
        format!("{REQUIRED}{extra}")
    }

    fn errors_of(text: &str) -> Vec<ManifestError> {
        match parse(text) {
            Ok(manifest) => panic!("expected errors, got {manifest:?}"),
            Err(errors) => errors,
        }
    }

    /// Asserts that some error sits on `line` and mentions `needle`.
    fn fails_at(text: &str, line: usize, needle: &str) {
        let errors = errors_of(text);
        assert!(
            errors
                .iter()
                .any(|e| e.line == line && e.message.contains(needle)),
            "wanted line {line} with `{needle}`, got {errors:?}"
        );
    }

    fn fails_on_line_5(extra: &str, needle: &str) {
        fails_at(&with(extra), 5, needle);
    }

    #[test]
    fn a_minimal_manifest_gets_the_defaults() {
        let manifest = parse(REQUIRED).unwrap();
        assert_eq!(manifest.name, "Git");
        assert_eq!(manifest.version, "1.0");
        assert_eq!(manifest.author, "");
        assert_eq!(manifest.description, "");
        assert_eq!(manifest.main, "init.luau");
        assert_eq!(manifest.api, 1);
        assert_eq!(manifest.permissions, Permissions::default());
        assert_eq!(manifest.memory_mb, DEFAULT_MEMORY_MB);
        assert_eq!(manifest.time_ms, DEFAULT_TIME_MS);
    }

    #[test]
    fn every_key_is_read() {
        let text = "\
# A full manifest.
name = \"Tab git status\"   ; the name
version = 2.10.3
author = \"Ana # Lima\"
description = Shows the branch in the tab bar
main = src/init.luau
api = 1
permissions = clipboard, fs_read,spawn   # three of them
memory_mb = 64
time_ms = 200
";
        let manifest = parse(text).unwrap();
        assert_eq!(manifest.name, "Tab git status");
        assert_eq!(manifest.version, "2.10.3");
        assert_eq!(manifest.author, "Ana # Lima");
        assert_eq!(manifest.description, "Shows the branch in the tab bar");
        assert_eq!(manifest.main, "src/init.luau");
        assert!(manifest.permissions.has(Permission::Clipboard));
        assert!(manifest.permissions.has(Permission::FsRead));
        assert!(manifest.permissions.has(Permission::Spawn));
        assert_eq!(manifest.memory_mb, 64);
        assert_eq!(manifest.time_ms, 200);
    }

    #[test]
    fn a_bom_and_crlf_line_endings_are_accepted() {
        let text = format!("\u{feff}{}", REQUIRED.replace('\n', "\r\n"));
        assert_eq!(parse(&text).unwrap().name, "Git");
    }

    #[test]
    fn comments_and_blank_lines_are_skipped() {
        let text = format!("\n# one\n; two\n\n{REQUIRED}\n# done\n");
        assert!(parse(&text).is_ok());
    }

    #[test]
    fn a_hash_inside_quotes_is_text_and_after_quotes_a_comment() {
        let manifest = parse(&with("author = \"a # b\" # note\n")).unwrap();
        assert_eq!(manifest.author, "a # b");
        let manifest = parse(&with("author = a # b\n")).unwrap();
        assert_eq!(manifest.author, "a");
    }

    #[test]
    fn quoted_escapes_are_resolved() {
        let manifest = parse(&with("description = \"say \\\"hi\\\" \\\\\"\n")).unwrap();
        assert_eq!(manifest.description, "say \"hi\" \\");
    }

    #[test]
    fn a_missing_required_key_is_reported_on_line_zero() {
        for key in ["name", "version", "main", "api"] {
            let text: String = REQUIRED
                .lines()
                .filter(|l| !l.starts_with(key))
                .map(|l| format!("{l}\n"))
                .collect();
            let errors = errors_of(&text);
            assert!(
                errors
                    .iter()
                    .any(|e| e.line == 0 && e.message == format!("missing required key `{key}`")),
                "{key}: {errors:?}"
            );
        }
    }

    #[test]
    fn an_empty_file_reports_every_missing_required_key() {
        let errors = errors_of("");
        assert_eq!(errors.len(), 4);
        assert!(errors.iter().all(|e| e.line == 0));
    }

    #[test]
    fn an_unknown_key_is_an_error() {
        fails_on_line_5("colour = red\n", "unknown key `colour`");
        fails_on_line_5("Name = x\n", "unknown key `Name`");
    }

    #[test]
    fn a_repeated_key_is_an_error_naming_the_first_line() {
        fails_at(
            &with("name = \"Again\"\n"),
            5,
            "duplicate key `name` (first set on line 1)",
        );
    }

    #[test]
    fn a_bare_value_may_be_a_colour_and_a_comment_needs_a_blank_before_it() {
        assert_eq!(value("#e8743b").as_deref(), Ok("#e8743b"));
        assert_eq!(value("#e8743b # the accent").as_deref(), Ok("#e8743b"));
        assert_eq!(value("plain ; note").as_deref(), Ok("plain"));
        assert_eq!(value("a#b;c").as_deref(), Ok("a#b;c"));
        assert!(value("# only a comment").is_err());
        assert!(value("; only a comment").is_err());
    }

    #[test]
    fn sections_other_than_settings_are_an_error() {
        fails_on_line_5(
            "[limits]\n",
            "the only sections of mod.ini are [setting.<key>]",
        );
        fails_on_line_5("[setting.Bad-Key]\n", "is not a setting key");
        // The keys of a refused section are not read as keys of the manifest.
        let errors = errors_of(&with("[limits]\nname = x\n"));
        assert_eq!(errors.len(), 1, "{errors:?}");
    }

    #[test]
    fn settings_are_read_from_their_sections() {
        let text = with(
            "[setting.format]\ntype = choice\ndefault = 24h\noptions = 24h, 12h\n\
             label = Time format\ndescription = 24-hour or 12-hour clock.\n\n\
             [setting.show_seconds]\ntype = bool\ndefault = false\nlabel = Seconds\n\
             description = Shows the seconds.\n",
        );
        let manifest = parse(&text).unwrap();
        let keys: Vec<&str> = manifest.settings.iter().map(|s| s.key.as_str()).collect();
        assert_eq!(keys, ["format", "show_seconds"]);
        assert_eq!(manifest.settings[0].label, "Time format");
        // A problem inside a section is reported on its own line.
        fails_at(
            &with("[setting.n]\ntype = int\ndefault = x\nlabel = N\ndescription = D\n"),
            7,
            "whole number",
        );
        fails_at(
            &with("[setting.a]\ntype = bool\ndefault = true\nlabel = A\ndescription = D\n[setting.a]\n"),
            10,
            "duplicate setting `a`",
        );
    }

    #[test]
    fn a_line_without_an_equals_sign_is_an_error() {
        fails_on_line_5("just words\n", "expected `key = value`");
    }

    #[test]
    fn a_key_missing_before_the_equals_sign_is_an_error() {
        fails_on_line_5("= value\n", "missing key before `=`");
    }

    #[test]
    fn a_missing_value_is_an_error() {
        fails_on_line_5("author =\n", "missing value");
        fails_on_line_5("author = # only a comment\n", "missing value");
    }

    #[test]
    fn an_unterminated_string_is_an_error() {
        fails_on_line_5("author = \"abc\n", "unterminated string");
        fails_on_line_5("author = \"abc\\\"\n", "unterminated string");
        fails_on_line_5("author = \"abc\\", "unterminated string");
    }

    #[test]
    fn an_invalid_escape_is_an_error() {
        fails_on_line_5("author = \"a\\q\"\n", "invalid escape `\\q`");
    }

    #[test]
    fn text_after_a_quoted_value_is_an_error() {
        fails_on_line_5("author = \"a\" b\n", "unexpected text after the value");
    }

    #[test]
    fn control_characters_in_text_are_an_error() {
        fails_at(
            "name = \"a\\nb\"\nversion = 1\nmain = a.luau\napi = 1\n",
            1,
            "control character",
        );
    }

    #[test]
    fn name_length_is_limited_to_48_bytes() {
        let ok = format!(
            "name = {}\nversion = 1\nmain = a.luau\napi = 1\n",
            "x".repeat(48)
        );
        assert_eq!(parse(&ok).unwrap().name.len(), 48);
        let long = format!(
            "name = {}\nversion = 1\nmain = a.luau\napi = 1\n",
            "x".repeat(49)
        );
        fails_at(&long, 1, "`name` is too long");
    }

    #[test]
    fn an_empty_name_is_an_error() {
        fails_at(
            "name = \"\"\nversion = 1\nmain = a.luau\napi = 1\n",
            1,
            "`name` must not be empty",
        );
    }

    #[test]
    fn author_and_description_have_their_own_limits() {
        fails_on_line_5(
            &format!("author = {}\n", "a".repeat(65)),
            "`author` is too long",
        );
        fails_on_line_5(
            &format!("description = {}\n", "a".repeat(201)),
            "`description` is too long",
        );
        assert!(parse(&with(&format!("author = {}\n", "a".repeat(64)))).is_ok());
        assert!(parse(&with(&format!("description = {}\n", "a".repeat(200)))).is_ok());
    }

    #[test]
    fn versions_are_one_to_three_numbers() {
        for bad in ["1..0", "a.b", "1.2.3.4", "1234567890", ".1", "1.", "v1"] {
            let text = format!("name = a\nversion = {bad}\nmain = a.luau\napi = 1\n");
            fails_at(&text, 2, "must be one to three dot-separated numbers");
        }
        for good in ["1", "1.2", "10.20.300"] {
            let text = format!("name = a\nversion = {good}\nmain = a.luau\napi = 1\n");
            assert!(parse(&text).is_ok(), "{good}");
        }
    }

    #[test]
    fn main_must_be_a_relative_luau_path_inside_the_mod() {
        for bad in [
            "init.lua",
            ".luau",
            "/init.luau",
            "a\\b.luau",
            "a/../b.luau",
            "a//b.luau",
            "C:x.luau",
            "dir/.luau/",
        ] {
            let text = format!("name = a\nversion = 1\nmain = {bad}\napi = 1\n");
            fails_at(&text, 3, "`main` must");
        }
        let long = format!("{}.luau", "a".repeat(MAIN_MAX));
        fails_at(
            &format!("name = a\nversion = 1\nmain = {long}\napi = 1\n"),
            3,
            "`main` is too long",
        );
    }

    #[test]
    fn main_in_a_subfolder_is_fine() {
        assert_eq!(parse(&with("")).unwrap().main, "init.luau");
        let text = "name = a\nversion = 1\nmain = scripts/x/init.luau\napi = 1\n";
        assert_eq!(parse(text).unwrap().main, "scripts/x/init.luau");
    }

    #[test]
    fn an_unsupported_api_is_an_error() {
        fails_at(
            "name = a\nversion = 1\nmain = a.luau\napi = 2\n",
            4,
            "unsupported api 2",
        );
        fails_at(
            "name = a\nversion = 1\nmain = a.luau\napi = one\n",
            4,
            "`api` must be a whole number",
        );
    }

    #[test]
    fn memory_is_1_to_64_megabytes() {
        fails_on_line_5("memory_mb = 0\n", "`memory_mb` must be from 1 to 64");
        fails_on_line_5("memory_mb = 65\n", "`memory_mb` must be from 1 to 64");
        fails_on_line_5("memory_mb = 8MB\n", "`memory_mb` must be a whole number");
        fails_on_line_5("memory_mb = -8\n", "`memory_mb` must be a whole number");
        assert_eq!(parse(&with("memory_mb = 1\n")).unwrap().memory_mb, 1);
        assert_eq!(parse(&with("memory_mb = 64\n")).unwrap().memory_mb, 64);
    }

    #[test]
    fn the_time_budget_is_1_to_200_milliseconds() {
        fails_on_line_5("time_ms = 0\n", "`time_ms` must be from 1 to 200");
        fails_on_line_5("time_ms = 201\n", "`time_ms` must be from 1 to 200");
        fails_on_line_5("time_ms = 123456789\n", "`time_ms` must be from 1 to 200");
        assert_eq!(parse(&with("time_ms = 200\n")).unwrap().time_ms, 200);
    }

    #[test]
    fn permissions_must_be_known_and_not_empty_items() {
        fails_on_line_5(
            "permissions = net\n",
            "unknown permission `net` (known: clipboard, fs_read, spawn, pane_text)",
        );
        fails_on_line_5("permissions = clipboard,,spawn\n", "empty permission name");
        fails_on_line_5(
            "permissions = clipboard, Spawn\n",
            "unknown permission `Spawn`",
        );
        let manifest = parse(&with("permissions = pane_text, spawn\n")).unwrap();
        assert!(manifest.permissions.has(Permission::PaneText));
        assert!(manifest.permissions.has(Permission::Spawn));
        assert!(!manifest.permissions.has(Permission::Clipboard));
        let manifest = parse(&with("permissions = \"\"\n")).unwrap();
        assert_eq!(manifest.permissions, Permissions::default());
    }

    #[test]
    fn every_error_is_reported_with_its_own_line() {
        let text = "name = a\nversion = 1\nmain = a.luau\napi = 1\ncolour = red\nmemory_mb = 0\ntime_ms = x\n";
        let errors = errors_of(text);
        let lines: Vec<usize> = errors.iter().map(|e| e.line).collect();
        assert_eq!(lines, [5, 6, 7]);
    }

    #[test]
    fn errors_render_with_their_line() {
        let errors = errors_of("name = a\nversion = 1\nmain = a.luau\n");
        assert_eq!(errors[0].to_string(), "mod.ini: missing required key `api`");
        let text = with("colour = red\n");
        let errors = errors_of(&text);
        assert_eq!(
            errors[0].to_string(),
            "mod.ini line 5: unknown key `colour`"
        );
    }

    #[test]
    fn require_names_map_to_files_inside_the_folder() {
        assert_eq!(module_file("util").as_deref(), Some("util.luau"));
        assert_eq!(module_file("lib/x-1_b").as_deref(), Some("lib/x-1_b.luau"));
        for bad in [
            "", "Util", "../x", "a/../b", "/a", "a//b", "a/", "x.y", "a\\b", "a b", "é",
        ] {
            assert_eq!(module_file(bad), None, "{bad:?}");
        }
        assert!(module_file(&"a".repeat(64)).is_some());
        assert_eq!(module_file(&"a".repeat(65)), None);
    }

    #[test]
    fn garbage_never_panics() {
        let samples = [
            "",
            "=",
            "\"",
            "\\",
            "[",
            "[]",
            "a=\"\\",
            "\u{feff}",
            "name=\u{0}\u{1f}",
            "name = \"é€😀\"\nversion = 1.1\nmain = é.luau\napi = 1",
            "\r\n\r\n\r\n",
            "name = a\nname = b\n",
            "api = 99999999999999999999999999",
            "memory_mb = \"\"",
            "time_ms = 1 2 3",
            "permissions = , , ,",
        ];
        for text in samples {
            let _ = parse(text);
        }
        let long = "x".repeat(100_000);
        let _ = parse(&long);
        let _ = parse(&format!("name = \"{long}"));
    }
}
