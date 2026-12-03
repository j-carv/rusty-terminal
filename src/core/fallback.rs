//! Pure parts of on-demand font fallback: which script class a character belongs to, the
//! built-in chain of families to try for it, the per-character choice cache and the geometry
//! that fits a fallback glyph into its cell. The platform layer asks the font system which
//! family really has a glyph; everything it remembers and every number it computes lives here.

/// Script class of a character, which picks the built-in fallback chain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// Private use area: Nerd Font and icon font glyphs.
    Pua,
    /// Pictographs (emoji and the cards, mahjong and enclosed blocks).
    Emoji,
    /// Han, kana, hangul, fullwidth forms and CJK punctuation.
    Cjk,
    /// Arrows, dingbats, technical, geometric and math symbols.
    Symbol,
    /// Any other script (Latin extensions, Greek, Cyrillic, Arabic, Indic, Thai ...).
    Other,
}

/// Class of `c`.
pub fn classify(c: char) -> Class {
    match c as u32 {
        0xE000..=0xF8FF | 0xF_0000..=0x10_FFFF => Class::Pua,
        0x1F000..=0x1FAFF => Class::Emoji,
        0x2E80..=0x33FF
        | 0x3400..=0x4DBF
        | 0x4E00..=0x9FFF
        | 0xA960..=0xA97F
        | 0xAC00..=0xD7FF
        | 0xF900..=0xFAFF
        | 0xFE30..=0xFE4F
        | 0xFF00..=0xFFEF
        | 0x2_0000..=0x3_FFFF => Class::Cjk,
        0x2000..=0x2BFF | 0x1_0000..=0x1_FFFF => Class::Symbol,
        _ => Class::Other,
    }
}

/// Families tried after the user's list for a character of `class`, best first. The first
/// entries are the specialised fonts, the rest is the generic tail shared by all classes.
pub fn builtin_chain(class: Class) -> &'static [&'static str] {
    match class {
        // Nerd Fonts (found at run time) come before these; the Segoe icon fonts cover
        // U+E700 and up only.
        Class::Pua => &["Segoe Fluent Icons", "Segoe MDL2 Assets", "Segoe UI Symbol"],
        Class::Emoji => &["Segoe UI Emoji", "Segoe UI Symbol", "Arial Unicode MS"],
        Class::Cjk => &[
            "Yu Gothic UI",
            "Microsoft YaHei UI",
            "Malgun Gothic",
            "MS Gothic",
            "Segoe UI Symbol",
            "Arial Unicode MS",
        ],
        Class::Symbol => &[
            "Segoe UI Symbol",
            "Segoe UI",
            "Arial Unicode MS",
            "MS Gothic",
            "Yu Gothic UI",
        ],
        Class::Other => &["Segoe UI", "Arial Unicode MS", "Segoe UI Symbol"],
    }
}

/// Whether `name` ends with `suffix`, ignoring ASCII case.
fn ends_with_ci(name: &str, suffix: &str) -> bool {
    let (n, s) = (name.as_bytes(), suffix.as_bytes());
    n.len() >= s.len() && n[n.len() - s.len()..].eq_ignore_ascii_case(s)
}

/// Whether `name` is a family patched with Nerd Font icons: "... Nerd Font [Mono|Propo]" or the
/// short "... NF" / "NFM" / "NFP" spelling.
pub fn is_nerd_font(name: &str) -> bool {
    let needle = b"nerd font";
    let bytes = name.as_bytes();
    let has = bytes.len() >= needle.len()
        && (0..=bytes.len() - needle.len())
            .any(|i| bytes[i..i + needle.len()].eq_ignore_ascii_case(needle));
    !name.starts_with('@')
        && (has
            || [" nf", " nfm", " nfp"]
                .iter()
                .any(|s| ends_with_ci(name, s)))
}

/// Order among Nerd Font families: the fixed-width "Mono" variants (icons sized to one cell)
/// first, the "Propo" (proportional) ones last.
pub fn nerd_rank(name: &str) -> u8 {
    if ends_with_ci(name, "mono") || ends_with_ci(name, " nfm") {
        0
    } else if ends_with_ci(name, "propo") || ends_with_ci(name, " nfp") {
        2
    } else {
        1
    }
}

/// Code points above the Basic Multilingual Plane: they take two UTF-16 units, which
/// glyph-presence queries cannot test, so the chain order alone decides for them.
pub fn is_supplementary(c: char) -> bool {
    c as u32 > 0xFFFF
}

/// What is known about one character.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    /// The primary font has a glyph.
    Primary,
    /// No font has one: the primary font draws its own missing-glyph box.
    Nowhere,
    /// Fallback face number (index in the platform layer's table).
    Face(u8),
}

const UNKNOWN: u8 = 0;
const PRIMARY: u8 = 1;
const NOWHERE: u8 = 2;
const FACE0: u8 = 3;
const PAGE: usize = 256;

/// Per-character memory of [`Choice`]: one byte per character in pages of 256, allocated
/// only for pages that were actually seen (a terminal session touches a few dozen). The
/// pages are kept sorted by page number.
#[derive(Default)]
pub struct ChoiceCache {
    pages: Vec<(u32, Box<[u8; PAGE]>)>,
    /// Slot of the last lookup: text has strong locality.
    hot: usize,
}

impl ChoiceCache {
    /// Slot of `page`, or where it would be inserted.
    fn slot(&mut self, page: u32) -> Result<usize, usize> {
        if self.pages.get(self.hot).is_some_and(|p| p.0 == page) {
            return Ok(self.hot);
        }
        let found = self.pages.binary_search_by_key(&page, |p| p.0);
        if let Ok(i) = found {
            self.hot = i;
        }
        found
    }

    /// The remembered choice for `c`, if any.
    pub fn get(&mut self, c: char) -> Option<Choice> {
        let cp = c as u32;
        let i = self.slot(cp >> 8).ok()?;
        match self.pages[i].1[cp as usize % PAGE] {
            UNKNOWN => None,
            PRIMARY => Some(Choice::Primary),
            NOWHERE => Some(Choice::Nowhere),
            n => Some(Choice::Face(n - FACE0)),
        }
    }

    /// Remembers the choice for `c`.
    pub fn set(&mut self, c: char, choice: Choice) {
        let cp = c as u32;
        let page = cp >> 8;
        let i = self.slot(page).unwrap_or_else(|at| {
            self.pages.insert(at, (page, Box::new([UNKNOWN; PAGE])));
            self.hot = at;
            at
        });
        self.pages[i].1[cp as usize % PAGE] = match choice {
            Choice::Primary => PRIMARY,
            Choice::Nowhere => NOWHERE,
            Choice::Face(n) => FACE0 + n.min(255 - FACE0),
        };
    }

    /// Forgets everything (the fonts changed).
    pub fn clear(&mut self) {
        *self = ChoiceCache::default();
    }

    /// Bytes held by the pages (for the memory notes).
    pub fn bytes(&self) -> usize {
        self.pages.len() * PAGE
    }
}

/// Font height (pixels, em size) at which a fallback face keeps its line box close to the
/// cell: baselines are aligned, so the face may stick out of the cell by `slack` pixels above
/// the ascent and below the descent of the primary font and no more. `asc`/`desc` are the
/// face's metrics at `px`; `cell_asc`/`cell_desc` those of the primary font.
pub fn fit_height(px: i32, (asc, desc): (i32, i32), (cell_asc, cell_desc): (i32, i32)) -> i32 {
    let slack = ((cell_asc + cell_desc) / 8).max(1);
    let (max_asc, max_desc) = (cell_asc + slack, cell_desc + slack);
    let mut fit = px;
    if asc > max_asc {
        fit = fit.min(px * max_asc / asc);
    }
    if desc > max_desc {
        fit = fit.min(px * max_desc / desc);
    }
    fit.clamp(MIN_PX, px.max(MIN_PX))
}

/// Whether a font's `gasp` table (`table`, as stored in the font file: big-endian) allows
/// grayscale smoothing at `ppem` pixels per em. The table is a list of size ranges, each with
/// behaviour flags; flag 2 (`GASP_DOGRAY`) is the one asked about. A font without the table,
/// or with one cut short, is smoothed at every size.
pub fn gasp_gray(table: &[u8], ppem: u32) -> bool {
    let word = |i: usize| -> Option<u32> {
        let b = table.get(i..i + 2)?;
        Some(u32::from(b[0]) << 8 | u32::from(b[1]))
    };
    let Some(ranges) = word(2) else {
        return true;
    };
    for r in 0..ranges as usize {
        let (Some(max), Some(flags)) = (word(4 + 4 * r), word(6 + 4 * r)) else {
            return true;
        };
        if ppem <= max {
            return flags & 2 != 0;
        }
    }
    true
}

/// Smallest em size a fitted fallback font gets.
pub const MIN_PX: i32 = 4;

/// Em size that makes an ink width of `ink` pixels (measured at `px`) fit `avail`, a little
/// under the proportional value so rounding in the hinter does not push it back over.
pub fn fit_width(px: i32, ink: i32, avail: i32) -> i32 {
    if ink <= avail || ink <= 0 {
        return px;
    }
    (px * avail / ink).clamp(MIN_PX, px)
}

/// Horizontal metrics of one glyph at some size: the advance and the ink box, where the
/// origin-to-ink distance `a` may be negative and `b` is the ink width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ink {
    pub advance: i32,
    pub a: i32,
    pub b: i32,
}

/// Offset from the left edge of a cell box `avail` pixels wide to the glyph origin: the glyph's
/// advance box is centred, then moved the least that keeps the ink inside the box (when the
/// ink is wider than the box the left edge wins).
pub fn glyph_offset(g: Ink, avail: i32) -> i32 {
    let centred = (avail - g.advance) / 2;
    let hi = avail - g.a - g.b;
    centred.min(hi).max(-g.a)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gasp_gray_reads_the_range_of_the_size() {
        // Courier New's shape: gray only up to 8, grid-fit only up to 16, both above.
        let table = [0, 0, 0, 3, 0, 8, 0, 2, 0, 16, 0, 1, 0xFF, 0xFF, 0, 3];
        assert!(gasp_gray(&table, 8));
        assert!(!gasp_gray(&table, 9));
        assert!(!gasp_gray(&table, 16));
        assert!(gasp_gray(&table, 17));
        assert!(gasp_gray(&table, 4000));
        // No table, a cut one, and a size past the last range: smoothed.
        assert!(gasp_gray(&[], 16));
        assert!(gasp_gray(&table[..7], 16));
        assert!(gasp_gray(&[0, 0, 0, 1, 0, 8, 0, 1], 9));
    }

    #[test]
    fn classes_cover_the_usual_suspects() {
        assert_eq!(classify('❯'), Class::Symbol);
        assert_eq!(classify('⇡'), Class::Symbol);
        assert_eq!(classify('✓'), Class::Symbol);
        assert_eq!(classify('★'), Class::Symbol);
        assert_eq!(classify('≡'), Class::Symbol);
        assert_eq!(classify('中'), Class::Cjk);
        assert_eq!(classify('あ'), Class::Cjk);
        assert_eq!(classify('한'), Class::Cjk);
        assert_eq!(classify('Ａ'), Class::Cjk);
        assert_eq!(classify('\u{20000}'), Class::Cjk);
        assert_eq!(classify('\u{E0B0}'), Class::Pua);
        assert_eq!(classify('\u{F0001}'), Class::Pua);
        assert_eq!(classify('😀'), Class::Emoji);
        assert_eq!(classify('\u{1F0A1}'), Class::Emoji);
        assert_eq!(classify('\u{1FB3C}'), Class::Symbol);
        assert_eq!(classify('\u{10330}'), Class::Symbol);
        assert_eq!(classify('ж'), Class::Other);
        assert_eq!(classify('é'), Class::Other);
        assert_eq!(classify('ก'), Class::Other);
    }

    #[test]
    fn chains_start_with_the_specialised_fonts() {
        assert_eq!(builtin_chain(Class::Symbol)[0], "Segoe UI Symbol");
        assert_eq!(builtin_chain(Class::Emoji)[0], "Segoe UI Emoji");
        assert_eq!(builtin_chain(Class::Cjk)[0], "Yu Gothic UI");
        assert_eq!(builtin_chain(Class::Pua)[0], "Segoe Fluent Icons");
        assert_eq!(builtin_chain(Class::Pua)[1], "Segoe MDL2 Assets");
        assert_eq!(builtin_chain(Class::Other)[0], "Segoe UI");
        for class in [
            Class::Pua,
            Class::Emoji,
            Class::Cjk,
            Class::Symbol,
            Class::Other,
        ] {
            let chain = builtin_chain(class);
            for (i, f) in chain.iter().enumerate() {
                assert!(!chain[..i].contains(f), "{f} twice for {class:?}");
            }
        }
        let cjk = builtin_chain(Class::Cjk);
        for name in ["Microsoft YaHei UI", "Malgun Gothic", "MS Gothic"] {
            assert!(cjk.contains(&name));
        }
    }

    #[test]
    fn nerd_fonts_are_recognised_and_ranked() {
        for yes in [
            "JetBrainsMono Nerd Font",
            "CaskaydiaMono Nerd Font Mono",
            "FiraCode Nerd Font Propo",
            "Hack NF",
            "Hack NFM",
            "Symbols Nerd Font Mono",
        ] {
            assert!(is_nerd_font(yes), "{yes}");
        }
        for no in [
            "Cascadia Mono",
            "Consolas",
            "@JetBrainsMono Nerd Font",
            "NF",
            "Nfl",
        ] {
            assert!(!is_nerd_font(no), "{no}");
        }
        assert!(nerd_rank("A Nerd Font Mono") < nerd_rank("A Nerd Font"));
        assert!(nerd_rank("A Nerd Font") < nerd_rank("A Nerd Font Propo"));
        assert!(nerd_rank("A NFM") < nerd_rank("A NF"));
        assert!(nerd_rank("A NF") < nerd_rank("A NFP"));
    }

    #[test]
    fn supplementary_planes_are_flagged() {
        assert!(!is_supplementary('\u{FFFF}'));
        assert!(is_supplementary('\u{10000}'));
        assert!(is_supplementary('😀'));
    }

    #[test]
    fn cache_remembers_every_kind_of_choice() {
        let mut c = ChoiceCache::default();
        assert_eq!(c.get('中'), None);
        c.set('中', Choice::Face(3));
        c.set('❯', Choice::Primary);
        c.set('\u{FFFF}', Choice::Nowhere);
        c.set('😀', Choice::Face(0));
        c.set('a', Choice::Face(252));
        assert_eq!(c.get('中'), Some(Choice::Face(3)));
        assert_eq!(c.get('❯'), Some(Choice::Primary));
        assert_eq!(c.get('\u{FFFF}'), Some(Choice::Nowhere));
        assert_eq!(c.get('😀'), Some(Choice::Face(0)));
        assert_eq!(c.get('a'), Some(Choice::Face(252)));
        // Neighbours in the same page stay unknown.
        assert_eq!(c.get('丮'), None);
        c.set('中', Choice::Primary);
        assert_eq!(c.get('中'), Some(Choice::Primary));
        c.clear();
        assert_eq!(c.get('中'), None);
        assert_eq!(c.bytes(), 0);
    }

    #[test]
    fn cache_allocates_one_page_per_256_characters() {
        let mut c = ChoiceCache::default();
        for cp in 0x4E00..0x4E00 + 1024 {
            c.set(char::from_u32(cp).unwrap(), Choice::Face(1));
        }
        assert_eq!(c.bytes(), 4 * 256);
        for cp in 0x4E00..0x4E00 + 1024 {
            assert_eq!(c.get(char::from_u32(cp).unwrap()), Some(Choice::Face(1)));
        }
    }

    #[test]
    fn a_face_that_fits_the_line_keeps_its_size() {
        // Same metrics as the cell, or a bit bigger within the slack.
        assert_eq!(fit_height(16, (13, 3), (13, 3)), 16);
        assert_eq!(fit_height(16, (14, 4), (13, 3)), 16);
    }

    #[test]
    fn a_tall_face_shrinks_to_the_cell() {
        // Ascent twice the cell's: the size scales so the ascent lands at cell + slack.
        let px = fit_height(32, (26, 6), (13, 3));
        assert!((16..32).contains(&px), "{px}");
        // The descent may be the limiting side too.
        let px = fit_height(16, (13, 12), (13, 3));
        assert!((4..16).contains(&px), "{px}");
        // Never below the floor, never above the request.
        assert_eq!(fit_height(4, (100, 100), (1, 1)), MIN_PX);
        assert_eq!(fit_height(3, (1, 1), (13, 3)), MIN_PX);
    }

    #[test]
    fn width_fit_only_shrinks() {
        assert_eq!(fit_width(16, 8, 8), 16);
        assert_eq!(fit_width(16, 5, 8), 16);
        assert_eq!(fit_width(16, 16, 8), 8);
        assert_eq!(fit_width(16, 12, 8), 10);
        assert_eq!(fit_width(16, 1000, 8), MIN_PX);
        assert_eq!(fit_width(16, 0, 8), 16);
    }

    #[test]
    fn glyphs_are_centred_and_kept_inside() {
        // A narrow glyph in an 8 pixel cell is centred by its advance.
        assert_eq!(
            glyph_offset(
                Ink {
                    advance: 6,
                    a: 1,
                    b: 4
                },
                8
            ),
            1
        );
        // A glyph exactly as wide as the cell starts at the edge.
        assert_eq!(
            glyph_offset(
                Ink {
                    advance: 8,
                    a: 0,
                    b: 8
                },
                8
            ),
            0
        );
        // Advance wider than the cell but the ink fits: shifted so the ink is inside.
        let g = Ink {
            advance: 12,
            a: 2,
            b: 7,
        };
        let o = glyph_offset(g, 8);
        assert!(o + g.a >= 0 && o + g.a + g.b <= 8, "{o}");
        // A glyph with a negative left bearing keeps its ink at the left edge or inside.
        let g = Ink {
            advance: 8,
            a: -2,
            b: 8,
        };
        let o = glyph_offset(g, 8);
        assert!(o + g.a >= 0, "{o}");
        // Two cells (CJK): the advance box of 15 in 16 sits centred.
        assert_eq!(
            glyph_offset(
                Ink {
                    advance: 15,
                    a: 1,
                    b: 13
                },
                16
            ),
            0
        );
    }
}
