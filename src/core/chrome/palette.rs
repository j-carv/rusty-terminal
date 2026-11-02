//! The "Rusty Dark" and "Rusty Light" palettes as plain data, plus the colour maths used to
//! check and render them (WCAG contrast, manual alpha blending).
//!
//! These are not registered as built-in themes yet: `config.rs` owns the theme table and was
//! being edited elsewhere when this was written. When it is free, register [`RUSTY_DARK`] and
//! [`RUSTY_LIGHT`] there (same fields as `Colors`, plus the strip colours below) and make
//! `rusty-dark` the default. The ratios documented in `docs/DESIGN.md` are enforced by the tests.

pub use crate::core::config::Rgb;

/// Every colour of one theme: the terminal colours and the chrome colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    /// Theme name.
    pub name: &'static str,
    /// Terminal background; the active tab and the scrollbar rail area use it too.
    pub background: Rgb,
    /// Title strip background (a touch darker than `background` in the dark theme).
    pub strip: Rgb,
    /// Default text colour.
    pub foreground: Rgb,
    /// Secondary text: inactive tab titles, caption glyphs, search counter.
    pub muted: Rgb,
    /// Hover background of inactive tabs and caption buttons.
    pub hover: Rgb,
    /// Hairlines: split dividers, search box outline.
    pub border: Rgb,
    /// Accent: focused-pane border, cursor, active-tab detail.
    pub accent: Rgb,
    /// Selection background (accent tinted into the background, opaque).
    pub selection: Rgb,
    /// Cursor colour.
    pub cursor: Rgb,
    /// The 16 ANSI colours.
    pub ansi: [Rgb; 16],
}

/// Background of the close caption button on hover (both themes).
pub const CLOSE_HOVER: Rgb = Rgb::new(0xC4, 0x2B, 0x1C);
/// Glyph colour of the close caption button on hover (both themes).
pub const CLOSE_GLYPH_HOVER: Rgb = Rgb::new(0xFF, 0xFF, 0xFF);

/// Alpha (of 255) of the scrollbar thumb at rest, blended over the background.
pub const SCROLLBAR_ALPHA_IDLE: u8 = 110;
/// Alpha (of 255) of the scrollbar thumb while hovered or dragged.
pub const SCROLLBAR_ALPHA_HOVER: u8 = 170;

const fn c(hex: u32) -> Rgb {
    Rgb::new((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// Dark theme: calm charcoal with a rust accent.
pub const RUSTY_DARK: Palette = Palette {
    name: "rusty-dark",
    background: c(0x16181D),
    strip: c(0x0F1115),
    foreground: c(0xD7DAE0),
    muted: c(0x8B93A1),
    hover: c(0x1F232A),
    border: c(0x2A2F38),
    accent: c(0xE8743B),
    selection: c(0x5F3828),
    cursor: c(0xE8743B),
    ansi: [
        c(0x262A33),
        c(0xE5646E),
        c(0x7FC26B),
        c(0xE0B15A),
        c(0x5B9EE8),
        c(0xB887E0),
        c(0x4FBFC7),
        c(0xC5CAD3),
        c(0x636B7D),
        c(0xF2858D),
        c(0x9AD883),
        c(0xEBC878),
        c(0x7CB6F2),
        c(0xCDA2EE),
        c(0x6FD3DA),
        c(0xF2F4F8),
    ],
};

/// Light theme. ANSI "white" (7) and "bright white" (15) are deliberately dark greys so text
/// that asks for white stays readable on the light background.
pub const RUSTY_LIGHT: Palette = Palette {
    name: "rusty-light",
    background: c(0xFAFAF8),
    strip: c(0xE6E8EC),
    foreground: c(0x1F2328),
    muted: c(0x5B6370),
    hover: c(0xF1F2F5),
    border: c(0xD0D4DB),
    accent: c(0xC4521A),
    selection: c(0xECD0C0),
    cursor: c(0xC4521A),
    ansi: [
        c(0x2B2F38),
        c(0xC2303B),
        c(0x2E7D32),
        c(0x946200),
        c(0x1F5FBF),
        c(0x8A3FC4),
        c(0x0E7C86),
        c(0x5B6370),
        c(0x6B7280),
        c(0xD6454F),
        c(0x3F9142),
        c(0xA56F00),
        c(0x2F73D8),
        c(0x9E55D8),
        c(0x1594A0),
        c(0x1F2328),
    ],
};

/// Blends `fg` over `bg` with `alpha` (0 = `bg`, 255 = `fg`). GDI has no alpha, so the
/// platform layer paints the result as a solid colour.
pub fn blend(fg: Rgb, bg: Rgb, alpha: u8) -> Rgb {
    let mix = |f: u8, b: u8| {
        let (f, b, a) = (u32::from(f), u32::from(b), u32::from(alpha));
        ((f * a + b * (255 - a) + 127) / 255) as u8
    };
    Rgb::new(mix(fg.r, bg.r), mix(fg.g, bg.g), mix(fg.b, bg.b))
}

/// WCAG relative luminance, 0.0 (black) to 1.0 (white).
pub fn luminance(c: Rgb) -> f64 {
    let lin = |v: u8| {
        let v = f64::from(v) / 255.0;
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
}

/// WCAG contrast ratio between two colours, 1.0 to 21.0, in either order.
pub fn contrast(a: Rgb, b: Rgb) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    const THEMES: [Palette; 2] = [RUSTY_DARK, RUSTY_LIGHT];

    #[test]
    fn luminance_extremes() {
        assert_eq!(luminance(Rgb::new(0, 0, 0)), 0.0);
        assert!((luminance(Rgb::new(255, 255, 255)) - 1.0).abs() < 1e-9);
        assert!((contrast(Rgb::new(0, 0, 0), Rgb::new(255, 255, 255)) - 21.0).abs() < 1e-9);
    }

    #[test]
    fn contrast_is_symmetric() {
        let (a, b) = (RUSTY_DARK.foreground, RUSTY_DARK.background);
        assert_eq!(contrast(a, b), contrast(b, a));
    }

    #[test]
    fn text_contrast_meets_wcag_aaa_and_aa() {
        for p in THEMES {
            assert!(
                contrast(p.foreground, p.background) >= 7.0,
                "{}: fg/bg",
                p.name
            );
            assert!(
                contrast(p.foreground, p.strip) >= 7.0,
                "{}: fg/strip",
                p.name
            );
            assert!(
                contrast(p.foreground, p.selection) >= 7.0,
                "{}: fg/selection",
                p.name
            );
            assert!(
                contrast(p.muted, p.background) >= 4.5,
                "{}: muted/bg",
                p.name
            );
            assert!(contrast(p.muted, p.strip) >= 4.5, "{}: muted/strip", p.name);
            assert!(contrast(p.muted, p.hover) >= 4.5, "{}: muted/hover", p.name);
            assert!(
                contrast(p.foreground, p.hover) >= 7.0,
                "{}: fg/hover",
                p.name
            );
        }
        assert!(contrast(CLOSE_GLYPH_HOVER, CLOSE_HOVER) >= 4.5);
    }

    #[test]
    fn accent_and_cursor_are_visible() {
        for p in THEMES {
            assert!(
                contrast(p.accent, p.background) >= 3.0,
                "{}: accent/bg",
                p.name
            );
            assert!(
                contrast(p.accent, p.strip) >= 3.0,
                "{}: accent/strip",
                p.name
            );
            assert!(
                contrast(p.cursor, p.background) >= 3.0,
                "{}: cursor/bg",
                p.name
            );
        }
    }

    #[test]
    fn ansi_colours_are_readable_on_the_background() {
        for p in THEMES {
            for (i, &col) in p.ansi.iter().enumerate() {
                // Only the dark theme's plain black is allowed to melt into the background.
                if p.name == "rusty-dark" && i == 0 {
                    continue;
                }
                let r = contrast(col, p.background);
                assert!(r >= 3.0, "{}: ansi {i} has contrast {r:.2}", p.name);
            }
        }
    }

    #[test]
    fn dark_strip_is_darker_than_content_and_hover_is_lighter() {
        let d = RUSTY_DARK;
        assert!(luminance(d.strip) < luminance(d.background));
        assert!(luminance(d.hover) > luminance(d.background));
    }

    #[test]
    fn light_active_tab_is_the_lightest_surface() {
        let l = RUSTY_LIGHT;
        assert!(luminance(l.background) > luminance(l.hover));
        assert!(luminance(l.hover) > luminance(l.strip));
    }

    #[test]
    fn blend_endpoints_and_midpoint() {
        let (a, b) = (Rgb::new(200, 100, 0), Rgb::new(0, 100, 200));
        assert_eq!(blend(a, b, 0), b);
        assert_eq!(blend(a, b, 255), a);
        assert_eq!(blend(a, b, 128), Rgb::new(100, 100, 100));
    }

    #[test]
    fn scrollbar_thumb_stays_visible_over_the_background() {
        for p in THEMES {
            let idle = blend(p.muted, p.background, SCROLLBAR_ALPHA_IDLE);
            let hover = blend(p.muted, p.background, SCROLLBAR_ALPHA_HOVER);
            assert!(contrast(idle, p.background) >= 1.5, "{}: idle", p.name);
            assert!(contrast(hover, p.background) > contrast(idle, p.background));
        }
    }

    /// Prints the ratios quoted in `docs/DESIGN.md` (`cargo test ratios -- --nocapture`).
    #[test]
    fn ratios_report() {
        for p in THEMES {
            println!(
                "{}: fg/bg {:.2} muted/bg {:.2} muted/strip {:.2} accent/bg {:.2}",
                p.name,
                contrast(p.foreground, p.background),
                contrast(p.muted, p.background),
                contrast(p.muted, p.strip),
                contrast(p.accent, p.background)
            );
            for (i, &col) in p.ansi.iter().enumerate() {
                println!("  ansi {i:2}: {:.2}", contrast(col, p.background));
            }
        }
    }
}
