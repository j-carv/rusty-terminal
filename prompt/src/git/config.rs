//! Reader for git config files (system, global, local): just enough for the prompt.
//! Later files override earlier ones; `include` directives are not followed.

use super::Repo;
use std::fs;
use std::path::PathBuf;

/// Flattened config: `(section, subsection, key, value)` in file order. Section and key are
/// lowercase; the subsection keeps its case.
#[derive(Debug, Default, Clone)]
pub struct Config {
    entries: Vec<(String, Option<String>, String, String)>,
}

impl Config {
    /// Parses one file's text and appends its entries.
    pub fn add_text(&mut self, text: &str) {
        let mut section = String::new();
        let mut sub: Option<String> = None;
        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            if let Some(rest) = line.strip_prefix('[') {
                if let Some(end) = rest.find(']') {
                    (section, sub) = parse_header(&rest[..end]);
                    // `[core] bare = false` on one line.
                    let tail = rest[end + 1..].trim();
                    if !tail.is_empty() {
                        self.add_pair(&section, &sub, tail);
                    }
                }
                continue;
            }
            self.add_pair(&section, &sub, line);
        }
    }

    fn add_pair(&mut self, section: &str, sub: &Option<String>, line: &str) {
        let (key, value) = match line.split_once('=') {
            Some((k, v)) => (k.trim(), parse_value(v)),
            None => (line.trim(), "true".to_string()),
        };
        if !key.is_empty() {
            self.entries.push((
                section.to_string(),
                sub.clone(),
                key.to_ascii_lowercase(),
                value,
            ));
        }
    }

    /// Loads system, global and the repository's own config (lowest precedence first).
    pub fn load(repo: &Repo) -> Config {
        let mut cfg = Config::default();
        for path in global_paths() {
            if let Ok(text) = fs::read_to_string(path) {
                cfg.add_text(&text);
            }
        }
        if let Ok(text) = fs::read_to_string(repo.common_dir.join("config")) {
            cfg.add_text(&text);
        }
        if let Ok(text) = fs::read_to_string(repo.git_dir.join("config.worktree")) {
            cfg.add_text(&text);
        }
        cfg
    }

    /// Last value of `section[.sub].key`.
    pub fn get(&self, section: &str, sub: Option<&str>, key: &str) -> Option<&str> {
        self.entries
            .iter()
            .rev()
            .find(|(s, ss, k, _)| s == section && ss.as_deref() == sub && k == key)
            .map(|e| e.3.as_str())
    }

    /// Every value of a multi-valued key, in order.
    pub fn get_all(&self, section: &str, sub: Option<&str>, key: &str) -> Vec<&str> {
        self.entries
            .iter()
            .filter(|(s, ss, k, _)| s == section && ss.as_deref() == sub && k == key)
            .map(|e| e.3.as_str())
            .collect()
    }

    /// Boolean value (`true/yes/on/1`, `false/no/off/0`); `None` when unset or not a boolean.
    pub fn get_bool(&self, section: &str, sub: Option<&str>, key: &str) -> Option<bool> {
        match self.get(section, sub, key)?.to_ascii_lowercase().as_str() {
            "true" | "yes" | "on" | "1" | "" => Some(true),
            "false" | "no" | "off" | "0" => Some(false),
            _ => None,
        }
    }
}

fn parse_header(inner: &str) -> (String, Option<String>) {
    let inner = inner.trim();
    if let Some((name, rest)) = inner.split_once(char::is_whitespace) {
        let rest = rest.trim();
        let sub = rest
            .strip_prefix('"')
            .and_then(|r| r.strip_suffix('"'))
            .unwrap_or(rest);
        return (name.to_ascii_lowercase(), Some(unescape(sub)));
    }
    match inner.split_once('.') {
        Some((name, sub)) => (name.to_ascii_lowercase(), Some(sub.to_string())),
        None => (inner.to_ascii_lowercase(), None),
    }
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            if let Some(n) = it.next() {
                out.push(n);
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Strips comments and quotes from a value.
fn parse_value(raw: &str) -> String {
    let mut out = String::new();
    let mut in_quotes = false;
    let mut chars = raw.trim().chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => in_quotes = !in_quotes,
            '\\' => match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(o) => out.push(o),
                None => {}
            },
            '#' | ';' if !in_quotes => break,
            _ => out.push(c),
        }
    }
    out.trim_end().to_string()
}

/// System and global config files, lowest precedence first. Honours `GIT_CONFIG_NOSYSTEM` and
/// `GIT_CONFIG_GLOBAL` like git does.
fn global_paths() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if std::env::var_os("GIT_CONFIG_NOSYSTEM").is_none() {
        if cfg!(windows) {
            for var in ["ProgramFiles", "ProgramW6432"] {
                if let Some(pf) = std::env::var_os(var) {
                    v.push(PathBuf::from(pf).join("Git").join("etc").join("gitconfig"));
                }
            }
        } else {
            v.push(PathBuf::from("/etc/gitconfig"));
        }
    }
    if let Some(p) = std::env::var_os("GIT_CONFIG_GLOBAL") {
        v.push(PathBuf::from(p));
        return v;
    }
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| home().map(|h| h.join(".config")))
    {
        v.push(xdg.join("git").join("config"));
    }
    if let Some(h) = home() {
        v.push(h.join(".gitconfig"));
    }
    v
}

/// The user's home directory.
pub fn home() -> Option<PathBuf> {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sections_subsections_and_values() {
        let mut c = Config::default();
        c.add_text(
            "# c\n[core]\n\tautocrlf = true ; trailing\n\tFileMode=false\n[branch \"feat/x\"]\n\tremote = origin\n\tmerge = refs/heads/feat/x\n\
             [remote \"origin\"]\n\tfetch = +refs/heads/*:refs/remotes/origin/*\n\tfetch = +refs/tags/*:refs/tags/*\n[a]\n\tflag\n",
        );
        assert_eq!(c.get("core", None, "autocrlf"), Some("true"));
        assert_eq!(c.get_bool("core", None, "filemode"), Some(false));
        assert_eq!(c.get("branch", Some("feat/x"), "remote"), Some("origin"));
        assert_eq!(c.get_all("remote", Some("origin"), "fetch").len(), 2);
        assert_eq!(c.get_bool("a", None, "flag"), Some(true));
        assert_eq!(c.get("core", None, "missing"), None);
    }

    #[test]
    fn later_values_win_and_quotes_are_stripped() {
        let mut c = Config::default();
        c.add_text("[core]\nexcludesfile = \"~/a b\" # x\n");
        c.add_text("[core]\nexcludesfile = /other\n");
        assert_eq!(c.get("core", None, "excludesfile"), Some("/other"));
        let mut d = Config::default();
        d.add_text("[core]\nname = \"a # b\"\n");
        assert_eq!(d.get("core", None, "name"), Some("a # b"));
    }

    #[test]
    fn old_style_subsection_header() {
        let mut c = Config::default();
        c.add_text("[branch.main]\nremote = up\n");
        assert_eq!(c.get("branch", Some("main"), "remote"), Some("up"));
    }
}
