//! Chrome colours for any terminal colour scheme.
//!
//! The two Rusty themes carry hand-tuned chrome colours (`core::chrome::palette`); any other
//! scheme (Campbell, a user theme, direct colour overrides) gets chrome colours derived from
//! its background, foreground and cursor so the strip and the scrollbar always match.

use crate::core::chrome::palette::{blend, luminance, Palette, RUSTY_DARK, RUSTY_LIGHT};
use crate::core::config::{Colors, Rgb};

const BLACK: Rgb = Rgb::new(0, 0, 0);

/// Backgrounds with a luminance below this count as dark (dark system menu and frame).
const DARK_LUMINANCE: f64 = 0.4;

/// True when the terminal background is dark.
pub fn is_dark(colors: &Colors) -> bool {
    luminance(colors.background) < DARK_LUMINANCE
}

/// The chrome palette that goes with `colors`. The terminal colours of the result are the
/// given ones, so a user's direct overrides (cursor, selection, ANSI) are kept.
pub fn chrome_palette(colors: &Colors) -> Palette {
    let base = [RUSTY_DARK, RUSTY_LIGHT]
        .into_iter()
        .find(|p| p.background == colors.background && p.foreground == colors.foreground)
        .unwrap_or_else(|| derived(colors));
    Palette {
        cursor: colors.cursor,
        selection: colors.selection,
        ansi: colors.palette,
        ..base
    }
}

/// Strip, hairline and hover colours mixed from the terminal colours.
fn derived(c: &Colors) -> Palette {
    let (bg, fg) = (c.background, c.foreground);
    let strip = if is_dark(c) {
        blend(BLACK, bg, 70)
    } else {
        blend(BLACK, bg, 14)
    };
    Palette {
        name: "custom",
        background: bg,
        strip,
        foreground: fg,
        muted: blend(fg, bg, 175),
        hover: blend(fg, bg, 22),
        border: blend(fg, bg, 44),
        accent: c.cursor,
        selection: c.selection,
        cursor: c.cursor,
        ansi: c.palette,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::chrome::palette::contrast;
    use crate::core::config::{parse, Config};

    fn colors_of(theme: &str) -> Colors {
        parse(&format!("[colors]\ntheme = \"{theme}\"\n"))
            .expect("valid theme")
            .colors
    }

    #[test]
    fn rusty_themes_keep_their_hand_tuned_chrome() {
        let dark = chrome_palette(&Config::default().colors);
        assert_eq!(dark.strip, RUSTY_DARK.strip);
        assert_eq!(dark.hover, RUSTY_DARK.hover);
        assert_eq!(dark.accent, RUSTY_DARK.accent);
        let light = chrome_palette(&colors_of("rusty-light"));
        assert_eq!(light.strip, RUSTY_LIGHT.strip);
        assert!(!is_dark(&colors_of("rusty-light")));
        assert!(is_dark(&Config::default().colors));
    }

    #[test]
    fn other_themes_get_readable_derived_chrome() {
        let colors = colors_of("campbell");
        let p = chrome_palette(&colors);
        assert_eq!(p.name, "custom");
        assert_eq!(p.background, colors.background);
        assert_eq!(p.accent, colors.cursor);
        assert!(contrast(p.foreground, p.strip) >= 7.0);
        assert!(contrast(p.muted, p.strip) >= 4.5);
        assert!(contrast(p.muted, p.hover) >= 4.5);
    }

    #[test]
    fn direct_color_overrides_survive() {
        let mut colors = Config::default().colors;
        colors.cursor = Rgb::new(1, 2, 3);
        let p = chrome_palette(&colors);
        assert_eq!(p.cursor, Rgb::new(1, 2, 3));
        assert_eq!(p.strip, RUSTY_DARK.strip);
    }
}
