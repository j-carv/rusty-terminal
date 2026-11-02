use super::*;
use crate::core::vt::Terminal;

fn term(cols: usize, rows: usize, input: &str) -> Terminal {
    let mut t = Terminal::new(cols, rows);
    t.feed(input.as_bytes());
    t
}

fn p(line: u64, col: usize) -> Pos {
    Pos { line, col }
}

fn select(g: &Grid, a: Pos, b: Pos, mode: SelectionMode) -> Selection {
    let mut s = Selection::new();
    s.start(g, a, mode);
    s.update(g, b);
    s
}

const SEP: &str = DEFAULT_WORD_SEPARATORS;

#[test]
fn simple_selection_within_a_row() {
    let t = term(20, 3, "hello world");
    let s = select(&t.grid, p(0, 6), p(0, 10), SelectionMode::Simple);
    assert_eq!(s.text(&t.grid, LineEnding::CrLf), "world");
    assert!(s.contains(p(0, 6)) && s.contains(p(0, 10)));
    assert!(!s.contains(p(0, 5)) && !s.contains(p(0, 11)) && !s.contains(p(1, 6)));
    assert_eq!(s.col_range(0), Some((6, 10)));
    assert_eq!(s.col_range(1), None);
}

#[test]
fn backwards_drag_is_normalised() {
    let t = term(20, 3, "hello world");
    let s = select(&t.grid, p(0, 10), p(0, 6), SelectionMode::Simple);
    assert_eq!(s.range(), Some((p(0, 6), p(0, 10))));
    assert_eq!(s.text(&t.grid, LineEnding::CrLf), "world");
}

#[test]
fn click_without_drag_is_empty() {
    let t = term(20, 3, "hello");
    let mut s = Selection::new();
    assert!(s.is_empty() && !s.is_active());
    s.start(&t.grid, p(0, 1), SelectionMode::Simple);
    assert!(s.is_active() && s.is_empty());
    s.update(&t.grid, p(0, 1));
    assert!(s.is_empty());
    s.update(&t.grid, p(0, 3));
    assert!(!s.is_empty());
    s.clear();
    assert!(!s.is_active() && s.text(&t.grid, LineEnding::CrLf).is_empty() && s.range().is_none());
}

#[test]
fn hard_lines_use_crlf_and_trailing_blanks_are_trimmed() {
    let t = term(20, 4, "one   \r\n\r\nthree");
    let s = select(&t.grid, p(0, 0), p(2, 19), SelectionMode::Simple);
    assert_eq!(s.text(&t.grid, LineEnding::CrLf), "one\r\n\r\nthree");
    // The first row starts mid-line, the last ends mid-line.
    let s = select(&t.grid, p(0, 1), p(2, 2), SelectionMode::Simple);
    assert_eq!(s.text(&t.grid, LineEnding::CrLf), "ne\r\n\r\nthr");
}

#[test]
fn soft_wrapped_rows_join_without_newline() {
    let t = term(5, 4, "abcdefghijkl\r\nxy");
    let s = select(&t.grid, p(0, 0), p(3, 4), SelectionMode::Simple);
    assert_eq!(s.text(&t.grid, LineEnding::CrLf), "abcdefghijkl\r\nxy");
    let s = select(&t.grid, p(0, 3), p(1, 1), SelectionMode::Simple);
    assert_eq!(s.text(&t.grid, LineEnding::CrLf), "defg");
}

#[test]
fn spaces_at_a_soft_wrap_are_kept() {
    let t = term(5, 3, "ab   cd");
    let s = select(&t.grid, p(0, 0), p(1, 4), SelectionMode::Simple);
    assert_eq!(s.text(&t.grid, LineEnding::CrLf), "ab   cd");
}

#[test]
fn wide_characters_and_clusters() {
    let t = term(10, 3, "a中b e\u{301}x");
    let g = &t.grid;
    // Starting on the spacer of the wide character selects the whole character.
    let s = select(g, p(0, 2), p(0, 3), SelectionMode::Simple);
    assert_eq!(s.range(), Some((p(0, 1), p(0, 3))));
    assert_eq!(s.text(g, LineEnding::CrLf), "中b");
    // Ending on the lead includes the spacer.
    let s = select(g, p(0, 0), p(0, 1), SelectionMode::Simple);
    assert_eq!(s.range(), Some((p(0, 0), p(0, 2))));
    assert_eq!(s.text(g, LineEnding::CrLf), "a中");
    let s = select(g, p(0, 0), p(0, 9), SelectionMode::Simple);
    assert_eq!(s.text(g, LineEnding::CrLf), "a中b e\u{301}x");
}

#[test]
fn wide_character_moved_by_the_right_edge_does_not_leave_a_blank() {
    // "ab中" in 3 columns: the wide char does not fit after "ab" and moves down.
    let t = term(3, 3, "ab中c");
    assert!(t.grid.row(0).wrapped);
    let s = select(&t.grid, p(0, 0), p(1, 2), SelectionMode::Simple);
    assert_eq!(s.text(&t.grid, LineEnding::CrLf), "ab中c");
}

#[test]
fn word_selection_expands_and_extends_by_words() {
    let t = term(40, 3, "foo bar.baz (qux) \"q\"");
    let g = &t.grid;
    assert_eq!(word_at(g, p(0, 5), SEP), Some((p(0, 4), p(0, 10))));
    assert_eq!(word_at(g, p(0, 3), SEP), Some((p(0, 3), p(0, 3))));
    // Delimiters: one repeated character is a run; other characters are their own word.
    assert_eq!(word_at(g, p(0, 12), SEP), Some((p(0, 12), p(0, 12))));
    assert_eq!(word_at(g, p(0, 14), SEP), Some((p(0, 13), p(0, 15))));
    let mut s = Selection::new();
    s.start(g, p(0, 5), SelectionMode::Word);
    assert_eq!(s.text(g, LineEnding::CrLf), "bar.baz");
    assert!(!s.is_empty());
    // Dragging grows by whole words, in both directions.
    s.update(g, p(0, 14));
    assert_eq!(s.text(g, LineEnding::CrLf), "bar.baz (qux");
    s.update(g, p(0, 1));
    assert_eq!(s.text(g, LineEnding::CrLf), "foo bar.baz");
}

#[test]
fn word_separators_are_configurable() {
    let t = term(40, 3, "foo/bar baz");
    let mut s = Selection::new();
    s.start(&t.grid, p(0, 1), SelectionMode::Word);
    assert_eq!(s.text(&t.grid, LineEnding::CrLf), "foo/bar");
    s.set_word_separators(" /");
    assert_eq!(s.word_separators(), " /");
    s.start(&t.grid, p(0, 1), SelectionMode::Word);
    assert_eq!(s.text(&t.grid, LineEnding::CrLf), "foo");
}

#[test]
fn word_box_drawing_delimits() {
    let t = term(20, 2, "\u{2502}name\u{2502}");
    assert_eq!(word_at(&t.grid, p(0, 2), SEP), Some((p(0, 1), p(0, 4))));
}

#[test]
fn word_follows_soft_wraps_and_wide_characters() {
    let t = term(5, 4, "abcdefgh ij");
    assert_eq!(word_at(&t.grid, p(1, 1), SEP), Some((p(0, 0), p(1, 2))));
    let t = term(20, 2, "a 中文b c");
    // 中 at cols 2-3, 文 at 4-5, b at 6.
    assert_eq!(word_at(&t.grid, p(0, 3), SEP), Some((p(0, 2), p(0, 6))));
    let mut s = Selection::new();
    s.start(&t.grid, p(0, 5), SelectionMode::Word);
    assert_eq!(s.text(&t.grid, LineEnding::CrLf), "中文b");
}

#[test]
fn word_on_blanks_selects_the_run() {
    let t = term(20, 2, "ab    cd");
    assert_eq!(word_at(&t.grid, p(0, 3), SEP), Some((p(0, 2), p(0, 5))));
    // The empty tail of the row is one run too.
    assert_eq!(word_at(&t.grid, p(0, 15), SEP), Some((p(0, 8), p(0, 19))));
}

#[test]
fn line_selection_follows_soft_wraps() {
    let t = term(5, 5, "abcdefghij\r\nxyz\r\nlast");
    let g = &t.grid;
    assert_eq!(line_at(g, p(1, 2)), Some((p(0, 0), p(1, 4))));
    let mut s = Selection::new();
    s.start(g, p(1, 2), SelectionMode::Line);
    assert_eq!(s.text(g, LineEnding::CrLf), "abcdefghij");
    assert_eq!(s.col_range(0), Some((0, 4)));
    assert!(!s.is_empty());
    // Dragging down adds whole lines.
    s.update(g, p(3, 0));
    assert_eq!(s.text(g, LineEnding::CrLf), "abcdefghij\r\nxyz\r\nlast");
    s.update(g, p(2, 1));
    assert_eq!(s.text(g, LineEnding::CrLf), "abcdefghij\r\nxyz");
}

#[test]
fn block_selection_takes_a_rectangle() {
    let t = term(10, 4, "0123456789\r\nabcdefghij\r\nABCDEFGHIJ");
    let s = select(&t.grid, p(2, 6), p(0, 2), SelectionMode::Block);
    assert_eq!(s.text(&t.grid, LineEnding::CrLf), "23456\r\ncdefg\r\nCDEFG");
    assert_eq!(s.col_range(1), Some((2, 6)));
    assert_eq!(s.col_range(3), None);
    assert!(s.contains(p(1, 4)) && !s.contains(p(1, 7)));
    assert_eq!(s.range(), Some((p(0, 2), p(2, 6))));
}

#[test]
fn block_selection_trims_each_row_and_keeps_hard_boundaries() {
    let t = term(6, 4, "abcdefghijkl\r\nxy");
    // Rows 0 and 1 are one soft-wrapped line, but blocks are per row.
    let s = select(&t.grid, p(0, 4), p(1, 5), SelectionMode::Block);
    assert_eq!(s.text(&t.grid, LineEnding::CrLf), "ef\r\nkl");
    let s = select(&t.grid, p(2, 0), p(2, 3), SelectionMode::Block);
    assert_eq!(s.text(&t.grid, LineEnding::CrLf), "xy");
}

#[test]
fn block_selection_with_wide_characters() {
    let t = term(6, 3, "a中b\r\n12345");
    let s = select(&t.grid, p(0, 2), p(1, 3), SelectionMode::Block);
    assert_eq!(s.range(), Some((p(0, 1), p(1, 3))));
    assert_eq!(s.text(&t.grid, LineEnding::CrLf), "中b\r\n234");
}

#[test]
fn works_across_the_scrollback() {
    let mut t = Terminal::new(8, 3);
    for i in 0..10 {
        t.feed(format!("line{i}\r\n").as_bytes());
    }
    let g = &t.grid;
    assert!(g.first_abs_line() == 0 && g.screen_top_abs() > 5);
    let s = select(g, p(2, 0), p(4, 7), SelectionMode::Simple);
    assert_eq!(s.text(g, LineEnding::CrLf), "line2\r\nline3\r\nline4");
    // It keeps working after more output scrolls the same lines further up.
    let mut s = s;
    t.feed(b"more\r\nmore\r\n");
    assert!(s.validate(&t.grid));
    assert_eq!(s.text(&t.grid, LineEnding::CrLf), "line2\r\nline3\r\nline4");
}

#[test]
fn survives_scrolling_but_not_changes_to_selected_live_text() {
    let mut t = term(10, 4, "aaa\r\nbbb\r\nccc");
    let mut s = select(&t.grid, p(1, 0), p(1, 2), SelectionMode::Simple);
    assert!(s.validate(&t.grid));
    // Output below the selection and cursor movement do not matter.
    t.feed(b"\r\nddd");
    assert!(s.validate(&t.grid));
    // Scrolling moves the selected row into the scrollback: still valid, same text.
    t.feed(b"\r\neee\r\nfff");
    assert!(t.grid.screen_top_abs() > 1);
    assert!(s.validate(&t.grid));
    assert_eq!(s.text(&t.grid, LineEnding::CrLf), "bbb");
    // Overwriting selected live text clears it.
    let mut t = term(10, 4, "aaa\r\nbbb\r\nccc");
    let mut s = select(&t.grid, p(1, 0), p(1, 2), SelectionMode::Simple);
    t.feed(b"\x1b[2;2HX");
    assert!(!s.validate(&t.grid));
    assert!(!s.is_active());
    // A style-only change keeps it.
    let mut t = term(10, 4, "aaa\r\nbbb\r\nccc");
    let mut s = select(&t.grid, p(1, 0), p(1, 2), SelectionMode::Simple);
    t.feed(b"\x1b[2;1H\x1b[31mb");
    assert!(s.validate(&t.grid));
}

#[test]
fn eviction_clears_the_selection() {
    let mut t = Terminal::new(8, 2);
    t.grid.set_scrollback_limit(3);
    for i in 0..4 {
        t.feed(format!("l{i}\r\n").as_bytes());
    }
    let mut s = select(
        &t.grid,
        p(t.grid.first_abs_line(), 0),
        p(t.grid.first_abs_line(), 1),
        SelectionMode::Simple,
    );
    assert!(s.validate(&t.grid));
    t.feed(b"x\r\ny\r\nz\r\n");
    assert!(!s.validate(&t.grid));
    assert!(s.text(&t.grid, LineEnding::CrLf).is_empty());
}

#[test]
fn resize_and_screen_switch_clear_the_selection() {
    let mut t = term(10, 4, "aaa\r\nbbb");
    let mut s = select(&t.grid, p(0, 0), p(0, 2), SelectionMode::Simple);
    t.resize(12, 4);
    assert!(!s.validate(&t.grid));
    let mut s = select(&t.grid, p(0, 0), p(0, 2), SelectionMode::Simple);
    t.feed(b"\x1b[?1049h");
    assert!(!s.validate(&t.grid));
    let mut s = select(&t.grid, p(0, 0), p(0, 2), SelectionMode::Simple);
    t.resize(12, 6);
    assert!(!s.validate(&t.grid));
}

#[test]
fn select_all_and_out_of_range_positions() {
    let mut t = Terminal::new(6, 2);
    t.feed(b"one\r\ntwo\r\nthree");
    let mut s = Selection::new();
    s.select_all(&t.grid);
    assert_eq!(s.text(&t.grid, LineEnding::CrLf), "one\r\ntwo\r\nthree");
    // Positions outside the grid are clamped.
    let s = select(&t.grid, p(0, 99), p(999, 99), SelectionMode::Simple);
    assert_eq!(s.range().map(|r| r.1.line), Some(t.grid.end_abs_line() - 1));
    assert!(!s.text(&t.grid, LineEnding::CrLf).is_empty());
    assert!(word_at(&t.grid, p(0, 99), SEP).is_some());
}

#[test]
fn alt_screen_selection() {
    let t = term(10, 3, "main\x1b[?1049h\x1b[Halt text");
    let s = select(&t.grid, p(0, 0), p(0, 3), SelectionMode::Simple);
    assert_eq!(s.text(&t.grid, LineEnding::CrLf), "alt");
    let s = select(&t.grid, p(0, 0), p(0, 3), SelectionMode::Word);
    assert_eq!(s.text(&t.grid, LineEnding::CrLf), "alt");
}

// ----- URLs and hyperlinks -----

fn url(t: &Terminal, line: u64, col: usize) -> Option<String> {
    url_at(&t.grid, p(line, col)).map(|u| u.2)
}

#[test]
fn urls_are_found_and_trimmed() {
    let t = term(
        80,
        4,
        "see https://example.com/a?b=1&c=2, or (http://x.org/p_(q)) and www.rust-lang.org.",
    );
    assert_eq!(
        url(&t, 0, 6).as_deref(),
        Some("https://example.com/a?b=1&c=2")
    );
    assert_eq!(
        url(&t, 0, 4).as_deref(),
        Some("https://example.com/a?b=1&c=2")
    );
    assert_eq!(url(&t, 0, 0), None);
    assert_eq!(url(&t, 0, 33), None, "the comma is not part of the URL");
    let (a, b, text) = url_at(&t.grid, p(0, 45)).unwrap();
    assert_eq!(text, "http://x.org/p_(q)");
    assert_eq!((a, b), (p(0, 39), p(0, 56)));
    assert_eq!(url(&t, 0, 70).as_deref(), Some("www.rust-lang.org"));
}

#[test]
fn url_schemes_and_rejections() {
    let t = term(
        80,
        2,
        "file:///C:/dir/a.txt HTTP://UP.example/X xhttp://no www.x wwwx.y http:// www.",
    );
    assert_eq!(url(&t, 0, 3).as_deref(), Some("file:///C:/dir/a.txt"));
    assert_eq!(url(&t, 0, 25).as_deref(), Some("HTTP://UP.example/X"));
    assert_eq!(url(&t, 0, 45), None, "scheme glued to a word");
    assert_eq!(
        url(&t, 0, 55),
        None,
        "www. needs a dot after the host start"
    );
    assert_eq!(url(&t, 0, 61), None);
    assert_eq!(url(&t, 0, 67), None, "scheme without a body");
    assert_eq!(url(&t, 0, 75), None);
}

#[test]
fn url_across_soft_wrapped_rows() {
    let t = term(12, 4, "go https://example.com/long/path now");
    let want = "https://example.com/long/path";
    for (line, col) in [(0, 5), (1, 3), (2, 2)] {
        let (a, b, text) = url_at(&t.grid, p(line, col)).unwrap();
        assert_eq!(text, want);
        assert_eq!((a, b), (p(0, 3), p(2, 7)));
    }
    assert_eq!(url(&t, 2, 10), None);
}

#[test]
fn url_with_wide_characters_reports_the_spacer_as_end() {
    let t = term(30, 2, "http://a.b/\u{4e2d} x");
    let (a, b, text) = url_at(&t.grid, p(0, 11)).unwrap();
    assert_eq!(text, "http://a.b/\u{4e2d}");
    assert_eq!((a, b), (p(0, 0), p(0, 12)));
}

#[test]
fn osc8_hyperlinks() {
    let t = term(
        30,
        3,
        "ab \x1b]8;;https://one.example\x1b\\link\x1b]8;;\x1b\\ cd \x1b]8;;https://two.example\x1b\\xy\x1b]8;;\x1b\\",
    );
    let g = &t.grid;
    assert_eq!(hyperlink_at(g, p(0, 0)), None);
    assert_eq!(hyperlink_at(g, p(0, 4)), Some("https://one.example"));
    assert_eq!(hyperlink_at(g, p(0, 6)), Some("https://one.example"));
    assert_eq!(hyperlink_at(g, p(0, 7)), None);
    assert_eq!(hyperlink_at(g, p(0, 12)), Some("https://two.example"));
    assert_eq!(hyperlink_at(g, p(9, 0)), None);
    let (a, b, uri) = hyperlink_span(g, p(0, 5)).unwrap();
    assert_eq!((a, b, uri), (p(0, 3), p(0, 6), "https://one.example"));
    assert!(hyperlink_span(g, p(0, 7)).is_none());
}

#[test]
fn hyperlink_span_follows_wraps() {
    let t = term(
        6,
        3,
        "\x1b]8;;https://z.example\x1b\\abcdefghi\x1b]8;;\x1b\\",
    );
    let (a, b, _) = hyperlink_span(&t.grid, p(1, 1)).unwrap();
    assert_eq!((a, b), (p(0, 0), p(1, 2)));
}

// ----- Shift extension, line endings, highlight, scrolling -----

#[test]
fn extend_moves_the_nearest_end_and_keeps_the_other() {
    let t = term(20, 4, "0123456789\r\nabcdefghij\r\nABCDEFGHIJ");
    let g = &t.grid;
    let mut s = select(g, p(1, 2), p(1, 5), SelectionMode::Simple);
    assert_eq!(s.text(g, LineEnding::Lf), "cdef");
    // Past the end: the end moves.
    s.extend(g, p(1, 8));
    assert_eq!(s.range(), Some((p(1, 2), p(1, 8))));
    // Before the start: the start moves, the end stays.
    s.extend(g, p(0, 7));
    assert_eq!(s.range(), Some((p(0, 7), p(1, 8))));
    // Inside: the nearer end moves.
    s.extend(g, p(1, 7));
    assert_eq!(s.range(), Some((p(0, 7), p(1, 7))));
    s.extend(g, p(0, 8));
    assert_eq!(s.range(), Some((p(0, 8), p(1, 7))));
    // Without a selection it starts one.
    let mut s = Selection::new();
    s.extend(g, p(2, 3));
    assert!(s.is_active());
    s.extend(g, p(2, 6));
    assert_eq!(s.text(g, LineEnding::Lf), "DEFG");
}

#[test]
fn extend_snaps_to_words_and_lines_and_works_for_blocks() {
    let t = term(30, 4, "foo bar baz qux\r\nsecond line");
    let g = &t.grid;
    let mut s = Selection::new();
    s.start(g, p(0, 5), SelectionMode::Word);
    s.extend(g, p(0, 13));
    assert_eq!(s.text(g, LineEnding::Lf), "bar baz qux");
    // Shift-click before the start moves the start and keeps the far end.
    s.extend(g, p(0, 1));
    assert_eq!(s.text(g, LineEnding::Lf), "foo bar baz qux");
    let mut s = Selection::new();
    s.start(g, p(0, 5), SelectionMode::Line);
    s.extend(g, p(1, 2));
    assert_eq!(s.text(g, LineEnding::Lf), "foo bar baz qux\nsecond line");
    let mut s = select(g, p(0, 2), p(1, 5), SelectionMode::Block);
    s.extend(g, p(1, 9));
    assert_eq!(s.range(), Some((p(0, 2), p(1, 9))));
    s.extend(g, p(0, 0));
    assert_eq!(s.range(), Some((p(0, 0), p(1, 9))));
    assert_eq!(s.text(g, LineEnding::Lf), "foo bar ba\nsecond lin");
}

#[test]
fn line_ending_is_a_parameter() {
    let t = term(10, 3, "ab\r\ncd");
    let s = select(&t.grid, p(0, 0), p(1, 1), SelectionMode::Simple);
    assert_eq!(s.text(&t.grid, LineEnding::Lf), "ab\ncd");
    assert_eq!(s.text(&t.grid, LineEnding::CrLf), "ab\r\ncd");
    assert_eq!(LineEnding::default(), LineEnding::Lf);
}

#[test]
fn contains_covers_wide_characters_for_highlighting() {
    let t = term(10, 3, "a\u{4e2d}b\r\nxyz");
    let s = select(&t.grid, p(0, 2), p(1, 1), SelectionMode::Simple);
    // The wide character is selected from its lead, spacer included.
    assert!(s.contains(p(0, 1)) && s.contains(p(0, 2)) && s.contains(p(1, 0)));
    assert!(!s.contains(p(0, 0)) && !s.contains(p(1, 2)) && !s.contains(p(2, 0)));
    assert!(!Selection::new().contains(p(0, 0)));
}

#[test]
fn selection_tracks_absolute_lines_while_output_scrolls() {
    let mut t = Terminal::new(10, 3);
    t.feed(b"one\r\ntwo\r\nthree");
    let mut s = select(&t.grid, p(1, 0), p(1, 2), SelectionMode::Simple);
    assert_eq!(s.text(&t.grid, LineEnding::Lf), "two");
    for i in 0..5 {
        t.feed(format!("\r\nmore{i}").as_bytes());
        assert!(s.validate(&t.grid));
        assert_eq!(s.range(), Some((p(1, 0), p(1, 2))));
        assert_eq!(s.text(&t.grid, LineEnding::Lf), "two");
        assert!(s.contains(p(1, 1)));
    }
    assert!(t.grid.screen_top_abs() > 3);
    // Scrolling the view does not matter either.
    t.grid.scroll_display(3);
    assert!(s.validate(&t.grid));
}

#[test]
fn reflow_steps_and_screen_switches_clear_the_selection() {
    let mut t = Terminal::new(20, 3);
    t.grid.set_eager_reflow_rows(2);
    for i in 0..30 {
        t.feed(format!("line {i}\r\n").as_bytes());
    }
    t.resize(10, 3);
    let mut s = select(&t.grid, p(2, 0), p(2, 3), SelectionMode::Simple);
    assert!(s.validate(&t.grid));
    assert!(t.grid.reflow_step(10));
    assert!(!s.validate(&t.grid));
    let mut s = select(&t.grid, p(2, 0), p(2, 3), SelectionMode::Simple);
    t.feed(b"\x1b[?1049h\x1b[?1049l");
    assert!(
        s.validate(&t.grid),
        "back on the same screen with the same text"
    );
    t.feed(b"\x1b[?1049h");
    assert!(!s.validate(&t.grid));
}

#[test]
fn wide_character_filler_is_not_copied() {
    // "ab" + wide character that moves to the next row, then a real space and another one.
    let t = term(3, 4, "ab\u{4e2d} \u{4e2d}");
    let s = select(&t.grid, p(0, 0), p(2, 2), SelectionMode::Simple);
    assert_eq!(s.text(&t.grid, LineEnding::Lf), "ab\u{4e2d} \u{4e2d}");
}

fn path(line: u64, col: usize, input: &str) -> Option<(Pos, Pos, String)> {
    let t = term(60, 4, input);
    path_at(&t.grid, p(line, col))
}

#[test]
fn path_at_finds_the_path_with_line_and_column() {
    let text = "  --> src\\core\\grid.rs:1204:13";
    let (a, b, found) = path(0, 10, text).unwrap();
    assert_eq!(found, "src\\core\\grid.rs:1204:13");
    assert_eq!((a, b), (p(0, 6), p(0, 29)));
    // Any cell of the token finds it; the blanks around it do not.
    assert!(path(0, 6, text).is_some() && path(0, 29, text).is_some());
    assert!(path(0, 3, text).is_none() && path(0, 40, text).is_none());
    // Compiler style with a trailing colon, and a path inside brackets.
    assert_eq!(path(0, 2, "a.c:7:5: error").unwrap().2, "a.c:7:5");
    assert_eq!(path(0, 8, "(see src/x.rs:9)").unwrap().2, "src/x.rs:9");
    // Not paths with a position.
    assert!(path(0, 2, "src\\main.rs and more").is_none());
    assert!(path(0, 2, "12:30:45 started").is_none());
    assert!(path(0, 2, "http://a.com:80/x").is_none());
}

#[test]
fn path_at_follows_a_soft_wrap() {
    let t = term(10, 4, "see src/long/name.rs:42:7 now");
    let (a, b, text) = path_at(&t.grid, p(1, 2)).unwrap();
    assert_eq!(text, "src/long/name.rs:42:7");
    assert_eq!(a, p(0, 4));
    assert_eq!(b.line, 2);
}
