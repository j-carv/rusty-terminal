//! Colour themes the picker offers. Applying one writes a `[themes.<name>]` section (all 20
//! colours) and selects it, so it works with any `config.rs` that understands `[themes.*]`.

use crate::core::chrome::palette::{luminance, RUSTY_DARK, RUSTY_LIGHT};
use crate::core::config::Rgb;

/// A named set of terminal colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Preset {
    /// Name used in the file (`theme = "rusty-dark"`).
    pub name: &'static str,
    /// Name shown to the user.
    pub label: &'static str,
    pub background: Rgb,
    pub foreground: Rgb,
    pub cursor: Rgb,
    pub selection: Rgb,
    /// The 16 ANSI colours.
    pub ansi: [Rgb; 16],
}

impl Preset {
    /// True when the background is light.
    pub fn is_light(&self) -> bool {
        luminance(self.background) > 0.4
    }
}

const fn c(hex: u32) -> Rgb {
    Rgb::new((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

const fn ansi(list: [u32; 16]) -> [Rgb; 16] {
    let mut out = [Rgb::new(0, 0, 0); 16];
    let mut i = 0;
    while i < 16 {
        out[i] = c(list[i]);
        i += 1;
    }
    out
}

/// The default theme of `config.rs`.
pub const BUILTIN: &str = "rusty-dark";

/// Themes `config.rs` embeds: selecting one needs no `[themes.*]` section.
pub const EMBEDDED: [&str; 3] = ["rusty-dark", "rusty-light", "campbell"];

/// Every theme the picker offers, in display order.
pub const PRESETS: &[Preset] = &[
    Preset {
        name: "rusty-dark",
        label: "Rusty Dark",
        background: RUSTY_DARK.background,
        foreground: RUSTY_DARK.foreground,
        cursor: RUSTY_DARK.cursor,
        selection: RUSTY_DARK.selection,
        ansi: RUSTY_DARK.ansi,
    },
    Preset {
        name: "rusty-light",
        label: "Rusty Light",
        background: RUSTY_LIGHT.background,
        foreground: RUSTY_LIGHT.foreground,
        cursor: RUSTY_LIGHT.cursor,
        selection: RUSTY_LIGHT.selection,
        ansi: RUSTY_LIGHT.ansi,
    },
    Preset {
        name: "campbell",
        label: "Campbell",
        background: c(0x0C0C0C),
        foreground: c(0xCCCCCC),
        cursor: c(0xFFFFFF),
        selection: c(0x264F78),
        ansi: ansi([
            0x0C0C0C, 0xC50F1F, 0x13A10E, 0xC19C00, 0x0037DA, 0x881798, 0x3A96DD, 0xCCCCCC,
            0x767676, 0xE74856, 0x16C60C, 0xF9F1A5, 0x3B78FF, 0xB4009E, 0x61D6D6, 0xF2F2F2,
        ]),
    },
    Preset {
        name: "one-dark",
        label: "One Dark",
        background: c(0x282C34),
        foreground: c(0xABB2BF),
        cursor: c(0x528BFF),
        selection: c(0x3E4451),
        ansi: ansi([
            0x282C34, 0xE06C75, 0x98C379, 0xE5C07B, 0x61AFEF, 0xC678DD, 0x56B6C2, 0xABB2BF,
            0x5C6370, 0xE06C75, 0x98C379, 0xE5C07B, 0x61AFEF, 0xC678DD, 0x56B6C2, 0xFFFFFF,
        ]),
    },
    Preset {
        name: "tokyo-night",
        label: "Tokyo Night",
        background: c(0x1A1B26),
        foreground: c(0xC0CAF5),
        cursor: c(0xC0CAF5),
        selection: c(0x283457),
        ansi: ansi([
            0x15161E, 0xF7768E, 0x9ECE6A, 0xE0AF68, 0x7AA2F7, 0xBB9AF7, 0x7DCFFF, 0xA9B1D6,
            0x414868, 0xF7768E, 0x9ECE6A, 0xE0AF68, 0x7AA2F7, 0xBB9AF7, 0x7DCFFF, 0xC0CAF5,
        ]),
    },
    Preset {
        name: "dracula",
        label: "Dracula",
        background: c(0x282A36),
        foreground: c(0xF8F8F2),
        cursor: c(0xF8F8F2),
        selection: c(0x44475A),
        ansi: ansi([
            0x21222C, 0xFF5555, 0x50FA7B, 0xF1FA8C, 0xBD93F9, 0xFF79C6, 0x8BE9FD, 0xF8F8F2,
            0x6272A4, 0xFF6E6E, 0x69FF94, 0xFFFFA5, 0xD6ACFF, 0xFF92DF, 0xA4FFFF, 0xFFFFFF,
        ]),
    },
    Preset {
        name: "nord",
        label: "Nord",
        background: c(0x2E3440),
        foreground: c(0xD8DEE9),
        cursor: c(0xD8DEE9),
        selection: c(0x434C5E),
        ansi: ansi([
            0x3B4252, 0xBF616A, 0xA3BE8C, 0xEBCB8B, 0x81A1C1, 0xB48EAD, 0x88C0D0, 0xE5E9F0,
            0x4C566A, 0xBF616A, 0xA3BE8C, 0xEBCB8B, 0x81A1C1, 0xB48EAD, 0x8FBCBB, 0xECEFF4,
        ]),
    },
    Preset {
        name: "gruvbox-dark",
        label: "Gruvbox Dark",
        background: c(0x282828),
        foreground: c(0xEBDBB2),
        cursor: c(0xEBDBB2),
        selection: c(0x504945),
        ansi: ansi([
            0x282828, 0xCC241D, 0x98971A, 0xD79921, 0x458588, 0xB16286, 0x689D6A, 0xA89984,
            0x928374, 0xFB4934, 0xB8BB26, 0xFABD2F, 0x83A598, 0xD3869B, 0x8EC07C, 0xEBDBB2,
        ]),
    },
    Preset {
        name: "solarized-dark",
        label: "Solarized Dark",
        background: c(0x002B36),
        foreground: c(0x839496),
        cursor: c(0x93A1A1),
        selection: c(0x073642),
        ansi: ansi([
            0x073642, 0xDC322F, 0x859900, 0xB58900, 0x268BD2, 0xD33682, 0x2AA198, 0xEEE8D5,
            0x002B36, 0xCB4B16, 0x586E75, 0x657B83, 0x839496, 0x6C71C4, 0x93A1A1, 0xFDF6E3,
        ]),
    },
    Preset {
        name: "solarized-light",
        label: "Solarized Light",
        background: c(0xFDF6E3),
        foreground: c(0x657B83),
        cursor: c(0x586E75),
        selection: c(0xEEE8D5),
        ansi: ansi([
            0x073642, 0xDC322F, 0x859900, 0xB58900, 0x268BD2, 0xD33682, 0x2AA198, 0xEEE8D5,
            0x002B36, 0xCB4B16, 0x586E75, 0x657B83, 0x839496, 0x6C71C4, 0x93A1A1, 0xFDF6E3,
        ]),
    },
];

/// Looks a preset up by its file name.
pub fn preset(name: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| p.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_unique_and_valid_theme_names() {
        for (i, p) in PRESETS.iter().enumerate() {
            assert!(
                p.name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'),
                "{}",
                p.name
            );
            assert!(PRESETS[i + 1..].iter().all(|q| q.name != p.name));
        }
    }

    #[test]
    fn builtin_matches_the_first_preset_and_light_themes_are_detected() {
        assert_eq!(PRESETS[0].name, BUILTIN);
        assert!(EMBEDDED.iter().all(|name| preset(name).is_some()));
        assert!(preset("rusty-light").unwrap().is_light());
        assert!(preset("solarized-light").unwrap().is_light());
        assert!(!preset("rusty-dark").unwrap().is_light());
        assert!(!preset("campbell").unwrap().is_light());
        assert_eq!(PRESETS[1].name, "rusty-light");
        assert!(preset("nope").is_none());
    }
}
