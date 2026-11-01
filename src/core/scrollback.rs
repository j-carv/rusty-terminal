//! Lines that scrolled off the top of the main screen.
//!
//! M2 keeps a plain `VecDeque<Row>` with a line limit; rows are stored with their
//! trailing default blanks trimmed. Compact storage (M6) replaces the internals
//! but keeps this interface.

use std::collections::VecDeque;

use crate::core::grid::Row;

#[derive(Clone, Debug)]
pub struct Scrollback {
    lines: VecDeque<Row>,
    limit: usize,
}

impl Scrollback {
    pub fn new(limit: usize) -> Self {
        Scrollback {
            lines: VecDeque::new(),
            limit,
        }
    }

    pub fn limit(&self) -> usize {
        self.limit
    }

    /// Changes the line limit, dropping the oldest lines if needed.
    pub fn set_limit(&mut self, limit: usize) {
        self.limit = limit;
        self.trim();
    }

    pub fn len(&self) -> usize {
        self.lines.len()
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// Line `i` counted from the oldest one.
    pub fn get(&self, i: usize) -> Option<&Row> {
        self.lines.get(i)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Row> {
        self.lines.iter()
    }

    pub(crate) fn iter_mut(&mut self) -> impl Iterator<Item = &mut Row> {
        self.lines.iter_mut()
    }

    pub fn clear(&mut self) {
        self.lines.clear();
    }

    /// Stores a line that just left the screen.
    pub fn push(&mut self, mut row: Row) {
        if self.limit == 0 {
            return;
        }
        while row.cells.last().is_some_and(|c| c.is_default_blank()) {
            row.cells.pop();
        }
        row.cells.shrink_to_fit();
        self.lines.push_back(row);
        self.trim();
    }

    fn trim(&mut self) {
        while self.lines.len() > self.limit {
            self.lines.pop_front();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::grid::Cell;

    fn row(text: &str) -> Row {
        let mut cells: Vec<Cell> = text.chars().map(|c| Cell::new(c, 0)).collect();
        cells.extend([Cell::blank(0); 3]);
        Row {
            cells,
            wrapped: false,
        }
    }

    #[test]
    fn limit_drops_oldest_and_trims_blanks() {
        let mut sb = Scrollback::new(2);
        sb.push(row("a"));
        sb.push(row("b"));
        sb.push(row("c"));
        assert_eq!(sb.len(), 2);
        assert_eq!(sb.get(0).unwrap().cells[0], Cell::new('b', 0));
        assert_eq!(sb.get(1).unwrap().cells.len(), 1);
        sb.set_limit(1);
        assert_eq!(sb.len(), 1);
        sb.set_limit(0);
        sb.push(row("d"));
        assert!(sb.is_empty());
    }
}
