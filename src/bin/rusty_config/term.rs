//! The terminal session: raw mode, alternate screen, hidden cursor, mouse reporting, and the
//! stream of [`Event`]s. Everything is put back on drop, after a panic and on Ctrl+Break.
//!
//! Windows reads console input *records* (they work in conhost, Windows Terminal, Rusty's
//! ConPTY and Wine). Elsewhere (development and tests) it reads VT bytes from the controlling
//! terminal and decodes them.

use super::event::Event;
use super::logo_image;
use std::io;
use std::time::Duration;

/// How long the picture query waits for its answer (DA1 normally comes at once).
const PICTURE_QUERY_WAIT: Duration = Duration::from_millis(250);

/// Enter: alternate screen, hidden cursor, no auto-wrap, mouse press/drag/wheel in SGR form.
pub const ENTER: &[u8] =
    b"\x1b[?1049h\x1b[?25l\x1b[?7l\x1b[?1000h\x1b[?1002h\x1b[?1006h\x1b[0m\x1b[2J";
/// Leave: the exact opposite of [`ENTER`], plus a reset of colours.
pub const LEAVE: &[u8] = b"\x1b[?1006l\x1b[?1002l\x1b[?1000l\x1b[0m\x1b[?7h\x1b[?25h\x1b[?1049l";

/// An open terminal session.
pub struct Session {
    backend: backend::Backend,
}

impl Session {
    /// Enters raw mode and the alternate screen.
    pub fn open() -> io::Result<Session> {
        let backend = backend::Backend::open()?;
        install_panic_hook();
        Ok(Session { backend })
    }

    /// Size in columns and rows.
    pub fn size(&self) -> (usize, usize) {
        self.backend.size()
    }

    /// Writes VT output.
    pub fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.backend.write(bytes)
    }

    /// The next event, or `None` after `timeout` (`None` waits forever: nothing runs meanwhile).
    pub fn next_event(&mut self, timeout: Option<Duration>) -> io::Result<Option<Event>> {
        self.backend.next_event(timeout)
    }

    /// Whether the terminal draws pictures, by a kitty query answered before DA1 (see
    /// `logo_image`). Keys typed during the quarter second are dropped.
    pub fn pictures(&mut self) -> bool {
        match self.backend.query(logo_image::QUERY, PICTURE_QUERY_WAIT) {
            Ok(reply) => logo_image::query_ok(&reply),
            Err(_) => false,
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.backend.leave();
    }
}

/// Makes a panic leave the alternate screen and restore the terminal before the message prints.
fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        backend::emergency_restore();
        previous(info);
    }));
}

#[cfg(windows)]
mod backend {
    use super::{Event, ENTER, LEAVE};
    use crate::rusty_config::keymap_win::{key_event, MouseTracker};
    use crate::rusty_config::logo_image;
    use rterm::sys::console::{self, Console, ConsoleEvent};
    use std::collections::VecDeque;
    use std::io;
    use std::time::{Duration, Instant};

    pub struct Backend {
        console: Console,
        mouse: MouseTracker,
        queue: VecDeque<Event>,
        size: (usize, usize),
    }

    pub fn emergency_restore() {
        console::emergency_restore();
    }

    impl Backend {
        pub fn open() -> io::Result<Backend> {
            let console = Console::enter(LEAVE).map_err(|e| {
                io::Error::new(
                    e.kind(),
                    format!("cannot open the console ({e}); run it inside a terminal"),
                )
            })?;
            console.write(ENTER)?;
            let (w, h) = console.size()?;
            Ok(Backend {
                console,
                mouse: MouseTracker::default(),
                queue: VecDeque::new(),
                size: (usize::from(w), usize::from(h)),
            })
        }

        pub fn size(&self) -> (usize, usize) {
            self.size
        }

        pub fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
            self.console.write(bytes)
        }

        pub fn leave(&mut self) {
            // Dropping the console writes LEAVE and restores the modes.
        }

        /// Sends `request` and gathers the characters the terminal answers with, until the DA1
        /// answer is in (see `logo_image::query_done`) or `wait` has passed.
        pub fn query(&mut self, request: &[u8], wait: Duration) -> io::Result<Vec<u8>> {
            self.console.write(request)?;
            let deadline = Instant::now() + wait;
            let mut got = Vec::new();
            loop {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    break;
                }
                let ms = left.as_millis().min(0xFFFF_FFF0) as u32;
                if !self.console.wait(Some(ms))? {
                    break;
                }
                let mut raw = Vec::new();
                self.console.read(&mut raw)?;
                for record in raw {
                    if let ConsoleEvent::Key { down: true, ch, .. } = record {
                        let mut buf = [0u8; 4];
                        if let Some(c) = char::from_u32(u32::from(ch)) {
                            got.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
                        }
                    }
                }
                if logo_image::query_done(&got) {
                    break;
                }
            }
            Ok(got)
        }

        pub fn next_event(&mut self, timeout: Option<Duration>) -> io::Result<Option<Event>> {
            let deadline = timeout.map(|t| Instant::now() + t);
            loop {
                if let Some(event) = self.queue.pop_front() {
                    return Ok(Some(event));
                }
                let wait = deadline.map(|d| {
                    let left = d.saturating_duration_since(Instant::now());
                    left.as_millis().min(0xFFFF_FFF0) as u32
                });
                if !self.console.wait(wait)? {
                    return Ok(None);
                }
                let mut raw = Vec::new();
                self.console.read(&mut raw)?;
                for record in raw {
                    self.translate(record);
                }
            }
        }

        fn translate(&mut self, record: ConsoleEvent) {
            match record {
                ConsoleEvent::Key {
                    down,
                    repeat,
                    vk,
                    ch,
                    state,
                } => {
                    if let Some(key) = key_event(down, vk, ch, state) {
                        for _ in 0..repeat.clamp(1, 8) {
                            self.queue.push_back(Event::Key(key));
                        }
                    }
                }
                ConsoleEvent::Mouse {
                    x,
                    y,
                    buttons,
                    flags,
                    ..
                } => {
                    self.queue.extend(self.mouse.event(x, y, buttons, flags));
                }
                ConsoleEvent::Resize => self.resized(),
                ConsoleEvent::Focus(_) => {}
            }
        }

        fn resized(&mut self) {
            if let Ok((w, h)) = self.console.size() {
                let size = (usize::from(w), usize::from(h));
                if size != self.size {
                    self.size = size;
                    self.queue.push_back(Event::Resize(size.0, size.1));
                }
            }
        }
    }
}

#[cfg(not(windows))]
mod backend {
    use super::{Event, ENTER, LEAVE};
    use crate::rusty_config::decode::Decoder;
    use crate::rusty_config::logo_image;
    use std::collections::VecDeque;
    use std::fs::{File, OpenOptions};
    use std::io::{self, Read, Write};
    use std::process::{Command, Stdio};
    use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    /// How long a lone ESC waits for the rest of a sequence.
    const ESC_WAIT: Duration = Duration::from_millis(30);
    /// How often an idle wait checks whether the terminal was resized (there is no SIGWINCH
    /// without libc).
    const RESIZE_POLL: Duration = Duration::from_millis(500);

    static SAVED_STTY: Mutex<Option<String>> = Mutex::new(None);

    pub struct Backend {
        out: File,
        input: Receiver<Vec<u8>>,
        decoder: Decoder,
        queue: VecDeque<Event>,
        size: (usize, usize),
        last_poll: Instant,
        left: bool,
    }

    fn stty(args: &[&str]) -> io::Result<String> {
        let tty = File::open("/dev/tty")?;
        let output = Command::new("stty")
            .args(args)
            .stdin(tty)
            .stderr(Stdio::null())
            .output()?;
        if !output.status.success() {
            return Err(io::Error::other("stty failed"));
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    }

    fn tty_size() -> Option<(usize, usize)> {
        let text = stty(&["size"]).ok()?;
        let mut parts = text.split_whitespace();
        let rows: usize = parts.next()?.parse().ok()?;
        let cols: usize = parts.next()?.parse().ok()?;
        Some((cols, rows))
    }

    pub fn emergency_restore() {
        let saved = match SAVED_STTY.try_lock() {
            Ok(mut guard) => guard.take(),
            Err(_) => None,
        };
        if let Some(saved) = saved {
            if let Ok(mut tty) = OpenOptions::new().write(true).open("/dev/tty") {
                let _ = tty.write_all(LEAVE);
            }
            let _ = stty(&[&saved]);
        }
    }

    impl Backend {
        pub fn open() -> io::Result<Backend> {
            let not_a_tty = |e: io::Error| {
                io::Error::new(
                    e.kind(),
                    format!("no interactive terminal ({e}); run it inside a terminal"),
                )
            };
            let mut tty_in = File::open("/dev/tty").map_err(not_a_tty)?;
            let mut out = OpenOptions::new()
                .write(true)
                .open("/dev/tty")
                .map_err(not_a_tty)?;
            let saved = stty(&["-g"])?;
            stty(&["raw", "-echo"])?;
            if let Ok(mut guard) = SAVED_STTY.lock() {
                *guard = Some(saved);
            }
            out.write_all(ENTER)?;
            let (tx, input) = mpsc::channel();
            std::thread::spawn(move || {
                let mut buf = [0u8; 256];
                while let Ok(n) = tty_in.read(&mut buf) {
                    if n == 0 || tx.send(buf[..n].to_vec()).is_err() {
                        break;
                    }
                }
            });
            Ok(Backend {
                out,
                input,
                decoder: Decoder::new(),
                queue: VecDeque::new(),
                size: tty_size().unwrap_or((80, 24)),
                last_poll: Instant::now(),
                left: false,
            })
        }

        pub fn size(&self) -> (usize, usize) {
            self.size
        }

        pub fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
            self.out.write_all(bytes)?;
            self.out.flush()
        }

        pub fn leave(&mut self) {
            if !self.left {
                self.left = true;
                emergency_restore();
            }
        }

        /// Sends `request` and collects the bytes of the answer until the DA1 answer is in (see
        /// `logo_image::query_done`) or `wait` has passed.
        pub fn query(&mut self, request: &[u8], wait: Duration) -> io::Result<Vec<u8>> {
            self.write(request)?;
            let deadline = Instant::now() + wait;
            let mut got = Vec::new();
            while let Some(left) = deadline.checked_duration_since(Instant::now()) {
                match self.input.recv_timeout(left) {
                    Ok(bytes) => got.extend_from_slice(&bytes),
                    Err(_) => break,
                }
                if logo_image::query_done(&got) {
                    break;
                }
            }
            Ok(got)
        }

        pub fn next_event(&mut self, timeout: Option<Duration>) -> io::Result<Option<Event>> {
            let deadline = timeout.map(|t| Instant::now() + t);
            loop {
                if let Some(event) = self.queue.pop_front() {
                    return Ok(Some(event));
                }
                let mut wait = RESIZE_POLL;
                if self.decoder.has_pending() {
                    wait = ESC_WAIT;
                }
                if let Some(d) = deadline {
                    wait = wait.min(d.saturating_duration_since(Instant::now()));
                }
                match self.input.recv_timeout(wait) {
                    Ok(bytes) => {
                        let mut events = Vec::new();
                        self.decoder.push(&bytes, &mut events);
                        self.queue.extend(events);
                    }
                    Err(RecvTimeoutError::Timeout) => {
                        if self.on_idle(deadline) {
                            return Ok(None);
                        }
                    }
                    Err(RecvTimeoutError::Disconnected) => {
                        return Err(io::Error::new(
                            io::ErrorKind::UnexpectedEof,
                            "terminal input was closed",
                        ));
                    }
                }
            }
        }

        /// Handles a silent wait: completes a lone ESC, polls the size, and tells whether the
        /// caller's deadline has passed.
        fn on_idle(&mut self, deadline: Option<Instant>) -> bool {
            if self.decoder.has_pending() {
                let mut events = Vec::new();
                self.decoder.flush(&mut events);
                self.queue.extend(events);
                return false;
            }
            if self.last_poll.elapsed() >= RESIZE_POLL {
                self.last_poll = Instant::now();
                if let Some(size) = tty_size().filter(|s| *s != self.size) {
                    self.size = size;
                    self.queue.push_back(Event::Resize(size.0, size.1));
                }
            }
            deadline.is_some_and(|d| Instant::now() >= d)
        }
    }
}
