//! Reflow of the main screen and its scrollback when the number of columns changes.
//!
//! Rows chained by the soft-wrap flag form one *logical line*. On a width change the
//! logical lines are laid out again at the new width; the cursor and the saved cursor
//! (DECSC) keep their logical position. The alternate screen is never reflowed (xterm
//! behaviour): `Grid::resize` cuts or pads it.
//!
//! # Rules
//! - Trailing default blanks of a logical line are dropped, but the line always reaches the
//!   cursor and the saved cursor.
//! - A wide character that does not fit at the end of a row moves to the next row and leaves
//!   a [`CELL_PAD`](super::CELL_PAD) blank behind. The filler is flagged, so joining the rows
//!   again drops exactly that cell and never a real space. With a single column wide
//!   characters become one narrow cell; widening again restores them.
//! - A cursor that ends up just after the last cell of a full row is a pending wrap.
//! - The new live window keeps the cursor on its old screen row when history can be pulled
//!   in (widening) and otherwise starts where the old first row landed, scrolling the top
//!   into the scrollback when the content below does not fit. Rows below the window that do
//!   not fit are dropped.
//!
//! # Cost
//! Reflowing 100 000 stored lines takes about 100 ms, too much for every `WM_SIZE` of a
//! drag. A resize therefore lays out the screen and only the newest `eager_rows` rows of
//! the scrollback (whole logical lines); the older rows keep their old layout (the viewer
//! cuts or pads them) until [`Grid::reflow_step`] rewraps them in slices, oldest first.
//! The host calls it from a short one-shot timer while it returns `true`.
//!
//! Absolute line numbers of rewrapped rows change, and so do those after them: every
//! resize and every step that did work bumps [`Grid::resize_epoch`]. Shell-integration marks
//! (see `marks.rs`) follow their logical line: the marks of the rows being rewrapped are
//! collected per logical line and put on the first row it gets in the new layout, and the
//! marks of the lines after the rewrapped part move by the change in the row count.

use super::marks::Mark;
use super::{Cell, Cursor, Grid, LineBuf, Row, CELL_WIDE};
use crate::core::width::char_width;

/// Scrollback rows laid out eagerly on each resize (about 3 ms).
pub const DEFAULT_EAGER_ROWS: usize = 2048;

const CURSOR: usize = 0;
const SAVED: usize = 1;

/// Where a tracked point (cursor, saved cursor) sits in the row being fed.
type Spot = Option<(usize, bool)>;

/// A tracked cursor-like point: its gap index in the current logical line (and whether
/// the wrap was pending) and, once laid out, its row (in `Reflow::out`), column and
/// pending flag.
#[derive(Clone, Copy, Default)]
struct Point {
    idx: Spot,
    at: Option<(usize, usize, bool)>,
}

/// Positions of interest inside the row being fed.
#[derive(Default, Clone, Copy)]
struct Marks {
    /// Column and pending-wrap flag of the cursor and of the saved cursor.
    points: [Spot; 2],
    /// The row is the top of the scrolled-back view.
    view: bool,
    /// The row is the first row of the live screen.
    top: bool,
    /// Absolute line the row had before the rewrap (to find its shell marks).
    abs: Option<u64>,
}

/// Rewraps a sequence of rows, collecting the new rows in `out`.
struct Reflow {
    cols: usize,
    out: Vec<Row>,
    /// The logical line in progress.
    line: Vec<Cell>,
    open: bool,
    pts: [Point; 2],
    view_idx: Option<usize>,
    top_idx: Option<usize>,
    /// Row of `out` where the top of the view / the first live row landed.
    view: Option<usize>,
    top: Option<usize>,
    /// Shell marks of the rows to be fed (sorted by old line), and how many were consumed.
    marks: Vec<Mark>,
    next_mark: usize,
    /// Marks of the logical line in progress.
    open_marks: Vec<Mark>,
    /// Marks after the layout, with their row index in `out` as the line.
    remapped: Vec<Mark>,
}

/// True for a character stored in one cell whose width is two: what a one-column
/// grid keeps of a wide character.
fn is_narrowed_wide(c: Cell) -> bool {
    c.payload() >= 0x1100
        && !(c.is_wide() || c.is_spacer() || c.is_cluster() || c.is_pad())
        && char::from_u32(c.payload()).is_some_and(|ch| char_width(ch) == 2)
}

impl Reflow {
    fn new(cols: usize) -> Reflow {
        Reflow {
            cols,
            out: Vec::new(),
            line: Vec::new(),
            open: false,
            pts: [Point::default(); 2],
            view_idx: None,
            top_idx: None,
            view: None,
            top: None,
            marks: Vec::new(),
            next_mark: 0,
            open_marks: Vec::new(),
            remapped: Vec::new(),
        }
    }

    /// The shell marks that sit on the rows about to be fed.
    fn with_marks(mut self, marks: Vec<Mark>) -> Reflow {
        self.marks = marks;
        self
    }

    /// Moves the marks of old line `abs` to the logical line in progress.
    fn collect_marks(&mut self, abs: u64) {
        while let Some(m) = self.marks.get(self.next_mark).filter(|m| m.line <= abs) {
            if m.line == abs {
                self.open_marks.push(*m);
            }
            self.next_mark += 1;
        }
    }

    /// Adds one old row to the logical line in progress; a row that is not soft-wrapped
    /// closes the line.
    fn feed(&mut self, cells: &[Cell], wrapped: bool, marks: Marks) {
        let cells = match cells.split_last() {
            Some((last, rest)) if wrapped && last.is_pad() => rest,
            _ => cells,
        };
        self.open = true;
        if let Some(abs) = marks.abs {
            self.collect_marks(abs);
        }
        let base = self.line.len();
        if marks.view {
            self.view_idx = Some(base);
        }
        if marks.top {
            self.top_idx = Some(base);
        }
        for (p, m) in self.pts.iter_mut().zip(marks.points) {
            if let Some((col, pending)) = m {
                p.idx = Some((base + col.min(cells.len()) + usize::from(pending), pending));
            }
        }
        self.line.extend_from_slice(cells);
        if !wrapped {
            self.finish_line();
        }
    }

    fn finish_line(&mut self) {
        self.open = false;
        let mut len = self.line.len();
        while len > 0 && self.line[len - 1].is_default_blank() {
            len -= 1;
        }
        // A cursor index is a gap (before cell `i`): the line reaches it.
        for p in &self.pts {
            len = len.max(p.idx.map_or(0, |i| i.0));
        }
        self.line.resize(len, Cell::blank(0));
        self.layout();
        self.line.clear();
        self.pts.iter_mut().for_each(|p| p.idx = None);
        self.view_idx = None;
        self.top_idx = None;
    }

    /// The cells to emit for line cell `i` (a lead, plus its spacer when wide) and how
    /// many line cells it consumes.
    fn glyph(&self, i: usize) -> (Cell, Option<Cell>, usize) {
        let c = self.line[i];
        if c.is_wide() {
            let spacer = self.line.get(i + 1).copied().filter(|s| s.is_spacer());
            return match spacer {
                Some(s) if self.cols >= 2 => (c, Some(s), 2),
                _ => {
                    let narrow = Cell {
                        ch: c.ch & !CELL_WIDE,
                        style: c.style,
                    };
                    (narrow, None, 1 + usize::from(spacer.is_some()))
                }
            };
        }
        if c.is_spacer() {
            // A stray spacer without its lead becomes a plain blank.
            return (Cell::blank(c.style), None, 1);
        }
        if self.cols >= 2 && is_narrowed_wide(c) {
            let lead = Cell {
                ch: c.ch | CELL_WIDE,
                style: c.style,
            };
            return (lead, Some(Cell::spacer(c.style)), 1);
        }
        (c, None, 1)
    }

    /// Lays the finished logical line out at the new width and appends its rows to `out`.
    fn layout(&mut self) {
        let cols = self.cols;
        let first_row = self.out.len();
        let n = self.line.len();
        let idx = self.pts.map(|p| p.idx.map(|i| i.0));
        let mut at: [Option<(usize, usize)>; 2] = [None; 2];
        let (mut vpos, mut tpos) = (None, None);
        let mut rows: Vec<Row> = Vec::new();
        let mut row: Vec<Cell> = Vec::with_capacity(cols);
        let mut i = 0;
        while i < n {
            let (lead, tail, used) = self.glyph(i);
            let width = 1 + usize::from(tail.is_some());
            if row.len() + width > cols {
                if row.len() < cols {
                    row.push(Cell::pad(0));
                }
                let full = std::mem::replace(&mut row, Vec::with_capacity(cols));
                rows.push(Row {
                    cells: full,
                    wrapped: true,
                });
            }
            let here = (first_row + rows.len(), row.len());
            for (a, ix) in at.iter_mut().zip(idx) {
                if ix == Some(i) {
                    *a = Some(here);
                } else if ix == Some(i + 1) && used == 2 {
                    *a = Some((here.0, here.1 + width - 1));
                }
            }
            if self.view_idx == Some(i) {
                vpos = Some(here.0);
            }
            if self.top_idx == Some(i) {
                tpos = Some(here.0);
            }
            row.push(lead);
            row.extend(tail);
            i += used;
        }
        // Points after the last cell: the end of the last row, a pending wrap when it is full.
        let mut pending = [false; 2];
        for k in 0..2 {
            if idx[k].is_some_and(|ix| ix >= n) {
                at[k] = Some((first_row + rows.len(), row.len().min(cols - 1)));
                pending[k] = row.len() >= cols;
            }
        }
        row.resize(cols, Cell::blank(0));
        rows.push(Row {
            cells: row,
            wrapped: false,
        });
        let last = first_row + rows.len() - 1;
        for k in 0..2 {
            if let Some((r, c)) = at[k] {
                self.pts[k].at = Some((r, c, pending[k]));
            }
        }
        self.view = vpos.or(self.view_idx.map(|_| last)).or(self.view);
        self.top = tpos.or(self.top_idx.map(|_| last)).or(self.top);
        for m in self.open_marks.drain(..) {
            let line = first_row as u64;
            self.remapped.push(Mark { line, ..m });
        }
        self.out.extend(rows);
    }
}

impl Grid {
    /// Number of oldest scrollback rows that still have their old layout.
    pub fn reflow_pending_rows(&self) -> usize {
        let first = self.scrollback.first_abs();
        let end = self.reflow_end.min(self.scrollback.end_abs());
        end.saturating_sub(first) as usize
    }

    /// Sets how many scrollback rows a resize rewraps eagerly (`DEFAULT_EAGER_ROWS`).
    pub fn set_eager_reflow_rows(&mut self, rows: usize) {
        self.eager_rows = rows;
    }

    /// First scrollback row (absolute) to rewrap on a resize: the newest `eager_rows`
    /// rows, moved back so that no logical line straddles the boundary, but never into
    /// the part that is already waiting.
    pub(super) fn eager_start(&self) -> u64 {
        let end = self.scrollback.end_abs();
        let floor = self.reflow_end.max(self.scrollback.first_abs()).min(end);
        let mut b = end.saturating_sub(self.eager_rows as u64).max(floor);
        let mut buf = LineBuf::new();
        while b > floor && self.scrollback.get_abs(b - 1, &mut buf) && buf.wrapped {
            b -= 1;
        }
        b
    }

    /// Rewraps the main screen and the newest scrollback rows to `cols` columns and `rows`
    /// rows. The cursor of the main screen follows its logical position, and so does the
    /// saved one; while the alternate screen is up, the saved cursor stands for the main one.
    pub(super) fn reflow_main(&mut self, cols: usize, rows: usize) {
        self.marks.input = None;
        self.marks.early = false;
        let live = !self.alt_active;
        let cursor = live.then_some(self.cur);
        let saved = self.saved[0].map(|s| (s.row, s.col, s.pending_wrap));
        let b = self.eager_start();
        let end = self.scrollback.end_abs();
        let view_abs = (live && self.display_offset > 0).then(|| end - self.display_offset as u64);
        let shell_marks = self.marks.split_from(b);
        let mut rf = Reflow::new(cols).with_marks(shell_marks);
        let mut buf = LineBuf::new();
        for abs in b..end {
            if !self.scrollback.get_abs(abs, &mut buf) {
                buf.cells.clear();
                buf.wrapped = false;
            }
            let marks = Marks {
                view: view_abs == Some(abs),
                abs: Some(abs),
                ..Marks::default()
            };
            rf.feed(&buf.cells, buf.wrapped, marks);
        }
        for (r, row) in self.main.iter().enumerate() {
            let at = |p: Option<(usize, usize, bool)>| p.filter(|p| p.0 == r).map(|p| (p.1, p.2));
            let marks = Marks {
                points: [
                    at(cursor.map(|c| (c.row, c.col, c.pending_wrap))),
                    at(saved),
                ],
                top: r == 0,
                view: false,
                abs: Some(end + r as u64),
            };
            rf.feed(&row.cells, row.wrapped, marks);
        }
        if rf.open {
            rf.finish_line();
        }
        let old_row = cursor.map(|c| c.row).or(saved.map(|s| s.0));
        self.place_reflowed(rf, b, view_abs, old_row, rows);
        self.reflow_end = b;
    }

    /// Chooses the live window out of the reflowed rows and installs the result.
    fn place_reflowed(
        &mut self,
        rf: Reflow,
        b: u64,
        view_abs: Option<u64>,
        old_row: Option<usize>,
        rows: usize,
    ) {
        let cols = rf.cols;
        let old_rows = self.main.len();
        let live = !self.alt_active;
        let anchor = rf.pts[if live { CURSOR } else { SAVED }].at;
        let total = rf.out.len();
        let last_content = rf
            .out
            .iter()
            .rposition(|r| r.wrapped || r.cells.iter().any(|c| !c.is_default_blank()));
        let c = anchor
            .map_or(last_content.unwrap_or(0), |a| a.0)
            .min(total - 1);
        let old_row = old_row.unwrap_or(old_rows - 1).min(old_rows - 1);
        let end = (c + 1).max(last_content.map_or(0, |l| l + 1)).min(total);
        // Keep the cursor on its old screen row (pulling history in when widening) but never
        // start below the old first screen row, so a narrow/wide round trip restores the layout.
        let pref = c.saturating_sub(old_row.min(rows - 1));
        let first = pref.min(rf.top.unwrap_or(pref));
        let top = first.max(end.saturating_sub(rows)).min(c);
        let remapped = rf.remapped;
        let mut out = rf.out;
        let visible = out.split_off(top);
        self.scrollback.truncate_back(b);
        let mut tail = self.scrollback.empty_like();
        tail.set_limit(usize::MAX);
        for r in out {
            tail.push(&r.cells, r.wrapped);
        }
        self.scrollback.append(tail);
        let screen_end = (end - top).min(rows);
        // Marks on rows that do not fit below the window go with them.
        let keep_to = (top + screen_end) as u64;
        let kept: Vec<Mark> = remapped
            .into_iter()
            .filter(|m| m.line < keep_to)
            .map(|m| Mark {
                line: b + m.line,
                ..m
            })
            .collect();
        self.marks.insert_batch(b, kept);
        self.prune_marks();
        let mut screen: Vec<Row> = visible.into_iter().take(screen_end).collect();
        screen.resize_with(rows, || Row::blank(cols, 0));
        self.main = screen;
        let new_end = self.scrollback.end_abs();
        self.display_offset = match (view_abs, rf.view) {
            (Some(v), _) if v < b => (new_end - v) as usize,
            (Some(_), Some(v)) if v < top => top - v,
            _ => 0,
        }
        .min(self.scrollback.len());
        let autowrap = self.modes.autowrap;
        let place = |(r, col, pend): (usize, usize, bool)| {
            let col = col.min(cols - 1);
            let row = r.saturating_sub(top).min(rows - 1);
            (row, col, pend && autowrap && col == cols - 1)
        };
        if live {
            if let Some((row, col, pending_wrap)) = anchor.map(place) {
                self.cur = Cursor {
                    row,
                    col,
                    pending_wrap,
                };
            }
        }
        if let (Some(s), Some(at)) = (self.saved[0].as_mut(), rf.pts[SAVED].at) {
            (s.row, s.col, s.pending_wrap) = place(at);
        }
    }

    /// Rewraps up to about `max_rows` of the newest rows that still have their old layout
    /// (more when a logical line starts earlier). Returns `true` while rows remain.
    ///
    /// Run it after a resize, from a short one-shot timer, until it returns `false`. A step
    /// that did work shifts the absolute numbers of the newer lines (`resize_epoch` changes).
    pub fn reflow_step(&mut self, max_rows: usize) -> bool {
        let first = self.scrollback.first_abs();
        let to = self.reflow_end.min(self.scrollback.end_abs());
        if to <= first {
            return false;
        }
        let mut from = to.saturating_sub(max_rows.max(1) as u64).max(first);
        let mut buf = LineBuf::new();
        while from > first && self.scrollback.get_abs(from - 1, &mut buf) && buf.wrapped {
            from -= 1;
        }
        let end = self.scrollback.end_abs();
        let view_abs =
            (!self.alt_active && self.display_offset > 0).then(|| end - self.display_offset as u64);
        let shell_marks = self.marks.take_range(from, to);
        let image_anchors = self.image_anchors(from, to);
        let mut rf = Reflow::new(self.cols).with_marks(shell_marks);
        for abs in from..to {
            if !self.scrollback.get_abs(abs, &mut buf) {
                buf.cells.clear();
                buf.wrapped = false;
            }
            let marks = Marks {
                view: view_abs == Some(abs),
                abs: Some(abs),
                ..Marks::default()
            };
            rf.feed(&buf.cells, buf.wrapped, marks);
        }
        if rf.open {
            rf.finish_line();
        }
        let limit = self.scrollback.limit();
        let newer = self.scrollback.split_off(to);
        self.scrollback.truncate_back(from);
        let mut mid = self.scrollback.empty_like();
        mid.set_limit(usize::MAX);
        for r in &rf.out {
            mid.push(&r.cells, r.wrapped);
        }
        self.scrollback.append(mid);
        self.scrollback.append(newer);
        self.scrollback.set_limit(limit);
        let shift = rf.out.len() as i64 - (to - from) as i64;
        self.marks.shift_from(to, shift);
        let batch = std::mem::take(&mut rf.remapped)
            .into_iter()
            .map(|m| Mark {
                line: from + m.line,
                ..m
            })
            .collect();
        self.marks.insert_batch(from, batch);
        self.image_remap(from, to, from + rf.out.len() as u64, image_anchors);
        self.prune_marks();
        self.reflow_end = from;
        if let Some(v) = view_abs {
            let shift = rf.out.len() as i64 - (to - from) as i64;
            let at = match v {
                v if v < from => v,
                v if v < to => from + rf.view.unwrap_or(0) as u64,
                v => v.saturating_add_signed(shift),
            };
            self.display_offset = self.scrollback.end_abs().saturating_sub(at) as usize;
        }
        self.display_offset = self.display_offset.min(self.scrollback.len());
        self.resize_epoch += 1;
        if self.display_offset > 0 {
            self.mark_all_dirty();
        }
        self.reflow_pending_rows() > 0
    }
}

#[cfg(test)]
mod tests;
