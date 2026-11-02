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

    /// Appends every match starting on lines `first..=last` (for counting a range in chunks).
    pub fn find_in_lines(&mut self, grid: &Grid, first: u64, last: u64, out: &mut Vec<Match>) {
        self.collect(grid, first, last, false, out);
    }

    /// Appends every match that touches lines `first..=last`, including the ones that start
    /// above `first` and wrap into the range (for highlighting a viewport).
    pub fn find_overlapping(&mut self, grid: &Grid, first: u64, last: u64, out: &mut Vec<Match>) {
        self.collect(grid, first, last, true, out);
    }

    fn collect(&mut self, grid: &Grid, first: u64, last: u64, touch: bool, out: &mut Vec<Match>) {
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
                    let lo = if touch { m.end.line } else { m.start.line };
                    if lo >= first && m.start.line <= last {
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

// ------------------------------------------------------------------ UI helpers ---

/// Most characters the search box takes.
pub const MAX_QUERY_CHARS: usize = 256;
/// Most matches counted; more show as `999+`.
pub const MAX_COUNT: usize = 999;

/// Highlighted columns of one row, inclusive: `(first, last, is the current match)`.
pub type Span = (usize, usize, bool);

/// Appends the spans `matches` cover on row `line` of a `cols` wide screen (a match that wraps
/// covers the tail of its first row, whole middle rows and the head of its last row).
pub fn row_spans(
    matches: &[Match],
    current: Option<Match>,
    line: u64,
    cols: usize,
    out: &mut Vec<Span>,
) {
    let last = cols.saturating_sub(1);
    for m in matches
        .iter()
        .filter(|m| m.start.line <= line && line <= m.end.line)
    {
        let lo = if m.start.line == line { m.start.col } else { 0 };
        let hi = if m.end.line == line { m.end.col } else { last };
        if lo <= last {
            out.push((lo, hi.min(last), current == Some(*m)));
        }
    }
}

/// Counts matches in the background: `step` scans a few rows at a time, oldest first, so the
/// caller can stop when its time budget is spent and continue later.
#[derive(Default)]
pub struct Count {
    /// Start of every match found so far (at most [`MAX_COUNT`]), in order.
    pub starts: Vec<Pos>,
    /// Next absolute row to scan.
    next: u64,
    pub done: bool,
    /// Stopped at the cap: there are more matches than `starts` holds.
    pub capped: bool,
}

impl Count {
    pub fn new(grid: &Grid) -> Count {
        Count {
            starts: Vec::new(),
            next: grid.first_abs_line(),
            done: false,
            capped: false,
        }
    }

    /// Scans up to `rows` more rows.
    pub fn step(&mut self, searcher: &mut Searcher, grid: &Grid, rows: u64) {
        let first = self.next.max(grid.first_abs_line());
        let end = grid.end_abs_line();
        if self.done || first >= end {
            self.done = true;
            return;
        }
        let last = (first + rows - 1).min(end - 1);
        let mut found = Vec::new();
        searcher.find_in_lines(grid, first, last, &mut found);
        for m in found {
            if self.starts.len() >= MAX_COUNT {
                self.capped = true;
                self.done = true;
                return;
            }
            self.starts.push(m.start);
        }
        self.next = last + 1;
        self.done = self.next >= end;
    }

    /// 1-based number of the match starting at `p`, when the scan has seen it.
    pub fn index_of(&self, p: Pos) -> Option<usize> {
        let i = self.starts.partition_point(|&s| s < p);
        (self.starts.get(i) == Some(&p)).then_some(i + 1)
    }
}

/// The counter of the search box and whether it is shown muted: a dash for an empty query,
/// `0/0` without matches, `3/17` (`3/999+` at the cap, `3/12+` while the count is running).
pub fn counter_text(query_empty: bool, count: &Count, current: Option<Pos>) -> (String, bool) {
    if query_empty {
        return ("\u{2014}".into(), true);
    }
    let n = count.starts.len();
    if n == 0 {
        return if count.done {
            ("0/0".into(), true)
        } else {
            ("\u{2026}".into(), true)
        };
    }
    let plus = if count.done && !count.capped { "" } else { "+" };
    match current.and_then(|p| count.index_of(p)) {
        Some(i) => (format!("{i}/{n}{plus}"), false),
        None => (format!("{n}{plus}"), false),
    }
}

/// A one-line text field: the text, a caret and an optional selection, in characters.
#[derive(Default, Clone)]
pub struct LineEdit {
    chars: Vec<char>,
    caret: usize,
    anchor: Option<usize>,
}

impl LineEdit {
    pub fn text(&self) -> String {
        self.chars.iter().collect()
    }

    pub fn is_empty(&self) -> bool {
        self.chars.is_empty()
    }

    pub fn caret(&self) -> usize {
        self.caret
    }

    /// The selected characters `(first, end)`, `None` when nothing is selected.
    pub fn selection(&self) -> Option<(usize, usize)> {
        let a = self.anchor.filter(|&a| a != self.caret)?;
        Some((a.min(self.caret), a.max(self.caret)))
    }

    pub fn select_all(&mut self) {
        self.anchor = Some(0);
        self.caret = self.chars.len();
    }

    fn delete_selection(&mut self) -> bool {
        let sel = self.selection();
        self.anchor = None;
        let Some((a, b)) = sel else { return false };
        self.chars.drain(a..b);
        self.caret = a;
        true
    }

    /// Types `s` over the selection (control characters are dropped). True if the text changed.
    pub fn insert(&mut self, s: &str) -> bool {
        let mut changed = self.delete_selection();
        for c in s.chars().filter(|c| !c.is_control()) {
            if self.chars.len() >= MAX_QUERY_CHARS {
                break;
            }
            self.chars.insert(self.caret, c);
            self.caret += 1;
            changed = true;
        }
        changed
    }

    /// Moves the caret to character `to`, extending the selection when `extend`.
    pub fn move_to(&mut self, to: usize, extend: bool) {
        if extend {
            self.anchor.get_or_insert(self.caret);
        } else {
            self.anchor = None;
        }
        self.caret = to.min(self.chars.len());
    }

    pub fn left(&mut self, extend: bool) {
        match self.selection() {
            Some((a, _)) if !extend => self.move_to(a, false),
            _ => self.move_to(self.caret.saturating_sub(1), extend),
        }
    }

    pub fn right(&mut self, extend: bool) {
        match self.selection() {
            Some((_, b)) if !extend => self.move_to(b, false),
            _ => self.move_to(self.caret + 1, extend),
        }
    }

    /// Backspace (`forward` false) or Delete. True if the text changed.
    pub fn erase(&mut self, forward: bool) -> bool {
        if self.selection().is_none() {
            self.anchor = Some(self.caret);
            self.move_to(
                if forward {
                    self.caret + 1
                } else {
                    self.caret.saturating_sub(1)
                },
                true,
            );
        }
        self.delete_selection()
    }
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

#[cfg(test)]
mod ui_tests {
    use super::*;
    use crate::core::vt::Terminal;
    use std::time::{Duration, Instant};

    fn p(line: u64, col: usize) -> Pos {
        Pos { line, col }
    }

    fn m(a: (u64, usize), b: (u64, usize)) -> Match {
        Match {
            start: p(a.0, a.1),
            end: p(b.0, b.1),
        }
    }

    fn spans(ms: &[Match], cur: Option<Match>, line: u64, cols: usize) -> Vec<Span> {
        let mut out = Vec::new();
        row_spans(ms, cur, line, cols, &mut out);
        out
    }

    #[test]
    fn a_match_on_one_row_is_one_span() {
        let ms = [m((3, 2), (3, 5)), m((3, 8), (3, 9)), m((4, 0), (4, 1))];
        assert_eq!(spans(&ms, None, 3, 20), [(2, 5, false), (8, 9, false)]);
        assert_eq!(
            spans(&ms, Some(ms[1]), 3, 20),
            [(2, 5, false), (8, 9, true)]
        );
        assert!(spans(&ms, None, 5, 20).is_empty());
    }

    #[test]
    fn a_wrapped_match_covers_the_tail_the_middle_and_the_head() {
        let ms = [m((1, 17), (3, 2))];
        assert_eq!(spans(&ms, Some(ms[0]), 1, 20), [(17, 19, true)]);
        assert_eq!(spans(&ms, Some(ms[0]), 2, 20), [(0, 19, true)]);
        assert_eq!(spans(&ms, Some(ms[0]), 3, 20), [(0, 2, true)]);
        assert!(spans(&ms, None, 0, 20).is_empty());
        assert!(spans(&ms, None, 4, 20).is_empty());
    }

    #[test]
    fn spans_are_clamped_to_the_screen_width() {
        let ms = [m((0, 30), (0, 32)), m((0, 18), (0, 25))];
        assert_eq!(spans(&ms, None, 0, 20), [(18, 19, false)]);
    }

    #[test]
    fn overlapping_finds_matches_that_start_above_the_range() {
        // 10 columns: "abcdefghXY" + "Zabc" wraps, so "XYZ" starts on row 0 and ends on row 1.
        let mut t = Terminal::new(10, 4);
        t.feed(b"abcdefghXYZabc");
        let g = &t.grid;
        let mut s = Searcher::new("xyz", false);
        let (mut a, mut b) = (Vec::new(), Vec::new());
        s.find_overlapping(g, 1, 1, &mut a);
        s.find_in_lines(g, 1, 1, &mut b);
        assert_eq!(a.len(), 1);
        assert_eq!((a[0].start, a[0].end), (p(0, 8), p(1, 0)));
        assert!(b.is_empty());
        // The viewport spans of row 1 show the head of the wrapped match.
        assert_eq!(spans(&a, Some(a[0]), 1, 10), [(0, 0, true)]);
    }

    #[test]
    fn a_wide_character_match_covers_both_cells() {
        let mut t = Terminal::new(10, 2);
        t.feed("a\u{4e2d}\u{6587}b".as_bytes());
        let mut s = Searcher::new("\u{4e2d}", true);
        let mut out = Vec::new();
        s.find_overlapping(&t.grid, 0, 1, &mut out);
        assert_eq!(spans(&out, None, 0, 10), [(1, 2, false)]);
    }

    fn lines(n: usize) -> Terminal {
        let mut t = Terminal::new(20, 5);
        for i in 0..n {
            t.feed(format!("line {i} {}\r\n", if i % 3 == 0 { "hit" } else { "miss" }).as_bytes());
        }
        t
    }

    #[test]
    fn counting_in_chunks_matches_one_pass() {
        let t = lines(100);
        let mut s = Searcher::new("hit", true);
        let mut c = Count::new(&t.grid);
        let mut steps = 0;
        while !c.done {
            c.step(&mut s, &t.grid, 7);
            steps += 1;
            assert!(steps < 100, "the count never ends");
        }
        assert_eq!(c.starts.len(), 34);
        assert!(!c.capped);
        let mut all = Vec::new();
        s.find_in_lines(&t.grid, 0, 200, &mut all);
        let starts: Vec<Pos> = all.iter().map(|m| m.start).collect();
        assert_eq!(c.starts, starts);
        assert_eq!(c.index_of(starts[0]), Some(1));
        assert_eq!(c.index_of(starts[33]), Some(34));
        assert_eq!(c.index_of(p(1, 1)), None);
    }

    #[test]
    fn the_count_stops_at_the_cap() {
        let mut t = Terminal::new(20, 5);
        for _ in 0..2000 {
            t.feed(b"hit\r\n");
        }
        let mut s = Searcher::new("hit", true);
        let mut c = Count::new(&t.grid);
        let start = Instant::now();
        while !c.done {
            c.step(&mut s, &t.grid, 512);
        }
        assert!(start.elapsed() < Duration::from_secs(5));
        assert_eq!(c.starts.len(), MAX_COUNT);
        assert!(c.capped);
        assert_eq!(counter_text(false, &c, Some(c.starts[2])).0, "3/999+");
        // A match past the cap has no number.
        assert_eq!(counter_text(false, &c, Some(p(1500, 0))).0, "999+");
    }

    #[test]
    fn counter_texts() {
        let t = lines(10);
        let mut s = Searcher::new("hit", true);
        let mut c = Count::new(&t.grid);
        assert_eq!(counter_text(true, &c, None), ("\u{2014}".into(), true));
        assert_eq!(counter_text(false, &c, None), ("\u{2026}".into(), true));
        c.step(&mut s, &t.grid, 4);
        assert!(!c.done);
        let first = c.starts[0];
        assert_eq!(counter_text(false, &c, Some(first)), ("1/2+".into(), false));
        while !c.done {
            c.step(&mut s, &t.grid, 4);
        }
        assert_eq!(
            counter_text(false, &c, Some(c.starts[2])),
            ("3/4".into(), false)
        );
        assert_eq!(counter_text(false, &c, None), ("4".into(), false));
        let none = Count {
            starts: Vec::new(),
            done: true,
            ..Count::new(&t.grid)
        };
        assert_eq!(counter_text(false, &none, None), ("0/0".into(), true));
    }

    fn edit(text: &str) -> LineEdit {
        let mut e = LineEdit::default();
        e.insert(text);
        e
    }

    #[test]
    fn typing_and_erasing() {
        let mut e = edit("a\u{4e2d}c");
        assert_eq!((e.text().as_str(), e.caret()), ("a\u{4e2d}c", 3));
        e.left(false);
        assert!(e.erase(false));
        assert_eq!((e.text().as_str(), e.caret()), ("ac", 1));
        assert!(e.insert("b\nX\t"));
        assert_eq!(e.text(), "abXc");
        assert!(e.erase(true));
        assert_eq!(e.text(), "abX");
        e.move_to(0, false);
        assert!(!e.erase(false));
        assert!(!e.insert("\r"));
    }

    #[test]
    fn selection_is_replaced_by_typing_and_deleted_by_erasing() {
        let mut e = edit("hello world");
        e.select_all();
        assert_eq!(e.selection(), Some((0, 11)));
        assert!(e.insert("x"));
        assert_eq!((e.text().as_str(), e.selection()), ("x", None));
        let mut e = edit("hello world");
        e.move_to(5, false);
        e.right(true);
        e.right(true);
        assert_eq!(e.selection(), Some((5, 7)));
        e.left(false);
        assert_eq!((e.caret(), e.selection()), (5, None));
        e.move_to(2, false);
        e.move_to(6, true);
        assert!(e.erase(true));
        assert_eq!(e.text(), "heworld");
    }

    #[test]
    fn the_text_is_capped() {
        let mut e = LineEdit::default();
        e.insert(&"a".repeat(MAX_QUERY_CHARS + 50));
        assert_eq!(e.text().chars().count(), MAX_QUERY_CHARS);
        assert!(!e.insert("b"));
    }
}
