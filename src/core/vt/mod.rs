//! VT/ANSI escape sequence processing: the parser, and the handler that applies it to a grid.

mod cwd;
pub(crate) use cwd::parse_file_url;
mod graphics;
pub mod handler;
pub(crate) mod kitty;
mod osc;
pub mod parser;

use crate::core::grid::Grid;
use parser::Parser;

/// A parser plus the grid it drives: the pure core of one terminal session.
/// The platform layer feeds PTY output to [`Terminal::feed`], writes
/// `grid.pending_responses` back to the PTY and renders the dirty rows of `grid`.
pub struct Terminal {
    pub parser: Parser,
    pub grid: Grid,
}

impl Terminal {
    pub fn new(cols: usize, rows: usize) -> Terminal {
        Terminal {
            parser: Parser::new(),
            grid: Grid::new(cols, rows),
        }
    }

    /// Processes PTY output; chunks may end anywhere, even inside an escape sequence.
    pub fn feed(&mut self, bytes: &[u8]) {
        self.parser.advance(bytes, &mut self.grid);
    }

    pub fn resize(&mut self, cols: usize, rows: usize) {
        self.grid.resize(cols, rows);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::vt::parser::{Params, Perform};

    /// Delegates to the grid but keeps the default `print_ascii` (one `print` per byte).
    struct PerChar<'a>(&'a mut Grid);

    impl Perform for PerChar<'_> {
        fn print(&mut self, c: char) {
            self.0.print(c);
        }
        fn execute(&mut self, byte: u8) {
            self.0.execute(byte);
        }
        fn csi_dispatch(&mut self, params: &Params, intermediates: &[u8], action: u8) {
            self.0.csi_dispatch(params, intermediates, action);
        }
        fn esc_dispatch(&mut self, intermediates: &[u8], byte: u8) {
            self.0.esc_dispatch(intermediates, byte);
        }
        fn osc_dispatch(&mut self, params: &[&[u8]], bell_terminated: bool) {
            self.0.osc_dispatch(params, bell_terminated);
        }
    }

    fn snapshot(g: &Grid) -> Vec<(char, u32, u32)> {
        let mut out = Vec::new();
        for r in 0..g.rows() {
            for c in 0..g.cols() {
                let cell = g.cell(r, c);
                out.push((
                    char::from_u32(cell.payload()).unwrap_or('?'),
                    cell.ch >> 21,
                    cell.style,
                ));
            }
            out.push(('\n', u32::from(g.row(r).wrapped), 0));
        }
        let cur = g.cursor();
        out.push((
            '@',
            (cur.row * 1000 + cur.col) as u32,
            u32::from(cur.pending_wrap),
        ));
        out.push((
            '#',
            g.scrollback().len() as u32,
            g.last_char.map_or(0, |c| c as u32),
        ));
        out
    }

    /// The ASCII run fast path must leave exactly the state per-byte printing leaves, also
    /// next to wide characters, clusters, wrapping, insert mode and line drawing.
    #[test]
    fn ascii_run_fast_path_matches_per_char_printing() {
        let pieces: [&str; 27] = [
            "hello world ",
            "x",
            "0123456789abcdefghij",
            "\r\n",
            "\r",
            "\x1b[1;31m",
            "\x1b[0m",
            "\u{4e2d}\u{6587}",
            "\u{1F600}",
            "e\u{301}",
            "\u{1F468}\u{200D}",
            "\x1b[4h",
            "\x1b[4l",
            "\x1b[?7l",
            "\x1b[?7h",
            "\x1b(0",
            "\x1b(B",
            "\x1b[3;7H",
            "\x1b[1;2H",
            "\x1b[2K",
            "\x08",
            "\x1b[@",
            "ab",
            "abc",
            "\x1b[1;3H",
            "\x1b[2;4H",
            "\x1b[1;1H",
        ];
        let mut rng = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = move || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };
        for case in 0..3000 {
            let mut input = String::new();
            for _ in 0..(next() % 40 + 1) {
                input.push_str(pieces[(next() % pieces.len() as u64) as usize]);
            }
            let cols = (next() % 12 + 1) as usize;
            let mut fast = Terminal::new(cols, 4);
            fast.feed(input.as_bytes());
            let mut slow = Terminal::new(cols, 4);
            let mut parser = Parser::new();
            parser.advance(input.as_bytes(), &mut PerChar(&mut slow.grid));
            assert_eq!(
                snapshot(&fast.grid),
                snapshot(&slow.grid),
                "case {case}: {input:?} on {cols} columns"
            );
            fast.grid.check_invariants().unwrap();
        }
    }
}
