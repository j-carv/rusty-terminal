//! Per-run context: the applet name for messages and the buffered stdout.

use std::fmt::Display;
use std::io::{self, Read, Write};

/// Exit status of a process killed by SIGPIPE in a shell (128 + 13); GNU tools die this way.
const PIPE_STATUS: i32 = 141;

/// Buffered stdout. Writes never fail from the caller's point of view: a closed pipe
/// (`cmd | head`) ends the process quietly, any other error is reported once and exits 1.
pub struct Out {
    buf: Vec<u8>,
    name: &'static str,
}

impl Out {
    pub fn new(name: &'static str) -> Out {
        Out {
            buf: Vec::with_capacity(1 << 16),
            name,
        }
    }

    fn drain(&mut self) {
        if self.buf.is_empty() {
            return;
        }
        let r = io::stdout().lock().write_all(&self.buf);
        self.buf.clear();
        if let Err(e) = r {
            self.fail(e);
        }
    }

    fn fail(&self, e: io::Error) -> ! {
        if e.kind() != io::ErrorKind::BrokenPipe {
            let _ = writeln!(
                io::stderr(),
                "{}: write error: {}",
                self.name,
                crate::fsx::err_text(&e)
            );
            std::process::exit(1);
        }
        std::process::exit(if cfg!(unix) { PIPE_STATUS } else { 1 });
    }

    /// Flushes our buffer and the standard library's.
    pub fn sync(&mut self) {
        self.drain();
        if let Err(e) = io::stdout().flush() {
            self.fail(e);
        }
    }

    /// Writes a string.
    pub fn s(&mut self, s: &str) {
        self.bytes(s.as_bytes());
    }

    /// Writes raw bytes.
    pub fn bytes(&mut self, b: &[u8]) {
        self.buf.extend_from_slice(b);
        if self.buf.len() >= 1 << 16 {
            self.drain();
        }
    }
}

impl Write for Out {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.bytes(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        self.sync();
        Ok(())
    }
}

pub struct Ctx {
    pub name: &'static str,
    pub out: Out,
}

impl Ctx {
    pub fn new(name: &'static str) -> Ctx {
        Ctx {
            name,
            out: Out::new(name),
        }
    }

    /// Prints `name: message` to stderr (stdout is flushed first to keep the order readable).
    pub fn error(&mut self, msg: impl Display) {
        self.out.sync();
        let _ = writeln!(io::stderr(), "{}: {}", self.name, msg);
    }

    /// `name: 'path': reason`, the usual file error.
    pub fn file_error(&mut self, what: &str, path: &str, e: &io::Error) {
        self.error(format_args!("{what} '{path}': {}", crate::fsx::err_text(e)));
    }

    /// `name: path: reason` (cat/head style, no quotes).
    pub fn plain_error(&mut self, path: &str, e: &io::Error) {
        self.error(format_args!("{path}: {}", crate::fsx::err_text(e)));
    }

    /// Usage error: prints the message and returns the exit status to use.
    pub fn usage(&mut self, msg: impl Display, status: i32) -> i32 {
        self.error(msg);
        status
    }

    /// Reads the whole of stdin or of a file (`-` is stdin).
    pub fn read_input(&mut self, path: &str) -> io::Result<Vec<u8>> {
        let mut v = Vec::new();
        if path == "-" {
            io::stdin().lock().read_to_end(&mut v)?;
        } else {
            std::fs::File::open(path)?.read_to_end(&mut v)?;
        }
        Ok(v)
    }
}
