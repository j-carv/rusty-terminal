//! Colour tokens of the settings UI: the "Rusty Dark" and "Rusty Light" palettes of
//! `docs/DESIGN.md`, plus the ember gradient of the wordmark.

use rterm::core::chrome::palette::{Palette, RUSTY_DARK, RUSTY_LIGHT};
use rterm::core::config::Rgb;

#[derive(Clone, Copy, Debug)]
pub struct Ui {
    /// Page background.
    pub bg: Rgb,
    /// Panels and dialogs.
    pub panel: Rgb,
    pub fg: Rgb,
    pub muted: Rgb,
    /// Hover, key caps and the selected row of an unfocused panel.
    pub hover: Rgb,
    pub border: Rgb,
    pub accent: Rgb,
    /// Selected row of the focused panel.
    pub selection: Rgb,
    pub ok: Rgb,
    pub warn: Rgb,
    pub err: Rgb,
    /// Text drawn on an accent background.
    pub on_accent: Rgb,
    /// Backdrop dimming colour and strength for dialogs.
    pub scrim: (Rgb, u8),
    /// Wordmark gradient, hot at the top and cooling to rust at the bottom.
    pub ember: [Rgb; 5],
}

fn from(p: &Palette) -> Ui {
    Ui {
        bg: p.background,
        panel: p.strip,
        fg: p.foreground,
        muted: p.muted,
        hover: p.hover,
        border: p.border,
        accent: p.accent,
        selection: p.selection,
        ok: p.ansi[2],
        warn: p.ansi[3],
        err: p.ansi[1],
        on_accent: p.background,
        scrim: (Rgb::new(0, 0, 0), 120),
        ember: [
            Rgb::new(0xF7, 0xC7, 0x7E),
            Rgb::new(0xF2, 0xA1, 0x5A),
            Rgb::new(0xE8, 0x74, 0x3B),
            Rgb::new(0xC8, 0x5A, 0x2B),
            Rgb::new(0x9E, 0x42, 0x20),
        ],
    }
}

impl Ui {
    pub fn dark() -> Ui {
        from(&RUSTY_DARK)
    }

    pub fn light() -> Ui {
        Ui {
            scrim: (Rgb::new(0x1F, 0x23, 0x28), 70),
            ember: [
                Rgb::new(0xE0, 0x9A, 0x3E),
                Rgb::new(0xD9, 0x7A, 0x2B),
                Rgb::new(0xC4, 0x52, 0x1A),
                Rgb::new(0xA8, 0x43, 0x1A),
                Rgb::new(0x8A, 0x38, 0x18),
            ],
            ..from(&RUSTY_LIGHT)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rterm::core::chrome::palette::contrast;

    #[test]
    fn text_colours_are_readable_on_their_backgrounds() {
        for ui in [Ui::dark(), Ui::light()] {
            assert!(contrast(ui.fg, ui.bg) >= 7.0);
            assert!(contrast(ui.fg, ui.panel) >= 7.0);
            assert!(contrast(ui.muted, ui.panel) >= 4.5);
            assert!(contrast(ui.muted, ui.hover) >= 4.5);
            assert!(contrast(ui.accent, ui.panel) >= 3.5);
            assert!(contrast(ui.on_accent, ui.accent) >= 4.0);
            assert!(contrast(ui.fg, ui.selection) >= 7.0);
        }
    }

    #[test]
    fn the_two_variants_differ_in_lightness() {
        use rterm::core::chrome::palette::luminance;
        assert!(luminance(Ui::dark().bg) < 0.1);
        assert!(luminance(Ui::light().bg) > 0.8);
    }
}
