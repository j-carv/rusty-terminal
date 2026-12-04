//! The settings modal inside the window (a child module of `window`, so it shares the state).
//!
//! `Ctrl+,` (`open_settings`) opens the settings app of `rusty_ui.dll` as a panel over the body
//! of the window, with the rest of the body darkened. The DLL is loaded on the first opening
//! (`platform/ui/loader.rs`) and the app runs in it; `rterm.exe` applies what the app reports and
//! writes the file:
//!
//! * keys and clicks become VT bytes (the same bytes a terminal would send) and go to the app;
//! * the app's VT output is fed to a virtual terminal (`core::vt`) of the panel's size, and the
//!   panel is drawn from that terminal's grid with the ordinary renderer;
//! * every committed change arrives as the whole new config text (`ACTION_CHANGED`). It is parsed
//!   with the hot reload's parser and applied on the next frame (a drag sends one per step, so
//!   only the newest is applied); a text with errors is refused with a notice and the window
//!   keeps its settings. The file is written once the changes pause (`SAVE_MS`), and the
//!   watcher's echo of that write is ignored (the text written is the text `config_text` holds).
//! * the body behind the panel is drawn again after each applied change (`modal_refresh`), so
//!   the window shows the new settings while the panel is open;
//! * Esc closes the panel after flushing what is pending; F5 (`ACTION_REVERT`) sends back the text
//!   the panel opened with; Ctrl+S (`ACTION_FLUSH`) writes now.
//!
//! The file changing while the panel is open (an editor) reloads the panel's view too
//! (`modal_external`). No timer runs when nothing changes; the contract is in `docs/MODAL-UI.md`.

use super::{
    kill_timer, set_timer, KeyRoute, Outcome, State, TIMER_MODAL, TIMER_MODAL_APPLY,
    TIMER_MODAL_SAVE,
};
use crate::core::chrome::palette::luminance;
use crate::core::commands;
use crate::core::config::{self, Action, SettingsUi};
use crate::core::input::{
    encode_mouse, Button, InputModes, Mods, MouseEncoding, MouseEvent, MouseKind, MouseTracking,
};
use crate::core::layout::Rect as LayoutRect;
use crate::core::menu::Command;
use crate::core::modal::{
    backdrop_rect, commands_layout, panel_cell, panel_contains, panel_in_client, records,
    PanelLayout, ACTION_CHANGED, ACTION_CLOSE, ACTION_FLUSH, ACTION_PICK, ACTION_REVERT,
    ACTION_WAKE, FLAG_COMMANDS, NOTICE_ERR, NO_WAKE,
};
use crate::core::settings::file;
use crate::core::vt::Terminal;
use crate::platform::keyboard::{self, KeyEvent, KeyResult};
use crate::platform::keylayout::SystemLayout;
use crate::platform::shell;
use crate::platform::ui::loader::{Module, Session};
use crate::sys::user32::{self as u32api, Rect};
use std::rc::Rc;
use std::time::Instant;

/// Alpha of the black over the body while the modal is open (0 to 255): about 43 % darker.
pub(super) const SHADE_ALPHA: u8 = 110;
/// A change is applied once the frame is due: a drag of a slider applies at most this often.
const APPLY_MS: u32 = 16;
/// The file is written once the changes have paused this long.
const SAVE_MS: u32 = 150;
/// The longest a burst of changes may wait for its write.
const SAVE_MAX_MS: u128 = 1000;

/// What the app asked for, handled once the borrow of the modal ends.
enum Step {
    Changed(String),
    Flush,
    Revert,
    Close,
    /// The command palette's answer: the place of the row to run.
    Pick(u32),
}

/// The open modal: the app's session, its virtual screen and where the panel is.
pub(super) struct ModalState {
    session: Session,
    /// The command palette: what each of its rows runs. `None` is the settings.
    commands: Option<Vec<Command>>,
    term: Terminal,
    panel: PanelLayout,
    /// The body must be drawn and shaded again before the panel goes over it.
    backdrop: bool,
    /// The button held inside the panel (its drags are reported).
    held: Option<Button>,
    /// The last cell reported, so motion inside one cell is not sent twice.
    last_mouse: Option<(u32, u32)>,
    /// The file as the panel opened it: what a revert goes back to.
    opened: String,
    /// A change from the app that is not applied yet (the newest one wins).
    pending: Option<String>,
    /// Applied, but not written yet.
    unsaved: Option<String>,
    /// When the oldest of the unwritten changes was applied.
    unsaved_since: Option<Instant>,
    /// `TIMER_MODAL_APPLY` is armed.
    apply_timer: bool,
    /// `RTERM_MODAL_LOG=1`: the life of the changes is logged to stderr (tests read it).
    log: bool,
}

/// How the app hears the mouse: every motion (drags, and hover for the highlight under the
/// pointer) in SGR encoding, the form `ui::decode` reads.
fn mouse_modes() -> InputModes {
    InputModes {
        mouse_tracking: MouseTracking::AnyEvent,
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

    /// Whether the modal is open and logging (`RTERM_MODAL_LOG=1`).
    pub(super) fn modal_logging(&self) -> bool {
        self.modal.as_ref().is_some_and(|m| m.log)
    }

    /// `Ctrl+,`: opens the settings modal. With `settings_ui = window`, or when the DLL cannot be
    /// used, the settings program opens in its own window as before (`open_settings_window`).
    pub(super) fn open_settings(&mut self) -> Outcome {
        if self.config.window.settings_ui == SettingsUi::Window {
            self.open_settings_window();
            return Outcome::handled();
        }
        match self.open_modal(None) {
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

    /// "Edit profiles...": the settings, already on the Profiles page. The keys are the ones a
    /// person would press: to the sidebar, to its last page, back to the list.
    pub(super) fn open_profile_settings(&mut self) -> Outcome {
        let opened = self.open_settings();
        if self.modal.is_none() {
            return opened;
        }
        self.modal_send(b"\t\x1b[F\t");
        opened
    }

    /// `Ctrl+Shift+P`: opens the command palette (every command, tab and profile by name, with
    /// its key) in the modal panel. A second press, or Esc, closes it.
    pub(super) fn open_commands(&mut self) -> Outcome {
        if self.modal_open() {
            return Outcome::handled();
        }
        let count = self.tabs.len();
        let titles: Vec<String> = (0..count).map(|i| self.tab_title_at(i)).collect();
        let entries = self.profile_entries();
        self.launchers = shell::extras_for(&entries);
        let names = |list: &[shell::Entry]| list.iter().map(|e| e.name.clone()).collect();
        let (profiles, extras): (Vec<String>, Vec<String>) =
            (names(&entries), names(&self.launchers));
        let active = self.tabs.active_index().unwrap_or(0);
        let mods = self.mods_palette_rows();
        let rows = commands::rows(
            &titles,
            active,
            (&profiles, &extras),
            &mods,
            &self.config.keys,
        );
        let light = luminance(self.renderer.palette().background) > 0.4;
        let text = commands::encode(&rows, light);
        let run = rows.into_iter().map(|r| r.command).collect();
        match self.open_modal(Some((text, run))) {
            Ok(()) => Outcome {
                update: self.modal_invalidate_all(),
                ..Outcome::handled()
            },
            Err(problem) => {
                eprintln!("rterm: command palette: {problem}");
                Outcome::handled()
            }
        }
    }

    /// Loads the DLL if needed, opens a session and sizes the panel: the settings on the config
    /// file, or the command palette on `palette` (its rows as text, and what each runs).
    fn open_modal(&mut self, palette: Option<(String, Vec<Command>)>) -> Result<(), String> {
        let module = self.ui_module()?;
        let path = self.config_path.clone().unwrap_or_else(file::default_path);
        let (text, commands, flags) = match palette {
            Some((text, run)) => (text, Some(run), FLAG_COMMANDS),
            None => (std::fs::read_to_string(&path).unwrap_or_default(), None, 0),
        };
        let panel = self
            .panel_for(commands.is_some())
            .ok_or("the window has no cell size yet")?;
        let size = (panel.cols as u32, panel.rows as u32);
        let session = Session::open(&module, &text, &path, size, flags)
            .ok_or("the settings DLL did not start")?;
        self.modal = Some(Box::new(ModalState {
            session,
            commands,
            term: Terminal::new(panel.cols, panel.rows),
            panel,
            backdrop: true,
            held: None,
            last_mouse: None,
            opened: text,
            pending: None,
            unsaved: None,
            unsaved_since: None,
            apply_timer: false,
            log: std::env::var_os("RTERM_MODAL_LOG").is_some(),
        }));
        self.for_each_session(|s| s.term.grid.mark_all_dirty());
        self.modal_pump();
        if cfg!(debug_assertions) {
            self.modal_log_geometry();
        }
        Ok(())
    }

    /// Debug builds log where the panel and the backdrop are, in client pixels, with the cell and
    /// the DPI they were computed from (`tests/modal_dpi.rs` reads this line).
    fn modal_log_geometry(&self) {
        let (Some(modal), (w, h)) = (self.modal.as_ref(), self.renderer.surface_size()) else {
            return;
        };
        let (cw, ch) = self.renderer.cell_size();
        let b = backdrop_rect(w.max(0) as u32, h.max(0) as u32, self.renderer.metrics());
        let p = modal.panel.outer;
        eprintln!(
            "rterm: modal open panel={}x{} outer={},{},{},{} backdrop={},{},{},{} cell={}x{} dpi={} client={}x{}",
            modal.panel.cols, modal.panel.rows, p.x, p.y, p.w, p.h, b.x, b.y, b.w, b.h, cw, ch,
            self.renderer.dpi(), w, h
        );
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

    /// Where the panel goes now, from the client size, the chrome sizes and the cell size (all in
    /// physical pixels at the window's DPI); `None` before a cell size exists.
    fn modal_panel(&self) -> Option<PanelLayout> {
        self.panel_for(self.modal.as_ref().is_some_and(|m| m.commands.is_some()))
    }

    /// The panel of the settings, or the smaller one of the command palette.
    fn panel_for(&self, palette: bool) -> Option<PanelLayout> {
        let (w, h) = self.renderer.surface_size();
        let (cw, ch) = self.renderer.cell_size();
        let (w, h) = (w.max(0) as u32, h.max(0) as u32);
        let (cw, ch) = (cw.max(0) as u32, ch.max(0) as u32);
        let m = self.renderer.metrics();
        if palette {
            commands_layout(backdrop_rect(w, h, m), cw, ch)
        } else {
            panel_in_client(w, h, m, cw, ch)
        }
    }

    /// Wipes the backdrop, so the shade painted over it is gone. Needed when the modal closes:
    /// the rows of the shell are drawn again, but the padding and the grid's leftover pixels are
    /// not drawn by rows, so they would stay dark (`clear_area` is what `modal_paint` does first).
    fn modal_wipe_backdrop(&mut self) {
        let (w, h) = self.renderer.surface_size();
        let body = backdrop_rect(w.max(0) as u32, h.max(0) as u32, self.renderer.metrics());
        self.renderer.clear_area(body);
    }

    /// Closes the modal: what is pending is applied and written first, then the app's session
    /// goes (`ru_close`), and the body is drawn again without the shade.
    fn modal_close(&mut self) -> Outcome {
        self.modal_flush();
        self.modal = None;
        if cfg!(debug_assertions) {
            eprintln!("rterm: modal closed");
        }
        self.modal_wipe_backdrop();
        self.for_each_session(|s| s.term.grid.mark_all_dirty());
        self.panes_dirty = true;
        Outcome {
            update: self.modal_invalidate_all(),
            ..Outcome::handled()
        }
    }

    /// The command palette's answer: the palette closes, then the row's command runs (it may
    /// open the settings, which need the panel free).
    fn modal_pick(&mut self, index: usize) -> Outcome {
        let command = self
            .modal
            .as_ref()
            .and_then(|m| m.commands.as_ref()?.get(index).copied());
        let closed = self.modal_close();
        let Some(command) = command else {
            return closed;
        };
        let ran = self.run_command(command);
        Outcome {
            update: closed.update || ran.update,
            ..ran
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
        // No early return when the panel is the same: the backdrop is the body, and it moves
        // with the window's size even when the panel's cells do not change.
        if (panel.cols, panel.rows) != (modal.panel.cols, modal.panel.rows) {
            modal.term.resize(panel.cols, panel.rows);
            modal.session.resize(panel.cols as u32, panel.rows as u32);
        }
        modal.panel = panel;
        modal.backdrop = true;
        self.for_each_session(|s| s.term.grid.mark_all_dirty());
        self.modal_pump();
        // The new panel and backdrop are drawn at the next paint, even when Windows did not
        // invalidate anything else (a DPI change can keep the size of the window).
        self.modal_invalidate_all();
    }

    /// The body is drawn again behind the panel at the next paint (a change was applied).
    pub(super) fn modal_refresh(&mut self) {
        if let Some(modal) = self.modal.as_mut() {
            modal.backdrop = true;
            modal.term.grid.mark_all_dirty();
        }
    }

    /// Hands the app's output to the virtual screen and carries out its actions. Returns the
    /// outcome of the message (the panel is repainted when it changed).
    pub(super) fn modal_pump(&mut self) -> Outcome {
        let mut steps = Vec::new();
        let mut wake = NO_WAKE;
        let Some(modal) = self.modal.as_mut() else {
            return Outcome::handled();
        };
        if let Some(bytes) = modal.session.output() {
            modal.term.feed(&bytes);
        }
        match modal.session.actions().as_deref().map(records) {
            Some(Some(list)) => {
                for (kind, payload) in list {
                    match kind {
                        ACTION_CHANGED => {
                            steps.push(Step::Changed(String::from_utf8_lossy(payload).into_owned()))
                        }
                        ACTION_FLUSH => steps.push(Step::Flush),
                        ACTION_REVERT => steps.push(Step::Revert),
                        ACTION_CLOSE => steps.push(Step::Close),
                        ACTION_PICK => steps.extend(le_u32(payload).map(Step::Pick)),
                        ACTION_WAKE => wake = le_u32(payload).unwrap_or(NO_WAKE),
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
        let mut resync = false;
        for step in steps {
            match step {
                Step::Changed(text) => self.modal_changed(text),
                Step::Flush => self.modal_flush(),
                Step::Revert => resync |= self.modal_revert(),
                Step::Close => return self.modal_close(),
                Step::Pick(index) => return self.modal_pick(index as usize),
            }
        }
        // A revert put new text in the app: its screen is read again (the new text shows).
        if resync {
            return self.modal_pump();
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

    /// A change from the app: it is applied on the next frame. A newer change replaces it.
    fn modal_changed(&mut self, text: String) {
        let hwnd = self.hwnd;
        let Some(modal) = self.modal.as_mut() else {
            return;
        };
        if modal.log {
            eprintln!("rterm: modal change {} bytes", text.len());
        }
        modal.pending = Some(text);
        if !modal.apply_timer {
            modal.apply_timer = true;
            set_timer(hwnd, TIMER_MODAL_APPLY, APPLY_MS);
        }
    }

    /// F5: the app gets the text the panel opened with, and that text is applied and written
    /// like any other change. Returns whether the app was given it.
    fn modal_revert(&mut self) -> bool {
        let Some(modal) = self.modal.as_mut() else {
            return false;
        };
        let text = modal.opened.clone();
        modal.session.set_text(&text);
        if modal.log {
            eprintln!("rterm: modal revert {} bytes", text.len());
        }
        self.modal_changed(text);
        true
    }

    /// `TIMER_MODAL_APPLY`: applies the pending change, if one is still waiting.
    pub(super) fn on_modal_apply_timer(&mut self) -> Outcome {
        kill_timer(self.hwnd, TIMER_MODAL_APPLY);
        if let Some(modal) = self.modal.as_mut() {
            modal.apply_timer = false;
        }
        self.modal_apply();
        self.modal_pump();
        Outcome {
            update: true,
            ..Outcome::handled()
        }
    }

    /// Parses the pending text with the hot reload's parser and applies it. A text with errors
    /// keeps the settings in force, and the app is told why.
    fn modal_apply(&mut self) {
        let Some(modal) = self.modal.as_mut() else {
            return;
        };
        let Some(text) = modal.pending.take() else {
            return;
        };
        let (config, diags) = config::reload(&self.config, &text);
        if let Some(error) = diags.iter().find(|d| d.is_error()) {
            let message = format!(
                "Not applied, line {}: {}. The settings in force stay.",
                error.line, error.message
            );
            eprintln!("rterm: settings modal: {message}");
            self.modal_notice(NOTICE_ERR, &message);
            return;
        }
        let bytes = text.len();
        if let Some(modal) = self.modal.as_mut() {
            modal.unsaved_since.get_or_insert_with(Instant::now);
            modal.unsaved = Some(text);
        }
        self.apply_config(config);
        if self.modal_logging() {
            eprintln!("rterm: modal applied {bytes} bytes");
        }
        self.modal_schedule_save();
    }

    /// Arms the write: `SAVE_MS` after the last change, but no later than `SAVE_MAX_MS` after the
    /// first unwritten one.
    fn modal_schedule_save(&mut self) {
        let hwnd = self.hwnd;
        let Some(modal) = self.modal.as_ref() else {
            return;
        };
        let waited = modal
            .unsaved_since
            .map_or(0, |since| since.elapsed().as_millis());
        let left = SAVE_MAX_MS.saturating_sub(waited) as u32;
        kill_timer(hwnd, TIMER_MODAL_SAVE);
        set_timer(hwnd, TIMER_MODAL_SAVE, SAVE_MS.min(left.max(1)));
    }

    /// `TIMER_MODAL_SAVE`: the pause after the changes is over, the file is written.
    pub(super) fn on_modal_save_timer(&mut self) -> Outcome {
        kill_timer(self.hwnd, TIMER_MODAL_SAVE);
        self.modal_write();
        self.modal_pump();
        Outcome {
            update: true,
            ..Outcome::handled()
        }
    }

    /// Writes the applied text to the config file. The text is stamped as `config_text` only
    /// once it is on disk, so the watcher's echo of this write matches it and is ignored; a
    /// failed write leaves the stamp alone, so a later edit is still told apart.
    fn modal_write(&mut self) {
        let Some(modal) = self.modal.as_mut() else {
            return;
        };
        let Some(text) = modal.unsaved.take() else {
            return;
        };
        modal.unsaved_since = None;
        let path = self.config_path.clone().unwrap_or_else(file::default_path);
        match file::save_atomic(&path, &text) {
            Ok(()) => {
                if self.modal_logging() {
                    eprintln!("rterm: modal wrote {} bytes", text.len());
                }
                self.config_text = Some(text);
            }
            Err(error) => {
                eprintln!("rterm: settings modal: {error}");
                self.modal_notice(NOTICE_ERR, &error.to_string());
            }
        }
    }

    /// Applies and writes what the app has not had written yet (Ctrl+S, Esc, closing the window).
    pub(super) fn modal_flush(&mut self) {
        let hwnd = self.hwnd;
        let Some(modal) = self.modal.as_mut() else {
            return;
        };
        if modal.apply_timer {
            modal.apply_timer = false;
            kill_timer(hwnd, TIMER_MODAL_APPLY);
        }
        if modal.pending.is_some() {
            self.modal_apply();
        }
        if self.modal.as_ref().is_some_and(|m| m.unsaved.is_some()) {
            kill_timer(hwnd, TIMER_MODAL_SAVE);
            self.modal_write();
        }
    }

    /// The file changed while the panel is open. The file's text is shown in the panel (even
    /// when it has errors: the panel says so), and what was pending is dropped: the file wins.
    pub(super) fn modal_external(&mut self, text: &str) -> Outcome {
        kill_timer(self.hwnd, TIMER_MODAL_APPLY);
        kill_timer(self.hwnd, TIMER_MODAL_SAVE);
        let Some(modal) = self.modal.as_mut() else {
            return Outcome::handled();
        };
        modal.pending = None;
        modal.unsaved = None;
        modal.unsaved_since = None;
        modal.apply_timer = false;
        modal.session.set_text(text);
        if modal.log {
            eprintln!("rterm: modal external edit {} bytes", text.len());
        }
        self.modal_pump()
    }

    /// Shows a notice in the panel's toast.
    fn modal_notice(&mut self, kind: u32, text: &str) {
        if let Some(modal) = self.modal.as_ref() {
            modal.session.notice(kind, text);
        }
        self.modal_pump();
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
            let (w, h) = self.renderer.surface_size();
            let body = backdrop_rect(w.max(0) as u32, h.max(0) as u32, self.renderer.metrics());
            // The body is wiped and every pane drawn again first: a shade must not stack on the
            // shade of the last paint (the padding is only painted when the layout changes).
            self.renderer.clear_area(body);
            self.for_each_session(|s| s.term.grid.mark_all_dirty());
            self.panes_dirty = true;
            self.render_panes();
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
        // The renderer goes back to the pane in the fields. A window with one pane never points
        // it again by itself (`with_pane` only does when it swaps panes), so without this the
        // body would be drawn at the panel's place from here on: behind the panel after a
        // change, and for good once the modal closes.
        self.apply_pane_geometry();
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
            Some(Action::OpenSettings | Action::CommandPalette)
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
    /// (the app closes); inside, the cell is reported to the app.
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

    /// Motion over the panel: reported as a drag while a button is held, else as a plain move
    /// (one report per cell: `encode_mouse` drops the repeats).
    pub(super) fn modal_motion(&mut self, at: (i32, i32)) -> Outcome {
        let (x, y) = (at.0.max(0) as u32, at.1.max(0) as u32);
        let Some(modal) = self.modal.as_ref() else {
            return Outcome::handled();
        };
        let held = modal.held;
        if !panel_contains(&modal.panel, x, y) {
            return Outcome::handled();
        }
        let (cw, ch) = self.renderer.cell_size();
        let (col, row) = panel_cell(&modal.panel, cw.max(1) as u32, ch.max(1) as u32, x, y);
        let kind = held.map_or(MouseKind::Move, MouseKind::Drag);
        self.modal_mouse(kind, col, row, held)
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
        // Motion inside the same cell is not reported, so there is nothing new to draw.
        if !encode_mouse(&event, &modes, &mut modal.last_mouse, &mut bytes) {
            return Outcome::handled();
        }
        modal.session.input(&bytes);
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
