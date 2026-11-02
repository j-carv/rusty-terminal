//! M12 robustness: stress tests of the pure core (parser, grid, scrollback, selection, search).
//!
//! Everything is deterministic (fixed-seed xorshift) and runs natively and under Wine in the
//! gate. Besides "no panic" and `check_invariants`, the tests check that memory stays bounded.
//! This binary installs a counting global allocator whose counters are per thread, so every
//! test measures only its own allocations even though the test harness runs them in parallel.
//!
//! The numbers each test measured (peak heap over the baseline, lines/s, ...) are printed with
//! `eprintln!` (visible with `--nocapture`) and summarised in `PROGRESS.md`.

use rterm::core::grid::MAX_MARKS;
use rterm::core::search::{Count, Pos, Searcher, MAX_COUNT};
use rterm::core::selection::{LineEnding, Selection, SelectionMode};
use rterm::core::vt::parser::MAX_OSC_LEN;
use rterm::core::vt::Terminal;
use std::time::Instant;

// ---------------------------------------------------------------------------------------
// Counting allocator (per thread)
// ---------------------------------------------------------------------------------------
//
// Off Windows only: on Windows the `rterm` library installs its own global allocator
// (`sys/alloc.rs`), and a test binary cannot have two. There the counters read zero, the
// memory assertions are skipped (`COUNTING` is false) and the tests still check that nothing
// panics and that the invariants hold; the core's allocation behaviour does not depend on the OS.

/// Whether heap use is measured in this build of the tests.
const COUNTING: bool = cfg!(not(windows));

#[cfg(not(windows))]
mod counting {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    struct Counting;

    thread_local! {
        static LIVE: Cell<isize> = const { Cell::new(0) };
        static PEAK: Cell<isize> = const { Cell::new(0) };
    }

    fn bump(delta: isize) {
        // `try_with`: the counters may already be gone while a thread shuts down.
        let _ = LIVE.try_with(|live| {
            let now = live.get() + delta;
            live.set(now);
            let _ = PEAK.try_with(|peak| {
                if now > peak.get() {
                    peak.set(now);
                }
            });
        });
    }

    // SAFETY: forwards every call to the system allocator unchanged and only adds bookkeeping in
    // thread-local `Cell`s (no allocation, no locking).
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            // SAFETY: same contract as the caller's.
            let p = unsafe { System.alloc(layout) };
            if !p.is_null() {
                bump(layout.size() as isize);
            }
            p
        }
        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            // SAFETY: same contract as the caller's.
            let p = unsafe { System.alloc_zeroed(layout) };
            if !p.is_null() {
                bump(layout.size() as isize);
            }
            p
        }
        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            bump(-(layout.size() as isize));
            // SAFETY: `ptr` came from this allocator with this layout.
            unsafe { System.dealloc(ptr, layout) }
        }
        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            // SAFETY: `ptr` came from this allocator with this layout.
            let p = unsafe { System.realloc(ptr, layout, new_size) };
            if !p.is_null() {
                bump(new_size as isize - layout.size() as isize);
            }
            p
        }
    }

    #[global_allocator]
    static ALLOCATOR: Counting = Counting;

    /// Heap bytes this thread holds right now.
    pub fn live() -> isize {
        LIVE.with(Cell::get)
    }

    /// Runs `f` and returns its result plus the highest heap use above the starting level.
    pub fn peak_of<R>(f: impl FnOnce() -> R) -> (R, usize) {
        let base = live();
        PEAK.with(|p| p.set(base));
        let r = f();
        let peak = PEAK.with(Cell::get) - base;
        (r, peak.max(0) as usize)
    }
}

#[cfg(windows)]
mod counting {
    pub fn live() -> isize {
        0
    }

    pub fn peak_of<R>(f: impl FnOnce() -> R) -> (R, usize) {
        (f(), 0)
    }
}

use counting::{live, peak_of};

const KIB: usize = 1024;
const MIB: usize = 1024 * 1024;

// ---------------------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------------------

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() >> 11) as usize % n
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }
}

fn check(term: &Terminal, what: &str) {
    let g = &term.grid;
    if let Err(e) = g.check_invariants() {
        panic!("{what}: {e}");
    }
    let c = g.cursor();
    assert!(
        c.row < g.rows() && c.col < g.cols(),
        "{what}: cursor outside"
    );
    assert!(
        g.display_offset() <= g.scrollback().len(),
        "{what}: view {} lines back, only {} stored",
        g.display_offset(),
        g.scrollback().len()
    );
    assert_eq!(
        g.end_abs_line() - g.first_abs_line(),
        (g.scrollback().len() + g.rows()) as u64,
        "{what}: absolute line numbers do not add up"
    );
    assert!(g.scrollback().len() <= g.scrollback().limit(), "{what}");
    assert!(g.mark_count() <= MAX_MARKS, "{what}: too many marks");
}

/// Feeds `data` in `chunk`-sized pieces, as a PTY read loop would.
fn feed_chunks(term: &mut Terminal, data: &[u8], chunk: usize) {
    for piece in data.chunks(chunk) {
        term.feed(piece);
        // The host drains these queues after every read.
        term.grid.pending_responses.clear();
        term.grid.clipboard_requests.clear();
    }
}

/// A grid fingerprint that ignores nothing the golden snapshot shows.
fn snapshot(term: &Terminal) -> String {
    term.grid.snapshot()
}

/// Every entry of the grid's hyperlink table.
fn links(g: &rterm::core::grid::Grid) -> impl Iterator<Item = &rterm::core::grid::Link> {
    (1..).map_while(|i| g.link(i))
}

/// Finishes the lazy reflow of the scrollback after a resize.
fn finish_reflow(term: &mut Terminal) {
    let mut guard = 0;
    while term.grid.reflow_step(512) {
        guard += 1;
        assert!(guard < 1_000_000, "reflow_step never finishes");
    }
}

// ---------------------------------------------------------------------------------------
// 1. Very long lines
// ---------------------------------------------------------------------------------------

#[test]
fn a_one_megabyte_line_without_newline_wraps_into_bounded_memory() {
    let line = vec![b'x'; MIB];
    let mut term = Terminal::new(80, 24);
    let (_, peak) = peak_of(|| feed_chunks(&mut term, &line, 64 * KIB));
    check(&term, "1 MiB of x");
    // 1 MiB / 80 columns = 13 108 rows: more than the default 10 000 lines of history.
    assert_eq!(term.grid.scrollback().len(), 10_000);
    assert!(
        term.grid.end_abs_line() > 13_000,
        "the line did not wrap into rows"
    );
    eprintln!("1 MiB line: peak heap {} KiB", peak / KIB);
    assert!(peak < 6 * MIB, "1 MiB line used {} KiB", peak / KIB);
    // The whole line is one logical line: selecting everything gives no newline in the
    // part that is still stored.
    let mut sel = Selection::new();
    sel.select_all(&term.grid);
    let text = sel.text(&term.grid, LineEnding::Lf);
    assert!(text.len() > 700_000 && text.len() <= MIB, "{}", text.len());
    assert!(!text.contains('\n'), "a soft-wrapped line got hard breaks");
    // And it survives reflow to other widths with all its characters.
    for cols in [1, 2, 7, 300, 2000, 80] {
        term.resize(cols, 24);
        finish_reflow(&mut term);
        check(&term, &format!("1 MiB line at {cols} columns"));
    }
}

#[test]
fn reflow_keeps_every_character_of_a_long_line() {
    // With a limit that keeps the whole line, widening and narrowing must not lose a cell.
    let mut term = Terminal::new(80, 24);
    term.grid.set_scrollback_limit(2_000_000);
    let line: Vec<u8> = (0..200_000).map(|i| b'a' + (i % 26) as u8).collect();
    feed_chunks(&mut term, &line, 16 * KIB);
    let count = |t: &Terminal| {
        let mut sel = Selection::new();
        sel.select_all(&t.grid);
        sel.text(&t.grid, LineEnding::Lf)
    };
    let before = count(&term);
    assert_eq!(before.len(), line.len(), "text of a soft-wrapped line");
    for cols in [200, 17, 1000, 3, 80] {
        term.resize(cols, 24);
        finish_reflow(&mut term);
        check(&term, &format!("{cols} columns"));
        assert_eq!(count(&term), before, "text changed at {cols} columns");
    }
}

#[test]
fn degenerate_long_lines_of_every_kind_stay_bounded() {
    let wide: String = "\u{4e2d}".repeat(MIB / 3);
    let combining: String = format!("e{}", "\u{301}".repeat(MIB / 2));
    let zwj: String = "\u{1F468}\u{200D}".repeat(MIB / 7);
    let regional: String = "\u{1F1E6}\u{1F1E7}".repeat(MIB / 8);
    let mut blank = vec![b' '; MIB];
    blank.extend_from_slice(b"end");
    let c0: Vec<u8> = (0..MIB)
        .map(|i| [0, 7, 8, 9, 11, 12, 14, 15, 127][i % 9])
        .collect();
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("wide", wide.into_bytes()),
        ("combining", combining.into_bytes()),
        ("zwj", zwj.into_bytes()),
        ("regional", regional.into_bytes()),
        ("blank", blank),
        ("c0", c0),
    ];
    for (name, data) in cases {
        let mut term = Terminal::new(80, 24);
        let (_, peak) = peak_of(|| feed_chunks(&mut term, &data, 32 * KIB));
        check(&term, name);
        eprintln!("long line of {name}: peak heap {} KiB", peak / KIB);
        assert!(peak < 8 * MIB, "{name}: {} KiB", peak / KIB);
        // Whatever it left behind can be cut up and rewrapped.
        for cols in [1, 33, 500] {
            term.resize(cols, 7);
            finish_reflow(&mut term);
            check(&term, &format!("{name} at {cols}"));
        }
    }
}

// ---------------------------------------------------------------------------------------
// 2. A million lines through the scrollback, with limit changes
// ---------------------------------------------------------------------------------------

#[test]
fn a_million_lines_through_the_scrollback_with_limit_changes() {
    let mut term = Terminal::new(100, 30);
    let limits = [10_000, 0, 1, 5, 100, 200_000, 3, 50_000, 1_000_000, 10_000];
    let mut rng = Rng::new(7);
    let started = Instant::now();
    let mut buf = Vec::new();
    let mut max_peak = 0usize;
    let mut lines = 0u64;
    while lines < 1_000_000 {
        buf.clear();
        for _ in 0..2_000 {
            lines += 1;
            let pad = rng.below(60);
            buf.extend_from_slice(
                format!(
                    "line {lines} {:width$}| \x1b[3{}mcolour\x1b[0m\r\n",
                    "",
                    lines % 8,
                    width = pad
                )
                .as_bytes(),
            );
        }
        let (_, peak) = peak_of(|| term.feed(&buf));
        max_peak = max_peak.max(peak);
        if lines.is_multiple_of(50_000) {
            let limit = limits[(lines / 50_000) as usize % limits.len()];
            term.grid.set_scrollback_limit(limit);
            // A view scrolled far back must follow the shrinking history.
            term.grid.scroll_display(rng.below(5_000) as isize);
            check(&term, &format!("after limit {limit} at line {lines}"));
        }
        assert!(term.grid.scrollback().len() <= term.grid.scrollback().limit());
        if lines.is_multiple_of(200_000) {
            check(&term, &format!("line {lines}"));
        }
    }
    check(&term, "a million lines");
    assert!(term.grid.end_abs_line() >= 1_000_000);
    let secs = started.elapsed().as_secs_f64();
    let stored = term.grid.scrollback().len();
    let bytes = term.grid.scrollback().heap_bytes();
    eprintln!(
        "1e6 lines in {secs:.2} s; kept {stored} lines in {} KiB ({} bytes/line); max peak per chunk {} KiB",
        bytes / KIB,
        bytes / stored.max(1),
        max_peak / KIB
    );
    // The final limit is 10 000 lines: a few hundred KiB at most.
    assert_eq!(stored, 10_000);
    assert!(bytes < 2 * MIB, "{bytes} bytes for 10 000 lines");
    // Growing the limit again never invents lines.
    term.grid.set_scrollback_limit(1_000_000);
    assert_eq!(term.grid.scrollback().len(), 10_000);
    // Every line that is still stored can be read back, and the oldest one is the right one.
    let mut sel = Selection::new();
    sel.select_all(&term.grid);
    let text = sel.text(&term.grid, LineEnding::Lf);
    assert!(text.lines().count() >= 10_000);
    assert!(
        text.contains("line 1000000 "),
        "the newest line is missing from the history"
    );
}

#[test]
fn history_memory_follows_the_limit_down_and_up() {
    let mut term = Terminal::new(80, 24);
    term.grid.set_scrollback_limit(300_000);
    let mut data = Vec::new();
    for i in 0..300_000 {
        data.extend_from_slice(format!("history line number {i}\r\n").as_bytes());
    }
    feed_chunks(&mut term, &data, 64 * KIB);
    let full = term.grid.scrollback().heap_bytes();
    assert!(
        term.grid.scrollback().len() >= 299_900,
        "{}",
        term.grid.scrollback().len()
    );
    term.grid.set_scrollback_limit(100);
    let small = term.grid.scrollback().heap_bytes();
    eprintln!(
        "history heap: {} KiB at 300k lines, {} KiB at 100",
        full / KIB,
        small / KIB
    );
    assert!(
        small < full / 40,
        "{small} bytes after shrinking from {full}"
    );
    term.grid.set_scrollback_limit(0);
    assert!(term.grid.scrollback().heap_bytes() < 64 * KIB);
    check(&term, "limit 0");
}

// ---------------------------------------------------------------------------------------
// 3. Alternate screen storms
// ---------------------------------------------------------------------------------------

#[test]
fn alternate_screen_storms_never_touch_the_scrollback() {
    let mut rng = Rng::new(31);
    let mut term = Terminal::new(60, 20);
    term.grid.set_scrollback_limit(5_000);
    for _ in 0..300 {
        term.feed(b"before the alt screen\r\n");
    }
    let history = term.grid.scrollback().len();
    for round in 0..400 {
        let enter = *rng.pick(&["\x1b[?1049h", "\x1b[?47h", "\x1b[?1047h"]);
        term.feed(enter.as_bytes());
        assert!(term.grid.is_alt_screen(), "{enter} did not switch");
        let mut data = Vec::new();
        for i in 0..rng.below(80) {
            data.extend_from_slice(format!("alt {round} {i} \x1b[44mblue\x1b[0m\r\n").as_bytes());
        }
        if rng.below(4) == 0 {
            data.extend_from_slice(b"\x1b[3J\x1b[2J\x1b[H\x1b[2;5r\x1b[10S\x1b[10T\x1b[r");
        }
        term.feed(&data);
        if rng.below(3) == 0 {
            term.resize(rng.below(120) + 1, rng.below(40) + 1);
        }
        if rng.below(3) == 0 {
            // A stray scroll request from the UI while on the alternate screen.
            term.grid.scroll_display(100);
            assert_eq!(term.grid.display_offset(), 0);
        }
        let leave = *rng.pick(&["\x1b[?1049l", "\x1b[?47l", "\x1b[?1047l"]);
        term.feed(leave.as_bytes());
        // Toggling when already in the right state must be harmless.
        term.feed(leave.as_bytes());
        assert!(!term.grid.is_alt_screen(), "{leave} did not switch back");
        check(&term, &format!("round {round}"));
    }
    assert!(
        term.grid.scrollback().len() <= history.max(5_000),
        "alt-screen output leaked into the scrollback"
    );
    // Output on the main screen after all that still lands in the history.
    let before = term.grid.end_abs_line();
    term.resize(60, 20);
    finish_reflow(&mut term);
    for _ in 0..100 {
        term.feed(b"after\r\n");
    }
    assert!(term.grid.end_abs_line() > before);
    check(&term, "after the storm");
}

#[test]
fn alt_screen_output_stays_out_of_the_history_even_when_huge() {
    let mut term = Terminal::new(80, 24);
    term.grid.set_scrollback_limit(1_000);
    term.feed(b"main\r\n");
    term.feed(b"\x1b[?1049h");
    let mut data = Vec::new();
    for i in 0..50_000 {
        data.extend_from_slice(format!("full screen {i}\r\n").as_bytes());
    }
    let (_, peak) = peak_of(|| feed_chunks(&mut term, &data, 64 * KIB));
    assert_eq!(
        term.grid.scrollback().len(),
        0,
        "`main` still fits on the screen"
    );
    assert!(
        peak < MIB,
        "alt screen output grew the heap by {} KiB",
        peak / KIB
    );
    term.feed(b"\x1b[?1049l");
    check(&term, "back on the main screen");
}

// ---------------------------------------------------------------------------------------
// 4. Invalid UTF-8 and C1 controls
// ---------------------------------------------------------------------------------------

/// Where in the state machine the nasty bytes land.
const PREFIXES: &[&[u8]] = &[
    b"",
    b"abc",
    b"\x1b",
    b"\x1b[",
    b"\x1b[1;",
    b"\x1b[?",
    b"\x1b[1;2 ",
    b"\x1b]",
    b"\x1b]0;",
    b"\x1b]8;;",
    b"\x1b]52;c;",
    b"\x1bP",
    b"\x1bP1$r",
    b"\x1b_",
    b"\x1b_G",
    b"\x1b^",
    b"\x1bX",
    b"\x1b(",
    b"\x1b#",
    b"\x1b%",
    b"\xc3",
    b"\xe4\xb8",
    b"\xf0\x9f\x98",
];

#[test]
fn every_byte_after_every_parser_state_is_survivable() {
    let mut count = 0;
    for prefix in PREFIXES {
        for b in 0..=255u8 {
            for suffix in [&b"ok"[..], b"\x1b\\ok", b"\x07ok", b"\x1b[2J\x1b[Hok"] {
                let mut input = prefix.to_vec();
                input.push(b);
                input.extend_from_slice(suffix);
                let mut whole = Terminal::new(7, 3);
                whole.feed(&input);
                check(&whole, &format!("prefix {prefix:?} byte {b:#x}"));
                // Cutting the input anywhere gives the same screen.
                for cut in 1..input.len() {
                    let mut split = Terminal::new(7, 3);
                    split.feed(&input[..cut]);
                    split.feed(&input[cut..]);
                    assert_eq!(
                        snapshot(&whole),
                        snapshot(&split),
                        "prefix {prefix:?} byte {b:#x} cut at {cut}"
                    );
                }
                count += 1;
            }
        }
    }
    eprintln!("{count} prefix/byte/suffix combinations");
}

#[test]
fn every_two_and_three_byte_sequence_is_survivable() {
    let mut term = Terminal::new(40, 5);
    let mut input = Vec::new();
    // All pairs.
    for a in 0..=255u8 {
        for b in 0..=255u8 {
            input.extend_from_slice(&[a, b, b'.']);
        }
        term.feed(&input);
        input.clear();
        term.grid.pending_responses.clear();
        term.grid.clipboard_requests.clear();
    }
    check(&term, "all pairs");
    // Triples built from the bytes that matter to UTF-8: leads, boundaries and C1 range.
    let interesting: Vec<u8> = vec![
        0x00, 0x1b, 0x20, 0x41, 0x7f, 0x80, 0x84, 0x85, 0x8f, 0x90, 0x98, 0x9b, 0x9c, 0x9d, 0x9e,
        0x9f, 0xa0, 0xbf, 0xc0, 0xc1, 0xc2, 0xdf, 0xe0, 0xe1, 0xec, 0xed, 0xee, 0xef, 0xf0, 0xf1,
        0xf3, 0xf4, 0xf5, 0xf7, 0xf8, 0xfb, 0xfc, 0xfe, 0xff,
    ];
    for &a in &interesting {
        for &b in &interesting {
            for &c in &interesting {
                input.extend_from_slice(&[a, b, c, b'.']);
            }
        }
        term.feed(&input);
        input.clear();
        term.grid.pending_responses.clear();
        term.grid.clipboard_requests.clear();
    }
    check(&term, "all interesting triples");
    // Specific well-known bad encodings, as text that follows a good line.
    let bad: &[&[u8]] = &[
        b"\xc0\x80",
        b"\xc1\xbf",
        b"\xe0\x80\x80",
        b"\xed\xa0\x80",
        b"\xed\xbf\xbf",
        b"\xf0\x80\x80\x80",
        b"\xf4\x90\x80\x80",
        b"\xf5\x80\x80\x80",
        b"\xff\xff\xff\xff",
        b"\xef\xbf\xbe",
        b"\xef\xbf\xbf",
        b"\xf4\x8f\xbf\xbf",
        b"\xc2\x80\xc2\x8f",
        b"\xc2\x85",
        b"\xc2\x9b31m",
        b"\xc2\x9d0;title\xc2\x9c",
        b"\x9b31m",
        b"\x9d0;title\x9c",
        b"\x90q\x9c",
    ];
    for b in bad {
        let mut t = Terminal::new(20, 3);
        t.feed(b"good \xc3\xa9\r\n");
        t.feed(b);
        t.feed(b"\r\nafter");
        check(&t, &format!("{b:x?}"));
        assert!(
            snapshot(&t).contains("after"),
            "{b:x?} swallowed the text after it"
        );
    }
}

#[test]
fn truncated_utf8_at_every_chunk_boundary_matches_whole_input() {
    let mut rng = Rng::new(99);
    let text = "a\u{e9}\u{4e2d}\u{1F600}\u{1F468}\u{200D}\u{1F469}e\u{301}\u{85}\u{9b}z";
    let mut input = Vec::new();
    for _ in 0..200 {
        input.extend_from_slice(text.as_bytes());
        // Every now and then a lead byte whose continuation never comes.
        input.push(*rng.pick(&[0xc3, 0xe4, 0xf0, 0x80, 0xbf, 0xff]));
    }
    let mut whole = Terminal::new(17, 6);
    whole.feed(&input);
    for chunk in [1, 2, 3, 5, 7, 64] {
        let mut split = Terminal::new(17, 6);
        feed_chunks(&mut split, &input, chunk);
        assert_eq!(snapshot(&whole), snapshot(&split), "chunk size {chunk}");
        check(&split, "truncated utf-8");
    }
}

// ---------------------------------------------------------------------------------------
// 5. Parameters, OSC, DCS/APC/PM/SOS
// ---------------------------------------------------------------------------------------

#[test]
fn huge_csi_parameter_lists_and_long_intermediates_are_bounded() {
    let mut term = Terminal::new(80, 24);
    let mut cases: Vec<Vec<u8>> = Vec::new();
    for final_byte in *b"mHrJKhlqtcn@" {
        let mut v = b"\x1b[".to_vec();
        for _ in 0..500_000 {
            v.extend_from_slice(b"1;");
        }
        v.push(final_byte);
        cases.push(v);
        let mut v = b"\x1b[".to_vec();
        for _ in 0..200_000 {
            v.extend_from_slice(b"38:2:1:2:3;");
        }
        v.push(final_byte);
        cases.push(v);
        let mut v = b"\x1b[?".to_vec();
        v.extend(std::iter::repeat_n(b'9', 2_000_000));
        v.push(final_byte);
        cases.push(v);
        // A million intermediates.
        let mut v = b"\x1b[".to_vec();
        v.extend(std::iter::repeat_n(b' ', 1_000_000));
        v.push(final_byte);
        cases.push(v);
    }
    let mut max_peak = 0;
    for (i, case) in cases.iter().enumerate() {
        let (_, peak) = peak_of(|| feed_chunks(&mut term, case, 48 * KIB));
        max_peak = max_peak.max(peak);
        check(&term, &format!("case {i}"));
        // The parser is back in the ground state: this prints at the home position.
        term.feed(b"\x1b[0m\x1b[r\x1b[2J\x1b[Hok");
        assert_eq!(term.grid.cell(0, 0).payload(), 'o' as u32, "case {i}");
        assert_eq!(term.grid.cell(0, 1).payload(), 'k' as u32, "case {i}");
    }
    eprintln!("CSI floods: max peak heap {} KiB", max_peak / KIB);
    assert!(max_peak < 512 * KIB, "{} KiB", max_peak / KIB);
}

/// OSC numbers handled by the core, plus unknown ones.
const OSC_NUMBERS: &[&str] = &[
    "0", "1", "2", "4", "7", "8", "9", "10", "11", "12", "52", "104", "133", "777", "1337", "9999",
    "",
];

#[test]
fn ten_megabyte_osc_strings_are_capped() {
    let mut term = Terminal::new(80, 24);
    let mut max_peak = 0;
    for num in OSC_NUMBERS {
        // The numbers the core acts on get the full 10 MiB with every kind of ending; the
        // rest (unknown or ignored) a shorter string with BEL.
        let acted_on = ["0", "2", "8", "9", "52", "133", "777"].contains(num);
        let (size, endings): (usize, &[&[u8]]) = if acted_on {
            (10 * MIB, &[b"\x07", b"\x1b\\", b""])
        } else {
            (3 * MIB, &[b"\x07"])
        };
        for end in endings {
            let mut input = format!("\x1b]{num};").into_bytes();
            input.extend(std::iter::repeat_n(b'A', size));
            input.extend_from_slice(end);
            input.extend_from_slice(b"\x18\x1b[2J\x1b[Hok");
            let (_, peak) = peak_of(|| feed_chunks(&mut term, &input, 64 * KIB));
            max_peak = max_peak.max(peak);
            check(&term, &format!("OSC {num}"));
            assert!(term.grid.title.chars().count() <= 1024, "title not capped");
            assert!(term.grid.clipboard_requests.len() <= 4);
            assert!(term.grid.notifications.len() <= 8);
            assert_eq!(term.grid.cell(0, 0).payload(), 'o' as u32, "OSC {num}");
            term.grid.notifications.clear();
        }
    }
    eprintln!("10 MiB OSC strings: max peak heap {} KiB", max_peak / KIB);
    // The parser buffer is at most MAX_OSC_LEN; the handler may copy it a few times.
    assert!(
        max_peak < 6 * MAX_OSC_LEN,
        "an OSC string grew the heap by {} KiB",
        max_peak / KIB
    );
    // And nothing stays allocated once the queues are drained.
    term.grid.notifications.clear();
    term.grid.clipboard_requests.clear();
    term.grid.pending_responses.clear();
    term.feed(b"\x1b]0;x\x07");
    let (_, peak_after) = peak_of(|| term.feed(b"\x1b]0;x\x07abc"));
    assert!(peak_after < 64 * KIB);
}

#[test]
fn the_parser_buffer_shrinks_after_a_huge_osc() {
    let mut term = Terminal::new(80, 24);
    let mut input = b"\x1b]2;".to_vec();
    input.extend(std::iter::repeat_n(b'T', 5 * MIB));
    input.push(0x07);
    let base = live();
    feed_chunks(&mut term, &input, 64 * KIB);
    term.grid.pending_responses.clear();
    // Some tiny strings in a row to let any lazy shrinking happen.
    for _ in 0..4 {
        term.feed(b"\x1b]2;t\x07");
    }
    let kept = live() - base;
    assert!(
        kept < 256 * KIB as isize,
        "{kept} bytes kept after a 5 MiB OSC"
    );
}

#[test]
fn notification_and_cwd_payloads_are_bounded() {
    // A host that is slow to drain must not hold megabytes per queued notification.
    let mut term = Terminal::new(80, 24);
    let mut input = Vec::new();
    for _ in 0..20 {
        input.extend_from_slice(b"\x1b]9;");
        input.extend(std::iter::repeat_n(b'n', 900 * KIB));
        input.push(7);
        input.extend_from_slice(b"\x1b]777;notify;title;");
        input.extend(std::iter::repeat_n(b'n', 900 * KIB));
        input.push(7);
    }
    let (_, peak) = peak_of(|| feed_chunks(&mut term, &input, 64 * KIB));
    let held: usize = term
        .grid
        .notifications
        .iter()
        .map(|n| n.title.len() + n.body.len())
        .sum();
    eprintln!(
        "queued notifications hold {} KiB (peak {} KiB)",
        held / KIB,
        peak / KIB
    );
    assert!(held <= MIB, "{} KiB queued in notifications", held / KIB);
    // OSC 7 / OSC 9;9 with a huge path.
    let mut input = b"\x1b]7;file:///".to_vec();
    input.extend(std::iter::repeat_n(b'p', 900 * KIB));
    input.push(7);
    term.feed(&input);
    let cwd = term.grid.cwd.as_ref().map_or(0, String::len);
    eprintln!("cwd of {} KiB accepted", cwd / KIB);
    assert!(
        cwd <= 64 * KIB,
        "a {} KiB working directory was stored",
        cwd / KIB
    );
    check(&term, "notifications");
}

#[test]
fn an_osc_made_of_separators_does_not_blow_up_the_parts_list() {
    // The parser hands the handler the OSC split at every `;`: a megabyte of them is a million
    // parts. Whatever it costs must stay small, also when it happens over and over.
    let mut term = Terminal::new(80, 24);
    let mut input = b"\x1b]0;".to_vec();
    input.extend(std::iter::repeat_n(b';', MAX_OSC_LEN + 1000));
    input.push(7);
    input.extend_from_slice(b"\x1b[2J\x1b[Hok");
    let (_, peak) = peak_of(|| {
        for _ in 0..20 {
            feed_chunks(&mut term, &input, 64 * KIB);
        }
    });
    eprintln!("OSC of separators: peak heap {} KiB", peak / KIB);
    check(&term, "separators");
    assert_eq!(term.grid.cell(0, 0).payload(), 'o' as u32);
    assert!(
        peak < 4 * MIB,
        "a string of ';' grew the heap by {} KiB",
        peak / KIB
    );
}

#[test]
fn the_shell_watch_stays_small_under_floods_of_commands_and_notifications() {
    use rterm::core::shellui::ShellWatch;
    // A background tab nobody looks at: the window absorbs the grid's queues after each read
    // but never takes the watch.
    let mut term = Terminal::new(60, 8);
    let mut watch = ShellWatch::default();
    let mut data = Vec::new();
    let (_, peak) = peak_of(|| {
        for round in 0..50 {
            data.clear();
            for i in 0..2_000 {
                data.extend_from_slice(
                    format!(
                        "\x1b]133;A\x07\x1b]133;C\x07out\r\n\x1b]133;D;{}\x07\x1b]9;note {i}\x07\x1b]777;notify;t;b{i}\x07",
                        i % 5
                    )
                    .as_bytes(),
                );
            }
            term.feed(&data);
            watch.absorb(&mut term.grid, Instant::now());
            assert!(
                watch.finished.len() <= 16,
                "round {round}: {}",
                watch.finished.len()
            );
        }
    });
    eprintln!("shell watch flood: peak heap {} KiB", peak / KIB);
    assert!(peak < 2 * MIB);
    assert!(watch.pending());
    let taken = watch.take();
    assert!(taken.finished.len() <= 16);
    assert!(!watch.pending());
}

#[test]
fn hyperlink_uris_are_bounded() {
    let mut term = Terminal::new(80, 24);
    let (_, peak) = peak_of(|| {
        for i in 0..64 {
            let mut input = b"\x1b]8;;http://x/".to_vec();
            input.extend(std::iter::repeat_n(b'u', 900 * KIB));
            input.extend_from_slice(format!("{i}\x07link\x1b]8;;\x07\r\n").as_bytes());
            term.feed(&input);
        }
    });
    let held: usize = links(&term.grid).map(|l| l.uri.len() + l.id.len()).sum();
    eprintln!(
        "hyperlink table holds {} KiB (peak {} KiB)",
        held / KIB,
        peak / KIB
    );
    assert!(held <= 4 * MIB, "{} KiB of hyperlink URIs kept", held / KIB);
    check(&term, "long hyperlinks");
}

#[test]
fn hyperlinks_keep_working_after_thousands_of_links() {
    // `ls --hyperlink` in a big folder, many times: the table must recycle dead links.
    let mut term = Terminal::new(60, 10);
    term.grid.set_scrollback_limit(100);
    for i in 0..30_000 {
        term.feed(format!("\x1b]8;;file:///dir/file{i}\x07file{i}\x1b]8;;\x07\r\n").as_bytes());
    }
    term.feed(b"\x1b[2J\x1b[H\x1b]8;;http://fresh.example/\x07fresh\x1b]8;;\x07");
    let id = term.grid.style(term.grid.cell(0, 0).style).link;
    assert_ne!(
        id, 0,
        "a new link got no id: the hyperlink table is full for good"
    );
    assert_eq!(
        term.grid.link(id).map(|l| l.uri.as_str()),
        Some("http://fresh.example/")
    );
    assert!(links(&term.grid).count() <= 4096);
    check(&term, "many links");
}

#[test]
fn dcs_apc_pm_sos_floods_are_ignored_without_growth() {
    let mut term = Terminal::new(80, 24);
    let starters: &[&[u8]] = &[
        b"\x1bP",
        b"\x1bP1$r",
        b"\x1bP+q",
        b"\x1bPqsixel",
        b"\x1b_",
        b"\x1b_Gf=100,a=T,t=d;",
        b"\x1b^",
        b"\x1bX",
        b"\x90",
        b"\x9f",
        b"\x9e",
        b"\x98",
    ];
    let mut max_peak = 0;
    for start in starters {
        for ending in [
            &b"\x1b\\"[..],
            b"\x07",
            b"\x18",
            b"\x1a",
            b"\x1b[",
            b"\x9c",
            b"",
        ] {
            let mut input = start.to_vec();
            const FILLER: &[u8] = b"AAAA;=\x01\x7f\x80\xff \x1b";
            input.extend((0..4 * MIB).map(|i| FILLER[i % FILLER.len()]));
            input.extend_from_slice(ending);
            input.extend_from_slice(b"\x1b\\\x18\x1b[2J\x1b[Hok");
            let (_, peak) = peak_of(|| feed_chunks(&mut term, &input, 64 * KIB));
            max_peak = max_peak.max(peak);
            check(&term, &format!("{start:?} {ending:?}"));
            // Whatever the end was, the stream is parsed again afterwards (a few strings
            // swallow `ok` when the terminator never arrives; the 0x18 above always aborts).
            assert_eq!(
                term.grid.cell(0, 0).payload(),
                'o' as u32,
                "{start:?} {ending:?}"
            );
        }
    }
    eprintln!(
        "DCS/APC/PM/SOS floods: max peak heap {} KiB",
        max_peak / KIB
    );
    assert!(max_peak < 256 * KIB, "{} KiB", max_peak / KIB);
}

#[test]
fn queries_cannot_amplify_input_without_bound() {
    // A program that sends a million DSR/DA requests without reading the answers: the
    // host drains `pending_responses` after each read, so one read must stay bounded.
    let mut term = Terminal::new(80, 24);
    let queries: &[&[u8]] = &[
        b"\x1b[6n",
        b"\x1b[5n",
        b"\x1b[c",
        b"\x1b[>c",
        b"\x1b[?6n",
        b"\x1b[18t",
        b"\x1bP$qm\x1b\\",
        b"\x1b]10;?\x07",
        b"\x1b]11;?\x07",
        b"\x1b[?2026$p",
        b"\x1b[?u",
        b"\x1b[0x",
    ];
    for q in queries {
        let chunk: Vec<u8> = q.iter().copied().cycle().take(64 * KIB).collect();
        let before = term.grid.pending_responses.len();
        term.feed(&chunk);
        let grown = term.grid.pending_responses.len() - before;
        term.grid.pending_responses.clear();
        eprintln!(
            "{q:?}: {} input bytes -> {grown} response bytes",
            chunk.len()
        );
        assert!(
            grown <= 8 * chunk.len(),
            "{q:?}: {} bytes in, {grown} bytes out",
            chunk.len()
        );
        check(&term, "queries");
    }
}

// ---------------------------------------------------------------------------------------
// 6. Resize storms interleaved with output, reflow, selection and search
// ---------------------------------------------------------------------------------------

const SIZES: &[(usize, usize)] = &[
    (1, 1),
    (1, 500),
    (2000, 1),
    (2, 2),
    (3, 50),
    (80, 24),
    (2000, 500),
    (120, 30),
    (1, 2),
    (500, 3),
    (17, 9),
    (80, 1),
    (2000, 500),
    (40, 100),
];

/// Text that wraps, scrolls, uses styles, wide characters and clusters.
fn busy_output(rng: &mut Rng, lines: usize) -> Vec<u8> {
    let mut out = Vec::new();
    for i in 0..lines {
        match rng.below(10) {
            0 => out.extend_from_slice("\u{4e2d}\u{6587}\u{1F600} wide\r\n".as_bytes()),
            1 => out.extend_from_slice(b"\x1b[1;31mred bold\x1b[0m plain\r\n"),
            2 => {
                for _ in 0..rng.below(600) {
                    out.push(b'a' + rng.below(26) as u8);
                }
                out.extend_from_slice(b"\r\n");
            }
            3 => out.extend_from_slice("e\u{301}\u{1F468}\u{200D}\u{1F469} cluster\r\n".as_bytes()),
            4 => out.extend_from_slice(
                b"\x1b]133;A\x07$ \x1b]133;B\x07cmd\r\n\x1b]133;C\x07out\r\n\x1b]133;D;0\x07",
            ),
            5 => out.extend_from_slice(
                format!("\x1b]8;;http://x/{i}\x07link {i}\x1b]8;;\x07\n").as_bytes(),
            ),
            6 => out.extend_from_slice(b"\x1b[38;2;12;200;99mtruecolor\x1b[0m\t\ttabs\r\n"),
            _ => out.extend_from_slice(format!("plain line number {i}\r\n").as_bytes()),
        }
    }
    out
}

fn exercise_selection_and_search(term: &mut Terminal, rng: &mut Rng, what: &str) {
    let g = &term.grid;
    let (first, end) = (g.first_abs_line(), g.end_abs_line());
    let pos = |rng: &mut Rng| Pos {
        line: first + rng.below((end - first) as usize) as u64,
        col: rng.below(g.cols() + 3),
    };
    let mode = *rng.pick(&[
        SelectionMode::Simple,
        SelectionMode::Word,
        SelectionMode::Line,
        SelectionMode::Block,
    ]);
    let mut sel = Selection::new();
    sel.start(g, pos(rng), mode);
    for _ in 0..3 {
        sel.update(g, pos(rng));
    }
    sel.extend(g, pos(rng));
    let text = sel.text(g, LineEnding::CrLf);
    assert!(
        text.len() < 64 * MIB,
        "{what}: selection text of {} bytes",
        text.len()
    );
    if let Some((a, b)) = sel.range() {
        assert!(a <= b, "{what}: selection reversed");
        assert!(a.line >= first && b.line < end, "{what}: selection outside");
    }
    sel.validate(g);
    // Search for several kinds of needle.
    for query in [
        "line",
        "a",
        "e\u{301}",
        "\u{4e2d}",
        "",
        "zzzzzzzzzz",
        "  ",
        "link 1",
    ] {
        for cs in [false, true] {
            let mut s = Searcher::new(query, cs);
            let from = pos(rng);
            if let Some(m) = s.find_next(g, from) {
                assert!(
                    m.start <= m.end && m.start.line >= first && m.end.line < end,
                    "{what}"
                );
            }
            if let Some(m) = s.find_prev_wrap(g, from) {
                assert!(
                    m.start <= m.end && m.start.line >= first && m.end.line < end,
                    "{what}"
                );
            }
            let mut found = Vec::new();
            let mid = first + (end - first) / 2;
            s.find_overlapping(g, mid, (mid + 40).min(end - 1), &mut found);
        }
    }
    // A full background count, in slices, capped.
    let mut s = Searcher::new("a", false);
    let mut count = Count::new(g);
    let mut steps = 0;
    while !count.done {
        count.step(&mut s, g, 512);
        steps += 1;
        assert!(steps < 100_000, "{what}: count never finishes");
    }
    assert!(count.starts.len() <= MAX_COUNT, "{what}");
}

fn resize_storm(seed: u64, eager: usize, steps: usize) {
    let mut rng = Rng::new(seed);
    let mut term = Terminal::new(80, 24);
    term.grid.set_scrollback_limit(4_000);
    term.grid.set_eager_reflow_rows(eager);
    // Fill some history first so that resizes have something to reflow.
    let history = busy_output(&mut rng, 2_500);
    feed_chunks(&mut term, &history, 8 * KIB);
    for step in 0..steps {
        let what = format!("seed {seed} step {step}");
        match rng.below(6) {
            0 | 1 => {
                let (c, r) = *rng.pick(SIZES);
                term.resize(c, r);
                assert!(
                    (0..term.grid.rows()).all(|row| term.grid.is_dirty(row)),
                    "{what}: rows not dirty after a resize"
                );
            }
            2 => {
                let n = 1 + rng.below(80);
                let out = busy_output(&mut rng, n);
                feed_chunks(&mut term, &out, 1 + rng.below(2_000));
            }
            3 => {
                term.grid.reflow_step(1 + rng.below(400));
            }
            4 => {
                term.grid.scroll_display(rng.below(2_000) as isize - 1_000);
            }
            _ => exercise_selection_and_search(&mut term, &mut rng, &what),
        }
        check(&term, &what);
    }
    finish_reflow(&mut term);
    check(&term, "end of the storm");
}

#[test]
fn resize_storms_with_output_reflow_selection_and_search() {
    let started = Instant::now();
    for (seed, eager) in [(1, 2_048), (2, 6), (3, 1)] {
        let (_, peak) = peak_of(|| resize_storm(seed, eager, 110));
        eprintln!("resize storm seed {seed}: peak heap {} MiB", peak / MIB);
        // 2000x500 grids are 8 MB of cells each (main + alt + a reflow copy).
        assert!(peak < 400 * MIB, "seed {seed}: {} MiB", peak / MIB);
    }
    eprintln!("resize storms: {:.1} s", started.elapsed().as_secs_f64());
}

#[test]
fn two_hundred_rapid_resizes_leave_no_stale_state() {
    // Like dragging a window edge: a hundred sizes in a row, the output keeps coming.
    let mut rng = Rng::new(5);
    let mut term = Terminal::new(120, 30);
    let out = busy_output(&mut rng, 4_000);
    feed_chunks(&mut term, &out, 16 * KIB);
    let started = Instant::now();
    let mut worst = 0.0f64;
    for i in 0..200 {
        let (c, r) = (20 + (i * 7) % 180, 5 + (i * 3) % 60);
        let t = Instant::now();
        term.resize(c, r);
        worst = worst.max(t.elapsed().as_secs_f64());
        term.feed(format!("resize {i} to {c}x{r}\r\n").as_bytes());
        term.grid.reflow_step(64);
        check(&term, &format!("resize {i}"));
    }
    finish_reflow(&mut term);
    eprintln!(
        "200 resizes: {:.2} s total, slowest resize call {:.1} ms",
        started.elapsed().as_secs_f64(),
        worst * 1e3
    );
    // The latest message is on screen, intact.
    assert!(snapshot(&term).contains("resize 199 to"));
}

#[test]
fn extreme_grid_sizes_work() {
    for (c, r) in [
        (0, 0),
        (1, 1),
        (1, 2000),
        (2000, 1),
        (2000, 500),
        (4000, 1000),
    ] {
        let mut term = Terminal::new(c, r);
        term.feed(
            b"hello \x1b[1;31mworld\x1b[0m\r\n\x1b[99999;99999Hx\x1b[?1049h\x1b[2J\x1b[?1049l",
        );
        check(&term, &format!("{c}x{r}"));
        term.resize(80, 24);
        check(&term, &format!("{c}x{r} -> 80x24"));
    }
}

// ---------------------------------------------------------------------------------------
// 7. Mark storms (OSC 133)
// ---------------------------------------------------------------------------------------

#[test]
fn osc_133_mark_storms_with_resizes_and_erasures() {
    let mut rng = Rng::new(133);
    let mut term = Terminal::new(50, 12);
    term.grid.set_scrollback_limit(3_000);
    term.grid.set_eager_reflow_rows(10);
    let marks: &[&str] = &[
        "\x1b]133;A\x07",
        "\x1b]133;B\x07",
        "\x1b]133;C\x07",
        "\x1b]133;D\x07",
        "\x1b]133;D;0\x07",
        "\x1b]133;D;1\x1b\\",
        "\x1b]133;D;-1\x07",
        "\x1b]133;D;99999999999999999999\x07",
        "\x1b]133;A;aid=1;cl=m\x07",
        "\x1b]133;\x07",
        "\x1b]133;Z\x07",
        "\x1b]133;;;;;\x07",
    ];
    let disturb: &[&str] = &[
        "\x1b[2J",
        "\x1b[3J",
        "\x1b[J",
        "\x1b[1J",
        "\x1b[5L",
        "\x1b[5M",
        "\x1b[3S",
        "\x1b[3T",
        "\x1bM",
        "\x1b[3;9r",
        "\x1b[r",
        "\x1b[?1049h",
        "\x1b[?1049l",
        "\x1bc",
        "\x1b[H",
        "\x1b[99B",
        "\x1bD",
        "\x1bE",
    ];
    let started = Instant::now();
    let mut drained = 0usize;
    for step in 0..30_000 {
        let what = format!("mark storm step {step}");
        match rng.below(10) {
            0..=3 => term.feed(rng.pick(marks).as_bytes()),
            4..=6 => term.feed(format!("text {step}\r\n").as_bytes()),
            7 => term.feed(rng.pick(disturb).as_bytes()),
            8 => {
                if rng.below(3) == 0 {
                    let (c, r) = *rng.pick(&[(1, 1), (50, 12), (7, 3), (200, 40), (50, 12)]);
                    term.resize(c, r);
                } else {
                    term.grid.reflow_step(1 + rng.below(50));
                }
            }
            _ => {
                if rng.below(4) == 0 {
                    term.grid
                        .set_scrollback_limit(*rng.pick(&[0, 1, 10, 3_000, 100]));
                }
                // Prompt navigation from wherever the view is.
                let from = term.grid.view_top_abs();
                if let Some(p) = term.grid.prev_prompt(from) {
                    assert!(p < from, "{what}: prev_prompt not before");
                    assert!(p >= term.grid.first_abs_line(), "{what}");
                }
                if let Some(p) = term.grid.next_prompt(from) {
                    assert!(p > from && p < term.grid.end_abs_line(), "{what}");
                }
                if let Some((a, b)) = term.grid.last_command_output() {
                    assert!(a <= b && b < term.grid.end_abs_line(), "{what}");
                    assert!(a >= term.grid.first_abs_line(), "{what}");
                }
            }
        }
        if step % 40 == 0 {
            drained += term.grid.command_started.len() + term.grid.command_finished.len();
            term.grid.command_started.clear();
            term.grid.command_finished.clear();
            term.grid.notifications.clear();
        }
        assert!(term.grid.command_started.len() <= 64, "{what}");
        assert!(term.grid.command_finished.len() <= 64, "{what}");
        if step % 50 == 0 {
            check(&term, &what);
            let mut last = term.grid.first_abs_line();
            for (line, _, _) in term.grid.marks_in(0..u64::MAX) {
                assert!(line >= last && line < term.grid.end_abs_line(), "{what}");
                last = line;
            }
        }
    }
    finish_reflow(&mut term);
    check(&term, "mark storm end");
    eprintln!(
        "mark storm: {:.2} s, {drained} command events drained, {} marks left",
        started.elapsed().as_secs_f64(),
        term.grid.mark_count()
    );
}

#[test]
fn a_hundred_thousand_prompts_keep_the_mark_table_bounded() {
    let mut term = Terminal::new(40, 10);
    term.grid.set_scrollback_limit(1_000_000);
    let mut data = Vec::new();
    let (_, peak) = peak_of(|| {
        for round in 0..10 {
            data.clear();
            for i in 0..10_000 {
                data.extend_from_slice(
                    format!(
                        "\x1b]133;D;{}\x07\x1b]133;A\x07$ \x1b]133;B\x07c{i}\r\n\x1b]133;C\x07o\r\n",
                        i % 3
                    )
                    .as_bytes(),
                );
            }
            term.feed(&data);
            term.grid.command_started.clear();
            term.grid.command_finished.clear();
            if round % 5 == 0 {
                check(&term, &format!("prompt round {round}"));
            }
        }
    });
    check(&term, "a hundred thousand prompts");
    assert_eq!(term.grid.mark_count(), MAX_MARKS);
    eprintln!("1e5 prompts: peak heap {} MiB", peak / MIB);
}

// ---------------------------------------------------------------------------------------
// 8. Sustained flood: no slow leak
// ---------------------------------------------------------------------------------------

/// A stream that creates styles, clusters and links as fast as it can.
fn leak_hunter(rng: &mut Rng, tokens: usize) -> Vec<u8> {
    let mut out = Vec::new();
    for _ in 0..tokens {
        match rng.below(12) {
            0 => out.extend_from_slice(
                format!(
                    "\x1b[38;2;{};{};{}m",
                    rng.below(256),
                    rng.below(256),
                    rng.below(256)
                )
                .as_bytes(),
            ),
            1 => out.extend_from_slice(
                format!("\x1b[48;5;{}m\x1b[{}m", rng.below(256), 30 + rng.below(8)).as_bytes(),
            ),
            2 => {
                // A new cluster: base plus a random run of combining marks.
                out.extend_from_slice("e".as_bytes());
                for _ in 0..1 + rng.below(4) {
                    let mark = char::from_u32(0x300 + rng.below(0x70) as u32).unwrap();
                    out.extend_from_slice(mark.to_string().as_bytes());
                }
            }
            3 => out.extend_from_slice(
                format!(
                    "\x1b]8;id={};http://example.com/{}\x07",
                    rng.below(50),
                    rng.next()
                )
                .as_bytes(),
            ),
            4 => out.extend_from_slice(b"\x1b]8;;\x07"),
            5 => out.extend_from_slice(b"\x1b[0m"),
            6 => out.extend_from_slice(b"\r\n"),
            7 => out.extend_from_slice("\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}".as_bytes()),
            8 => out.extend_from_slice(
                format!("\x1b[{};{}H", 1 + rng.below(30), 1 + rng.below(90)).as_bytes(),
            ),
            _ => out.extend_from_slice(b"some text here "),
        }
    }
    out
}

#[test]
fn a_sustained_flood_does_not_leak() {
    let mut rng = Rng::new(2024);
    let mut term = Terminal::new(80, 24);
    term.grid.set_scrollback_limit(2_000);
    let mut levels = Vec::new();
    for round in 0..12 {
        let data = leak_hunter(&mut rng, 150_000);
        let held_input = data.len() as isize;
        let before = live();
        feed_chunks(&mut term, &data, 64 * KIB);
        // Heap held by the terminal now (the input buffer is not part of it).
        let after = live() - held_input;
        let _ = before;
        levels.push(after);
        check(&term, &format!("round {round}"));
        term.grid.notifications.clear();
    }
    let words = |v: isize| v / KIB as isize;
    eprintln!(
        "terminal heap after each round (KiB): {:?}",
        levels.iter().map(|&v| words(v)).collect::<Vec<_>>()
    );
    // After the warm-up the level may wobble but must not climb round after round.
    let early = levels[3..6].iter().max().copied().unwrap();
    let late = levels[9..].iter().max().copied().unwrap();
    assert!(
        !COUNTING || late <= early + early / 2 + MIB as isize,
        "heap keeps growing under a steady flood: {early} -> {late} bytes"
    );
    assert!(links(&term.grid).count() <= 4096);
}

#[test]
fn random_garbage_floods_do_not_grow_memory() {
    // 24 MiB of random bytes through a small terminal.
    let mut rng = Rng::new(404);
    let mut term = Terminal::new(100, 40);
    term.grid.set_scrollback_limit(1_000);
    let started = Instant::now();
    let mut data = vec![0u8; 4 * MIB];
    let mut levels = Vec::new();
    for round in 0..6 {
        for chunk in data.chunks_mut(8) {
            chunk.copy_from_slice(&rng.next().to_le_bytes());
        }
        let input_len = data.len() as isize;
        feed_chunks(&mut term, &data, 32 * KIB);
        levels.push(live() - input_len);
        check(&term, &format!("garbage round {round}"));
        term.grid.notifications.clear();
        term.grid.command_started.clear();
        term.grid.command_finished.clear();
    }
    eprintln!(
        "24 MiB of random bytes in {:.1} s; heap (KiB) {:?}",
        started.elapsed().as_secs_f64(),
        levels.iter().map(|v| v / KIB as isize).collect::<Vec<_>>()
    );
    let early = levels[1..3].iter().max().copied().unwrap();
    let late = levels[4..].iter().max().copied().unwrap();
    assert!(
        !COUNTING || late <= early + early / 2 + MIB as isize,
        "{early} -> {late}"
    );
}

#[test]
fn grid_drop_and_rebuild_returns_all_memory() {
    // Opening and closing sessions in a loop (the core part of "50 tabs"): nothing stays.
    let mut rng = Rng::new(8);
    let base = live();
    for i in 0..50 {
        let mut term = Terminal::new(120, 30);
        let data = leak_hunter(&mut rng, 20_000);
        feed_chunks(&mut term, &data, 32 * KIB);
        term.resize(200, 50);
        finish_reflow(&mut term);
        check(&term, &format!("session {i}"));
        drop(term);
    }
    let kept = live() - base;
    assert!(
        kept < 64 * KIB as isize,
        "{kept} bytes left after dropping 50 terminals"
    );
}
