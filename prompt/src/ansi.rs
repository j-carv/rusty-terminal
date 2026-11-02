//! Colours, SGR escape sequences and the piece list the renderer writes into.

use crate::width::str_width;

/// An opaque colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    /// Parses `#rrggbb` or `#rgb`.
    pub fn parse(s: &str) -> Option<Rgb> {
        let h = s.strip_prefix('#')?;
        let nibble = |i: usize| u8::from_str_radix(h.get(i..i + 1)?, 16).ok();
        let byte = |i: usize| u8::from_str_radix(h.get(i..i + 2)?, 16).ok();
        match h.len() {
            6 if h.is_ascii() => Some(Rgb(byte(0)?, byte(2)?, byte(4)?)),
            3 if h.is_ascii() => Some(Rgb(nibble(0)? * 17, nibble(1)? * 17, nibble(2)? * 17)),
            _ => None,
        }
    }
}

/// How colours are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorMode {
    /// `38;2;r;g;b`.
    TrueColor,
    /// `38;5;n` (xterm 256-colour palette).
    Ansi256,
    /// No colour escapes at all.
    None,
}

impl ColorMode {
    /// Parses a `--color` / config value.
    pub fn parse(s: &str) -> Option<ColorMode> {
        match s.to_ascii_lowercase().as_str() {
            "truecolor" | "24bit" | "true" | "always" => Some(ColorMode::TrueColor),
            "256" | "ansi256" => Some(ColorMode::Ansi256),
            "none" | "off" | "never" | "no" => Some(ColorMode::None),
            _ => None,
        }
    }
}

/// Foreground, background and weight of a run of text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Style {
    /// Foreground (`None` = terminal default).
    pub fg: Option<Rgb>,
    /// Background (`None` = terminal default).
    pub bg: Option<Rgb>,
    /// Bold.
    pub bold: bool,
}

impl Style {
    /// Style with only a foreground.
    pub fn fg(c: Rgb) -> Style {
        Style {
            fg: Some(c),
            ..Style::default()
        }
    }
}

/// Nearest xterm-256 index for a colour.
fn to_256(c: Rgb) -> u8 {
    let Rgb(r, g, b) = c;
    if r == g && g == b {
        return match r {
            0..=7 => 16,
            248..=255 => 231,
            _ => 232 + ((u16::from(r) - 8) * 24 / 240) as u8,
        };
    }
    let q = |v: u8| ((u16::from(v) * 5 + 127) / 255) as u8;
    16 + 36 * q(r) + 6 * q(g) + q(b)
}

/// The shortest SGR sequence that turns `from` into `to` (empty when they are equal or colours are off).
pub fn sgr_change(from: &Style, to: &Style, mode: ColorMode) -> String {
    if mode == ColorMode::None || from == to {
        return String::new();
    }
    if *to == Style::default() {
        return "\u{1b}[0m".to_string();
    }
    let mut parts: Vec<String> = Vec::new();
    if from.bold != to.bold {
        parts.push(if to.bold { "1" } else { "22" }.to_string());
    }
    for (old, new, base, reset) in [(from.fg, to.fg, 38, 39), (from.bg, to.bg, 48, 49)] {
        if old == new {
            continue;
        }
        parts.push(match (new, mode) {
            (None, _) => reset.to_string(),
            (Some(c), ColorMode::TrueColor) => format!("{base};2;{};{};{}", c.0, c.1, c.2),
            (Some(c), _) => format!("{base};5;{}", to_256(c)),
        });
    }
    format!("\u{1b}[{}m", parts.join(";"))
}

/// Target shell: decides how escapes and special characters are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shell {
    /// PowerShell 7+.
    Pwsh,
    /// Windows PowerShell 5.1.
    Powershell,
    /// bash: escapes wrapped in `\[ \]`.
    Bash,
    /// zsh: escapes wrapped in `%{ %}`.
    Zsh,
    /// Plain output (also what PowerShell gets: non-printing sequences need no wrapping).
    Plain,
}

impl Shell {
    /// Parses `--shell`.
    pub fn parse(s: &str) -> Option<Shell> {
        match s.to_ascii_lowercase().as_str() {
            "pwsh" => Some(Shell::Pwsh),
            "powershell" => Some(Shell::Powershell),
            "bash" => Some(Shell::Bash),
            "zsh" => Some(Shell::Zsh),
            "plain" | "none" | "cmd" => Some(Shell::Plain),
            _ => None,
        }
    }
}

/// One piece of output: an escape sequence (no width) or visible text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    /// Escape sequence.
    Sgr(String),
    /// Visible text.
    Text(String),
}

/// Accumulates styled text and serialises it for a shell.
#[derive(Debug)]
pub struct Out {
    pieces: Vec<Piece>,
    mode: ColorMode,
    current: Option<Style>,
}

impl Out {
    /// Empty output in the given colour mode.
    pub fn new(mode: ColorMode) -> Out {
        Out {
            pieces: Vec::new(),
            mode,
            current: None,
        }
    }

    /// Switches to `s` (nothing is written when it is already active).
    pub fn style(&mut self, s: Style) {
        if self.current == Some(s) || (self.current.is_none() && s == Style::default()) {
            return;
        }
        let seq = sgr_change(&self.current.unwrap_or_default(), &s, self.mode);
        if !seq.is_empty() {
            self.pieces.push(Piece::Sgr(seq));
        }
        self.current = Some(s);
    }

    /// Back to the terminal defaults.
    pub fn reset(&mut self) {
        if self.current.is_some()
            && self.current != Some(Style::default())
            && self.mode != ColorMode::None
        {
            self.pieces.push(Piece::Sgr("\u{1b}[0m".to_string()));
        }
        self.current = None;
    }

    /// Appends text in the current style.
    pub fn text(&mut self, t: &str) {
        if !t.is_empty() {
            self.pieces.push(Piece::Text(t.to_string()));
        }
    }

    /// Appends text in `s`.
    pub fn styled(&mut self, s: Style, t: &str) {
        self.style(s);
        self.text(t);
    }

    /// Visible width so far (cells), ignoring newlines' effect on columns: only the text after the
    /// last newline counts.
    pub fn width(&self) -> usize {
        let mut w = 0;
        for p in &self.pieces {
            if let Piece::Text(t) = p {
                match t.rsplit_once('\n') {
                    Some((_, tail)) => w = str_width(tail),
                    None => w += str_width(t),
                }
            }
        }
        w
    }

    /// Appends the pieces of `other` (both are closed with a reset first, so styles never leak).
    pub fn append(&mut self, mut other: Out) {
        self.reset();
        other.reset();
        self.pieces.append(&mut other.pieces);
    }

    /// The pieces written so far.
    pub fn pieces(&self) -> &[Piece] {
        &self.pieces
    }

    /// Serialises for `shell`: bash and zsh get their non-printing wrappers and escaping.
    pub fn finish(mut self, shell: Shell) -> String {
        self.reset();
        let mut s = String::new();
        for p in &self.pieces {
            match (p, shell) {
                (Piece::Sgr(e), Shell::Bash) => {
                    s.push_str("\\[");
                    s.push_str(e);
                    s.push_str("\\]");
                }
                (Piece::Sgr(e), Shell::Zsh) => {
                    s.push_str("%{");
                    s.push_str(e);
                    s.push_str("%}");
                }
                (Piece::Sgr(e), _) => s.push_str(e),
                (Piece::Text(t), Shell::Bash) => {
                    for c in t.chars() {
                        if matches!(c, '\\' | '$' | '`') {
                            s.push('\\');
                        }
                        s.push(c);
                    }
                }
                (Piece::Text(t), Shell::Zsh) => s.push_str(&t.replace('%', "%%")),
                (Piece::Text(t), _) => s.push_str(t),
            }
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_colours() {
        assert_eq!(Rgb::parse("#E8743B"), Some(Rgb(0xE8, 0x74, 0x3B)));
        assert_eq!(Rgb::parse("#fa0"), Some(Rgb(0xff, 0xaa, 0x00)));
        assert_eq!(Rgb::parse("E8743B"), None);
        assert_eq!(Rgb::parse("#12345"), None);
        assert_eq!(Rgb::parse("#gg0000"), None);
    }

    #[test]
    fn sgr_truecolor_and_256() {
        let d = Style::default();
        let s = Style {
            fg: Some(Rgb(1, 2, 3)),
            bg: Some(Rgb(255, 0, 0)),
            bold: true,
        };
        assert_eq!(
            sgr_change(&d, &s, ColorMode::TrueColor),
            "\u{1b}[1;38;2;1;2;3;48;2;255;0;0m"
        );
        assert_eq!(
            sgr_change(&d, &s, ColorMode::Ansi256),
            "\u{1b}[1;38;5;16;48;5;196m"
        );
        assert_eq!(sgr_change(&d, &s, ColorMode::None), "");
        assert_eq!(sgr_change(&s, &d, ColorMode::TrueColor), "\u{1b}[0m");
    }

    #[test]
    fn sgr_change_sends_only_the_difference() {
        let a = Style {
            fg: Some(Rgb(1, 2, 3)),
            bg: Some(Rgb(4, 5, 6)),
            bold: true,
        };
        let fg_only = Style {
            fg: Some(Rgb(9, 9, 9)),
            ..a
        };
        assert_eq!(
            sgr_change(&a, &fg_only, ColorMode::TrueColor),
            "\u{1b}[38;2;9;9;9m"
        );
        let no_bold_no_bg = Style {
            bold: false,
            bg: None,
            ..a
        };
        assert_eq!(
            sgr_change(&a, &no_bold_no_bg, ColorMode::TrueColor),
            "\u{1b}[22;49m"
        );
        let no_fg = Style { fg: None, ..a };
        assert_eq!(sgr_change(&a, &no_fg, ColorMode::TrueColor), "\u{1b}[39m");
        assert_eq!(sgr_change(&a, &a, ColorMode::TrueColor), "");
    }

    #[test]
    fn grayscale_maps_to_the_ramp() {
        assert_eq!(to_256(Rgb(0, 0, 0)), 16);
        assert_eq!(to_256(Rgb(255, 255, 255)), 231);
        assert!((232..=255).contains(&to_256(Rgb(128, 128, 128))));
    }

    #[test]
    fn out_skips_redundant_styles_and_resets_at_the_end() {
        let mut o = Out::new(ColorMode::TrueColor);
        let st = Style::fg(Rgb(1, 1, 1));
        o.styled(st, "a");
        o.styled(st, "b");
        o.text("c");
        assert_eq!(o.width(), 3);
        assert_eq!(o.finish(Shell::Plain), "\u{1b}[38;2;1;1;1mabc\u{1b}[0m");
    }

    #[test]
    fn shells_wrap_and_escape() {
        let mut o = Out::new(ColorMode::TrueColor);
        o.styled(Style::fg(Rgb(1, 2, 3)), "C:\\a$b 100%");
        let bash = o.finish(Shell::Bash);
        assert_eq!(
            bash,
            "\\[\u{1b}[38;2;1;2;3m\\]C:\\\\a\\$b 100%\\[\u{1b}[0m\\]"
        );
        let mut o = Out::new(ColorMode::TrueColor);
        o.styled(Style::fg(Rgb(1, 2, 3)), "100%");
        assert_eq!(
            o.finish(Shell::Zsh),
            "%{\u{1b}[38;2;1;2;3m%}100%%%{\u{1b}[0m%}"
        );
    }

    #[test]
    fn no_color_mode_emits_no_escapes() {
        let mut o = Out::new(ColorMode::None);
        o.styled(Style::fg(Rgb(1, 2, 3)), "plain");
        assert_eq!(o.finish(Shell::Pwsh), "plain");
    }

    #[test]
    fn width_counts_wide_chars_and_last_line_only() {
        let mut o = Out::new(ColorMode::None);
        o.text("日本\nab");
        assert_eq!(o.width(), 2);
    }
}
