//! One terminal session: the PTY plus the pure-core `Terminal` it feeds.

use crate::core::vt::Terminal;
use crate::platform::pty::{Notifier, Pty};
use std::io;

/// A running child on a pseudo console together with the screen state it produces.
pub struct Session {
    pub pty: Pty,
    pub term: Terminal,
}

impl Session {
    pub fn spawn(
        cmdline: &str,
        cols: u16,
        rows: u16,
        notify: Option<Notifier>,
    ) -> io::Result<Session> {
        let pty = Pty::spawn_with_notifier(cmdline, cols, rows, notify)?;
        Ok(Session {
            pty,
            term: Terminal::new(cols as usize, rows as usize),
        })
    }

    /// Feeds PTY output to the terminal and writes any replies (DSR, DA, ...) back to the
    /// child. conhost asks such questions at startup and waits for the answers.
    pub fn feed(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.term.feed(bytes);
        self.flush_responses()
    }

    /// Writes and clears `grid.pending_responses`.
    pub fn flush_responses(&mut self) -> io::Result<()> {
        if self.term.grid.pending_responses.is_empty() {
            return Ok(());
        }
        let reply = std::mem::take(&mut self.term.grid.pending_responses);
        self.pty.write_input(&reply)
    }
}
