//! Mouse messages of the terminal window (a child module of `window`, so it shares the state).
//!
//! # Who gets the mouse
//!
//! When the program enabled mouse tracking (X10, 1000, 1002, 1003) the buttons, the motion and
//! the wheel go to it through `core::input::encode_mouse`, unless Shift is held: Shift always
//! means "handle it here" (local selection, viewport scrolling), as in xterm. A press that was
//! reported owns the pointer: the window captures it until every reported button is up, so the
//! release is reported even when it happens outside the window (and a lost capture reports the
//! releases it still owes).
//!
//! # The wheel
//!
//! `wheel_target` picks the destination of a vertical notch: the program (buttons 64/65; 66/67
//! for the horizontal wheel), arrow keys on the alternate screen when the program has no mouse
//! (3 per notch, or the system setting), or the viewport (`Grid::scroll_display`). High
//! resolution wheels send fractions of a notch; `WheelAccumulator` keeps them until they add up.

use super::{kill_timer, set_timer, Outcome, State, TIMER_SCROLL};
use crate::core::config::RightClick;
use crate::core::input::{
    self, Button, InputModes, Key, Mods, MouseEvent, MouseKind, MouseTracking,
};
use crate::core::search::Pos;
use crate::platform::keylayout::current_mods;
use crate::platform::mouse::{
    autoscroll_lines, mods_from_wparam, point_from_lparam, selection_mode, tracking_from_grid,
    wheel_delta, wheel_target, CellGeometry, ClickLimits, ClickTracker, WheelAccumulator,
    WheelTarget, AUTOSCROLL_MS,
};
use crate::sys::user32::{self as u32api, Lparam, Point, Wparam};

/// Most reports (or arrow keys) one wheel message may produce.
const MAX_WHEEL_EVENTS: i32 = 64;
/// Lines per notch when the system setting cannot be read.
const DEFAULT_WHEEL_LINES: u32 = 3;

/// Mouse state that lives between messages.
#[derive(Default)]
pub(super) struct MouseState {
    /// Buttons whose press went to the program and are still down (bit 0 left, 1 middle, 2
    /// right).
    pub(super) held: u8,
    /// Cell (or pixel) of the last motion report, so motion inside a cell is not repeated.
    last_reported: Option<(u32, u32)>,
    /// The window has the mouse captured.
    pub(super) captured: bool,
    /// Last pointer position, in client pixels.
    last_pos: (i32, i32),
    wheel: WheelAccumulator,
    hwheel: WheelAccumulator,
    clicks: ClickTracker,
    /// A local selection is being dragged (the left button is down and captured).
    pub(super) selecting: bool,
    /// The auto-scroll timer is armed.
    autoscroll: bool,
}

fn button_bit(button: Button) -> u8 {
    match button {
        Button::Left => 1,
        Button::Middle => 2,
        _ => 4,
    }
}

impl MouseState {
    /// The button a motion report names: the first of left, middle, right that is held.
    fn drag_button(&self) -> Option<Button> {
        [Button::Left, Button::Middle, Button::Right]
            .into_iter()
            .find(|&b| self.held & button_bit(b) != 0)
    }
}

impl State {
    // ----- inputs derived from the terminal state -----

    /// Input modes including the mouse ones. `input_modes` (keyboard) stays as it is; the grid
    /// has its own tracking enum, mapped here (the encoding, including SGR-pixels and urxvt,
    /// comes from the grid as the encoder wants it).
    pub(super) fn mouse_input_modes(&self) -> InputModes {
        let m = &self.session.term.grid.modes;
        InputModes {
            mouse_tracking: tracking_from_grid(m.mouse),
            mouse_encoding: m.input_mouse_encoding(),
            ..self.input_modes()
        }
    }

    pub(super) fn geometry(&self) -> CellGeometry {
        let (cell_w, cell_h) = self.renderer.cell_size();
        let grid = &self.session.term.grid;
        CellGeometry {
            origin: self.renderer.origin(0, 0),
            cell_w,
            cell_h,
            cols: grid.cols(),
            rows: grid.rows(),
        }
    }

    /// Shift and Ctrl from the message, Alt and the Windows key from the key state.
    fn pointer_mods(&self, wparam: Wparam) -> Mods {
        let keys = current_mods();
        Mods {
            alt: keys.alt,
            meta: keys.meta,
            ..mods_from_wparam(wparam)
        }
    }

    fn mouse_event(&self, kind: MouseKind, (x, y): (i32, i32), mods: Mods) -> MouseEvent {
        let geo = self.geometry();
        let (col, row) = geo.cell_at(x, y);
        MouseEvent {
            kind,
            col: col as u32,
            row: row as u32,
            pixel: Some(geo.grid_pixel(x, y)),
            mods,
        }
    }

    /// Sends a mouse report to the program. False when the mode drops the event.
    fn report_mouse(&mut self, kind: MouseKind, at: (i32, i32), mods: Mods) -> bool {
        let modes = self.mouse_input_modes();
        let ev = self.mouse_event(kind, at, mods);
        let mut out = Vec::new();
        if !input::encode_mouse(&ev, &modes, &mut self.mouse.last_reported, &mut out) {
            return false;
        }
        self.send(&out);
        true
    }

    // ----- capture -----

    pub(super) fn capture(&mut self) {
        if !self.mouse.captured {
            // SAFETY: valid window handle; the capture is given back by `release_capture`.
            unsafe { u32api::SetCapture(self.hwnd) };
            self.mouse.captured = true;
        }
    }

    /// Gives the capture back. The resulting `WM_CAPTURECHANGED` is sent synchronously while the
    /// state is borrowed, so it reaches `DefWindowProcW` and changes nothing.
    pub(super) fn release_capture(&mut self) {
        if self.mouse.captured {
            self.mouse.captured = false;
            // SAFETY: plain call; only releases the capture this window took.
            unsafe { u32api::ReleaseCapture() };
        }
    }

    /// Reports the releases the program is still owed and forgets every held button.
    pub(super) fn end_drag(&mut self) -> Outcome {
        let at = self.mouse.last_pos;
        let mods = self.pointer_mods(0);
        for button in [Button::Left, Button::Middle, Button::Right] {
            if self.mouse.held & button_bit(button) != 0 {
                self.report_mouse(MouseKind::Release(button), at, mods);
            }
        }
        self.mouse.held = 0;
        self.finish_selection();
        Outcome {
            update: self.invalidate_dirty(),
            ..Outcome::handled()
        }
    }

    /// `WM_CAPTURECHANGED`: another window took the capture (or we released it).
    pub(super) fn on_capture_lost(&mut self) -> Outcome {
        self.modal_release_held();
        self.mouse.captured = false;
        self.end_divider_drag();
        self.set_pressed(None);
        self.end_tab_drag(false);
        self.scrollbar_capture_lost();
        self.search_capture_lost();
        self.end_drag()
    }

    /// `WM_CANCELMODE`: a modal loop starts; every drag ends.
    pub(super) fn on_cancel_mode(&mut self) -> Outcome {
        self.release_capture();
        self.end_drag()
    }

    // ----- buttons and motion -----

    pub(super) fn on_button(
        &mut self,
        button: Button,
        down: bool,
        wparam: Wparam,
        lparam: Lparam,
    ) -> Outcome {
        if self.modal_open() {
            return self.modal_button(button, down, point_from_lparam(lparam));
        }
        // The keyboard layer hides the pointer while typing; a click brings it back.
        self.show_pointer();
        let at = point_from_lparam(lparam);
        if let Some(outcome) = self.strip_button(button, down, at) {
            return outcome;
        }
        if let Some(outcome) = self.status_button(button, down, at) {
            return outcome;
        }
        if let Some(outcome) = self.pane_button(button, down, at) {
            return outcome;
        }
        if let Some(outcome) = self.search_button(button, down, at) {
            return outcome;
        }
        if let Some(outcome) = self.scrollbar_button(button, down, at) {
            return outcome;
        }
        self.mouse.last_pos = at;
        let mods = self.pointer_mods(wparam);
        let program = input::should_app_receive_mouse(&self.mouse_input_modes(), mods.shift);
        // Ctrl+click on a link opens it (only where the terminal has the mouse).
        if down && button == Button::Left && mods.ctrl && !program {
            if let Some(outcome) = self.link_click(at, mods.shift) {
                return outcome;
            }
        }
        if down && program {
            self.mouse.held |= button_bit(button);
            self.capture();
            self.report_mouse(MouseKind::Press(button), at, mods);
        } else if !down && self.mouse.held & button_bit(button) != 0 {
            self.mouse.held &= !button_bit(button);
            self.report_mouse(MouseKind::Release(button), at, mods);
            if self.mouse.held == 0 {
                self.release_capture();
            }
        } else if down && button == Button::Left {
            self.start_selection(at, mods);
        } else if !down && button == Button::Left && self.mouse.selecting {
            self.release_capture();
            self.finish_selection();
        } else if button == Button::Right && self.config.mouse.right_click == RightClick::Menu {
            // The menu opens when the button comes up, as menus do.
            if !down {
                return self.context_menu_at(Some(at));
            }
        } else if down && button == Button::Right {
            self.right_click();
        }
        Outcome {
            update: self.invalidate_dirty(),
            ..Outcome::handled()
        }
    }

    pub(super) fn on_pointer_move(&mut self, wparam: Wparam, lparam: Lparam) -> Outcome {
        if self.modal_open() {
            return self.modal_motion(point_from_lparam(lparam));
        }
        let outcome = self.on_mouse_move();
        let at = point_from_lparam(lparam);
        self.links_pointer(wparam, at);
        if let Some(drag) = self.divider_motion(at) {
            return drag;
        }
        if let Some(drag) = self.scrollbar_motion(at) {
            return drag;
        }
        if let Some(over) = self.search_motion(at) {
            return over;
        }
        if let Some(strip) = self.strip_motion(at) {
            return strip;
        }
        let lit = self.hover_divider(at);
        // Motion over another pane is that pane's business, not the focused program's.
        if !self.pointer_in_focus_pane(at) {
            return Outcome {
                update: lit,
                ..outcome
            };
        }
        self.mouse.last_pos = at;
        if self.mouse.selecting {
            self.drag_selection(at);
            return Outcome {
                update: self.invalidate_dirty(),
                ..outcome
            };
        }
        let modes = self.mouse_input_modes();
        if modes.mouse_tracking == MouseTracking::Off {
            return outcome;
        }
        let mods = self.pointer_mods(wparam);
        let kind = match self.mouse.drag_button() {
            Some(button) => Some(MouseKind::Drag(button)),
            None if input::should_app_receive_mouse(&modes, mods.shift) => Some(MouseKind::Move),
            None => None,
        };
        if let Some(kind) = kind {
            self.report_mouse(kind, at, mods);
        }
        outcome
    }

    // ----- wheel -----

    /// Lines per wheel notch: the system setting (a page when it says so).
    fn wheel_lines_per_notch(&self) -> u32 {
        let mut lines = DEFAULT_WHEEL_LINES;
        // SAFETY: SPI_GETWHEELSCROLLLINES writes one UINT through `pv`; `lines` is a live u32.
        let ok = unsafe {
            u32api::SystemParametersInfoW(
                u32api::SPI_GETWHEELSCROLLLINES,
                0,
                (&mut lines as *mut u32).cast(),
                0,
            )
        };
        if ok == 0 {
            lines = DEFAULT_WHEEL_LINES;
        }
        if lines == u32api::WHEEL_PAGESCROLL {
            return self.session.term.grid.rows().saturating_sub(1).max(1) as u32;
        }
        lines
    }

    /// Client position of a wheel message (its `lParam` is in screen coordinates).
    fn wheel_position(&self, lparam: Lparam) -> (i32, i32) {
        let (x, y) = point_from_lparam(lparam);
        let mut pt = Point { x, y };
        // SAFETY: valid window handle and a live POINT.
        unsafe { u32api::ScreenToClient(self.hwnd, &mut pt) };
        (pt.x, pt.y)
    }

    pub(super) fn on_wheel(&mut self, wparam: Wparam, lparam: Lparam, horizontal: bool) -> Outcome {
        let delta = wheel_delta(wparam);
        let mods = self.pointer_mods(wparam);
        let at = self.wheel_position(lparam);
        if self.modal_open() {
            return self.modal_wheel(at, delta, horizontal);
        }
        if let Some(outcome) = self.strip_wheel(delta, at) {
            return outcome;
        }
        // The pane under the pointer scrolls, focused or not.
        if let Some(id) = self.wheel_pane(at) {
            return self
                .with_pane(id, |s| s.wheel_in_pane(delta, mods, at, horizontal))
                .unwrap_or_else(Outcome::handled);
        }
        self.wheel_in_pane(delta, mods, at, horizontal)
    }

    /// A wheel notch for the pane in the fields.
    fn wheel_in_pane(
        &mut self,
        delta: i32,
        mods: Mods,
        at: (i32, i32),
        horizontal: bool,
    ) -> Outcome {
        let program = input::should_app_receive_mouse(&self.mouse_input_modes(), mods.shift);
        if horizontal {
            if program {
                let notches = self.mouse.hwheel.add(delta, 1);
                let button = if notches > 0 {
                    Button::WheelRight
                } else {
                    Button::WheelLeft
                };
                self.report_wheel(button, notches, at, mods);
            }
            return Outcome::handled();
        }
        let grid = &self.session.term.grid;
        match wheel_target(
            program,
            grid.is_alt_screen(),
            self.config.mouse.alternate_scroll,
        ) {
            WheelTarget::Program => {
                let notches = self.mouse.wheel.add(delta, 1);
                let button = if notches > 0 {
                    Button::WheelUp
                } else {
                    Button::WheelDown
                };
                self.report_wheel(button, notches, at, mods);
                Outcome::handled()
            }
            WheelTarget::Arrows => {
                let lines = self.mouse.wheel.add(delta, self.wheel_lines_per_notch());
                self.send_arrows(lines);
                Outcome::handled()
            }
            WheelTarget::Viewport => {
                let lines = self.mouse.wheel.add(delta, self.wheel_lines_per_notch());
                self.session.term.grid.scroll_display(lines as isize);
                // The cell under a still pointer changed: a selection drag follows it.
                if self.mouse.selecting {
                    self.drag_selection(at);
                }
                Outcome {
                    update: self.invalidate_dirty(),
                    ..Outcome::handled()
                }
            }
        }
    }

    /// One press report per notch of `notches` (its sign picked `button`).
    fn report_wheel(&mut self, button: Button, notches: i32, at: (i32, i32), mods: Mods) {
        for _ in 0..notches.abs().min(MAX_WHEEL_EVENTS) {
            self.report_mouse(MouseKind::Press(button), at, mods);
        }
    }

    /// Cursor-up (positive `lines`) or cursor-down keys, as the program's cursor key mode wants.
    fn send_arrows(&mut self, lines: i32) {
        let key = if lines > 0 { Key::Up } else { Key::Down };
        let modes = self.input_modes();
        let mut bytes = Vec::new();
        for _ in 0..lines.abs().min(MAX_WHEEL_EVENTS) {
            input::encode_key(key, Mods::NONE, &modes, &mut bytes);
        }
        self.send(&bytes);
    }
}

// ------------------------------------------------------------------------- selection ---

impl State {
    /// Absolute position of the cell under the client pixel `(x, y)`.
    pub(super) fn view_pos(&self, (x, y): (i32, i32)) -> Pos {
        let (col, row) = self.geometry().cell_at(x, y);
        let grid = &self.session.term.grid;
        let top = grid
            .screen_top_abs()
            .saturating_sub(grid.display_offset() as u64);
        Pos {
            line: top + row as u64,
            col,
        }
    }

    /// The system's double-click time and rectangle.
    fn click_limits() -> ClickLimits {
        // SAFETY: plain calls without arguments or pointers.
        let (time, w, h) = unsafe {
            (
                u32api::GetDoubleClickTime(),
                u32api::GetSystemMetrics(u32api::SM_CXDOUBLECLK),
                u32api::GetSystemMetrics(u32api::SM_CYDOUBLECLK),
            )
        };
        ClickLimits {
            time_ms: time,
            width: w,
            height: h,
        }
    }

    /// Left press handled here: starts a selection (word and line with more clicks, a block
    /// with Alt) or, with Shift, moves the nearer end of the existing one.
    fn start_selection(&mut self, at: (i32, i32), mods: Mods) {
        // SAFETY: plain call; the time of the message being handled.
        let time = unsafe { u32api::GetMessageTime() } as u32;
        let count = self
            .mouse
            .clicks
            .click(time, at.0, at.1, Button::Left, Self::click_limits());
        let pos = self.view_pos(at);
        let grid = &self.session.term.grid;
        if mods.shift && count == 1 && !self.selection.is_empty() {
            self.selection.extend(grid, pos);
        } else {
            self.selection
                .start(grid, pos, selection_mode(count, mods.alt));
        }
        self.mouse.selecting = true;
        self.capture();
    }

    /// The pointer moved (or the view scrolled) during a drag: the free end follows it, and a
    /// pointer outside the rows arms the auto-scroll timer.
    fn drag_selection(&mut self, at: (i32, i32)) {
        let pos = self.view_pos(at);
        self.selection.update(&self.session.term.grid, pos);
        let outside = self.geometry().vertical_overshoot(at.1) != 0;
        self.set_autoscroll(outside);
    }

    /// Arms or kills the auto-scroll timer; it exists only while a drag is outside the rows.
    fn set_autoscroll(&mut self, on: bool) {
        if on && !self.mouse.autoscroll {
            set_timer(self.hwnd, TIMER_SCROLL, AUTOSCROLL_MS);
        } else if !on && self.mouse.autoscroll {
            kill_timer(self.hwnd, TIMER_SCROLL);
        }
        self.mouse.autoscroll = on;
    }

    /// `TIMER_SCROLL`: scrolls toward the pointer and extends the selection to the edge row.
    pub(super) fn on_autoscroll(&mut self) -> Outcome {
        let at = self.mouse.last_pos;
        let geo = self.geometry();
        let lines = autoscroll_lines(geo.vertical_overshoot(at.1), geo.cell_h);
        if !self.mouse.selecting || lines == 0 {
            self.set_autoscroll(false);
            return Outcome::handled();
        }
        self.session.term.grid.scroll_display(lines);
        self.drag_selection(at);
        Outcome {
            update: self.invalidate_dirty(),
            ..Outcome::handled()
        }
    }

    /// The drag ends (button up, capture lost): a click that selected nothing clears the
    /// selection, like clicking elsewhere does in any text widget.
    fn finish_selection(&mut self) {
        self.mouse.selecting = false;
        self.set_autoscroll(false);
        if self.selection.is_empty() {
            self.selection.clear();
        }
    }
}
