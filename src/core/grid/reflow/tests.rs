use super::*;
use crate::core::vt::Terminal;

fn term(cols: usize, rows: usize, input: &str) -> Terminal {
    let mut t = Terminal::new(cols, rows);
    t.feed(input.as_bytes());
    t
}

fn text_of(g: &Grid, cells: &[Cell]) -> String {
    let mut s = String::new();
    for &c in cells {
        g.push_cell_text(c, &mut s);
    }
    s.trim_end().to_string()
}

fn screen(g: &Grid) -> Vec<String> {
    (0..g.rows()).map(|r| text_of(g, &g.row(r).cells)).collect()
}

fn history(g: &Grid) -> Vec<String> {
    let mut out = Vec::new();
    g.scrollback()
        .for_each_line(|cells, _| out.push(text_of(g, cells)));
    out
}

#[test]
fn saved_cursor_keeps_its_logical_position() {
    // DECSC after "hello wor", then the line continues.
    let mut t = term(20, 4, "hello wor\x1b7ld foo");
    t.resize(5, 4);
    assert_eq!(&screen(&t.grid)[..3], ["hello", " worl", "d foo"]);
    // Restoring and writing lands on the character that followed the saved position.
    t.feed(b"\x1b8X");
    assert_eq!(&screen(&t.grid)[..3], ["hello", " worX", "d foo"]);
    t.grid.check_invariants().unwrap();
    // The same while the alternate screen is up (the saved cursor then stands for the main one).
    let mut t = term(20, 4, "hello wor\x1b[?1049hxyz");
    t.resize(5, 4);
    t.feed(b"\x1b[?1049l");
    assert_eq!(t.grid.cursor().row, 1);
    assert_eq!(t.grid.cursor().col, 4);
}

#[test]
fn saved_cursor_of_the_other_screen_is_only_clamped() {
    let mut t = term(10, 4, "main\x1b[?1049h\x1b[3;9H\x1b7");
    t.resize(5, 2);
    t.grid.check_invariants().unwrap();
    t.feed(b"\x1b8");
    let c = t.grid.cursor();
    assert!(c.row < 2 && c.col < 5);
}

#[test]
fn pending_wrap_follows_the_logical_position() {
    let mut t = term(4, 3, "abcd");
    assert!(t.grid.cursor().pending_wrap);
    t.resize(2, 3);
    let c = t.grid.cursor();
    assert_eq!((c.row, c.col, c.pending_wrap), (1, 1, true));
    assert_eq!(&screen(&t.grid)[..2], ["ab", "cd"]);
    // Widening: the cursor sits after the last character, no longer pending.
    t.resize(8, 3);
    let c = t.grid.cursor();
    assert_eq!((c.row, c.col, c.pending_wrap), (0, 4, false));
    // Typing continues on the same line.
    t.feed(b"ef");
    assert_eq!(screen(&t.grid)[0], "abcdef");
    // A cursor right after the last cell of a full row becomes a pending wrap.
    t.resize(6, 3);
    assert!(t.grid.cursor().pending_wrap);
    t.feed(b"g");
    assert_eq!(&screen(&t.grid)[..2], ["abcdef", "g"]);
    t.grid.check_invariants().unwrap();
}

#[test]
fn height_change_keeps_a_pending_wrap() {
    let mut t = term(4, 3, "abcd");
    t.resize(4, 6);
    assert!(t.grid.cursor().pending_wrap);
    t.feed(b"e");
    assert_eq!(&screen(&t.grid)[..2], ["abcd", "e"]);
}

#[test]
fn wide_character_filler_is_not_text_but_a_real_space_is() {
    // The wide character does not fit after "abc ": a flagged filler is left behind.
    let mut t = term(5, 3, "abc \u{4e2d}d");
    assert!(t.grid.row(0).cells[4].is_pad());
    assert!(t.grid.row(0).wrapped);
    t.resize(20, 3);
    assert_eq!(screen(&t.grid)[0], "abc \u{4e2d}d");
    assert!(t.grid.row(0).cells.iter().all(|c| !c.is_pad()));
    t.resize(5, 3);
    assert!(t.grid.row(0).cells[4].is_pad());
    assert_eq!(screen(&t.grid)[1], "\u{4e2d}d");
    // A real space at the last column followed by a wide character is kept.
    let mut t = term(5, 3, "abcd \u{4e2d}");
    assert!(!t.grid.row(0).cells[4].is_pad());
    t.resize(20, 3);
    assert_eq!(screen(&t.grid)[0], "abcd \u{4e2d}");
    t.grid.check_invariants().unwrap();
}

#[test]
fn one_column_degrades_wide_characters_and_widening_restores_them() {
    let mut t = term(6, 4, "a\u{4e2d}b");
    t.resize(1, 6);
    t.grid.check_invariants().unwrap();
    assert!((0..6).all(|r| !t.grid.row(r).cells[0].is_wide()));
    t.resize(6, 4);
    t.grid.check_invariants().unwrap();
    assert!(t.grid.cell(0, 1).is_wide() && t.grid.cell(0, 2).is_spacer());
    assert_eq!(screen(&t.grid)[0], "a\u{4e2d}b");
    assert_eq!((t.grid.cursor().row, t.grid.cursor().col), (0, 4));
}

#[test]
fn clusters_and_styles_survive() {
    let mut t = term(8, 4, "\x1b[1;31ma\u{301}bcdefgh\x1b[0m\x1b[4mij");
    t.resize(3, 6);
    let g = &t.grid;
    assert_eq!(screen(g)[..3], ["a\u{301}bc", "def", "ghi"]);
    assert!(g
        .style(g.cell(0, 0).style)
        .has(crate::core::style::attr::BOLD));
    assert_eq!(
        g.style(g.cell(2, 2).style).underline,
        crate::core::style::Underline::Single
    );
    g.check_invariants().unwrap();
}

#[test]
fn rows_below_the_cursor_that_do_not_fit_are_dropped_without_panicking() {
    // The cursor is on the first row; long lines below it grow when the screen narrows.
    let mut t = term(
        20,
        6,
        "\x1b[2;1H0123456789012345678\x1b[3;1H0123456789012345678\x1b[4;1H0123456789012345678\x1b[H",
    );
    t.resize(4, 3);
    t.grid.check_invariants().unwrap();
    assert_eq!(t.grid.cursor().row, 0);
    t.resize(30, 3);
    t.grid.check_invariants().unwrap();
}

#[test]
fn alternate_screen_is_cut_and_padded_not_reflowed() {
    let mut t = term(8, 3, "\x1b[?1049h\x1b[Habcdefgh\r\nxy");
    t.resize(4, 3);
    assert_eq!(&screen(&t.grid)[..2], ["abcd", "xy"]);
    assert_eq!(t.grid.cursor().row, 1);
    t.resize(8, 3);
    assert_eq!(&screen(&t.grid)[..2], ["abcd", "xy"]);
    assert!(t.grid.cursor().col < 8);
}

#[test]
fn tab_stops_keep_custom_columns_and_get_defaults_on_new_ones() {
    let mut t = term(10, 2, "\x1b[3g\x1b[1;4H\x1bH");
    t.resize(20, 2);
    t.feed(b"\x1b[1;1H\t");
    assert_eq!(t.grid.cursor().col, 3, "custom stop kept");
    t.feed(b"\t");
    assert_eq!(t.grid.cursor().col, 16, "new columns have stops every 8");
    t.resize(5, 2);
    t.feed(b"\x1b[1;1H\t\t");
    assert_eq!(t.grid.cursor().col, 4);
}

#[test]
fn every_row_is_dirty_after_a_resize() {
    for (c, r) in [(10, 6), (12, 3), (7, 9), (7, 4)] {
        let mut t = term(10, 5, "abc\r\ndef");
        t.grid.clear_dirty();
        t.resize(c, r);
        assert!((0..r).all(|row| t.grid.is_dirty(row)));
    }
}

#[test]
fn resize_epoch_changes_on_every_resize() {
    let mut t = term(10, 5, "x");
    let e = t.grid.resize_epoch();
    t.resize(10, 5);
    assert_eq!(t.grid.resize_epoch(), e);
    t.resize(10, 6);
    assert_eq!(t.grid.resize_epoch(), e + 1);
    t.resize(11, 6);
    assert_eq!(t.grid.resize_epoch(), e + 2);
}

#[test]
fn scrolled_back_view_stays_on_the_same_text() {
    let mut t = Terminal::new(20, 4);
    for i in 0..40 {
        t.feed(format!("line number {i}\r\n").as_bytes());
    }
    t.grid.scroll_display(10);
    let mut buf = LineBuf::new();
    let top = |g: &Grid, buf: &mut LineBuf| {
        let (cells, _) = g.view_row(0, buf);
        text_of(g, cells)
    };
    assert_eq!(top(&t.grid, &mut buf), "line number 27");
    t.resize(40, 4);
    assert!(top(&t.grid, &mut buf).starts_with("line number "));
    assert!(t.grid.display_offset() > 0);
    t.resize(10, 4);
    assert!(t.grid.display_offset() > 0);
    // Each logical line is now two rows; the view top is still on the start of line 27.
    assert_eq!(top(&t.grid, &mut buf), "line numbe");
    t.grid.check_invariants().unwrap();
}

fn many_lines(cols: usize, rows: usize, lines: usize, eager: usize) -> Terminal {
    let mut t = Terminal::new(cols, rows);
    t.grid.set_scrollback_limit(100_000);
    t.grid.set_eager_reflow_rows(eager);
    for i in 0..lines {
        t.feed(format!("{i:04} abcdefghijklmnopqrstuvwxyz\r\n").as_bytes());
    }
    t
}

#[test]
fn old_rows_wait_for_the_lazy_steps() {
    let mut t = many_lines(40, 5, 300, 20);
    t.resize(10, 5);
    let pending = t.grid.reflow_pending_rows();
    assert!(pending > 200, "{pending}");
    let epoch = t.grid.resize_epoch();
    // The newest rows are rewrapped (3 rows per line), the oldest keep their old layout.
    let hist = history(&t.grid);
    assert_eq!(hist[0], "0000 abcdefghijklmnopqrstuvwxyz");
    assert_eq!(
        hist[hist.len() - 4..],
        ["0298 abcde", "fghijklmno", "pqrstuvwxy", "z"]
    );
    // Steps shrink the pending part from its newest end and eventually finish.
    let mut last = pending;
    let mut steps = 0;
    while t.grid.reflow_step(50) {
        let now = t.grid.reflow_pending_rows();
        assert!(now < last);
        last = now;
        steps += 1;
        t.grid.check_invariants().unwrap();
    }
    assert!(steps >= 3);
    assert_eq!(t.grid.reflow_pending_rows(), 0);
    assert!(t.grid.resize_epoch() > epoch);
    let hist = history(&t.grid);
    assert_eq!(hist[..4], ["0000 abcde", "fghijklmno", "pqrstuvwxy", "z"]);
    assert_eq!(hist.len(), 299 * 4);
    assert!(!t.grid.reflow_step(50));
}

#[test]
fn a_second_resize_leaves_old_rows_pending_and_a_step_catches_up() {
    let mut t = many_lines(40, 5, 300, 20);
    t.resize(10, 5);
    t.resize(25, 5);
    assert!(t.grid.reflow_pending_rows() > 0);
    while t.grid.reflow_step(64) {}
    let hist = history(&t.grid);
    assert_eq!(hist[0], "0000 abcdefghijklmnopqrst");
    assert_eq!(hist[1], "uvwxyz");
    t.grid.check_invariants().unwrap();
}

#[test]
fn lazy_steps_keep_the_scrolled_view_on_its_text() {
    let mut t = many_lines(40, 5, 300, 20);
    t.resize(10, 5);
    t.grid.set_display_offset(t.grid.scrollback().len() - 3);
    let mut buf = LineBuf::new();
    let first = |g: &Grid, buf: &mut LineBuf| {
        let (cells, _) = g.view_row(0, buf);
        text_of(g, cells)
    };
    // The view is in the part with the old layout: cut to the new width.
    assert_eq!(first(&t.grid, &mut buf), "0003 abcde");
    while t.grid.reflow_step(40) {
        t.grid.check_invariants().unwrap();
        assert_eq!(first(&t.grid, &mut buf), "0003 abcde");
    }
    assert_eq!(first(&t.grid, &mut buf), "0003 abcde");
}

#[test]
fn limit_drops_rows_that_a_narrow_layout_does_not_keep() {
    let mut t = Terminal::new(20, 3);
    t.grid.set_scrollback_limit(20);
    for i in 0..30 {
        t.feed(format!("{i:02} abcdefghijklmn\r\n").as_bytes());
    }
    t.resize(5, 3);
    t.grid.check_invariants().unwrap();
    assert_eq!(t.grid.scrollback().len(), 20);
    while t.grid.reflow_step(7) {}
    assert_eq!(t.grid.scrollback().len(), 20);
    t.grid.check_invariants().unwrap();
}
