//! What the window does with the marks and events of a shell that speaks OSC 133 (a child
//! module of `window`, so it shares the state).
//!
//! * Prompt navigation: `scroll_to_prev_prompt` / `scroll_to_next_prompt` put the previous or
//!   next prompt of the focused pane on the top row (`Grid::prev_prompt` / `next_prompt`). A
//!   shell that sends no marks leaves the keys to the program.
//! * The output of the last command: `select_last_output` selects it, `copy_last_output` puts
//!   its text (CRLF line ends) on the clipboard without touching the selection.
//! * Alerts: a command that ran long and ended while the user was elsewhere, or a desktop
//!   notification (OSC 9, OSC 777), flashes the taskbar button and lights the tab's dot (red
//!   after a failure). No toast or balloon: they need COM. See `core::shellui` for the rules;
//!   debug builds log what happens (`rterm: flash ...`, `rterm: tab alert: ...`).

use super::{Outcome, State};
use crate::core::grid::Grid;
use crate::core::search::Pos;
use crate::core::selection::{LineEnding, Selection, SelectionMode};
use crate::core::shellui::alert_for;
use crate::platform::clipboard;
use crate::sys::user32::{self as u32api, CopyDataStruct, FlashInfo, Lparam};
use std::mem::size_of;

impl State {
    // ----- prompt navigation -----

    /// `scroll_to_prev_prompt` / `scroll_to_next_prompt`. `None` where the key belongs to the
    /// program: the alternate screen, and a shell that has not sent a single mark.
    pub(super) fn jump_prompt(&mut self, forward: bool) -> Option<Outcome> {
        let grid = &mut self.session.term.grid;
        if grid.is_alt_screen() || grid.mark_count() == 0 {
            return None;
        }
        let from = grid.view_top_abs();
        let top = grid.screen_top_abs();
        let target = if forward {
            grid.next_prompt(from)
        } else {
            grid.prev_prompt(from)
        };
        match target {
            Some(line) if line < top => grid.set_display_offset((top - line) as usize),
            // No older prompt: stay where we are.
            None if !forward => {}
            // The next prompt is on the live screen, or there is none: back to the live screen.
            _ => grid.scroll_to_bottom(),
        }
        if cfg!(debug_assertions) {
            let grid = &self.session.term.grid;
            let (top, offset) = (grid.view_top_abs(), grid.display_offset());
            eprintln!("rterm: prompt jump: forward={forward} top={top} offset={offset}");
        }
        Some(self.refreshed())
    }

    // ----- the output of the last command -----

    /// The last command's output as a selection, if the shell marked one.
    fn last_output_selection(&self) -> Option<Selection> {
        output_selection(&self.session.term.grid)
    }
}

/// The output of the last command of `grid` as a selection, if the shell marked one.
pub(super) fn output_selection(grid: &Grid) -> Option<Selection> {
    if grid.is_alt_screen() {
        return None;
    }
    let (first, last) = grid.last_command_output()?;
    Some(lines_selection(grid, first, last))
}

/// The absolute lines `first..=last` of `grid`, whole, as a selection.
pub(super) fn lines_selection(grid: &Grid, first: u64, last: u64) -> Selection {
    let mut sel = Selection::new();
    let start = Pos {
        line: first,
        col: 0,
    };
    sel.start(grid, start, SelectionMode::Line);
    let end = Pos {
        line: last,
        col: grid.cols() - 1,
    };
    sel.update(grid, end);
    sel
}

impl State {
    /// `select_last_output`: highlights it, scrolling so that its first line shows.
    pub(super) fn select_last_output(&mut self) -> Outcome {
        if let Some(sel) = self.last_output_selection() {
            let first = sel.range().map(|(a, _)| a.line);
            if cfg!(debug_assertions) {
                eprintln!(
                    "rterm: select last output: {:?}",
                    sel.range().map(|(a, b)| (a.line, b.line))
                );
            }
            self.selection = sel;
            let grid = &mut self.session.term.grid;
            let top = grid.screen_top_abs();
            if let Some(line) = first.filter(|&l| l < grid.view_top_abs()) {
                grid.set_display_offset(top.saturating_sub(line) as usize);
            }
        }
        self.refreshed()
    }

    /// `copy_last_output`: the text goes to the clipboard; nothing is highlighted.
    pub(super) fn copy_last_output(&mut self) -> Outcome {
        let text = self
            .last_output_selection()
            .map(|sel| sel.text(&self.session.term.grid, LineEnding::CrLf));
        if let Some(text) = text.filter(|t| !t.is_empty()) {
            let result = clipboard::set_text(self.hwnd, &text);
            if cfg!(debug_assertions) {
                eprintln!(
                    "rterm: copy last output: {} bytes, ok={}",
                    text.len(),
                    result.is_ok()
                );
            }
        }
        self.refreshed()
    }

    // ----- output from outside the PTY (scripting aid) -----

    /// `WM_COPYDATA`: with `RTERM_FEED=1` in the environment, the bytes are fed to a pane as if
    /// its program had printed them; `dwData` is the number of the tab (from 1, 0 for the
    /// active one) and the answer is 1. The tests and the screenshot scripts use it because the
    /// console host of Wine drops and moves the OSC sequences of shell integration, so a real
    /// child cannot be made to print them reliably there. Without the variable the message is
    /// ignored.
    pub(super) fn on_copy_data(&mut self, lparam: Lparam) -> Outcome {
        const MAX_FEED: usize = 1 << 20;
        if !self.feed_ok || lparam == 0 {
            return Outcome::default();
        }
        // SAFETY: for WM_COPYDATA, `lparam` points to a COPYDATASTRUCT that stays valid during
        // the call; the data pointer and length are checked below and only read.
        let cd = unsafe { &*(lparam as *const CopyDataStruct) };
        if cd.ptr.is_null() || cd.len as usize > MAX_FEED {
            return Outcome::default();
        }
        // SAFETY: the sender guarantees `len` readable bytes at `ptr` for the call.
        let bytes = unsafe { std::slice::from_raw_parts(cd.ptr.cast::<u8>(), cd.len as usize) };
        let tab = cd.data.checked_sub(1).or(self.tabs.active_index());
        let id = tab
            .and_then(|i| self.tabs.tabs().get(i))
            .map(|t| t.focused().value());
        let update = match id {
            Some(id) if id == self.cur => {
                // Reply write errors mean the child is gone; the exit notification closes.
                let _ = self.session.feed(bytes);
                self.deliver_alerts(id);
                self.after_output()
            }
            Some(id) => match self.parked.get_mut(&id) {
                Some(p) => {
                    let _ = p.session.feed(bytes);
                    self.finish_background(id, bytes.len(), false).update
                }
                None => false,
            },
            None => false,
        };
        Outcome {
            result: Some(1),
            update,
            ..Outcome::default()
        }
    }

    // ----- alerts -----

    /// Looks at what pane `id` saw from its shell and alerts the user when it was out of sight.
    /// True when the strip has to be painted again.
    pub(super) fn deliver_alerts(&mut self, id: u32) -> bool {
        let mut watch = if id == self.cur {
            self.session.watch.take()
        } else if let Some(p) = self.parked.get_mut(&id) {
            p.session.watch.take()
        } else {
            return false;
        };
        // The mods hear what the shell and the program of the pane did (`events` is empty when
        // no mod is enabled: nothing is recorded then).
        self.mods_shell(id, std::mem::take(&mut watch.events));
        if !watch.pending() {
            return false;
        }
        let tab = self.tab_index_of_pane(id);
        let active = tab.is_some() && tab == self.tabs.active_index();
        let secs = self.config.shell_integration.notify_after_secs;
        let alert = alert_for(&watch, secs, self.focused, active);
        if alert.flash {
            self.flash_taskbar();
        }
        if !alert.dot {
            return false;
        }
        let key = tab.and_then(|i| self.tabs.tabs().get(i)).map(|t| t.id());
        let Some(info) = key.and_then(|k| self.info.get_mut(&k)) else {
            return false;
        };
        info.activity = true;
        info.failed |= alert.failed;
        if cfg!(debug_assertions) {
            eprintln!("rterm: tab alert: id={id} failed={}", info.failed);
        }
        self.invalidate_strip();
        true
    }

    /// Flashes the taskbar button until the window comes to the front.
    pub(super) fn flash_taskbar(&mut self) {
        if !self.flashing {
            self.flashing = true;
            self.flash(u32api::FLASHW_TRAY | u32api::FLASHW_TIMERNOFG);
        }
    }

    /// The window has the focus again: the flash (if any) stops.
    pub(super) fn stop_flash(&mut self) {
        if std::mem::take(&mut self.flashing) {
            self.flash(u32api::FLASHW_STOP);
        }
    }

    fn flash(&self, flags: u32) {
        if cfg!(debug_assertions) {
            eprintln!("rterm: flash {}", if flags == 0 { "stop" } else { "start" });
        }
        let info = FlashInfo {
            size: size_of::<FlashInfo>() as u32,
            hwnd: self.hwnd,
            flags,
            count: 0,
            timeout: 0,
        };
        // SAFETY: valid window handle and a live, fully initialised FLASHWINFO.
        unsafe { u32api::FlashWindowEx(&info) };
    }
}
