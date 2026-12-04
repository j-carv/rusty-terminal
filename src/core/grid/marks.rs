//! Shell-integration marks (OSC 133): where prompts, commands and their output are.
//!
//! The shell tells the terminal about four points of every command cycle:
//!
//! * `A` ([`MarkKind::PromptStart`]): the prompt begins;
//! * `B` ([`MarkKind::CommandStart`]): the prompt ended, the user types the command;
//! * `C` ([`MarkKind::OutputStart`]): Enter was pressed, the output begins;
//! * `D` ([`MarkKind::CommandEnd`]): the command finished, optionally with an exit code.
//!
//! Marks live **outside the cells**, in one list sorted by absolute line (the M6 numbering:
//! [`Grid::first_abs_line`], [`Grid::screen_top_abs`]), so a cell stays 8 bytes. Only the main
//! screen has marks. Memory is bounded: marks of lines that left the scrollback are dropped
//! and the list never holds more than [`MAX_MARKS`] entries (the oldest go first).
//!
//! # Keeping them right
//! * Scrolling the whole main screen keeps absolute numbers (the line just moves to the
//!   scrollback), so nothing to do. Partial scroll regions, IL/DL and RI move lines inside the
//!   screen: the marks move with them and the ones on lines that fall off disappear.
//! * Erasing whole rows (ED 0/1/2) drops the marks on them; erasing part of a row or a row
//!   with EL keeps the marks, because shells redraw their prompt line that way. ED 3 drops
//!   what the scrollback loses and RIS drops the marks of the (blanked) screen.
//! * A resize rewraps lines and so changes absolute numbers: marks are attached to the
//!   *logical line* (rows chained by soft wraps) and land on its first row afterwards
//!   (`reflow.rs`). Marks on rows that do not fit below the new window are dropped.

use std::ops::Range;

use super::{Cell, Grid};

/// Most marks kept; the oldest are dropped first (about 1000 commands).
pub const MAX_MARKS: usize = 4096;
/// Most pending command events kept for the host (oldest dropped first).
pub const MAX_EVENTS: usize = 64;

/// What an OSC 133 mark says about its line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkKind {
    /// `A`: prompt start.
    PromptStart,
    /// `B`: end of the prompt, start of the command line.
    CommandStart,
    /// `C`: start of the command output.
    OutputStart,
    /// `D`: end of the command (the exit code, when given, is stored next to the mark).
    CommandEnd,
}

impl MarkKind {
    /// The kind for the letter after `133;`.
    pub fn from_letter(letter: u8) -> Option<MarkKind> {
        match letter {
            b'A' => Some(MarkKind::PromptStart),
            b'B' => Some(MarkKind::CommandStart),
            b'C' => Some(MarkKind::OutputStart),
            b'D' => Some(MarkKind::CommandEnd),
            _ => None,
        }
    }

    pub fn letter(self) -> char {
        match self {
            MarkKind::PromptStart => 'A',
            MarkKind::CommandStart => 'B',
            MarkKind::OutputStart => 'C',
            MarkKind::CommandEnd => 'D',
        }
    }
}

/// A command whose output started (OSC 133 `C`). The host timestamps it on receipt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommandStarted {
    /// Matches [`CommandFinished::seq`] of the same command.
    pub seq: u64,
    /// Absolute line of the mark when it arrived (it can move with a later resize).
    pub line: u64,
}

/// A command that ended (OSC 133 `D`). The host timestamps it on receipt; the duration is
/// the time since the [`CommandStarted`] with the same `seq`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommandFinished {
    /// The command started by a `C`, or `None` when no `C` came before (an empty prompt).
    pub seq: Option<u64>,
    pub exit: Option<i32>,
    /// Absolute line of the mark when it arrived.
    pub line: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Mark {
    pub line: u64,
    pub kind: MarkKind,
    pub exit: Option<i32>,
    /// The cursor was at the start of its row when the mark arrived.
    pub bol: bool,
}

/// The sorted list of marks plus the state of the command in progress.
#[derive(Clone, Debug, Default)]
pub(crate) struct ShellMarks {
    marks: Vec<Mark>,
    /// The command whose output started and has not ended.
    pub running: Option<u64>,
    pub next_seq: u64,
    /// Where the command being typed starts: the absolute line and the column of the cursor
    /// when the last `B` arrived. Gone once the command runs, and after a resize (the rows
    /// rewrap) until the next prompt.
    pub input: Option<(u64, usize)>,
    /// Where the cursor was when the last `A` arrived.
    pub prompt: Option<(u64, usize)>,
    /// The last `B` arrived where its `A` did: the marks came ahead of the prompt text (a
    /// console host passes them on at once and paints the text later), so the command starts
    /// where the cursor is when the user begins to type.
    pub early: bool,
    /// The text of the command that started last, until the host takes it.
    pub command: Option<String>,
}

impl ShellMarks {
    pub fn is_empty(&self) -> bool {
        self.marks.is_empty()
    }

    pub fn all(&self) -> &[Mark] {
        &self.marks
    }

    fn lower(&self, line: u64) -> usize {
        self.marks.partition_point(|m| m.line < line)
    }

    /// Marks with `range.start <= line < range.end`.
    pub fn in_range(&self, range: Range<u64>) -> &[Mark] {
        if range.start >= range.end {
            return &[];
        }
        &self.marks[self.lower(range.start)..self.lower(range.end)]
    }

    /// Adds a mark after the ones already on its line. A mark of the same kind on the line
    /// is updated instead (a repainted prompt repeats its marks).
    pub fn insert(&mut self, mark: Mark) {
        let (lo, hi) = (self.lower(mark.line), self.lower(mark.line + 1));
        if let Some(old) = self.marks[lo..hi].iter_mut().find(|m| m.kind == mark.kind) {
            *old = mark;
            return;
        }
        self.marks.insert(hi, mark);
        if self.marks.len() > MAX_MARKS {
            self.marks.drain(..self.marks.len() - MAX_MARKS);
        }
    }

    /// Drops the marks of lines older than `first` (they left the scrollback).
    pub fn prune_before(&mut self, first: u64) {
        let n = self.lower(first);
        self.marks.drain(..n);
    }

    /// Drops the marks on lines `from..to`.
    pub fn drop_range(&mut self, from: u64, to: u64) {
        if from < to {
            let (lo, hi) = (self.lower(from), self.lower(to));
            self.marks.drain(lo..hi);
        }
    }

    /// Drops every mark on `line` and after it.
    pub fn truncate_from(&mut self, line: u64) {
        let n = self.lower(line);
        self.marks.truncate(n);
    }

    /// Removes and returns the marks on `line` and after it.
    pub fn split_from(&mut self, line: u64) -> Vec<Mark> {
        let n = self.lower(line);
        self.marks.split_off(n)
    }

    /// Removes and returns the marks on lines `from..to`.
    pub fn take_range(&mut self, from: u64, to: u64) -> Vec<Mark> {
        let (lo, hi) = (self.lower(from), self.lower(to.max(from)));
        self.marks.drain(lo..hi).collect()
    }

    /// Moves every mark on `line` and after it by `delta` lines.
    pub fn shift_from(&mut self, line: u64, delta: i64) {
        let n = self.lower(line);
        for m in &mut self.marks[n..] {
            m.line = m.line.saturating_add_signed(delta);
        }
    }

    /// Inserts sorted `batch` after the marks older than line `at`.
    pub fn insert_batch(&mut self, at: u64, batch: Vec<Mark>) {
        let n = self.lower(at);
        self.marks.splice(n..n, batch);
        if self.marks.len() > MAX_MARKS {
            self.marks.drain(..self.marks.len() - MAX_MARKS);
        }
    }

    /// Lines `lo..=hi` scrolled by `n` (`up` moves them toward `lo`): marks on the lines
    /// that fall off the edge are dropped, the others move with their line.
    pub fn scroll_range(&mut self, lo: u64, hi: u64, n: u64, up: bool) {
        if up {
            self.drop_range(lo, lo + n);
            self.shift_range(lo + n, hi + 1, -(n as i64));
        } else {
            self.drop_range((hi + 1).saturating_sub(n).max(lo), hi + 1);
            self.shift_range(lo, (hi + 1).saturating_sub(n).max(lo), n as i64);
        }
    }

    fn shift_range(&mut self, from: u64, to: u64, delta: i64) {
        let (lo, hi) = (self.lower(from), self.lower(to.max(from)));
        for m in &mut self.marks[lo..hi] {
            m.line = m.line.saturating_add_signed(delta);
        }
    }
}

fn push_capped<T>(queue: &mut Vec<T>, item: T) {
    if queue.len() >= MAX_EVENTS {
        queue.remove(0);
    }
    queue.push(item);
}

impl Grid {
    // ----- API for the window layer -----

    /// The marks on absolute lines `range`, in line order (and arrival order within a line):
    /// `(line, kind, exit code)`; the exit code only exists on `CommandEnd` marks.
    pub fn marks_in(
        &self,
        range: Range<u64>,
    ) -> impl Iterator<Item = (u64, MarkKind, Option<i32>)> + '_ {
        self.marks
            .in_range(range)
            .iter()
            .map(|m| (m.line, m.kind, m.exit))
    }

    /// Number of marks stored.
    pub fn mark_count(&self) -> usize {
        self.marks.all().len()
    }

    /// The closest prompt start (`A`) on a line before `from`.
    pub fn prev_prompt(&self, from: u64) -> Option<u64> {
        let before = self.marks.in_range(0..from);
        before
            .iter()
            .rev()
            .find(|m| m.kind == MarkKind::PromptStart)
            .map(|m| m.line)
    }

    /// The closest prompt start (`A`) on a line after `from`.
    pub fn next_prompt(&self, from: u64) -> Option<u64> {
        let rest = self.marks.in_range(from.saturating_add(1)..u64::MAX);
        rest.iter()
            .find(|m| m.kind == MarkKind::PromptStart)
            .map(|m| m.line)
    }

    /// The lines `(first, last)` (inclusive, absolute) of the output of the latest command:
    /// from its `C` mark to its `D` mark, or to the cursor while it still runs. The output
    /// starts on the line after `C` when the cursor was not at the start of a row then, and
    /// it ends on the line before `D` when `D` came at the start of a row (the usual case
    /// after output ending in a newline). `None` without a `C` mark or for empty output.
    pub fn last_command_output(&self) -> Option<(u64, u64)> {
        let marks = self.marks.all();
        let ci = marks
            .iter()
            .rposition(|m| m.kind == MarkKind::OutputStart)?;
        let c = marks[ci];
        let start = c.line + u64::from(!c.bol);
        let after = marks[ci + 1..]
            .iter()
            .find(|m| m.kind == MarkKind::CommandEnd);
        let end = match after {
            Some(d) => d.line.checked_sub(u64::from(d.bol))?,
            None => {
                let cursor = self.screen_top_abs() + self.cur.row as u64;
                cursor.checked_sub(u64::from(self.cursor_at_row_start()))?
            }
        };
        (start <= end).then_some((start, end))
    }

    // ----- used by the VT handler -----

    fn cursor_at_row_start(&self) -> bool {
        self.cur.col == 0 && !self.cur.pending_wrap
    }

    /// Records an OSC 133 mark at the cursor line (main screen only) and queues the command
    /// events for the host.
    pub(crate) fn add_shell_mark(&mut self, kind: MarkKind, exit: Option<i32>) {
        if self.alt_active {
            return;
        }
        let line = self.screen_top_abs() + self.cur.row as u64;
        let bol = self.cursor_at_row_start();
        if kind == MarkKind::OutputStart {
            let (row, end) = self.cursor_end();
            let typed = self.typed_to(row, end);
            self.marks.command = typed
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty());
        }
        self.place_input(kind, (line, self.cur.col));
        self.marks.insert(Mark {
            line,
            kind,
            exit,
            bol,
        });
        match kind {
            MarkKind::OutputStart => {
                let seq = self.marks.next_seq;
                self.marks.next_seq += 1;
                self.marks.running = Some(seq);
                push_capped(&mut self.command_started, CommandStarted { seq, line });
            }
            MarkKind::CommandEnd => {
                let seq = self.marks.running.take();
                let done = CommandFinished { seq, exit, line };
                push_capped(&mut self.command_finished, done);
            }
            _ => {}
        }
    }

    /// Keeps track of where the command line starts as mark `kind` arrives at `at`.
    fn place_input(&mut self, kind: MarkKind, at: (u64, usize)) {
        let marks = &mut self.marks;
        marks.early = kind == MarkKind::CommandStart && marks.prompt == Some(at);
        marks.input = (kind == MarkKind::CommandStart && !marks.early).then_some(at);
        if kind == MarkKind::PromptStart {
            marks.prompt = Some(at);
        }
    }

    /// The user is about to type. When the marks of the prompt came ahead of its text, the
    /// command line starts here.
    pub fn input_begins(&mut self) {
        if self.marks.early && !self.alt_active {
            self.marks.early = false;
            let line = self.screen_top_abs() + self.cur.row as u64;
            self.marks.input = Some((line, self.cur.col));
        }
    }

    /// Drops the marks of lines that left the scrollback.
    pub(crate) fn prune_marks(&mut self) {
        self.prune_images();
        if !self.marks.is_empty() {
            let first = self.scrollback.first_abs();
            self.marks.prune_before(first);
        }
    }

    /// Screen rows `top..=bottom` scrolled by `n` lines inside the screen (not into the
    /// scrollback): the marks move with their lines.
    pub(crate) fn scroll_marks(&mut self, top: usize, bottom: usize, n: usize, up: bool) {
        self.scroll_images(top, bottom, n, up);
        if self.alt_active || self.marks.is_empty() {
            return;
        }
        let base = self.screen_top_abs();
        let (lo, hi) = (base + top as u64, base + bottom as u64);
        self.marks.scroll_range(lo, hi, n as u64, up);
    }

    /// Whole screen rows `from..to` were blanked.
    pub(crate) fn erase_marks(&mut self, from: usize, to: usize) {
        self.erase_images(from, to);
        if self.alt_active || self.marks.is_empty() {
            return;
        }
        let base = self.screen_top_abs();
        self.marks.drop_range(base + from as u64, base + to as u64);
    }

    /// The marks of every row of the screen are gone (RIS) and any command in progress is
    /// forgotten. Marks in the scrollback stay with their text.
    pub(crate) fn reset_marks(&mut self) {
        self.reset_images();
        let top = self.screen_top_abs();
        self.marks.truncate_from(top);
        self.marks.running = None;
        self.marks.input = None;
        self.marks.early = false;
    }

    /// The command line being typed at a prompt of a shell that sends OSC 133: the text from
    /// the `B` mark to the cursor. `None` away from a prompt, on the alternate screen, and
    /// while there is text after the cursor (the cursor is in the middle of the line, or the
    /// shell is showing something of its own there).
    pub fn input_line(&self) -> Option<String> {
        let (row, end) = self.cursor_end();
        let blank = |c: &Cell| c.is_pad() || (!c.is_cluster() && matches!(c.payload(), 0 | 0x20));
        if !self.row(row).cells[end..].iter().all(blank) {
            return None;
        }
        self.typed_to(row, end)
    }

    /// The command that started last (the text between its `B` and `C` marks), once.
    pub fn take_command(&mut self) -> Option<String> {
        self.marks.command.take()
    }

    /// The cursor's row and the column after the last cell written before it.
    fn cursor_end(&self) -> (usize, usize) {
        let end = match self.cur.pending_wrap {
            true => self.cols,
            false => self.cur.col.min(self.cols),
        };
        (self.cur.row, end)
    }

    /// The text from the `B` mark to column `end` of screen row `row`, over the rows a soft
    /// wrap joins. `None` without a `B` mark, and for a command of several lines.
    fn typed_to(&self, row: usize, end: usize) -> Option<String> {
        let (line, col) = self.marks.input.filter(|_| !self.alt_active)?;
        let first = usize::try_from(line.checked_sub(self.screen_top_abs())?).ok()?;
        if first > row || (first == row && end < col) {
            return None;
        }
        let mut text = String::new();
        for r in first..=row {
            let from = if r == first { col.min(self.cols) } else { 0 };
            let to = if r == row { end } else { self.cols };
            for &cell in &self.row(r).cells[from..to.max(from)] {
                self.push_cell_text(cell, &mut text);
            }
            // A row ended by a newline: only the cursor waiting at the start of the next row
            // may follow it.
            if r < row && !self.row(r).wrapped && (r + 1 < row || end > 0) {
                return None;
            }
        }
        Some(text)
    }
}

#[cfg(test)]
mod tests;
