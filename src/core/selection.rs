//! Text selection, word / URL / hyperlink lookup (the pure part of M5).
//!
//! Positions are *absolute* ([`Pos`], as in `search.rs`): they keep meaning while output
//! scrolls the screen into the scrollback. A selection records the extent of its live rows
//! (a text fingerprint per row); [`Selection::validate`] clears it when
//!
//! - one of its lines was evicted from the scrollback (or no longer exists),
//! - the screen was resized or rewrapped (`Grid::resize_epoch` changed; this includes the
//!   steps of `Grid::reflow_step`), or the main/alternate screen was switched, or
//! - the *text* of a selected row that was on the live screen changed.
//!
//! This is the same idea as other terminals ("output into the selection clears it") but
//! finer: rows that merely scroll up keep their text, so the selection survives; only
//! changes to the selected text clear it. Style-only changes do not. The window layer
//! calls `validate` after feeding PTY output while a selection exists.
//!
//! Window layer: `start` on button down (mode from the click count, `Block` with Alt),
//! `update` while dragging, `extend` on Shift+click, `contains` per cell (or `col_range`
//! per row) to draw the highlight, `text` for the clipboard (`LineEnding::CrLf`),
//! `word_at` / `line_at` / `url_at` / `hyperlink_at` for double click, triple click and
//! Ctrl+click.
//!
//! Modes: `Simple` (char-wise), `Word` (double click: grows by whole words), `Line` (triple
//! click: whole logical lines, following soft wraps) and `Block` (rectangle). In `Word`
//! and `Line` the unit under the first click stays selected while dragging. Ends are
//! inclusive cells; a wide character is always selected as lead plus spacer.
//!
//! [`Selection::text`] joins soft-wrapped rows without a newline, ends hard lines with
//! the requested [`LineEnding`] and trims trailing blanks; blocks yield one trimmed piece per row.

use crate::core::grid::{fix_wide, Cell, Grid};
use crate::core::scrollback::LineBuf;
use crate::core::search::{line, Pos};
use crate::core::shellui::{is_path_char, parse_path_loc};

/// Default word delimiters (box-drawing characters U+2500..=U+257F always delimit too).
pub const DEFAULT_WORD_SEPARATORS: &str = " \t'\"()[]{}<>|,;:";

/// Most rows joined into one logical line when looking for words and URLs.
const MAX_JOIN_ROWS: usize = 512;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum SelectionMode {
    /// Character by character (mouse drag).
    #[default]
    Simple,
    /// Whole words (double click).
    Word,
    /// Whole logical lines (triple click).
    Line,
    /// Rectangle (Alt + drag).
    Block,
}

/// Line terminator of the text produced by [`Selection::text`].
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum LineEnding {
    /// `\n`
    #[default]
    Lf,
    /// `\r\n` (what the system clipboard of the host usually expects)
    CrLf,
}

impl LineEnding {
    pub fn as_str(self) -> &'static str {
        match self {
            LineEnding::Lf => "\n",
            LineEnding::CrLf => "\r\n",
        }
    }
}

// ----- reading rows -----

/// Copies row `abs` padded or cut to the screen width. `None` outside the stored range.
fn fill_row(grid: &Grid, buf: &mut LineBuf, abs: u64, out: &mut Vec<Cell>) -> Option<bool> {
    let cols = grid.cols();
    let (cells, wrapped) = line(grid, buf, abs)?;
    out.clear();
    out.extend_from_slice(&cells[..cells.len().min(cols)]);
    if out.len() != cols {
        out.resize(cols, Cell::blank(0));
        fix_wide(out);
    }
    Some(wrapped)
}

/// The rows of one logical line (rows chained by soft wraps), `cols` cells each.
struct Logical {
    first: u64,
    cols: usize,
    cells: Vec<Cell>,
    wrapped: Vec<bool>,
}

impl Logical {
    /// Loads the logical line that contains row `abs`.
    fn load(grid: &Grid, abs: u64) -> Option<Logical> {
        let mut buf = LineBuf::new();
        let mut row = Vec::new();
        let first_stored = grid.first_abs_line();
        if abs < first_stored || abs >= grid.end_abs_line() {
            return None;
        }
        let mut first = abs;
        let mut n = 0;
        while first > first_stored && n < MAX_JOIN_ROWS {
            match line(grid, &mut buf, first - 1) {
                Some((_, true)) => first -= 1,
                _ => break,
            }
            n += 1;
        }
        let mut lg = Logical {
            first,
            cols: grid.cols(),
            cells: Vec::new(),
            wrapped: Vec::new(),
        };
        let mut a = first;
        while let Some(wrapped) = fill_row(grid, &mut buf, a, &mut row) {
            lg.cells.extend_from_slice(&row);
            lg.wrapped.push(wrapped);
            a += 1;
            if !wrapped || lg.wrapped.len() >= MAX_JOIN_ROWS {
                break;
            }
        }
        Some(lg)
    }

    fn rows(&self) -> usize {
        self.wrapped.len()
    }

    fn last_line(&self) -> u64 {
        self.first + self.rows() as u64 - 1
    }

    fn index(&self, pos: Pos) -> Option<usize> {
        let row = pos.line.checked_sub(self.first)? as usize;
        (row < self.rows() && pos.col < self.cols).then(|| row * self.cols + pos.col)
    }

    fn pos(&self, i: usize) -> Pos {
        Pos {
            line: self.first + (i / self.cols) as u64,
            col: i % self.cols,
        }
    }

    /// Lead cells of characters (no spacers, no wrap fillers), in order.
    fn units(&self) -> Vec<usize> {
        (0..self.cells.len())
            .filter(|&i| !self.cells[i].is_spacer() && !self.cells[i].is_pad())
            .collect()
    }

    /// Last cell covered by the character whose lead is at `i`.
    fn last_cell(&self, i: usize) -> usize {
        if self.cells[i].is_wide() && i + 1 < self.cells.len() {
            i + 1
        } else {
            i
        }
    }

    /// Position of the unit under `i` (a spacer belongs to its lead; a filler to the cell before).
    fn unit_slot(&self, units: &[usize], i: usize) -> usize {
        units.partition_point(|&u| u <= i).saturating_sub(1)
    }
}

fn first_char(grid: &Grid, cell: Cell) -> char {
    let mut s = String::new();
    grid.push_cell_text(cell, &mut s);
    s.chars().next().unwrap_or(' ')
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    Space,
    Delim(char),
    Word,
}

fn classify(c: char, separators: &str) -> Class {
    if c == ' ' || c == '\0' {
        Class::Space
    } else if separators.contains(c) || ('\u{2500}'..='\u{257F}').contains(&c) {
        Class::Delim(c)
    } else {
        Class::Word
    }
}

fn clamp_pos(grid: &Grid, p: Pos) -> Pos {
    Pos {
        line: p
            .line
            .clamp(grid.first_abs_line(), grid.end_abs_line().saturating_sub(1)),
        col: p.col.min(grid.cols() - 1),
    }
}

// ----- lookups -----

/// The word under `pos` as inclusive `(first cell, last cell)`, following soft wraps.
/// A run of blanks or of one repeated delimiter is a "word" too; any other delimiter is
/// a word of its own run. `separators` is e.g. [`DEFAULT_WORD_SEPARATORS`].
pub fn word_at(grid: &Grid, pos: Pos, separators: &str) -> Option<(Pos, Pos)> {
    let lg = Logical::load(grid, clamp_pos(grid, pos).line)?;
    let units = lg.units();
    let i = lg.index(clamp_pos(grid, pos))?;
    let at = lg.unit_slot(&units, i);
    let class = |k: usize| classify(first_char(grid, lg.cells[units[k]]), separators);
    let want = class(at);
    let (mut lo, mut hi) = (at, at);
    while lo > 0 && class(lo - 1) == want {
        lo -= 1;
    }
    while hi + 1 < units.len() && class(hi + 1) == want {
        hi += 1;
    }
    Some((lg.pos(units[lo]), lg.pos(lg.last_cell(units[hi]))))
}

/// The logical line under `pos`: from column 0 of its first row to the last column of its
/// last row (soft-wrapped rows are one line).
pub fn line_at(grid: &Grid, pos: Pos) -> Option<(Pos, Pos)> {
    let lg = Logical::load(grid, clamp_pos(grid, pos).line)?;
    Some((
        Pos {
            line: lg.first,
            col: 0,
        },
        Pos {
            line: lg.last_line(),
            col: lg.cols - 1,
        },
    ))
}

fn starts_with_ci(s: &[char], i: usize, pat: &str) -> bool {
    pat.chars()
        .enumerate()
        .all(|(k, p)| s.get(i + k).is_some_and(|c| c.to_ascii_lowercase() == p))
}

fn is_url_char(c: char) -> bool {
    !c.is_whitespace() && !c.is_control() && !"<>\"`{}|\\^".contains(c)
}

fn count(s: &[char], c: char) -> usize {
    s.iter().filter(|&&x| x == c).count()
}

/// End (exclusive) of the URL starting at `i`, or `None` when no URL starts there.
fn url_end(s: &[char], i: usize) -> Option<usize> {
    let boundary = i == 0 || !(s[i - 1].is_alphanumeric() || "_-./@%~".contains(s[i - 1]));
    if !boundary {
        return None;
    }
    let scheme = ["https://", "http://", "file://", "www."]
        .iter()
        .find(|p| starts_with_ci(s, i, p))?
        .len();
    let mut end = i + scheme;
    while end < s.len() && is_url_char(s[end]) {
        end += 1;
    }
    loop {
        let body = &s[i..end];
        let Some(&last) = body.last() else { break };
        let trim = match last {
            '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '*' => true,
            ')' => count(body, ')') > count(body, '('),
            ']' => count(body, ']') > count(body, '['),
            _ => false,
        };
        if !trim || end <= i + scheme {
            break;
        }
        end -= 1;
    }
    let tail = &s[i + scheme..end];
    let ok = if scheme == 4 {
        tail.first().is_some_and(|c| c.is_alphanumeric()) && tail.contains(&'.')
    } else {
        !tail.is_empty()
    };
    ok.then_some(end)
}

/// The URL (`http://`, `https://`, `file://` or `www.`) under `pos`, following soft wraps:
/// first cell, last cell (inclusive) and the text. `www.` URLs are returned as written;
/// the caller adds a scheme before opening them.
pub fn url_at(grid: &Grid, pos: Pos) -> Option<(Pos, Pos, String)> {
    let c = Chars::at(grid, pos)?;
    let (chars, slot_of, at) = (&c.chars, &c.slot_of, c.at);
    let mut i = 0;
    while i < chars.len() {
        match url_end(chars, i) {
            Some(end) if slot_of[i] <= at && at <= slot_of[end - 1] => {
                let (first, last) = c.span(i, end);
                return Some((first, last, chars[i..end].iter().collect()));
            }
            Some(_) if slot_of[i] > at => return None,
            Some(end) => i = end,
            None => i += 1,
        }
    }
    None
}

/// The characters of the logical line around a cell, and where each one lives.
struct Chars {
    lg: Logical,
    units: Vec<usize>,
    chars: Vec<char>,
    /// For each character, the index of the unit (cell) it belongs to.
    slot_of: Vec<usize>,
    /// The unit under the cell.
    at: usize,
}

impl Chars {
    fn at(grid: &Grid, pos: Pos) -> Option<Chars> {
        let pos = clamp_pos(grid, pos);
        let lg = Logical::load(grid, pos.line)?;
        let units = lg.units();
        let at = lg.unit_slot(&units, lg.index(pos)?);
        let (mut chars, mut slot_of) = (Vec::new(), Vec::new());
        let mut text = String::new();
        for (k, &u) in units.iter().enumerate() {
            text.clear();
            grid.push_cell_text(lg.cells[u], &mut text);
            for c in text.chars() {
                chars.push(c);
                slot_of.push(k);
            }
        }
        Some(Chars {
            lg,
            units,
            chars,
            slot_of,
            at,
        })
    }

    /// First and last cell of the characters `i..end`.
    fn span(&self, i: usize, end: usize) -> (Pos, Pos) {
        let first = self.lg.pos(self.units[self.slot_of[i]]);
        let last = self
            .lg
            .pos(self.lg.last_cell(self.units[self.slot_of[end - 1]]));
        (first, last)
    }
}

/// The `path:line` or `path:line:col` token under `pos` (see `shellui::parse_path_loc`),
/// following soft wraps: first cell, last cell (inclusive) and the text.
pub fn path_at(grid: &Grid, pos: Pos) -> Option<(Pos, Pos, String)> {
    let c = Chars::at(grid, pos)?;
    let i = c.slot_of.iter().position(|&s| s == c.at)?;
    if !is_path_char(c.chars[i]) {
        return None;
    }
    let (mut lo, mut hi) = (i, i + 1);
    while lo > 0 && is_path_char(c.chars[lo - 1]) {
        lo -= 1;
    }
    while hi < c.chars.len() && is_path_char(c.chars[hi]) {
        hi += 1;
    }
    // Brackets that wrap the token and the punctuation after it are not part of it.
    while lo < hi && "([{=".contains(c.chars[lo]) {
        lo += 1;
    }
    while hi > lo && ".,;:)]}".contains(c.chars[hi - 1]) {
        hi -= 1;
    }
    let text: String = c.chars.get(lo..hi)?.iter().collect();
    parse_path_loc(&text)?;
    if i < lo || i >= hi {
        return None;
    }
    let (first, last) = c.span(lo, hi);
    Some((first, last, text))
}

fn cell_at(grid: &Grid, pos: Pos) -> Option<Cell> {
    let mut buf = LineBuf::new();
    let (cells, _) = line(grid, &mut buf, pos.line)?;
    cells.get(pos.col).copied()
}

/// OSC 8 target of the cell at `pos`, if it belongs to a hyperlink.
pub fn hyperlink_at(grid: &Grid, pos: Pos) -> Option<&str> {
    let cell = cell_at(grid, pos)?;
    let id = grid.style(cell.style).link;
    grid.link(id).map(|l| l.uri.as_str())
}

/// Like [`hyperlink_at`] but also returns the extent of the link: the run of adjacent
/// cells (across soft wraps) with the same hyperlink.
pub fn hyperlink_span(grid: &Grid, pos: Pos) -> Option<(Pos, Pos, &str)> {
    let pos = clamp_pos(grid, pos);
    let lg = Logical::load(grid, pos.line)?;
    let i = lg.index(pos)?;
    let link_of = |k: usize| grid.style(lg.cells[k].style).link;
    let id = link_of(i);
    let uri = grid.link(id)?.uri.as_str();
    let (mut lo, mut hi) = (i, i);
    while lo > 0 && link_of(lo - 1) == id {
        lo -= 1;
    }
    while hi + 1 < lg.cells.len() && link_of(hi + 1) == id {
        hi += 1;
    }
    Some((lg.pos(lo), lg.pos(hi), uri))
}

// ----- the selection -----

/// FNV-1a over the text of row `abs` (trailing default blanks of a hard line ignored).
fn row_hash(grid: &Grid, abs: u64, text: &mut String) -> Option<u64> {
    let mut buf = LineBuf::new();
    let (cells, wrapped) = line(grid, &mut buf, abs)?;
    let mut end = cells.len();
    if !wrapped {
        while end > 0 && cells[end - 1].is_default_blank() {
            end -= 1;
        }
    }
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut feed = |b: u8| {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    };
    text.clear();
    for &c in &cells[..end] {
        grid.push_cell_text(c, text);
        text.push('\u{1}');
    }
    text.bytes().for_each(&mut feed);
    feed(u8::from(wrapped));
    Some(h)
}

/// A selection in absolute coordinates. See the module docs.
#[derive(Clone, Debug)]
pub struct Selection {
    active: bool,
    mode: SelectionMode,
    separators: String,
    origin: Pos,
    /// Extent of the unit that was clicked, and of the unit under the pointer.
    anchor: (Pos, Pos),
    head: (Pos, Pos),
    moved: bool,
    start: Pos,
    end: Pos,
    cols: usize,
    epoch: u64,
    alt: bool,
    /// Text fingerprints of the selected rows that were live when the selection last changed.
    live: Vec<(u64, u64)>,
}

impl Default for Selection {
    fn default() -> Self {
        Selection::new()
    }
}

impl Selection {
    pub fn new() -> Selection {
        let zero = Pos { line: 0, col: 0 };
        Selection {
            active: false,
            mode: SelectionMode::Simple,
            separators: DEFAULT_WORD_SEPARATORS.to_string(),
            origin: zero,
            anchor: (zero, zero),
            head: (zero, zero),
            moved: false,
            start: zero,
            end: zero,
            cols: 1,
            epoch: 0,
            alt: false,
            live: Vec::new(),
        }
    }

    /// Characters that end a word in `Word` mode (the default is [`DEFAULT_WORD_SEPARATORS`]).
    pub fn set_word_separators(&mut self, separators: &str) {
        self.separators = separators.to_string();
    }

    pub fn word_separators(&self) -> &str {
        &self.separators
    }

    /// Begins a selection at `pos` (a click). In `Word` / `Line` mode the unit under `pos`
    /// is selected at once.
    pub fn start(&mut self, grid: &Grid, pos: Pos, mode: SelectionMode) {
        let p = clamp_pos(grid, pos);
        let unit = self.unit_at(grid, p, mode);
        self.active = true;
        self.mode = mode;
        self.origin = p;
        self.anchor = unit;
        self.head = unit;
        self.moved = false;
        self.cols = grid.cols();
        self.epoch = grid.resize_epoch();
        self.alt = grid.is_alt_screen();
        self.resolve(grid);
    }

    /// Moves the free end to `pos` (a drag). Ignored when there is no selection.
    pub fn update(&mut self, grid: &Grid, pos: Pos) {
        if !self.active {
            return;
        }
        let p = clamp_pos(grid, pos);
        self.head = self.unit_at(grid, p, self.mode);
        self.moved |= p != self.origin;
        self.resolve(grid);
    }

    /// Shift-click: moves the end of the selection that is closest to `pos`, keeping the
    /// other one (in `Block` mode the corner opposite to `pos`). Starts a char-wise
    /// selection when there is none. In `Word` / `Line` mode the new end snaps to whole
    /// words / lines.
    pub fn extend(&mut self, grid: &Grid, pos: Pos) {
        if !self.active || self.epoch != grid.resize_epoch() {
            self.start(grid, pos, SelectionMode::Simple);
            self.moved = true;
            return;
        }
        let p = clamp_pos(grid, pos);
        let (s, e) = (self.start, self.end);
        let index = |q: Pos| q.line as i128 * self.cols as i128 + q.col as i128;
        let keep_end = index(p) < (index(s) + index(e)) / 2;
        let fixed = if self.mode == SelectionMode::Block {
            Pos {
                line: if p.line <= (s.line + e.line) / 2 {
                    e.line
                } else {
                    s.line
                },
                col: if p.col <= (s.col + e.col) / 2 {
                    e.col
                } else {
                    s.col
                },
            }
        } else if keep_end {
            e
        } else {
            s
        };
        self.anchor = (fixed, fixed);
        self.origin = fixed;
        self.moved = true;
        self.update(grid, p);
    }

    /// Selects everything stored (scrollback and screen) as a char-wise selection.
    pub fn select_all(&mut self, grid: &Grid) {
        let first = Pos {
            line: grid.first_abs_line(),
            col: 0,
        };
        let last = Pos {
            line: grid.end_abs_line() - 1,
            col: grid.cols() - 1,
        };
        self.start(grid, first, SelectionMode::Simple);
        self.update(grid, last);
    }

    pub fn clear(&mut self) {
        self.active = false;
        self.live.clear();
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    /// True when nothing is selected: no selection, or a click without a drag in
    /// `Simple` / `Block` mode.
    pub fn is_empty(&self) -> bool {
        !self.active
            || (matches!(self.mode, SelectionMode::Simple | SelectionMode::Block) && !self.moved)
    }

    pub fn mode(&self) -> SelectionMode {
        self.mode
    }

    /// First and last selected cell (inclusive, ordered). For `Block` they are the opposite
    /// corners of the rectangle (top-left and bottom-right).
    pub fn range(&self) -> Option<(Pos, Pos)> {
        self.active.then_some((self.start, self.end))
    }

    /// Inclusive column range selected on absolute line `line`, for drawing a row.
    pub fn col_range(&self, line: u64) -> Option<(usize, usize)> {
        if !self.active || line < self.start.line || line > self.end.line {
            return None;
        }
        if self.mode == SelectionMode::Block {
            return Some((self.start.col, self.end.col));
        }
        let lo = if line == self.start.line {
            self.start.col
        } else {
            0
        };
        let hi = if line == self.end.line {
            self.end.col
        } else {
            self.cols - 1
        };
        Some((lo, hi))
    }

    /// True when the cell at `pos` is selected (for drawing the highlight).
    pub fn contains(&self, pos: Pos) -> bool {
        self.col_range(pos.line)
            .is_some_and(|(lo, hi)| (lo..=hi).contains(&pos.col))
    }

    /// Clears the selection when its lines were evicted, the screen was resized, or the text
    /// of a selected live row changed. Returns whether a selection remains.
    pub fn validate(&mut self, grid: &Grid) -> bool {
        if !self.active {
            return false;
        }
        let mut ok = self.epoch == grid.resize_epoch()
            && self.alt == grid.is_alt_screen()
            && self.start.line >= grid.first_abs_line()
            && self.end.line < grid.end_abs_line();
        if ok {
            let mut text = String::new();
            ok = self
                .live
                .iter()
                .all(|&(abs, h)| row_hash(grid, abs, &mut text) == Some(h));
        }
        if !ok {
            self.clear();
        }
        ok
    }

    fn unit_at(&self, grid: &Grid, p: Pos, mode: SelectionMode) -> (Pos, Pos) {
        match mode {
            SelectionMode::Word => word_at(grid, p, &self.separators),
            SelectionMode::Line => line_at(grid, p),
            _ => None,
        }
        .unwrap_or_else(|| snap_cell(grid, p))
    }

    fn resolve(&mut self, grid: &Grid) {
        let (a, h) = (self.anchor, self.head);
        if self.mode == SelectionMode::Block {
            let (l0, l1) = (a.0.line.min(h.0.line), a.0.line.max(h.0.line));
            let (c0, c1) = (a.0.col.min(h.0.col), a.1.col.max(h.1.col));
            self.start = Pos { line: l0, col: c0 };
            self.end = Pos { line: l1, col: c1 };
        } else {
            self.start = a.0.min(h.0);
            self.end = a.1.max(h.1);
        }
        self.cols = grid.cols();
        self.live.clear();
        let mut text = String::new();
        let from = self.start.line.max(grid.screen_top_abs());
        for abs in from..=self.end.line.min(grid.end_abs_line() - 1) {
            if let Some(h) = row_hash(grid, abs, &mut text) {
                self.live.push((abs, h));
            }
        }
    }

    /// The selected text: soft-wrapped rows joined, hard lines separated by `eol`, trailing
    /// blanks of a hard line trimmed, wide spacers and wrap fillers skipped, clusters kept.
    /// In `Block` mode every row is a line of its own. Empty without a selection.
    pub fn text(&self, grid: &Grid, eol: LineEnding) -> String {
        if !self.active {
            return String::new();
        }
        let mut out = String::new();
        let mut buf = LineBuf::new();
        let mut row = Vec::new();
        let mut wrapped = fill_row(grid, &mut buf, self.start.line, &mut row);
        for abs in self.start.line..=self.end.line {
            let last = abs == self.end.line;
            let (mut lo, hi) = self.col_range(abs).unwrap_or((0, 0));
            if lo > 0 && row.get(lo).is_some_and(|c| c.is_spacer()) {
                lo -= 1;
            }
            let mut piece = String::new();
            if wrapped.is_some() {
                for &cell in row.iter().take(hi + 1).skip(lo) {
                    grid.push_cell_text(cell, &mut piece);
                }
            }
            if wrapped == Some(true) && !last && self.mode != SelectionMode::Block {
                out.push_str(&piece);
            } else {
                out.push_str(piece.trim_end_matches(' '));
                if !last {
                    out.push_str(eol.as_str());
                }
            }
            if !last {
                wrapped = fill_row(grid, &mut buf, abs + 1, &mut row);
            }
        }
        out
    }
}

/// A single character as `(lead, last cell)`: a spacer snaps to its lead, a wide lead
/// extends over its spacer.
fn snap_cell(grid: &Grid, p: Pos) -> (Pos, Pos) {
    let mut lead = p;
    if let Some(c) = cell_at(grid, p) {
        if c.is_spacer() && p.col > 0 {
            lead.col -= 1;
        }
    }
    let mut last = lead;
    if cell_at(grid, lead).is_some_and(|c| c.is_wide()) && lead.col + 1 < grid.cols() {
        last.col += 1;
    }
    (lead, last)
}

#[cfg(test)]
mod tests;
