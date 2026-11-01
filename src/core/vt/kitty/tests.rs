use super::{KittyFlags, MAX_DEPTH};
use crate::core::vt::Terminal;

fn term(input: &[u8]) -> Terminal {
    let mut t = Terminal::new(10, 5);
    t.feed(input);
    t
}

/// Flags, queued replies and cursor (row, col) of a terminal.
fn outcome(t: &Terminal) -> (u8, Vec<u8>, (usize, usize)) {
    let c = t.grid.cursor();
    (
        t.grid.kitty_flags(),
        t.grid.pending_responses.clone(),
        (c.row, c.col),
    )
}

#[test]
fn set_replaces_sets_and_clears_bits() {
    let mut k = KittyFlags::default();
    k.set(5, 1);
    assert_eq!(k.current(), 5);
    k.set(2, 2);
    assert_eq!(k.current(), 7);
    k.set(1, 3);
    assert_eq!(k.current(), 6);
    k.set(1, 1);
    assert_eq!(k.current(), 1);
}

#[test]
fn unknown_mode_changes_nothing() {
    let mut k = KittyFlags::default();
    k.set(9, 1);
    k.set(0, 9);
    k.set(0, 0);
    assert_eq!(k.current(), 9);
}

#[test]
fn flags_keep_only_the_five_defined_bits() {
    let mut k = KittyFlags::default();
    k.set(0x20 | 3, 1);
    assert_eq!(k.current(), 3);
    k.set(u16::MAX, 1);
    assert_eq!(k.current(), 31);
    k.push(0x40 | 4);
    assert_eq!(k.current(), 4);
}

#[test]
fn push_saves_and_pop_restores() {
    let mut k = KittyFlags::default();
    k.push(1);
    k.push(2);
    assert_eq!((k.current(), k.depth()), (2, 2));
    k.pop(1);
    assert_eq!((k.current(), k.depth()), (1, 1));
    k.pop(1);
    assert_eq!((k.current(), k.depth()), (0, 0));
}

#[test]
fn pop_zero_changes_nothing_and_partial_pop_restores_the_right_entry() {
    let mut k = KittyFlags::default();
    k.push(1);
    k.push(2);
    k.push(3); // stack [0, 1, 2], current 3
    k.pop(0);
    assert_eq!((k.current(), k.depth()), (3, 3));
    k.pop(2); // back to the state saved by the push of 2
    assert_eq!((k.current(), k.depth()), (1, 1));
}

#[test]
fn pop_more_than_held_empties_and_resets() {
    let mut k = KittyFlags::default();
    k.push(1);
    k.push(2);
    k.pop(5);
    assert_eq!((k.current(), k.depth()), (0, 0));
    k.pop(1); // on an empty stack
    assert_eq!((k.current(), k.depth()), (0, 0));
}

#[test]
fn depth_is_bounded_and_the_oldest_entry_is_dropped() {
    let mut k = KittyFlags::default();
    for f in 1..=17 {
        k.push(f);
    }
    assert_eq!((k.current(), k.depth()), (17, MAX_DEPTH));
    k.pop(MAX_DEPTH);
    // The entry saved by the first push (0) was dropped: the oldest kept one is 1.
    assert_eq!(k.current(), 1);
    k.pop(1);
    assert_eq!(k.current(), 0);
}

#[test]
fn a_flood_of_pushes_stays_within_the_limit() {
    let mut k = KittyFlags::default();
    for _ in 0..100_000 {
        k.push(1);
    }
    assert_eq!(k.depth(), MAX_DEPTH);
}

#[test]
fn query_reports_the_flags_in_effect() {
    let t = term(b"\x1b[?u\x1b[>5u\x1b[?u\x1b[=40u\x1b[?u");
    assert_eq!(t.grid.pending_responses, b"\x1b[?0u\x1b[?5u\x1b[?8u");
}

#[test]
fn set_pop_and_flood_through_the_parser() {
    // `CSI = u` sets, `CSI < u` pops, and a flood of pushes keeps the grid valid.
    let mut t = term(b"");
    t.feed(b"\x1b[=5u\x1b[=2;2u\x1b[=1;3u");
    assert_eq!(t.grid.kitty_flags(), 6);
    t.feed(b"\x1b[=3;9u");
    assert_eq!(t.grid.kitty_flags(), 6, "mode 9 is ignored");
    for _ in 0..50_000 {
        t.feed(b"\x1b[>31u");
    }
    t.grid.check_invariants().unwrap();
    t.feed(b"\x1b[<16u\x1b[?u\x1b[<1u\x1b[?u");
    assert_eq!(t.grid.pending_responses, b"\x1b[?31u\x1b[?0u");
}

#[test]
fn each_screen_has_its_own_flags_and_stack() {
    for (enter, leave) in [
        ("\x1b[?1049h", "\x1b[?1049l"),
        ("\x1b[?47h", "\x1b[?47l"),
        ("\x1b[?1047h", "\x1b[?1047l"),
    ] {
        let mut t = term(b"\x1b[>4u");
        t.feed(enter.as_bytes());
        assert!(t.grid.is_alt_screen());
        assert_eq!(t.grid.kitty_flags(), 0, "{enter}");
        t.feed(b"\x1b[>8u");
        assert_eq!(t.grid.kitty_flags(), 8);
        t.feed(leave.as_bytes());
        assert!(!t.grid.is_alt_screen());
        assert_eq!(t.grid.kitty_flags(), 4, "{leave}");
        t.feed(b"\x1b[<1u");
        assert_eq!(t.grid.kitty_flags(), 0, "main stack pops to its own entry");
        // The alternate screen keeps its own state while the main screen is shown.
        t.feed(enter.as_bytes());
        assert_eq!(t.grid.kitty_flags(), 8, "{enter} again");
    }
}

#[test]
fn ris_empties_both_stacks() {
    let mut t = term(b"\x1b[>4u\x1b[>5u\x1b[?1049h\x1b[>3u\x1b[>6u");
    t.feed(b"\x1bc");
    assert!(!t.grid.is_alt_screen());
    assert_eq!(t.grid.kitty_flags(), 0);
    t.feed(b"\x1b[<1u"); // the main stack is empty: nothing to restore
    assert_eq!(t.grid.kitty_flags(), 0);
    t.feed(b"\x1b[?1049h\x1b[<1u");
    assert_eq!(t.grid.kitty_flags(), 0, "alternate stack emptied too");
}

#[test]
fn plain_csi_u_still_restores_the_cursor() {
    let t = term(b"\x1b[>1u\x1b[2;3H\x1b[s\x1b[=2u\x1b[5;1H\x1b[uX\x1b[?u");
    assert_eq!(t.grid.cell(1, 2).payload(), u32::from('X'));
    assert_eq!(outcome(&t).2, (1, 3));
    assert_eq!(t.grid.pending_responses, b"\x1b[?2u");
}

#[test]
fn sequences_split_anywhere_leave_the_same_state() {
    let input: &[u8] = b"\x1b[>5u\x1b[=2;2u\x1b[>1;3u\x1b[?u\x1b[<2u\x1b[=u\x1b[?u\
        \x1b[3;4H\x1b[s\x1b[u\x1b[?1049h\x1b[>9u\x1b[?u\x1b[?1049l\x1b[?u";
    let whole = outcome(&term(input));
    assert_eq!(whole.0, 0);
    assert_eq!(whole.1, b"\x1b[?1u\x1b[?0u\x1b[?9u\x1b[?0u");
    for at in 0..=input.len() {
        let mut t = Terminal::new(10, 5);
        t.feed(&input[..at]);
        t.feed(&input[at..]);
        assert_eq!(outcome(&t), whole, "split at {at}");
    }
    let mut t = Terminal::new(10, 5);
    for b in input {
        t.feed(std::slice::from_ref(b));
    }
    assert_eq!(outcome(&t), whole, "byte by byte");
}
