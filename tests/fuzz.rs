//! Homemade fuzzing of the VT parser and grid (no crates): fixed-seed xorshift streams biased
//! towards escape sequences and UTF-8, with random resizes. Nothing may panic, and after every
//! chunk the grid invariants must hold (cursor inside the grid, consistent wide characters, ...).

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

const FINALS: &[u8] = b"@ABCDEFGHIJKLMPSTXZ`abcdefghilmnpqrstu";
const INTERMEDIATES: &[u8] = b"?>!= $\"'#";
const TEXTS: &[&str] = &[
    "e\u{301}",
    "\u{4e2d}\u{6587}",
    "\u{1F600}",
    "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}",
    "\u{e9}",
    "\u{FE0F}",
    "\u{200B}",
    "\u{1F1E6}\u{1F1E7}",
    "\u{10FFFF}",
    "\u{85}",
    "\u{9b}",
    "plain text ",
    "WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW",
];

fn push_params(rng: &mut Rng, out: &mut Vec<u8>) {
    for i in 0..rng.below(6) {
        if i > 0 {
            out.push(*rng.pick(b";;;:"));
        }
        match rng.below(8) {
            0 => {}
            1 => out.extend_from_slice(b"99999999999"),
            2 => out.extend_from_slice(b"65535"),
            _ => out.extend_from_slice(rng.below(300).to_string().as_bytes()),
        }
    }
}

fn gen_csi(rng: &mut Rng, out: &mut Vec<u8>) {
    out.extend_from_slice(b"\x1b[");
    if rng.below(4) == 0 {
        out.push(*rng.pick(INTERMEDIATES));
    }
    push_params(rng, out);
    if rng.below(6) == 0 {
        out.push(*rng.pick(INTERMEDIATES));
    }
    // Mostly real final bytes, sometimes any byte (which may abort the sequence).
    if rng.below(8) == 0 {
        out.push(rng.next() as u8);
    } else {
        out.push(*rng.pick(FINALS));
    }
}

fn gen_osc(rng: &mut Rng, out: &mut Vec<u8>) {
    out.extend_from_slice(b"\x1b]");
    out.extend_from_slice(
        rng.pick(&["0", "2", "8", "52", "4", "10", "999", ""])
            .as_bytes(),
    );
    out.push(b';');
    for _ in 0..rng.below(30) {
        out.push(*rng.pick(b"abc;=:/?\xc3\xa9 "));
    }
    match rng.below(4) {
        0 => out.push(0x07),
        1 => out.extend_from_slice(b"\x1b\\"),
        2 => out.push(0x18),
        _ => {}
    }
}

fn gen_token(rng: &mut Rng, out: &mut Vec<u8>) {
    match rng.below(100) {
        0..=24 => out.push(0x20 + rng.below(0x5F) as u8),
        25..=54 => gen_csi(rng, out),
        55..=62 => gen_osc(rng, out),
        63..=68 => {
            out.extend_from_slice(rng.pick(&[&b"\x1bP1$r"[..], b"\x1b_Gx", b"\x1b^", b"\x1bXs"]))
        }
        69..=74 => {
            out.push(0x1B);
            out.push(rng.next() as u8);
        }
        75..=84 => out.extend_from_slice(rng.pick(TEXTS).as_bytes()),
        85..=92 => out.push(*rng.pick(b"\n\r\t\x08\x07\x0e\x0f\x0b\x0c\x18\x1a\x00\x7f")),
        _ => out.push(rng.next() as u8),
    }
}

fn gen_stream(rng: &mut Rng, tokens: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(tokens * 4);
    for _ in 0..tokens {
        gen_token(rng, &mut out);
    }
    out
}

fn check(term: &Terminal, what: &str) {
    if let Err(e) = term.grid.check_invariants() {
        panic!("{what}: {e}");
    }
    let c = term.grid.cursor();
    assert!(
        c.row < term.grid.rows() && c.col < term.grid.cols(),
        "{what}: cursor outside"
    );
}

fn run_seed(seed: u64, cols: usize, rows: usize, tokens: usize, resizes: bool) {
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut term = Terminal::new(cols, rows);
    term.grid.set_scrollback_limit(64);
    if resizes {
        // Few eager rows, so that the lazy part of the reflow is exercised too.
        term.grid.set_eager_reflow_rows(6);
    }
    let mut fed = 0usize;
    while fed < tokens {
        let n = 1 + rng.below(200);
        let chunk = gen_stream(&mut rng, n);
        term.feed(&chunk);
        fed += n;
        term.grid.pending_responses.clear();
        term.grid.clipboard_requests.clear();
        if resizes && rng.below(4) == 0 {
            let (c, r) = match rng.below(5) {
                0 => (1, 1),
                1 => (rng.below(6) + 1, rng.below(6) + 1),
                2 => (200, 60),
                _ => (rng.below(100) + 1, rng.below(40) + 1),
            };
            term.resize(c, r);
            assert!(
                (0..term.grid.rows()).all(|row| term.grid.is_dirty(row)),
                "seed {seed}: rows not dirty after a resize"
            );
        }
        if resizes && rng.below(3) == 0 {
            term.grid.reflow_step(1 + rng.below(30));
        }
        check(&term, &format!("seed {seed} after {fed} tokens"));
    }
}

#[test]
fn fuzz_default_size() {
    for seed in 1..=4 {
        run_seed(seed, 80, 24, 60_000, false);
    }
}

#[test]
fn fuzz_tiny_grids() {
    for (seed, (c, r)) in [(1, 1), (2, 1), (1, 2), (2, 2), (3, 3), (5, 2)]
        .into_iter()
        .enumerate()
    {
        run_seed(100 + seed as u64, c, r, 30_000, false);
    }
}

#[test]
fn fuzz_with_resizes() {
    for seed in 1..=6 {
        run_seed(200 + seed, 40, 12, 40_000, true);
    }
}

#[test]
fn fuzz_chunking_does_not_change_the_result() {
    for seed in 1..=6u64 {
        let mut rng = Rng(seed * 77 + 5);
        let stream = gen_stream(&mut rng, 20_000);
        let mut whole = Terminal::new(30, 10);
        whole.feed(&stream);
        let mut split = Terminal::new(30, 10);
        let mut rest = &stream[..];
        while !rest.is_empty() {
            let n = (1 + rng.below(40)).min(rest.len());
            split.feed(&rest[..n]);
            rest = &rest[n..];
        }
        assert_eq!(whole.grid.snapshot(), split.grid.snapshot(), "seed {seed}");
        check(&whole, "whole");
    }
}

#[test]
fn big_numbers_and_floods_stay_bounded() {
    let mut term = Terminal::new(80, 24);
    term.grid.set_scrollback_limit(10);
    let mut input = Vec::new();
    for _ in 0..200 {
        input.extend_from_slice(b"\x1b[99999999;99999999H\x1b[99999999b\x1b[99999999L\x1b[99999999@\x1b[99999999S\x1b[99999999T");
        input.extend_from_slice(
            b"\x1b[99999999P\x1b[99999999X\x1b[99999999I\x1b[99999999Z\x1b[99999999;99999999r",
        );
    }
    term.feed(&input);
    check(&term, "floods");
    assert!(term.grid.scrollback().len() <= 10);
}
