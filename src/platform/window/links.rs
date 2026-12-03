//! Clickable links (a child module of `window`, so it shares the state).
//!
//! * What is a link: an OSC 8 hyperlink, a plain URL on screen (`http://`, `https://`, `file://`,
//!   `www.`), or, with `[shell_integration] editor` set, a file path followed by `:line` or
//!   `:line:col` that exists. Only `http`, `https`, `file` and `mailto` ever open (see
//!   `core::shellui::classify_uri`: no other scheme, no program through a `file:` link).
//! * Hover: while **Ctrl** is held and the terminal itself has the mouse (the program does not
//!   track it, or Shift hands it back), the link under the pointer is underlined and the pointer
//!   becomes a hand. The state is per pane (`LinkState` travels in `Parked` like the search
//!   box) and is recomputed from the pointer position whenever rows are invalidated, so output
//!   and scrolling move it along. Ctrl comes from the mouse message (`MK_CONTROL`) and from the
//!   Ctrl key messages, so no timer is needed.
//! * Painting: the underline is drawn over the rows after they are painted (`link_paint`); a
//!   row is repainted when its span differs from the drawn one, like the selection.
//! * Click: **Ctrl+click** on a link opens it (`shell32::open`, loaded when first used) and is
//!   not a selection; without Ctrl the click keeps its meaning. With `RTERM_OPEN_LOG=1` nothing
//!   is launched: the target is logged (`rterm: open url: ...`), which the tests use.

use super::{Outcome, State};
use crate::core::grid::Grid;
use crate::core::input;
use crate::core::search::Pos;
use crate::core::selection::{hyperlink_span, path_at, url_at};
use crate::core::shellui::{classify_uri, editor_command, parse_path_loc, Link};
use crate::sys::shell32;
use crate::sys::user32::{self as u32api, Wparam};
use std::path::Path;

/// The link under the pointer and its extent.
pub(super) struct Hover {
    first: Pos,
    last: Pos,
    pub(super) link: Link,
}

/// Link state that lives between messages.
#[derive(Default)]
pub(super) struct LinkState {
    ctrl: bool,
    shift: bool,
    /// Last pointer position over this pane, in client pixels.
    at: Option<(i32, i32)>,
    hover: Option<Hover>,
    /// Per viewport row, the underlined columns now, and as last drawn.
    rows: Vec<Option<(usize, usize)>>,
    drawn: Vec<Option<(usize, usize)>>,
}

impl LinkState {
    /// Forgets what was drawn (everything is painted again).
    pub(super) fn forget_drawn(&mut self) {
        self.drawn.clear();
    }

    /// The underline of row `r` differs from what is on screen.
    pub(super) fn row_changed(&self, r: usize) -> bool {
        self.rows.get(r).copied().flatten() != self.drawn.get(r).copied().flatten()
    }

    /// Remembers what was drawn for `rows`.
    pub(super) fn drawn_rows(&mut self, rows: &[usize]) {
        if self.rows.is_empty() && self.drawn.is_empty() {
            return;
        }
        for &r in rows {
            if self.drawn.len() <= r {
                self.drawn.resize(r + 1, None);
            }
            self.drawn[r] = self.rows.get(r).copied().flatten();
        }
    }

    /// Nothing is underlined, nor waiting to be wiped.
    fn idle(&self) -> bool {
        self.hover.is_none() && self.rows.iter().chain(&self.drawn).all(Option::is_none)
    }

    /// The pane lost the pointer or the focus.
    pub(super) fn clear(&mut self) {
        self.ctrl = false;
        self.at = None;
    }
}

impl Link {
    fn kind(&self) -> &'static str {
        match self {
            Link::Open(_) => "url",
            Link::OpenPath(_) => "path",
            Link::Edit(_) => "editor",
        }
    }
}

/// The link at `pos`, checked against the file system (a `file:` target or a source file has to
/// exist; a relative one is looked up in the folder the shell reported).
fn find_link(grid: &Grid, pos: Pos, editor: bool) -> Option<Hover> {
    let (first, last, link) = if let Some((a, b, uri)) = hyperlink_span(grid, pos) {
        (a, b, classify_uri(uri)?)
    } else if let Some((a, b, url)) = url_at(grid, pos) {
        (a, b, classify_uri(&url)?)
    } else if editor {
        let (a, b, text) = path_at(grid, pos)?;
        let mut loc = parse_path_loc(&text)?;
        let path = Path::new(&loc.path);
        let full = if path.is_absolute() {
            path.to_path_buf()
        } else {
            Path::new(grid.cwd.as_deref()?).join(path)
        };
        if !full.is_file() {
            return None;
        }
        loc.path = full.to_string_lossy().into_owned();
        (a, b, Link::Edit(loc))
    } else {
        return None;
    };
    let exists = match &link {
        Link::OpenPath(p) => Path::new(p).exists(),
        _ => true,
    };
    exists.then_some(Hover { first, last, link })
}

impl State {
    /// True if the pointer at `at` is over the text of the focused pane.
    fn in_text_area(&self, at: (i32, i32)) -> bool {
        let g = self.geometry();
        at.0 >= g.origin.0
            && at.1 >= g.origin.1
            && at.0 < g.origin.0 + g.cols as i32 * g.cell_w
            && at.1 < g.origin.1 + g.rows as i32 * g.cell_h
            && self.pointer_in_focus_pane(at)
    }

    /// The link a Ctrl+click or a Ctrl hover at `at` would use, if the terminal has the mouse.
    pub(super) fn link_at_pointer(&self, at: (i32, i32), shift: bool) -> Option<Hover> {
        let modes = self.mouse_input_modes();
        if input::should_app_receive_mouse(&modes, shift) || !self.in_text_area(at) {
            return None;
        }
        let pos = self.view_pos(at);
        find_link(
            &self.session.term.grid,
            pos,
            !self.config.shell_integration.editor.is_empty(),
        )
    }

    /// Recomputes the hovered link from the stored pointer and modifiers, the underlined rows
    /// and the cursor. True when the link changed.
    pub(super) fn links_refresh(&mut self) -> bool {
        let st = &self.links;
        if st.idle() && !(st.ctrl && st.at.is_some()) {
            return false;
        }
        let busy = self.mouse.selecting || self.mouse.held != 0;
        let want = match self.links.at {
            Some(at) if self.links.ctrl && !busy => self.link_at_pointer(at, self.links.shift),
            _ => None,
        };
        let same = match (&self.links.hover, &want) {
            (Some(a), Some(b)) => a.first == b.first && a.last == b.last,
            (None, None) => true,
            _ => false,
        };
        if !same {
            if cfg!(debug_assertions) {
                let kind = want.as_ref().map_or("none", |h| h.link.kind());
                eprintln!("rterm: link hover: {kind}");
            }
            self.set_link_cursor(want.is_some());
            self.links.hover = want;
        }
        self.links_rows();
        !same
    }

    /// The underlined columns of each viewport row for the hover.
    fn links_rows(&mut self) {
        let grid = &self.session.term.grid;
        let (rows, cols) = (grid.rows(), grid.cols());
        let st = &mut self.links;
        st.rows.clear();
        let Some(h) = &st.hover else {
            return;
        };
        st.rows.resize(rows, None);
        let top = grid.view_top_abs();
        for line in h.first.line..=h.last.line {
            let Some(row) = line.checked_sub(top).filter(|&r| (r as usize) < rows) else {
                continue;
            };
            let c0 = if line == h.first.line { h.first.col } else { 0 };
            let c1 = if line == h.last.line {
                h.last.col
            } else {
                cols - 1
            };
            st.rows[row as usize] = Some((c0, c1));
        }
    }

    fn set_link_cursor(&mut self, hand: bool) {
        if self.pointer_hidden_at.is_some() {
            return;
        }
        if cfg!(debug_assertions) {
            eprintln!(
                "rterm: link cursor: {}",
                if hand { "hand" } else { "arrow" }
            );
        }
        let cursor = if hand { self.hand } else { self.arrow };
        // SAFETY: both are shared system cursors (never destroyed).
        unsafe { u32api::SetCursor(cursor) };
    }

    /// The pointer moved over the window (`wparam` carries Ctrl and Shift).
    pub(super) fn links_pointer(&mut self, wparam: Wparam, at: (i32, i32)) {
        let mods = crate::platform::mouse::mods_from_wparam(wparam);
        self.links.at = Some(at);
        self.links.ctrl = mods.ctrl;
        self.links.shift = mods.shift;
        if self.links_refresh() {
            self.invalidate_dirty();
        }
    }

    /// A key message: Ctrl or Shift went down or up (`ctrl`, `shift` as of that message).
    pub(super) fn links_modifiers(&mut self, ctrl: bool, shift: bool) {
        if (self.links.ctrl, self.links.shift) == (ctrl, shift) {
            return;
        }
        self.links.ctrl = ctrl;
        self.links.shift = shift;
        if self.links_refresh() {
            self.invalidate_dirty();
        }
    }

    /// The pointer left the window or the pane, or the window lost the focus.
    pub(super) fn links_leave(&mut self) {
        self.links.clear();
        if self.links_refresh() {
            self.invalidate_dirty();
        }
    }

    /// The hovered link is the pane's cursor (the hand).
    pub(super) fn link_hovered(&self) -> bool {
        self.links.hover.is_some()
    }

    /// After the rows are painted: the underline over the hovered link.
    pub(super) fn link_paint(&mut self) {
        let rows: Vec<(usize, (usize, usize))> = self
            .links
            .rows
            .iter()
            .enumerate()
            .filter_map(|(r, c)| c.map(|c| (r, c)))
            .collect();
        for (row, (c0, c1)) in rows {
            self.renderer.underline_cells(row, c0, c1);
        }
    }

    /// A Ctrl+click: opens the link under the pointer. `None` when there is none, so the click
    /// goes on as usual.
    pub(super) fn link_click(&mut self, at: (i32, i32), shift: bool) -> Option<Outcome> {
        let hover = self.link_at_pointer(at, shift)?;
        self.open_link(&hover.link);
        Some(Outcome::handled())
    }

    pub(super) fn open_link(&self, link: &Link) {
        match link {
            Link::Open(url) => self.shell_open("url", url, None),
            Link::OpenPath(path) => self.shell_open("path", path, None),
            Link::Edit(loc) => {
                let template = &self.config.shell_integration.editor;
                if let Some((program, params)) = editor_command(template, loc) {
                    self.shell_open("editor", &program, Some(&params));
                }
            }
        }
    }

    pub(super) fn shell_open(&self, what: &str, file: &str, params: Option<&str>) {
        let args = params.unwrap_or("");
        if self.open_log {
            eprintln!("rterm: open {what}: {file} {args}");
            return;
        }
        let ok = shell32::open(file, params);
        if cfg!(debug_assertions) {
            eprintln!("rterm: open {what}: {file} {args} ok={ok}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_repaints_when_its_underline_differs_from_the_drawn_one() {
        let mut st = LinkState::default();
        assert!(st.idle() && !st.row_changed(0));
        // A link appears on row 1: only that row differs until it is drawn.
        st.rows = vec![None, Some((2, 9)), None];
        assert!(!st.row_changed(0) && st.row_changed(1) && !st.row_changed(2));
        st.drawn_rows(&[0, 1, 2]);
        assert!((0..3).all(|r| !st.row_changed(r)));
        // It moves to row 2: both rows differ (the old one has to be wiped).
        st.rows = vec![None, None, Some((2, 9))];
        assert!(st.row_changed(1) && st.row_changed(2));
        st.drawn_rows(&[1, 2]);
        assert!((0..3).all(|r| !st.row_changed(r)));
        // It goes away: the drawn row differs until it is repainted, then all is idle.
        st.rows.clear();
        assert!(st.row_changed(2));
        st.drawn_rows(&[2]);
        assert!(st.idle());
    }

    #[test]
    fn leaving_forgets_the_pointer_and_modifiers() {
        let mut st = LinkState {
            ctrl: true,
            at: Some((1, 2)),
            ..LinkState::default()
        };
        st.clear();
        assert!(!st.ctrl && st.at.is_none());
    }
}
