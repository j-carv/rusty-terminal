// Shared by the window tests (`#[path = "support/rterm.rs"] mod rsup;`): the rterm child as a guard,
// the window of that child, and the clipboard set with a retry.
//
// Why: `FindWindowW` with the class name returns the first `rtermWindow` of ANY process. A test that
// panicked used to leave its rterm running (a `Child` does not kill on drop), and the next test then
// posted its input to that orphan window. So the window is looked up by the owning process id, and the
// child is killed and reaped when its guard drops, whether the test passed or panicked.
#![allow(dead_code)] // each test file uses part of this module

use rterm::platform::clipboard;
use rterm::sys::user32;
use std::io;
use std::io::Read;
use std::ops::{Deref, DerefMut};
use std::process::{Child, ExitStatus, Output};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// How long rterm may run after the test began waiting for it, before the test kills it.
const EXIT_LIMIT: Duration = Duration::from_secs(120);
/// How long the pipes may stay open after the child exited.
const PIPE_GRACE: Duration = Duration::from_secs(2);

/// Waits for `child` to exit; kills it after `EXIT_LIMIT`.
fn wait_bounded(child: &mut Child) -> io::Result<ExitStatus> {
    let deadline = Instant::now() + EXIT_LIMIT;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            return child.wait();
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Reads `pipe` to its end on a thread, sending each chunk tagged with whether it came from stderr.
fn pump(mut pipe: impl Read + Send + 'static, is_err: bool, tx: mpsc::Sender<(bool, Vec<u8>)>) {
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        while let Ok(n) = pipe.read(&mut buf) {
            if n == 0 || tx.send((is_err, buf[..n].to_vec())).is_err() {
                break;
            }
        }
    });
}

/// An rterm child that is killed and reaped when the guard drops. `wait_with_output` consumes it
/// as `Child` does; through `Deref` it is a `Child` (`id`, `kill`, `wait`, `stderr`...).
pub struct Rterm(Option<Child>);

impl Rterm {
    pub fn new(child: Child) -> Rterm {
        Rterm(Some(child))
    }

    /// Waits for the child to exit (killing it after `EXIT_LIMIT`), then collects its output. The pipes
    /// are read on threads, and only for `PIPE_GRACE` after the exit: a grandchild (a `ping` or a
    /// console host that inherited the pipes) can keep them open long after rterm is gone, and that
    /// must not hang the test. What was read by then is the output.
    pub fn wait_with_output(mut self) -> io::Result<Output> {
        let mut child = self.0.take().expect("the child is still here");
        let (tx, rx) = mpsc::channel::<(bool, Vec<u8>)>();
        if let Some(out) = child.stdout.take() {
            pump(out, false, tx.clone());
        }
        if let Some(err) = child.stderr.take() {
            pump(err, true, tx.clone());
        }
        drop(tx);
        let status = wait_bounded(&mut child)?;
        let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
        let until = Instant::now() + PIPE_GRACE;
        // Ends when both readers reached EOF (the channel disconnects) or the grace is over.
        while let Ok((is_err, bytes)) =
            rx.recv_timeout(until.saturating_duration_since(Instant::now()))
        {
            if is_err {
                stderr.extend(bytes);
            } else {
                stdout.extend(bytes);
            }
        }
        Ok(Output {
            status,
            stdout,
            stderr,
        })
    }
}

impl Deref for Rterm {
    type Target = Child;
    fn deref(&self) -> &Child {
        self.0.as_ref().expect("the child is still here")
    }
}

impl DerefMut for Rterm {
    fn deref_mut(&mut self) -> &mut Child {
        self.0.as_mut().expect("the child is still here")
    }
}

impl Drop for Rterm {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

struct Search {
    pid: u32,
    found: Option<user32::Hwnd>,
}

unsafe extern "system" fn visit(hwnd: user32::Hwnd, lparam: isize) -> i32 {
    // SAFETY: `lparam` is the `Search` that `window_of` passed to `EnumWindows`, alive for the call.
    let search = unsafe { &mut *(lparam as *mut Search) };
    let mut owner = 0u32;
    // SAFETY: `hwnd` is a window the enumeration gave us; `owner` is a live u32.
    unsafe { user32::GetWindowThreadProcessId(hwnd, &mut owner) };
    if owner != search.pid {
        return 1;
    }
    let mut class = [0u16; 64];
    // SAFETY: `class` holds 64 units, and the count is the number written.
    let n = unsafe { user32::GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32) };
    let name = String::from_utf16_lossy(&class[..n.max(0) as usize]);
    if name == "rtermWindow" {
        search.found = Some(hwnd);
        return 0; // stop
    }
    1
}

/// The `rtermWindow` owned by process `pid` (only that process's windows are looked at).
pub fn window_of(pid: u32) -> Option<user32::Hwnd> {
    let mut search = Search { pid, found: None };
    // SAFETY: `visit` only reads and writes through the `lparam` it is given, which is `search`.
    unsafe { user32::EnumWindows(visit, &mut search as *mut Search as isize) };
    search.found
}

/// Waits for the window of `child` (up to `secs`). Panics when it never appears.
pub fn wait_window(child: &Rterm, secs: u64) -> user32::Hwnd {
    let deadline = Instant::now() + Duration::from_secs(secs);
    loop {
        if let Some(h) = window_of(child.id()) {
            return h;
        }
        assert!(
            Instant::now() < deadline,
            "the window of rterm (pid {}) never appeared",
            child.id()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Sets the clipboard. OpenClipboard fails with "Access denied" while another process has the
/// clipboard open (rterm itself, after a copy, or a clipboard manager), and that is brief: retry
/// with backoff for up to 2 s. If it still fails, the test fails with the reason. It never skips.
pub fn set_clipboard(owner: user32::Hwnd, text: &str) {
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut wait = Duration::from_millis(10);
    loop {
        match clipboard::set_text(owner, text) {
            Ok(()) => return,
            Err(e) if Instant::now() >= deadline => panic!(
                "OpenClipboard failed for 2 s ({e}): another process keeps the clipboard open, or \
                 this session has no clipboard access (a non-interactive runner). The test is not skipped."
            ),
            Err(_) => {
                std::thread::sleep(wait);
                wait = (wait * 2).min(Duration::from_millis(200));
            }
        }
    }
}
