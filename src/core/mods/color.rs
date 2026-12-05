//! The `Color` of the mod API: a name from the theme or `#rrggbb` (docs/MODS.md, 9.1).

use crate::core::config::Rgb;

/// A colour as a mod writes it. The names follow the theme the window wears.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModColor {
    Text,
    Muted,
    Accent,
    Success,
    Warning,
    Error,
    Rgb(Rgb),
}

impl ModColor {
    /// `"text"`, `"muted"`, `"accent"`, `"success"`, `"warning"`, `"error"` or `"#rrggbb"`.
    pub fn parse(text: &str) -> Option<ModColor> {
        Some(match text {
            "text" => ModColor::Text,
            "muted" => ModColor::Muted,
            "accent" => ModColor::Accent,
            "success" => ModColor::Success,
            "warning" => ModColor::Warning,
            "error" => ModColor::Error,
            _ => return hex(text).map(ModColor::Rgb),
        })
    }
}

/// `#rrggbb`, six hex digits.
fn hex(text: &str) -> Option<Rgb> {
    let digits = text.strip_prefix('#')?;
    if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |at: usize| u8::from_str_radix(&digits[at..at + 2], 16).ok();
    Some(Rgb {
        r: byte(0)?,
        g: byte(2)?,
        b: byte(4)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_hex_colours_parse_and_nothing_else_does() {
        assert_eq!(ModColor::parse("muted"), Some(ModColor::Muted));
        assert_eq!(ModColor::parse("error"), Some(ModColor::Error));
        let orange = ModColor::parse("#E8743b");
        assert_eq!(
            orange,
            Some(ModColor::Rgb(Rgb {
                r: 0xE8,
                g: 0x74,
                b: 0x3B
            }))
        );
        for bad in ["", "red", "#fff", "#12345g", "e8743b", "#e8743b00", "Text"] {
            assert_eq!(ModColor::parse(bad), None, "{bad:?}");
        }
    }
}
