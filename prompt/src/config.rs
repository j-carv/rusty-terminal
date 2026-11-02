//! Where Rusty keeps its prompt files and how settings are chosen: command line, then environment
//! variables, then `prompt.ini`, then built-in defaults.

use crate::ansi::ColorMode;
use crate::git::config::home;
use crate::ini::Ini;
use crate::theme::{self, Theme};
use std::fs;
use std::path::PathBuf;

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// Configuration directory: `$RUSTY_HOME`, `%LOCALAPPDATA%\Rusty`, `$XDG_CONFIG_HOME/rusty` or `~/.config/rusty`.
pub fn config_dir() -> Option<PathBuf> {
    if let Some(p) = env_path("RUSTY_HOME") {
        return Some(p);
    }
    if cfg!(windows) {
        return env_path("LOCALAPPDATA")
            .or_else(|| home().map(|h| h.join("AppData").join("Local")))
            .map(|p| p.join("Rusty"));
    }
    env_path("XDG_CONFIG_HOME")
        .or_else(|| home().map(|h| h.join(".config")))
        .map(|p| p.join("rusty"))
}

/// Data directory (the `z` database): `$RUSTY_HOME`, `%LOCALAPPDATA%\Rusty`, `$XDG_DATA_HOME/rusty` or `~/.local/share/rusty`.
pub fn data_dir() -> Option<PathBuf> {
    if env_path("RUSTY_HOME").is_some() || cfg!(windows) {
        return config_dir();
    }
    env_path("XDG_DATA_HOME")
        .or_else(|| home().map(|h| h.join(".local").join("share")))
        .map(|p| p.join("rusty"))
}

/// Settings from the `[prompt]` section of `prompt.ini` (all optional).
#[derive(Debug, Clone, Default)]
pub struct Settings {
    /// Theme name or path.
    pub theme: Option<String>,
    /// Colour depth.
    pub color: Option<ColorMode>,
    /// Read git status at all.
    pub git: bool,
    /// Time allowed for the git file counts.
    pub git_budget_ms: u64,
    /// Count untracked files.
    pub git_untracked: bool,
    /// Everything else in the file: overrides merged into the theme.
    pub overrides: Ini,
}

fn env_flag(name: &str) -> bool {
    std::env::var(name).is_ok_and(|v| !v.is_empty() && v != "0")
}

/// Loads `prompt.ini` (if present) and applies environment variables. Problems become warnings so a
/// bad config never breaks the prompt.
pub fn load_settings() -> (Settings, Vec<String>) {
    let mut warnings = Vec::new();
    let path =
        env_path("RUSTY_PROMPT_CONFIG").or_else(|| config_dir().map(|d| d.join("prompt.ini")));
    let mut ini = Ini::default();
    if let Some(p) = path.filter(|p| p.is_file()) {
        match fs::read_to_string(&p)
            .map_err(|e| e.to_string())
            .and_then(|t| Ini::parse(&t).map_err(|e| e.to_string()))
        {
            Ok(parsed) => ini = parsed,
            Err(e) => warnings.push(format!("{}: {e}", p.display())),
        }
    }
    let get = |k: &str| ini.get("prompt", k);
    let uint = |k: &str, d: u64| get(k).and_then(|v| v.parse().ok()).unwrap_or(d);
    let flag = |k: &str, d: bool| match get(k) {
        Some("true" | "yes" | "on") => true,
        Some("false" | "no" | "off") => false,
        _ => d,
    };
    let mut s = Settings {
        theme: get("theme").map(str::to_string),
        color: get("color").and_then(ColorMode::parse),
        git: flag("git", true),
        git_budget_ms: uint("git_budget_ms", 150),
        git_untracked: flag("git_untracked", true),
        overrides: Ini::default(),
    };
    s.overrides.sections = ini
        .sections
        .into_iter()
        .filter(|sec| sec.name != "prompt")
        .collect();
    if let Ok(t) = std::env::var("RUSTY_PROMPT_THEME") {
        if !t.is_empty() {
            s.theme = Some(t);
        }
    }
    if env_flag("RUSTY_PROMPT_NO_GIT") {
        s.git = false;
    }
    if let Some(ms) = std::env::var("RUSTY_PROMPT_GIT_BUDGET_MS")
        .ok()
        .and_then(|v| v.parse().ok())
    {
        s.git_budget_ms = ms;
    }
    if env_flag("RUSTY_PROMPT_NO_UNTRACKED") {
        s.git_untracked = false;
    }
    if let Some(c) = std::env::var("RUSTY_PROMPT_COLOR")
        .ok()
        .and_then(|v| ColorMode::parse(&v))
    {
        s.color = Some(c);
    }
    if std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty()) {
        s.color = Some(ColorMode::None);
    }
    (s, warnings)
}

/// Directory of user themes.
pub fn themes_dir() -> Option<PathBuf> {
    config_dir().map(|d| d.join("themes"))
}

/// Loads a theme by name (user themes first, then built-in) or by file path.
pub fn resolve_theme(spec: &str, overrides: &Ini) -> Result<Theme, String> {
    let looks_like_path = spec.contains('/') || spec.contains('\\') || spec.ends_with(".theme");
    if looks_like_path {
        let text = fs::read_to_string(spec).map_err(|e| format!("{spec}: {e}"))?;
        return Theme::parse(spec, &text, Some(overrides)).map_err(|e| format!("{spec}: {e}"));
    }
    if let Some(file) = themes_dir()
        .map(|d| d.join(format!("{spec}.theme")))
        .filter(|f| f.is_file())
    {
        let text = fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        return Theme::parse(spec, &text, Some(overrides))
            .map_err(|e| format!("{}: {e}", file.display()));
    }
    match Theme::load_builtin(spec, Some(overrides)) {
        Some(r) => r.map_err(|e| format!("{spec}: {e}")),
        None => Err(format!(
            "unknown theme `{spec}` (see `rusty-prompt themes`)"
        )),
    }
}

/// Loads the default theme; the built-in default always parses (a test guarantees it).
pub fn default_theme(overrides: &Ini) -> Theme {
    match Theme::load_builtin(theme::DEFAULT, Some(overrides)) {
        Some(Ok(t)) => t,
        _ => Theme::load_builtin(theme::DEFAULT, None)
            .and_then(Result::ok)
            .expect("built-in default theme"),
    }
}

/// `(name, source, description)` of every theme: built-in first, then the user's.
pub fn list_themes() -> Vec<(String, &'static str, String)> {
    let mut out: Vec<(String, &'static str, String)> = theme::BUILTIN
        .iter()
        .map(|(n, _)| {
            let d = Theme::load_builtin(n, None)
                .and_then(Result::ok)
                .map(|t| t.description().to_string())
                .unwrap_or_default();
            (n.to_string(), "built-in", d)
        })
        .collect();
    let Some(dir) = themes_dir() else { return out };
    let Ok(rd) = fs::read_dir(dir) else {
        return out;
    };
    let mut users: Vec<(String, &'static str, String)> = rd
        .filter_map(Result::ok)
        .filter_map(|e| {
            let p = e.path();
            (p.extension()? == "theme").then(|| {
                let name = p.file_stem()?.to_string_lossy().into_owned();
                let desc = fs::read_to_string(&p)
                    .ok()
                    .and_then(|t| Theme::parse(&name, &t, None).ok())
                    .map_or_else(
                        || "(invalid theme file)".to_string(),
                        |t| t.description().to_string(),
                    );
                Some((name, "user", desc))
            })?
        })
        .collect();
    users.sort();
    out.extend(users);
    out
}
