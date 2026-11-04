//! The settings modal applies its changes in the running window (Windows only; under Wine
//! `scripts/verify.sh` provides a display). The child runs with `RTERM_MODAL_LOG=1`, so its
//! stderr shows each step: `rterm: modal change`, `rterm: modal applied`, `rterm: modal wrote`,
//! `rterm: modal echo ignored` (the watcher hears our own write), `rterm: modal revert`,
//! `rterm: modal external edit`, and `rterm: config not applied` for a refused text.
//!
//! The test finds its window by process id, like `modal_window.rs`, and kills the child when it
//! ends, even when it fails. F2 opens the modal (the test config binds it), the rest are keys
//! posted to the window: Enter, Down, Right, F5, Esc, and the digit `4` as a `WM_CHAR`.
#![cfg(windows)]

use rterm::sys::{kernel32, to_wide, user32};
use std::ffi::c_void;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::ptr::null_mut;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::Mutex;
use std::time::{Duration, Instant};
#[path = "support/rterm.rs"]
mod rsup;
use rsup::Rterm;

/// The tests find their window by process, but they still run one at a time.
static ONE_WINDOW_AT_A_TIME: Mutex<()> = Mutex::new(());

const EXE: &str = env!("CARGO_BIN_EXE_rterm");
const VK_RETURN: usize = 0x0D;
const VK_ESCAPE: usize = 0x1B;
const VK_RIGHT: usize = 0x27;
const VK_DOWN: usize = 0x28;
const VK_F2: usize = 0x71;
const VK_F5: usize = 0x74;

/// The file the tests start from; F5 must put exactly this text back.
const CONFIG: &str =
    "[window]\ncols = 100\nrows = 30\n[cursor]\nblink = false\n[keys]\nf2 = open_settings\n";

#[link(name = "gdi32")]
extern "system" {
    fn GetPixel(dc: *mut c_void, x: i32, y: i32) -> u32;
}

/// A running window, its stderr log and its config file. Dropping it kills the child.
struct Window {
    child: Rterm,
    hwnd: user32::Hwnd,
    log: Receiver<String>,
    config: std::path::PathBuf,
}

impl Drop for Window {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_file(&self.config);
    }
}

impl Window {
    fn start(name: &str) -> Window {
        let config =
            std::env::temp_dir().join(format!("rterm-live-{name}-{}.conf", std::process::id()));
        std::fs::write(&config, CONFIG).expect("write the config");
        let mut child = Command::new(EXE)
            .env_remove("RTERM_LATENCY_LOG")
            .env("RTERM_MODAL_LOG", "1")
            .arg("--config")
            .arg(&config)
            .args(["--cmd", "cmd.exe /d /c ping.exe -n 61 127.0.0.1 >nul"])
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map(Rterm::new)
            .expect("spawn rterm");
        let stderr = child.stderr.take().expect("piped stderr");
        let (tx, log) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let deadline = Instant::now() + Duration::from_secs(20);
        let hwnd = loop {
            if let Some(h) = window_of(child.id()) {
                break h;
            }
            assert!(Instant::now() < deadline, "the window never appeared");
            std::thread::sleep(Duration::from_millis(50));
        };
        // The first pane needs a moment before it takes input.
        std::thread::sleep(Duration::from_millis(2000));
        Window {
            child,
            hwnd,
            log,
            config,
        }
    }

    /// The next log line that starts with `prefix`, within 20 seconds.
    fn expect(&self, prefix: &str) -> String {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.log.recv_timeout(left) {
                Ok(line) if line.starts_with(prefix) => return line,
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout) => panic!("no `{prefix}` line in the log"),
                Err(RecvTimeoutError::Disconnected) => panic!("rterm exited before `{prefix}`"),
            }
        }
    }

    /// True when no line starts with `prefix` for `for_how_long`.
    fn silent(&self, prefix: &str, for_how_long: Duration) -> bool {
        let deadline = Instant::now() + for_how_long;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return true;
            }
            match self.log.recv_timeout(left) {
                Ok(line) if line.starts_with(prefix) => return false,
                Ok(_) => {}
                Err(_) => return true,
            }
        }
    }

    fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    fn key(&self, vk: usize) {
        self.post(user32::WM_KEYDOWN, vk, 1);
        self.post(user32::WM_KEYUP, vk, 1 | 3 << 30);
    }

    fn text(&self, c: char) {
        self.post(user32::WM_CHAR, c as usize, 1);
    }

    fn post(&self, msg: u32, wparam: usize, lparam: isize) {
        // SAFETY: the window handle is live (the child runs until the window is dropped); the
        // message carries plain values.
        unsafe { user32::PostMessageW(self.hwnd, msg, wparam, lparam) };
        std::thread::sleep(Duration::from_millis(30));
    }

    /// The colour of one pixel of the body, outside the panel: near the bottom-left corner,
    /// where the panel's margin is. It is the body's backdrop, shaded.
    fn body_pixel(&self) -> u32 {
        let mut client = user32::Rect::default();
        // SAFETY: a live window and a valid RECT.
        unsafe { user32::GetClientRect(self.hwnd, &mut client) };
        let mut at = user32::Point {
            x: 4,
            y: client.bottom - 4,
        };
        // SAFETY: a live window and a valid POINT.
        unsafe { user32::ClientToScreen(self.hwnd, &mut at) };
        // SAFETY: the screen DC is released right after the read.
        unsafe {
            let dc = user32::GetDC(null_mut());
            let px = GetPixel(dc, at.x, at.y);
            user32::ReleaseDC(null_mut(), dc);
            px
        }
    }
}

/// The search state of [`window_of`]: the process, the class name and the window found.
struct Search {
    pid: u32,
    class: Vec<u16>,
    found: Option<usize>,
}

/// Called by `EnumWindows` for each top-level window until the right one is found.
unsafe extern "system" fn visit(hwnd: user32::Hwnd, param: user32::Lparam) -> kernel32::Bool {
    // SAFETY: `param` is the `Search` that `window_of` passes, alive for the whole enumeration.
    let search = unsafe { &mut *(param as *mut Search) };
    let mut owner = 0u32;
    // SAFETY: `hwnd` is a window the enumeration reported; `owner` is valid for a write.
    unsafe { user32::GetWindowThreadProcessId(hwnd, &mut owner) };
    let mut name = [0u16; 256];
    // SAFETY: `name` is valid for `name.len()` UTF-16 units.
    let n = unsafe { user32::GetClassNameW(hwnd, name.as_mut_ptr(), name.len() as i32) };
    let wanted = &search.class[..search.class.len() - 1];
    if n > 0 && &name[..n as usize] == wanted && owner == search.pid {
        search.found = Some(hwnd as usize);
        return 0;
    }
    1
}

/// The `rtermWindow` window that belongs to process `pid`, if it exists.
fn window_of(pid: u32) -> Option<user32::Hwnd> {
    let mut search = Search {
        pid,
        class: to_wide("rtermWindow"),
        found: None,
    };
    // SAFETY: `visit` only reads and writes `search`, which lives for the whole call.
    unsafe { user32::EnumWindows(visit, &mut search as *mut Search as user32::Lparam) };
    search.found.map(|h| h as user32::Hwnd)
}

fn skip_without_display() -> bool {
    if rterm::sys::is_wine() && std::env::var_os("DISPLAY").is_none() {
        eprintln!("NOTE: no DISPLAY under Wine; run through scripts/verify.sh (Xvfb). Skipped.");
        return true;
    }
    false
}

#[test]
fn a_theme_and_a_cursor_change_apply_at_once_are_written_and_revert() {
    let _one = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if skip_without_display() {
        return;
    }
    let window = Window::start("apply");
    window.key(VK_F2);
    window.expect("rterm: modal open");
    std::thread::sleep(Duration::from_millis(300));
    let before = window.body_pixel();

    // Theme: Enter opens the picker on the current theme (rusty-dark); Down is rusty-light.
    window.key(VK_RETURN);
    window.key(VK_DOWN);
    window.key(VK_RETURN);
    window.expect("rterm: modal change");
    window.expect("rterm: modal applied");
    // The write comes after the pause, and the watcher's echo of it is ignored.
    window.expect("rterm: modal wrote");
    let text = std::fs::read_to_string(&window.config).expect("the file");
    assert!(text.contains("rusty-light"), "{text}");
    window.expect("rterm: modal echo ignored");
    assert!(
        window.silent("rterm: config reloaded", Duration::from_millis(600)),
        "the echo must not reload the config"
    );
    std::thread::sleep(Duration::from_millis(300));
    let themed = window.body_pixel();
    // rusty-light is a light theme: its shaded backdrop is brighter than rusty-dark's.
    let bright = |c: u32| (c & 0xff) + ((c >> 8) & 0xff) + ((c >> 16) & 0xff);
    assert!(
        bright(themed) > bright(before) + 60,
        "the body behind the panel follows the theme (before {before:#x}, after {themed:#x})"
    );

    // Cursor: the digit 4 is the Cursor category; Right takes the next shape (block -> bar).
    window.text('4');
    window.key(VK_RIGHT);
    window.expect("rterm: modal applied");
    window.expect("rterm: modal wrote");
    let text = std::fs::read_to_string(&window.config).expect("the file");
    assert!(text.contains("bar"), "{text}");

    // F5 goes back to the opening text: the file is the one the test started from.
    window.key(VK_F5);
    window.expect("rterm: modal revert");
    window.expect("rterm: modal applied");
    window.expect("rterm: modal wrote");
    assert_eq!(
        std::fs::read_to_string(&window.config).expect("the file"),
        CONFIG
    );
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        window.body_pixel(),
        before,
        "the body is back to the opening theme"
    );

    window.key(VK_ESCAPE);
    window.expect("rterm: modal closed");
}

#[test]
fn an_edit_made_elsewhere_is_refused_when_invalid_and_taken_when_valid() {
    let _one = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if skip_without_display() {
        return;
    }
    let mut window = Window::start("external");
    window.key(VK_F2);
    window.expect("rterm: modal open");

    // An invalid text from outside: the window keeps its settings, the panel shows the error.
    std::fs::write(&window.config, "[window]\ncols = nope\n").expect("write the file");
    window.expect("rterm: modal external edit");
    window.expect("rterm: config not applied");
    assert!(window.alive(), "a refused text must not stop the terminal");

    // A valid text from outside is applied and the panel shows it.
    std::fs::write(&window.config, CONFIG).expect("write the file");
    window.expect("rterm: modal external edit");
    window.expect("rterm: config reloaded");
    assert!(window.alive());

    window.key(VK_ESCAPE);
    window.expect("rterm: modal closed");
}
