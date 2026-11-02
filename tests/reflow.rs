//! Reflow tests that need the public API only: a property test with fixed-seed RNGs (no
//! crates) and a manual cost benchmark
//! (`cargo test --release --test reflow -- --ignored --nocapture`).
//!
//! The property: the logical lines of a terminal (rows chained by soft wraps, scrollback
//! and screen) and the logical position of its cursor do not depend on the width. After any
//! sequence of resizes every logical line has the same text and styles as before, the grid
//! invariants hold and every row is dirty. The `*_with_marks` variants also scatter OSC 133
//! shell-integration marks through the content: the marks of every logical line (kind, exit
//! code, order) must not change either.

use std::time::Instant;

use rterm::core::grid::Grid;
use rterm::core::scrollback::LineBuf;
use rterm::core::vt::Terminal;

struct Rng(u64);

impl Rng {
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

const WORDS: &[&str] = &[
    "alpha",
    "beta",
    "gamma",
    "x",
    "hello",
    "world",
    "\u{4e2d}\u{6587}",
    "\u{1F600}",
    "e\u{301}",
    "a\u{301}\u{302}b",
    "\u{FF21}\u{FF22}",
    "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789",
    "\u{1F468}\u{200D}\u{1F469}",
    "caf\u{e9}",
];

const SGR: &[&str] = &[
    "\x1b[0m",
    "\x1b[1m",
    "\x1b[31m",
    "\x1b[4;42m",
    "\x1b[38;2;10;200;30m",
    "\x1b[7m",
];

/// OSC 133 marks, as a shell writes them.
const MARKS: &[&str] = &[
    "\x1b]133;A\x07",
    "\x1b]133;B\x07",
    "\x1b]133;C\x1b\\",
    "\x1b]133;D\x07",
    "\x1b]133;D;0\x07",
    "\x1b]133;D;127\x07",
    "\x1b]133;A;aid=1\x07",
];

/// Printable text with styles, wide characters, combining marks, spaces and newlines. With
/// `marks`, one piece in ten is a shell-integration mark (the extra choice changes what the
/// generator draws, so the plain variant stays as it was).
fn gen_content_with(rng: &mut Rng, pieces: usize, marks: bool) -> Vec<u8> {
    let mut out = String::new();
    for _ in 0..pieces {
        if marks && rng.below(10) == 0 {
            out.push_str(rng.pick(MARKS));
            continue;
        }
        match rng.below(12) {
            0..=5 => out.push_str(rng.pick(WORDS)),
            6..=8 => out.push_str(&" ".repeat(1 + rng.below(3))),
            9 => out.push_str(rng.pick(SGR)),
            _ => out.push_str("\r\n"),
        }
    }
    out.into_bytes()
}

type Item = (String, u32);

/// Text and style of every non-filler cell of a row; trailing default blanks of a hard line
/// are not part of the line.
fn row_items(g: &Grid, cells: &[rterm::core::grid::Cell], out: &mut Vec<Item>) {
    for &c in cells {
        if c.is_spacer() || c.is_pad() {
            continue;
        }
        let mut s = String::new();
        g.push_cell_text(c, &mut s);
        out.push((s, c.style));
    }
}

fn trim_blanks(items: &mut Vec<Item>) {
    while items.last().is_some_and(|(s, st)| s == " " && *st == 0) {
        items.pop();
    }
}

/// All logical lines, oldest first, and the cursor as (line index, number of items before it).
fn logical_lines(g: &Grid) -> (Vec<Vec<Item>>, (usize, usize)) {
    let (mut lines, mut cur) = (Vec::new(), Vec::new());
    let mut cursor = (0, 0);
    let mut buf = LineBuf::new();
    for abs in g.first_abs_line()..g.end_abs_line() {
        let (cells, wrapped) = if abs < g.screen_top_abs() {
            assert!(g.scrollback().get_abs(abs, &mut buf));
            (buf.cells.clone(), buf.wrapped)
        } else {
            let r = g.row((abs - g.screen_top_abs()) as usize);
            (r.cells.clone(), r.wrapped)
        };
        let live = abs >= g.screen_top_abs();
        if live && (abs - g.screen_top_abs()) as usize == g.cursor().row && !g.is_alt_screen() {
            let c = g.cursor();
            let upto = c.col + usize::from(c.pending_wrap);
            let mut before = Vec::new();
            row_items(g, &cells[..upto.min(cells.len())], &mut before);
            cursor = (lines.len(), cur.len() + before.len());
        }
        row_items(g, &cells, &mut cur);
        if !wrapped {
            trim_blanks(&mut cur);
            lines.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        trim_blanks(&mut cur);
        lines.push(cur);
    }
    // Blank cells after the cursor (typically erased with a background colour) may be dropped
    // when they do not fit below the window.
    if let Some(line) = lines.get_mut(cursor.0) {
        while line.len() > cursor.1 && line.last().is_some_and(|(s, _)| s == " ") {
            line.pop();
        }
    }
    while lines.last().is_some_and(|l| l.is_empty()) && lines.len() > cursor.0 + 1 {
        lines.pop();
    }
    (lines, cursor)
}

/// `(logical line index, kind, exit code)` of every mark, in order.
fn logical_marks(g: &Grid) -> Vec<(usize, char, Option<i32>)> {
    let mut out = Vec::new();
    let mut line = 0;
    let mut buf = LineBuf::new();
    for abs in g.first_abs_line()..g.end_abs_line() {
        out.extend(
            g.marks_in(abs..abs + 1)
                .map(|(_, kind, exit)| (line, kind.letter(), exit)),
        );
        let wrapped = if abs < g.screen_top_abs() {
            assert!(g.scrollback().get_abs(abs, &mut buf));
            buf.wrapped
        } else {
            g.row((abs - g.screen_top_abs()) as usize).wrapped
        };
        if !wrapped {
            line += 1;
        }
    }
    out
}

type Want = (
    Vec<Vec<Item>>,
    (usize, usize),
    Vec<(usize, char, Option<i32>)>,
);

fn snapshot_of(g: &Grid) -> Want {
    let (lines, cursor) = logical_lines(g);
    (lines, cursor, logical_marks(g))
}

fn check(t: &Terminal, want: &Want, what: &str) {
    if let Err(e) = t.grid.check_invariants() {
        panic!("{what}: {e}");
    }
    let (lines, cursor) = logical_lines(&t.grid);
    assert_eq!(logical_marks(&t.grid), want.2, "{what}: marks");
    assert_eq!(lines.len(), want.0.len(), "{what}: logical line count");
    for (i, (a, b)) in lines.iter().zip(&want.0).enumerate() {
        assert_eq!(a, b, "{what}: logical line {i}");
    }
    assert_eq!(cursor, want.1, "{what}: cursor logical position");
    assert!(
        (0..t.grid.rows()).all(|r| t.grid.is_dirty(r)),
        "{what}: rows not dirty after the resize"
    );
}

fn random_size(rng: &mut Rng) -> (usize, usize) {
    let cols = match rng.below(6) {
        0 => 1,
        1 => 2,
        2 => 3 + rng.below(5),
        _ => 3 + rng.below(70),
    };
    (cols, 1 + rng.below(20))
}

/// Resizes through a random sequence of sizes (optionally stepping the lazy reflow in
/// between) and back to the start; the logical content never changes.
fn run_case(seed: u64, start: (usize, usize), pieces: usize, eager: Option<usize>) -> bool {
    run_case_with(seed, start, pieces, eager, false)
}

fn run_case_with(
    seed: u64,
    start: (usize, usize),
    pieces: usize,
    eager: Option<usize>,
    marks: bool,
) -> bool {
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut t = Terminal::new(start.0, start.1);
    t.grid.set_scrollback_limit(1_000_000);
    if let Some(n) = eager {
        t.grid.set_eager_reflow_rows(n);
    }
    // The content is fed in chunks so that wraps happen at different cursor states.
    let content = gen_content_with(&mut rng, pieces, marks);
    let mut rest = &content[..];
    while !rest.is_empty() {
        let n = (1 + rng.below(60)).min(rest.len());
        t.feed(&rest[..n]);
        rest = &rest[n..];
    }
    let want = snapshot_of(&t.grid);
    if marks {
        assert!(!want.2.is_empty(), "seed {seed}: no marks were generated");
    }
    let mut saw_pending = false;
    for step in 0..8 {
        let (c, r) = random_size(&mut rng);
        t.resize(c, r);
        saw_pending |= t.grid.reflow_pending_rows() > 0;
        check(&t, &want, &format!("seed {seed} step {step} -> {c}x{r}"));
        if eager.is_some() && rng.below(2) == 0 {
            let more = t.grid.reflow_step(1 + rng.below(40));
            check_pending(&t, more);
            t.grid.mark_all_dirty();
            check(
                &t,
                &want,
                &format!("seed {seed} step {step} after reflow_step"),
            );
        }
    }
    t.resize(start.0, start.1);
    check(&t, &want, &format!("seed {seed} back to {start:?}"));
    while t.grid.reflow_step(1 + rng.below(100)) {
        t.grid.mark_all_dirty();
        check(&t, &want, &format!("seed {seed} while finishing"));
    }
    assert_eq!(t.grid.reflow_pending_rows(), 0);
    saw_pending
}

fn check_pending(t: &Terminal, more: bool) {
    assert_eq!(more, t.grid.reflow_pending_rows() > 0);
}

#[test]
fn logical_content_survives_any_sequence_of_widths() {
    for seed in 1..=60 {
        let start = (3 + (seed as usize * 7) % 60, 3 + (seed as usize) % 15);
        run_case(seed, start, 150 + (seed as usize % 5) * 100, None);
    }
}

#[test]
fn logical_content_survives_with_the_lazy_reflow() {
    let mut lazy = false;
    for seed in 100..=140 {
        let start = (4 + (seed as usize * 5) % 50, 2 + (seed as usize) % 12);
        let eager = [0, 5, 20, 60][seed as usize % 4];
        lazy |= run_case(seed, start, 200 + (seed as usize % 4) * 150, Some(eager));
    }
    assert!(lazy, "no case left rows waiting for reflow_step");
}

#[test]
fn marks_survive_any_sequence_of_widths() {
    for seed in 300..=360 {
        let start = (3 + (seed as usize * 7) % 60, 3 + (seed as usize) % 15);
        run_case_with(seed, start, 150 + (seed as usize % 5) * 100, None, true);
    }
}

#[test]
fn marks_survive_with_the_lazy_reflow() {
    let mut lazy = false;
    for seed in 400..=440 {
        let start = (4 + (seed as usize * 5) % 50, 2 + (seed as usize) % 12);
        let eager = [0, 5, 20, 60][seed as usize % 4];
        lazy |= run_case_with(
            seed,
            start,
            200 + (seed as usize % 4) * 150,
            Some(eager),
            true,
        );
    }
    assert!(lazy, "no case left rows waiting for reflow_step");
}

#[test]
fn marks_survive_very_narrow_start_and_wide_end() {
    for seed in 500..=515 {
        run_case_with(seed, (1 + (seed as usize) % 2, 5), 120, None, true);
        run_case_with(seed + 100, (200, 4), 120, Some(10), true);
    }
}

#[test]
fn very_narrow_start_and_wide_end() {
    for seed in 200..=215 {
        run_case(seed, (1 + (seed as usize) % 2, 5), 120, None);
        run_case(seed + 100, (200, 4), 120, Some(10));
    }
}

#[test]
#[ignore]
fn bench_reflow_cost() {
    for lines in [10_000, 100_000] {
        let mut t = filled(lines);
        eprintln!(
            "{lines} lines: scrollback {} lines, {} bytes",
            t.grid.scrollback().len(),
            t.grid.scrollback().heap_bytes()
        );
        for (cols, rows) in [(79, 24), (78, 24), (120, 30), (40, 24), (80, 24)] {
            let start = Instant::now();
            t.resize(cols, rows);
            let eager = start.elapsed();
            let pending = t.grid.reflow_pending_rows();
            let start = Instant::now();
            let mut worst = std::time::Duration::ZERO;
            let mut steps = 0;
            loop {
                let one = Instant::now();
                let more = t.grid.reflow_step(4096);
                worst = worst.max(one.elapsed());
                steps += 1;
                if !more {
                    break;
                }
            }
            eprintln!(
                "  resize to {cols}x{rows}: {eager:?} eager; {pending} rows pending, {steps} steps of 4096 rows, worst {worst:?}, all done in {:?} (scrollback {} lines, {} bytes)",
                start.elapsed(),
                t.grid.scrollback().len(),
                t.grid.scrollback().heap_bytes()
            );
        }
    }
}

/// A terminal whose scrollback holds `lines` lines of 68 characters with styles.
fn filled(lines: usize) -> Terminal {
    let mut t = Terminal::new(80, 24);
    t.grid.set_scrollback_limit(lines);
    let mut data = Vec::new();
    for n in 0..lines + 24 {
        let color = 31 + n % 7;
        data.extend_from_slice(
            format!("\x1b[{color}m{n:06} the quick brown fox jumps over the lazy dog \x1b[0m0123456789 abcdef\r\n")
                .as_bytes(),
        );
        if data.len() > 1 << 20 {
            t.feed(&data);
            data.clear();
        }
    }
    t.feed(&data);
    t
}
