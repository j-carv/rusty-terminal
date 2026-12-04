//! Themes: an INI file with a `[theme]` section (layout), `[colors]` (named palette) and one section per
//! segment. Built-in themes are embedded; users add `<config dir>/themes/<name>.theme` and may override
//! single keys from `prompt.ini`.

use crate::ansi::Rgb;
use crate::ini::{Ini, ParseError};
use std::collections::HashMap;

/// Segment names a theme may list in `left` / `right`.
pub const SEGMENTS: [&str; 11] = [
    "status", "path", "git", "duration", "time", "user", "admin", "venv", "node", "rust", "jobs",
];

/// Built-in themes: `(name, source)`.
pub const BUILTIN: [(&str, &str); 5] = [
    ("rusty", include_str!("../themes/rusty.theme")),
    ("quiet", include_str!("../themes/quiet.theme")),
    ("full", include_str!("../themes/full.theme")),
    ("powerline", include_str!("../themes/powerline.theme")),
    ("minimal", include_str!("../themes/minimal.theme")),
];

/// Name of the theme used when nothing else is chosen.
pub const DEFAULT: &str = "rusty";

/// How segments are joined.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    /// No backgrounds: coloured text separated by `gap`.
    Plain,
    /// Background blocks with optional edge glyphs (`cap_left`/`cap_right`) and `gap` between them.
    Blocks,
    /// Blocks with rounded edge glyphs (Nerd Font by default).
    Pill,
    /// Blocks joined by an arrow glyph (`separator`).
    Powerline,
}

/// A loaded theme.
#[derive(Debug, Clone)]
pub struct Theme {
    /// Name it was loaded under.
    pub name: String,
    ini: Ini,
    palette: HashMap<String, Rgb>,
}

/// Source text of a built-in theme.
pub fn builtin(name: &str) -> Option<&'static str> {
    BUILTIN
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, text)| *text)
}

fn is_color_key(key: &str) -> bool {
    key == "fg"
        || key == "bg"
        || key.starts_with("fg_")
        || key.starts_with("bg_")
        || key.ends_with("_fg")
        || key.ends_with("_bg")
}

impl Theme {
    /// Parses a theme; `overrides` (from the user's config) are merged on top.
    pub fn parse(name: &str, text: &str, overrides: Option<&Ini>) -> Result<Theme, ParseError> {
        let mut ini = Ini::parse(text)?;
        if let Some(o) = overrides {
            ini.merge(o);
        }
        let mut palette = HashMap::new();
        for e in ini.entries("colors") {
            let c = Rgb::parse(&e.value).ok_or_else(|| ParseError {
                line: e.line,
                message: format!("`{}` is not a #rrggbb colour", e.value),
            })?;
            palette.insert(e.key.clone(), c);
        }
        let theme = Theme {
            name: name.to_string(),
            ini,
            palette,
        };
        theme.validate()?;
        Ok(theme)
    }

    /// A copy of the theme with one value replaced.
    pub fn with_override(&self, section: &str, key: &str, value: &str) -> Theme {
        let mut t = self.clone();
        t.ini.set(section, key, value);
        t
    }

    /// Loads a built-in theme by name.
    pub fn load_builtin(name: &str, overrides: Option<&Ini>) -> Option<Result<Theme, ParseError>> {
        builtin(name).map(|text| Theme::parse(name, text, overrides))
    }

    fn validate(&self) -> Result<(), ParseError> {
        for s in &self.ini.sections {
            for e in s
                .entries
                .iter()
                .filter(|e| s.name != "colors" && is_color_key(&e.key))
            {
                if e.value != "none" && self.resolve(&e.value).is_none() {
                    return Err(ParseError {
                        line: e.line,
                        message: format!("unknown colour `{}` for `{}`", e.value, e.key),
                    });
                }
            }
        }
        for key in ["left", "right"] {
            for name in self.list("theme", key) {
                if !SEGMENTS.contains(&name.as_str()) {
                    return Err(ParseError {
                        line: 0,
                        message: format!("[theme] {key}: unknown segment `{name}`"),
                    });
                }
            }
        }
        if let Some(s) = self.get("theme", "style") {
            if self.style_named(s).is_none() {
                return Err(ParseError {
                    line: 0,
                    message: format!(
                        "[theme] style: unknown style `{s}` (plain, blocks, pill, powerline)"
                    ),
                });
            }
        }
        Ok(())
    }

    fn resolve(&self, v: &str) -> Option<Rgb> {
        Rgb::parse(v).or_else(|| self.palette.get(v).copied())
    }

    fn style_named(&self, s: &str) -> Option<Style> {
        match s {
            "plain" => Some(Style::Plain),
            "blocks" => Some(Style::Blocks),
            "pill" => Some(Style::Pill),
            "powerline" => Some(Style::Powerline),
            _ => None,
        }
    }

    /// The layout style.
    pub fn style(&self) -> Style {
        self.get("theme", "style")
            .and_then(|s| self.style_named(s))
            .unwrap_or(Style::Blocks)
    }

    /// Raw value of `section.key`.
    pub fn get(&self, section: &str, key: &str) -> Option<&str> {
        self.ini.get(section, key)
    }

    /// Value or `default`.
    pub fn string(&self, section: &str, key: &str, default: &str) -> String {
        self.get(section, key).unwrap_or(default).to_string()
    }

    /// Colour of `section.key`: `None` when missing or `none`.
    pub fn color(&self, section: &str, key: &str) -> Option<Rgb> {
        self.get(section, key).and_then(|v| self.resolve(v))
    }

    /// Colour with a fallback used when the key is missing (an explicit `none` stays `None`).
    pub fn color_or(&self, section: &str, key: &str, fallback: Rgb) -> Option<Rgb> {
        match self.get(section, key) {
            None => Some(fallback),
            Some(v) => self.resolve(v),
        }
    }

    /// Boolean value.
    pub fn bool(&self, section: &str, key: &str, default: bool) -> bool {
        match self.get(section, key) {
            Some("true" | "yes" | "on") => true,
            Some("false" | "no" | "off") => false,
            _ => default,
        }
    }

    /// Unsigned integer value.
    pub fn uint(&self, section: &str, key: &str, default: u64) -> u64 {
        self.get(section, key)
            .and_then(|v| v.parse().ok())
            .unwrap_or(default)
    }

    /// Whitespace-separated list.
    pub fn list(&self, section: &str, key: &str) -> Vec<String> {
        self.get(section, key)
            .map(|v| v.split_whitespace().map(str::to_string).collect())
            .unwrap_or_default()
    }

    /// One-line description.
    pub fn description(&self) -> &str {
        self.get("theme", "description").unwrap_or("")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_builtin_theme_parses() {
        for (name, _) in BUILTIN {
            let t = Theme::load_builtin(name, None)
                .unwrap()
                .unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(!t.description().is_empty(), "{name} has a description");
            assert!(
                !t.list("theme", "left").is_empty(),
                "{name} draws something"
            );
        }
    }

    #[test]
    fn palette_names_and_none_resolve() {
        let t = Theme::parse(
            "t",
            "[colors]\naccent = #E8743B\n[path]\nfg = accent\nbg = none\n",
            None,
        )
        .unwrap();
        assert_eq!(t.color("path", "fg"), Some(Rgb(0xE8, 0x74, 0x3B)));
        assert_eq!(t.color("path", "bg"), None);
        assert_eq!(t.color_or("path", "bg", Rgb(1, 2, 3)), None);
        assert_eq!(t.color_or("git", "bg", Rgb(1, 2, 3)), Some(Rgb(1, 2, 3)));
    }

    #[test]
    fn errors_are_reported_with_context() {
        let e = Theme::parse("t", "[path]\nfg = nope\n", None).unwrap_err();
        assert_eq!(e.line, 2);
        assert!(Theme::parse("t", "[colors]\nx = red\n", None).is_err());
        assert!(Theme::parse("t", "[theme]\nleft = \"path bogus\"\n", None).is_err());
        assert!(Theme::parse("t", "[theme]\nstyle = round\n", None).is_err());
    }

    #[test]
    fn user_overrides_win() {
        let over = Ini::parse("[path]\nmax_length = 10\n").unwrap();
        let t = Theme::parse("t", "[path]\nmax_length = 40\n", Some(&over)).unwrap();
        assert_eq!(t.uint("path", "max_length", 0), 10);
    }

    #[test]
    fn typed_getters() {
        let t = Theme::parse("t", "[a]\nflag = true\nn = 7\nlist = \"x y  z\"\n", None).unwrap();
        assert!(t.bool("a", "flag", false));
        assert!(!t.bool("a", "missing", false));
        assert_eq!(t.uint("a", "n", 0), 7);
        assert_eq!(t.list("a", "list"), ["x", "y", "z"]);
    }
}
