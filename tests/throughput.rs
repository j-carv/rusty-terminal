//! Manual throughput benchmarks of the pure core (parser + grid + scrollback).
//!
//! Run with `cargo test --release --test throughput -- --ignored --nocapture`.
//! Every workload is generated up front (fixed-seed RNG, no crates), fed to a 120x30
//! terminal with a 10k-line scrollback in 64 KiB chunks, and timed; the best of several
//! runs is reported, since other processes make single runs noisy. Set `THROUGHPUT_MB`
//! to change the size of workloads (a)-(d) (default 16 MiB) and `THROUGHPUT_FEED_MB` for
//! the long feed (e) (default 100 MiB).

use std::time::{Duration, Instant};

use rterm::core::vt::Terminal;

const COLS: usize = 120;
const ROWS: usize = 30;
const CHUNK: usize = 64 * 1024;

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
}

/// Runs per workload (best is kept); `THROUGHPUT_RUNS` overrides it.
fn runs() -> usize {
    std::env::var("THROUGHPUT_RUNS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(5)
}

fn env_mb(name: &str, default: usize) -> usize {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
        << 20
}

const WORDS: [&str; 16] = [
    "the",
    "quick",
    "terminal",
    "scroll",
    "buffer",
    "render",
    "fn",
    "let",
    "error:",
    "warning",
    "src/core/grid.rs",
    "0x7ffd1234",
    "cargo",
    "build",
    "finished",
    "release",
];

/// Lines of 80-120 printable ASCII characters ending in `\r\n`, until `size` bytes.
fn ascii_lines(size: usize) -> Vec<u8> {
    let mut rng = Rng(0x1234_5678_9ABC_DEF1);
    let mut out = Vec::with_capacity(size + 256);
    while out.len() < size {
        let target = 80 + rng.below(41);
        let start = out.len();
        while out.len() - start < target {
            out.extend_from_slice(WORDS[rng.below(WORDS.len())].as_bytes());
            out.push(b' ');
        }
        out.truncate(start + target);
        out.extend_from_slice(b"\r\n");
    }
    out
}

/// `ls --color` / compiler-diagnostics style: short coloured runs, resets, 256 and
/// truecolor, bold and underline.
fn sgr_heavy(size: usize) -> Vec<u8> {
    let mut rng = Rng(0x0BAD_CAFE_1357_9BDF);
    let mut out = Vec::with_capacity(size + 256);
    while out.len() < size {
        let mut width = 0;
        while width < 100 {
            match rng.below(6) {
                0 => out.extend_from_slice(format!("\x1b[3{}m", rng.below(8)).as_bytes()),
                1 => out.extend_from_slice(format!("\x1b[1;3{}m", rng.below(8)).as_bytes()),
                2 => out.extend_from_slice(format!("\x1b[38;5;{}m", rng.below(256)).as_bytes()),
                3 => {
                    // A theme-sized palette: real truecolor output reuses few colours.
                    let c = rng.below(24) as u32 * 10;
                    out.extend_from_slice(
                        format!("\x1b[38;2;{};{};{}m", c, 255 - c, c / 2 + 20).as_bytes(),
                    );
                }
                4 => out.extend_from_slice(b"\x1b[4m"),
                _ => out.extend_from_slice(b"\x1b[0m"),
            }
            let w = WORDS[rng.below(WORDS.len())];
            out.extend_from_slice(w.as_bytes());
            out.push(b' ');
            width += w.len() + 1;
        }
        out.extend_from_slice(b"\x1b[0m\r\n");
    }
    out
}

/// Accented Latin, CJK and emoji mixed with a little ASCII.
fn unicode_text(size: usize) -> Vec<u8> {
    let latin = "ação coração você está não é verdade über straße naïve café ";
    let cjk = "日本語のテキスト中文字符測試한국어텍스트";
    let emoji = "😀🚀🎉👍🌍";
    let mut rng = Rng(0x7777_AAAA_5555_3333);
    let mut out = Vec::with_capacity(size + 256);
    while out.len() < size {
        let mut width = 0;
        while width < 100 {
            let (s, w) = match rng.below(4) {
                0 | 1 => (latin, latin.chars().count()),
                2 => (cjk, cjk.chars().count() * 2),
                _ => (emoji, emoji.chars().count() * 2),
            };
            out.extend_from_slice(s.as_bytes());
            width += w;
        }
        out.extend_from_slice(b"\r\n");
    }
    out
}

/// htop/btop style repaint: home, then per row a CUP, a coloured text run and EL.
fn tui_redraw(size: usize) -> Vec<u8> {
    let mut rng = Rng(0x5151_5151_A5A5_A5A5);
    let mut out = Vec::with_capacity(size + 4096);
    while out.len() < size {
        out.extend_from_slice(b"\x1b[H");
        for row in 1..=ROWS {
            out.extend_from_slice(format!("\x1b[{row};1H").as_bytes());
            for col in 0..6 {
                out.extend_from_slice(
                    format!("\x1b[{};{}H\x1b[3{}m", row, col * 20 + 1, rng.below(8)).as_bytes(),
                );
                let n = 4 + rng.below(12);
                for _ in 0..n {
                    out.push(b'0' + rng.below(10) as u8);
                }
            }
            out.extend_from_slice(b"\x1b[0m\x1b[K");
        }
    }
    out
}

/// Feeds `data` in `CHUNK` pieces, `total` bytes overall (cycling over `data`), and
/// returns the elapsed time.
fn feed_all(term: &mut Terminal, data: &[u8], total: usize) -> Duration {
    let start = Instant::now();
    let mut fed = 0;
    let mut pos = 0;
    while fed < total {
        let n = CHUNK.min(data.len() - pos).min(total - fed);
        term.feed(&data[pos..pos + n]);
        fed += n;
        pos += n;
        if pos == data.len() {
            pos = 0;
        }
    }
    start.elapsed()
}

fn best_of(data: &[u8], total: usize) -> Duration {
    (0..runs())
        .map(|_| {
            let mut term = Terminal::new(COLS, ROWS);
            feed_all(&mut term, data, total)
        })
        .min()
        .unwrap()
}

fn report(name: &str, bytes: usize, d: Duration) {
    let secs = d.as_secs_f64();
    println!(
        "{name:<34} {:>9.1} MB/s {:>8.2} ns/byte {:>9.1} ms",
        bytes as f64 / secs / 1e6,
        secs * 1e9 / bytes as f64,
        secs * 1e3
    );
}

/// `THROUGHPUT_ONLY=a` (a letter from a to d) restricts the run to one workload.
fn run_workload(name: &str, data: impl FnOnce() -> Vec<u8>) {
    if let Ok(only) = std::env::var("THROUGHPUT_ONLY") {
        if !name.starts_with(&only) {
            return;
        }
    }
    let data = data();
    let d = best_of(&data, data.len());
    report(name, data.len(), d);
}

#[test]
#[ignore]
fn throughput_workloads() {
    let size = env_mb("THROUGHPUT_MB", 16);
    println!();
    run_workload("a) plain ASCII + CRLF scroll", || ascii_lines(size));
    run_workload("b) SGR-heavy colour", || sgr_heavy(size));
    run_workload("c) Unicode (latin/CJK/emoji)", || unicode_text(size));
    run_workload("d) TUI redraw (CUP + text)", || tui_redraw(size));
}

#[test]
#[ignore]
fn feed_100mb_plain_text() {
    let total = env_mb("THROUGHPUT_FEED_MB", 100);
    let data = ascii_lines(4 << 20);
    let d = (0..3)
        .map(|_| {
            let mut term = Terminal::new(COLS, ROWS);
            feed_all(&mut term, &data, total)
        })
        .min()
        .unwrap();
    report("e) plain text feed (64 KiB chunks)", total, d);
    println!(
        "   total time for {} MiB: {:.3} s",
        total >> 20,
        d.as_secs_f64()
    );
}

/// What the window does per message besides `feed`: walk the dirty rows and clear them.
#[test]
#[ignore]
fn dirty_tracking_cost() {
    let mut term = Terminal::new(COLS, ROWS);
    let line = ascii_lines(4096);
    term.feed(&line);
    let iters = 2_000_000usize;
    let mut best = Duration::MAX;
    for _ in 0..runs() {
        let start = Instant::now();
        let mut seen = 0usize;
        for i in 0..iters {
            // A message that touched a few rows.
            term.grid.mark_dirty(i % ROWS);
            term.grid.mark_dirty((i + 7) % ROWS);
            seen += term.grid.dirty_rows().count();
            term.grid.clear_dirty();
        }
        assert!(seen >= iters);
        best = best.min(start.elapsed());
    }
    println!(
        "\ndirty_rows()+clear_dirty() (2 rows dirty): {:.1} ns/message",
        best.as_secs_f64() * 1e9 / iters as f64
    );
    let mut best = Duration::MAX;
    for _ in 0..runs() {
        let start = Instant::now();
        let mut seen = 0usize;
        for _ in 0..iters {
            term.grid.mark_all_dirty();
            seen += term.grid.dirty_rows().count();
            term.grid.clear_dirty();
        }
        assert_eq!(seen, iters * ROWS);
        best = best.min(start.elapsed());
    }
    println!(
        "mark_all_dirty+dirty_rows+clear_dirty (30 rows): {:.1} ns/message",
        best.as_secs_f64() * 1e9 / iters as f64
    );
}
