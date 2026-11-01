//! VT/ANSI escape sequence processing: the parser, and the handler that applies it to a grid.

pub mod handler;
pub(crate) mod kitty;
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
