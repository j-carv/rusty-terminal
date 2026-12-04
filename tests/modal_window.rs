//! The settings modal in the real window (Windows only; under Wine `scripts/verify.sh` provides a
//! display). The debug build logs the modal's life to stderr (`rterm: modal open panel=CxR`,
//! `rterm: modal closed`); the tests read that log while they post key messages to the window:
//! F2 is bound to `open_settings` in the test config, so no modifier state is needed, and Esc
//! closes the modal (a clean file closes at once).
//!
//! The window is the one of this test's own child process (matched by process id, so a window
//! another test left behind is never mistaken for it), and the child is killed when the test
//! ends, even when it fails.
#![cfg(windows)]

use rterm::sys::{kernel32, to_wide, user32};
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::Mutex;
use std::time::{Duration, Instant};
#[path = "support/rterm.rs"]
mod rsup;
use rsup::Rterm;

/// The tests find their window by process, but they still run one at a time.
static ONE_WINDOW_AT_A_TIME: Mutex<()> = Mutex::new(());

const EXE: &str = env!("CARGO_BIN_EXE_rterm");
const F2: usize = 0x71;
const F3: usize = 0x72;
const ESCAPE: usize = 0x1B;
const RETURN: usize = 0x0D;

const CONFIG: &str =
    "[window]\ncols = 100\nrows = 30\n[cursor]\nblink = false\n[keys]\nf2 = open_settings\nf3 = command_palette\nctrl+alt+f9 = toggle_quake\n";

/// A running window and its stderr log. Dropping it kills the child, pass or fail.
struct Window {
    child: Rterm,
    hwnd: user32::Hwnd,
    log: Receiver<String>,
}

impl Drop for Window {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Window {
    fn start() -> Window {
        let config = std::env::temp_dir().join(format!("rterm-modal-{}.conf", std::process::id()));
        std::fs::write(&config, CONFIG).expect("write the config");
        let mut child = Command::new(EXE)
            .env_remove("RTERM_LATENCY_LOG")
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
        Window { child, hwnd, log }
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

    fn key(&self, vk: usize) {
        self.post(user32::WM_KEYDOWN, vk, 1);
        self.post(user32::WM_KEYUP, vk, 1 | 3 << 30);
    }

    fn post(&self, msg: u32, wparam: usize, lparam: isize) {
        // SAFETY: the window handle is live (the child runs until the window is dropped); the
        // message carries plain values.
        unsafe { user32::PostMessageW(self.hwnd, msg, wparam, lparam) };
        std::thread::sleep(Duration::from_millis(30));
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

#[test]
fn the_binding_opens_the_modal_and_esc_closes_it() {
    let _one = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if rterm::sys::is_wine() && std::env::var_os("DISPLAY").is_none() {
        eprintln!("NOTE: no DISPLAY under Wine; run through scripts/verify.sh (Xvfb). Skipped.");
        return;
    }
    let window = Window::start();
    window.key(F2);
    let opened = window.expect("rterm: modal open");
    assert!(opened.contains("panel="), "{opened}");
    window.key(ESCAPE);
    window.expect("rterm: modal closed");
}

#[test]
fn the_binding_again_closes_the_modal_and_it_opens_again() {
    let _one = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if rterm::sys::is_wine() && std::env::var_os("DISPLAY").is_none() {
        eprintln!("NOTE: no DISPLAY under Wine; run through scripts/verify.sh (Xvfb). Skipped.");
        return;
    }
    let window = Window::start();
    window.key(F2);
    window.expect("rterm: modal open");
    // The key that opened the modal closes it (the app gets Esc).
    window.key(F2);
    window.expect("rterm: modal closed");
    window.key(F2);
    window.expect("rterm: modal open");
}

/// The command palette: its key opens the small panel, typing a command's name filters the list
/// and Enter runs it (here: a new tab) after the palette closes. Esc closes it with no effect.
#[test]
fn the_command_palette_opens_runs_the_command_typed_and_closes() {
    let _one = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if rterm::sys::is_wine() && std::env::var_os("DISPLAY").is_none() {
        eprintln!("NOTE: no DISPLAY under Wine; run through scripts/verify.sh (Xvfb). Skipped.");
        return;
    }
    let window = Window::start();
    window.key(F3);
    let opened = window.expect("rterm: modal open");
    assert!(opened.contains("panel=72x18"), "{opened}");
    window.key(ESCAPE);
    window.expect("rterm: modal closed");
    window.key(F3);
    window.expect("rterm: modal open");
    for unit in "new tab".encode_utf16() {
        window.post(user32::WM_CHAR, unit as usize, 1);
    }
    window.key(RETURN);
    window.expect("rterm: modal closed");
    window.expect("rterm: menu command Run(NewTab)");
    window.expect("rterm: tab opened: count=2");
}

/// The quake key: pressed with the window in front it hides the window (the process stays);
/// pressed again it brings the window down over the top half of the work area.
#[test]
fn the_quake_key_hides_the_window_and_brings_it_down_from_the_top() {
    let _one = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if rterm::sys::is_wine() && std::env::var_os("DISPLAY").is_none() {
        eprintln!("NOTE: no DISPLAY under Wine; run through scripts/verify.sh (Xvfb). Skipped.");
        return;
    }
    let mut window = Window::start();
    // SAFETY: the window handle is live; a plain query.
    let visible = |w: &Window| unsafe { user32::IsWindowVisible(w.hwnd) } != 0;
    let press = |w: &Window| {
        w.post(user32::WM_HOTKEY, 1, 0);
        w.expect("rterm: quake toggle");
        std::thread::sleep(Duration::from_millis(300));
    };
    assert!(visible(&window));
    // In front it hides at once; behind another window the first press only brings it forward.
    press(&window);
    if visible(&window) {
        press(&window);
    }
    assert!(!visible(&window), "the quake key hides the window in front");
    assert!(
        window.child.try_wait().expect("poll rterm").is_none(),
        "hiding the window does not end the terminal"
    );
    press(&window);
    assert!(visible(&window), "the quake key brings the window back");
    let (mut area, mut at) = (user32::Rect::default(), user32::Rect::default());
    // SAFETY: both RECTs are live; the window handle is valid.
    unsafe {
        user32::SystemParametersInfoW(
            user32::SPI_GETWORKAREA,
            0,
            (&mut area as *mut user32::Rect).cast(),
            0,
        );
        user32::GetWindowRect(window.hwnd, &mut at);
    }
    assert_eq!(
        (at.left, at.top),
        (area.left, area.top),
        "at the top of the work area"
    );
    assert_eq!(at.width(), area.width(), "over its whole width");
    assert_eq!(at.height(), area.height() / 2, "and half its height");
    // A new place in the settings is where the next press brings it down.
    let place = CONFIG.replace(
        "rows = 30\n",
        "rows = 30\nquake_height = 40\nquake_width = 50\n",
    );
    let config = std::env::temp_dir().join(format!("rterm-modal-{}.conf", std::process::id()));
    std::fs::write(config, place).expect("write the config");
    window.expect("rterm: config reloaded");
    press(&window);
    assert!(!visible(&window));
    press(&window);
    // SAFETY: the RECT is live; the window handle is valid.
    unsafe { user32::GetWindowRect(window.hwnd, &mut at) };
    assert_eq!(
        (at.width(), at.height()),
        (area.width() / 2, area.height() * 40 / 100)
    );
    assert_eq!(at.left, area.left + area.width() / 4, "centred");
}
