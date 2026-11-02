use super::*;
use crate::core::vt::Terminal;

fn term(input: &[u8]) -> Terminal {
    let mut t = Terminal::new(40, 6);
    t.feed(input);
    t
}

/// Feeds `input` whole and one byte at a time; both must leave the same snapshot.
fn term_split(input: &[u8]) -> Terminal {
    let whole = term(input);
    let mut split = Terminal::new(40, 6);
    for b in input {
        split.feed(std::slice::from_ref(b));
    }
    assert_eq!(whole.grid.snapshot(), split.grid.snapshot());
    whole
}

// ----- OSC 133 -----

#[test]
fn exit_codes() {
    assert_eq!(parse_exit_code(b"0"), Some(0));
    assert_eq!(parse_exit_code(b"127"), Some(127));
    assert_eq!(parse_exit_code(b"-1"), Some(-1));
    assert_eq!(parse_exit_code(b"3221225477"), Some(-1_073_741_819));
    assert_eq!(parse_exit_code(b"4294967296"), None);
    assert_eq!(parse_exit_code(b"-2147483649"), None);
    assert_eq!(parse_exit_code(b""), None);
    assert_eq!(parse_exit_code(b"aid=3"), None);
    assert_eq!(parse_exit_code(b"1x"), None);
    assert_eq!(parse_exit_code(b"\xff"), None);
}

#[test]
fn shell_mark_variants() {
    let p = |parts: &[&[u8]]| parse_shell_mark(parts);
    assert_eq!(p(&[b"A"]), Some((MarkKind::PromptStart, None)));
    assert_eq!(
        p(&[b"A", b"cl=m", b"aid=14"]),
        Some((MarkKind::PromptStart, None))
    );
    assert_eq!(p(&[b"B"]), Some((MarkKind::CommandStart, None)));
    assert_eq!(
        p(&[b"C", b"cmdline=ls"]),
        Some((MarkKind::OutputStart, None))
    );
    assert_eq!(p(&[b"D"]), Some((MarkKind::CommandEnd, None)));
    assert_eq!(p(&[b"D", b"2"]), Some((MarkKind::CommandEnd, Some(2))));
    assert_eq!(
        p(&[b"D", b"2", b"aid=1"]),
        Some((MarkKind::CommandEnd, Some(2)))
    );
    assert_eq!(p(&[b"D", b"aid=1"]), Some((MarkKind::CommandEnd, None)));
    assert_eq!(p(&[b"D", b""]), Some((MarkKind::CommandEnd, None)));
    // Exit codes mean nothing on the other marks.
    assert_eq!(p(&[b"A", b"5"]), Some((MarkKind::PromptStart, None)));
    // Unknown letters, several letters and nothing at all are ignored.
    assert_eq!(p(&[b"E", b"ls"]), None);
    assert_eq!(p(&[b"AB"]), None);
    assert_eq!(p(&[b"a"]), None);
    assert_eq!(p(&[b""]), None);
    assert_eq!(p(&[]), None);
}

#[test]
fn marks_land_on_the_cursor_line_with_bel_or_st() {
    let t = term_split(b"\x1b]133;A\x07$ \x1b]133;B\x1b\\ls\r\n\x1b]133;C\x07out\r\n\x1b]133;D;3\x07\x1b]133;A\x07");
    let all: Vec<_> = t.grid.marks_in(0..100).collect();
    assert_eq!(
        all,
        [
            (0, MarkKind::PromptStart, None),
            (0, MarkKind::CommandStart, None),
            (1, MarkKind::OutputStart, None),
            (2, MarkKind::CommandEnd, Some(3)),
            (2, MarkKind::PromptStart, None),
        ]
    );
}

#[test]
fn marks_ignore_the_alternate_screen() {
    let t = term(b"\x1b[?1049h\x1b]133;A\x07\x1b]133;C\x07\x1b]133;D;1\x07");
    assert_eq!(t.grid.mark_count(), 0);
    assert!(t.grid.command_started.is_empty() && t.grid.command_finished.is_empty());
}

#[test]
fn a_repeated_mark_on_a_line_updates_it() {
    let t = term(b"\x1b]133;A\x07\x1b]133;A\x07\x1b]133;D;1\x07\x1b]133;D;2\x07");
    let all: Vec<_> = t.grid.marks_in(0..10).collect();
    assert_eq!(
        all,
        [
            (0, MarkKind::PromptStart, None),
            (0, MarkKind::CommandEnd, Some(2)),
        ]
    );
}
