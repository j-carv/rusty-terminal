//! The settings modal inside the window (a child module of `window`, so it shares the state).
//!
//! `Ctrl+,` (`open_settings`) opens the settings app of `rusty_ui.dll` as a panel over the body
//! of the window, with the rest of the body darkened. The DLL is loaded on the first opening
//! (`platform/ui/loader.rs`) and the app runs in it; `rterm.exe` only moves bytes:
//!
//! * keys and clicks become VT bytes (the same bytes a terminal would send) and go to the app;
//! * the app's VT output is fed to a virtual terminal (`core::vt`) of the panel's size, and the
//!   panel is drawn from that terminal's grid with the ordinary renderer;
//! * the app's actions (`core::modal`): a save is written by the app and the config watcher
//!   reloads it like any other edit; close removes the panel; a wake-up sets a one-shot timer
//!   (no timer runs while the app is idle).
//!
//! While the modal is open the shell gets no input, and the body is not repainted: the backdrop
//! is a snapshot darkened once (`render/shade.rs`), redrawn when the window changes size or
//! config. The contract and its rules are in `docs/MODAL-UI.md`.

use super::{kill_timer, set_timer, KeyRoute, Outcome, State, TIMER_MODAL};
use crate::core::chrome::body_rect;
use crate::core::config::{Action, SettingsUi};
use crate::core::input::{
    encode_mouse, Button, InputModes, Mods, MouseEncoding, MouseEvent, MouseKind, MouseTracking,
};
use crate::core::layout::Rect as LayoutRect;
use crate::core::modal::{
    panel_cell, panel_contains, panel_layout, records, PanelLayout, ACTION_CLOSE, ACTION_WAKE,
    NO_WAKE,
};
use crate::core::settings::file;
use crate::core::vt::Terminal;
use crate::platform::keyboard::{self, KeyEvent, KeyResult};
use crate::platform::keylayout::SystemLayout;
use crate::platform::ui::loader::{Module, Session};
use crate::sys::user32::{self as u32api, Rect};
use std::rc::Rc;

/// Alpha of the black over the body while the modal is open (0 to 255): about 43 % darker.
pub(super) const SHADE_ALPHA: u8 = 110;

/// The open modal: the app's session, its virtual screen and where the panel is.
pub(super) struct ModalState {
    session: Session,
    term: Terminal,
    panel: PanelLayout,
    /// The body must be drawn and shaded again before the panel goes over it.
    backdrop: bool,
    /// The button held inside the panel (its drags are reported).
    held: Option<Button>,
    /// The last cell reported, so motion inside one cell is not sent twice.
    last_mouse: Option<(u32, u32)>,
}

/// How the app hears the mouse: button-event tracking (drags, no hover) in SGR encoding, the
/// form `ui::decode` reads.
fn mouse_modes() -> InputModes {
    InputModes {
        mouse_tracking: MouseTracking::ButtonEvent,
        mouse_encoding: MouseEncoding::Sgr,
        ..InputModes::default()
    }
}

/// `r` as the window's rectangle type.
fn to_rect(r: LayoutRect) -> Rect {
    Rect {
        left: r.x as i32,
        top: r.y as i32,
        right: (r.x + r.w) as i32,
        bottom: (r.y + r.h) as i32,
    }
}

impl State {
    /// Whether the modal is on (it takes the keys, the clicks and the paint of the body).
    pub(super) fn modal_open(&self) -> bool {
        self.modal.is_some()
    }

    /// `Ctrl+,`: opens the settings modal. With `settings_ui = window`, or when the DLL cannot be
    /// used, the settings program opens in its own window as before (`open_settings_window`).
    pub(super) fn open_settings(&mut self) -> Outcome {
        if self.config.window.settings_ui == SettingsUi::Window {
            self.open_settings_window();
            return Outcome::handled();
        }
        match self.open_modal() {
            Ok(()) => Outcome {
                update: self.modal_invalidate_all(),
                ..Outcome::handled()
            },
            Err(problem) => {
                eprintln!("rterm: settings modal: {problem}; opening the settings window");
                self.open_settings_window();
                Outcome::handled()
            }
        }
    }

    /// Loads the DLL if needed, opens a session on the config file and sizes the panel.
    fn open_modal(&mut self) -> Result<(), String> {
        let module = self.ui_module()?;
        let path = self.config_path.clone().unwrap_or_else(file::default_path);
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let panel = self
            .modal_panel()
            .ok_or("the window has no cell size yet")?;
        let size = (panel.cols as u32, panel.rows as u32);
        let session = Session::open(&module, &text, &path, size, false)
            .ok_or("the settings DLL did not start")?;
        self.modal = Some(Box::new(ModalState {
            session,
            term: Terminal::new(panel.cols, panel.rows),
            panel,
            backdrop: true,
            held: None,
            last_mouse: None,
        }));
        self.for_each_session(|s| s.term.grid.mark_all_dirty());
        if cfg!(debug_assertions) {
            eprintln!("rterm: modal open panel={}x{}", panel.cols, panel.rows);
        }
        self.modal_pump();
        Ok(())
    }

    /// The loaded DLL, loading it on the first use. Loaded once and kept until the window closes.
    fn ui_module(&mut self) -> Result<Rc<Module>, String> {
        if let Some(module) = &self.ui_module {
            return Ok(Rc::clone(module));
        }
        let module = Module::find()?;
        self.ui_module = Some(Rc::clone(&module));
        Ok(module)
    }

    /// Where the panel goes now, from the body and the cell size; `None` before a cell size exists.
    fn modal_panel(&self) -> Option<PanelLayout> {
        let (w, h) = self.renderer.surface_size();
        let body = body_rect(w.max(0) as u32, h.max(0) as u32, self.renderer.metrics());
        let (cw, ch) = self.renderer.cell_size();
        panel_layout(body, cw.max(0) as u32, ch.max(0) as u32)
    }

    /// Closes the modal: the app's session goes (`ru_close`), and the body is drawn again.
    fn modal_close(&mut self) -> Outcome {
        self.modal = None;
        if cfg!(debug_assertions) {
            eprintln!("rterm: modal closed");
        }
        self.for_each_session(|s| s.term.grid.mark_all_dirty());
        self.panes_dirty = true;
        Outcome {
            update: self.modal_invalidate_all(),
            ..Outcome::handled()
        }
    }

    /// The window changed size, or its cells did (config, DPI): the panel follows, and the
    /// backdrop is drawn again.
    pub(super) fn modal_relayout(&mut self) {
        if !self.modal_open() {
            return;
        }
        let Some(panel) = self.modal_panel() else {
            return;
        };
        let Some(modal) = self.modal.as_mut() else {
            return;
        };
        if panel == modal.panel {
            return;
        }
        if (panel.cols, panel.rows) != (modal.panel.cols, modal.panel.rows) {
            modal.term.resize(panel.cols, panel.rows);
            modal.session.resize(panel.cols as u32, panel.rows as u32);
        }
        modal.panel = panel;
        modal.backdrop = true;
        self.for_each_session(|s| s.term.grid.mark_all_dirty());
        self.modal_pump();
    }

    /// Hands the app's output to the virtual screen and carries out its actions. Returns the
    /// outcome of the message (the panel is repainted when it changed).
    pub(super) fn modal_pump(&mut self) -> Outcome {
        let Some(modal) = self.modal.as_mut() else {
            return Outcome::handled();
        };
        if let Some(bytes) = modal.session.output() {
            modal.term.feed(&bytes);
        }
        let mut close = false;
        let mut wake = NO_WAKE;
        match modal.session.actions().as_deref().map(records) {
            Some(Some(list)) => {
                for (kind, payload) in list {
                    match kind {
                        ACTION_CLOSE => close = true,
                        ACTION_WAKE => wake = le_u32(payload).unwrap_or(NO_WAKE),
                        // A save is written by the app; the config watcher reloads the file.
                        _ => {}
                    }
                }
            }
            Some(None) => eprintln!("rterm: settings modal: malformed actions"),
            None => {}
        }
        kill_timer(self.hwnd, TIMER_MODAL);
        if wake != NO_WAKE {
            set_timer(self.hwnd, TIMER_MODAL, wake);
        }
        if close {
            return self.modal_close();
        }
        // A new backdrop repaints the whole client area; otherwise only the panel changed.
        let backdrop = self.modal.as_ref().is_some_and(|m| m.backdrop);
        let update = if backdrop {
            self.modal_invalidate_all()
        } else {
            self.modal_invalidate_panel()
        };
        Outcome {
            update,
            ..Outcome::handled()
        }
    }

    /// The wake-up of the app (a toast to take down): feeds it an empty input so it redraws.
    pub(super) fn on_modal_timer(&mut self) -> Outcome {
        kill_timer(self.hwnd, TIMER_MODAL);
        if !self.modal_open() {
            return Outcome::handled();
        }
        self.modal_send(&[])
    }

    /// Sends bytes to the app and pumps its reply.
    fn modal_send(&mut self, bytes: &[u8]) -> Outcome {
        if let Some(modal) = self.modal.as_ref() {
            modal.session.input(bytes);
        }
        self.modal_pump()
    }

    /// Asks Windows to repaint the panel (its rectangle). `true` when it was asked.
    fn modal_invalidate_panel(&self) -> bool {
        let Some(modal) = self.modal.as_ref() else {
            return false;
        };
        let rect = to_rect(modal.panel.outer);
        // SAFETY: valid window handle and a live RECT; no background erase.
        unsafe { u32api::InvalidateRect(self.hwnd, &rect, 0) };
        true
    }

    /// Asks Windows to repaint the whole client area (the modal went away or the backdrop must
    /// be drawn again).
    fn modal_invalidate_all(&self) -> bool {
        // SAFETY: valid window handle; a null rectangle means the whole client area.
        unsafe { u32api::InvalidateRect(self.hwnd, std::ptr::null(), 0) };
        true
    }

    // ----- paint -----

    /// The modal's share of a paint: the body (once, when the backdrop is due) and the panel's
    /// rows that changed. Called from `render_dirty` instead of the panes while the modal is open.
    pub(super) fn modal_paint(&mut self) {
        if self.modal.as_ref().is_some_and(|m| m.backdrop) {
            if let Some(modal) = self.modal.as_mut() {
                modal.backdrop = false;
            }
            self.panes_dirty = true;
            self.render_panes();
            let (w, h) = self.renderer.surface_size();
            let body = body_rect(w.max(0) as u32, h.max(0) as u32, self.renderer.metrics());
            self.renderer.shade(&to_rect(body), SHADE_ALPHA);
        }
        let Some(modal) = self.modal.as_mut() else {
            return;
        };
        let rows: Vec<usize> = modal.term.grid.dirty_rows().collect();
        if rows.is_empty() {
            return;
        }
        modal.term.grid.clear_dirty();
        let outer = modal.panel.outer;
        self.renderer.set_pane(outer, outer);
        if let Some(modal) = self.modal.as_ref() {
            self.renderer
                .draw_rows(&modal.term.grid, rows, None, &Default::default());
        }
    }

    // ----- input -----

    /// A key while the modal is open: it goes to the app, except the keys the window keeps.
    /// Releases are not reported (the app reads presses only).
    pub(super) fn modal_key(&mut self, ev: &KeyEvent) -> KeyRoute {
        if ev.flags.released {
            return KeyRoute::Consumed(Outcome::handled());
        }
        // The key that opened the modal closes it, as Esc does.
        if matches!(
            keyboard::binding_for(&self.config, ev.vk, ev.mods),
            Some(Action::OpenSettings)
        ) {
            return KeyRoute::Consumed(self.modal_send(&[0x1b]));
        }
        match keyboard::decide(ev, &InputModes::default(), &SystemLayout) {
            KeyResult::Send(bytes) => KeyRoute::Consumed(self.modal_send(&bytes)),
            // The `WM_CHAR` that follows carries the text (see `on_char`).
            KeyResult::Text => {
                self.sys_char_is_text = ev.sys;
                KeyRoute::Translate
            }
            KeyResult::Default => KeyRoute::Translate,
            KeyResult::Ignore | KeyResult::Action(_) => KeyRoute::Consumed(Outcome::handled()),
        }
    }

    /// Typed text (a `WM_CHAR` with the modal open) goes to the app as UTF-8.
    pub(super) fn modal_text(&mut self, text: &str) -> Outcome {
        self.modal_send(text.as_bytes())
    }

    /// A button in the client area while the modal is open. A press outside the panel is Esc
    /// (the app closes, or asks about unsaved changes); inside, the cell is reported to the app.
    pub(super) fn modal_button(&mut self, button: Button, down: bool, at: (i32, i32)) -> Outcome {
        let (x, y) = (at.0.max(0) as u32, at.1.max(0) as u32);
        let Some(modal) = self.modal.as_ref() else {
            return Outcome::handled();
        };
        if !panel_contains(&modal.panel, x, y) {
            if down && button == Button::Left {
                return self.modal_send(&[0x1b]);
            }
            return Outcome::handled();
        }
        let (cw, ch) = self.renderer.cell_size();
        let (col, row) = panel_cell(&modal.panel, cw.max(1) as u32, ch.max(1) as u32, x, y);
        let kind = if down {
            MouseKind::Press(button)
        } else {
            MouseKind::Release(button)
        };
        let held = if down { Some(button) } else { None };
        self.modal_mouse(kind, col, row, held)
    }

    /// Motion over the panel: reported as a drag while a button is held.
    pub(super) fn modal_motion(&mut self, at: (i32, i32)) -> Outcome {
        let (x, y) = (at.0.max(0) as u32, at.1.max(0) as u32);
        let Some(modal) = self.modal.as_ref() else {
            return Outcome::handled();
        };
        let Some(button) = modal.held else {
            return Outcome::handled();
        };
        if !panel_contains(&modal.panel, x, y) {
            return Outcome::handled();
        }
        let (cw, ch) = self.renderer.cell_size();
        let (col, row) = panel_cell(&modal.panel, cw.max(1) as u32, ch.max(1) as u32, x, y);
        self.modal_mouse(MouseKind::Drag(button), col, row, Some(button))
    }

    /// The wheel over the panel: one report per notch.
    pub(super) fn modal_wheel(&mut self, at: (i32, i32), delta: i32, horizontal: bool) -> Outcome {
        let (x, y) = (at.0.max(0) as u32, at.1.max(0) as u32);
        let Some(modal) = self.modal.as_ref() else {
            return Outcome::handled();
        };
        if !panel_contains(&modal.panel, x, y) || delta == 0 {
            return Outcome::handled();
        }
        let button = match (horizontal, delta > 0) {
            (false, true) => Button::WheelUp,
            (false, false) => Button::WheelDown,
            (true, true) => Button::WheelRight,
            (true, false) => Button::WheelLeft,
        };
        let (cw, ch) = self.renderer.cell_size();
        let (col, row) = panel_cell(&modal.panel, cw.max(1) as u32, ch.max(1) as u32, x, y);
        self.modal_mouse(MouseKind::Press(button), col, row, None)
    }

    /// Encodes one mouse report for the app and sends it. `held` is what the button state is now.
    fn modal_mouse(
        &mut self,
        kind: MouseKind,
        col: u32,
        row: u32,
        held: Option<Button>,
    ) -> Outcome {
        let Some(modal) = self.modal.as_mut() else {
            return Outcome::handled();
        };
        let mut bytes = Vec::new();
        let event = MouseEvent {
            kind,
            col,
            row,
            pixel: None,
            mods: Mods::default(),
        };
        let modes = mouse_modes();
        if matches!(kind, MouseKind::Press(_) | MouseKind::Release(_)) {
            modal.last_mouse = None;
        }
        modal.held = held;
        if encode_mouse(&event, &modes, &mut modal.last_mouse, &mut bytes) {
            modal.session.input(&bytes);
        }
        self.modal_pump()
    }

    /// The modal's pointer is gone (capture lost, the window deactivated): no button is held.
    pub(super) fn modal_release_held(&mut self) {
        if let Some(modal) = self.modal.as_mut() {
            modal.held = None;
        }
    }
}

/// The little-endian `u32` at the start of `bytes`.
fn le_u32(bytes: &[u8]) -> Option<u32> {
    let head: [u8; 4] = bytes.get(..4)?.try_into().ok()?;
    Some(u32::from_le_bytes(head))
}
