//! Cell grid, cursor and terminal modes; cells are at most 8 bytes.
//!
//! `Grid` holds the whole visible state of a terminal session: the main and
//! alternate screens, the cursor, modes, the style and cluster tables and the
//! scrollback. The VT handler (`vt::handler`) drives it; the renderer only reads it.
//!
//! Cell layout: `ch` keeps the code point in the low 21 bits (or a cluster id when
//! `CLUSTER` is set) and flag bits above; `style` indexes the [`StyleTable`].
//! Wide characters occupy two cells: a lead with `WIDE` and a `SPACER` after it.
//! Combining marks and ZWJ sequences live in a per-grid cluster table, so a cell
//! stays 8 bytes.

use crate::core::graphics::Graphics;
use crate::core::input::MouseEncoding as InputMouseEncoding;
use crate::core::scrollback::{LineBuf, Scrollback};
use crate::core::style::{Color, FastMap, Style, StyleTable};
use crate::core::vt::kitty::{self, KittyFlags};
use crate::core::width::char_width;

pub const CELL_WIDE: u32 = 1 << 21;
pub const CELL_SPACER: u32 = 1 << 22;
pub const CELL_CLUSTER: u32 = 1 << 23;
/// A blank left at the end of a soft-wrapped row because the wide character that follows
/// did not fit. It shows nothing and is not part of the text of the line.
pub const CELL_PAD: u32 = 1 << 24;
const CP_MASK: u32 = (1 << 21) - 1;
const ZWJ: char = '\u{200D}';
/// Longest cluster (base plus combining marks) kept for one cell.
const MAX_CLUSTER_CHARS: usize = 16;
const MAX_LINKS: usize = 4096;
/// Longest OSC 8 target kept (VTE and the terminal of Microsoft stop at 2083; a longer one is not a
/// link, and four thousand of 1 MiB each would be 4 GB).
pub(crate) const MAX_LINK_URI: usize = 8192;
/// Longest `id=` of an OSC 8 target.
pub(crate) const MAX_LINK_ID: usize = 256;
/// The hyperlink table is compacted once it passes this many entries (see `collect_garbage`).
const LINK_GC_MIN: usize = 2048;
const GC_MIN_TABLE: usize = 8192;
pub const DEFAULT_SCROLLBACK_LINES: usize = 10_000;

mod images;
mod marks;
mod reflow;

use marks::ShellMarks;
pub use marks::{CommandFinished, CommandStarted, MarkKind, MAX_MARKS};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Cell {
    pub ch: u32,
    pub style: u32,
}

impl Cell {
    #[inline(always)]
    const fn from_byte(b: u8, style: u32) -> Cell {
        Cell {
            ch: b as u32,
            style,
        }
    }

    pub const fn new(c: char, style: u32) -> Cell {
        Cell {
            ch: c as u32,
            style,
        }
    }

    pub const fn blank(style: u32) -> Cell {
        Cell::new(' ', style)
    }

    const fn spacer(style: u32) -> Cell {
        Cell {
            ch: CELL_SPACER | ' ' as u32,
            style,
        }
    }

    pub const fn is_wide(self) -> bool {
        self.ch & CELL_WIDE != 0
    }

    pub const fn is_spacer(self) -> bool {
        self.ch & CELL_SPACER != 0
    }

    pub const fn is_cluster(self) -> bool {
        self.ch & CELL_CLUSTER != 0
    }

    /// The filler of a wide character moved to the next row (see [`CELL_PAD`]).
    pub const fn is_pad(self) -> bool {
        self.ch & CELL_PAD != 0
    }

    const fn pad(style: u32) -> Cell {
        Cell {
            ch: CELL_PAD | ' ' as u32,
            style,
        }
    }

    /// Code point, or the cluster id when `is_cluster()`.
    pub const fn payload(self) -> u32 {
        self.ch & CP_MASK
    }

    /// A plain space in the default style.
    pub const fn is_default_blank(self) -> bool {
        self.ch == ' ' as u32 && self.style == 0
    }
}

#[derive(Clone, Debug)]
pub struct Row {
    pub cells: Vec<Cell>,
    /// The line continues on the next row (it was soft-wrapped, not ended by a newline).
    pub wrapped: bool,
}

impl Row {
    fn blank(cols: usize, style: u32) -> Row {
        Row {
            cells: vec![Cell::blank(style); cols],
            wrapped: false,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Cursor {
    pub row: usize,
    pub col: usize,
    /// The last column was written and the next printable wraps first (DECAWM "last column flag").
    pub pending_wrap: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum CursorShape {
    #[default]
    Block,
    Underline,
    Bar,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum MouseMode {
    #[default]
    Off,
    /// `?9`: press only.
    X10,
    /// `?1000`: press and release.
    Normal,
    /// `?1002`: plus drag.
    Button,
    /// `?1003`: all motion.
    Any,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum MouseEncoding {
    #[default]
    X10,
    /// `?1005`
    Utf8,
    /// `?1006`
    Sgr,
    /// `?1015`
    Urxvt,
}

/// Terminal modes the host needs to know about.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Modes {
    /// DECAWM (`?7`), on by default.
    pub autowrap: bool,
    /// DECOM (`?6`).
    pub origin: bool,
    /// IRM (`CSI 4 h`).
    pub insert: bool,
    /// LNM (`CSI 20 h`): LF also returns the carriage.
    pub newline: bool,
    /// DECTCEM (`?25`), on by default.
    pub cursor_visible: bool,
    pub cursor_blink: bool,
    pub cursor_shape: CursorShape,
    /// DECCKM (`?1`).
    pub app_cursor_keys: bool,
    /// DECKPAM / DECKPNM.
    pub app_keypad: bool,
    pub mouse: MouseMode,
    pub mouse_encoding: MouseEncoding,
    /// `?1016`: the reports use pixel coordinates (`mouse_encoding` is then `Sgr`).
    pub mouse_pixels: bool,
    pub bracketed_paste: bool,
    /// `?9001`: keys are reported as key events with virtual key, scan code and control-key
    /// state (`core::input::win32_input`). One mode for both screens; DECSTR leaves it alone
    /// (the console host asks for it once, at start-up).
    pub win32_input: bool,
    /// Synchronized output (`?2026`).
    pub sync_output: bool,
    pub focus_events: bool,
    /// DECSCNM (`?5`).
    pub reverse_video: bool,
    /// `?1007`: wheel scrolls the alt screen as arrow keys.
    pub alt_scroll: bool,
}

impl Modes {
    /// The mouse coordinate format as the input encoder names it: every grid format has a
    /// counterpart there (urxvt `?1015` and pixels `?1016` included).
    pub fn input_mouse_encoding(&self) -> InputMouseEncoding {
        match self.mouse_encoding {
            MouseEncoding::X10 => InputMouseEncoding::Default,
            MouseEncoding::Utf8 => InputMouseEncoding::Utf8,
            MouseEncoding::Sgr if self.mouse_pixels => InputMouseEncoding::SgrPixels,
            MouseEncoding::Sgr => InputMouseEncoding::Sgr,
            MouseEncoding::Urxvt => InputMouseEncoding::Urxvt,
        }
    }
}

impl Default for Modes {
    fn default() -> Self {
        Modes {
            autowrap: true,
            origin: false,
            insert: false,
            newline: false,
            cursor_visible: true,
            cursor_blink: true,
            cursor_shape: CursorShape::Block,
            app_cursor_keys: false,
            app_keypad: false,
            mouse: MouseMode::Off,
            mouse_encoding: MouseEncoding::X10,
            mouse_pixels: false,
            bracketed_paste: false,
            win32_input: false,
            sync_output: false,
            focus_events: false,
            reverse_video: false,
            alt_scroll: false,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Charset {
    #[default]
    Ascii,
    /// DEC Special Graphics (line drawing).
    Graphics,
}

/// DEC Special Graphics glyphs for 0x5F..=0x7E.
const GRAPHICS: [char; 32] = [
    '\u{A0}', '\u{25C6}', '\u{2592}', '\u{2409}', '\u{240C}', '\u{240D}', '\u{240A}', '\u{B0}',
    '\u{B1}', '\u{2424}', '\u{240B}', '\u{2518}', '\u{2510}', '\u{250C}', '\u{2514}', '\u{253C}',
    '\u{23BA}', '\u{23BB}', '\u{2500}', '\u{23BC}', '\u{23BD}', '\u{251C}', '\u{2524}', '\u{2534}',
    '\u{252C}', '\u{2502}', '\u{2264}', '\u{2265}', '\u{3C0}', '\u{2260}', '\u{A3}', '\u{B7}',
];

/// State saved by DECSC / `CSI s` and restored by DECRC / `CSI u`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SavedCursor {
    row: usize,
    col: usize,
    pending_wrap: bool,
    pen: Style,
    origin: bool,
    charsets: [Charset; 2],
    gl: usize,
}

/// OSC 8 hyperlink target.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Link {
    pub id: String,
    pub uri: String,
}

/// An OSC 52 request for the platform layer. `data` is the base64 payload,
/// or `"?"` for a query.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ClipboardRequest {
    pub selection: String,
    pub data: String,
}

#[derive(Clone, Debug, Default)]
struct ClusterTable {
    items: Vec<String>,
    map: FastMap<String, u32>,
}

impl ClusterTable {
    fn intern(&mut self, s: &str) -> Option<u32> {
        if let Some(&id) = self.map.get(s) {
            return Some(id);
        }
        let id = self.items.len() as u32;
        if id >= CP_MASK {
            return None;
        }
        self.items.push(s.to_string());
        self.map.insert(s.to_string(), id);
        Some(id)
    }
}

pub struct Grid {
    pub(crate) cols: usize,
    pub(crate) rows: usize,
    pub(crate) main: Vec<Row>,
    pub(crate) alt: Vec<Row>,
    pub(crate) alt_active: bool,
    pub(crate) cur: Cursor,
    /// DECSC slots, one per screen (main, alternate).
    pub(crate) saved: [Option<SavedCursor>; 2],
    /// Kitty keyboard flags and their stack, one per screen (main, alternate).
    pub(crate) kitty: [KittyFlags; 2],
    /// Scroll region, inclusive row indices.
    pub(crate) top: usize,
    pub(crate) bottom: usize,
    tabs: Vec<bool>,
    pub(crate) pen: Style,
    pen_id: u32,
    erase_id: u32,
    pub(crate) styles: StyleTable,
    clusters: ClusterTable,
    pub(crate) links: Vec<Link>,
    pub(crate) charsets: [Charset; 2],
    pub(crate) gl: usize,
    pub modes: Modes,
    pub(crate) scrollback: Scrollback,
    /// Lines the view is scrolled back from the live screen (main screen only).
    display_offset: usize,
    dirty: Vec<u64>,
    resize_epoch: u64,
    /// Absolute number of the first scrollback line that is already laid out for the
    /// current width; older lines wait for `reflow_step` (see `reflow.rs`).
    reflow_end: u64,
    /// Scrollback rows a resize rewraps right away (see `reflow.rs`).
    eager_rows: usize,
    pub(crate) last_char: Option<char>,
    gc_limit: usize,
    /// Size of the hyperlink table that triggers the next compaction.
    link_gc_at: usize,
    /// New links refused since the last compaction because the table was full.
    link_refused: u32,
    /// Refusals needed to try a compaction again after one that freed (almost) nothing.
    link_refuse_gate: u32,
    /// Bytes the platform must write back to the PTY (DSR, DA, ...).
    pub pending_responses: Vec<u8>,
    pub title: String,
    pub title_changed: bool,
    /// Number of BEL characters received since the host last reset it.
    pub bell_count: u32,
    pub clipboard_requests: Vec<ClipboardRequest>,
    /// OSC 133 shell-integration marks (main screen only, see `marks.rs`).
    pub(crate) marks: ShellMarks,
    /// Commands whose output started (OSC 133 `C`) since the host last drained the queue.
    pub command_started: Vec<CommandStarted>,
    /// Commands that ended (OSC 133 `D`) since the host last drained the queue.
    pub command_finished: Vec<CommandFinished>,
    /// Working directory reported by the shell (OSC 7, OSC 9;9), as a native path.
    pub cwd: Option<String>,
    /// Host of the OSC 7 URL that set `cwd` (`None` for no host or `localhost`).
    pub cwd_host: Option<String>,
    /// Set when `cwd` changed; the host clears it.
    pub cwd_changed: bool,
    /// Desktop notifications requested with OSC 9 and OSC 777; the host drains the queue.
    pub notifications: Vec<Notification>,
    pub(crate) local_host: String,
    /// Inline images (kitty graphics protocol and sixel); empty until one arrives.
    pub gfx: Graphics,
}

/// A desktop notification requested by the program (OSC 9 text or OSC 777;notify).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Notification {
    /// Empty for OSC 9, which only has a body.
    pub title: String,
    pub body: String,
}

/// Ascending dirty row numbers, found a word of the bitmap at a time.
struct DirtyRows<'a> {
    words: &'a [u64],
    word: usize,
    bits: u64,
    rows: usize,
}

impl Iterator for DirtyRows<'_> {
    type Item = usize;

    fn next(&mut self) -> Option<usize> {
        while self.bits == 0 {
            self.word += 1;
            self.bits = *self.words.get(self.word)?;
        }
        let row = self.word * 64 + self.bits.trailing_zeros() as usize;
        self.bits &= self.bits - 1;
        // Bits past the last row (kept set by `mark_all_dirty`) are not rows.
        (row < self.rows).then_some(row)
    }
}

fn default_tabs(cols: usize) -> Vec<bool> {
    (0..cols).map(|i| i % 8 == 0).collect()
}

/// `cells.fill(cell)`, four cells a step so that it stays unrolled whatever the optimization
/// level (the plain `fill` is only vectorized by `opt-level = 2` and up).
#[inline(always)]
fn fill_cells(cells: &mut [Cell], cell: Cell) {
    let mut chunks = cells.chunks_exact_mut(4);
    for c in &mut chunks {
        c[0] = cell;
        c[1] = cell;
        c[2] = cell;
        c[3] = cell;
    }
    for c in chunks.into_remainder() {
        *c = cell;
    }
}

/// Restores the wide-character invariant: every lead is followed by its spacer and
/// every spacer follows a lead; leftover halves become blanks (keeping their style).
#[inline(always)]
pub(crate) fn fix_wide(cells: &mut [Cell]) {
    for i in 0..cells.len() {
        let c = cells[i];
        let ok = if c.is_spacer() {
            i > 0 && cells[i - 1].is_wide() && !cells[i - 1].is_spacer()
        } else if c.is_wide() {
            i + 1 < cells.len() && cells[i + 1].is_spacer()
        } else {
            true
        };
        if !ok {
            cells[i] = Cell::blank(c.style);
        }
    }
}

/// Blanks the partner half of a wide character before cell `i` is overwritten.
#[inline(always)]
fn clear_fragment(cells: &mut [Cell], i: usize) {
    let c = cells[i];
    if c.is_spacer() {
        if i > 0 {
            cells[i - 1] = Cell::blank(cells[i - 1].style);
        }
    } else if c.is_wide() && i + 1 < cells.len() {
        cells[i + 1] = Cell::blank(cells[i + 1].style);
    }
}

impl Grid {
    pub fn new(cols: usize, rows: usize) -> Grid {
        let cols = cols.max(1);
        let rows = rows.max(1);
        let blank = |_| Row::blank(cols, 0);
        let mut grid = Grid {
            cols,
            rows,
            main: (0..rows).map(blank).collect(),
            alt: (0..rows).map(blank).collect(),
            alt_active: false,
            cur: Cursor::default(),
            saved: [None, None],
            kitty: Default::default(),
            top: 0,
            bottom: rows - 1,
            tabs: default_tabs(cols),
            pen: Style::default(),
            pen_id: 0,
            erase_id: 0,
            styles: StyleTable::new(),
            clusters: ClusterTable::default(),
            links: Vec::new(),
            charsets: [Charset::Ascii; 2],
            gl: 0,
            modes: Modes::default(),
            scrollback: Scrollback::new(DEFAULT_SCROLLBACK_LINES),
            display_offset: 0,
            dirty: Vec::new(),
            resize_epoch: 0,
            reflow_end: 0,
            eager_rows: reflow::DEFAULT_EAGER_ROWS,
            last_char: None,
            gc_limit: GC_MIN_TABLE,
            link_gc_at: LINK_GC_MIN,
            link_refused: 0,
            link_refuse_gate: 1,
            pending_responses: Vec::new(),
            title: String::new(),
            title_changed: false,
            bell_count: 0,
            clipboard_requests: Vec::new(),
            marks: ShellMarks::default(),
            command_started: Vec::new(),
            command_finished: Vec::new(),
            cwd: None,
            cwd_host: None,
            cwd_changed: false,
            notifications: Vec::new(),
            local_host: String::new(),
            gfx: Graphics::new(),
        };
        grid.mark_all_dirty();
        grid
    }

    // ----- read access -----

    pub fn cols(&self) -> usize {
        self.cols
    }

    pub fn rows(&self) -> usize {
        self.rows
    }

    pub fn cursor(&self) -> Cursor {
        self.cur
    }

    pub fn is_alt_screen(&self) -> bool {
        self.alt_active
    }

    /// Kitty keyboard protocol flags in effect on the active screen.
    pub fn kitty_flags(&self) -> u8 {
        self.kitty[usize::from(self.alt_active)].current()
    }

    /// Scroll region as inclusive `(top, bottom)` row indices.
    pub fn scroll_region(&self) -> (usize, usize) {
        (self.top, self.bottom)
    }

    pub fn row(&self, r: usize) -> &Row {
        &self.screen()[r]
    }

    pub fn cell(&self, row: usize, col: usize) -> Cell {
        self.screen()[row].cells[col]
    }

    pub fn style(&self, id: u32) -> &Style {
        self.styles.get(id)
    }

    /// Hyperlink for `Style::link` (1-based).
    pub fn link(&self, id: u32) -> Option<&Link> {
        (id as usize).checked_sub(1).and_then(|i| self.links.get(i))
    }

    /// Counts size changes. Absolute line numbers and cell positions saved before a change
    /// of the screen size mean something else afterwards (rows are rewrapped).
    pub fn resize_epoch(&self) -> u64 {
        self.resize_epoch
    }

    pub fn scrollback(&self) -> &Scrollback {
        &self.scrollback
    }

    pub fn set_scrollback_limit(&mut self, lines: usize) {
        self.scrollback.set_limit(lines);
        self.prune_marks();
        if self.display_offset > self.scrollback.len() {
            self.display_offset = self.scrollback.len();
            self.mark_all_dirty();
        }
    }

    /// Applies `[graphics]`: whether programs may show images, and the memory for their pixels.
    pub fn set_graphics(&mut self, enabled: bool, memory_mb: usize) {
        self.gfx.set_enabled(enabled);
        self.gfx.set_memory_mb(memory_mb);
        self.mark_all_dirty();
    }

    // ----- viewport (scrolled-back view) -----
    //
    // Absolute line numbers: the oldest stored scrollback line is `first_abs_line()`, the
    // top row of the live screen is `screen_top_abs()`, and they never change meaning as
    // output arrives. `dirty_rows()` is expressed in *viewport* rows: when the view is
    // scrolled back, a change to screen row `r` dirties viewport row `r + display_offset()`.

    /// Lines the view is scrolled back (0 = following the live screen; always 0 on the alt screen).
    pub fn display_offset(&self) -> usize {
        if self.alt_active {
            0
        } else {
            self.display_offset
        }
    }

    /// Scrolls the view by `delta` lines; positive goes toward older lines.
    pub fn scroll_display(&mut self, delta: isize) {
        let target = self.display_offset().saturating_add_signed(delta);
        self.set_display_offset(target);
    }

    /// Sets the offset, clamped to the stored history. No-op on the alternate screen.
    pub fn set_display_offset(&mut self, offset: usize) {
        if self.alt_active {
            return;
        }
        let offset = offset.min(self.scrollback.len());
        if offset != self.display_offset {
            self.display_offset = offset;
            self.mark_all_dirty();
        }
    }

    pub fn scroll_to_bottom(&mut self) {
        self.set_display_offset(0);
    }

    /// Absolute number of the oldest line that can be shown.
    pub fn first_abs_line(&self) -> u64 {
        self.scrollback.first_abs()
    }

    /// Absolute number of the top row of the live screen.
    pub fn screen_top_abs(&self) -> u64 {
        self.scrollback.end_abs()
    }

    /// One past the absolute number of the last live row.
    pub fn end_abs_line(&self) -> u64 {
        self.scrollback.end_abs() + self.rows as u64
    }

    /// Absolute number of the line shown at the top of the viewport.
    pub fn view_top_abs(&self) -> u64 {
        self.scrollback.end_abs() - self.display_offset() as u64
    }

    /// Scrolls so that absolute line `abs` is visible, near the middle when it was off screen.
    pub fn scroll_to_abs_line(&mut self, abs: u64) {
        if self.alt_active || abs >= self.screen_top_abs() {
            self.scroll_to_bottom();
            return;
        }
        let top = self.view_top_abs();
        if abs >= top && abs < top + self.rows as u64 {
            return;
        }
        let above = (self.rows / 2) as u64;
        let want_top = abs.saturating_sub(above).max(self.first_abs_line());
        let offset = (self.screen_top_abs() - want_top) as usize;
        self.set_display_offset(offset);
    }

    /// Viewport row `r` (0 = top): cells and whether the row is soft-wrapped. Rows from the
    /// scrollback are decoded into `buf` and padded or cut to the screen width; live rows
    /// are borrowed from the screen.
    pub fn view_row<'a>(&'a self, r: usize, buf: &'a mut LineBuf) -> (&'a [Cell], bool) {
        let hist = self.scrollback.len();
        let p = hist - self.display_offset() + r;
        if p >= hist {
            let row = self.row((p - hist).min(self.rows - 1));
            return (&row.cells, row.wrapped);
        }
        if !self.scrollback.get_line(p, buf) {
            buf.cells.clear();
            buf.wrapped = false;
        }
        if buf.cells.len() != self.cols {
            buf.cells.resize(self.cols, Cell::blank(0));
            fix_wide(&mut buf.cells);
        }
        (&buf.cells, buf.wrapped)
    }

    /// Viewport row where the cursor is drawn, or `None` when it is scrolled out of view.
    pub fn cursor_view_row(&self) -> Option<usize> {
        let r = self.cur.row + self.display_offset();
        (r < self.rows).then_some(r)
    }

    /// Keeps the view anchored after `added` lines entered the scrollback.
    fn anchor_view(&mut self, added: u64) {
        if self.display_offset == 0 || added == 0 {
            return;
        }
        let want = self.display_offset.saturating_add(added as usize);
        self.display_offset = want.min(self.scrollback.len());
        if want > self.scrollback.len() {
            self.mark_all_dirty();
        }
    }

    /// Appends the text shown in `cell` (base character plus combining marks) to `out`.
    /// Spacer and wrap-filler cells add nothing.
    pub fn push_cell_text(&self, cell: Cell, out: &mut String) {
        if cell.is_spacer() || cell.is_pad() {
            return;
        }
        if cell.is_cluster() {
            if let Some(s) = self.clusters.items.get(cell.payload() as usize) {
                out.push_str(s);
            }
        } else {
            out.push(char::from_u32(cell.payload()).unwrap_or(' '));
        }
    }

    pub fn style_table_len(&self) -> usize {
        self.styles.len()
    }

    // ----- dirty tracking -----

    /// Marks screen row `row` as changed (mapped to its viewport row when scrolled back).
    #[inline(always)]
    pub fn mark_dirty(&mut self, row: usize) {
        let row = row + self.display_offset();
        if let Some(w) = self.dirty.get_mut(row / 64) {
            *w |= 1 << (row % 64);
        }
    }

    /// Marks screen rows `top..=bottom` as changed (a scroll or line insert/delete).
    #[inline(always)]
    pub(crate) fn mark_dirty_range(&mut self, top: usize, bottom: usize) {
        let offset = self.display_offset();
        for row in top + offset..=bottom + offset {
            if let Some(w) = self.dirty.get_mut(row / 64) {
                *w |= 1 << (row % 64);
            }
        }
    }

    pub fn mark_all_dirty(&mut self) {
        self.dirty.clear();
        self.dirty.resize(self.rows.div_ceil(64), u64::MAX);
    }

    pub fn is_dirty(&self, row: usize) -> bool {
        self.dirty
            .get(row / 64)
            .is_some_and(|w| w & (1 << (row % 64)) != 0)
    }

    pub fn dirty_rows(&self) -> impl Iterator<Item = usize> + '_ {
        DirtyRows {
            words: &self.dirty,
            word: 0,
            bits: self.dirty.first().copied().unwrap_or(0),
            rows: self.rows,
        }
    }

    pub fn any_dirty(&self) -> bool {
        self.dirty_rows().next().is_some()
    }

    pub fn clear_dirty(&mut self) {
        self.dirty.iter_mut().for_each(|w| *w = 0);
    }

    // ----- internals -----

    fn screen(&self) -> &Vec<Row> {
        if self.alt_active {
            &self.alt
        } else {
            &self.main
        }
    }

    fn screen_mut(&mut self) -> &mut Vec<Row> {
        if self.alt_active {
            &mut self.alt
        } else {
            &mut self.main
        }
    }

    fn blank(&self) -> Cell {
        Cell::blank(self.erase_id)
    }

    /// Re-interns the pen after an SGR / OSC 8 change. Erased cells get only its background (BCE).
    #[inline(always)]
    pub(crate) fn sync_pen(&mut self) {
        self.pen_id = self.styles.intern(self.pen);
        self.erase_id = if self.pen.bg == Color::Default {
            0
        } else {
            self.styles.intern(Style {
                bg: self.pen.bg,
                ..Style::default()
            })
        };
    }

    // ----- cursor movement -----

    /// Absolute move in screen coordinates, clamped; clears the pending wrap.
    pub(crate) fn move_to(&mut self, row: usize, col: usize) {
        self.cur.row = row.min(self.rows - 1);
        self.cur.col = col.min(self.cols - 1);
        self.cur.pending_wrap = false;
    }

    /// CUP: 0-based `row`/`col`, relative to the scroll region when DECOM is on.
    pub(crate) fn move_to_origin_relative(&mut self, row: usize, col: usize) {
        let (base, limit) = if self.modes.origin {
            (self.top, self.bottom)
        } else {
            (0, self.rows - 1)
        };
        self.move_to(base.saturating_add(row).min(limit), col);
    }

    pub(crate) fn home(&mut self) {
        let row = if self.modes.origin { self.top } else { 0 };
        self.move_to(row, 0);
    }

    /// CUU: stops at the top margin when starting inside the scroll region.
    pub(crate) fn cursor_up(&mut self, n: usize) {
        let floor = if self.cur.row >= self.top {
            self.top
        } else {
            0
        };
        self.cur.row = self.cur.row.saturating_sub(n).max(floor);
        self.cur.pending_wrap = false;
    }

    /// CUD: stops at the bottom margin when starting inside the scroll region.
    pub(crate) fn cursor_down(&mut self, n: usize) {
        let ceil = if self.cur.row <= self.bottom {
            self.bottom
        } else {
            self.rows - 1
        };
        self.cur.row = self.cur.row.saturating_add(n).min(ceil);
        self.cur.pending_wrap = false;
    }

    pub(crate) fn cursor_forward(&mut self, n: usize) {
        self.cur.col = self.cur.col.saturating_add(n).min(self.cols - 1);
        self.cur.pending_wrap = false;
    }

    pub(crate) fn cursor_back(&mut self, n: usize) {
        self.cur.col = self.cur.col.saturating_sub(n);
        self.cur.pending_wrap = false;
    }

    pub(crate) fn carriage_return(&mut self) {
        self.cur.col = 0;
        self.cur.pending_wrap = false;
    }

    pub(crate) fn tab_forward(&mut self, n: usize) {
        let mut col = self.cur.col;
        for _ in 0..n.min(self.cols) {
            col = (col + 1..self.cols)
                .find(|&i| self.tabs[i])
                .unwrap_or(self.cols - 1);
        }
        self.set_col_keep_pending(col);
    }

    pub(crate) fn tab_back(&mut self, n: usize) {
        let mut col = self.cur.col;
        for _ in 0..n.min(self.cols) {
            col = (0..col).rev().find(|&i| self.tabs[i]).unwrap_or(0);
        }
        self.set_col_keep_pending(col);
    }

    fn set_col_keep_pending(&mut self, col: usize) {
        if col != self.cur.col {
            self.cur.col = col;
            self.cur.pending_wrap = false;
        }
    }

    pub(crate) fn set_tab(&mut self) {
        self.tabs[self.cur.col] = true;
    }

    pub(crate) fn clear_tab(&mut self) {
        self.tabs[self.cur.col] = false;
    }

    pub(crate) fn clear_all_tabs(&mut self) {
        self.tabs.fill(false);
    }

    /// IND: down one line, scrolling the region at the bottom margin.
    pub(crate) fn index(&mut self) {
        self.cur.pending_wrap = false;
        if self.cur.row == self.bottom {
            self.scroll_up(1);
        } else if self.cur.row + 1 < self.rows {
            self.cur.row += 1;
        }
    }

    /// RI: up one line, scrolling the region down at the top margin.
    pub(crate) fn reverse_index(&mut self) {
        self.cur.pending_wrap = false;
        if self.cur.row == self.top {
            self.scroll_down(1);
        } else if self.cur.row > 0 {
            self.cur.row -= 1;
        }
    }

    // ----- scrolling -----

    /// Scrolls the region up; lines leaving a full-screen main region go to the scrollback.
    pub(crate) fn scroll_up(&mut self, n: usize) {
        let (top, bottom) = (self.top, self.bottom);
        let n = n.min(bottom - top + 1);
        if n == 0 {
            return;
        }
        let blank = self.blank();
        let keep = !self.alt_active && top == 0 && bottom == self.rows - 1;
        let pushed_before = self.scrollback.end_abs();
        let screen = if self.alt_active {
            &mut self.alt
        } else {
            &mut self.main
        };
        screen[top..=bottom].rotate_left(n);
        for row in &mut screen[bottom + 1 - n..=bottom] {
            // After the rotation these are the rows that just left the top.
            if keep {
                self.scrollback.push(&row.cells, row.wrapped);
            }
            fill_cells(&mut row.cells, blank);
            row.wrapped = false;
        }
        let added = self.scrollback.end_abs() - pushed_before;
        self.anchor_view(added);
        if keep {
            self.prune_marks();
        } else {
            self.scroll_marks(top, bottom, n, true);
        }
        self.mark_dirty_range(top, bottom);
    }

    pub(crate) fn scroll_down(&mut self, n: usize) {
        let (top, bottom) = (self.top, self.bottom);
        let n = n.min(bottom - top + 1);
        if n == 0 {
            return;
        }
        let blank = self.blank();
        let screen = self.screen_mut();
        screen[top..=bottom].rotate_right(n);
        for row in &mut screen[top..top + n] {
            fill_cells(&mut row.cells, blank);
            row.wrapped = false;
        }
        self.scroll_marks(top, bottom, n, false);
        self.mark_dirty_range(top, bottom);
    }

    /// IL: only when the cursor is inside the scroll region.
    pub(crate) fn insert_lines(&mut self, n: usize) {
        let (row, bottom) = (self.cur.row, self.bottom);
        if row < self.top || row > bottom {
            return;
        }
        let n = n.min(bottom - row + 1);
        let blank = self.blank();
        let screen = self.screen_mut();
        screen[row..=bottom].rotate_right(n);
        for r in &mut screen[row..row + n] {
            fill_cells(&mut r.cells, blank);
            r.wrapped = false;
        }
        self.scroll_marks(row, bottom, n, false);
        self.mark_dirty_range(row, bottom);
        self.carriage_return();
    }

    /// DL: only when the cursor is inside the scroll region.
    pub(crate) fn delete_lines(&mut self, n: usize) {
        let (row, bottom) = (self.cur.row, self.bottom);
        if row < self.top || row > bottom {
            return;
        }
        let n = n.min(bottom - row + 1);
        let blank = self.blank();
        let screen = self.screen_mut();
        screen[row..=bottom].rotate_left(n);
        for r in &mut screen[bottom + 1 - n..=bottom] {
            fill_cells(&mut r.cells, blank);
            r.wrapped = false;
        }
        self.scroll_marks(row, bottom, n, true);
        self.mark_dirty_range(row, bottom);
        self.carriage_return();
    }

    /// DECSTBM with 0-based inclusive margins. Invalid ranges are ignored.
    pub(crate) fn set_scroll_region(&mut self, top: usize, bottom: usize) {
        if top < bottom && bottom < self.rows {
            self.top = top;
            self.bottom = bottom;
            self.home();
        }
    }

    // ----- erasing and editing -----

    fn blank_rows(&mut self, from: usize, to: usize) {
        self.erase_marks(from, to.min(self.rows));
        let blank = self.blank();
        for r in from..to.min(self.rows) {
            let row = &mut self.screen_mut()[r];
            fill_cells(&mut row.cells, blank);
            row.wrapped = false;
            self.mark_dirty(r);
        }
    }

    fn erase_cells(&mut self, row: usize, from: usize, to: usize) {
        let blank = self.blank();
        let line = &mut self.screen_mut()[row];
        let to = to.min(line.cells.len());
        if from >= to {
            return;
        }
        fill_cells(&mut line.cells[from..to], blank);
        fix_wide(&mut line.cells);
        if to == line.cells.len() {
            line.wrapped = false;
        }
        self.mark_dirty(row);
    }

    /// ED. Mode 3 clears the scrollback.
    pub(crate) fn erase_display(&mut self, mode: usize) {
        let (row, col) = (self.cur.row, self.cur.col);
        self.cur.pending_wrap = false;
        match mode {
            0 => {
                self.erase_cells(row, col, self.cols);
                self.blank_rows(row + 1, self.rows);
            }
            1 => {
                self.blank_rows(0, row);
                self.erase_cells(row, 0, col + 1);
            }
            2 => self.blank_rows(0, self.rows),
            3 => {
                self.scrollback.clear();
                self.prune_marks();
                self.set_display_offset(0);
            }
            _ => {}
        }
    }

    pub(crate) fn erase_line(&mut self, mode: usize) {
        let (row, col) = (self.cur.row, self.cur.col);
        self.cur.pending_wrap = false;
        match mode {
            0 => self.erase_cells(row, col, self.cols),
            1 => self.erase_cells(row, 0, col + 1),
            2 => self.erase_cells(row, 0, self.cols),
            _ => {}
        }
    }

    pub(crate) fn erase_chars(&mut self, n: usize) {
        let (row, col) = (self.cur.row, self.cur.col);
        self.cur.pending_wrap = false;
        self.erase_cells(row, col, col.saturating_add(n));
    }

    pub(crate) fn insert_chars(&mut self, n: usize) {
        let (row, col) = (self.cur.row, self.cur.col);
        self.cur.pending_wrap = false;
        let blank = self.blank();
        let cells = &mut self.screen_mut()[row].cells;
        let n = n.min(cells.len() - col);
        cells[col..].rotate_right(n);
        fill_cells(&mut cells[col..col + n], blank);
        fix_wide(cells);
        self.mark_dirty(row);
    }

    pub(crate) fn delete_chars(&mut self, n: usize) {
        let (row, col) = (self.cur.row, self.cur.col);
        self.cur.pending_wrap = false;
        let blank = self.blank();
        let cells = &mut self.screen_mut()[row].cells;
        let n = n.min(cells.len() - col);
        let len = cells.len();
        cells[col..].rotate_left(n);
        fill_cells(&mut cells[len - n..], blank);
        fix_wide(cells);
        self.mark_dirty(row);
    }

    /// DECALN: fill the screen with `E`, reset the margins and home the cursor.
    pub(crate) fn alignment_pattern(&mut self) {
        let cell = Cell::new('E', 0);
        for row in self.screen_mut().iter_mut() {
            fill_cells(&mut row.cells, cell);
            row.wrapped = false;
        }
        self.top = 0;
        self.bottom = self.rows - 1;
        self.cur = Cursor::default();
        self.mark_all_dirty();
    }

    // ----- saved cursor and screens -----

    pub(crate) fn save_cursor(&mut self) {
        self.saved[usize::from(self.alt_active)] = Some(SavedCursor {
            row: self.cur.row,
            col: self.cur.col,
            pending_wrap: self.cur.pending_wrap,
            pen: self.pen,
            origin: self.modes.origin,
            charsets: self.charsets,
            gl: self.gl,
        });
    }

    pub(crate) fn restore_cursor(&mut self) {
        match self.saved[usize::from(self.alt_active)] {
            Some(s) => {
                self.cur.row = s.row.min(self.rows - 1);
                self.cur.col = s.col.min(self.cols - 1);
                self.cur.pending_wrap = s.pending_wrap && self.cur.col == self.cols - 1;
                self.pen = s.pen;
                self.modes.origin = s.origin;
                self.charsets = s.charsets;
                self.gl = s.gl;
            }
            None => {
                self.cur = Cursor::default();
                self.pen = Style::default();
                self.modes.origin = false;
                self.charsets = [Charset::Ascii; 2];
                self.gl = 0;
            }
        }
        self.sync_pen();
    }

    /// Switches between main and alternate screen; `clear` blanks the alternate one.
    pub(crate) fn switch_screen(&mut self, to_alt: bool, clear: bool) {
        if clear && (to_alt || self.alt_active) {
            for row in &mut self.alt {
                fill_cells(&mut row.cells, Cell::blank(0));
                row.wrapped = false;
            }
        }
        if to_alt != self.alt_active {
            self.gfx.drop_alt();
            if to_alt {
                self.display_offset = 0;
            }
            self.alt_active = to_alt;
            self.mark_all_dirty();
        }
    }

    // ----- printing -----

    fn translate(&self, c: char) -> char {
        if self.charsets[self.gl] == Charset::Graphics && ('\u{5F}'..='\u{7E}').contains(&c) {
            GRAPHICS[c as usize - 0x5F]
        } else {
            c
        }
    }

    /// Column of the last written cell on the cursor row (the lead if it is wide).
    fn prev_col(&self) -> Option<usize> {
        let col = if self.cur.pending_wrap {
            self.cur.col
        } else {
            self.cur.col.checked_sub(1)?
        };
        let cells = &self.screen()[self.cur.row].cells;
        Some(if cells[col].is_spacer() && col > 0 {
            col - 1
        } else {
            col
        })
    }

    /// After a ZWJ the next character joins the same cluster instead of taking a new cell.
    #[inline(always)]
    fn joins_previous(&self) -> bool {
        if self.clusters.items.is_empty() {
            return false;
        }
        let Some(col) = self.prev_col() else {
            return false;
        };
        let cell = self.screen()[self.cur.row].cells[col];
        cell.is_cluster()
            && self
                .clusters
                .items
                .get(cell.payload() as usize)
                .is_some_and(|s| s.ends_with(ZWJ))
    }

    /// Appends a combining / joined character to the previous cell.
    fn attach(&mut self, c: char) {
        let Some(col) = self.prev_col() else {
            return;
        };
        let row = self.cur.row;
        let cell = self.screen()[row].cells[col];
        let mut text = String::new();
        self.push_cell_text(cell, &mut text);
        if text.chars().count() >= MAX_CLUSTER_CHARS {
            return;
        }
        text.push(c);
        if let Some(id) = self.clusters.intern(&text) {
            self.screen_mut()[row].cells[col].ch = (cell.ch & CELL_WIDE) | CELL_CLUSTER | id;
            self.mark_dirty(row);
        }
    }

    fn wrap(&mut self) {
        let row = self.cur.row;
        self.screen_mut()[row].wrapped = true;
        self.cur.col = 0;
        self.index();
    }

    /// Prints one character at the cursor with the current pen.
    pub(crate) fn put_char(&mut self, c: char) {
        let c = self.translate(c);
        let mut w = usize::from(char_width(c));
        if w == 0 || self.joins_previous() {
            self.attach(c);
            return;
        }
        self.last_char = Some(c);
        if self.cols < 2 {
            w = 1;
        }
        if self.cur.pending_wrap {
            if self.modes.autowrap {
                self.wrap();
            }
            self.cur.pending_wrap = false;
        }
        if w == 2 && self.cur.col + 2 > self.cols {
            if self.modes.autowrap {
                let (row, col) = (self.cur.row, self.cur.col);
                let cells = &mut self.screen_mut()[row].cells;
                clear_fragment(cells, col);
                if cells[col].is_spacer() {
                    cells[col] = Cell::blank(cells[col].style);
                }
                if cells[col].ch & !CELL_PAD == ' ' as u32 {
                    cells[col] = Cell::pad(cells[col].style);
                }
                self.wrap();
            } else {
                self.cur.col = self.cols - 2;
            }
        }
        let (row, col) = (self.cur.row, self.cur.col);
        let (style, insert) = (self.pen_id, self.modes.insert);
        let cells = &mut self.screen_mut()[row].cells;
        if insert {
            let n = w.min(cells.len() - col);
            cells[col..].rotate_right(n);
            fill_cells(&mut cells[col..col + n], Cell::blank(0));
            fix_wide(cells);
        } else {
            clear_fragment(cells, col);
            if w == 2 {
                clear_fragment(cells, col + 1);
            }
        }
        if w == 2 {
            cells[col] = Cell {
                ch: c as u32 | CELL_WIDE,
                style,
            };
            cells[col + 1] = Cell::spacer(style);
        } else {
            cells[col] = Cell::new(c, style);
        }
        self.mark_dirty(row);
        if col + w >= self.cols {
            self.cur.col = self.cols - 1;
            self.cur.pending_wrap = self.modes.autowrap;
        } else {
            self.cur.col = col + w;
        }
    }

    /// Prints a run of printable ASCII, with the same result as `put_char` for each byte
    /// but writing whole stretches of a row at once.
    pub(crate) fn put_ascii(&mut self, run: &[u8]) {
        let slow = self.modes.insert || self.charsets[self.gl] == Charset::Graphics;
        let mut run = run;
        // A character after a ZWJ joins the previous cluster; only the first byte can.
        if slow || self.joins_previous() {
            let Some((&first, rest)) = run.split_first() else {
                return;
            };
            self.put_char(first as char);
            if slow {
                rest.iter().for_each(|&b| self.put_char(b as char));
                return;
            }
            run = rest;
        }
        while !run.is_empty() {
            if self.cur.pending_wrap {
                if self.modes.autowrap {
                    self.wrap();
                }
                self.cur.pending_wrap = false;
            }
            let (row, col, style, cols) = (self.cur.row, self.cur.col, self.pen_id, self.cols);
            let n = run.len().min(cols - col);
            let cells = &mut self.screen_mut()[row].cells;
            clear_fragment(cells, col);
            clear_fragment(cells, col + n - 1);
            // Four cells per step: the same result as one `zip` loop, but it stays
            // unrolled whatever the optimization level.
            let mut dst = cells[col..col + n].chunks_exact_mut(4);
            let mut src = run[..n].chunks_exact(4);
            for (d, s) in (&mut dst).zip(&mut src) {
                d[0] = Cell::from_byte(s[0], style);
                d[1] = Cell::from_byte(s[1], style);
                d[2] = Cell::from_byte(s[2], style);
                d[3] = Cell::from_byte(s[3], style);
            }
            for (cell, &b) in dst.into_remainder().iter_mut().zip(src.remainder()) {
                *cell = Cell::from_byte(b, style);
            }
            self.mark_dirty(row);
            self.last_char = Some(run[n - 1] as char);
            if col + n >= cols {
                self.cur.col = cols - 1;
                self.cur.pending_wrap = self.modes.autowrap;
            } else {
                self.cur.col = col + n;
            }
            run = &run[n..];
        }
    }

    // ----- resize and reset -----

    /// Changes the size. When the width changes the main screen and the scrollback are
    /// rewrapped (`reflow.rs`), keeping the cursor and the saved cursor at their logical
    /// position; the alternate screen is cut or padded (not reflowed) and the tab stops of
    /// the columns that remain are kept (new columns get stops every 8). When only the
    /// height changes rows keep their content: shrinking the main screen with the cursor on
    /// the last row pushes top lines to the scrollback. The scroll region is reset, every
    /// cursor is clamped and every row is marked dirty.
    pub fn resize(&mut self, cols: usize, rows: usize) {
        let cols = cols.max(1);
        let rows = rows.max(1);
        if cols == self.cols && rows == self.rows {
            return;
        }
        let reflowed = cols != self.cols;
        if reflowed {
            let kept = self.image_anchors_for_resize();
            self.reflow_main(cols, rows);
            self.image_remap_after_resize(kept, rows);
        } else {
            self.shrink_main_rows(rows);
            // Rows cut off the bottom take their marks along.
            self.truncate_images(rows);
            self.marks
                .truncate_from(self.scrollback.end_abs() + rows as u64);
        }
        for row in self.alt.iter_mut() {
            row.cells.resize(cols, Cell::blank(0));
            fix_wide(&mut row.cells);
        }
        let old_cols = self.cols;
        self.tabs.resize(cols, false);
        for i in old_cols..cols {
            self.tabs[i] = i % 8 == 0;
        }
        self.alt.truncate(rows);
        self.main.resize_with(rows, || Row::blank(cols, 0));
        self.alt.resize_with(rows, || Row::blank(cols, 0));
        self.cols = cols;
        self.rows = rows;
        self.resize_epoch += 1;
        self.top = 0;
        self.bottom = rows - 1;
        // A height-only change keeps the column, hence a pending wrap; so does the reflowed
        // cursor of the main screen (already placed). Cutting or padding the alternate
        // screen clears it.
        let keep_cursor = !reflowed || !self.alt_active;
        self.cur.row = self.cur.row.min(rows - 1);
        self.cur.col = self.cur.col.min(cols - 1);
        self.cur.pending_wrap &= keep_cursor;
        for (k, saved) in self.saved.iter_mut().enumerate() {
            let Some(s) = saved else { continue };
            s.row = s.row.min(rows - 1);
            s.col = s.col.min(cols - 1);
            s.pending_wrap &= !reflowed || k == 0;
        }
        self.mark_all_dirty();
    }

    /// Height-only change: the main screen loses rows from the bottom, or from the top
    /// (into the scrollback) when the cursor is on the last row.
    fn shrink_main_rows(&mut self, rows: usize) {
        if self.alt_active {
            self.main.truncate(rows);
            return;
        }
        while self.main.len() > rows {
            if self.cur.row + 1 < self.main.len() {
                self.main.pop();
            } else {
                // The cursor is on the last row: scroll the top line into the scrollback.
                let row = self.main.remove(0);
                self.scrollback.push(&row.cells, row.wrapped);
                self.anchor_view(1);
                self.cur.row = self.cur.row.saturating_sub(1);
                self.prune_marks();
            }
        }
    }

    /// RIS: back to the power-on state. Scrollback, title and queued host output are kept.
    pub fn reset(&mut self) {
        self.modes = Modes::default();
        self.pen = Style::default();
        self.sync_pen();
        self.charsets = [Charset::Ascii; 2];
        self.gl = 0;
        self.saved = [None, None];
        self.kitty = Default::default();
        self.alt_active = false;
        self.display_offset = 0;
        for row in self.main.iter_mut().chain(self.alt.iter_mut()) {
            fill_cells(&mut row.cells, Cell::blank(0));
            row.wrapped = false;
        }
        self.cur = Cursor::default();
        self.top = 0;
        self.bottom = self.rows - 1;
        self.tabs = default_tabs(self.cols);
        self.last_char = None;
        self.reset_marks();
        self.mark_all_dirty();
    }

    /// DECSTR: modes, margins, pen, charsets and saved cursor reset; screen and cursor stay.
    pub(crate) fn soft_reset(&mut self) {
        let m = &mut self.modes;
        m.insert = false;
        m.origin = false;
        m.autowrap = true;
        m.cursor_visible = true;
        m.cursor_blink = true;
        m.cursor_shape = CursorShape::Block;
        m.app_cursor_keys = false;
        m.app_keypad = false;
        self.pen = Style::default();
        self.sync_pen();
        self.top = 0;
        self.bottom = self.rows - 1;
        self.saved = [None, None];
        self.charsets = [Charset::Ascii; 2];
        self.gl = 0;
        self.cur.pending_wrap = false;
    }

    // ----- table garbage collection -----

    /// Drops styles, clusters and hyperlinks nothing uses when the tables grew past the limit.
    /// Called between sequences, never in the middle of one.
    #[inline(always)]
    pub(crate) fn maybe_collect_garbage(&mut self) {
        let links_due = self.links.len() > self.link_gc_at
            || (self.links.len() >= MAX_LINKS && self.link_refused >= self.link_refuse_gate);
        if self.styles.len() > self.gc_limit
            || self.clusters.items.len() > self.gc_limit
            || links_due
        {
            self.collect_garbage();
        }
    }

    fn collect_garbage(&mut self) {
        let mut style_used = vec![false; self.styles.len()];
        let mut cluster_used = vec![false; self.clusters.items.len()];
        style_used[0] = true;
        let mut mark = |cells: &[Cell]| {
            for c in cells {
                if let Some(u) = style_used.get_mut(c.style as usize) {
                    *u = true;
                }
                if c.is_cluster() {
                    if let Some(u) = cluster_used.get_mut(c.payload() as usize) {
                        *u = true;
                    }
                }
            }
        };
        for row in self.main.iter().chain(self.alt.iter()) {
            mark(&row.cells);
        }
        self.scrollback.for_each_line(|cells, _| mark(cells));
        let mut style_map = vec![0u32; style_used.len()];
        let mut kept_styles = Vec::new();
        for (old, used) in style_used.iter().enumerate() {
            if *used {
                style_map[old] = kept_styles.len() as u32;
                kept_styles.push(*self.styles.get(old as u32));
            }
        }
        // Hyperlinks: kept when a surviving style, the pen or a saved pen names them.
        let mut link_used = vec![false; self.links.len() + 1];
        let saved_pens = self.saved.iter().flatten().map(|s| s.pen);
        for style in kept_styles
            .iter()
            .copied()
            .chain([self.pen])
            .chain(saved_pens)
        {
            if let Some(u) = link_used.get_mut(style.link as usize) {
                *u = true;
            }
        }
        let links_before = self.links.len();
        let mut link_map = vec![0u32; link_used.len()];
        let mut kept_links = Vec::new();
        for (old, link) in std::mem::take(&mut self.links).into_iter().enumerate() {
            if link_used[old + 1] {
                kept_links.push(link);
                link_map[old + 1] = kept_links.len() as u32;
            }
        }
        self.links = kept_links;
        let remap_link = |id: u32| link_map.get(id as usize).copied().unwrap_or(0);
        for style in kept_styles.iter_mut() {
            style.link = remap_link(style.link);
        }
        self.pen.link = remap_link(self.pen.link);
        for saved in self.saved.iter_mut().flatten() {
            saved.pen.link = remap_link(saved.pen.link);
        }
        let freed = links_before - self.links.len();
        self.link_gc_at = (self.links.len() * 2).clamp(LINK_GC_MIN, MAX_LINKS);
        self.link_refuse_gate = if freed < 256 {
            (self.link_refuse_gate * 2).min(1 << 20)
        } else {
            1
        };
        self.link_refused = 0;
        let mut cluster_map = vec![0u32; cluster_used.len()];
        let mut kept_clusters = ClusterTable::default();
        for (old, used) in cluster_used.iter().enumerate() {
            if *used {
                let text = std::mem::take(&mut self.clusters.items[old]);
                cluster_map[old] = kept_clusters.items.len() as u32;
                kept_clusters.map.insert(text.clone(), cluster_map[old]);
                kept_clusters.items.push(text);
            }
        }
        let remap = |c: &mut Cell| {
            c.style = style_map.get(c.style as usize).copied().unwrap_or(0);
            if c.is_cluster() {
                let new = cluster_map.get(c.payload() as usize).copied().unwrap_or(0);
                c.ch = (c.ch & !CP_MASK) | new;
            }
        };
        for row in self.main.iter_mut().chain(self.alt.iter_mut()) {
            row.cells.iter_mut().for_each(remap);
        }
        self.scrollback.map_cells(remap);
        let live = kept_styles.len().max(kept_clusters.items.len());
        self.styles = StyleTable::from_styles(kept_styles);
        self.clusters = kept_clusters;
        self.gc_limit = GC_MIN_TABLE.max(live * 2);
        self.sync_pen();
    }

    // ----- hyperlinks -----

    /// Interns an OSC 8 target and returns its 1-based id, or 0 when the table is full.
    pub(crate) fn intern_link(&mut self, id: &str, uri: &str) -> u32 {
        if let Some(i) = self.links.iter().position(|l| l.id == id && l.uri == uri) {
            return i as u32 + 1;
        }
        if self.links.len() >= MAX_LINKS {
            self.link_refused = self.link_refused.saturating_add(1);
            return 0;
        }
        self.links.push(Link {
            id: id.to_string(),
            uri: uri.to_string(),
        });
        self.links.len() as u32
    }

    // ----- invariants (used by tests and the fuzzer) -----

    /// Verifies the structural invariants every operation must preserve.
    pub fn check_invariants(&self) -> Result<(), String> {
        let (cols, rows) = (self.cols, self.rows);
        if self.cur.row >= rows || self.cur.col >= cols {
            return Err(format!("cursor {:?} outside {cols}x{rows}", self.cur));
        }
        if self.cur.pending_wrap && self.cur.col != cols - 1 {
            return Err("pending wrap away from the last column".into());
        }
        if !(self.top <= self.bottom && self.bottom < rows) {
            return Err(format!("bad region {}..{}", self.top, self.bottom));
        }
        if self.tabs.len() != cols {
            return Err("tab table length".into());
        }
        for (name, screen) in [("main", &self.main), ("alt", &self.alt)] {
            if screen.len() != rows {
                return Err(format!("{name}: {} rows, expected {rows}", screen.len()));
            }
            for (r, row) in screen.iter().enumerate() {
                self.check_row(name, r, &row.cells, cols)?;
            }
        }
        let mut buf = LineBuf::new();
        for i in 0..self.scrollback.len() {
            if !self.scrollback.get_line(i, &mut buf) {
                return Err(format!("scrollback line {i} unreadable"));
            }
            self.check_row("scrollback", i, &buf.cells, buf.cells.len())?;
        }
        if self.display_offset > self.scrollback.len() {
            return Err("display offset beyond the scrollback".into());
        }
        if self.kitty.iter().any(|k| k.depth() > kitty::MAX_DEPTH) {
            return Err("kitty keyboard stack deeper than its limit".into());
        }
        if self.modes.mouse_pixels && self.modes.mouse_encoding != MouseEncoding::Sgr {
            return Err("pixel mouse reports without the SGR format".into());
        }
        self.gfx
            .check(self.end_abs_line(), self.rows as u64)
            .map_err(|e| format!("images: {e}"))?;
        self.check_marks()
    }

    /// Marks are sorted, inside the stored lines (scrollback plus main screen) and bounded.
    fn check_marks(&self) -> Result<(), String> {
        let marks = self.marks.all();
        if marks.len() > MAX_MARKS {
            return Err(format!("{} marks, limit {MAX_MARKS}", marks.len()));
        }
        let (first, end) = (self.first_abs_line(), self.end_abs_line());
        for (i, m) in marks.iter().enumerate() {
            if m.line < first || m.line >= end {
                return Err(format!(
                    "mark {i} on line {} outside {first}..{end}",
                    m.line
                ));
            }
            if i > 0 && marks[i - 1].line > m.line {
                return Err(format!("mark {i} out of order"));
            }
            if m.exit.is_some() && m.kind != MarkKind::CommandEnd {
                return Err(format!("mark {i}: exit code on a {:?} mark", m.kind));
            }
        }
        Ok(())
    }

    fn check_row(&self, name: &str, r: usize, cells: &[Cell], want: usize) -> Result<(), String> {
        if cells.len() != want {
            return Err(format!(
                "{name} row {r}: {} cells, expected {want}",
                cells.len()
            ));
        }
        for (i, c) in cells.iter().enumerate() {
            if c.style as usize >= self.styles.len() {
                return Err(format!("{name} {r},{i}: style {} out of range", c.style));
            }
            if c.is_cluster() && c.payload() as usize >= self.clusters.items.len() {
                return Err(format!("{name} {r},{i}: cluster out of range"));
            }
            let lead_ok = !c.is_wide() || cells.get(i + 1).is_some_and(|n| n.is_spacer());
            let spacer_ok = !c.is_spacer() || (i > 0 && cells[i - 1].is_wide());
            if !lead_ok || !spacer_ok {
                return Err(format!("{name} {r},{i}: broken wide character"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cell_is_at_most_8_bytes() {
        assert!(std::mem::size_of::<Cell>() <= 8);
    }

    #[test]
    fn print_wraps_and_marks_rows() {
        let mut g = Grid::new(4, 2);
        for c in "abcde".chars() {
            g.put_char(c);
        }
        assert_eq!(g.cursor().row, 1);
        assert_eq!(g.cursor().col, 1);
        assert!(g.row(0).wrapped);
        assert_eq!(g.cell(1, 0), Cell::new('e', 0));
    }

    fn feed_lines(g: &mut Grid, n: usize) {
        for i in 0..n {
            for c in format!("L{i}").chars() {
                g.put_char(c);
            }
            g.carriage_return();
            g.index();
        }
    }

    fn view_text(g: &Grid, r: usize) -> String {
        let mut buf = LineBuf::new();
        let (cells, _) = g.view_row(r, &mut buf);
        let mut s = String::new();
        for &c in cells {
            g.push_cell_text(c, &mut s);
        }
        s.trim_end().to_string()
    }

    #[test]
    fn viewport_scrolls_and_clamps() {
        let mut g = Grid::new(6, 3);
        feed_lines(&mut g, 10);
        assert_eq!(g.scrollback().len(), 8);
        assert_eq!(view_text(&g, 0), "L8");
        g.clear_dirty();
        g.scroll_display(2);
        assert_eq!(g.display_offset(), 2);
        assert!(g.dirty_rows().count() == 3);
        assert_eq!(
            (view_text(&g, 0), view_text(&g, 1), view_text(&g, 2)),
            ("L6".into(), "L7".into(), "L8".into())
        );
        g.scroll_display(1000);
        assert_eq!(g.display_offset(), 8);
        assert_eq!(view_text(&g, 0), "L0");
        assert_eq!(g.view_top_abs(), g.first_abs_line());
        g.scroll_display(-3);
        assert_eq!(g.display_offset(), 5);
        g.scroll_to_bottom();
        assert_eq!(g.display_offset(), 0);
        assert_eq!(view_text(&g, 0), "L8");
        g.check_invariants().unwrap();
    }

    #[test]
    fn viewport_stays_anchored_while_output_arrives() {
        let mut g = Grid::new(6, 3);
        feed_lines(&mut g, 10);
        g.scroll_display(3);
        let before: Vec<String> = (0..3).map(|r| view_text(&g, r)).collect();
        let top = g.view_top_abs();
        feed_lines(&mut g, 4);
        assert_eq!(g.display_offset(), 7);
        assert_eq!(g.view_top_abs(), top);
        let after: Vec<String> = (0..3).map(|r| view_text(&g, r)).collect();
        assert_eq!(before, after);
        // At the bottom the view follows the output.
        g.scroll_to_bottom();
        feed_lines(&mut g, 2);
        assert_eq!(g.display_offset(), 0);
        // History eviction moves the anchor: the offset is clamped to what exists.
        g.set_scrollback_limit(5);
        g.scroll_display(100);
        assert_eq!(g.display_offset(), 5);
        let top = g.view_top_abs();
        feed_lines(&mut g, 3);
        assert_eq!(g.display_offset(), 5);
        assert_eq!(g.view_top_abs(), top + 3);
        g.check_invariants().unwrap();
    }

    #[test]
    fn writes_while_scrolled_back_dirty_the_viewport_row() {
        let mut g = Grid::new(6, 4);
        feed_lines(&mut g, 8);
        g.scroll_display(2);
        g.clear_dirty();
        g.mark_dirty(0);
        assert!(g.is_dirty(2) && !g.is_dirty(0));
        g.clear_dirty();
        g.mark_dirty(3); // below the viewport: invisible
        assert!(!g.any_dirty());
        assert_eq!(g.cursor_view_row(), None);
        g.scroll_to_bottom();
        assert_eq!(g.cursor_view_row(), Some(g.cursor().row));
    }

    #[test]
    fn view_row_pads_history_to_the_screen_width() {
        let mut g = Grid::new(6, 2);
        feed_lines(&mut g, 4);
        g.scroll_display(2);
        let mut buf = LineBuf::new();
        let (cells, wrapped) = g.view_row(0, &mut buf);
        assert_eq!(cells.len(), 6);
        assert!(!wrapped);
        assert_eq!(cells[0], Cell::new('L', 0));
        assert_eq!(cells[5], Cell::blank(0));
    }

    #[test]
    fn scroll_to_abs_line_makes_it_visible() {
        let mut g = Grid::new(6, 4);
        feed_lines(&mut g, 30);
        g.scroll_to_abs_line(5);
        let top = g.view_top_abs();
        assert!((top..top + 4).contains(&5), "{top}");
        g.scroll_to_abs_line(g.screen_top_abs() + 1);
        assert_eq!(g.display_offset(), 0);
        g.scroll_to_abs_line(0);
        assert_eq!(g.view_top_abs(), 0);
    }

    #[test]
    fn alt_screen_has_no_scrolled_view_and_erase_scrollback_resets() {
        let mut g = Grid::new(6, 3);
        feed_lines(&mut g, 10);
        g.scroll_display(4);
        g.switch_screen(true, true);
        assert_eq!(g.display_offset(), 0);
        g.scroll_display(2);
        assert_eq!(g.display_offset(), 0);
        g.switch_screen(false, false);
        g.scroll_display(4);
        g.erase_display(3);
        assert_eq!(g.display_offset(), 0);
        assert!(g.scrollback().is_empty());
        assert_eq!(g.first_abs_line(), g.screen_top_abs());
    }

    #[test]
    fn wrapped_rows_reach_the_scrollback_with_their_flag() {
        let mut g = Grid::new(4, 2);
        for c in "aaaabbbbcc".chars() {
            g.put_char(c);
        }
        let mut buf = LineBuf::new();
        assert!(g.scrollback().get_line(0, &mut buf));
        assert!(buf.wrapped);
        assert_eq!(buf.cells.len(), 4);
    }

    #[test]
    fn invariants_hold_after_wide_overwrite() {
        let mut g = Grid::new(6, 2);
        g.put_char('\u{4E2D}');
        g.put_char('\u{6587}');
        g.move_to(0, 1);
        g.put_char('x');
        assert!(g.check_invariants().is_ok());
        assert_eq!(g.cell(0, 0), Cell::blank(0));
        assert_eq!(g.cell(0, 1), Cell::new('x', 0));
    }
}
