//! Font fallback through the real GDI renderer (off-screen DIB): characters the primary font
//! lacks are drawn from the fallback chain instead of as the primary font's missing-glyph box,
//! centred in their cells and never outside them.
//!
//! The fonts are looked up by what is installed (Liberation/DejaVu/WenQuanYi under Wine, Courier
//! New/Segoe UI Symbol/MS Gothic on Windows); with no usable combination a test says so and
//! returns. `FALLBACK_SHOT_OUT` (a directory) also saves `fallback-<name>.bmp` for the demos.
#![cfg(windows)]

use rterm::core::config::Config;
use rterm::core::grid::CursorShape;
use rterm::core::vt::Terminal;
use rterm::platform::fonts::Fallback;
use rterm::platform::render::{encode_bmp24, CursorView, Renderer, Surface};

const DPIS: [u32; 3] = [96, 144, 192];

/// Families (first installed wins) for the primary font and for symbols and CJK.
const PRIMARY: &[&str] = &["Liberation Mono", "Courier New"];
const SYMBOLS: &[&str] = &["DejaVu Sans Mono", "Segoe UI Symbol"];
const CJK: &[&str] = &[
    "WenQuanYi Zen Hei Mono",
    "IPAGothic",
    "MS Gothic",
    "Yu Gothic UI",
    "Microsoft YaHei UI",
];
/// A proportional font whose symbols are wider than a cell of the primary font.
const PROPORTIONAL: &[&str] = &["DejaVu Sans", "Segoe UI Symbol"];

fn first_installed(names: &[&str]) -> Option<String> {
    let mut fb = Fallback::new();
    names
        .iter()
        .find(|n| fb.has_family(n))
        .map(|n| n.to_string())
}

struct Fonts {
    primary: String,
    symbols: String,
    cjk: String,
}

fn fonts() -> Option<Fonts> {
    let f = Fonts {
        primary: first_installed(PRIMARY)?,
        symbols: first_installed(SYMBOLS)?,
        cjk: first_installed(CJK)?,
    };
    Some(f)
}

fn config(primary: &str, fallback: &str) -> Config {
    let mut cfg = Config::default();
    cfg.font.family = primary.into();
    cfg.font.fallback = fallback.into();
    cfg
}

fn bg() -> [u8; 3] {
    let c = Config::default().colors.background;
    [c.r, c.g, c.b]
}

fn fg() -> [u8; 3] {
    let c = Config::default().colors.foreground;
    [c.r, c.g, c.b]
}

/// Sum of the channel differences between two colours (an L1 distance).
fn dist(a: [u8; 3], b: [u8; 3]) -> i32 {
    (0..3).map(|i| (a[i] as i32 - b[i] as i32).abs()).sum()
}

/// Whether some pixel of `cells` is at least halfway from `far` to `near`. Antialiasing on the real
/// fonts of Windows (ClearType, Segoe UI Symbol) rarely leaves a stroke pixel exactly `near`: a glyph
/// drawn in `near` over `far` shows as pixels close to it, and nothing else in the cell does.
fn nearer(cells: &[[u8; 3]], near: [u8; 3], far: [u8; 3]) -> bool {
    let span = dist(near, far);
    cells.iter().any(|&p| 2 * dist(p, near) <= span)
}

/// Whether two boxes hold the same glyph in the same place (see `Shot::strong`): same bounding box,
/// and at most a tenth of the strong pixels differ. A glyph drawn a pixel off moves the box or most
/// of its strokes; the fringe that a clip edge or ClearType changes moves only faint pixels.
fn same_glyph(a: &[(i32, i32)], b: &[(i32, i32)]) -> Result<(), String> {
    let bbox = |v: &[(i32, i32)]| {
        v.iter().fold(
            None,
            |acc: Option<(i32, i32, i32, i32)>, &(x, y)| match acc {
                None => Some((x, y, x, y)),
                Some((x0, y0, x1, y1)) => Some((x0.min(x), y0.min(y), x1.max(x), y1.max(y))),
            },
        )
    };
    if bbox(a) != bbox(b) {
        return Err(format!("box {:?} against {:?}", bbox(a), bbox(b)));
    }
    let differ =
        a.iter().filter(|p| !b.contains(p)).count() + b.iter().filter(|p| !a.contains(p)).count();
    let total = a.len().max(b.len()).max(1);
    if differ * 10 > total {
        return Err(format!("{differ} of {total} strong pixels differ"));
    }
    Ok(())
}

struct Shot {
    px: Vec<u8>,
    w: i32,
    h: i32,
    cell: (i32, i32),
    origin: (i32, i32),
}

impl Shot {
    fn at(&self, x: i32, y: i32) -> [u8; 3] {
        let i = ((y * self.w + x) * 4) as usize;
        [self.px[i + 2], self.px[i + 1], self.px[i]]
    }

    /// Pixels of the box of `n` cells starting at `(row, col)`, row by row.
    fn cells(&self, row: i32, col: i32, n: i32) -> Vec<[u8; 3]> {
        let (x0, y0) = (
            self.origin.0 + col * self.cell.0,
            self.origin.1 + row * self.cell.1,
        );
        (0..self.cell.1)
            .flat_map(|dy| (0..n * self.cell.0).map(move |dx| (x0 + dx, y0 + dy)))
            .map(|(x, y)| self.at(x, y))
            .collect()
    }

    fn ink(&self, row: i32, col: i32, n: i32) -> usize {
        self.cells(row, col, n)
            .iter()
            .filter(|p| **p != bg())
            .count()
    }

    /// Offsets, inside the box of `n` cells at `(row, col)`, of the strongly inked pixels: those more
    /// than halfway from the background to the default foreground. That is the glyph itself; the faint
    /// antialiasing fringe (ClearType colour fringes, a clip edge) is left out.
    fn strong(&self, row: i32, col: i32, n: i32) -> Vec<(i32, i32)> {
        let (x0, y0) = (
            self.origin.0 + col * self.cell.0,
            self.origin.1 + row * self.cell.1,
        );
        let (bg, fg) = (bg(), fg());
        let mut out = Vec::new();
        for dy in 0..self.cell.1 {
            for dx in 0..n * self.cell.0 {
                if 2 * dist(self.at(x0 + dx, y0 + dy), bg) > dist(bg, fg) {
                    out.push((dx, dy));
                }
            }
        }
        out
    }

    /// Width and height of the ink in the box of `n` cells starting at `(row, col)`.
    fn ink_size(&self, row: i32, col: i32, n: i32) -> (i32, i32) {
        let (x0, y0) = (
            self.origin.0 + col * self.cell.0,
            self.origin.1 + row * self.cell.1,
        );
        let mut b = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        for dy in 0..self.cell.1 {
            for dx in 0..n * self.cell.0 {
                if self.at(x0 + dx, y0 + dy) != bg() {
                    b = (b.0.min(dx), b.1.min(dy), b.2.max(dx), b.3.max(dy));
                }
            }
        }
        (b.2 - b.0 + 1, b.3 - b.1 + 1)
    }

    /// Whether every pixel outside the listed `(row, col, cells)` boxes is background.
    fn only_inside(&self, boxes: &[(i32, i32, i32)]) -> Result<(), String> {
        for y in 0..self.h {
            for x in 0..self.w {
                let (cx, cy) = (x - self.origin.0, y - self.origin.1);
                let inside = cx >= 0
                    && cy >= 0
                    && boxes.iter().any(|&(row, col, n)| {
                        cy / self.cell.1 == row && (col..col + n).contains(&(cx / self.cell.0))
                    });
                if !inside && self.at(x, y) != bg() {
                    return Err(format!("stray pixel at ({x}, {y})"));
                }
            }
        }
        Ok(())
    }
}

fn render(cfg: &Config, dpi: u32, text: &str, cursor: Option<CursorView>, name: &str) -> Shot {
    let mut r = Renderer::new(cfg, dpi, Surface::Dib);
    let (w, h) = r.client_size_for(16, 3);
    r.resize(w, h);
    let mut term = Terminal::new(16, 3);
    term.feed(text.as_bytes());
    r.draw_all(&term.grid, cursor);
    let px = r.pixels().expect("dib pixels").to_vec();
    if let Ok(dir) = std::env::var("FALLBACK_SHOT_OUT") {
        let bmp = encode_bmp24(w as usize, h as usize, &px);
        std::fs::write(format!("{dir}/fallback-{name}-{dpi}.bmp"), bmp).unwrap();
    }
    Shot {
        px,
        w,
        h,
        cell: r.cell_size(),
        origin: r.origin(0, 0),
    }
}

#[test]
fn missing_glyphs_come_from_the_fallback_list_not_the_primary_box() {
    let Some(f) = fonts() else {
        eprintln!("fallback_render: no usable font combination installed, skipping");
        return;
    };
    // U+FFFF is in no font: the primary font's box, the reference "tofu". U+0378 and U+0379 are
    // unassigned, so no font has them either. The "no list" case uses only those: the built-in chain
    // is part of the product, and on Windows it draws U+276F and U+2713 (Segoe UI Symbol) even
    // without a list.
    let text = "\u{FFFF} \u{276F} \u{2713} \u{4E2D}\u{6587} ";
    let unassigned = "\u{FFFF} \u{378} \u{379} \u{378} ";
    let list = format!("{}, {}", f.symbols, f.cjk);
    for dpi in DPIS {
        let plain = render(&config(&f.primary, ""), dpi, unassigned, None, "plain");
        let with = render(&config(&f.primary, &list), dpi, text, None, "chain");
        let tofu = plain.cells(0, 0, 1);
        let tofu_glyph = plain.strong(0, 0, 1);
        assert!(plain.ink(0, 0, 1) > 0, "dpi {dpi}: the box has ink");
        // Without a fallback list every missing character is the same box ...
        for col in [2, 4, 6] {
            same_glyph(&plain.strong(0, col, 1), &tofu_glyph)
                .unwrap_or_else(|e| panic!("dpi {dpi}: col {col}: {e}"));
        }
        // ... with it the symbols and the first half of each wide character are real glyphs.
        for col in [2, 4, 6, 7] {
            assert_ne!(
                with.cells(0, col, 1),
                tofu,
                "dpi {dpi}: col {col} is still the box"
            );
            assert!(with.ink(0, col, 1) > 0, "dpi {dpi}: col {col} is blank");
        }
        // The box of the unassigned character itself stays the primary's.
        same_glyph(&with.strong(0, 0, 1), &tofu_glyph)
            .unwrap_or_else(|e| panic!("dpi {dpi}: col 0: {e}"));
        assert_eq!(plain.cells(0, 6, 4).len(), with.cells(0, 6, 4).len());
    }
}

#[test]
fn fallback_glyphs_stay_inside_their_cells_at_every_dpi() {
    let Some(f) = fonts() else {
        eprintln!("fallback_render: no usable font combination installed, skipping");
        return;
    };
    let proportional = first_installed(PROPORTIONAL).unwrap_or(f.symbols.clone());
    // Blank cells all around: a glyph that overflows would leave ink in them.
    let text = "  \u{276F}  \u{2713}  \u{4E2D}  \u{D55C}  \u{2605}";
    for symbols in [&f.symbols, &proportional] {
        let list = format!("{symbols}, {}", f.cjk);
        for dpi in DPIS {
            let s = render(&config(&f.primary, &list), dpi, text, None, "inside");
            let boxes = [(0, 2, 1), (0, 5, 1), (0, 8, 2), (0, 12, 2), (0, 16, 1)];
            // The last star would be at column 16, past the 16-column grid: it wraps to row 1.
            let boxes: Vec<_> = boxes
                .iter()
                .map(|&(r, c, n)| if c >= 16 { (1, 0, n) } else { (r, c, n) })
                .collect();
            for &(row, col, n) in &boxes {
                assert!(
                    s.ink(row, col, n) > 0,
                    "{symbols} dpi {dpi}: ({row}, {col}) is blank"
                );
            }
            s.only_inside(&boxes)
                .unwrap_or_else(|e| panic!("{symbols} at {dpi} dpi: {e}"));
        }
    }
}

#[test]
fn a_batch_of_cells_draws_like_the_cells_one_by_one() {
    let Some(f) = fonts() else {
        eprintln!("fallback_render: no usable font combination installed, skipping");
        return;
    };
    let cfg = config(&f.primary, &format!("{}, {}", f.symbols, f.cjk));
    let together = render(&cfg, 96, "\u{276F}\u{2713}\u{4E2D}\u{2605}", None, "batch");
    // Columns: 0 and 1 narrow, 2-3 wide, 4 narrow.
    for (text, col, n) in [
        ("\u{276F}", 0, 1),
        (" \u{2713}", 1, 1),
        ("  \u{4E2D}", 2, 2),
        ("    \u{2605}", 4, 1),
    ] {
        let alone = render(&cfg, 96, text, None, "single");
        // The same glyph in the same place. Only the glyph's strokes are compared: the batch clips to
        // the whole run and a single cell to its own box, so the faint fringe at a cell edge may
        // differ on Windows, but a glyph drawn at another x does not.
        same_glyph(&together.strong(0, col, n), &alone.strong(0, col, n))
            .unwrap_or_else(|e| panic!("column {col}: {e}"));
        // Diagnostic for a run on Windows (`--nocapture`): how many pixels differ at all.
        let (a, b) = (together.cells(0, col, n), alone.cells(0, col, n));
        let exact = a.iter().zip(&b).filter(|(p, q)| p != q).count();
        if exact > 0 {
            eprintln!(
                "column {col}: {exact} of {} pixels differ (strokes compared)",
                a.len()
            );
        }
    }
}

#[test]
fn ascii_and_known_glyphs_are_untouched_by_the_chain() {
    let Some(f) = fonts() else {
        eprintln!("fallback_render: no usable font combination installed, skipping");
        return;
    };
    let text = "hello, world \u{e9}\u{436}";
    let a = render(&config(&f.primary, ""), 96, text, None, "ascii-a");
    let b = render(
        &config(&f.primary, &format!("{}, {}", f.symbols, f.cjk)),
        96,
        text,
        None,
        "ascii-b",
    );
    assert_eq!(a.px, b.px);
}

#[test]
fn style_inverse_and_the_block_cursor_apply_to_fallback_glyphs() {
    let Some(f) = fonts() else {
        eprintln!("fallback_render: no usable font combination installed, skipping");
        return;
    };
    let cfg = config(&f.primary, &format!("{}, {}", f.symbols, f.cjk));
    let default_fg = {
        let c = Config::default().colors.foreground;
        [c.r, c.g, c.b]
    };
    // Bold and italic each get their own font of the fallback family and still fit.
    let styled = render(
        &cfg,
        96,
        "\x1b[1m\u{276F}\x1b[0m \x1b[3m\u{2713}\x1b[0m \x1b[1;3m\u{4E2D}",
        None,
        "style",
    );
    for (col, n) in [(0, 1), (2, 1), (4, 2)] {
        assert!(styled.ink(0, col, n) > 0, "column {col} is blank");
    }
    styled
        .only_inside(&[(0, 0, 1), (0, 2, 1), (0, 4, 2)])
        .unwrap();
    // Inverse video: the cell background is the default foreground.
    let inv = render(&cfg, 96, "\x1b[7m\u{2713}", None, "inverse");
    let (cw, ch) = inv.cell;
    assert_eq!(inv.at(inv.origin.0, inv.origin.1 + ch - 1), default_fg);
    assert!(
        nearer(&inv.cells(0, 0, 1), bg(), default_fg),
        "inverse glyph is drawn in the background colour"
    );
    // A filled block cursor: cursor colour behind, the glyph in the cell's background colour.
    let cursor = CursorView {
        row: 0,
        col: 2,
        shape: CursorShape::Block,
        focused: true,
    };
    let cur = render(&cfg, 96, "ab\u{4E2D}", Some(cursor), "cursor");
    let c = Config::default().colors.cursor;
    let cursor_color = [c.r, c.g, c.b];
    assert_eq!(
        cur.at(cur.origin.0 + 2 * cw, cur.origin.1 + ch - 1),
        cursor_color
    );
    assert_eq!(
        cur.at(cur.origin.0 + 4 * cw - 1, cur.origin.1),
        cursor_color
    );
    assert!(
        nearer(&cur.cells(0, 2, 2), bg(), cursor_color),
        "glyph shows in the background colour"
    );
}

#[test]
fn ideographic_space_is_blank_not_a_box() {
    let Some(f) = fonts() else {
        eprintln!("fallback_render: no usable font combination installed, skipping");
        return;
    };
    let cfg = config(&f.primary, "");
    let s = render(&cfg, 96, "a\u{3000}b", None, "space");
    assert_eq!(s.ink(0, 1, 2), 0);
    assert!(s.ink(0, 0, 1) > 0 && s.ink(0, 3, 1) > 0);
}

#[test]
fn a_glyph_wider_than_its_cell_is_scaled_down_not_cropped() {
    let Some(f) = fonts() else {
        eprintln!("fallback_render: no usable font combination installed, skipping");
        return;
    };
    let Some(wide) = first_installed(PROPORTIONAL) else {
        return;
    };
    let mut tried = 0;
    // Big symbols, drawn at the size the proportional font gives them when it is the primary
    // font (its own cells are as narrow, so the glyph sticks out into the blanks around it) and
    // as a fallback glyph in a cell of the fixed-width primary font.
    for ch in ['\u{2B24}', '\u{25CF}', '\u{2605}', '\u{2713}'] {
        let text = format!("  {ch}  ");
        let natural = render(&config(&wide, ""), 96, &text, None, "natural");
        let (nat_w, nat_h) = natural.ink_size(0, 0, 5);
        let fb = render(&config(&f.primary, &wide), 96, &text, None, "fitted");
        let (fit_w, fit_h) = fb.ink_size(0, 2, 1);
        let cell_w = fb.cell.0;
        if nat_w <= cell_w + 1 {
            continue;
        }
        tried += 1;
        assert!(
            fit_w <= cell_w,
            "{ch}: {fit_w} wider than the {cell_w} pixel cell"
        );
        assert!(
            fit_h < nat_h,
            "{ch}: {fit_h} is not smaller than the natural {nat_h}"
        );
        assert!(
            fit_w * 2 > cell_w,
            "{ch}: {fit_w} is tiny next to the {cell_w} pixel cell"
        );
        // The shape keeps its proportions (within hinting): a cropped glyph is too narrow.
        let (a, b) = (fit_w * nat_h, nat_w * fit_h);
        assert!(
            (a - b).abs() * 5 <= b,
            "{ch}: aspect {fit_w}x{fit_h} against natural {nat_w}x{nat_h}"
        );
    }
    if tried == 0 {
        eprintln!("fallback_render: no glyph of {wide} is wider than a cell, skipping");
    }
}
