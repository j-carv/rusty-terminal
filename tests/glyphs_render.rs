//! Renders box, block and Powerline glyphs through the real GDI renderer (off-screen DIB) and
//! checks that the built-in shapes join across cells at several DPIs. Set `GLYPH_GRID_OUT` to a
//! directory to also write `glyphs-<dpi>.bmp` (used by `scripts/demo/glyph-shots.sh`).
#![cfg(windows)]

use rterm::core::config::Config;
use rterm::core::grid::CursorShape;
use rterm::core::vt::Terminal;
use rterm::platform::render::{encode_bmp24, CursorView, Renderer, Surface};

const DPIS: [u32; 3] = [96, 144, 192];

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

    /// Pixel at offset `(dx, dy)` inside the cell `(row, col)`.
    fn in_cell(&self, row: i32, col: i32, dx: i32, dy: i32) -> [u8; 3] {
        self.at(
            self.origin.0 + col * self.cell.0 + dx,
            self.origin.1 + row * self.cell.1 + dy,
        )
    }
}

fn render(
    config: &Config,
    dpi: u32,
    cols: usize,
    rows: usize,
    text: &str,
    cursor: Option<CursorView>,
) -> Shot {
    let mut r = Renderer::new(config, dpi, Surface::Dib);
    let (w, h) = r.client_size_for(cols, rows);
    r.resize(w, h);
    let mut term = Terminal::new(cols, rows);
    term.feed(text.as_bytes());
    r.draw_all(&term.grid, cursor);
    Shot {
        px: r.pixels().expect("dib pixels").to_vec(),
        w,
        h,
        cell: r.cell_size(),
        origin: r.origin(0, 0),
    }
}

const FG: [u8; 3] = [0xFF, 0x00, 0x00];

/// Terminal text drawn in pure red so glyph pixels are easy to tell from the background.
fn red(s: &str) -> String {
    format!("\x1b[38;2;255;0;0m{s}\x1b[0m")
}

#[test]
fn lines_join_across_cells_at_every_dpi() {
    let text = red("┌─┬─┐\r\n│ │ │\r\n├─┼─┤\r\n│ │ │\r\n╰─┴─╯");
    for dpi in DPIS {
        let s = render(&Config::default(), dpi, 8, 6, &text, None);
        let (cw, ch) = s.cell;
        // Pixel of the horizontal and vertical centre lines (the same formula as the glyphs).
        let t = ((dpi + 48) / 96) as i32;
        let (lx, ly) = ((cw - t) / 2, (ch - t) / 2);
        // The line of row 2 runs from the middle of cell 0 to the middle of cell 4 unbroken.
        for x in (cw / 2)..(4 * cw + cw / 2) {
            assert_eq!(s.in_cell(2, 0, x, ly), FG, "dpi {dpi}: gap at x={x}");
        }
        // The vertical line of column 2 runs from the middle of row 0 to the middle of row 4.
        for y in (ch / 2)..(4 * ch + ch / 2) {
            assert_eq!(s.in_cell(0, 2, lx, y), FG, "dpi {dpi}: gap at y={y}");
        }
        // Cells without glyphs stay background, and the corner cell is not a full block.
        assert_ne!(s.in_cell(1, 1, 0, 0), FG);
        assert_ne!(s.in_cell(0, 0, 0, 0), FG);
    }
}

#[test]
fn rounded_corners_are_curved_and_meet_the_lines() {
    let text = red("╭─╮\r\n│ │\r\n╰─╯");
    for dpi in DPIS {
        let s = render(&Config::default(), dpi, 4, 4, &text, None);
        let (cw, ch) = s.cell;
        let t = ((dpi + 48) / 96) as i32;
        let (lx, ly) = ((cw - t) / 2, (ch - t) / 2);
        // The arc leaves the cell on the middle rows/columns of the right and bottom edges ...
        assert_eq!(s.in_cell(0, 0, cw - 1, ly), FG);
        assert_eq!(s.in_cell(0, 0, lx, ch - 1), FG);
        // ... and does not fill the square elbow position a plain corner would.
        assert_ne!(s.in_cell(0, 0, lx, ly), FG, "dpi {dpi}: square elbow");
        // Next cell's line continues at the same row.
        assert_eq!(s.in_cell(0, 1, 0, ly), FG);
    }
}

#[test]
fn blocks_and_shades_fill_the_cell() {
    let text = format!("{}{}", red("█▀▄"), "\x1b[38;2;255;0;0m▒\x1b[0m");
    for dpi in DPIS {
        let s = render(&Config::default(), dpi, 4, 2, &text, None);
        let (cw, ch) = s.cell;
        for (x, y) in [(0, 0), (cw - 1, ch - 1), (cw / 2, ch / 2)] {
            assert_eq!(s.in_cell(0, 0, x, y), FG);
        }
        assert_eq!(s.in_cell(0, 1, 0, 0), FG);
        assert_ne!(s.in_cell(0, 1, 0, ch - 1), FG);
        assert_ne!(s.in_cell(0, 2, 0, 0), FG);
        assert_eq!(s.in_cell(0, 2, 0, ch - 1), FG);
        // A shade is the foreground blended with the background: neither of the two.
        let mid = s.in_cell(0, 3, cw / 2, ch / 2);
        assert_ne!(mid, FG);
        assert_ne!(mid, s.in_cell(1, 0, 0, 0));
        assert!(mid[0] > 0x20 && mid[0] < 0xE0, "{mid:?}");
    }
}

#[test]
fn powerline_arrow_uses_foreground_on_the_next_background() {
    // Red arrow on a blue background: the flat edge is red, the tip area is blue.
    let text = "\x1b[38;2;255;0;0;48;2;0;0;255m\u{E0B0}\x1b[0m";
    for dpi in DPIS {
        let s = render(&Config::default(), dpi, 3, 1, text, None);
        let (cw, ch) = s.cell;
        assert_eq!(s.in_cell(0, 0, 0, 0), FG);
        assert_eq!(s.in_cell(0, 0, 0, ch - 1), FG);
        assert_eq!(s.in_cell(0, 0, cw - 1, 0), [0, 0, 255]);
        assert_eq!(s.in_cell(0, 0, cw - 2, ch / 2), FG);
    }
}

#[test]
fn block_cursor_inverts_a_builtin_glyph() {
    let cursor = Some(CursorView {
        row: 0,
        col: 0,
        shape: CursorShape::Block,
        focused: true,
    });
    let cfg = Config::default();
    let s = render(&cfg, 96, 3, 1, &red("─█"), cursor);
    let (cw, ch) = s.cell;
    let bg = s.at(s.w - 1, s.h - 1);
    let (_, ly) = ((cw - 1) / 2, (ch - 1) / 2);
    // Over the cursor, the line takes the cell's background and the rest is the cursor colour.
    assert_eq!(s.in_cell(0, 0, 0, ly), bg);
    let cursor_color = s.in_cell(0, 0, 0, 0);
    assert_ne!(cursor_color, bg);
    assert_ne!(cursor_color, FG);
    assert_eq!(s.in_cell(0, 0, cw - 1, ch - 1), cursor_color);
    // The next cell is a plain full block.
    assert_eq!(s.in_cell(0, 1, 3, 3), FG);
}

#[test]
fn inverse_selection_and_the_switch_follow_the_same_path() {
    let off = Config {
        font: rterm::core::config::Font {
            builtin_glyphs: false,
            ..Config::default().font
        },
        ..Config::default()
    };
    // Inverse video swaps the colours of a block: red background, default background glyph.
    let text = "\x1b[38;2;255;0;0;7m█\x1b[0m";
    let on = render(&Config::default(), 96, 2, 1, text, None);
    let bg = on.at(on.w - 1, on.h - 1);
    assert_eq!(on.in_cell(0, 0, 0, 0), bg);
    assert_eq!(on.in_cell(0, 0, on.cell.0 - 1, on.cell.1 - 1), bg);
    // With the switch off the font draws the cell: it must still render without trouble.
    let font = render(&off, 96, 2, 1, text, None);
    assert_eq!(font.in_cell(0, 1, 0, 0), bg);
}

/// Builds the glyph grid shown in `docs/screenshots/ui-glyphs.png`.
fn grid_text() -> String {
    let put = |row: usize, col: usize, s: &str| format!("\x1b[{};{}H{s}", row + 1, col + 1);
    let spaced = |first: u32, n: u32, step: u32| -> String {
        (0..n)
            .map(|i| format!("{} ", char::from_u32(first + i * step).unwrap()))
            .collect()
    };
    let mut t = String::from("\x1b[38;2;200;205;215m");
    for r in 0..8u32 {
        t += &put(r as usize, 1, &spaced(0x2500 + 16 * r, 16, 1));
    }
    t += &put(9, 1, &spaced(0x2580, 16, 1));
    t += &put(10, 1, &spaced(0x2590, 16, 1));
    t += &put(12, 1, &spaced(0xE0B0, 16, 1));
    t += &put(14, 1, &spaced(0x2801, 16, 17));
    t += &put(15, 1, &spaced(0x2800 + 0x40, 16, 3));
    t += &put(17, 1, &spaced(0x1FB00, 16, 1));
    // Shapes that join: frames, a grid and a Powerline bar.
    let (c, d) = (36, 2);
    for (i, line) in [
        "╭────────┬────────╮",
        "│        │        │",
        "├────────┼────────┤",
        "│        │        │",
        "╰────────┴────────╯",
        "",
        "╔════════╦════════╗",
        "║        ║        ║",
        "╠════════╬════════╣",
        "║        ║        ║",
        "╚════════╩════════╝",
        "",
        "┏━━━━━━━━┳━━━━━━━━┓",
        "┃        ┃        ┃",
        "┗━━━━━━━━┻━━━━━━━━┛",
    ]
    .iter()
    .enumerate()
    {
        t += &put(d + i, c, line);
    }
    t += &put(
        19,
        c,
        "\x1b[38;2;20;24;30;48;2;120;170;250m  main \x1b[38;2;120;170;250;48;2;150;210;130m\u{E0B0}\
         \x1b[38;2;20;24;30;48;2;150;210;130m  + 3 \x1b[38;2;150;210;130;48;2;70;75;90m\u{E0B0}\
         \x1b[38;2;230;235;245;48;2;70;75;90m ~/rusty \x1b[38;2;70;75;90;49m\u{E0B0}\x1b[0m",
    );
    t += &put(
        21,
        c,
        "\x1b[38;2;250;180;100;49m\u{E0B6}\x1b[38;2;20;24;30;48;2;250;180;100m 12:04 \
         \x1b[38;2;250;180;100;49m\u{E0B4}\x1b[0m \
         \x1b[38;2;240;140;150m\u{E0B8}\u{E0B9}\u{E0BA}\u{E0BB}\u{E0BC}\u{E0BD}\u{E0BE}\u{E0BF}\x1b[0m",
    );
    t
}

#[test]
fn glyph_grid_renders_at_two_dpis() {
    let text = grid_text();
    let out = std::env::var_os("GLYPH_GRID_OUT").map(std::path::PathBuf::from);
    for dpi in [96, 192] {
        let s = render(&Config::default(), dpi, 64, 24, &text, None);
        let inked = (0..s.h)
            .step_by(2)
            .flat_map(|y| (0..s.w).step_by(2).map(move |x| (x, y)))
            .filter(|&(x, y)| s.at(x, y) != s.at(0, 0))
            .count();
        assert!(inked > 500, "dpi {dpi}: grid looks empty ({inked})");
        if let Some(dir) = &out {
            let bmp = encode_bmp24(s.w as usize, s.h as usize, &s.px);
            std::fs::write(dir.join(format!("glyphs-{dpi}.bmp")), bmp).expect("write bmp");
        }
    }
}
