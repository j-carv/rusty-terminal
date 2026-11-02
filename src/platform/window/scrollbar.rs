//! The overlay scrollbar (a child module of `window`, so it shares the state).
//!
//! A thin thumb over the right edge of the body, drawn on top of the grid (it takes no
//! columns). It shows while the view is scrolled back, while the pointer is over the hot zone
//! along the edge or drags the thumb, and for `SCROLLBAR_LINGER_MS` after the last scroll. The
//! linger ends with one one-shot timer (`TIMER_SCROLLBAR`, armed by a scroll and killed when it
//! fires); nothing else keeps a timer, and hover comes from the mouse messages.
//!
//! Command marks: while the scrollbar is up, a tick along the rail for every finished command of
//! a shell that speaks OSC 133 (muted when it worked, the theme's red when it failed; see
//! `core::shellui::command_ticks`), unless `[shell_integration] marks` is off. They are part of
//! the shape that decides whether the rows are redrawn, so nothing is computed while the
//! scrollbar is hidden.
//!
//! Painting: when the thumb's shape (rectangle or hover variant) differs from what the back
//! buffer holds, every grid row is redrawn (the thumb may have covered cells) after the old
//! thumb is wiped; the thumb is then painted over the rows each frame, which is idempotent.
//! A click on the thumb starts a drag (the pointer stays captured), a click on the rail
//! above or below pages towards older or newer lines.

use super::{kill_timer, set_timer, Outcome, State, TIMER_SCROLLBAR};
use crate::core::chrome::{
    inset, scrollbar, scrollbar_drag, scrollbar_hit, scrollbar_visible, ScrollbarHit,
    ScrollbarLayout, SCROLLBAR_LINGER_MS,
};
use crate::core::input::Button;
use crate::core::layout::Rect as PxRect;
use crate::core::shellui::grid_ticks;
use std::time::Instant;

/// Ticks along the rail: `(y, flag)`, where the flag is "current match" for a search and
/// "failed" for a command.
type Ticks = Vec<(u32, bool)>;

/// What the back buffer shows of the scrollbar: the thumb, whether it is the hover variant, the
/// search ticks and the command ticks.
pub(super) type Shape = (PxRect, bool, Ticks, Ticks);

/// The scrollbar to draw: its rectangles, the hover variant and both kinds of ticks.
type Wanted = (ScrollbarLayout, bool, Ticks, Ticks);

/// Scrollbar state that lives between messages.
#[derive(Default)]
pub(super) struct ScrollbarState {
    /// The pointer is over the hot zone along the right edge.
    hover: bool,
    /// While the thumb is dragged: distance from the thumb's top to the pointer.
    grab: Option<i32>,
    /// When the view last scrolled.
    activity: Option<Instant>,
    /// `display_offset` at the last check, to notice scrolling from any source.
    last_offset: usize,
    /// Scrollback length at the last check: output that grows it while the view is scrolled
    /// back moves the offset along with it, which is not the user scrolling.
    last_history: usize,
    /// The thumb as drawn into the back buffer.
    pub drawn: Option<Shape>,
}

impl ScrollbarState {
    /// A tab comes to the front: what the previous tab drew or was doing (hover, a drag, the
    /// linger) is not this tab's.
    pub(super) fn reset_for_activation(&mut self) {
        self.hover = false;
        self.grab = None;
        self.activity = None;
        self.drawn = None;
    }
}

impl State {
    /// The pane the scrollbar floats over; with several panes, inside the focus ring.
    pub(super) fn scrollbar_area(&self) -> PxRect {
        let pane = self.cur_pane_rect();
        if self.panes_shared() {
            inset(pane, self.renderer.metrics().focus_border)
        } else {
            pane
        }
    }

    /// The scrollbar's rectangles for the current scroll position, whether visible or not;
    /// `None` without scrollback (and on the alternate screen, which has none).
    fn scrollbar_layout(&self, wide: bool) -> Option<ScrollbarLayout> {
        let grid = &self.session.term.grid;
        if grid.is_alt_screen() {
            return None;
        }
        let history = grid.scrollback().len();
        let rows = grid.rows();
        scrollbar(
            self.scrollbar_area(),
            history + rows,
            history - grid.display_offset().min(history),
            rows,
            wide,
            self.renderer.metrics(),
        )
    }

    /// The widest rail of the pane (what a repaint of the ticks must cover).
    pub(super) fn scrollbar_layout_wide(&self) -> Option<ScrollbarLayout> {
        self.scrollbar_layout(true)
    }

    /// Hovered or dragged: the wide, stronger variant.
    fn scrollbar_engaged(&self) -> bool {
        self.sb.hover || self.sb.grab.is_some()
    }

    fn ms_since_scroll(&self) -> u32 {
        self.sb.activity.map_or(u32::MAX, |t| {
            t.elapsed().as_millis().min(u128::from(u32::MAX)) as u32
        })
    }

    /// The thumb that should be on screen now, its variant and the search ticks, if any. An open
    /// search with matches keeps the scrollbar up, so the ticks can be seen.
    #[inline(never)]
    fn scrollbar_wanted(&self) -> Option<Wanted> {
        let engaged = self.scrollbar_engaged();
        let layout = self.scrollbar_layout(engaged)?;
        let ticks = self.search_ticks(&layout);
        let ms = if ticks.is_empty() {
            self.ms_since_scroll()
        } else {
            0
        };
        let offset = self.session.term.grid.display_offset();
        if !scrollbar_visible(offset, ms, engaged) {
            return None;
        }
        let marks = if self.config.shell_integration.marks {
            grid_ticks(&self.session.term.grid, layout.track)
        } else {
            Vec::new()
        };
        Some((layout, engaged, ticks, marks))
    }

    /// What identifies the scrollbar on screen. At rest the tick of the current match is not
    /// part of it: ticks sit in the padding and the rail is wiped before every paint, so a
    /// moving tick costs no row. While hovered the rail overlaps the text, so any change counts.
    #[inline(never)]
    fn scrollbar_shape(&self) -> Option<Shape> {
        self.scrollbar_wanted().map(|(l, wide, mut ticks, marks)| {
            if !wide {
                ticks.iter_mut().for_each(|t| t.1 = false);
            }
            (l.thumb, wide, ticks, marks)
        })
    }

    /// The scrollbar differs from what was drawn, so the grid rows must be redrawn.
    pub(super) fn scrollbar_changed(&self) -> bool {
        self.scrollbar_shape() != self.sb.drawn
    }

    /// Before the rows are drawn: wipes the old thumb when the scrollbar changed.
    pub(super) fn scrollbar_prepare_paint(&mut self) {
        let old = self.sb.drawn.as_ref().map(|d| d.0);
        if let Some(old) = old.filter(|_| self.scrollbar_changed()) {
            self.renderer.clear_area(old);
        }
    }

    /// After the rows are drawn: paints the thumb on top and remembers it.
    pub(super) fn scrollbar_paint(&mut self) {
        let wanted = self.scrollbar_wanted();
        if let Some((layout, wide, ticks, marks)) = &wanted {
            if !wide && !(ticks.is_empty() && marks.is_empty()) {
                self.renderer.clear_area(layout.track);
            }
            self.renderer.paint_scrollbar(layout, *wide, ticks, marks);
        }
        let shape = self.scrollbar_shape();
        if cfg!(debug_assertions) {
            let marks = |s: &Option<Shape>| s.as_ref().map(|s| s.3.clone()).unwrap_or_default();
            let new = marks(&shape);
            if new != marks(&self.sb.drawn) {
                let failed = new.iter().filter(|t| t.1).count();
                eprintln!("rterm: scrollbar marks: n={} failed={failed}", new.len());
            }
        }
        self.sb.drawn = shape;
    }

    /// Notices a change of the scroll position (from the wheel, keys, a drag, typing...): the
    /// scrollbar shows for the linger time, ended by a one-shot timer. Re-arming restarts it.
    pub(super) fn note_scroll(&mut self) {
        let grid = &self.session.term.grid;
        let (offset, history) = (grid.display_offset(), grid.scrollback().len());
        let moved = offset as isize - self.sb.last_offset as isize;
        let grown = history as isize - self.sb.last_history as isize;
        self.sb.last_offset = offset;
        self.sb.last_history = history;
        let anchored = offset > 0 && moved == grown;
        if moved == 0 || anchored {
            return;
        }
        self.sb.activity = Some(Instant::now());
        set_timer(self.hwnd, TIMER_SCROLLBAR, SCROLLBAR_LINGER_MS);
    }

    /// `TIMER_SCROLLBAR`: the linger is over; the thumb goes away unless it is engaged or the
    /// view is still scrolled back (then it stays by itself).
    pub(super) fn on_scrollbar_timer(&mut self) -> Outcome {
        kill_timer(self.hwnd, TIMER_SCROLLBAR);
        Outcome {
            update: self.invalidate_all_panes(),
            ..Outcome::handled()
        }
    }

    /// True if the pointer at client position `at` is over the hot zone along the edge.
    fn in_scrollbar_hot_zone(&self, at: (i32, i32)) -> bool {
        let Some(layout) = self.scrollbar_layout(false) else {
            return false;
        };
        at.0 >= 0 && at.1 >= 0 && layout.hot.contains(at.0 as u32, at.1 as u32)
    }

    /// Sets the hover flag; true when it changed.
    pub(super) fn set_scrollbar_hover(&mut self, hover: bool) -> bool {
        std::mem::replace(&mut self.sb.hover, hover) != hover
    }

    /// Pointer motion: a thumb drag scrolls (consumed); otherwise the hover flag follows the
    /// pointer and the grid rows are invalidated when the thumb changes.
    pub(super) fn scrollbar_motion(&mut self, at: (i32, i32)) -> Option<Outcome> {
        if let Some(grab) = self.sb.grab {
            let layout = self.scrollbar_layout(true)?;
            let line = scrollbar_drag(&layout, grab, at.1);
            let history = self.session.term.grid.scrollback().len();
            self.session
                .term
                .grid
                .set_display_offset(history.saturating_sub(line));
            return Some(Outcome {
                update: self.invalidate_dirty(),
                ..Outcome::handled()
            });
        }
        if self.mouse.held == 0 && !self.mouse.selecting {
            let hot = self.in_scrollbar_hot_zone(at);
            if self.set_scrollbar_hover(hot) {
                self.invalidate_dirty();
            }
        }
        None
    }

    /// A button message: the left button on the thumb or the rail (consumed), and the release
    /// that ends a thumb drag. `None` for anything else.
    pub(super) fn scrollbar_button(
        &mut self,
        button: Button,
        down: bool,
        at: (i32, i32),
    ) -> Option<Outcome> {
        if button != Button::Left {
            return None;
        }
        if !down {
            self.sb.grab.take()?;
            self.release_capture();
            let hot = self.in_scrollbar_hot_zone(at);
            self.set_scrollbar_hover(hot);
            return Some(Outcome {
                update: self.invalidate_dirty(),
                ..Outcome::handled()
            });
        }
        if self.mouse.held != 0 || self.mouse.selecting {
            return None;
        }
        let layout = self.scrollbar_layout(true)?;
        let hit = scrollbar_hit(&layout, at.0, at.1);
        let page = self.session.term.grid.rows().saturating_sub(1).max(1) as isize;
        match hit {
            ScrollbarHit::None => return None,
            ScrollbarHit::Thumb => {
                self.sb.grab = Some(at.1 - layout.thumb.y as i32);
                self.set_scrollbar_hover(true);
                self.capture();
            }
            ScrollbarHit::TrackAbove => self.session.term.grid.scroll_display(page),
            ScrollbarHit::TrackBelow => self.session.term.grid.scroll_display(-page),
        }
        Some(Outcome {
            update: self.invalidate_dirty(),
            ..Outcome::handled()
        })
    }

    /// The capture was lost in the middle of a thumb drag.
    pub(super) fn scrollbar_capture_lost(&mut self) {
        self.sb.grab = None;
    }
}
