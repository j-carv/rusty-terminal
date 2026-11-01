//! Plain-text search over the scrollback and the live screen.
//!
//! Positions use *absolute line numbers* (see `scrollback.rs`): they stay valid while new
//! lines arrive and old ones are dropped; a line that was dropped simply stops being
//! found. Rows joined by a soft wrap form one logical line, so a query can match text
//! that broke across rows (and across the scrollback/screen boundary). Wide characters
//! count once in the text; the reported columns are cell columns.
//!
//! `Match::end` is the **last cell covered** (inclusive; for a wide character it is the
//! spacer cell). To step through matches pass `Pos { line, col: start.col + 1 }` to
//! [`Searcher::find_next`], or the match start itself to [`Searcher::find_prev`].
//!
//! Known limits: logical lines longer than `MAX_JOIN_ROWS` rows are searched in chunks;
//! a wide character pushed to the next row by the right edge leaves a blank cell that the
//! query sees as a space.

use crate::core::grid::{Cell, Grid};
use crate::core::scrollback::LineBuf;

/// Most rows joined into one logical line.
const MAX_JOIN_ROWS: usize = 512;

/// A cell position in absolute coordinates. Ordered by line, then column.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Pos {
    pub line: u64,
    pub col: usize,
}

/// A match; both ends are inclusive cell positions.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Match {
    pub start: Pos,
    pub end: Pos,
}

/// Row `abs` of the scrollback-plus-screen sequence, and whether it is soft-wrapped.
pub(crate) fn line<'a>(
    grid: &'a Grid,
    buf: &'a mut LineBuf,
    abs: u64,
) -> Option<(&'a [Cell], bool)> {
    if abs < grid.first_abs_line() || abs >= grid.end_abs_line() {
        return None;
    }
    if abs < grid.screen_top_abs() {
        return grid
            .scrollback()
            .get_abs(abs, buf)
            .then_some((&buf.cells[..], buf.wrapped));
    }
    let row = grid.row((abs - grid.screen_top_abs()) as usize);
    Some((&row.cells, row.wrapped))
}

/// A query plus the scratch buffers of a search; reuse it for successive next/prev calls.
pub struct Searcher {
    query: Vec<char>,
    case_sensitive: bool,
    buf: LineBuf,
    text: String,
    // The logical line being examined.
    cells: Vec<Cell>,
    /// `(first cell index, absolute line)` of each row of the logical line.
    rows: Vec<(usize, u64)>,
    chars: Vec<char>,
    cell_of: Vec<u32>,
}

impl Searcher {
    /// Case-insensitive matching lowercases both sides (full Unicode lowercase mapping).
    pub fn new(query: &str, case_sensitive: bool) -> Searcher {
        let mut q = Vec::new();
        for c in query.chars() {
            fold(c, case_sensitive, &mut |f| q.push(f));
        }
        Searcher {
            query: q,
            case_sensitive,
            buf: LineBuf::new(),
            text: String::new(),
            cells: Vec::new(),
            rows: Vec::new(),
            chars: Vec::new(),
            cell_of: Vec::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.query.is_empty()
    }

    /// First match whose start is at or after `from`.
    pub fn find_next(&mut self, grid: &Grid, from: Pos) -> Option<Match> {
        if self.query.is_empty() {
            return None;
        }
        let from = from.max(Pos {
            line: grid.first_abs_line(),
            col: 0,
        });
        let end = grid.end_abs_line();
        if from.line >= end {
            return None;
        }
        let mut a = self.logical_start(grid, from.line);
        while a < end {
            a = self.load(grid, a);
            let lo = self.char_bound(from);
            let last = self.chars.len().saturating_sub(self.query.len() - 1);
            if let Some(s) = (lo..last).find(|&s| self.matches_at(s)) {
                return Some(self.make_match(s));
            }
        }
        None
    }

    /// Like [`find_next`](Self::find_next) but wraps to the oldest line when nothing follows `from`.
    pub fn find_next_wrap(&mut self, grid: &Grid, from: Pos) -> Option<Match> {
        self.find_next(grid, from).or_else(|| {
            let start = Pos {
                line: grid.first_abs_line(),
                col: 0,
            };
            self.find_next(grid, start)
        })
    }

    /// Last match whose start is strictly before `before`.
    pub fn find_prev(&mut self, grid: &Grid, before: Pos) -> Option<Match> {
        if self.query.is_empty() {
            return None;
        }
        let first = grid.first_abs_line();
        let end = grid.end_abs_line();
        let before = if before.line >= end {
            Pos { line: end, col: 0 }
        } else {
            before
        };
        if before.line < first || (before.line == first && before.col == 0) {
            return None;
        }
        let mut a = self.logical_start(grid, before.line.min(end - 1));
        loop {
            self.load(grid, a);
            let hi = self.char_bound(before);
            let last = self.chars.len().saturating_sub(self.query.len() - 1);
            if let Some(s) = (0..hi.min(last)).rev().find(|&s| self.matches_at(s)) {
                return Some(self.make_match(s));
            }
            if a <= first {
                return None;
            }
            a = self.logical_start(grid, a - 1);
        }
    }

    /// Like [`find_prev`](Self::find_prev) but wraps to the newest line.
    pub fn find_prev_wrap(&mut self, grid: &Grid, before: Pos) -> Option<Match> {
        self.find_prev(grid, before).or_else(|| {
            let end = Pos {
                line: grid.end_abs_line(),
                col: 0,
            };
            self.find_prev(grid, end)
        })
    }

    /// Appends every match starting on lines `first..=last` (for highlighting a viewport).
    pub fn find_in_lines(&mut self, grid: &Grid, first: u64, last: u64, out: &mut Vec<Match>) {
        if self.query.is_empty() {
            return;
        }
        let first = first.max(grid.first_abs_line());
        let last = last.min(grid.end_abs_line().saturating_sub(1));
        if first > last {
            return;
        }
        let mut a = self.logical_start(grid, first);
        while a <= last && a < grid.end_abs_line() {
            a = self.load(grid, a);
            let n = self.chars.len().saturating_sub(self.query.len() - 1);
            for s in 0..n {
                if self.matches_at(s) {
                    let m = self.make_match(s);
                    if m.start.line >= first && m.start.line <= last {
                        out.push(m);
                    }
                }
            }
        }
    }

    /// First row of the logical line that contains row `abs`.
    fn logical_start(&mut self, grid: &Grid, mut abs: u64) -> u64 {
        let first = grid.first_abs_line();
        let mut n = 0;
        while abs > first && n < MAX_JOIN_ROWS {
            match line(grid, &mut self.buf, abs - 1) {
                Some((_, true)) => abs -= 1,
                _ => break,
            }
            n += 1;
        }
        abs
    }

    /// Loads the logical line starting at row `start`; returns the row after it.
    fn load(&mut self, grid: &Grid, start: u64) -> u64 {
        self.cells.clear();
        self.rows.clear();
        self.chars.clear();
        self.cell_of.clear();
        let mut a = start;
        while let Some((cells, wrapped)) = line(grid, &mut self.buf, a) {
            self.rows.push((self.cells.len(), a));
            self.cells.extend_from_slice(cells);
            a += 1;
            if !wrapped || self.rows.len() >= MAX_JOIN_ROWS {
                break;
            }
        }
        for (i, &cell) in self.cells.iter().enumerate() {
            if cell.is_spacer() {
                continue;
            }
            self.text.clear();
            grid.push_cell_text(cell, &mut self.text);
            for c in self.text.chars() {
                let (chars, cell_of) = (&mut self.chars, &mut self.cell_of);
                fold(c, self.case_sensitive, &mut |f| {
                    chars.push(f);
                    cell_of.push(i as u32);
                });
            }
        }
        a
    }

    /// Number of characters of the loaded line that sit in cells before position `p`.
    fn char_bound(&self, p: Pos) -> usize {
        let cell = match self.rows.iter().position(|&(_, l)| l == p.line) {
            Some(k) => {
                let end = self.rows.get(k + 1).map_or(self.cells.len(), |r| r.0);
                (self.rows[k].0 + p.col).min(end)
            }
            None if self.rows.first().is_some_and(|r| p.line < r.1) => 0,
            None => self.cells.len(),
        };
        self.cell_of.partition_point(|&c| (c as usize) < cell)
    }

    fn matches_at(&self, s: usize) -> bool {
        self.chars[s..s + self.query.len()] == self.query[..]
    }

    fn pos_of_cell(&self, cell: usize) -> Pos {
        let k = self.rows.partition_point(|&(st, _)| st <= cell) - 1;
        Pos {
            line: self.rows[k].1,
            col: cell - self.rows[k].0,
        }
    }

    fn make_match(&self, s: usize) -> Match {
        let start = self.pos_of_cell(self.cell_of[s] as usize);
        let last_cell = self.cell_of[s + self.query.len() - 1] as usize;
        let mut end = self.pos_of_cell(last_cell);
        if self.cells[last_cell].is_wide() {
            end.col += 1;
        }
        Match { start, end }
    }
}

fn fold(c: char, case_sensitive: bool, out: &mut impl FnMut(char)) {
    if case_sensitive {
        out(c);
    } else if c.is_ascii() {
        out(c.to_ascii_lowercase());
    } else {
        c.to_lowercase().for_each(out);
    }
}

/// One-shot helper: first match at or after `from`.
pub fn find_next(grid: &Grid, query: &str, case_sensitive: bool, from: Pos) -> Option<Match> {
    Searcher::new(query, case_sensitive).find_next(grid, from)
}

/// One-shot helper: last match starting before `before`.
pub fn find_prev(grid: &Grid, query: &str, case_sensitive: bool, before: Pos) -> Option<Match> {
    Searcher::new(query, case_sensitive).find_prev(grid, before)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::vt::Terminal;

    fn p(line: u64, col: usize) -> Pos {
        Pos { line, col }
    }

    fn all(t: &Terminal, q: &str, cs: bool) -> Vec<(Pos, Pos)> {
        let g = &t.grid;
        let mut s = Searcher::new(q, cs);
        let mut out = Vec::new();
        s.find_in_lines(g, g.first_abs_line(), g.end_abs_line(), &mut out);
        out.iter().map(|m| (m.start, m.end)).collect()
    }

    #[test]
    fn finds_on_screen_and_in_history() {
        let mut t = Terminal::new(20, 3);
        t.feed(b"alpha\r\nbeta\r\ngamma\r\ndelta beta\r\n");
        // "alpha" scrolled into the history (line 0), screen top is line 2.
        assert_eq!(t.grid.screen_top_abs(), 2);
        let m = find_next(&t.grid, "alpha", true, p(0, 0)).unwrap();
        assert_eq!((m.start, m.end), (p(0, 0), p(0, 4)));
        let m = find_next(&t.grid, "beta", true, p(0, 0)).unwrap();
        assert_eq!(m.start, p(1, 0));
        let m = find_next(&t.grid, "beta", true, p(1, 1)).unwrap();
        assert_eq!(m.start, p(3, 6));
        assert!(find_next(&t.grid, "beta", true, p(3, 7)).is_none());
        let m = find_prev(&t.grid, "beta", true, p(3, 6)).unwrap();
        assert_eq!(m.start, p(1, 0));
        assert!(find_prev(&t.grid, "beta", true, p(1, 0)).is_none());
        assert!(find_next(&t.grid, "", true, p(0, 0)).is_none());
    }

    #[test]
    fn case_sensitivity() {
        let mut t = Terminal::new(20, 3);
        t.feed(b"Hello WORLD hello");
        assert_eq!(all(&t, "hello", true).len(), 1);
        assert_eq!(all(&t, "hello", false).len(), 2);
        assert_eq!(all(&t, "world", false), vec![(p(0, 6), p(0, 10))]);
        assert!(all(&t, "world", true).is_empty());
        let mut t = Terminal::new(20, 3);
        t.feed("ÀÉ àé".as_bytes());
        assert_eq!(all(&t, "àé", false).len(), 2);
    }

    #[test]
    fn match_crosses_a_soft_wrap() {
        let mut t = Terminal::new(10, 5);
        t.feed(b"0123456foo");
        t.feed(b"barZ\r\nnext");
        assert!(t.grid.row(0).wrapped);
        let m = find_next(&t.grid, "foobar", true, p(0, 0)).unwrap();
        assert_eq!((m.start, m.end), (p(0, 7), p(1, 2)));
        // A hard newline does not join lines.
        let mut t = Terminal::new(10, 5);
        t.feed(b"abc\r\ndef");
        assert!(all(&t, "cd", true).is_empty());
        assert!(all(&t, "c\nd", true).is_empty());
    }

    #[test]
    fn wrapped_match_spaces_survive_the_scrollback() {
        // The wrap falls right after "foo ", whose trailing space must not be trimmed.
        let mut t = Terminal::new(8, 2);
        t.feed(b"abc foo bar baz\r\n1\r\n2\r\n3\r\n4\r\n");
        assert!(t.grid.scrollback().len() >= 3);
        let m = find_next(&t.grid, "foo bar", true, p(0, 0)).unwrap();
        assert_eq!((m.start, m.end), (p(0, 4), p(1, 2)));
        assert!(find_next(&t.grid, "foo  bar", true, p(0, 0)).is_none());
    }

    #[test]
    fn match_across_scrollback_and_screen_boundary() {
        let mut t = Terminal::new(6, 2);
        t.feed(b"xxxxxxabc");
        t.feed(b"defyy\r\n\r\n\r\n");
        // Row "xxxxxx" wrapped into "abcdef", and "abcdef" wrapped into "yy".
        let top = t.grid.screen_top_abs();
        assert!(top >= 3, "{top}");
        let m = find_next(&t.grid, "xabcdefy", true, p(0, 0)).unwrap();
        assert_eq!((m.start, m.end), (p(0, 5), p(2, 0)));
        // A line that straddles history and the live screen.
        let mut t = Terminal::new(4, 2);
        t.feed(b"aaaabbbbcccc");
        // rows: aaaa(w) bbbb(w) cccc; screen holds the last two, "aaaa" is history.
        assert_eq!(t.grid.screen_top_abs(), 1);
        let m = find_next(&t.grid, "aabb", true, p(0, 0)).unwrap();
        assert_eq!((m.start, m.end), (p(0, 2), p(1, 1)));
        let m = find_prev(&t.grid, "bc", true, p(9, 0)).unwrap();
        assert_eq!((m.start, m.end), (p(1, 3), p(2, 0)));
    }

    #[test]
    fn wide_characters_and_clusters() {
        let mut t = Terminal::new(10, 3);
        t.feed("a中文b e\u{301}x".as_bytes());
        let m = find_next(&t.grid, "文b", true, p(0, 0)).unwrap();
        // 'a' col 0, 中 cols 1-2, 文 cols 3-4, 'b' col 5.
        assert_eq!((m.start, m.end), (p(0, 3), p(0, 5)));
        let m = find_next(&t.grid, "中文", true, p(0, 0)).unwrap();
        assert_eq!((m.start, m.end), (p(0, 1), p(0, 4)));
        let m = find_next(&t.grid, "e\u{301}x", true, p(0, 0)).unwrap();
        assert_eq!((m.start, m.end), (p(0, 7), p(0, 8)));
        // Wide characters are found in the history too.
        let mut t = Terminal::new(6, 2);
        t.feed("日本語\r\nxx\r\nyy\r\nzz\r\n".as_bytes());
        assert!(t.grid.scrollback().len() >= 2);
        let m = find_next(&t.grid, "本語", true, p(0, 0)).unwrap();
        assert_eq!((m.start, m.end), (p(0, 2), p(0, 5)));
    }

    #[test]
    fn positions_stay_valid_as_lines_arrive_and_drop() {
        let mut t = Terminal::new(10, 2);
        t.grid.set_scrollback_limit(5);
        t.feed(b"needle\r\n");
        let m = find_next(&t.grid, "needle", true, p(0, 0)).unwrap();
        assert_eq!(m.start, p(0, 0));
        for i in 0..4 {
            t.feed(format!("l{i}\r\n").as_bytes());
        }
        // Still there: absolute line 0 did not move.
        let m = find_next(&t.grid, "needle", true, p(0, 0)).unwrap();
        assert_eq!(m.start, p(0, 0));
        t.feed(b"more\r\nmore\r\nmore\r\n");
        assert!(t.grid.first_abs_line() > 0);
        assert!(find_next(&t.grid, "needle", true, p(0, 0)).is_none());
        let m = find_next(&t.grid, "l3", true, p(0, 0)).unwrap();
        assert_eq!(m.start.line, 4);
    }

    #[test]
    fn wrap_around_helpers() {
        let mut t = Terminal::new(10, 2);
        t.feed(b"one\r\ntwo\r\none\r\n");
        let mut s = Searcher::new("one", true);
        let last = s.find_next(&t.grid, p(0, 0)).unwrap();
        let second = s.find_next(&t.grid, p(0, last.start.col + 1)).unwrap();
        assert_eq!(second.start, p(2, 0));
        assert_eq!(s.find_next(&t.grid, p(2, 1)), None);
        assert_eq!(s.find_next_wrap(&t.grid, p(2, 1)).unwrap().start, p(0, 0));
        assert_eq!(s.find_prev_wrap(&t.grid, p(0, 0)).unwrap().start, p(2, 0));
    }

    #[test]
    fn alt_screen_is_searched_instead_of_main() {
        let mut t = Terminal::new(10, 3);
        t.feed(b"main text\x1b[?1049h\x1b[Halt text");
        assert!(find_next(&t.grid, "alt", true, p(0, 0)).is_some());
        assert!(find_next(&t.grid, "main", true, p(0, 0)).is_none());
    }

    #[test]
    fn long_history_search_is_correct_and_quick() {
        let mut t = Terminal::new(80, 24);
        t.grid.set_scrollback_limit(100_000);
        for i in 0..50_000 {
            t.feed(format!("line number {i} of the log\r\n").as_bytes());
        }
        let m = find_next(&t.grid, "number 31337 of", true, p(0, 0)).unwrap();
        assert_eq!(m.start.line, 31337);
        let m = find_prev(&t.grid, "number 7 ", true, p(50_000, 0)).unwrap();
        assert_eq!(m.start.line, 7);
    }
}
