//! Colour tokens of the settings UI: the "Rusty Dark" and "Rusty Light" palettes of
//! `docs/DESIGN.md`, plus the forged-iron colours of the wordmark.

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
    /// Colours of the wordmark metal.
    pub forge: Forge,
}

/// The colours the wordmark shader mixes (see `logo.rs`): a body gradient from cold iron at the
/// top to white-hot at the bottom plus the light and shadow of its bevel.
#[derive(Clone, Copy, Debug)]
pub struct Forge {
    /// `(percent of the height, colour)` stops of the body gradient, top to bottom.
    pub stops: [(i32, Rgb); 6],
    /// Warm highlight of edges facing the light (the hot part).
    pub hi: Rgb,
    /// The same highlight on the cold steel part.
    pub cool_hi: Rgb,
    /// Shadow of the edges facing away from the light.
    pub lo: Rgb,
    /// The glowing lower lip of the letters.
    pub lip: Rgb,
    /// The molten core of the strokes and the colour of the ember halo under the letters.
    pub hot: Rgb,
    pub glow: Rgb,
}

const fn px(r: u8, g: u8, b: u8) -> Rgb {
    Rgb::new(r, g, b)
}

/// Iron heated from below on the dark page: steel blue on top, rust in the middle, amber at the
/// bottom and a white-hot lip.
const FORGE_DARK: Forge = Forge {
    stops: [
        (0, px(0x69, 0x71, 0x7F)),
        (22, px(0x6E, 0x5A, 0x58)),
        (42, px(0xA2, 0x4A, 0x2C)),
        (66, px(0xDB, 0x6A, 0x33)),
        (86, px(0xF5, 0x8A, 0x42)),
        (100, px(0xFF, 0xC4, 0x6B)),
    ],
    hi: px(0xFF, 0xF1, 0xDC),
    cool_hi: px(0xDC, 0xE6, 0xF5),
    lo: px(0x1A, 0x0A, 0x06),
    lip: px(0xFF, 0xF1, 0xDC),
    hot: px(0xFF, 0xD9, 0xA0),
    glow: px(0xE8, 0x74, 0x3B),
};

/// The same piece on paper: darker metal, deeper orange and an amber lip that stays visible.
const FORGE_LIGHT: Forge = Forge {
    stops: [
        (0, px(0x39, 0x41, 0x4F)),
        (22, px(0x58, 0x48, 0x4A)),
        (45, px(0x96, 0x3C, 0x1D)),
        (70, px(0xC4, 0x52, 0x1A)),
        (90, px(0xE0, 0x70, 0x1F)),
        (100, px(0xF2, 0x9A, 0x33)),
    ],
    hi: px(0xF8, 0xD8, 0xBC),
    cool_hi: px(0x9F, 0xB0, 0xC8),
    lo: px(0x1E, 0x0C, 0x07),
    lip: px(0xF7, 0xA5, 0x40),
    hot: px(0xF6, 0xB0, 0x50),
    glow: px(0xE0, 0x70, 0x1F),
};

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
        forge: FORGE_DARK,
    }
}

impl Ui {
    pub fn dark() -> Ui {
        from(&RUSTY_DARK)
    }

    pub fn light() -> Ui {
        Ui {
            scrim: (Rgb::new(0x1F, 0x23, 0x28), 70),
            forge: FORGE_LIGHT,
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
