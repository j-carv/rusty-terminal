//! The grid side of inline images (the store itself is `core::graphics`): where the cursor
//! is, how the cursor moves after an image, and keeping placements right when lines scroll,
//! are erased or leave the scrollback. Placements of the main screen are anchored to absolute
//! lines, like the shell marks (`marks.rs`); the hooks below are called next to the mark ones.

use super::Grid;
use crate::core::graphics::{Advance, Anchor, Output};
use crate::core::scrollback::LineBuf;

/// Where a placement sat before a rewrap: its old line, the number of the logical line it was on
/// (counted from the start of the rewrapped part) and how many rows into that line.
pub(crate) type ImageAnchor = (u64, u64, u64);

impl Grid {
    /// Where the cursor is, for the image commands.
    pub(crate) fn gfx_anchor(&self) -> Anchor {
        Anchor {
            alt: self.alt_active,
            top: if self.alt_active {
                0
            } else {
                self.screen_top_abs()
            },
            rows: self.rows as u32,
            cols: self.cols as u32,
            row: self.cur.row as u32,
            col: self.cur.col as u32,
        }
    }

    /// Sets the pixel size of a cell (reported to programs and used to size images).
    pub fn set_cell_pixels(&mut self, w: u32, h: u32) {
        self.gfx.set_cell_size(w, h);
    }

    /// Writes the reply of an image command and moves the cursor as it asks.
    pub(crate) fn gfx_apply(&mut self, out: Output) {
        self.pending_responses.extend_from_slice(&out.reply);
        if let Some(adv) = out.advance {
            self.gfx_advance(adv);
        }
        self.gfx_flush();
    }

    fn gfx_advance(&mut self, adv: Advance) {
        // Lines first (scrolling at the bottom margin), then the column.
        for _ in 0..adv.down.min(4 * self.rows as u32) {
            self.index();
        }
        self.cur.pending_wrap = false;
        let col = match adv.right {
            Some(n) => (self.cur.col + n as usize).min(self.cols - 1),
            None => 0,
        };
        self.cur.col = col;
    }

    /// Marks the rows of the viewport the store changed as dirty.
    pub(crate) fn gfx_flush(&mut self) {
        let (main, alt) = self.gfx.take_dirty();
        if let (Some((first, last)), false) = (main, self.alt_active) {
            let top = self.view_top_abs();
            let from = first.max(top);
            let to = last.min(top + self.rows as u64 - 1);
            for line in from..=to {
                if line >= top {
                    let row = (line - top) as usize;
                    if let Some(w) = self.dirty.get_mut(row / 64) {
                        *w |= 1 << (row % 64);
                    }
                }
            }
        }
        if let (Some((first, last)), true) = (alt, self.alt_active) {
            for row in first..=last.min(self.rows as u64 - 1) {
                let row = row as usize;
                if let Some(w) = self.dirty.get_mut(row / 64) {
                    *w |= 1 << (row % 64);
                }
            }
        }
    }

    // ----- hooks next to the shell-mark ones -----

    /// Lines before the oldest scrollback line are gone.
    pub(crate) fn prune_images(&mut self) {
        if self.gfx.has_placements() {
            let first = self.scrollback.first_abs();
            self.gfx.prune_before(first);
            self.gfx_flush();
        }
    }

    /// Screen rows `top..=bottom` scrolled by `n` lines inside the screen.
    pub(crate) fn scroll_images(&mut self, top: usize, bottom: usize, n: usize, up: bool) {
        if !self.gfx.has_placements() {
            return;
        }
        let base = if self.alt_active {
            0
        } else {
            self.screen_top_abs()
        };
        let (lo, hi) = (base + top as u64, base + bottom as u64);
        self.gfx
            .scroll_region(self.alt_active, lo, hi, n as u64, up);
        self.gfx_flush();
    }

    /// Whole screen rows `from..to` were blanked.
    pub(crate) fn erase_images(&mut self, from: usize, to: usize) {
        if !self.gfx.has_placements() {
            return;
        }
        let base = if self.alt_active {
            0
        } else {
            self.screen_top_abs()
        };
        self.gfx.erase_rows(self.alt_active, base, from, to);
        self.gfx_flush();
    }

    /// RIS: the placements on the screens are gone (the ones wholly in the scrollback stay).
    pub(crate) fn reset_images(&mut self) {
        self.gfx
            .erase_rows(false, self.screen_top_abs(), 0, self.rows);
        self.gfx.drop_alt();
        self.gfx.clear_receiving();
        self.gfx_flush();
    }

    /// The screen got shorter: placements on rows that no longer exist go.
    pub(crate) fn truncate_images(&mut self, rows: usize) {
        if !self.gfx.has_placements() {
            return;
        }
        self.gfx
            .truncate_from(false, self.scrollback.end_abs() + rows as u64);
        self.gfx.truncate_from(true, rows as u64);
        self.gfx_flush();
    }

    // ----- rewrapping -----
    //
    // A resize that changes the width rewraps lines, so absolute numbers change. Placements
    // follow their *logical line* (rows chained by soft wraps), like the shell marks do.

    fn row_is_wrapped(&self, abs: u64, buf: &mut LineBuf) -> bool {
        let end = self.scrollback.end_abs();
        if abs < end {
            self.scrollback.get_abs(abs, buf) && buf.wrapped
        } else {
            self.main
                .get((abs - end) as usize)
                .is_some_and(|r| r.wrapped)
        }
    }

    /// For the placements on lines `from..to`: where they sit, in logical lines.
    pub(crate) fn image_anchors(&self, from: u64, to: u64) -> Vec<ImageAnchor> {
        let mut lines: Vec<u64> = self
            .gfx
            .main_lines()
            .into_iter()
            .filter(|l| (from..to).contains(l))
            .collect();
        lines.sort_unstable();
        lines.dedup();
        let Some(&last) = lines.last() else {
            return Vec::new();
        };
        let mut out = Vec::with_capacity(lines.len());
        let (mut k, mut start, mut next) = (0u64, from, 0usize);
        let mut buf = LineBuf::new();
        for abs in from..=last {
            if lines.get(next) == Some(&abs) {
                out.push((abs, k, abs - start));
                next += 1;
            }
            if !self.row_is_wrapped(abs, &mut buf) {
                k += 1;
                start = abs + 1;
            }
        }
        out
    }

    /// Puts the placements recorded by [`Grid::image_anchors`] on the rewrapped lines
    /// `from..new_to` (the old ones were `from..old_to`); lines after `old_to` shift.
    pub(crate) fn image_remap(
        &mut self,
        from: u64,
        old_to: u64,
        new_to: u64,
        anchors: Vec<ImageAnchor>,
    ) {
        if !self.gfx.has_placements() {
            return;
        }
        // Start line of every logical line of the new layout.
        let mut starts: Vec<u64> = Vec::new();
        if !anchors.is_empty() {
            let need = anchors.iter().map(|a| a.1).max().unwrap_or(0);
            let mut buf = LineBuf::new();
            let mut open = true;
            for abs in from..new_to {
                if open {
                    starts.push(abs);
                    open = false;
                }
                if !self.row_is_wrapped(abs, &mut buf) {
                    open = true;
                    if starts.len() as u64 > need + 1 {
                        break;
                    }
                }
            }
        }
        let shift = new_to as i64 - old_to as i64;
        self.gfx.remap_main(|line| {
            if line < from {
                return Some(line);
            }
            if line >= old_to {
                return line.checked_add_signed(shift);
            }
            let &(_, k, j) = anchors.iter().find(|a| a.0 == line)?;
            let start = *starts.get(k as usize)?;
            let next = starts.get(k as usize + 1).copied().unwrap_or(new_to);
            let new = start + j.min(next.saturating_sub(start + 1));
            (new < new_to).then_some(new)
        });
        self.gfx_flush();
    }

    pub(crate) fn image_anchors_for_resize(&self) -> (u64, u64, Vec<ImageAnchor>) {
        if !self.gfx.has_placements() {
            return (0, 0, Vec::new());
        }
        let from = self.eager_start();
        let to = self.end_abs_line();
        (from, to, self.image_anchors(from, to))
    }

    pub(crate) fn image_remap_after_resize(
        &mut self,
        kept: (u64, u64, Vec<ImageAnchor>),
        rows: usize,
    ) {
        let (from, old_to, anchors) = kept;
        if !self.gfx.has_placements() {
            return;
        }
        let new_to = self.scrollback.end_abs() + rows as u64;
        self.image_remap(from, old_to, new_to, anchors);
    }
}
