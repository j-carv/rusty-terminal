//! The session a host drives: the settings app, its key decoder and its presenter, behind four
//! calls that need no operating system. `rusty_ui.dll` wraps it in the C ABI
//! (`platform/ui/dll/exports.rs`); the host feeds the VT bytes it gets back to a virtual
//! terminal and draws that (docs/MODAL-UI.md). The action records are `core::modal`'s.

use super::app::App;
use super::decode::Decoder;
use super::event::Event;
use super::screen::Presenter;
use rterm::core::modal::{push_action, ACTION_CLOSE, ACTION_SAVED, ACTION_WAKE, NO_WAKE};
use rterm::core::settings::Store;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// One open settings session.
pub struct Host {
    app: App,
    decoder: Decoder,
    presenter: Presenter,
    actions: Vec<u8>,
    closed: bool,
}

impl Host {
    /// A session on `text` (the config file's content) that saves to `path`. `pictures` says
    /// whether the header logo may be a picture; without it the logo is text (no picture query
    /// is ever sent to the host).
    pub fn open(text: &str, path: PathBuf, size: (usize, usize), pictures: bool) -> Host {
        let mut app = App::new(Store::new(text), path, size);
        app.graphics_env = Some(pictures);
        app.resolve_logo();
        Host {
            app,
            decoder: Decoder::new(),
            presenter: Presenter::new(),
            actions: Vec::new(),
            closed: false,
        }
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
            self.app.handle(event);
        }
        self.collect();
    }

    /// A new size of the virtual screen, in cells.
    pub fn resize(&mut self, cols: usize, rows: usize) {
        self.app.handle(Event::Resize(cols, rows));
        self.presenter.invalidate();
    }

    /// The VT bytes that bring the virtual screen up to date (empty when nothing changed). Also
    /// queues the wake-up for the next toast change.
    pub fn output(&mut self) -> Vec<u8> {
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

    /// Moves what the app did since the last call into the action queue.
    fn collect(&mut self) {
        if let Some(text) = self.app.take_written() {
            push_action(&mut self.actions, ACTION_SAVED, text.as_bytes());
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
    fn esc_on_a_clean_file_asks_to_close_once() {
        let mut host = open("");
        host.output();
        host.take_actions();
        host.input(b"\x1b");
        let actions = host.take_actions();
        let kinds: Vec<u8> = records(&actions).unwrap().iter().map(|r| r.0).collect();
        assert!(kinds.contains(&ACTION_CLOSE));
        host.input(b"\x1b");
        assert!(
            host.take_actions().is_empty(),
            "a closed session stays quiet"
        );
    }
}
