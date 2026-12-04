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

use rterm::core::chrome::ChromeMetrics;
use rterm::platform::clipboard;
use rterm::sys::{to_wide, user32};
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::Mutex;
use std::time::{Duration, Instant};
#[path = "support/rterm.rs"]
mod rsup;
use rsup::{set_clipboard, wait_window, Rterm};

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
    child: Rterm,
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
        let hwnd = wait_window(&child, 20);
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

    /// A mouse message at client `(x, y)` (`flags` are the `MK_` bits of its `wParam`).
    fn mouse(&self, msg: u32, flags: usize, (x, y): (i32, i32)) {
        let at = ((x as u16 as u32) | (y as u16 as u32) << 16) as i32 as isize;
        self.post(msg, flags, at);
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

#[test]
fn typing_at_a_prompt_lists_the_commands_already_used() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !have_display() {
        return;
    }
    const DOWN: usize = 0x28;
    const UP: usize = 0x26;
    const TAB: usize = 0x09;
    const ENTER: usize = 0x0D;
    const ESC: usize = 0x1B;
    let mut w = Window::start(CONFIG, 0);
    w.post(user32::WM_SETFOCUS, 0, 0);
    let prompt = "\x1b]133;A\x07$ \x1b]133;B\x07";
    let ran = |cmd: &str| format!("{prompt}{cmd}\r\n\x1b]133;C\x07ok\r\n\x1b]133;D;0\x07");
    // One command at a time, as a shell runs them.
    for cmd in ["git status", "cargo test", "git push"] {
        w.feed(0, ran(cmd).as_bytes());
    }
    w.feed(0, prompt.as_bytes());
    w.drain();
    // The most recent command that starts with the text is offered after the cursor, and the
    // list has both.
    w.feed(0, b"gi");
    assert_eq!(
        w.expect("rterm: suggest: "),
        "items=2 chosen=- ghost=t push"
    );
    w.key(DOWN);
    assert_eq!(
        w.expect("rterm: suggest: "),
        "items=2 chosen=0 ghost=t push"
    );
    w.key(DOWN);
    assert_eq!(
        w.expect("rterm: suggest: "),
        "items=2 chosen=1 ghost=t status"
    );
    w.key(UP);
    assert_eq!(
        w.expect("rterm: suggest: "),
        "items=2 chosen=0 ghost=t push"
    );
    w.key(DOWN);
    w.expect("rterm: suggest: ");
    // Tab types what is left of the chosen one.
    w.key(TAB);
    assert_eq!(
        w.expect("rterm: suggest take: "),
        "whole=false run=false text=t status"
    );
    // The shell echoes it: the command as typed is not suggested to itself.
    w.feed(0, b"t status");
    assert_eq!(w.expect("rterm: suggest: "), "items=0 chosen=- ghost=");
    // A command that only contains the text replaces the line, and Enter runs it.
    w.feed(0, b"\r\x1b[K$ test");
    assert_eq!(w.expect("rterm: suggest: "), "items=1 chosen=- ghost=");
    w.key(DOWN);
    assert_eq!(w.expect("rterm: suggest: "), "items=1 chosen=0 ghost=");
    w.key(ENTER);
    assert_eq!(
        w.expect("rterm: suggest take: "),
        "whole=true run=true text=cargo test"
    );
    // Esc closes the list until the text changes.
    w.key(ESC);
    assert_eq!(w.expect("rterm: suggest: "), "items=0 chosen=0 ghost=");
    w.feed(0, b"\r\x1b[K$ car");
    assert_eq!(
        w.expect("rterm: suggest: "),
        "items=1 chosen=- ghost=go test"
    );
    // Out of focus nothing is offered.
    w.post(user32::WM_KILLFOCUS, 0, 0);
    w.feed(0, b"g");
    assert_eq!(w.expect("rterm: suggest: "), "items=0 chosen=- ghost=");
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
    set_clipboard(owner, "before");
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
fn a_paste_of_several_lines_asks_first_and_one_line_does_not() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !have_display() {
        return;
    }
    const F6: usize = 0x75;
    let config = format!("{CONFIG}f6 = paste\n");
    let mut w = Window::start(&config, 0);
    w.drain();
    let owner = clipboard_owner();
    set_clipboard(owner, "echo one\r\necho two\r\n");
    w.key(F6);
    assert_eq!(w.expect("rterm: paste ask: "), "lines=2");
    // The question is the list: its line and the two lines of the text.
    let shown = w.expect_where("rterm: suggest: ", |l| l.starts_with("items=3"));
    assert!(shown.starts_with("items=3 chosen=0 ghost="), "{shown}");
    // Any other key is dropped; Esc gives up without sending anything.
    w.key(0x41);
    assert!(w.quiet("rterm: paste answer: ", 500), "{:?}", w.seen);
    w.key(0x1B);
    assert_eq!(w.expect("rterm: paste answer: "), "false bytes=0");
    // Enter pastes the two lines, without the line end after the last one.
    w.key(F6);
    w.expect("rterm: paste ask: ");
    w.key(0x0D);
    assert_eq!(w.expect("rterm: paste answer: "), "true bytes=17");
    // One line (its line end is dropped) is pasted without a question.
    set_clipboard(owner, "echo one\r\n");
    w.key(F6);
    assert!(w.quiet("rterm: paste ask: ", 1500), "{:?}", w.seen);
    // With the setting off nothing asks.
    drop(w);
    let off = format!("{config}[clipboard]\nsafe_paste = false\n");
    let mut w = Window::start(&off, 0);
    w.drain();
    set_clipboard(owner, "echo one\r\necho two\r\n");
    w.key(F6);
    assert!(w.quiet("rterm: paste ask: ", 1500), "{:?}", w.seen);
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

const MK_LBUTTON: usize = 1;
const MK_CONTROL: usize = 8;

const LINK_CONFIG: &str = "[window]\ncols = 80\nrows = 20\npadding = 8\n[cursor]\nblink = false\n\
    [shell_integration]\neditor = \"code -g {path}:{line}:{col}\"\n";

/// The pointer over the first cell of the first row, and over the empty right side of it.
fn first_cell() -> (i32, i32) {
    let m = ChromeMetrics::default().scaled(96);
    (
        m.padding as i32 + 6,
        m.strip_h as i32 + m.padding as i32 + 6,
    )
}

fn blank_spot() -> (i32, i32) {
    (first_cell().0 + 500, first_cell().1)
}

/// What a Ctrl hover and a Ctrl+click on the first cell of a screen that holds only `text` do:
/// the `rterm: link hover:` kind and what was opened (`None` if nothing).
fn probe(w: &mut Window, text: &str) -> (String, Option<String>) {
    w.feed(0, format!("\x1b[2J\x1b[H{text}").as_bytes());
    w.mouse(user32::WM_MOUSEMOVE, 0, blank_spot());
    w.drain();
    w.mouse(user32::WM_MOUSEMOVE, MK_CONTROL, first_cell());
    let hover = if w.quiet("rterm: link hover: ", 600) {
        "none".to_string()
    } else {
        w.seen.last().cloned().unwrap_or_default()
    };
    w.mouse(
        user32::WM_LBUTTONDOWN,
        MK_LBUTTON | MK_CONTROL,
        first_cell(),
    );
    w.mouse(user32::WM_LBUTTONUP, MK_CONTROL, first_cell());
    let opened = if w.quiet("rterm: open ", 600) {
        None
    } else {
        w.seen.last().cloned()
    };
    (hover.replace("rterm: link hover: ", ""), opened)
}

#[test]
fn ctrl_hover_and_ctrl_click_open_links_and_nothing_else() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !have_display() {
        return;
    }
    let mut w = Window::start(LINK_CONFIG, 0);
    w.drain();
    let url = "https://example.com/docs";
    let (hover, opened) = probe(&mut w, url);
    assert_eq!(hover, "url");
    assert_eq!(
        opened.as_deref(),
        Some("rterm: open url: https://example.com/docs ")
    );
    // The pointer is a hand over it and an arrow again away from it.
    assert!(w.seen.iter().any(|l| l == "rterm: link cursor: hand"));
    // `www.` gets a scheme.
    let (_, opened) = probe(&mut w, "www.example.com/x");
    assert_eq!(
        opened.as_deref(),
        Some("rterm: open url: https://www.example.com/x ")
    );
    // An OSC 8 hyperlink opens its target, not its text.
    let osc8 = "\x1b]8;;https://rust-lang.org/\x07Rust\x1b]8;;\x07";
    let (hover, opened) = probe(&mut w, osc8);
    assert_eq!(hover, "url");
    assert_eq!(
        opened.as_deref(),
        Some("rterm: open url: https://rust-lang.org/ ")
    );
    // A folder or file URL opens by its path when it exists; a program never does.
    let (hover, opened) = probe(&mut w, "file:///C:/windows/win.ini");
    assert_eq!(hover, "path");
    assert_eq!(
        opened.as_deref(),
        Some("rterm: open path: C:\\windows\\win.ini ")
    );
    assert_eq!(
        probe(&mut w, "file:///C:/windows/notepad.exe"),
        ("none".into(), None)
    );
    assert_eq!(
        probe(&mut w, "file:///C:/no/such/file.txt"),
        ("none".into(), None)
    );
    // Other schemes are text, from the screen and from OSC 8 alike.
    assert_eq!(probe(&mut w, "ssh://host/x"), ("none".into(), None));
    let evil = "\x1b]8;;javascript:alert(1)\x07Click\x1b]8;;\x07";
    assert_eq!(probe(&mut w, evil), ("none".into(), None));
    let evil = "\x1b]8;;file:///C:/windows/system32/cmd.exe\x07Run\x1b]8;;\x07";
    assert_eq!(probe(&mut w, evil), ("none".into(), None));
    // A source position opens the editor when one is set and the file exists.
    let (hover, opened) = probe(&mut w, "C:\\windows\\win.ini:3:5: note");
    assert_eq!(hover, "editor");
    assert_eq!(
        opened.as_deref(),
        Some("rterm: open editor: code -g C:\\windows\\win.ini:3:5")
    );
    assert_eq!(probe(&mut w, "C:\\no\\such.rs:3:5"), ("none".into(), None));
}

#[test]
fn without_ctrl_a_click_is_a_normal_click_and_the_editor_is_off_by_default() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !have_display() {
        return;
    }
    let mut w = Window::start(CONFIG, 0);
    w.drain();
    w.feed(0, b"\x1b[2J\x1b[Hhttps://example.com/docs");
    w.mouse(user32::WM_MOUSEMOVE, 0, first_cell());
    w.mouse(user32::WM_LBUTTONDOWN, MK_LBUTTON, first_cell());
    w.mouse(user32::WM_LBUTTONUP, 0, first_cell());
    assert!(w.quiet("rterm: link", 800), "{:?}", w.seen);
    assert!(w.quiet("rterm: open", 100), "{:?}", w.seen);
    // Ctrl opens it, but a source position is plain text without `[shell_integration] editor`.
    w.feed(0, b"\x1b[2J\x1b[HC:\\windows\\win.ini:3:5");
    w.mouse(user32::WM_MOUSEMOVE, MK_CONTROL, first_cell());
    assert!(w.quiet("rterm: link hover", 800), "{:?}", w.seen);
    // Letting go of Ctrl (a mouse message without it) takes the underline away.
    w.feed(0, b"\x1b[2J\x1b[Hhttps://example.com/docs");
    w.mouse(user32::WM_MOUSEMOVE, MK_CONTROL, first_cell());
    assert_eq!(w.expect("rterm: link hover: "), "url");
    w.mouse(user32::WM_MOUSEMOVE, 0, first_cell());
    assert_eq!(w.expect("rterm: link hover: "), "none");
}
