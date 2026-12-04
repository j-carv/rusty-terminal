//! The toast of `rusty.notify` (docs/MODS.md, 9.2): one line over the bottom right of the
//! pane in front, for a few seconds. It lives in the back buffer like the suggestion list:
//! drawn after the rows, and the rows under it are marked dirty when it goes. Its timer is
//! one-shot and exists only while the toast is on screen (`TIMER_TOAST`).

use super::{kill_timer, set_timer, Outcome, State, TIMER_TOAST};
use crate::core::mods::toast;

impl State {
    /// Shows `text` of mod `who`, in place of the toast on screen if there is one.
    pub(super) fn toast_show(&mut self, who: &str, text: &str) {
        let line = toast::line(who, text);
        if line.trim().is_empty() {
            return;
        }
        let ms = toast::shown_ms(&line);
        self.toast_rows_dirty();
        self.toast = Some(line);
        set_timer(self.hwnd, TIMER_TOAST, ms);
        self.toast_rows_dirty();
        self.invalidate_dirty();
    }

    /// `TIMER_TOAST`: the toast goes.
    pub(super) fn on_toast_timer(&mut self) -> Outcome {
        kill_timer(self.hwnd, TIMER_TOAST);
        self.toast_rows_dirty();
        self.toast = None;
        Outcome {
            update: self.invalidate_dirty(),
            ..Outcome::handled()
        }
    }

    /// The row the toast sits on is drawn again (so it is painted or erased).
    fn toast_rows_dirty(&mut self) {
        let grid = &mut self.session.term.grid;
        let row = grid.rows().saturating_sub(2);
        grid.mark_dirty(row);
    }

    /// Paints the toast over the pane (after its rows).
    pub(super) fn toast_paint(&mut self) {
        let rows = self.session.term.grid.rows();
        if let Some(line) = self.toast.as_deref() {
            self.renderer.paint_toast(line, rows.saturating_sub(2));
        }
    }
}
