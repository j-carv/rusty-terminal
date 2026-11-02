//! One terminal session: the PTY plus the pure-core `Terminal` it feeds.

use crate::core::shellui::ShellWatch;
use crate::core::vt::Terminal;
use crate::platform::pty::{Notifier, Pty, SpawnSpec};
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Instant;

/// Sessions dropped so far in this process (a drop closes the pseudo console, kills the child
/// and joins the reader thread, see `Pty`). Tests use it to prove that closing a tab releases
/// its session.
static DROPPED: AtomicUsize = AtomicUsize::new(0);

/// How many sessions have been dropped since the process started.
pub fn dropped_count() -> usize {
    DROPPED.load(Ordering::Relaxed)
}

/// Set while mods run: sessions then keep the shell events the mods read. Off, nothing is kept.
static RECORD_EVENTS: AtomicBool = AtomicBool::new(false);

/// Turns the recording of shell events on for the sessions started from now on (and the ones
/// that exist, by the caller).
pub fn record_shell_events(on: bool) {
    RECORD_EVENTS.store(on, Ordering::Relaxed);
}

fn new_watch() -> ShellWatch {
    let mut watch = ShellWatch::default();
    watch.record = RECORD_EVENTS.load(Ordering::Relaxed);
    watch
}

/// A running child on a pseudo console together with the screen state it produces.
pub struct Session {
    pub pty: Pty,
    pub term: Terminal,
    /// Commands that ended and notifications the shell sent, until the window looks at them.
    pub watch: ShellWatch,
}

impl Drop for Session {
    fn drop(&mut self) {
        // The fields drop right after this, in declaration order: the PTY first.
        DROPPED.fetch_add(1, Ordering::Relaxed);
    }
}

impl Session {
    /// Starts `spec` (see [`SpawnSpec`]) in a `cols` x `rows` session.
    pub fn spawn_with(
        spec: &SpawnSpec,
        cols: u16,
        rows: u16,
        notify: Option<Notifier>,
    ) -> io::Result<Session> {
        let pty = Pty::spawn_with(spec, cols, rows, notify)?;
        Ok(Session {
            pty,
            term: Terminal::new(cols as usize, rows as usize),
            watch: new_watch(),
        })
    }

    pub fn spawn(
        cmdline: &str,
        cols: u16,
        rows: u16,
        notify: Option<Notifier>,
    ) -> io::Result<Session> {
        Self::spawn_in(cmdline, None, cols, rows, notify)
    }

    /// Like [`Session::spawn`], with the child starting in directory `cwd`.
    pub fn spawn_in(
        cmdline: &str,
        cwd: Option<&Path>,
        cols: u16,
        rows: u16,
        notify: Option<Notifier>,
    ) -> io::Result<Session> {
        let pty = Pty::spawn_in(cmdline, cwd, cols, rows, notify)?;
        Ok(Session {
            pty,
            term: Terminal::new(cols as usize, rows as usize),
            watch: new_watch(),
        })
    }

    /// Feeds PTY output to the terminal and writes any replies (DSR, DA, ...) back to the
    /// child. conhost asks such questions at startup and waits for the answers.
    pub fn feed(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.term.feed(bytes);
        self.watch.absorb(&mut self.term.grid, Instant::now());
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
