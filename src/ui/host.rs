//! The session a host drives: the settings app, its key decoder and its presenter, behind a few
//! calls that need no operating system. `rusty_ui.dll` wraps it in the C ABI
//! (`platform/ui/dll/exports.rs`); the host feeds the VT bytes it gets back to a virtual
//! terminal and draws that (docs/MODAL-UI.md). The action records are `core::modal`'s.
//!
//! The session never writes the file: a committed change is reported as the whole new text
//! (`ACTION_CHANGED`), and the host parses, applies and saves it.

use super::app::{App, ToastKind};
use super::commands::Commands;
use super::decode::Decoder;
use super::event::Event;
use super::screen::Presenter;
use rterm::core::modal::{
    push_action, ACTION_CHANGED, ACTION_CLOSE, ACTION_FLUSH, ACTION_PICK, ACTION_REVERT,
    ACTION_WAKE, NOTICE_OK, NOTICE_WARN, NO_WAKE,
};
use rterm::core::settings::Store;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// One open settings session.
pub struct Host {
    app: App,
    /// The command palette, when the session is one (`Host::commands`): it takes the input and
    /// draws the screen, and the settings app above stays untouched.
    commands: Option<Commands>,
    decoder: Decoder,
    presenter: Presenter,
    actions: Vec<u8>,
    /// The text the host knows: a change is reported when the working text differs from it.
    reported: String,
    closed: bool,
}

impl Host {
    /// A session on `text` (the config file's content). `path` is shown in the header only: the
    /// host writes the file. `pictures` says whether the header logo may be a picture; without it
    /// the logo is text (no picture query is ever sent to the host).
    pub fn open(text: &str, path: PathBuf, size: (usize, usize), pictures: bool) -> Host {
        let mut app = App::new(Store::new(text), path, size);
        app.autosave = true;
        app.graphics_env = Some(pictures);
        app.resolve_logo();
        let reported = app.store.text();
        Host {
            app,
            commands: None,
            decoder: Decoder::new(),
            presenter: Presenter::new(),
            actions: Vec::new(),
            reported,
            closed: false,
        }
    }

    /// A command palette session on the rows `rows` describes (`core::commands::encode`).
    pub fn commands(rows: &str, size: (usize, usize)) -> Host {
        let mut host = Host::open("", PathBuf::new(), size, false);
        host.commands = Some(Commands::new(rows, size));
        host
    }

    /// The host replaces the working text (the file changed, or a revert). Nothing is reported
    /// for it: the host has this text already.
    pub fn set_text(&mut self, text: &str) {
        self.app.set_text(text);
        self.reported = self.app.store.text();
        self.presenter.invalidate();
    }

    /// A message for the user, in a toast. Kinds other than OK and WARN are errors.
    pub fn notice(&mut self, kind: u32, text: &str) {
        let kind = match kind {
            NOTICE_OK => ToastKind::Ok,
            NOTICE_WARN => ToastKind::Warn,
            _ => ToastKind::Err,
        };
        self.app.toast(kind, text);
    }

    /// Key presses and mouse reports as VT bytes, the way a terminal sends them. Each call is one
    /// whole input, so a lone Esc is decided at the end of the call.
    pub fn input(&mut self, bytes: &[u8]) {
        if self.closed {
            return;
        }
        let mut events = Vec::new();
        self.decoder.push(bytes, &mut events);
        self.decoder.flush(&mut events);
        for event in events {
            match &mut self.commands {
                Some(commands) => commands.handle(event),
                None => self.app.handle(event),
            }
        }
        self.collect();
    }

    /// A new size of the virtual screen, in cells.
    pub fn resize(&mut self, cols: usize, rows: usize) {
        match &mut self.commands {
            Some(commands) => commands.handle(Event::Resize(cols, rows)),
            None => self.app.handle(Event::Resize(cols, rows)),
        }
        self.presenter.invalidate();
    }

    /// The VT bytes that bring the virtual screen up to date (empty when nothing changed). Also
    /// queues the wake-up for the next toast change.
    pub fn output(&mut self) -> Vec<u8> {
        if let Some(commands) = &self.commands {
            let frame = commands.render();
            self.push_wake(None);
            return self.presenter.render(&frame);
        }
        let wake = self.app.tick(Instant::now());
        self.push_wake(wake);
        let frame = self.app.render();
        self.collect();
        self.presenter.render(&frame)
    }

    /// The queued action records, and clears the queue.
    pub fn take_actions(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.actions)
    }

    /// Moves what the app did since the last call into the action queue. A change comes first,
    /// so a flush, a revert or a close that follows it in the same call sees it.
    fn collect(&mut self) {
        if let Some(commands) = &mut self.commands {
            if let Some(index) = commands.take_picked() {
                push_action(
                    &mut self.actions,
                    ACTION_PICK,
                    &(index as u32).to_le_bytes(),
                );
            }
            if commands.quit && !self.closed {
                self.closed = true;
                push_action(&mut self.actions, ACTION_CLOSE, &[]);
            }
            return;
        }
        let text = self.app.store.text();
        if text != self.reported {
            push_action(&mut self.actions, ACTION_CHANGED, text.as_bytes());
            self.reported = text;
        }
        if self.app.take_flush() {
            push_action(&mut self.actions, ACTION_FLUSH, &[]);
        }
        if self.app.take_revert() {
            push_action(&mut self.actions, ACTION_REVERT, &[]);
        }
        if self.app.quit && !self.closed {
            self.closed = true;
            push_action(&mut self.actions, ACTION_CLOSE, &[]);
        }
    }

    fn push_wake(&mut self, wake: Option<Duration>) {
        let ms = wake.map_or(NO_WAKE, |d| {
            d.as_millis().min(u128::from(NO_WAKE - 1)) as u32
        });
        push_action(&mut self.actions, ACTION_WAKE, &ms.to_le_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rterm::core::modal::records;

    fn open(text: &str) -> Host {
        Host::open(
            text,
            PathBuf::from("/nonexistent/rusty.conf"),
            (100, 30),
            false,
        )
    }

    fn kinds(host: &mut Host) -> Vec<u8> {
        let actions = host.take_actions();
        records(&actions).unwrap().iter().map(|r| r.0).collect()
    }

    #[test]
    fn the_command_palette_reports_the_row_run_and_then_closes() {
        let mut host = Host::commands("dark\naction\tcopy\t\naction\tpaste\t\n", (60, 12));
        assert!(!host.output().is_empty());
        host.take_actions();
        host.input(b"\x1b[B"); // Down: the second row
        host.input(b"\r");
        let actions = host.take_actions();
        let got = records(&actions).unwrap();
        assert_eq!(
            got,
            vec![
                (ACTION_PICK, &1u32.to_le_bytes()[..]),
                (ACTION_CLOSE, &[][..])
            ]
        );
    }

    /// `platform::window::modal::open_profile_settings` sends these bytes after opening.
    #[test]
    fn the_keys_of_edit_profiles_land_on_the_profiles_page_with_the_list_focused() {
        let mut host = open("[profile.A]\ncommand = \"cmd.exe\"\n");
        host.input(b"\t\x1b[F\t");
        assert!(host.app.on_profiles());
        assert_eq!(host.app.focus, super::super::app::Focus::Panel);
        // Enter opens the form of the first profile.
        host.input(b"\r");
        assert!(
            matches!(&host.app.mode, super::super::app::Mode::Profile(s) if s.original.is_some())
        );
    }

    #[test]
    fn esc_closes_the_command_palette_without_running_anything() {
        let mut host = Host::commands("dark\naction\tcopy\t\n", (60, 12));
        host.input(b"\x1b");
        assert_eq!(kinds(&mut host), vec![ACTION_CLOSE]);
    }

    #[test]
    fn a_fresh_session_draws_a_frame_and_asks_for_no_wake_up() {
        let mut host = open("");
        let frame = host.output();
        assert!(!frame.is_empty());
        let actions = host.take_actions();
        let records = records(&actions).unwrap();
        assert_eq!(records, vec![(ACTION_WAKE, &NO_WAKE.to_le_bytes()[..])]);
    }

    #[test]
    fn esc_closes_at_once_even_with_changes_and_only_once() {
        let mut host = open("");
        host.output();
        host.take_actions();
        host.input(b"\x1b");
        assert_eq!(kinds(&mut host), vec![ACTION_CLOSE]);
        host.input(b"\x1b");
        assert!(
            host.take_actions().is_empty(),
            "a closed session stays quiet"
        );
    }

    #[test]
    fn a_committed_change_reports_the_whole_new_text_once() {
        let mut host = open("[cursor]\nblink = false\n");
        host.output();
        host.take_actions();
        host.input(b"4"); // the Cursor category
        assert!(
            kinds(&mut host).is_empty(),
            "moving between categories is not a change"
        );
        host.input(b"\x1b[C"); // Right: the next cursor shape
        let actions = host.take_actions();
        let got = records(&actions).unwrap();
        assert_eq!(got.len(), 1, "one change, one record");
        assert_eq!(got[0].0, ACTION_CHANGED);
        let text = String::from_utf8(got[0].1.to_vec()).unwrap();
        assert!(text.contains("blink = false"), "{text}");
        assert!(text.contains("style"), "{text}");
        host.output();
        assert!(
            !kinds(&mut host).contains(&ACTION_CHANGED),
            "the same text is not reported again"
        );
    }

    #[test]
    fn set_text_is_not_reported_back() {
        let mut host = open("");
        host.output();
        host.take_actions();
        host.set_text("[cursor]\nblink = false\n");
        host.output();
        assert!(
            !kinds(&mut host).contains(&ACTION_CHANGED),
            "the host's own text is not an echo"
        );
    }

    #[test]
    fn ctrl_s_asks_for_a_flush_and_f5_for_a_revert() {
        let mut host = open("");
        host.output();
        host.take_actions();
        host.input(b"\x13");
        assert_eq!(kinds(&mut host), vec![ACTION_FLUSH]);
        host.input(b"\x1b[15~");
        assert_eq!(kinds(&mut host), vec![ACTION_REVERT]);
    }
}
