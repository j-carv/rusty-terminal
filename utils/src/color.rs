//! When to colour, and the `LS_COLORS` palette.
//!
//! `--color=auto` colours only when stdout is a terminal (a console on Windows, where
//! `ENABLE_VIRTUAL_TERMINAL_PROCESSING` is switched on first), `NO_COLOR` is unset or empty and
//! `TERM` is not `dumb`; `--color=always` / `--color=never` override all of that.

use std::io::IsTerminal;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Auto,
    Always,
    Never,
}

/// Parses the argument of `--color[=WHEN]` (no argument means `always`, like GNU).
pub fn parse_mode(arg: Option<&str>) -> Result<Mode, String> {
    match arg {
        None => Ok(Mode::Always),
        Some("always" | "yes" | "force") => Ok(Mode::Always),
        Some("never" | "no" | "none") => Ok(Mode::Never),
        Some("auto" | "tty" | "if-tty") => Ok(Mode::Auto),
        Some(other) => Err(format!("invalid argument '{other}' for '--color'")),
    }
}

/// True if stdout is an interactive terminal.
pub fn stdout_is_tty() -> bool {
    std::io::stdout().is_terminal()
}

/// Decides whether to emit colour for `mode`.
pub fn enabled(mode: Mode) -> bool {
    match mode {
        Mode::Always => {
            if stdout_is_tty() {
                crate::sys::enable_vt();
            }
            true
        }
        Mode::Never => false,
        Mode::Auto => {
            let no_color = std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty());
            let dumb = std::env::var("TERM").is_ok_and(|t| t == "dumb");
            !no_color && !dumb && stdout_is_tty() && crate::sys::enable_vt()
        }
    }
}

/// GNU `ls`'s built-in palette (what it uses when `LS_COLORS` is unset).
const BASE: &str = "rs=0:di=01;34:ln=01;36:pi=33:so=01;35:do=01;35:bd=01;33:cd=01;33:ex=01;32:su=37;41:sg=30;43:st=37;44:ow=34;42:tw=30;42";

/// Extra rules for Windows, where nothing in the file system marks archives or media.
const WINDOWS_EXTRA: &str = ":*.zip=01;31:*.7z=01;31:*.rar=01;31:*.tar=01;31:*.gz=01;31:*.tgz=01;31:*.xz=01;31:*.png=01;35:*.jpg=01;35:*.jpeg=01;35:*.gif=01;35:*.bmp=01;35:*.mp3=00;36:*.wav=00;36:*.mp4=01;35:*.mkv=01;35";

/// A parsed `LS_COLORS` value: `key=sgr` pairs (`di`, `*.tar`, ...).
pub struct LsColors {
    items: Vec<(String, String)>,
}

impl LsColors {
    pub fn from_env() -> LsColors {
        match std::env::var("LS_COLORS") {
            // LS_COLORS refines the built-in palette (which `ls` always starts from).
            Ok(v) if !v.is_empty() => LsColors::parse(&format!("{BASE}:{v}")),
            _ if cfg!(windows) => LsColors::parse(&format!("{BASE}{WINDOWS_EXTRA}")),
            // Like GNU `ls`: the built-in palette needs a terminal type that can show colour.
            _ if std::env::var("TERM").map_or(true, |t| t.is_empty() || t == "dumb") => {
                LsColors::parse("")
            }
            _ => LsColors::parse(BASE),
        }
    }

    /// True when the palette defines nothing.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn parse(s: &str) -> LsColors {
        let items = s
            .split(':')
            .filter_map(|e| e.split_once('='))
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        LsColors { items }
    }

    /// SGR parameters for a type key such as `di` (`None` when absent; an empty value is `Some("")`).
    pub fn get(&self, key: &str) -> Option<&str> {
        self.items
            .iter()
            .rev()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    /// Colour for a file name by `*.ext` rule: exact-case match first, then ignoring case.
    pub fn by_name(&self, name: &str) -> Option<&str> {
        let hit = |ci: bool| {
            self.items
                .iter()
                .rev()
                .filter(|(k, _)| k.starts_with('*'))
                .find(|(k, _)| {
                    let suffix = &k[1..];
                    name.len() >= suffix.len()
                        && name.is_char_boundary(name.len() - suffix.len())
                        && if ci {
                            name[name.len() - suffix.len()..].eq_ignore_ascii_case(suffix)
                        } else {
                            name.ends_with(suffix)
                        }
                })
                .map(|(_, v)| v.as_str())
                .filter(|v| !v.is_empty())
        };
        hit(false).or_else(|| hit(true))
    }
}

/// `ESC[<code>m<text>ESC[0m`.
pub fn paint(code: &str, text: &str) -> String {
    format!("\x1b[{code}m{text}\x1b[0m")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes() {
        assert_eq!(parse_mode(None), Ok(Mode::Always));
        assert_eq!(parse_mode(Some("never")), Ok(Mode::Never));
        assert_eq!(parse_mode(Some("auto")), Ok(Mode::Auto));
        assert!(parse_mode(Some("x")).is_err());
    }

    #[test]
    fn palette_lookup() {
        let p = LsColors::parse("di=01;34:*.tar=01;31:*.TXT=00;32:ex=");
        assert_eq!(p.get("di"), Some("01;34"));
        assert_eq!(p.get("ex"), Some(""));
        assert_eq!(p.get("missing"), None);
        assert_eq!(p.by_name("a.tar"), Some("01;31"));
        assert_eq!(p.by_name("a.txt"), Some("00;32"));
        assert_eq!(p.by_name("a.zip"), None);
    }
}
