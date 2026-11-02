//! The search box of a pane (a child module of `window`, so it shares the state).
//!
//! # Model
//!
//! Every pane has its own [`SearchState`] (it travels with the pane's other fields when panes
//! swap, see `tabs.rs`): the query being edited, the case flag, the current match in absolute
//! coordinates, and the background count. The `search` action opens the box on the focused
//! pane with the last query selected; `Esc` closes it (the highlights go, the query stays).
//! While the box has the keyboard (`focus`) it takes the keys: typing, the editing keys,
//! `Enter`/`F3` (next), `Shift+Enter`/`Shift+F3` (previous), `Alt+C` (case) and `Ctrl+V`. Clicking elsewhere keeps the box but gives the keyboard back to the terminal.
//!
//! # Highlights
//!
//! The matches that touch the viewport are computed on every repaint request
//! ([`State::search_refresh_rows`]) and turned into per-row spans; a row is repainted when its
//! spans differ from what was drawn (`drawn`), exactly like the selection. Output therefore
//! repaints only the rows whose highlight changed, and nothing needs to know which rows moved.
//!
//! # Counting
//!
//! The counter (`3/17`) comes from [`Count`], which scans a few hundred rows per step, oldest
//! first, up to 999 matches. Typing runs one slice of the scan at once; what is left (and the
//! recount after output, debounced) runs from a one-shot timer, `TIMER_SEARCH`, that exists
//! only while a count is incomplete or stale. The scrollbar shows a tick per counted match
//! once the count is complete (and only while the box is open).

use super::{kill_timer, set_timer, KeyRoute, Outcome, State, TIMER_SEARCH};
use crate::core::chrome::{
    field_scroll, scroll_tick, search_hit, search_layout, ScrollbarLayout, SearchHit, SearchLayout,
};
use crate::core::config::Action;
use crate::core::grid::Grid;
use crate::core::input::{Button, Mods};
use crate::core::search::{counter_text, row_spans, Count, LineEdit, Match, Pos, Searcher, Span};
use crate::platform::clipboard;
use crate::platform::keyboard::{self, vk, KeyEvent, KeyResult};
use crate::platform::keylayout::SystemLayout;
use crate::platform::render::SearchView;
use crate::sys::user32::{self as u32api, Point, Rect};
use std::time::{Duration, Instant};

/// Rows scanned per count step.
const COUNT_ROWS: u64 = 512;
/// Time one slice of the count may take before the UI gets the thread back.
const COUNT_BUDGET: Duration = Duration::from_millis(6);
/// Delay before the next slice of an unfinished count.
const COUNT_NEXT_MS: u32 = 4;
/// Quiet time after output before the count restarts.
const COUNT_IDLE_MS: u32 = 60;
const VK_F3: u32 = 0x72;
const IDC_IBEAM: usize = 32513;

/// The search box of one pane.
pub(super) struct SearchState {
    /// The box is shown.
    pub open: bool,
    /// The box has the keyboard (otherwise it is only shown and the terminal has the keys).
    pub focus: bool,
    edit: LineEdit,
    case: bool,
    searcher: Searcher,
    current: Option<Match>,
    count: Count,
    /// Output arrived since the count started: it restarts when the timer fires.
    stale: bool,
    /// Spans to highlight per viewport row, and the ones last drawn.
    pub(super) rows: Vec<Vec<Span>>,
    drawn: Vec<Vec<Span>>,
    /// Pixels the query text is scrolled.
    scroll: i32,
    hover: SearchHit,
    /// The button a left press started on.
    pressed: Option<SearchHit>,
    matches: Vec<Match>,
}

impl Default for SearchState {
    fn default() -> SearchState {
        SearchState {
            open: false,
            focus: false,
            edit: LineEdit::default(),
            case: false,
            searcher: Searcher::new("", false),
            current: None,
            count: Count::default(),
            stale: false,
            rows: Vec::new(),
            drawn: Vec::new(),
            scroll: 0,
            hover: SearchHit::Outside,
            pressed: None,
            matches: Vec::new(),
        }
    }
}

impl SearchState {
    /// The box is open with something to look for.
    fn searching(&self) -> bool {
        self.open && !self.edit.is_empty()
    }

    /// Forgets what was drawn (the pane is repainted from scratch).
    pub(super) fn forget_drawn(&mut self) {
        self.drawn.clear();
    }

    /// The grid changed size (a pane that is not in the fields): look the matches up again.
    pub(super) fn after_resize(&mut self, grid: &Grid) {
        if self.open {
            self.requery(grid, true);
            self.run_count(grid, COUNT_BUDGET);
        }
    }

    /// A count is unfinished or out of date.
    pub(super) fn needs_count(&self) -> bool {
        self.searching() && (self.stale || !self.count.done)
    }

    /// Starts over for the current text: a new searcher and count, and the current match:
    /// the one nearest the old one when `keep`, else the one nearest the bottom of the view.
    fn requery(&mut self, grid: &Grid, keep: bool) {
        self.searcher = Searcher::new(&self.edit.text(), self.case);
        self.count = Count::new(grid);
        self.stale = false;
        let anchor = self.current.filter(|_| keep).map(|m| m.start);
        self.current = None;
        if self.searcher.is_empty() {
            return;
        }
        let near = anchor.and_then(|a| {
            let s = &mut self.searcher;
            s.find_next(grid, a).or_else(|| s.find_prev(grid, a))
        });
        self.current = near.or_else(|| self.nearest_to_view(grid));
    }

    /// The last match at or above the bottom of the view, else the first one below it.
    fn nearest_to_view(&mut self, grid: &Grid) -> Option<Match> {
        let below = Pos {
            line: grid.view_top_abs() + grid.rows() as u64,
            col: 0,
        };
        let s = &mut self.searcher;
        s.find_prev(grid, below)
            .or_else(|| s.find_next(grid, below))
    }

    fn step(&mut self, grid: &Grid, forward: bool) {
        if self.searcher.is_empty() {
            return;
        }
        self.current = match self.current {
            None => self.nearest_to_view(grid),
            Some(m) if forward => {
                let from = Pos {
                    line: m.start.line,
                    col: m.start.col + 1,
                };
                self.searcher.find_next_wrap(grid, from)
            }
            Some(m) => self.searcher.find_prev_wrap(grid, m.start),
        };
    }

    /// Scrolls the view so the current match is on screen.
    fn reveal(&self, grid: &mut Grid) {
        let Some(m) = self.current else { return };
        let top = grid.view_top_abs();
        if !(top..top + grid.rows() as u64).contains(&m.start.line) {
            grid.scroll_to_abs_line(m.start.line);
        }
    }

    /// Scans for up to `budget`. True when the count is complete.
    fn run_count(&mut self, grid: &Grid, budget: Duration) -> bool {
        let t = Instant::now();
        while !self.count.done {
            self.count.step(&mut self.searcher, grid, COUNT_ROWS);
            if t.elapsed() >= budget {
                break;
            }
        }
        self.count.done
    }

    /// Recomputes the spans of every viewport row.
    #[inline(never)]
    fn refresh_rows(&mut self, grid: &Grid) {
        if !self.searching() {
            self.rows.clear();
            return;
        }
        let (top, rows) = (grid.view_top_abs(), grid.rows());
        self.matches.clear();
        let last = top + rows as u64 - 1;
        self.searcher
            .find_overlapping(grid, top, last, &mut self.matches);
        self.rows.resize_with(rows, Vec::new);
        for (r, spans) in self.rows.iter_mut().enumerate() {
            spans.clear();
            let line = top + r as u64;
            row_spans(&self.matches, self.current, line, grid.cols(), spans);
        }
    }

    /// The spans of row `r` as `rows` has them and as they were drawn.
    #[inline(never)]
    fn row_changed(&self, r: usize) -> bool {
        let get = |v: &'_ Vec<Vec<Span>>| v.get(r).map_or(0, |s| s.len());
        let (a, b) = (get(&self.rows), get(&self.drawn));
        a != b || (a > 0 && self.rows[r] != self.drawn[r])
    }
}

/// What a key means to the search field.
#[derive(Debug, PartialEq, Eq)]
enum Cmd {
    Close,
    /// Next (`true`) or previous match.
    Step(bool),
    Case,
    Paste,
    /// Backspace (`false`) or Delete.
    Erase(bool),
    /// Caret moves; `true` extends the selection.
    Left(bool),
    Right(bool),
    Home(bool),
    End(bool),
    All,
    /// Not the field's: text, a key binding or something to swallow.
    Other,
}

/// The field's reading of a key press.
fn classify(key: u32, m: Mods) -> Cmd {
    let letter = |c: u8| key == u32::from(c);
    match key {
        vk::ESCAPE => Cmd::Close,
        vk::RETURN | VK_F3 => Cmd::Step(!m.shift),
        vk::UP | vk::DOWN => Cmd::Step(key == vk::DOWN),
        vk::BACK | vk::DELETE => Cmd::Erase(key == vk::DELETE),
        vk::LEFT => Cmd::Left(m.shift),
        vk::RIGHT => Cmd::Right(m.shift),
        vk::HOME => Cmd::Home(m.shift),
        vk::END => Cmd::End(m.shift),
        vk::INSERT if m.shift => Cmd::Paste,
        _ if m.alt && !m.ctrl && letter(b'C') => Cmd::Case,
        // AltGr is Ctrl+Alt: those chords are text, not commands.
        _ if m.ctrl && !m.alt && letter(b'A') => Cmd::All,
        _ if m.ctrl && !m.alt && letter(b'V') => Cmd::Paste,
        _ => Cmd::Other,
    }
}

impl State {
    // ----- geometry -----

    /// The box's rectangles in the pane in the fields, when it is open and fits.
    #[inline(never)]
    fn search_layout(&self) -> Option<SearchLayout> {
        if !self.search.open {
            return None;
        }
        search_layout(self.scrollbar_area(), self.renderer.metrics())
    }

    /// Invalidates the area of the box (and its contour).
    pub(super) fn search_invalidate_box(&self) {
        let Some(l) = self.search_layout() else {
            return;
        };
        let b = l.bounds;
        let rect = Rect {
            left: b.x as i32 - 2,
            top: b.y as i32 - 2,
            right: (b.x + b.w) as i32 + 2,
            bottom: (b.y + b.h) as i32 + 2,
        };
        // SAFETY: valid window handle and a live RECT; no background erase.
        unsafe { u32api::InvalidateRect(self.hwnd, &rect, 0) };
    }

    /// Marks the grid rows under the box dirty (it is going away or moving).
    fn search_dirty_cover(&mut self) {
        let Some(l) = self.search_layout() else {
            return;
        };
        let (_, cell_h) = self.renderer.cell_size();
        let top = self.renderer.origin(0, 0).1;
        let first = (l.bounds.y as i32 - 2 - top).max(0) / cell_h.max(1);
        let last = ((l.bounds.y + l.bounds.h) as i32 + 2 - top).max(0) / cell_h.max(1);
        let grid = &mut self.session.term.grid;
        for row in first as usize..=(last as usize).min(grid.rows().saturating_sub(1)) {
            grid.mark_dirty(row);
        }
    }

    /// Where the caret is, for the IME windows: the top-left corner of the caret and the text
    /// height.
    pub(super) fn search_caret_point(&mut self) -> Option<(Point, i32)> {
        let l = self.search_layout()?;
        let text_h = self.renderer.search_text_h();
        let x = self
            .renderer
            .search_text_x(&self.search.edit.text(), self.search.edit.caret());
        let y = l.input.y as i32 + (l.input.h as i32 - text_h) / 2;
        let x = l.input.x as i32 + x - self.search.scroll;
        Some((Point { x, y }, text_h))
    }

    // ----- highlights -----

    #[inline(never)]
    pub(super) fn search_refresh_rows(&mut self) {
        self.search.refresh_rows(&self.session.term.grid);
    }

    /// The highlight of row `r` differs from what is on screen.
    pub(super) fn search_row_changed(&self, r: usize) -> bool {
        self.search.row_changed(r)
    }

    /// Remembers what was drawn for `rows`.
    pub(super) fn search_drawn(&mut self, rows: &[usize]) {
        let s = &mut self.search;
        if s.rows.is_empty() {
            s.drawn.clear();
            return;
        }
        s.drawn.resize_with(s.rows.len(), Vec::new);
        for &r in rows.iter().filter(|&&r| r < s.rows.len()) {
            s.drawn[r].clone_from(&s.rows[r]);
        }
    }

    /// The scrollbar ticks `(y, is the current match)` for `layout`; none until the count is
    /// complete.
    #[inline(never)]
    pub(super) fn search_ticks(&self, l: &ScrollbarLayout) -> Vec<(u32, bool)> {
        let s = &self.search;
        if !s.searching() || !s.count.done || s.count.starts.is_empty() {
            return Vec::new();
        }
        let grid = &self.session.term.grid;
        let first = grid.first_abs_line();
        let total = (grid.scrollback().len() + grid.rows()) as u64;
        let y_of = |line: u64| scroll_tick(l.track, total, line.saturating_sub(first));
        let mut out: Vec<(u32, bool)> = Vec::new();
        for p in &s.count.starts {
            let y = y_of(p.line);
            if out.last().is_none_or(|t| t.0 != y) {
                out.push((y, false));
            }
        }
        if let Some(m) = s.current {
            let y = y_of(m.start.line);
            match out.iter_mut().find(|t| t.0 == y) {
                Some(t) => t.1 = true,
                None => {
                    let at = out.partition_point(|t| t.0 < y);
                    out.insert(at, (y, true));
                }
            }
        }
        out
    }

    /// Paints the box over the pane (after the rows and the scrollbar).
    #[inline(never)]
    pub(super) fn search_paint(&mut self) {
        let Some(layout) = self.search_layout() else {
            return;
        };
        let s = &self.search;
        let (counter, muted) =
            counter_text(s.edit.is_empty(), &s.count, s.current.map(|m| m.start));
        let text = s.edit.text();
        let caret_x = self.renderer.search_text_x(&text, s.edit.caret());
        let text_w = self.renderer.search_text_x(&text, usize::MAX);
        let scroll = field_scroll(s.scroll, caret_x, text_w, layout.input.w as i32);
        self.search.scroll = scroll;
        let s = &self.search;
        let view = SearchView {
            layout: &layout,
            text: &text,
            caret: s.edit.caret(),
            selection: s.edit.selection(),
            scroll,
            counter: &counter,
            counter_muted: muted,
            case_on: s.case,
            focused: s.focus && self.focused && self.cur == self.active_id(),
            hover: s.hover,
            pressed: s.pressed,
        };
        self.renderer.paint_search(&view);
    }

    // ----- actions -----

    /// Debug builds log what the box does (the tests read it).
    fn search_log(&self, what: &str) {
        if cfg!(debug_assertions) {
            let s = &self.search;
            let cur = s.current.map_or("-".to_string(), |m| {
                format!("{}:{}", m.start.line, m.start.col)
            });
            eprintln!(
                "rterm: search {what}: open={} focus={} query={:?} sel={:?} case={} cur={cur} count={} done={} capped={} offset={}",
                s.open,
                s.focus,
                s.edit.text(),
                s.edit.selection(),
                s.case,
                s.count.starts.len(),
                s.count.done,
                s.count.capped,
                self.session.term.grid.display_offset(),
            );
        }
    }

    /// The box or the highlights changed: repaint now (and the rail, whose current tick moves).
    #[inline(never)]
    fn search_shown(&mut self, what: &str) -> Outcome {
        self.search_invalidate_box();
        if let Some(l) = self.scrollbar_layout_wide() {
            let t = l.track;
            let rect = Rect {
                left: t.x as i32,
                top: t.y as i32,
                right: (t.x + t.w) as i32,
                bottom: (t.y + t.h) as i32,
            };
            // SAFETY: valid window handle and a live RECT; no background erase.
            unsafe { u32api::InvalidateRect(self.hwnd, &rect, 0) };
        }
        self.search_log(what);
        self.invalidate_dirty();
        Outcome {
            update: true,
            ..Outcome::handled()
        }
    }

    /// The `search` action: opens the box (or takes the keyboard back) with the last query
    /// selected.
    pub(super) fn search_open(&mut self) -> Outcome {
        let was_open = self.search.open;
        self.search.open = true;
        self.search.focus = true;
        self.search.edit.select_all();
        if !was_open {
            self.search_requery(false);
            self.search.reveal(&mut self.session.term.grid);
        }
        self.place_ime();
        self.search_shown("open")
    }

    /// Closes the box: the highlights go, the query stays for the next time.
    pub(super) fn search_close(&mut self) -> Outcome {
        self.search_dirty_cover();
        self.search_invalidate_box();
        let s = &mut self.search;
        (s.open, s.focus, s.pressed, s.hover) = (false, false, None, SearchHit::Outside);
        s.rows.clear();
        self.search_schedule(0);
        self.search_log("close");
        self.invalidate_dirty();
        Outcome {
            update: true,
            ..Outcome::handled()
        }
    }

    /// Recomputes the matches for the current text and starts the count (one slice at once).
    pub(super) fn search_requery(&mut self, keep: bool) {
        self.search.requery(&self.session.term.grid, keep);
        self.search.run_count(&self.session.term.grid, COUNT_BUDGET);
        self.search_schedule(COUNT_NEXT_MS);
    }

    /// Next (`forward`) or previous match.
    fn search_step(&mut self, forward: bool) -> Outcome {
        let grid = &mut self.session.term.grid;
        self.search.step(grid, forward);
        self.search.reveal(grid);
        self.search_shown("step")
    }

    fn search_toggle_case(&mut self) -> Outcome {
        self.search.case = !self.search.case;
        self.search_edited("case")
    }

    /// The text (or the case flag) changed.
    fn search_edited(&mut self, what: &str) -> Outcome {
        self.search_requery(true);
        self.search.reveal(&mut self.session.term.grid);
        self.search_shown(what)
    }

    /// Typed or pasted text goes into the field.
    pub(super) fn search_text(&mut self, text: &str) -> Outcome {
        if self.search.edit.insert(text) {
            return self.search_edited("text");
        }
        self.search_shown("caret")
    }

    fn search_paste(&mut self) -> Outcome {
        match clipboard::get_text(self.hwnd) {
            // One line only: a query has no line breaks.
            Ok(Some(text)) => {
                let line = text.lines().next().unwrap_or("").to_string();
                self.search_text(&line)
            }
            _ => self.search_shown("caret"),
        }
    }

    // ----- keyboard -----

    /// Decides a key while the box has the keyboard; `None` when it is not open that way.
    pub(super) fn search_route(&mut self, ev: &KeyEvent) -> Option<KeyRoute> {
        if !(self.search.open && self.search.focus) {
            return None;
        }
        let done = |o: Outcome| Some(KeyRoute::Consumed(o));
        if ev.flags.released {
            return done(Outcome::handled());
        }
        let edit = &mut self.search.edit;
        let mut edited = false;
        match classify(ev.vk, ev.mods) {
            Cmd::Close => return done(self.search_close()),
            Cmd::Step(forward) => return done(self.search_step(forward)),
            Cmd::Case => return done(self.search_toggle_case()),
            Cmd::Paste => return done(self.search_paste()),
            Cmd::Erase(forward) => edited = edit.erase(forward),
            Cmd::Left(extend) => edit.left(extend),
            Cmd::Right(extend) => edit.right(extend),
            Cmd::Home(extend) => edit.move_to(0, extend),
            Cmd::End(extend) => edit.move_to(usize::MAX, extend),
            Cmd::All => edit.select_all(),
            Cmd::Other => return self.search_other_key(ev),
        }
        done(if edited {
            self.search_edited("text")
        } else {
            self.search_shown("caret")
        })
    }

    /// A key the field has no meaning for: text goes to `WM_CHAR` (the field), a binding runs,
    /// the rest is swallowed (the program never sees it while the box has the keyboard).
    fn search_other_key(&mut self, ev: &KeyEvent) -> Option<KeyRoute> {
        let modes = self.input_modes();
        let result = keyboard::process_key(ev, &modes, &self.config, &SystemLayout);
        let outcome = match result {
            KeyResult::Text => {
                self.sys_char_is_text = ev.sys;
                return Some(KeyRoute::Translate);
            }
            KeyResult::Default => return Some(KeyRoute::Translate),
            KeyResult::Action(Action::Paste) => self.search_paste(),
            KeyResult::Action(Action::Copy) => Outcome::handled(),
            KeyResult::Action(action) => self.run_action(action).unwrap_or_else(Outcome::handled),
            KeyResult::Send(_) | KeyResult::Ignore => Outcome::handled(),
        };
        Some(KeyRoute::Consumed(outcome))
    }

    // ----- mouse -----

    /// The pointer is over the field of the box (an I-beam shows there).
    pub(super) fn search_cursor(&self) -> Option<u32api::Hcursor> {
        let l = self.search_layout()?;
        let mut pt = Point::default();
        // SAFETY: `pt` is a live POINT; the window handle is ours.
        let ok = unsafe {
            u32api::GetCursorPos(&mut pt) != 0 && u32api::ScreenToClient(self.hwnd, &mut pt) != 0
        };
        let over = ok && search_hit(&l, pt.x, pt.y) == SearchHit::Input;
        over.then(|| super::load_system_cursor(IDC_IBEAM))
    }

    fn search_set_hover(&mut self, hover: SearchHit) -> bool {
        let changed = self.search.hover != hover;
        if changed {
            self.search.hover = hover;
            self.search_invalidate_box();
        }
        changed
    }

    /// Pointer motion: the button under it lights up. Consumed while it is over the box.
    pub(super) fn search_motion(&mut self, at: (i32, i32)) -> Option<Outcome> {
        let l = self.search_layout()?;
        let busy = self.mouse.held != 0 || self.mouse.selecting;
        let hit = if busy {
            SearchHit::Outside
        } else {
            search_hit(&l, at.0, at.1)
        };
        if hit != SearchHit::Outside {
            // Motion over the box is not seen by the strip code that asks for this.
            self.track_leave(false);
        }
        let changed = self.search_set_hover(hit);
        (hit != SearchHit::Outside || changed).then(|| Outcome {
            update: changed,
            ..Outcome::handled()
        })
    }

    /// The pointer left the window.
    pub(super) fn search_pointer_left(&mut self) {
        self.search_set_hover(SearchHit::Outside);
    }

    /// The capture was lost in the middle of a press on a button.
    pub(super) fn search_capture_lost(&mut self) {
        if self.search.pressed.take().is_some() {
            self.search_invalidate_box();
        }
    }

    /// A button message: a press on the box (focus, a caret or a button going down), its
    /// release (the button fires if the pointer is still on it) and a click anywhere else in
    /// the pane, which gives the keyboard back to the terminal. `None` leaves the message to
    /// the rest of the pane.
    pub(super) fn search_button(
        &mut self,
        button: Button,
        down: bool,
        at: (i32, i32),
    ) -> Option<Outcome> {
        let l = self.search_layout()?;
        let hit = search_hit(&l, at.0, at.1);
        if !down {
            let pressed = self
                .search
                .pressed
                .take()
                .filter(|_| button == Button::Left)?;
            self.release_capture();
            self.search_invalidate_box();
            let out = match (pressed == hit, hit) {
                (true, SearchHit::Case) => self.search_toggle_case(),
                (true, SearchHit::Prev) => self.search_step(false),
                (true, SearchHit::Next) => self.search_step(true),
                (true, SearchHit::Close) => self.search_close(),
                _ => self.search_shown("release"),
            };
            return Some(out);
        }
        if self.mouse.held != 0 || self.mouse.selecting {
            return None;
        }
        if hit == SearchHit::Outside {
            // The box stays; the terminal has the keyboard again and the click goes on.
            if self.search.focus {
                self.search.focus = false;
                self.search_invalidate_box();
                self.search_log("blur");
            }
            return None;
        }
        if button != Button::Left {
            return Some(Outcome::handled());
        }
        self.search.focus = true;
        if hit == SearchHit::Input {
            let x = at.0 - l.input.x as i32 + self.search.scroll;
            let at_char = self.renderer.search_char_at(&self.search.edit.text(), x);
            self.search.edit.move_to(at_char, false);
        } else {
            self.search.pressed = Some(hit);
            self.capture();
        }
        Some(self.search_shown("click"))
    }

    // ----- output, resize and the count timer -----

    /// The pane's content may have changed (output, reflow, a tab coming to the front): the
    /// current match must still exist and the count restarts once things are quiet.
    #[inline(never)]
    pub(super) fn search_on_output(&mut self) {
        if !self.search.open {
            return;
        }
        let first = self.session.term.grid.first_abs_line();
        if self.search.current.is_some_and(|m| m.start.line < first) {
            self.search.current = None;
        }
        self.search.stale = true;
        self.search_schedule(COUNT_IDLE_MS);
    }

    /// The pane's grid changed size: lines wrap differently, so the matches are looked up
    /// again (near where the current one was).
    pub(super) fn search_after_resize(&mut self) {
        if self.search.open {
            self.search_requery(true);
            self.search_invalidate_box();
        }
    }

    /// Arms the one-shot timer when a visible pane has counting to do, kills it when none has.
    #[inline(never)]
    pub(super) fn search_schedule(&mut self, ms: u32) {
        let any = self.pane_rects.iter().any(|(id, _)| {
            if *id == self.cur {
                self.search.needs_count()
            } else {
                self.parked.get(id).is_some_and(|p| p.search.needs_count())
            }
        });
        if any {
            set_timer(self.hwnd, TIMER_SEARCH, ms.max(1));
            self.search_timer = true;
        } else if self.search_timer {
            kill_timer(self.hwnd, TIMER_SEARCH);
            self.search_timer = false;
        }
    }

    /// One slice of counting for the pane in the fields. True if more is left.
    fn search_work(&mut self) -> bool {
        if !self.search.needs_count() {
            return false;
        }
        if self.search.stale {
            self.search.count = Count::new(&self.session.term.grid);
            self.search.stale = false;
        }
        let done = self.search.run_count(&self.session.term.grid, COUNT_BUDGET);
        self.search_invalidate_box();
        if done {
            self.search_log("counted");
        }
        !done
    }

    /// `TIMER_SEARCH`: a slice of counting for each visible pane that needs one.
    pub(super) fn on_search_timer(&mut self) -> Outcome {
        kill_timer(self.hwnd, TIMER_SEARCH);
        self.search_timer = false;
        let mut more = false;
        for id in self
            .pane_rects
            .iter()
            .map(|(id, _)| *id)
            .collect::<Vec<_>>()
        {
            more |= self.with_pane(id, State::search_work).unwrap_or(false);
        }
        if more {
            self.search_schedule(COUNT_NEXT_MS);
        }
        self.invalidate_all_panes();
        Outcome {
            update: true,
            ..Outcome::handled()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::vt::Terminal;

    fn mods(ctrl: bool, shift: bool, alt: bool) -> Mods {
        Mods {
            ctrl,
            shift,
            alt,
            ..Mods::default()
        }
    }

    #[test]
    fn keys_mean_what_the_box_says() {
        let none = mods(false, false, false);
        assert_eq!(classify(vk::ESCAPE, none), Cmd::Close);
        assert_eq!(classify(vk::RETURN, none), Cmd::Step(true));
        assert_eq!(
            classify(vk::RETURN, mods(false, true, false)),
            Cmd::Step(false)
        );
        assert_eq!(classify(VK_F3, none), Cmd::Step(true));
        assert_eq!(classify(VK_F3, mods(false, true, false)), Cmd::Step(false));
        assert_eq!(classify(vk::UP, none), Cmd::Step(false));
        assert_eq!(classify(vk::DOWN, none), Cmd::Step(true));
        assert_eq!(classify(vk::BACK, none), Cmd::Erase(false));
        assert_eq!(
            classify(vk::DELETE, mods(true, false, false)),
            Cmd::Erase(true)
        );
        assert_eq!(classify(vk::LEFT, mods(true, true, false)), Cmd::Left(true));
        assert_eq!(classify(vk::RIGHT, none), Cmd::Right(false));
        assert_eq!(
            classify(vk::HOME, mods(false, true, false)),
            Cmd::Home(true)
        );
        assert_eq!(classify(vk::END, none), Cmd::End(false));
        assert_eq!(
            classify(u32::from(b'C'), mods(false, false, true)),
            Cmd::Case
        );
        assert_eq!(
            classify(u32::from(b'V'), mods(true, false, false)),
            Cmd::Paste
        );
        assert_eq!(
            classify(u32::from(b'V'), mods(true, true, false)),
            Cmd::Paste
        );
        assert_eq!(classify(vk::INSERT, mods(false, true, false)), Cmd::Paste);
        assert_eq!(
            classify(u32::from(b'A'), mods(true, false, false)),
            Cmd::All
        );
        // Plain letters are text; AltGr (Ctrl+Alt) chords are text too.
        assert_eq!(classify(u32::from(b'C'), none), Cmd::Other);
        assert_eq!(
            classify(u32::from(b'V'), mods(true, false, true)),
            Cmd::Other
        );
        assert_eq!(
            classify(u32::from(b'C'), mods(true, false, true)),
            Cmd::Other
        );
    }

    fn terminal(lines: usize) -> Terminal {
        let mut t = Terminal::new(20, 5);
        for i in 0..lines {
            let kind = if i % 4 == 1 { "hit" } else { "miss" };
            t.feed(format!("{i:02} {kind}\r\n").as_bytes());
        }
        t
    }

    fn state(query: &str, grid: &Grid) -> SearchState {
        let mut s = SearchState {
            open: true,
            focus: true,
            ..SearchState::default()
        };
        s.edit.insert(query);
        s.requery(grid, false);
        s.run_count(grid, Duration::from_secs(1));
        s
    }

    fn cur(s: &SearchState) -> Option<u64> {
        s.current.map(|m| m.start.line)
    }

    #[test]
    fn the_first_match_is_the_one_nearest_the_bottom_and_next_wraps() {
        let t = terminal(20);
        let g = &t.grid;
        let mut s = state("hit", g);
        // Lines 1, 5, 9, 13 and 17 match; 17 is the last one above the bottom of the view.
        assert_eq!(s.count.starts.len(), 5);
        assert_eq!(cur(&s), Some(17));
        s.step(g, true);
        assert_eq!(cur(&s), Some(1), "next wraps to the oldest");
        s.step(g, true);
        assert_eq!(cur(&s), Some(5));
        s.step(g, false);
        s.step(g, false);
        assert_eq!(cur(&s), Some(17), "previous wraps to the newest");
        let (text, muted) = counter_text(false, &s.count, s.current.map(|m| m.start));
        assert_eq!((text.as_str(), muted), ("5/5", false));
    }

    #[test]
    fn typing_more_keeps_the_current_match_and_an_empty_query_clears_it() {
        let t = terminal(20);
        let g = &t.grid;
        let mut s = state("h", g);
        s.step(g, false);
        let before = cur(&s);
        s.edit.insert("i");
        s.requery(g, true);
        assert_eq!(cur(&s), before);
        s.edit.select_all();
        assert!(s.edit.erase(false));
        s.requery(g, true);
        assert!(s.current.is_none());
        assert!(!s.needs_count());
        s.refresh_rows(g);
        assert!(s.rows.is_empty());
    }

    #[test]
    fn revealing_scrolls_the_view_to_a_match_in_the_scrollback() {
        let mut t = terminal(40);
        let mut s = state("miss", &t.grid);
        // Every other line matches; the oldest is in the scrollback, far above the view.
        s.current = s.searcher.find_next(&t.grid, Pos { line: 0, col: 0 });
        let line = cur(&s).unwrap();
        assert!(line < t.grid.view_top_abs());
        s.reveal(&mut t.grid);
        let top = t.grid.view_top_abs();
        assert!((top..top + 5).contains(&line), "line {line}, view {top}");
        assert!(t.grid.display_offset() > 0);
        // A match already in view does not move it.
        let offset = t.grid.display_offset();
        s.reveal(&mut t.grid);
        assert_eq!(t.grid.display_offset(), offset);
    }

    #[test]
    fn rows_carry_the_spans_and_report_changes_only_for_changed_rows() {
        let mut t = terminal(3);
        let mut s = state("hit", &t.grid);
        s.refresh_rows(&t.grid);
        let top = t.grid.view_top_abs();
        let row = (s.current.unwrap().start.line - top) as usize;
        assert_eq!(s.rows[row], [(3, 5, true)]);
        assert!(s.row_changed(row));
        s.drawn = s.rows.clone();
        assert!((0..5).all(|r| !s.row_changed(r)));
        // New output that adds a match changes that row's spans (and the scroll moves the rest).
        t.feed(b"zz hit hit");
        s.refresh_rows(&t.grid);
        let changed: Vec<usize> = (0..5).filter(|&r| s.row_changed(r)).collect();
        assert!(!changed.is_empty() && changed.len() < 5, "{changed:?}");
        // Closing leaves nothing to draw.
        s.open = false;
        s.refresh_rows(&t.grid);
        assert!(s.rows.is_empty() && s.row_changed(row));
    }

    #[test]
    fn a_match_wrapped_across_rows_is_highlighted_on_both() {
        let mut t = Terminal::new(10, 4);
        t.feed(b"abcdefgh_hitt_z");
        let mut s = state("h_hitt_z", &t.grid);
        s.refresh_rows(&t.grid);
        assert_eq!(s.rows[0], [(7, 9, true)]);
        assert_eq!(s.rows[1], [(0, 4, true)]);
    }

    #[test]
    fn case_matters_only_when_asked() {
        let mut t = Terminal::new(20, 3);
        t.feed(b"Hit hit HIT");
        let mut s = state("hit", &t.grid);
        assert_eq!(s.count.starts.len(), 3);
        s.case = true;
        s.requery(&t.grid, false);
        s.run_count(&t.grid, Duration::from_secs(1));
        assert_eq!(s.count.starts.len(), 1);
    }

    #[test]
    fn output_makes_the_count_stale_and_a_resize_looks_the_match_up_again() {
        let mut t = terminal(10);
        let mut s = state("hit", &t.grid);
        assert!(!s.needs_count());
        s.stale = true;
        assert!(s.needs_count());
        t.resize(10, 5);
        s.after_resize(&t.grid);
        assert!(s.current.is_some());
        assert!(s.count.done && !s.stale);
    }
}
