//! The shell-integration UI end to end (Windows only; under Wine they need a display, which
//! `scripts/verify.sh` provides with Xvfb).
//!
//! The first pane prints a file made of OSC 133 sequences (what the Rusty prompt sends), and
//! the tests drive the real window with posted messages while reading what the debug build
//! logs to stderr: `rterm: prompt jump: ...`, `rterm: flash ...`, `rterm: tab alert: ...`,
//! `rterm: scrollbar marks: ...`, `rterm: open ...`. `F2`..`F6` are bound to the actions in
//! the test config, so no modifier state is needed. Nothing here ever launches a program: the
//! window is started with `RTERM_OPEN_LOG=1`, which logs what would be opened instead.
#![cfg(windows)]

use rterm::platform::clipboard;
use rterm::sys::{to_wide, user32};
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The tests find "the" window by class name, so they must not run at the same time.
static ONE_WINDOW_AT_A_TIME: Mutex<()> = Mutex::new(());

const EXE: &str = env!("CARGO_BIN_EXE_rterm");

const F2: usize = 0x71;
const F3: usize = 0x72;
const F4: usize = 0x73;
const F5: usize = 0x74;

const CONFIG: &str = "[window]\ncols = 80\nrows = 20\n[cursor]\nblink = false\n\
    [keys]\nf2 = scroll_to_prev_prompt\nf3 = scroll_to_next_prompt\n\
    f4 = copy_last_output\nf5 = select_last_output\n";

fn have_display() -> bool {
    if rterm::sys::is_wine() && std::env::var_os("DISPLAY").is_none() {
        eprintln!("NOTE: no DISPLAY under Wine; run through scripts/verify.sh (Xvfb). Skipped.");
        return false;
    }
    true
}

fn find_window() -> Option<user32::Hwnd> {
    let class = to_wide("rtermWindow");
    // SAFETY: NUL-terminated class name; a null title matches any window of the class.
    let h = unsafe { user32::FindWindowW(class.as_ptr(), std::ptr::null()) };
    (!h.is_null()).then_some(h)
}

/// A window of ours to own the clipboard while the test sets it (the clipboard needs an owner).
fn clipboard_owner() -> user32::Hwnd {
    let class = to_wide("STATIC");
    let title = to_wide("test clipboard owner");
    let null = std::ptr::null_mut();
    // SAFETY: NUL-terminated UTF-16 strings; STATIC is a system class.
    let hwnd = unsafe {
        user32::CreateWindowExW(
            0,
            class.as_ptr(),
            title.as_ptr(),
            0,
            0,
            0,
            10,
            10,
            null,
            null,
            null,
            null,
        )
    };
    assert!(!hwnd.is_null(), "could not create the clipboard owner");
    hwnd
}

/// A running window and its stderr log.
struct Window {
    child: Child,
    hwnd: user32::Hwnd,
    log: Receiver<String>,
    seen: Vec<String>,
}

impl Window {
    /// Starts `rterm` with `config`: the first pane is a program that prints nothing and stays
    /// (so the tests decide what the panes show, see `feed`), and each of `tabs` is a
    /// background tab with the same kind of child.
    fn start(config: &str, tabs: usize) -> Window {
        let idle = "ping.exe -n 61 127.0.0.1";
        let tabs: Vec<String> = (0..tabs).map(|_| idle.to_string()).collect();
        Window::start_cmd(config, idle, &tabs, 1500)
    }

    fn start_cmd(config: &str, cmd: &str, tabs: &[String], settle_ms: u64) -> Window {
        let conf = std::env::temp_dir().join(format!(
            "rterm-shell-ui-{}-{}.conf",
            std::process::id(),
            config.len()
        ));
        std::fs::write(&conf, config).expect("write the config");
        let mut command = Command::new(EXE);
        command
            .env_remove("RTERM_LATENCY_LOG")
            .env("RTERM_OPEN_LOG", "1")
            .env("RTERM_FEED", "1")
            .arg("--config")
            .arg(&conf)
            .args(["--cmd", cmd]);
        for tab in tabs {
            command.args(["--tab", tab]);
        }
        let mut child = command
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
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
            if let Some(h) = find_window() {
                break h;
            }
            assert!(Instant::now() < deadline, "the window never appeared");
            std::thread::sleep(Duration::from_millis(50));
        };
        std::thread::sleep(Duration::from_millis(settle_ms));
        Window {
            child,
            hwnd,
            log,
            seen: Vec::new(),
        }
    }

    fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    fn fail(&mut self, what: &str) -> ! {
        self.kill();
        panic!("{what}; log: {:#?}", self.seen);
    }

    /// The next log line that starts with `prefix` and that `ok` accepts; the text after the
    /// prefix is returned.
    fn expect_where(&mut self, prefix: &str, ok: impl Fn(&str) -> bool) -> String {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.log.recv_timeout(left) {
                Ok(line) => {
                    self.seen.push(line.clone());
                    if let Some(rest) = line.strip_prefix(prefix).filter(|r| ok(r)) {
                        return rest.to_string();
                    }
                }
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {
                    self.fail(&format!("no `{prefix}` line that fits"))
                }
            }
        }
    }

    fn expect(&mut self, prefix: &str) -> String {
        self.expect_where(prefix, |_| true)
    }

    /// Waits `ms` and reports whether a line starting with `prefix` arrived meanwhile.
    fn quiet(&mut self, prefix: &str, ms: u64) -> bool {
        let deadline = Instant::now() + Duration::from_millis(ms);
        while let Ok(line) = self
            .log
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        {
            self.seen.push(line.clone());
            if line.starts_with(prefix) {
                return false;
            }
        }
        true
    }

    /// Throws away what is logged so far.
    fn drain(&mut self) {
        std::thread::sleep(Duration::from_millis(300));
        while let Ok(line) = self.log.try_recv() {
            self.seen.push(line);
        }
    }

    fn post(&self, msg: u32, wparam: usize, lparam: isize) {
        // SAFETY: valid window handle; posting plain messages.
        unsafe { user32::PostMessageW(self.hwnd, msg, wparam, lparam) };
        std::thread::sleep(Duration::from_millis(30));
    }

    /// Makes tab `tab` (from 1; 0 is the active one) print `bytes`, as if its program had. The
    /// console host of Wine drops and moves OSC sequences, so the window takes them from
    /// `WM_COPYDATA` when `RTERM_FEED=1` (see `window/shellint.rs`).
    fn feed(&self, tab: usize, bytes: &[u8]) {
        let data = user32::CopyDataStruct {
            data: tab,
            len: bytes.len() as u32,
            ptr: bytes.as_ptr().cast(),
        };
        // SAFETY: valid window handle; the message is synchronous, so `data` and `bytes` outlive
        // the call.
        unsafe {
            user32::SendMessageW(
                self.hwnd,
                user32::WM_COPYDATA,
                0,
                &data as *const _ as isize,
            )
        };
    }

    fn key(&self, vk: usize) {
        self.post(user32::WM_KEYDOWN, vk, 1);
        self.post(user32::WM_KEYUP, vk, 1 | 3 << 30);
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        self.kill();
    }
}

/// A session with one command per exit code, as the Rusty prompt prints it: a prompt line and
/// twelve lines of output each, so the prompts are 13 lines apart, and a prompt at the end.
fn osc_session(exits: &[i32]) -> Vec<u8> {
    let mut text = String::new();
    for (i, exit) in exits.iter().enumerate() {
        text.push_str(&format!(
            "\x1b]133;A\x07$ \x1b]133;B\x07cmd{i}\r\n\x1b]133;C\x07"
        ));
        for k in 0..12 {
            text.push_str(&format!("out{i}-{k}\r\n"));
        }
        text.push_str(&format!("\x1b]133;D;{exit}\x07"));
    }
    text.push_str("\x1b]133;A\x07$ \x1b]133;B\x07");
    text.into_bytes()
}

/// `top=N` of a `prompt jump` line.
fn jump_top(rest: &str) -> u64 {
    let top = rest
        .split(' ')
        .find_map(|f| f.strip_prefix("top="))
        .expect("a top= field");
    top.parse().expect("a line number")
}

#[test]
fn prompt_keys_walk_the_prompts_and_return_to_the_live_screen() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !have_display() {
        return;
    }
    let mut w = Window::start(CONFIG, 0);
    w.feed(0, &osc_session(&[0, 1, 0]));
    w.drain();
    // 40 lines on a 20 row screen: the prompts are 13 lines apart, the last one is on the live
    // screen and so is the one before it, so the first jump back lands two prompts up.
    w.key(F2);
    let first = jump_top(&w.expect("rterm: prompt jump: forward=false "));
    w.key(F2);
    let second = jump_top(&w.expect("rterm: prompt jump: forward=false "));
    assert_eq!(second, first - 13);
    // No older prompt: the view stays.
    w.key(F2);
    let stay = jump_top(&w.expect("rterm: prompt jump: forward=false "));
    assert_eq!(stay, second);
    w.key(F3);
    assert_eq!(
        jump_top(&w.expect("rterm: prompt jump: forward=true ")),
        first
    );
    // Past the last prompt on screen: back to the live screen.
    w.key(F3);
    let live = w.expect("rterm: prompt jump: forward=true ");
    assert!(live.ends_with("offset=0"), "{live}");
}

#[test]
fn copy_last_output_puts_its_text_on_the_clipboard() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !have_display() {
        return;
    }
    let mut w = Window::start(CONFIG, 0);
    w.feed(0, &osc_session(&[0, 1, 0]));
    w.drain();
    let owner = clipboard_owner();
    clipboard::set_text(owner, "before").expect("set the clipboard");
    w.key(F4);
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut text = None;
    while text.is_none() && Instant::now() < deadline {
        text = clipboard::get_text(std::ptr::null_mut())
            .ok()
            .flatten()
            .filter(|t| t != "before");
        std::thread::sleep(Duration::from_millis(50));
    }
    let Some(text) = text else {
        w.fail("the last output never reached the clipboard")
    };
    let want: Vec<String> = (0..12).map(|k| format!("out2-{k}")).collect();
    assert_eq!(text.trim_end(), want.join("\r\n"));
    // `select_last_output` selects the same lines (and scrolls to show them).
    w.key(F5);
    let range = w.expect("rterm: select last output: ");
    assert!(range.starts_with("Some(("), "{range}");
}

#[test]
fn the_scrollbar_shows_a_tick_per_finished_command_and_only_when_asked() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !have_display() {
        return;
    }
    // Three commands, the second one failed: three ticks, one of them red. The ticks only
    // exist while the scrollbar is up, which scrolling back brings.
    let mut w = Window::start(CONFIG, 0);
    w.feed(0, &osc_session(&[0, 1, 0]));
    w.drain();
    w.key(F2);
    assert_eq!(w.expect("rterm: scrollbar marks: "), "n=3 failed=1");
    drop(w);
    // `marks = false` leaves the rail alone.
    let off = format!("{CONFIG}[shell_integration]\nmarks = false\n");
    let mut w = Window::start(&off, 0);
    w.feed(0, &osc_session(&[0, 1, 0]));
    w.drain();
    w.key(F2);
    assert!(w.quiet("rterm: scrollbar marks: ", 2000), "{:?}", w.seen);
}

const ALERT_CONFIG: &str = "[window]\ncols = 80\nrows = 20\n[cursor]\nblink = false\n\
    [shell_integration]\nnotify_after_secs = 1\n";

/// A command of tab 2 that ran: `C`, `secs` seconds later `D;exit`.
fn run_in_tab_2(w: &Window, secs: f32, exit: i32) {
    w.feed(
        2,
        b"\x1b]133;A\x07$ \x1b]133;B\x07cmd\r\n\x1b]133;C\x07output\r\n",
    );
    std::thread::sleep(Duration::from_secs_f32(secs));
    w.feed(2, format!("\x1b]133;D;{exit}\x07").as_bytes());
}

#[test]
fn a_long_command_in_a_background_tab_lights_its_dot_and_flashes_only_out_of_focus() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !have_display() {
        return;
    }
    let mut w = Window::start(ALERT_CONFIG, 1);
    w.drain();
    // A focused window with the tab out of sight: the dot lights, red after a failure, and the
    // taskbar stays quiet.
    w.post(user32::WM_SETFOCUS, 0, 0);
    run_in_tab_2(&w, 1.3, 1);
    assert!(w.expect("rterm: tab alert: ").ends_with("failed=true"));
    assert!(w.quiet("rterm: flash", 700), "{:?}", w.seen);
    // A command under the limit says nothing.
    run_in_tab_2(&w, 0.0, 0);
    assert!(w.quiet("rterm: tab alert", 1000), "{:?}", w.seen);
    // Out of focus: the same long command also flashes the taskbar button, once.
    w.post(user32::WM_KILLFOCUS, 0, 0);
    run_in_tab_2(&w, 1.3, 0);
    assert_eq!(w.expect("rterm: flash "), "start");
    run_in_tab_2(&w, 1.3, 0);
    assert!(w.quiet("rterm: flash", 700), "{:?}", w.seen);
    // Back in front: the flash stops.
    w.post(user32::WM_SETFOCUS, 0, 0);
    assert_eq!(w.expect("rterm: flash "), "stop");
    // A desktop notification (OSC 9, OSC 777) counts too, however short the command was.
    w.post(user32::WM_KILLFOCUS, 0, 0);
    w.feed(2, b"\x1b]9;build finished\x07");
    assert_eq!(w.expect("rterm: flash "), "start");
    w.post(user32::WM_SETFOCUS, 0, 0);
    assert_eq!(w.expect("rterm: flash "), "stop");
    w.feed(2, b"\x1b]777;notify;Build;done\x07");
    assert!(w.expect("rterm: tab alert: ").starts_with("id="));
}

#[test]
fn alerts_can_be_turned_off() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !have_display() {
        return;
    }
    let off = format!("{ALERT_CONFIG}notify_after_secs = 0\n");
    let mut w = Window::start(&off, 1);
    w.drain();
    w.post(user32::WM_KILLFOCUS, 0, 0);
    run_in_tab_2(&w, 1.3, 1);
    assert!(w.quiet("rterm: tab alert", 1000), "{:?}", w.seen);
    assert!(w.quiet("rterm: flash", 100), "{:?}", w.seen);
}
