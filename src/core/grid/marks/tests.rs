use super::*;
use crate::core::vt::Terminal;

fn term(cols: usize, rows: usize, input: &str) -> Terminal {
    let mut t = Terminal::new(cols, rows);
    t.feed(input.as_bytes());
    t.grid.check_invariants().unwrap();
    t
}

/// `(line, letter)` of every mark.
fn marks(g: &Grid) -> Vec<(u64, char)> {
    g.marks_in(0..u64::MAX)
        .map(|(line, kind, _)| (line, kind.letter()))
        .collect()
}

/// `(line, exit code)` of every `D` mark.
fn exits(g: &Grid) -> Vec<(u64, i32)> {
    g.marks_in(0..u64::MAX)
        .filter_map(|(line, _, exit)| exit.map(|e| (line, e)))
        .collect()
}

/// Text of absolute line `abs` (scrollback or screen).
fn line_text(g: &Grid, abs: u64) -> String {
    let mut buf = LineBuf::new();
    let cells = if abs < g.screen_top_abs() {
        assert!(g.scrollback().get_abs(abs, &mut buf));
        buf.cells.clone()
    } else {
        g.row((abs - g.screen_top_abs()) as usize).cells.clone()
    };
    let mut s = String::new();
    for c in cells {
        g.push_cell_text(c, &mut s);
    }
    s.trim_end().to_string()
}

use crate::core::scrollback::LineBuf;

const A: &str = "\x1b]133;A\x07";
const B: &str = "\x1b]133;B\x07";
const C: &str = "\x1b]133;C\x07";

fn d(code: i32) -> String {
    format!("\x1b]133;D;{code}\x07")
}

// ----- the API -----

#[test]
fn prompt_navigation() {
    let input = format!("{A}$ {B}ls\r\n{C}a\r\nb\r\n{}{A}$ {B}", d(0));
    let t = term(20, 8, &input);
    let g = &t.grid;
    assert_eq!(
        marks(g),
        [(0, 'A'), (0, 'B'), (1, 'C'), (3, 'D'), (3, 'A'), (3, 'B')]
    );
    assert_eq!(g.prev_prompt(3), Some(0));
    assert_eq!(g.prev_prompt(4), Some(3));
    assert_eq!(g.prev_prompt(0), None);
    assert_eq!(g.next_prompt(0), Some(3));
    assert_eq!(g.next_prompt(3), None);
    assert_eq!(g.next_prompt(u64::MAX), None);
    assert_eq!(g.prev_prompt(0), None);
    let some: Vec<_> = g.marks_in(1..3).collect();
    assert_eq!(some, [(1, MarkKind::OutputStart, None)]);
    assert_eq!(g.marks_in(3..3).count(), 0);
    assert_eq!(g.marks_in(std::ops::Range { start: 5, end: 2 }).count(), 0);
}

#[test]
fn last_command_output_cases() {
    // Finished command: from the C line to the line before D (D came at a row start).
    let t = term(20, 8, &format!("{A}$ {B}ls\r\n{C}a\r\nb\r\n{}{A}$ ", d(0)));
    assert_eq!(t.grid.last_command_output(), Some((1, 2)));
    // Still running: up to the line above the cursor row.
    let t = term(20, 8, &format!("{A}$ {B}ls\r\n{C}a\r\nb\r\n"));
    assert_eq!(t.grid.last_command_output(), Some((1, 2)));
    // No output at all.
    let t = term(20, 8, &format!("{A}$ {B}\r\n{C}{}{A}", d(0)));
    assert_eq!(t.grid.last_command_output(), None);
    // Output without a final newline: D is mid-row, so its row belongs to the output.
    let t = term(20, 8, &format!("{A}$ {B}x\r\n{C}hi{}", d(0)));
    assert_eq!(t.grid.last_command_output(), Some((1, 1)));
    // C with the command still on the row: the output starts on the next row.
    let t = term(20, 8, &format!("{A}$ {B}cmd{C}\r\nout\r\n{}", d(1)));
    assert_eq!(t.grid.last_command_output(), Some((1, 1)));
    // The latest command wins.
    let t = term(
        20,
        8,
        &format!("{C}one\r\n{}{C}two\r\ntwo!\r\n{}", d(0), d(0)),
    );
    assert_eq!(t.grid.last_command_output(), Some((1, 2)));
    // No C mark.
    assert_eq!(
        term(20, 4, &format!("{A}x\r\n")).grid.last_command_output(),
        None
    );
}

#[test]
fn last_command_output_survives_scrolling_into_history() {
    let mut input = format!("{A}$ {B}seq\r\n{C}");
    for i in 0..30 {
        input.push_str(&format!("{i}\r\n"));
    }
    input.push_str(&d(0));
    input.push_str(A);
    let t = term(20, 5, &input);
    let (first, last) = t.grid.last_command_output().unwrap();
    assert_eq!((first, last), (1, 30));
    assert_eq!(line_text(&t.grid, first), "0");
    assert_eq!(line_text(&t.grid, last), "29");
}

#[test]
fn command_events_pair_start_and_finish() {
    let mut t = Terminal::new(20, 4);
    t.feed(format!("{A}{B}x\r\n{C}out\r\n{}{A}{B}y\r\n{C}\r\n{}", d(0), d(7)).as_bytes());
    let g = &t.grid;
    assert_eq!(
        g.command_started,
        [
            CommandStarted { seq: 0, line: 1 },
            CommandStarted {
                seq: 1,
                line: 4 - 1
            }
        ]
    );
    assert_eq!(
        g.command_finished,
        [
            CommandFinished {
                seq: Some(0),
                exit: Some(0),
                line: 2
            },
            CommandFinished {
                seq: Some(1),
                exit: Some(7),
                line: 4
            },
        ]
    );
    // A D without a C (an empty prompt) has no sequence number; an exit code is optional.
    t.grid.command_finished.clear();
    t.feed(b"\x1b]133;D\x07");
    assert_eq!(
        t.grid.command_finished,
        [CommandFinished {
            seq: None,
            exit: None,
            line: 4
        }]
    );
}

#[test]
fn command_event_queues_are_bounded() {
    let mut t = Terminal::new(20, 4);
    for i in 0..200 {
        t.feed(format!("{C}{}", d(i)).as_bytes());
    }
    assert_eq!(t.grid.command_started.len(), MAX_EVENTS);
    assert_eq!(t.grid.command_finished.len(), MAX_EVENTS);
    assert_eq!(t.grid.command_finished.last().unwrap().exit, Some(199));
    assert_eq!(t.grid.command_finished[0].exit, Some(136));
    assert_eq!(t.grid.command_started.last().unwrap().seq, 199);
}

// ----- bounds, scrollback, erasing -----

fn lines_with_prompts(n: usize) -> String {
    (0..n).map(|i| format!("{A}L{i}\r\n")).collect()
}

#[test]
fn marks_stay_on_their_line_as_it_enters_the_scrollback() {
    let t = term(20, 5, &lines_with_prompts(10));
    assert_eq!(marks(&t.grid).len(), 10);
    assert!(t.grid.screen_top_abs() > 0);
    for (line, _) in marks(&t.grid) {
        assert_eq!(line_text(&t.grid, line), format!("L{line}"));
    }
}

#[test]
fn marks_of_evicted_scrollback_lines_are_dropped() {
    let mut t = Terminal::new(20, 5);
    t.grid.set_scrollback_limit(3);
    t.feed(lines_with_prompts(20).as_bytes());
    t.grid.check_invariants().unwrap();
    let first = t.grid.first_abs_line();
    assert!(first > 0);
    let lines: Vec<u64> = marks(&t.grid).into_iter().map(|m| m.0).collect();
    assert_eq!(lines.first(), Some(&first));
    assert_eq!(lines.len(), 20 - first as usize);
    // Lowering the limit prunes right away.
    t.grid.set_scrollback_limit(1);
    t.grid.check_invariants().unwrap();
    assert_eq!(marks(&t.grid)[0].0, t.grid.first_abs_line());
    t.grid.set_scrollback_limit(0);
    t.grid.check_invariants().unwrap();
    assert_eq!(marks(&t.grid)[0].0, t.grid.first_abs_line());
}

#[test]
fn the_number_of_marks_is_capped() {
    let mut t = Terminal::new(20, 5);
    t.grid.set_scrollback_limit(100_000);
    t.feed(lines_with_prompts(5000).as_bytes());
    t.grid.check_invariants().unwrap();
    assert_eq!(t.grid.mark_count(), MAX_MARKS);
    // The oldest ones went.
    assert_eq!(marks(&t.grid)[0].0, 5000 - MAX_MARKS as u64);
    assert_eq!(marks(&t.grid).last().unwrap().0, 4999);
}

#[test]
fn ed3_drops_the_marks_of_the_scrollback_only() {
    let mut t = term(20, 5, &lines_with_prompts(10));
    let top = t.grid.screen_top_abs();
    t.feed(b"\x1b[3J");
    t.grid.check_invariants().unwrap();
    let lines: Vec<u64> = marks(&t.grid).into_iter().map(|m| m.0).collect();
    assert!(!lines.is_empty());
    assert!(lines.iter().all(|&l| l >= top));
    assert_eq!(t.grid.first_abs_line(), top);
}

#[test]
fn erasing_whole_rows_drops_their_marks_but_erasing_a_line_does_not() {
    // EL keeps the mark (shells repaint the prompt line that way).
    let mut t = term(20, 5, &format!("{A}ab\r\n{A}cd\x1b[2K"));
    assert_eq!(marks(&t.grid), [(0, 'A'), (1, 'A')]);
    t.feed(b"\x1b[1K\x1b[K");
    assert_eq!(marks(&t.grid), [(0, 'A'), (1, 'A')]);
    // ED 0 from the middle of row 0 keeps row 0's mark and drops the rows below.
    t.feed(b"\x1b[1;2H\x1b[J");
    assert_eq!(marks(&t.grid), [(0, 'A')]);
    // ED 1 clears the rows above the cursor.
    let mut t = term(20, 5, &format!("{A}ab\r\n{A}cd\r\n{A}ef\x1b[3;2H\x1b[1J"));
    assert_eq!(marks(&t.grid), [(2, 'A')]);
    t.feed(b"\x1b[2J");
    assert!(marks(&t.grid).is_empty());
    t.grid.check_invariants().unwrap();
}

#[test]
fn ris_drops_the_screen_marks_and_forgets_the_running_command() {
    let mut t = Terminal::new(20, 4);
    t.feed(lines_with_prompts(8).as_bytes());
    let top = t.grid.screen_top_abs();
    t.feed(C.as_bytes());
    t.feed(b"\x1bc");
    t.grid.check_invariants().unwrap();
    // History keeps its marks (the scrollback survives RIS), the screen loses them.
    let lines: Vec<u64> = marks(&t.grid).into_iter().map(|m| m.0).collect();
    assert!(!lines.is_empty() && lines.iter().all(|&l| l < top));
    t.feed(d(0).as_bytes());
    assert_eq!(t.grid.command_finished.last().unwrap().seq, None);
}

// ----- lines that move inside the screen -----

/// Six rows, row `i` marked with `D;i`.
fn six_marked_rows() -> Terminal {
    let mut input = String::new();
    for i in 0..6 {
        input.push_str(&format!("\x1b[{};1H{}", i + 1, d(i)));
    }
    term(10, 6, &input)
}

#[test]
fn scrolling_a_region_moves_the_marks_inside_it() {
    // Region rows 1..=4 (0-based).
    let mut t = six_marked_rows();
    t.feed(b"\x1b[2;5r\x1b[5;1H\n");
    assert_eq!(exits(&t.grid), [(0, 0), (1, 2), (2, 3), (3, 4), (5, 5)]);
    t.grid.check_invariants().unwrap();
    // Reverse index at the top margin.
    let mut t = six_marked_rows();
    t.feed(b"\x1b[2;5r\x1b[2;1H\x1bM");
    assert_eq!(exits(&t.grid), [(0, 0), (2, 1), (3, 2), (4, 3), (5, 5)]);
    // SU / SD.
    let mut t = six_marked_rows();
    t.feed(b"\x1b[2;5r\x1b[2S");
    assert_eq!(exits(&t.grid), [(0, 0), (1, 3), (2, 4), (5, 5)]);
    let mut t = six_marked_rows();
    t.feed(b"\x1b[2;5r\x1b[2T");
    assert_eq!(exits(&t.grid), [(0, 0), (3, 1), (4, 2), (5, 5)]);
    t.grid.check_invariants().unwrap();
}

#[test]
fn insert_and_delete_lines_move_the_marks() {
    let mut t = six_marked_rows();
    t.feed(b"\x1b[2;5r\x1b[3;1H\x1b[L");
    assert_eq!(exits(&t.grid), [(0, 0), (1, 1), (3, 2), (4, 3), (5, 5)]);
    let mut t = six_marked_rows();
    t.feed(b"\x1b[2;5r\x1b[3;1H\x1b[M");
    assert_eq!(exits(&t.grid), [(0, 0), (1, 1), (2, 3), (3, 4), (5, 5)]);
    // More lines than the region holds drops them all.
    let mut t = six_marked_rows();
    t.feed(b"\x1b[2;5r\x1b[3;1H\x1b[99M");
    assert_eq!(exits(&t.grid), [(0, 0), (1, 1), (5, 5)]);
    t.grid.check_invariants().unwrap();
}

#[test]
fn a_full_screen_scroll_keeps_the_absolute_lines() {
    let mut t = six_marked_rows();
    t.feed(b"\x1b[6;1H\n\n");
    assert_eq!(t.grid.screen_top_abs(), 2);
    assert_eq!(
        exits(&t.grid),
        [(0, 0), (1, 1), (2, 2), (3, 3), (4, 4), (5, 5)]
    );
    assert_eq!(line_text(&t.grid, 5), "");
}

#[test]
fn the_alternate_screen_neither_gets_nor_moves_marks() {
    let mut t = six_marked_rows();
    t.feed(b"\x1b[?1049h\x1b[2;5r\x1b[5;1H\n\x1b[3;1H\x1b[M\x1b[2J");
    t.feed(format!("{A}{C}{}", d(3)).as_bytes());
    t.feed(b"\x1b[?1049l");
    assert_eq!(
        exits(&t.grid),
        [(0, 0), (1, 1), (2, 2), (3, 3), (4, 4), (5, 5)]
    );
    t.grid.check_invariants().unwrap();
}

#[test]
fn shrinking_the_height_drops_the_marks_of_the_rows_that_go() {
    let mut t = six_marked_rows();
    t.feed(b"\x1b[3;1H");
    t.resize(10, 4);
    t.grid.check_invariants().unwrap();
    assert_eq!(exits(&t.grid), [(0, 0), (1, 1), (2, 2), (3, 3)]);
    // With the cursor on the last row the top moves to the scrollback and marks stay.
    let mut t = six_marked_rows();
    t.feed(b"\x1b[6;1H");
    t.resize(10, 4);
    t.grid.check_invariants().unwrap();
    assert_eq!(t.grid.screen_top_abs(), 2);
    assert_eq!(
        exits(&t.grid),
        [(0, 0), (1, 1), (2, 2), (3, 3), (4, 4), (5, 5)]
    );
    // Growing keeps everything.
    t.resize(10, 9);
    t.grid.check_invariants().unwrap();
    assert_eq!(exits(&t.grid).len(), 6);
}

// ----- reflow -----

#[test]
fn marks_follow_their_logical_line_through_a_resize() {
    // Line 0 wraps in two rows at 10 columns; its mark sits on the first row, B on the second.
    let input = format!("{A}0123456789abc{B}\r\n{A}second\r\n");
    let mut t = term(10, 8, &input);
    assert_eq!(marks(&t.grid), [(0, 'A'), (1, 'B'), (2, 'A')]);
    t.resize(5, 8);
    t.grid.check_invariants().unwrap();
    // 13 characters on 5 columns: 3 rows. Every mark of a logical line goes to its first row.
    assert_eq!(marks(&t.grid), [(0, 'A'), (0, 'B'), (3, 'A')]);
    assert_eq!(line_text(&t.grid, 3), "secon");
    t.resize(20, 8);
    t.grid.check_invariants().unwrap();
    assert_eq!(marks(&t.grid), [(0, 'A'), (0, 'B'), (1, 'A')]);
    assert_eq!(line_text(&t.grid, 1), "second");
}

#[test]
fn marks_follow_the_lines_into_the_scrollback_when_the_window_shrinks() {
    let mut input = String::new();
    for i in 0..6 {
        input.push_str(&format!("{A}line{i} abcdefghij\r\n"));
    }
    let mut t = term(30, 8, &input);
    t.resize(10, 4);
    t.grid.check_invariants().unwrap();
    for (n, (line, _)) in marks(&t.grid).into_iter().enumerate() {
        assert!(line_text(&t.grid, line).starts_with(&format!("line{n}")));
    }
    assert_eq!(t.grid.mark_count(), 6);
}

#[test]
fn marks_follow_the_lazy_reflow() {
    let mut input = String::new();
    for i in 0..60 {
        let pad = if i % 3 == 0 {
            "x".repeat(25)
        } else {
            String::new()
        };
        input.push_str(&format!("{A}{i:02} {pad}\r\n"));
    }
    let mut t = Terminal::new(20, 6);
    t.grid.set_scrollback_limit(10_000);
    t.grid.set_eager_reflow_rows(5);
    t.feed(input.as_bytes());
    let check = |t: &Terminal| {
        t.grid.check_invariants().unwrap();
        let all = marks(&t.grid);
        assert_eq!(all.len(), 60);
        for (n, (line, _)) in all.into_iter().enumerate() {
            let text = line_text(&t.grid, line);
            assert!(text.starts_with(&format!("{n:02}")), "mark {n} on {text:?}");
        }
    };
    check(&t);
    t.resize(7, 6);
    check(&t);
    assert!(t.grid.reflow_pending_rows() > 0);
    while t.grid.reflow_step(8) {
        check(&t);
    }
    check(&t);
    t.resize(33, 9);
    while t.grid.reflow_step(8) {
        check(&t);
    }
    check(&t);
}

#[test]
fn marks_on_rows_that_do_not_fit_below_the_window_are_dropped() {
    // The cursor goes up, a mark lands low, and a narrower window cuts off the rows below
    // the content that fits.
    let mut t = term(10, 8, &format!("{A}one\r\n{A}two\x1b[8;1H{}", d(9)));
    t.resize(5, 3);
    t.grid.check_invariants().unwrap();
    for (line, _, _) in t.grid.marks_in(0..u64::MAX) {
        assert!(line < t.grid.end_abs_line());
    }
}

// ----- the list itself -----

fn m(line: u64) -> Mark {
    Mark {
        line,
        kind: MarkKind::PromptStart,
        exit: None,
        bol: true,
    }
}

fn lines(s: &ShellMarks) -> Vec<u64> {
    s.all().iter().map(|m| m.line).collect()
}

fn list(lines: &[u64]) -> ShellMarks {
    let mut s = ShellMarks::default();
    for &l in lines {
        s.insert(m(l));
    }
    s
}

#[test]
fn insert_keeps_the_list_sorted_and_stable() {
    let mut s = list(&[5, 1, 3, 3]);
    assert_eq!(lines(&s), [1, 3, 5]);
    let mut c = m(3);
    c.kind = MarkKind::OutputStart;
    s.insert(c);
    assert_eq!(
        s.all().iter().map(|m| (m.line, m.kind)).collect::<Vec<_>>(),
        [
            (1, MarkKind::PromptStart),
            (3, MarkKind::PromptStart),
            (3, MarkKind::OutputStart),
            (5, MarkKind::PromptStart)
        ]
    );
}

#[test]
fn scroll_range_up_and_down() {
    let mut s = list(&[0, 1, 2, 3, 4, 5]);
    s.scroll_range(1, 4, 2, true);
    assert_eq!(lines(&s), [0, 1, 2, 5]);
    let mut s = list(&[0, 1, 2, 3, 4, 5]);
    s.scroll_range(1, 4, 2, false);
    assert_eq!(lines(&s), [0, 3, 4, 5]);
    let mut s = list(&[0, 1, 2, 3, 4, 5]);
    s.scroll_range(1, 4, 4, true);
    assert_eq!(lines(&s), [0, 5]);
    let mut s = list(&[0, 1, 2, 3, 4, 5]);
    s.scroll_range(1, 4, 4, false);
    assert_eq!(lines(&s), [0, 5]);
}

#[test]
fn split_take_shift_and_batch() {
    let mut s = list(&[1, 2, 5, 8, 9]);
    assert_eq!(s.in_range(2..9).len(), 3);
    assert_eq!(s.in_range(std::ops::Range { start: 9, end: 2 }).len(), 0);
    let tail = s.split_from(8);
    assert_eq!(tail.iter().map(|m| m.line).collect::<Vec<_>>(), [8, 9]);
    assert_eq!(lines(&s), [1, 2, 5]);
    let mid = s.take_range(2, 6);
    assert_eq!(mid.len(), 2);
    assert_eq!(lines(&s), [1]);
    s.insert_batch(2, mid);
    s.insert_batch(10, tail);
    assert_eq!(lines(&s), [1, 2, 5, 8, 9]);
    s.shift_from(5, -1);
    assert_eq!(lines(&s), [1, 2, 4, 7, 8]);
    s.prune_before(3);
    assert_eq!(lines(&s), [4, 7, 8]);
    s.truncate_from(8);
    assert_eq!(lines(&s), [4, 7]);
    s.drop_range(5, 9);
    assert_eq!(lines(&s), [4]);
}

// ----- the command line being typed -----

#[test]
fn the_typed_command_is_the_text_from_the_b_mark_to_the_cursor() {
    let mut t = term(20, 6, &format!("{A}~/src main\r\n> {B}"));
    assert_eq!(t.grid.input_line().as_deref(), Some(""));
    t.feed(b"git st");
    assert_eq!(t.grid.input_line().as_deref(), Some("git st"));
    // The line editor repaints the whole line on every key.
    t.feed(b"\r> git sta");
    assert_eq!(t.grid.input_line().as_deref(), Some("git sta"));
    // The cursor in the middle of the line: nothing to complete.
    t.feed(b"\x1b[3D");
    assert_eq!(t.grid.input_line(), None);
    t.feed(b"\x1b[3C");
    assert_eq!(t.grid.input_line().as_deref(), Some("git sta"));
    // Text the shell shows after the cursor (its own hint) also means hands off.
    t.feed(b"\x1b7tus\x1b8");
    assert_eq!(t.grid.input_line(), None);
    t.feed(b"\x1b[K");
    // Once the command runs there is no command line until the next prompt.
    assert_eq!(t.grid.take_command(), None);
    t.feed(format!("\r\n{C}out\r\n{}", d(0)).as_bytes());
    assert_eq!(t.grid.input_line(), None);
    // What ran is handed over once, whole (the cursor was not at its end all the time).
    assert_eq!(t.grid.take_command().as_deref(), Some("git sta"));
    assert_eq!(t.grid.take_command(), None);
    t.feed(format!("{A}> {B}ls").as_bytes());
    assert_eq!(t.grid.input_line().as_deref(), Some("ls"));
}

#[test]
fn marks_that_come_ahead_of_the_prompt_text_start_the_command_where_typing_begins() {
    // A console host hands the marks over at once and paints the prompt afterwards.
    let mut t = term(20, 6, &format!("{A}{B}~/src main\r\n> "));
    assert_eq!(t.grid.input_line(), None);
    t.grid.input_begins();
    assert_eq!(t.grid.input_line().as_deref(), Some(""));
    t.feed(b"git st");
    // Only the first key places the start.
    t.grid.input_begins();
    assert_eq!(t.grid.input_line().as_deref(), Some("git st"));
    t.feed(format!("\r\n{C}out\r\n{}", d(0)).as_bytes());
    assert_eq!(t.grid.take_command().as_deref(), Some("git st"));
    // Marks in their place are not moved by typing.
    t.feed(format!("{A}> {B}l").as_bytes());
    t.grid.input_begins();
    assert_eq!(t.grid.input_line().as_deref(), Some("l"));
}

#[test]
fn a_typed_command_that_wraps_is_read_across_the_rows() {
    let mut t = term(10, 4, &format!("{A}> {B}echo 1234567"));
    assert_eq!(t.grid.cursor().row, 1);
    assert_eq!(t.grid.input_line().as_deref(), Some("echo 1234567"));
    // The alternate screen has no command line; neither has a resized window, whose rows
    // rewrap, until the next prompt.
    t.feed(b"\x1b[?1049h");
    assert_eq!(t.grid.input_line(), None);
    t.feed(b"\x1b[?1049l");
    assert_eq!(t.grid.input_line().as_deref(), Some("echo 1234567"));
    t.resize(30, 4);
    assert_eq!(t.grid.input_line(), None);
    // A command of several lines is not one command line.
    let mut many = term(20, 6, &format!("{A}> {B}if (1) {{\r\n>> 2 }}"));
    assert_eq!(many.grid.input_line(), None);
    many.feed(format!("\r\n{C}").as_bytes());
    assert_eq!(many.grid.take_command(), None);
    // Without shell integration there is never one.
    let plain = term(20, 4, "PS C:\\> dir");
    assert_eq!(plain.grid.input_line(), None);
}
