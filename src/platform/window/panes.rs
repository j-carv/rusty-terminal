//! Split panes (a child module of `window`, so it shares the state).
//!
//! A tab is a tree of panes (`core::layout`), each with its own session. The window keeps the
//! rectangles of the active tab's panes in `State::pane_rects` and the renderer always draws
//! and invalidates for one pane at a time (`Renderer::set_pane`): the one whose data is in the
//! `State` fields, which is the focused pane. [`State::with_pane`] swaps another visible pane in
//! for the length of a closure: that is how the other panes are painted, get their wheel
//! and repaint their own output, without the keyboard, mouse and clipboard code (which only
//! ever talks to "the" session) knowing that more panes exist.
//!
//! # Look
//!
//! Dividers are one pixel in the theme's border colour (tinted with the accent while the
//! pointer is on one or drags it). With two or more panes the focused one gets a thin accent
//! ring with softened corners along the edge of its rectangle, inside the gap that the padding
//! leaves around the text; a tab with one pane draws no ring. The chrome is painted only when it
//! changed (`State::panes_dirty`): the back buffer keeps it between frames, so dragging a
//! divider repaints just the panes whose rectangle moved, and nothing is erased in the window
//! itself.
//!
//! # Sizes
//!
//! Every pane's grid is the whole number of cells that fit its rectangle minus the padding;
//! every layout change goes through [`State::relayout_panes`], which also resizes the pseudo
//! console of each pane whose grid changed (background tabs included, as their window size
//! changed too).

use super::tabs::{spawn_tab, TabSpec};
use super::{set_timer, Outcome, State, TIMER_SYNC};
use crate::core::chrome::{body_rect, inset};
use crate::core::config::Action;
use crate::core::input::Button;
use crate::core::layout::{
    CloseOutcome, Dir, DividerHandle, Geometry, PaneId, Rect as PxRect, Tabs,
};
use crate::core::mods::events::{Event, PaneRef};
use crate::platform::render::Renderer;
use crate::platform::shell;
use crate::sys::user32::{self as u32api, Point};
use std::path::PathBuf;

/// How far from a divider's line the pointer still grabs it, at 96 DPI.
const DIVIDER_GRAB: u32 = 3;
/// Rows of text a pane keeps at least when a divider is moved, and the most a split of a small
/// pane may leave.
const MIN_PANE_ROWS: u32 = 6;

/// A divider being dragged with the left button.
pub(super) struct DividerDrag {
    handle: DividerHandle,
    /// The divider line is vertical (the panes sit side by side).
    vertical: bool,
}

fn handled(update: bool) -> Outcome {
    Outcome {
        update,
        ..Outcome::handled()
    }
}

/// `r` grown by `d` pixels on every side.
fn grow(r: PxRect, d: u32) -> PxRect {
    PxRect {
        x: r.x.saturating_sub(d),
        y: r.y.saturating_sub(d),
        w: r.w + 2 * d,
        h: r.h + 2 * d,
    }
}

/// The geometry of the panes of a tab in a client area of `(w, h)` pixels.
pub(super) fn geometry(renderer: &Renderer, (w, h): (i32, i32)) -> Geometry {
    let m = renderer.metrics();
    let (_, cell_h) = renderer.cell_size();
    Geometry {
        area: body_rect(w.max(0) as u32, h.max(0) as u32, m),
        divider: m.divider_w,
        min_pane: MIN_PANE_ROWS * cell_h.max(1) as u32 + 2 * m.padding,
    }
}

/// Grid sizes `(cols, rows)` of the panes of the first tab, in layout order, before the window
/// exists: every pane starts at the size it will keep, so no pseudo console has to be resized.
pub(super) fn initial_sizes(
    layout: &Tabs,
    renderer: &Renderer,
    client: (i32, i32),
) -> Vec<(u16, u16)> {
    let padding = renderer.metrics().padding;
    layout
        .layout(geometry(renderer, client))
        .iter()
        .map(|(_, r)| {
            let (cols, rows) = renderer.grid_size_in(inset(*r, padding));
            (cols as u16, rows as u16)
        })
        .collect()
}

impl State {
    // ----- geometry -----

    /// The area the panes of a tab share, the divider width and the smallest pane.
    pub(super) fn pane_geometry(&self) -> Geometry {
        geometry(&self.renderer, self.renderer.surface_size())
    }

    /// Where the text of a pane can go: the pane's rectangle minus the window's padding, so
    /// the text keeps its place when a pane is split and the focus ring has room around it.
    fn pane_content(&self, rect: PxRect) -> PxRect {
        inset(rect, self.renderer.metrics().padding)
    }

    /// The rectangle of the pane whose data is in the `State` fields.
    pub(super) fn cur_pane_rect(&self) -> PxRect {
        self.pane_rects
            .iter()
            .find(|(id, _)| *id == self.cur)
            .map_or_else(|| self.pane_geometry().area, |(_, r)| *r)
    }

    /// The active tab shows more than one pane.
    pub(super) fn panes_shared(&self) -> bool {
        self.pane_rects.len() > 1
    }

    /// Points the renderer at the pane whose data is in the fields. Every pane's grid also learns
    /// the cell size in pixels (inline images are sized with it and `CSI 14 t` / `16 t` reply).
    pub(super) fn apply_pane_geometry(&mut self) {
        let outer = self.cur_pane_rect();
        let content = self.pane_content(outer);
        self.renderer.set_pane(outer, content);
        let (cw, ch) = self.renderer.cell_size();
        let (cw, ch) = (cw.max(1) as u32, ch.max(1) as u32);
        self.session.term.grid.set_cell_pixels(cw, ch);
        for pane in self.parked.values_mut() {
            pane.session.term.grid.set_cell_pixels(cw, ch);
        }
    }

    fn visible_panes(&self) -> Vec<u32> {
        self.pane_rects.iter().map(|(id, _)| *id).collect()
    }

    pub(super) fn pane_id(&self, value: u32) -> Option<PaneId> {
        self.tabs
            .tabs()
            .iter()
            .flat_map(|t| t.pane_ids())
            .find(|p| p.value() == value)
    }

    /// Lays every tab out in the body and gives each session the size of its pane. `all` means
    /// the back buffer was recreated: every pane is painted again. Returns true if anything
    /// moved or changed size (the window is then invalidated).
    pub(super) fn relayout_panes(&mut self, all: bool) -> bool {
        let geo = self.pane_geometry();
        let mut sizes = Vec::new();
        for tab in 0..self.tabs.len() {
            let layout = self.tabs.layout_of(tab, geo);
            for (id, rect) in layout {
                let content = self.pane_content(rect);
                let (cols, rows) = self.renderer.grid_size_in(content);
                sizes.push((id.value(), cols, rows));
            }
        }
        let mut changed = false;
        let mut resized = Vec::new();
        for (id, cols, rows) in sizes {
            if self.resize_pane(id, cols, rows) {
                changed = true;
                resized.push((id, cols, rows));
            }
        }
        let now = self.layout_rects(geo);
        let moved: Vec<(u32, PxRect)> = now
            .iter()
            .filter(|(id, r)| {
                all || self
                    .pane_rects
                    .iter()
                    .find(|(p, _)| p == id)
                    .is_none_or(|(_, old)| old != r)
            })
            .copied()
            .collect();
        self.pane_rects = now;
        self.apply_pane_geometry();
        // A pane that moved or changed size is wiped and drawn again from its terminal.
        for (id, rect) in &moved {
            self.renderer.clear_area(*rect);
            self.reset_pane_view(*id);
        }
        let any = changed || !moved.is_empty();
        if any {
            self.panes_dirty = true;
            // SAFETY: valid window handle; a null rect invalidates the whole client area.
            unsafe { u32api::InvalidateRect(self.hwnd, std::ptr::null(), 0) };
        }
        // Last, when the layout is complete: a mod's request may lay the panes out again.
        self.mods_resized(&resized);
        any
    }

    fn layout_rects(&self, geo: Geometry) -> Vec<(u32, PxRect)> {
        self.tabs
            .layout(geo)
            .into_iter()
            .map(|(id, r)| (id.value(), r))
            .collect()
    }

    /// Gives pane `id` a `cols` x `rows` grid. True if its size changed.
    fn resize_pane(&mut self, id: u32, cols: usize, rows: usize) -> bool {
        if id == self.cur {
            let grid = &self.session.term.grid;
            if (cols, rows) == (grid.cols(), grid.rows()) {
                return false;
            }
            self.session.term.resize(cols, rows);
            self.refresh_selection();
            self.search_after_resize();
            // Failure is not fatal: the child just keeps the old size.
            let _ = self.session.pty.resize(cols as u16, rows as u16);
            self.reset_pane_view(id);
            return true;
        }
        let Some(pane) = self.parked.get_mut(&id) else {
            return false;
        };
        let grid = &pane.session.term.grid;
        if (cols, rows) == (grid.cols(), grid.rows()) {
            return false;
        }
        pane.session.term.resize(cols, rows);
        if pane.selection.is_active() {
            pane.selection.validate(&pane.session.term.grid);
        }
        pane.search.after_resize(&pane.session.term.grid);
        let _ = pane.session.pty.resize(cols as u16, rows as u16);
        true
    }

    /// Forgets what was drawn for pane `id` and marks all of it dirty.
    fn reset_pane_view(&mut self, id: u32) {
        if id == self.cur {
            self.drawn_sel.clear();
            self.search.forget_drawn();
            self.links.forget_drawn();
            self.drawn_cursor = None;
            self.sb.drawn = None;
            self.session.term.grid.mark_all_dirty();
        } else if let Some(p) = self.parked.get_mut(&id) {
            p.drawn_sel.clear();
            p.search.forget_drawn();
            p.links.forget_drawn();
            p.drawn_cursor = None;
            p.sb.drawn = None;
            p.session.term.grid.mark_all_dirty();
        }
    }

    /// Arms the reflow timer when a pane left old scrollback rows with their previous layout.
    pub(super) fn any_reflow_pending(&self) -> bool {
        let pending = |grid: &crate::core::grid::Grid| grid.reflow_pending_rows() > 0;
        self.pane_rects.iter().any(|(id, _)| {
            if *id == self.cur {
                pending(&self.session.term.grid)
            } else {
                self.parked
                    .get(id)
                    .is_some_and(|p| pending(&p.session.term.grid))
            }
        })
    }

    // ----- swapping panes in -----

    /// Runs `f` with pane `id` of the active tab swapped into the `State` fields, then puts
    /// everything back. `None` if the pane is not parked. `f` must not close panes or switch
    /// tabs.
    pub(super) fn with_pane<R>(&mut self, id: u32, f: impl FnOnce(&mut State) -> R) -> Option<R> {
        if id == self.cur {
            return Some(f(self));
        }
        let home = self.pane_in(id)?;
        let result = f(self);
        self.pane_out(home, id);
        Some(result)
    }

    /// First half of [`State::with_pane`] (not generic, so that it exists once): swaps parked
    /// pane `id` in and returns the id of the pane that was in.
    #[inline(never)]
    fn pane_in(&mut self, id: u32) -> Option<u32> {
        let incoming = self.parked.remove(&id)?;
        let home = self.cur;
        let outgoing = self.swap_tab(incoming);
        self.parked.insert(home, outgoing);
        self.cur = id;
        self.apply_pane_geometry();
        Some(home)
    }

    /// Second half of [`State::with_pane`]: puts pane `id` back and `home` in.
    #[inline(never)]
    fn pane_out(&mut self, home: u32, id: u32) {
        if let Some(back) = self.parked.remove(&home) {
            let incoming = self.swap_tab(back);
            self.parked.insert(id, incoming);
        }
        self.cur = home;
        self.apply_pane_geometry();
    }

    /// Invalidates the dirty rows of every visible pane. True if there were any.
    pub(super) fn invalidate_all_panes(&mut self) -> bool {
        let mut any = false;
        for id in self.visible_panes() {
            any |= self.with_pane(id, State::invalidate_dirty).unwrap_or(false);
        }
        any
    }

    /// Paints the dirty rows of the visible panes into the back buffer, the chrome between
    /// them first when it changed.
    pub(super) fn render_panes(&mut self) {
        // Copies of images of panes that were closed since the last paint go now.
        self.renderer.reap_images();
        if self.panes_dirty {
            self.paint_panes_chrome();
        }
        for id in self.visible_panes() {
            self.with_pane(id, State::render_pane);
        }
        self.force_paint = false;
    }

    fn paint_panes_chrome(&mut self) {
        self.panes_dirty = false;
        let geo = self.pane_geometry();
        let shared = self.panes_shared();
        let all = self.tabs.dividers(geo);
        let hot = self
            .divider_hot
            .as_ref()
            .and_then(|h| all.iter().position(|(d, _)| d == h));
        let dividers: Vec<PxRect> = all.into_iter().map(|(_, r)| r).collect();
        let panes: Vec<PxRect> = self.pane_rects.iter().map(|(_, r)| *r).collect();
        let focus = shared
            .then(|| self.pane_rects.iter().position(|(id, _)| *id == self.cur))
            .flatten();
        let ring = self.renderer.metrics().focus_border;
        self.renderer
            .paint_pane_chrome(&panes, &dividers, hot, focus, ring);
    }

    /// Output of a visible pane that is not focused: its dirty rows are painted. While the
    /// program holds the frame back (synchronized output) the one-shot safety timer is armed.
    pub(super) fn repaint_visible_pane(&mut self, id: u32, sync: bool) -> Outcome {
        if sync && !self.force_paint {
            if !self.sync_timer {
                set_timer(self.hwnd, TIMER_SYNC, super::SYNC_TIMEOUT_MS);
                self.sync_timer = true;
            }
            return Outcome::handled();
        }
        let update = self
            .with_pane(id, |s| {
                s.refresh_selection();
                s.search_on_output();
                let grid = &mut s.session.term.grid;
                if s.renderer.set_reverse(grid.modes.reverse_video) {
                    grid.mark_all_dirty();
                }
                s.mark_cursor_rows();
                s.invalidate_dirty()
            })
            .unwrap_or(false);
        handled(update)
    }

    // ----- focus -----

    /// The layout's focus moved to another pane: its data comes into the fields, the old pane
    /// is parked (and shows a hollow cursor). False if the focus was there already.
    pub(super) fn follow_focus(&mut self) -> bool {
        let new = self.active_id();
        if new == self.cur {
            return false;
        }
        let Some(incoming) = self.parked.remove(&new) else {
            return false;
        };
        let old = self.cur;
        self.leave_tab();
        let outgoing = self.swap_tab(incoming);
        self.parked.insert(old, outgoing);
        self.cur = new;
        self.apply_pane_geometry();
        self.with_pane(old, State::mark_cursor_rows);
        self.sb.reset_for_activation();
        self.enter_pane_view(false);
        self.apply_window_title();
        self.invalidate_strip();
        self.pane_event("focus");
        let tab = self.tab_key_of(new);
        self.mods_dispatch(Event::PaneFocused(PaneRef { tab, pane: new }), false);
        true
    }

    /// After the focused pane's data is in the fields: the layout of the active tab is
    /// recomputed, the cursor blinks from the start and the program learns it has the focus.
    /// `tab_switch`: another tab came to the front, so the body is wiped and every pane drawn.
    pub(super) fn enter_pane_view(&mut self, tab_switch: bool) {
        let geo = self.pane_geometry();
        self.pane_rects = self.layout_rects(geo);
        self.apply_pane_geometry();
        if tab_switch {
            self.renderer.clear_area(geo.area);
            for id in self.visible_panes() {
                self.reset_pane_view(id);
            }
        }
        self.panes_dirty = true;
        let grid = &mut self.session.term.grid;
        if self.renderer.set_reverse(grid.modes.reverse_video) {
            grid.mark_all_dirty();
        }
        self.refresh_selection();
        self.search_on_output();
        self.blink_on = true;
        self.update_blink_timer();
        self.mark_cursor_rows();
        if self.focused {
            let mut bytes = Vec::new();
            crate::core::input::encode_focus(true, &self.input_modes(), &mut bytes);
            self.send(&bytes);
        }
        self.schedule_reflow();
        self.place_ime();
        // SAFETY: valid window handle; a null rect invalidates the whole client area.
        unsafe { u32api::InvalidateRect(self.hwnd, std::ptr::null(), 0) };
    }

    // ----- actions -----

    /// A pane-related key binding. `None` when it does not apply, so the key goes to the
    /// program as if it had no binding (Alt+arrows in a tab with one pane, say).
    pub(super) fn run_pane_action(&mut self, action: Action) -> Option<Outcome> {
        let geo = self.pane_geometry();
        match action {
            Action::SplitVertical => Some(self.split_pane(Dir::Vertical)),
            Action::SplitHorizontal => Some(self.split_pane(Dir::Horizontal)),
            Action::ClosePane => Some(self.close_pane_request()),
            Action::Focus(dir) => {
                if !self.tabs.focus_dir(dir, geo) {
                    return None;
                }
                // Leaving a zoomed pane shows the others, which changes every rectangle.
                self.relayout_panes(false);
                self.follow_focus();
                Some(handled(true))
            }
            Action::Resize(dir) => {
                if !self.tabs.resize_focused(dir, geo) {
                    return None;
                }
                self.relayout_panes(false);
                self.pane_event("resized");
                Some(handled(true))
            }
            Action::ToggleZoomPane => {
                if self.tabs.active().is_none_or(|t| t.pane_count() < 2) {
                    return None;
                }
                self.tabs.toggle_zoom();
                self.relayout_panes(false);
                self.pane_event("zoom");
                Some(handled(true))
            }
            _ => None,
        }
    }

    /// Debug builds log pane events (the tests read them).
    fn pane_event(&self, what: &str) {
        if cfg!(debug_assertions) {
            let tab = self.tabs.active();
            let grid = &self.session.term.grid;
            eprintln!(
                "rterm: pane {what}: count={} focus={} zoomed={} grid={}x{} dropped={}",
                tab.map_or(0, |t| t.pane_count()),
                self.active_id(),
                tab.is_some_and(|t| t.zoomed()),
                grid.cols(),
                grid.rows(),
                crate::platform::session::dropped_count(),
            );
        }
    }

    /// Splits the focused pane. The new pane starts like the tab did, in the folder the
    /// focused pane's shell reported, and takes the focus.
    fn split_pane(&mut self, dir: Dir) -> Outcome {
        self.split_with(dir, None)
    }

    /// [`State::split_pane`] running `cmdline` instead of what the tab runs (`--split`).
    pub(super) fn split_with(&mut self, dir: Dir, cmdline: Option<&String>) -> Outcome {
        self.split_in(dir, cmdline, None)
    }

    /// [`State::split_with`] starting in folder `folder` instead of the focused pane's.
    pub(super) fn split_in(
        &mut self,
        dir: Dir,
        cmdline: Option<&String>,
        folder: Option<PathBuf>,
    ) -> Outcome {
        let geo = self.pane_geometry();
        let focused = self.active_id();
        let Some(rect) = self.pane_rects.iter().find(|(id, _)| *id == focused) else {
            return handled(false);
        };
        let along = if dir == Dir::Vertical {
            rect.1.w
        } else {
            rect.1.h
        };
        if along < 2 * geo.min_pane + geo.divider {
            return handled(false);
        }
        let Some(key) = self.tabs.active().map(|t| t.id()) else {
            return handled(false);
        };
        let Some(mut launch) = self.info.get(&key).map(|i| i.launch.clone()) else {
            return handled(false);
        };
        if let Some(cmdline) = cmdline {
            launch.cmdline = cmdline.to_string();
        }
        let cwd =
            folder.or_else(|| shell::start_dir_for(self.session.term.grid.cwd.as_deref(), None));
        let spec = TabSpec {
            launch,
            cwd,
            title: String::new(),
            icon: None,
        };
        let Some(new) = self.tabs.split_focused(dir) else {
            return handled(false);
        };
        let id = new.value();
        // The new pane's size: its share of the split, minus the inset.
        let shared = self.tabs.layout(geo);
        let size = shared
            .iter()
            .find(|(p, _)| *p == new)
            .map(|(_, r)| self.renderer.grid_size_in(self.pane_content(*r)))
            .unwrap_or((80, 24));
        let size = (size.0 as u16, size.1 as u16);
        let parked = match spawn_tab(self.hwnd, &self.config, id, &spec, size) {
            Ok(parked) => parked,
            Err(e) => {
                eprintln!("rterm: cannot split the pane: {e}");
                // The sibling gets the focus back and the whole space.
                self.tabs.close_pane(new);
                return handled(false);
            }
        };
        let old = self.cur;
        self.leave_tab();
        let outgoing = self.swap_tab(parked);
        self.parked.insert(old, outgoing);
        self.cur = id;
        self.relayout_panes(false);
        self.enter_pane_view(false);
        self.with_pane(old, State::mark_cursor_rows);
        self.apply_window_title();
        self.invalidate_strip();
        self.pane_event("split");
        self.mods_dispatch(Event::PaneOpened(PaneRef { tab: key, pane: id }), false);
        self.mods_dispatch(Event::PaneFocused(PaneRef { tab: key, pane: id }), false);
        handled(true)
    }

    /// `close_pane`: the focused pane, or the tab (and the window) with its last pane.
    fn close_pane_request(&mut self) -> Outcome {
        let id = self.active_id();
        let close = self.close_pane_value(id);
        if close {
            // SAFETY: plain call; posting to our own window.
            unsafe { u32api::PostMessageW(self.hwnd, u32api::WM_CLOSE, 0, 0) };
        }
        handled(true)
    }

    /// The child of pane `id` ended: the pane closes, the tab with its last pane, the window
    /// with the last tab.
    pub(super) fn pane_exited(&mut self, id: u32) -> Outcome {
        if cfg!(debug_assertions) {
            let code = self
                .parked
                .get(&id)
                .map_or(self.session.pty.exit_code(), |p| p.session.pty.exit_code());
            eprintln!("rterm: tab child exited: id={id} code={code:?}");
        }
        if self.close_pane_value(id) {
            return Outcome {
                close: true,
                ..Outcome::handled()
            };
        }
        handled(true)
    }

    /// Closes pane `id`: its sibling takes the space and, if the pane was focused, the focus.
    /// The session is dropped (pseudo console closed, child killed, reader joined). True when
    /// the window has to close, because this was the last pane of the last tab.
    pub(super) fn close_pane_value(&mut self, id: u32) -> bool {
        let Some(tab) = self.tab_index_of_pane(id) else {
            return false;
        };
        if self.tabs.tabs()[tab].pane_count() == 1 {
            return self.close_tab_at(tab);
        }
        let key = self.tabs.tabs()[tab].id();
        let Some(pane) = self.pane_id(id) else {
            return false;
        };
        let active = Some(tab) == self.tabs.active_index();
        let had_focus = self.tabs.tabs()[tab].focused() == pane;
        let CloseOutcome::Closed { focus } = self.tabs.close_pane(pane) else {
            return false;
        };
        if active && had_focus {
            let Some(incoming) = self.parked.remove(&focus.value()) else {
                return false;
            };
            self.leave_tab();
            let outgoing = self.swap_tab(incoming);
            self.cur = focus.value();
            drop(outgoing);
        } else {
            drop(self.parked.remove(&id));
        }
        self.relayout_panes(false);
        if active {
            self.enter_pane_view(false);
            self.apply_window_title();
        }
        self.invalidate_strip();
        self.pane_event("closed");
        self.mods_dispatch(Event::PaneClosed(PaneRef { tab: key, pane: id }), false);
        if active && had_focus {
            let focused = self.cur;
            self.mods_dispatch(
                Event::PaneFocused(PaneRef {
                    tab: key,
                    pane: focused,
                }),
                false,
            );
        }
        false
    }

    // ----- mouse -----

    /// The visible pane under the client position.
    fn pane_at(&self, (x, y): (i32, i32)) -> Option<u32> {
        let (x, y) = (u32::try_from(x).ok()?, u32::try_from(y).ok()?);
        self.pane_rects
            .iter()
            .find(|(_, r)| r.contains(x, y))
            .map(|(id, _)| *id)
    }

    /// The divider whose grab zone holds the client position, and whether its line is vertical.
    fn divider_at(&self, (x, y): (i32, i32)) -> Option<(DividerHandle, bool)> {
        let (x, y) = (u32::try_from(x).ok()?, u32::try_from(y).ok()?);
        let grab = (DIVIDER_GRAB * self.renderer.dpi() / 96).max(1);
        self.tabs
            .dividers(self.pane_geometry())
            .into_iter()
            .find(|(_, r)| grow(*r, grab).contains(x, y))
            .map(|(handle, r)| (handle, r.h > r.w))
    }

    /// The pane that should get a wheel notch at `at`: the one under the pointer, unless a
    /// drag owns the mouse or it is the focused one already.
    pub(super) fn wheel_pane(&self, at: (i32, i32)) -> Option<u32> {
        if self.mouse.captured || self.mouse.held != 0 || self.mouse.selecting {
            return None;
        }
        self.pane_at(at).filter(|&id| id != self.cur)
    }

    /// The pointer is inside the focused pane (or something owns the mouse), so motion may
    /// be reported to its program.
    pub(super) fn pointer_in_focus_pane(&self, at: (i32, i32)) -> bool {
        self.mouse.captured
            || self.mouse.held != 0
            || self.mouse.selecting
            || self.pane_at(at).is_none_or(|id| id == self.cur)
    }

    /// A button message: a left press on a divider starts dragging it, and its release ends
    /// the drag; any press on another pane focuses that pane first (and then goes on as the
    /// press of the pane it now is). `None` when the message is not about panes.
    pub(super) fn pane_button(
        &mut self,
        button: Button,
        down: bool,
        at: (i32, i32),
    ) -> Option<Outcome> {
        if !down && button == Button::Left && self.divider_drag.is_some() {
            self.end_divider_drag();
            self.release_capture();
            return Some(handled(true));
        }
        let strip_h = self.renderer.metrics().strip_h as i32;
        let busy = self.mouse.captured || self.mouse.held != 0 || self.mouse.selecting;
        if !down || busy || at.1 < strip_h {
            return None;
        }
        if button == Button::Left {
            if let Some((handle, vertical)) = self.divider_at(at) {
                self.set_divider_hot(Some(handle.clone()));
                self.divider_drag = Some(DividerDrag { handle, vertical });
                self.capture();
                return Some(handled(false));
            }
        }
        let target = self.pane_at(at).filter(|&id| id != self.cur)?;
        let pane = self.pane_id(target)?;
        if !self.tabs.focus(pane) {
            return None;
        }
        // The press then goes on as the press of the pane that has the focus now.
        self.follow_focus();
        None
    }

    /// Pointer motion while a divider is dragged: the divider follows the pointer.
    pub(super) fn divider_motion(&mut self, at: (i32, i32)) -> Option<Outcome> {
        let drag = self.divider_drag.as_ref()?;
        let geo = self.pane_geometry();
        let (x, y) = (at.0.max(0) as u32, at.1.max(0) as u32);
        if self.tabs.drag_divider(&drag.handle, x, y, geo) && self.relayout_panes(false) {
            self.pane_event("resized");
        }
        Some(handled(true))
    }

    /// A divider drag stops (button up, capture lost, the tab changed).
    pub(super) fn end_divider_drag(&mut self) {
        self.divider_drag = None;
        self.set_divider_hot(None);
    }

    /// The divider that is tinted (hovered or dragged). True if that changed.
    pub(super) fn set_divider_hot(&mut self, hot: Option<DividerHandle>) -> bool {
        if self.divider_hot == hot {
            return false;
        }
        self.divider_hot = hot;
        self.panes_dirty = true;
        // SAFETY: valid window handle; a null rect invalidates the whole client area.
        unsafe { u32api::InvalidateRect(self.hwnd, std::ptr::null(), 0) };
        true
    }

    /// Pointer motion over the body: the divider under the pointer lights up.
    pub(super) fn hover_divider(&mut self, at: (i32, i32)) -> bool {
        if !self.panes_shared() {
            return false;
        }
        let busy = self.mouse.captured || self.mouse.held != 0 || self.mouse.selecting;
        let hot = if busy {
            None
        } else {
            self.divider_at(at).map(|(h, _)| h)
        };
        self.set_divider_hot(hot)
    }

    /// The resize cursor to show now, if the pointer is on a divider or one is being dragged.
    pub(super) fn divider_cursor(&self) -> Option<u32api::Hcursor> {
        if !self.panes_shared() {
            return None;
        }
        let vertical = match &self.divider_drag {
            Some(drag) => drag.vertical,
            None if self.mouse.captured => return None,
            None => {
                let mut pt = Point::default();
                // SAFETY: `pt` is a live POINT; the window handle is ours.
                let ok = unsafe {
                    u32api::GetCursorPos(&mut pt) != 0
                        && u32api::ScreenToClient(self.hwnd, &mut pt) != 0
                };
                if !ok {
                    return None;
                }
                self.divider_at((pt.x, pt.y))?.1
            }
        };
        Some(if vertical { self.size_we } else { self.size_ns })
    }
}
