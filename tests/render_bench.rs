//! GDI render throughput (Windows only; under Wine it needs no display for the DIB scenes, and a
//! display for the window-surface ones). Not part of the gate: run it by hand or through
//! `scripts/bench.sh`:
//!
//! `CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUNNER=wine cargo test --release --target
//! x86_64-pc-windows-gnu --test render_bench -- --ignored --nocapture --test-threads=1`
//!
//! Each scene is drawn as a full repaint (`draw_all`) for at least `RENDER_BENCH_MS` (1000 by
//! default) after a warm-up, and the line says the milliseconds per frame and the frames per
//! second, plus an FNV-1a hash of the pixels (the optimisations of the paint path must leave it
//! unchanged: compare the hashes before and after). `RENDER_BENCH_SCENES` limits the scenes.
#![cfg(windows)]

use rterm::core::config::Config;
use rterm::core::selection::Selection;
use rterm::core::vt::Terminal;
use rterm::platform::render::{CursorView, Renderer, Surface};
use std::time::{Duration, Instant};

/// A deterministic xorshift, so every run draws the same screen.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

/// Plain text, one style: what `type` leaves on the screen.
fn ascii(cols: usize, rows: usize) -> String {
    let mut s = String::new();
    for r in 0..rows {
        for c in 0..cols {
            s.push((b'a' + ((r * 7 + c) % 26) as u8) as char);
        }
        if r + 1 < rows {
            s.push_str("\r\n");
        }
    }
    s
}

/// A full-screen TUI: panels with a palette of a few dozen styles, runs of 6 to 20 cells.
fn tui(cols: usize, rows: usize) -> String {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut s = String::from("\x1b[2J");
    for r in 0..rows {
        s.push_str(&format!("\x1b[{};1H", r + 1));
        let mut c = 0;
        while c < cols {
            let run = (6 + (rng.next() % 15) as usize).min(cols - c);
            let kind = rng.next() % 6;
            let (fr, fg, fb) = (
                (rng.next() % 6) * 40 + 15,
                (rng.next() % 6) * 40 + 15,
                (rng.next() % 6) * 40 + 15,
            );
            match kind {
                0 => s.push_str(&format!("\x1b[0;38;2;{fr};{fg};{fb}m")),
                1 => s.push_str(&format!("\x1b[0;1;38;5;{}m", 16 + rng.next() % 216)),
                2 => s.push_str(&format!("\x1b[0;48;2;{fb};{fr};{fg}m")),
                3 => s.push_str(&format!("\x1b[0;7;38;2;{fr};{fg};{fb}m")),
                4 => s.push_str(&format!("\x1b[0;4;3{}m", rng.next() % 8)),
                _ => s.push_str("\x1b[0m"),
            }
            for _ in 0..run {
                let ch = (b'!' + (rng.next() % 90) as u8) as char;
                s.push(ch);
            }
            c += run;
        }
    }
    s.push_str("\x1b[0m");
    s
}

/// Worst case for run batching: every cell has a style of its own.
fn confetti(cols: usize, rows: usize) -> String {
    let mut rng = Rng(0xD1B5_4A32_D192_ED03);
    let mut s = String::from("\x1b[2J");
    for r in 0..rows {
        s.push_str(&format!("\x1b[{};1H", r + 1));
        for _ in 0..cols {
            s.push_str(&format!(
                "\x1b[38;5;{};48;5;{}m{}",
                16 + rng.next() % 216,
                16 + rng.next() % 216,
                (b'A' + (rng.next() % 26) as u8) as char
            ));
        }
    }
    s.push_str("\x1b[0m");
    s
}

fn fnv(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &b in bytes {
        h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
    }
    h
}

fn budget() -> Duration {
    let ms = std::env::var("RENDER_BENCH_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1000);
    Duration::from_millis(ms)
}

fn wanted(name: &str) -> bool {
    std::env::var("RENDER_BENCH_SCENES").is_ok_and(|v| v.split(',').any(|s| s == name))
        || std::env::var_os("RENDER_BENCH_SCENES").is_none()
}

fn bench(name: &str, cols: usize, rows: usize, text: &str, dpi: u32) {
    if !wanted(name) {
        return;
    }
    let config = Config::default();
    let mut r = Renderer::new(&config, dpi, Surface::Dib);
    let (w, h) = r.client_size_for(cols, rows);
    r.resize(w, h);
    let mut term = Terminal::new(cols, rows);
    term.feed(text.as_bytes());
    let cursor = Some(CursorView {
        row: 3,
        col: 5,
        shape: term.grid.modes.cursor_shape,
        focused: true,
    });
    let sel = Selection::new();
    // Warm-up: glyph caches, fonts, the allocator.
    for _ in 0..5 {
        r.draw_rows(&term.grid, 0..rows, cursor, &sel);
    }
    let hash = fnv(r.pixels().expect("dib pixels"));
    let started = Instant::now();
    let mut frames = 0u32;
    while started.elapsed() < budget() {
        r.draw_rows(&term.grid, 0..rows, cursor, &sel);
        frames += 1;
    }
    let secs = started.elapsed().as_secs_f64();
    // One dirty row (a prompt line being typed on).
    let row_started = Instant::now();
    let mut row_frames = 0u32;
    while row_started.elapsed() < budget() / 4 {
        r.draw_rows(&term.grid, 3..4, cursor, &sel);
        row_frames += 1;
    }
    let row_us = row_started.elapsed().as_secs_f64() * 1e6 / f64::from(row_frames);
    println!(
        "render {name} {cols}x{rows} {w}x{h}px dpi={dpi}: {:.3} ms/frame {:.0} fps; one row {:.1} us; hash={hash:016x}",
        secs * 1000.0 / f64::from(frames),
        f64::from(frames) / secs,
        row_us,
    );
}

#[test]
#[ignore = "benchmark: run by hand or with scripts/bench.sh"]
fn full_repaint_throughput() {
    bench("ascii-120x30", 120, 30, &ascii(120, 30), 96);
    bench("tui-120x30", 120, 30, &tui(120, 30), 96);
    bench("tui-240x65", 240, 65, &tui(240, 65), 96);
    bench("confetti-120x30", 120, 30, &confetti(120, 30), 96);
    bench("tui-120x30-dpi144", 120, 30, &tui(120, 30), 144);
}
