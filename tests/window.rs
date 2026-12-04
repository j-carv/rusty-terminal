//! End-to-end checks of the real window (Windows only; under Wine it needs a display, which
//! `scripts/verify.sh` provides with Xvfb).
//!
//! The debug build logs every `SetTimer`/`KillTimer` to stderr, which lets the test prove that
//! no timer outlives the focus: the blink timer starts when the window gets focus and is gone
//! once focus is lost, and nothing else ever arms a timer while the window sits idle.
#![cfg(windows)]

use rterm::sys::{to_wide, user32};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[path = "support/rterm.rs"]
mod rsup;
use rsup::{set_clipboard, wait_window, Rterm};

/// The tests find "the" window by class name, so they must not run at the same time.
static ONE_WINDOW_AT_A_TIME: Mutex<()> = Mutex::new(());

const EXE: &str = env!("CARGO_BIN_EXE_rterm");

#[test]
fn no_timer_runs_while_unfocused_and_idle() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if rterm::sys::is_wine() && std::env::var_os("DISPLAY").is_none() {
        eprintln!("NOTE: no DISPLAY under Wine; run through scripts/verify.sh (Xvfb). Skipped.");
        return;
    }
    // A child that stays alive for the whole test without needing stdin.
    let child = Command::new(EXE)
        .args(["--measure-ram", "2500", "--cmd", "ping.exe -n 61 127.0.0.1"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map(Rterm::new)
        .expect("spawn rterm");

    let hwnd = wait_window(&child, 15);
    // Let the window settle (it takes focus when shown), then take the focus away.
    std::thread::sleep(Duration::from_millis(700));
    // SAFETY: valid window handle; posting a plain message.
    unsafe { user32::PostMessageW(hwnd, user32::WM_KILLFOCUS, 0, 0) };

    let out = child.wait_with_output().expect("wait for rterm");
    let stderr = String::from_utf8_lossy(&out.stderr);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("working_set_kb="), "stdout: {stdout:?}");

    let events: Vec<&str> = stderr
        .lines()
        .filter(|l| l.contains("SetTimer") || l.contains("KillTimer"))
        .collect();
    // Focus gained: one blink timer. Focus lost: it is killed. Nothing arms another one.
    assert_eq!(
        events,
        ["rterm: SetTimer id=1 ms=530", "rterm: KillTimer id=1"],
        "stderr: {stderr}"
    );
}

/// `lParam` of a key message: repeat count 1 and the scancode (the router does not use it for
/// these keys).
fn key_lparam(scancode: u32, released: bool) -> isize {
    let mut bits = 1 | scancode << 16;
    if released {
        bits |= 3 << 30;
    }
    bits as i32 as isize
}

#[test]
fn keys_posted_to_the_window_are_handled_without_trouble() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if rterm::sys::is_wine() && std::env::var_os("DISPLAY").is_none() {
        eprintln!("NOTE: no DISPLAY under Wine; run through scripts/verify.sh (Xvfb). Skipped.");
        return;
    }
    let child = Command::new(EXE)
        .env_remove("RTERM_LATENCY_LOG")
        .args(["--measure-ram", "2500", "--cmd", "ping.exe -n 61 127.0.0.1"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map(Rterm::new)
        .expect("spawn rterm");
    let hwnd = wait_window(&child, 15);
    std::thread::sleep(Duration::from_millis(700));
    let post = |msg: u32, wparam: usize, lparam: isize| {
        // SAFETY: valid window handle; posting plain messages.
        unsafe { user32::PostMessageW(hwnd, msg, wparam, lparam) };
    };
    // Letters (translated into WM_CHAR), special keys, a lone Alt, a dead-key style release and
    // characters posted directly (a surrogate pair split in two messages) and IME messages.
    for (vk, scan) in [
        (0x41, 0x1E),
        (0x74, 0x3F),
        (0x25, 0x4B),
        (0x08, 0x0E),
        (0x0D, 0x1C),
    ] {
        post(user32::WM_KEYDOWN, vk, key_lparam(scan, false));
        post(user32::WM_KEYUP, vk, key_lparam(scan, true));
    }
    post(user32::WM_SYSKEYDOWN, 0x12, key_lparam(0x38, false));
    post(user32::WM_SYSKEYUP, 0x12, key_lparam(0x38, true));
    for unit in [0x00E9, 0xD83D, 0xDE00, 0x0D] {
        post(user32::WM_CHAR, unit, key_lparam(0, false));
    }
    // An IME session without a real IME: no input context, so nothing to read, and the
    // messages must still go through the window procedure quietly.
    post(user32::WM_IME_STARTCOMPOSITION, 0, 0);
    post(user32::WM_IME_COMPOSITION, 0x3042, 0x0008);
    post(user32::WM_IME_COMPOSITION, 0x3042, 0x0800);
    post(user32::WM_IME_CHAR, 0x3042, 1);
    post(user32::WM_IME_ENDCOMPOSITION, 0, 0);

    let out = child.wait_with_output().expect("wait for rterm");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("working_set_kb="), "stdout: {stdout:?}");
    assert!(out.status.success(), "status: {:?}", out.status);
    // The log is opt-in.
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!stderr.contains("latency"), "stderr: {stderr}");
}

#[test]
fn latency_log_reports_the_echo_of_a_key_when_asked() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if rterm::sys::is_wine() && std::env::var_os("DISPLAY").is_none() {
        eprintln!("NOTE: no DISPLAY under Wine; run through scripts/verify.sh (Xvfb). Skipped.");
        return;
    }
    // `>CON` makes the child write to its console even under Wine (see BLOCKED.md); ping prints
    // a line a second, which is the "next PTY output" after the key.
    let child = Command::new(EXE)
        .env("RTERM_LATENCY_LOG", "1")
        .args([
            "--measure-ram",
            "4000",
            "--cmd",
            "cmd.exe /c ping.exe -n 8 127.0.0.1 >CON",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map(Rterm::new)
        .expect("spawn rterm");
    let hwnd = wait_window(&child, 15);
    std::thread::sleep(Duration::from_millis(700));
    // SAFETY: valid window handle; posting plain messages.
    unsafe {
        user32::PostMessageW(hwnd, user32::WM_KEYDOWN, 0x41, key_lparam(0x1E, false));
        user32::PostMessageW(hwnd, user32::WM_KEYUP, 0x41, key_lparam(0x1E, true));
    }
    let out = child.wait_with_output().expect("wait for rterm");
    let stderr = String::from_utf8_lossy(&out.stderr);
    let micros: Vec<u64> = stderr
        .lines()
        .filter_map(|l| l.strip_prefix("rterm: latency key-to-pixel "))
        .filter_map(|l| l.strip_suffix(" us")?.parse().ok())
        .collect();
    assert_eq!(
        micros.len(),
        1,
        "one key, one measurement; stderr: {stderr}"
    );
    // From the key to the next output (about a second away) and its paint.
    assert!(micros[0] < 3_000_000, "implausible latency: {micros:?}");
}

/// The input log lines (`rterm: input HH HH`) of a run, as text with `ESC` shown as `^[`.
fn logged_input(stderr: &str) -> Vec<String> {
    stderr
        .lines()
        .filter_map(|l| l.strip_prefix("rterm: input "))
        .map(|hex| {
            let bytes: Vec<u8> = hex
                .split_whitespace()
                .map(|b| u8::from_str_radix(b, 16).unwrap())
                .collect();
            String::from_utf8_lossy(&bytes).replace('\x1b', "^[")
        })
        .collect()
}

#[test]
fn mode_9001_reports_key_events_and_turning_it_off_restores_the_plain_bytes() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if rterm::sys::is_wine() && std::env::var_os("DISPLAY").is_none() {
        eprintln!("NOTE: no DISPLAY under Wine; run through scripts/verify.sh (Xvfb). Skipped.");
        return;
    }
    let child = Command::new(EXE)
        .env_remove("RTERM_LATENCY_LOG")
        .env("RTERM_FEED", "1")
        .env("RTERM_INPUT_LOG", "1")
        .args(["--measure-ram", "3500", "--cmd", "ping.exe -n 61 127.0.0.1"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map(Rterm::new)
        .expect("spawn rterm");
    let hwnd = wait_window(&child, 15);
    std::thread::sleep(Duration::from_millis(700));
    let feed = |bytes: &[u8]| {
        let data = user32::CopyDataStruct {
            data: 0,
            len: bytes.len() as u32,
            ptr: bytes.as_ptr().cast(),
        };
        // SAFETY: valid window handle; the message is synchronous, so `data` and `bytes` outlive
        // the call.
        unsafe { user32::SendMessageW(hwnd, user32::WM_COPYDATA, 0, &data as *const _ as isize) };
    };
    let key = |vk: usize, scan: u32, extended: bool| {
        let ext = if extended { 1 << 24 } else { 0 };
        post(hwnd, user32::WM_KEYDOWN, vk, key_lparam(scan, false) | ext);
        post(hwnd, user32::WM_KEYUP, vk, key_lparam(scan, true) | ext);
        std::thread::sleep(Duration::from_millis(100));
    };
    // Plain bytes first, then key events (Left is an enhanced key), then plain bytes again.
    key(0x41, 0x1E, false);
    feed(b"\x1b[?9001h");
    key(0x41, 0x1E, false);
    key(0x25, 0x4B, true);
    post(hwnd, user32::WM_CHAR, 0x00E9, key_lparam(0, false));
    post(hwnd, user32::WM_CHAR, 0xD83D, key_lparam(0, false));
    post(hwnd, user32::WM_CHAR, 0xDE00, key_lparam(0, false));
    std::thread::sleep(Duration::from_millis(200));
    feed(b"\x1b[?9001l");
    key(0x41, 0x1E, false);

    let out = child.wait_with_output().expect("wait for rterm");
    let stderr = String::from_utf8_lossy(&out.stderr);
    // The lock-key bits (0xE0) depend on the keyboard state of the machine.
    let masked: Vec<String> = logged_input(&stderr)
        .iter()
        .map(|l| {
            let mut fields: Vec<String> = Vec::new();
            for seq in l.split("^[[").skip(1) {
                let mut f: Vec<u32> = seq
                    .trim_end_matches('_')
                    .split(';')
                    .map(|n| n.parse().unwrap_or(0))
                    .collect();
                if f.len() == 6 {
                    f[4] &= !0xE0;
                }
                fields.push(f.iter().map(u32::to_string).collect::<Vec<_>>().join(";"));
            }
            if fields.is_empty() {
                l.clone()
            } else {
                fields.join(" | ")
            }
        })
        .collect();
    assert_eq!(
        masked,
        [
            "a",
            "65;30;97;1;0;1",
            "65;30;97;0;0;1",
            "37;75;0;1;256;1",
            "37;75;0;0;256;1",
            "0;0;233;1;0;1 | 0;0;233;0;0;1",
            "0;0;55357;1;0;1 | 0;0;55357;0;0;1 | 0;0;56832;1;0;1 | 0;0;56832;0;0;1",
            "a",
        ],
        "stderr: {stderr}"
    );
}

// ------------------------------------------------------------------------------- mouse ---

/// `lParam` of a mouse message: client x in the low word, y in the high word (signed).
fn mouse_lparam(x: i32, y: i32) -> isize {
    ((x as u16 as u32) | (y as u16 as u32) << 16) as i32 as isize
}

/// Starts a window that stays up for `ms` and waits for it to appear and settle. The right
/// button copies or pastes here (`COPY_OR_PASTE`): the tests of this file click with it and read
/// the clipboard, and a menu would hold them. The menu has its own test.
fn start_window(ms: &str, cmd: &str) -> (Rterm, user32::Hwnd) {
    start_window_in(COPY_OR_PASTE, ms, cmd)
}

/// `[mouse] right_click` as it was before the context menu became the default.
const COPY_OR_PASTE: &str = "[mouse]\nright_click = copy_or_paste\n";

/// [`start_window`] with `config` as the config file.
fn start_window_in(config: &str, ms: &str, cmd: &str) -> (Rterm, user32::Hwnd) {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("rterm-window-{}-{n}.conf", std::process::id()));
    std::fs::write(&path, config).expect("write the config");
    let child = Command::new(EXE)
        .env_remove("RTERM_LATENCY_LOG")
        .arg("--config")
        .arg(&path)
        .args(["--measure-ram", ms, "--cmd", cmd])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map(Rterm::new)
        .expect("spawn rterm");
    let hwnd = wait_window(&child, 15);
    std::thread::sleep(Duration::from_millis(700));
    (child, hwnd)
}

/// A child that waits two seconds and then runs `body` once a second for a minute. Under
/// Wine, `>CON` and `<CON` fail while the pseudo console is still starting ("Invalid function.")
/// and the failure ends the whole command, so the child must not touch CON right away; the
/// repetition keeps the child (and its window) alive and lets a test miss a round.
fn repeating(body: &str) -> String {
    format!("cmd.exe /v:on /c \"ping.exe -n 3 127.0.0.1 >nul & for /l %i in (1,1,60) do ({body} & ping.exe -n 2 127.0.0.1 >nul)\"")
}

fn post(hwnd: user32::Hwnd, msg: u32, wparam: usize, lparam: isize) {
    // SAFETY: valid window handle; posting plain messages.
    unsafe { user32::PostMessageW(hwnd, msg, wparam, lparam) };
}

#[test]
fn mouse_messages_posted_to_the_window_are_handled_without_trouble() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if rterm::sys::is_wine() && std::env::var_os("DISPLAY").is_none() {
        eprintln!("NOTE: no DISPLAY under Wine; run through scripts/verify.sh (Xvfb). Skipped.");
        return;
    }
    let (child, hwnd) = start_window("2500", "ping.exe -n 61 127.0.0.1");
    let at = mouse_lparam(30, 30);
    let wheel = |delta: i16| (delta as u16 as usize) << 16;
    for (down, up) in [
        (user32::WM_LBUTTONDOWN, user32::WM_LBUTTONUP),
        (user32::WM_MBUTTONDOWN, user32::WM_MBUTTONUP),
        (user32::WM_RBUTTONDOWN, user32::WM_RBUTTONUP),
    ] {
        post(hwnd, user32::WM_MOUSEMOVE, 0, at);
        post(hwnd, down, 1, at);
        post(hwnd, user32::WM_MOUSEMOVE, 1, mouse_lparam(200, 90));
        post(hwnd, up, 0, mouse_lparam(200, 90));
    }
    // The pointer outside the window (negative and huge coordinates) while dragging.
    post(hwnd, user32::WM_LBUTTONDOWN, 1, at);
    post(hwnd, user32::WM_MOUSEMOVE, 1, mouse_lparam(-40, -40));
    post(hwnd, user32::WM_MOUSEMOVE, 1, mouse_lparam(30000, 30000));
    post(hwnd, user32::WM_LBUTTONUP, 0, mouse_lparam(-5, 30000));
    // Wheels (screen coordinates in lParam), whole notches and fractions.
    for delta in [120, -120, 15, 15, -240, 1] {
        post(hwnd, user32::WM_MOUSEWHEEL, wheel(delta), at);
        post(hwnd, user32::WM_MOUSEHWHEEL, wheel(delta), at);
    }
    // Losing the capture or a modal loop in the middle of a drag.
    post(hwnd, user32::WM_LBUTTONDOWN, 1, at);
    post(hwnd, user32::WM_CAPTURECHANGED, 0, 0);
    post(hwnd, user32::WM_LBUTTONDOWN, 1, at);
    post(hwnd, user32::WM_CANCELMODE, 0, 0);

    let out = child.wait_with_output().expect("wait for rterm");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("working_set_kb="), "stdout: {stdout:?}");
    assert!(out.status.success(), "status: {:?}", out.status);
}

#[test]
fn selection_drag_outside_scrolls_on_a_timer_that_lives_only_during_the_drag() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if rterm::sys::is_wine() && std::env::var_os("DISPLAY").is_none() {
        eprintln!("NOTE: no DISPLAY under Wine; run through scripts/verify.sh (Xvfb). Skipped.");
        return;
    }
    let (child, hwnd) = start_window("3500", "ping.exe -n 61 127.0.0.1");
    let inside = mouse_lparam(60, 40);
    // A plain selection inside the window arms nothing.
    post(hwnd, user32::WM_LBUTTONDOWN, 1, inside);
    post(hwnd, user32::WM_MOUSEMOVE, 1, mouse_lparam(200, 60));
    post(hwnd, user32::WM_LBUTTONUP, 0, mouse_lparam(200, 60));
    // Dragging above the window arms the scroll timer; coming back, or releasing, kills it.
    post(hwnd, user32::WM_LBUTTONDOWN, 1, inside);
    post(hwnd, user32::WM_MOUSEMOVE, 1, mouse_lparam(60, -50));
    std::thread::sleep(Duration::from_millis(300));
    post(hwnd, user32::WM_MOUSEMOVE, 1, mouse_lparam(60, 60));
    post(hwnd, user32::WM_MOUSEMOVE, 1, mouse_lparam(60, 5000));
    std::thread::sleep(Duration::from_millis(200));
    post(hwnd, user32::WM_LBUTTONUP, 0, mouse_lparam(60, 5000));
    // Double and triple click, Shift+click, then a drag cut short by the capture being lost.
    for (wparam, count) in [(0, 3), (4, 1)] {
        for _ in 0..count {
            post(hwnd, user32::WM_LBUTTONDOWN, wparam | 1, inside);
            post(hwnd, user32::WM_LBUTTONUP, wparam, inside);
        }
    }
    post(hwnd, user32::WM_LBUTTONDOWN, 1, inside);
    post(hwnd, user32::WM_MOUSEMOVE, 1, mouse_lparam(60, -50));
    post(hwnd, user32::WM_CAPTURECHANGED, 0, 0);

    let out = child.wait_with_output().expect("wait for rterm");
    let stderr = String::from_utf8_lossy(&out.stderr);
    let scroll_timer: Vec<&str> = stderr
        .lines()
        .filter(|l| l.ends_with("id=3") || l.contains("SetTimer id=3 "))
        .collect();
    assert!(out.status.success(), "status: {:?}", out.status);
    // Every arm is matched by a kill, in order, and there was at least one of each.
    assert!(!scroll_timer.is_empty(), "stderr: {stderr}");
    for pair in scroll_timer.chunks(2) {
        assert!(pair[0].contains("SetTimer"), "stderr: {stderr}");
        assert_eq!(
            pair.get(1),
            Some(&"rterm: KillTimer id=3"),
            "stderr: {stderr}"
        );
    }
}

// ----------------------------------------------------------------------------- clipboard ---

use rterm::platform::clipboard;

fn clipboard_text() -> Option<String> {
    clipboard::get_text(std::ptr::null_mut()).ok().flatten()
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
    assert!(
        !hwnd.is_null(),
        "could not create the clipboard owner window"
    );
    hwnd
}

/// `clicks` presses and releases of the left button at client `(x, y)`.
fn click_left(hwnd: user32::Hwnd, x: i32, y: i32, clicks: usize) {
    for _ in 0..clicks {
        post(hwnd, user32::WM_LBUTTONDOWN, 1, mouse_lparam(x, y));
        post(hwnd, user32::WM_LBUTTONUP, 0, mouse_lparam(x, y));
    }
}

fn right_click(hwnd: user32::Hwnd, x: i32, y: i32) {
    post(hwnd, user32::WM_RBUTTONDOWN, 2, mouse_lparam(x, y));
    post(hwnd, user32::WM_RBUTTONUP, 0, mouse_lparam(x, y));
}

/// Selects with `clicks` clicks at the pointer positions of a vertical sweep over the first
/// rows (their height depends on the font), copies with a right click and returns the first
/// clipboard text for which `accept` holds. The clipboard is emptied first, so a right click
/// that finds nothing selected pastes nothing.
fn copy_by_sweeping(
    hwnd: user32::Hwnd,
    owner: user32::Hwnd,
    x: i32,
    clicks: usize,
    accept: impl Fn(&str) -> bool,
) -> Option<String> {
    sweep_copy(hwnd, owner, (x, clicks), Duration::from_secs(20), accept)
}

/// [`copy_by_sweeping`] with a time budget; `(x, clicks)` is where and how often to click.
fn sweep_copy(
    hwnd: user32::Hwnd,
    owner: user32::Hwnd,
    (x, clicks): (i32, usize),
    budget: Duration,
    accept: impl Fn(&str) -> bool,
) -> Option<String> {
    // Past the double-click time, so the clicks below start a new series.
    std::thread::sleep(Duration::from_millis(700));
    let deadline = Instant::now() + budget;
    while Instant::now() < deadline {
        // Below the tab strip (32 px at 96 DPI): a right click on a tab opens the tab's menu.
        for y in (36..110).step_by(6) {
            set_clipboard(owner, "");
            click_left(hwnd, x, y, clicks);
            right_click(hwnd, x, y);
            let until = Instant::now() + Duration::from_millis(250);
            while Instant::now() < until {
                if let Some(text) = clipboard_text().filter(|t| accept(t)) {
                    return Some(text);
                }
                std::thread::sleep(Duration::from_millis(25));
            }
        }
    }
    None
}

/// Ends a test that cannot go on: kills the window and fails with what it logged.
fn give_up(mut child: Rterm, what: &str) -> ! {
    let _ = child.kill();
    let out = child.wait_with_output().expect("wait for rterm");
    panic!("{what}; stderr: {}", String::from_utf8_lossy(&out.stderr));
}

/// The child prints a marker line and stays alive; `>CON` writes to the console even under
/// Wine (see BLOCKED.md).
const MARKER_BODY: &str = "echo MARKERWORD tail>CON";

#[test]
fn double_click_selects_a_word_and_right_click_copies_it() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if rterm::sys::is_wine() && std::env::var_os("DISPLAY").is_none() {
        eprintln!("NOTE: no DISPLAY under Wine; run through scripts/verify.sh (Xvfb). Skipped.");
        return;
    }
    let owner = clipboard_owner();
    let (child, hwnd) = start_window("40000", &repeating(MARKER_BODY));
    // Column 1 of the marker row: the word, without the blank or the rest of the line.
    let Some(word) = copy_by_sweeping(hwnd, owner, 14, 2, |t| t.contains("MARKERWORD")) else {
        give_up(child, "double click never reached the clipboard");
    };
    assert_eq!(word, "MARKERWORD");
    // Triple click: the whole line.
    let Some(line) = copy_by_sweeping(hwnd, owner, 14, 3, |t| t.contains("MARKERWORD")) else {
        give_up(child, "triple click never reached the clipboard");
    };
    assert_eq!(line, "MARKERWORD tail");
    // SAFETY: valid window handles; closing both ends the child with the window.
    unsafe {
        user32::DestroyWindow(owner);
        user32::PostMessageW(hwnd, user32::WM_CLOSE, 0, 0);
    }
    let out = child.wait_with_output().expect("wait for rterm");
    assert!(out.status.success(), "status: {:?}", out.status);
}

#[test]
fn dragging_selects_text_and_ctrl_shift_c_style_copy_reads_back_through_the_clipboard() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if rterm::sys::is_wine() && std::env::var_os("DISPLAY").is_none() {
        eprintln!("NOTE: no DISPLAY under Wine; run through scripts/verify.sh (Xvfb). Skipped.");
        return;
    }
    let owner = clipboard_owner();
    let (child, hwnd) = start_window("40000", &repeating(MARKER_BODY));
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut copied = None;
    'sweep: while Instant::now() < deadline {
        // Below the tab strip (32 px at 96 DPI): a right click on a tab opens the tab's menu.
        for y in (36..110).step_by(6) {
            set_clipboard(owner, "");
            // Press at the first cell of the row, drag across 12 cells, release, copy.
            post(hwnd, user32::WM_LBUTTONDOWN, 1, mouse_lparam(5, y));
            post(hwnd, user32::WM_MOUSEMOVE, 1, mouse_lparam(60, y));
            post(hwnd, user32::WM_MOUSEMOVE, 1, mouse_lparam(110, y));
            post(hwnd, user32::WM_LBUTTONUP, 0, mouse_lparam(110, y));
            right_click(hwnd, 110, y);
            let until = Instant::now() + Duration::from_millis(250);
            while Instant::now() < until {
                if let Some(t) = clipboard_text().filter(|t| t.contains("MARKER")) {
                    copied = Some(t);
                    break 'sweep;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
        }
    }
    let Some(text) = copied else {
        give_up(child, "the dragged selection never reached the clipboard");
    };
    // Cells 0 to about 12 of "MARKERWORD tail": the start of the line, on a single line.
    assert!(text.starts_with("MARKERWORD"), "copied: {text:?}");
    assert!(
        !text.contains('\r') && !text.contains('\n'),
        "copied: {text:?}"
    );
    // SAFETY: valid window handles.
    unsafe {
        user32::DestroyWindow(owner);
        user32::PostMessageW(hwnd, user32::WM_CLOSE, 0, 0);
    }
    let out = child.wait_with_output().expect("wait for rterm");
    assert!(out.status.success(), "status: {:?}", out.status);
}

/// The default right click: the context menu. A double click selects the marker word, the right
/// button opens the menu, and Down and Enter pick its first entry (Copy), which puts the word in
/// the clipboard. Rows where the double click selected nothing have Copy greyed: Enter does
/// nothing there and Escape closes the menu.
#[test]
fn right_click_opens_the_context_menu_and_its_copy_entry_copies_the_selection() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if rterm::sys::is_wine() && std::env::var_os("DISPLAY").is_none() {
        eprintln!("NOTE: no DISPLAY under Wine; run through scripts/verify.sh (Xvfb). Skipped.");
        return;
    }
    const VK_ESCAPE: usize = 0x1B;
    const VK_RETURN: usize = 0x0D;
    const VK_DOWN: usize = 0x28;
    let key = |hwnd, vk: usize, scancode: u32| {
        post(hwnd, user32::WM_KEYDOWN, vk, key_lparam(scancode, false));
        post(hwnd, user32::WM_KEYUP, vk, key_lparam(scancode, true));
        std::thread::sleep(Duration::from_millis(60));
    };
    let owner = clipboard_owner();
    let (child, hwnd) = start_window_in("", "40000", &repeating(MARKER_BODY));
    std::thread::sleep(Duration::from_millis(700));
    let deadline = Instant::now() + Duration::from_secs(25);
    let mut copied = None;
    'sweep: while Instant::now() < deadline {
        // Below the tab strip (32 px at 96 DPI): a right click on a tab opens the tab's menu.
        for y in (36..110).step_by(6) {
            set_clipboard(owner, "");
            click_left(hwnd, 14, y, 2);
            right_click(hwnd, 14, y);
            // The menu is up once the window has taken the button's release.
            std::thread::sleep(Duration::from_millis(250));
            key(hwnd, VK_DOWN, 0x50);
            key(hwnd, VK_RETURN, 0x1C);
            key(hwnd, VK_ESCAPE, 0x01);
            let until = Instant::now() + Duration::from_millis(250);
            while Instant::now() < until {
                if let Some(text) = clipboard_text().filter(|t| t.contains("MARKERWORD")) {
                    copied = Some(text);
                    break 'sweep;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            // Past the double-click time, so the next clicks start a new series.
            std::thread::sleep(Duration::from_millis(450));
        }
    }
    let Some(word) = copied else {
        give_up(child, "the menu's Copy never reached the clipboard");
    };
    assert_eq!(word, "MARKERWORD");
    // SAFETY: valid window handles.
    unsafe {
        user32::DestroyWindow(owner);
        user32::PostMessageW(hwnd, user32::WM_CLOSE, 0, 0);
    }
    let out = child.wait_with_output().expect("wait for rterm");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "status: {:?}", out.status);
    assert!(
        stderr.contains("rterm: context menu at "),
        "stderr: {stderr}"
    );
}

/// Reads one line from the console, then prints it behind a prefix and stays alive.
const ECHO_CMD: &str =
    "cmd.exe /v:on /c \"ping.exe -n 3 127.0.0.1 >nul & for /l %i in (1,1,60) do (set LINE=& set /p LINE=<CON & if defined LINE (echo GOT:!LINE!>CON) else (ping.exe -n 2 127.0.0.1 >nul))\"";

#[test]
fn right_click_pastes_the_clipboard_into_the_child() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if rterm::sys::is_wine() && std::env::var_os("DISPLAY").is_none() {
        eprintln!("NOTE: no DISPLAY under Wine; run through scripts/verify.sh (Xvfb). Skipped.");
        return;
    }
    let owner = clipboard_owner();
    let (child, hwnd) = start_window("40000", ECHO_CMD);
    let deadline = Instant::now() + Duration::from_secs(25);
    let mut echoed = None;
    while echoed.is_none() && Instant::now() < deadline {
        // The line end after the last line is not pasted (safe paste, `core::paste`): the
        // line waits for the Enter pressed after it.
        set_clipboard(owner, "PASTED123\r\n");
        // A click without a drag leaves nothing selected, so the right click pastes.
        click_left(hwnd, 400, 400, 1);
        right_click(hwnd, 400, 400);
        std::thread::sleep(Duration::from_millis(600));
        post(hwnd, user32::WM_KEYDOWN, 0x0D, key_lparam(0x1C, false));
        post(hwnd, user32::WM_KEYUP, 0x0D, key_lparam(0x1C, true));
        std::thread::sleep(Duration::from_millis(300));
        let budget = Duration::from_secs(3);
        echoed = sweep_copy(hwnd, owner, (14, 3), budget, |t| t.contains("GOT:"));
    }
    let Some(text) = echoed else {
        give_up(child, "the pasted line never came back from the child");
    };
    assert_eq!(text, "GOT:PASTED123");
    // SAFETY: valid window handles.
    unsafe {
        user32::DestroyWindow(owner);
        user32::PostMessageW(hwnd, user32::WM_CLOSE, 0, 0);
    }
    let out = child.wait_with_output().expect("wait for rterm");
    assert!(out.status.success(), "status: {:?}", out.status);
}

#[test]
fn osc_52_from_the_program_sets_the_clipboard() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if rterm::sys::is_wine() && std::env::var_os("DISPLAY").is_none() {
        eprintln!("NOTE: no DISPLAY under Wine; run through scripts/verify.sh (Xvfb). Skipped.");
        return;
    }
    let owner = clipboard_owner();
    set_clipboard(owner, "before");
    // The child prints an OSC 52 sequence ("osc52-ok" in base64, ended by BEL) to its console.
    let cmd = repeating("echo \x1b]52;c;b3NjNTItb2s=\x07>CON");
    let (child, hwnd) = start_window("30000", &cmd);
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut seen = None;
    while seen.is_none() && Instant::now() < deadline {
        seen = clipboard_text().filter(|t| t != "before");
        std::thread::sleep(Duration::from_millis(50));
    }
    let Some(text) = seen else {
        give_up(child, "the OSC 52 request never reached the clipboard");
    };
    assert_eq!(text, "osc52-ok");
    // SAFETY: valid window handles.
    unsafe {
        user32::DestroyWindow(owner);
        user32::PostMessageW(hwnd, user32::WM_CLOSE, 0, 0);
    }
    let out = child.wait_with_output().expect("wait for rterm");
    assert!(out.status.success(), "status: {:?}", out.status);
}

#[test]
fn resizing_with_long_scrollback_rewraps_it_on_a_short_timer_that_then_goes_away() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if rterm::sys::is_wine() && std::env::var_os("DISPLAY").is_none() {
        eprintln!("NOTE: no DISPLAY under Wine; run through scripts/verify.sh (Xvfb). Skipped.");
        return;
    }
    // More lines than a resize rewraps at once (2048 rows), so some are left for the timer.
    let file = std::env::temp_dir().join("rterm-reflow-test.txt");
    let text: String = (0..6000)
        .map(|i| format!("reflow test line {i}\n"))
        .collect();
    std::fs::write(&file, text).expect("write the scrollback source");
    let cmd = repeating(&format!("type {} >CON", file.display()));
    let (child, hwnd) = start_window("10000", &cmd);
    std::thread::sleep(Duration::from_millis(3000));
    let mut rect = user32::Rect::default();
    // SAFETY: valid window handle and a live RECT.
    unsafe { user32::GetWindowRect(hwnd, &mut rect) };
    for extra in [120, 40, 200, 0] {
        // SAFETY: valid window handle; the call only moves and sizes the window.
        unsafe {
            user32::SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                0,
                0,
                rect.width() + extra,
                rect.height(),
                user32::SWP_NOZORDER | user32::SWP_NOACTIVATE | user32::SWP_NOMOVE,
            )
        };
        std::thread::sleep(Duration::from_millis(250));
    }
    std::thread::sleep(Duration::from_millis(1500));
    let out = child.wait_with_output().expect("wait for rterm");
    let stderr = String::from_utf8_lossy(&out.stderr);
    let _ = std::fs::remove_file(&file);
    let reflow: Vec<&str> = stderr
        .lines()
        .filter(|l| l.ends_with("id=4") || l.contains("SetTimer id=4 "))
        .collect();
    assert!(out.status.success(), "status: {:?}", out.status);
    // Slices were scheduled, each as a 16 ms one-shot that was killed when it fired, and
    // none is left armed at the end.
    assert!(!reflow.is_empty(), "no reflow timer; stderr: {stderr}");
    for pair in reflow.chunks(2) {
        assert_eq!(pair[0], "rterm: SetTimer id=4 ms=16", "stderr: {stderr}");
        assert_eq!(
            pair.get(1),
            Some(&"rterm: KillTimer id=4"),
            "stderr: {stderr}"
        );
    }
}

#[test]
fn focus_changes_with_focus_reporting_on_are_handled_without_trouble() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if rterm::sys::is_wine() && std::env::var_os("DISPLAY").is_none() {
        eprintln!("NOTE: no DISPLAY under Wine; run through scripts/verify.sh (Xvfb). Skipped.");
        return;
    }
    // The child turns on focus reporting (mode 1004): each focus change then writes CSI I / CSI O
    // to it (the bytes themselves are covered by the encoder's tests; a console program cannot
    // read them back, because the console turns them into focus events).
    let cmd = repeating("echo \x1b[?1004h>CON");
    let (child, hwnd) = start_window("3500", &cmd);
    for _ in 0..3 {
        post(hwnd, user32::WM_KILLFOCUS, 0, 0);
        post(hwnd, user32::WM_SETFOCUS, 0, 0);
    }
    post(hwnd, user32::WM_KILLFOCUS, 0, 0);
    let out = child.wait_with_output().expect("wait for rterm");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "status: {:?}", out.status);
    // The blink timer follows the focus: every arm is matched by a kill and the last event is a kill.
    let blink: Vec<&str> = stderr
        .lines()
        .filter(|l| l.contains("Timer id=1"))
        .collect();
    assert_eq!(
        blink.last(),
        Some(&"rterm: KillTimer id=1"),
        "stderr: {stderr}"
    );
}

// ------------------------------------------------------------------------------- chrome ---

/// `WM_NCHITTEST` answer for the client position `(x, y)`.
fn hit_at(hwnd: user32::Hwnd, x: i32, y: i32) -> isize {
    let mut pt = user32::Point { x, y };
    // SAFETY: valid window handle and a live POINT.
    unsafe { user32::ClientToScreen(hwnd, &mut pt) };
    // SAFETY: valid window handle; the message carries only integers.
    unsafe { user32::SendMessageW(hwnd, user32::WM_NCHITTEST, 0, mouse_lparam(pt.x, pt.y)) }
}

#[test]
fn the_custom_frame_answers_hit_tests_for_edges_strip_and_caption_buttons() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if rterm::sys::is_wine() && std::env::var_os("DISPLAY").is_none() {
        eprintln!("NOTE: no DISPLAY under Wine; run through scripts/verify.sh (Xvfb). Skipped.");
        return;
    }
    let (child, hwnd) = start_window("2500", "ping.exe -n 61 127.0.0.1");
    let mut client = user32::Rect::default();
    // SAFETY: valid window handle and a live RECT.
    unsafe { user32::GetClientRect(hwnd, &mut client) };
    let (w, h) = (client.width(), client.height());
    // The whole window is client area (no system caption or frame).
    let mut window = user32::Rect::default();
    // SAFETY: valid window handle and a live RECT.
    unsafe { user32::GetWindowRect(hwnd, &mut window) };
    assert_eq!((window.width(), window.height()), (w, h));
    // 96 DPI metrics (the default under Wine): caption buttons are 46 x 32 px at the right.
    assert_eq!(hit_at(hwnd, w - 23, 16), user32::HTCLIENT, "close button");
    assert_eq!(hit_at(hwnd, w - 69, 16), user32::HTMAXBUTTON, "maximize");
    assert_eq!(hit_at(hwnd, w - 115, 16), user32::HTCLIENT, "minimize");
    assert_eq!(
        hit_at(hwnd, w - 23, 1),
        user32::HTCLIENT,
        "top row of close"
    );
    assert_eq!(hit_at(hwnd, w / 2, 16), user32::HTCAPTION, "drag area");
    assert_eq!(hit_at(hwnd, 100, 16), user32::HTCAPTION, "the only tab");
    assert_eq!(hit_at(hwnd, w / 2, 1), user32::HTTOP);
    assert_eq!(hit_at(hwnd, w / 2, 200), user32::HTCLIENT, "body");
    assert_eq!(hit_at(hwnd, 2, 200), user32::HTLEFT);
    assert_eq!(hit_at(hwnd, w - 2, 200), user32::HTRIGHT);
    assert_eq!(hit_at(hwnd, w / 2, h - 2), user32::HTBOTTOM);
    assert_eq!(hit_at(hwnd, w - 2, h - 2), user32::HTBOTTOMRIGHT);
    assert_eq!(hit_at(hwnd, 2, h - 2), user32::HTBOTTOMLEFT);
    // Hover, press and release on the caption buttons, posted as the system would deliver
    // them, then leave notifications: nothing may break (and the hover needs no timer).
    post(hwnd, user32::WM_MOUSEMOVE, 0, mouse_lparam(w - 23, 16));
    post(hwnd, user32::WM_LBUTTONDOWN, 1, mouse_lparam(w - 23, 16));
    post(hwnd, user32::WM_MOUSEMOVE, 1, mouse_lparam(w / 2, 100));
    post(hwnd, user32::WM_LBUTTONUP, 0, mouse_lparam(w / 2, 100));
    post(
        hwnd,
        user32::WM_NCMOUSEMOVE,
        user32::HTMAXBUTTON as usize,
        0,
    );
    post(hwnd, user32::WM_NCMOUSELEAVE, 0, 0);
    post(hwnd, user32::WM_MOUSELEAVE, 0, 0);
    let out = child.wait_with_output().expect("wait for rterm");
    assert!(out.status.success(), "status: {:?}", out.status);
}

#[test]
fn the_scrollbar_lingers_on_a_one_shot_timer_and_reacts_to_clicks_and_drags() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if rterm::sys::is_wine() && std::env::var_os("DISPLAY").is_none() {
        eprintln!("NOTE: no DISPLAY under Wine; run through scripts/verify.sh (Xvfb). Skipped.");
        return;
    }
    // Enough lines for scrollback.
    let file = std::env::temp_dir().join("rterm-scrollbar-test.txt");
    let text: String = (0..300)
        .map(|i| format!("scrollbar test line {i}\n"))
        .collect();
    std::fs::write(&file, text).expect("write the scrollback source");
    let cmd = repeating(&format!("type {} >CON", file.display()));
    let (child, hwnd) = start_window("9000", &cmd);
    std::thread::sleep(Duration::from_millis(3000));
    let mut client = user32::Rect::default();
    // SAFETY: valid window handle and a live RECT.
    unsafe { user32::GetClientRect(hwnd, &mut client) };
    let (w, h) = (client.width(), client.height());
    let wheel = |delta: i16| (delta as u16 as usize) << 16;
    let mut screen = user32::Point { x: 200, y: 200 };
    // SAFETY: valid window handle and a live POINT.
    unsafe { user32::ClientToScreen(hwnd, &mut screen) };
    // Scrolling back arms the linger timer (and the view stays scrolled back).
    for _ in 0..3 {
        post(
            hwnd,
            user32::WM_MOUSEWHEEL,
            wheel(120 * 5),
            mouse_lparam(screen.x, screen.y),
        );
    }
    std::thread::sleep(Duration::from_millis(300));
    // Hover over the edge, a click on the rail below the thumb, then a drag of the thumb.
    let edge = w - 8;
    post(hwnd, user32::WM_MOUSEMOVE, 0, mouse_lparam(edge, h - 60));
    click_left(hwnd, edge, h - 60, 1);
    post(hwnd, user32::WM_MOUSEMOVE, 0, mouse_lparam(edge, 60));
    post(hwnd, user32::WM_LBUTTONDOWN, 1, mouse_lparam(edge, 60));
    for y in (60..h - 60).step_by(40) {
        post(hwnd, user32::WM_MOUSEMOVE, 1, mouse_lparam(edge, y));
    }
    post(hwnd, user32::WM_LBUTTONUP, 0, mouse_lparam(edge, h - 60));
    post(hwnd, user32::WM_MOUSELEAVE, 0, 0);
    std::thread::sleep(Duration::from_millis(2500));
    let out = child.wait_with_output().expect("wait for rterm");
    let stderr = String::from_utf8_lossy(&out.stderr);
    let _ = std::fs::remove_file(&file);
    assert!(out.status.success(), "status: {:?}", out.status);
    let timer: Vec<&str> = stderr
        .lines()
        .filter(|l| l.contains("Timer id=5"))
        .collect();
    assert!(!timer.is_empty(), "no scrollbar timer; stderr: {stderr}");
    assert_eq!(timer[0], "rterm: SetTimer id=5 ms=1200", "stderr: {stderr}");
    // Re-arming restarts it; the last word is always a kill, so nothing is left running.
    assert_eq!(
        timer.last(),
        Some(&"rterm: KillTimer id=5"),
        "stderr: {stderr}"
    );
}

// --------------------------------------------------------------------------------- icons ---

/// Starts a window with `config_text` as its config file and returns the child, the window
/// and the config path (to remove afterwards).
fn start_window_with_config(
    name: &str,
    config_text: &str,
    ms: &str,
) -> (Rterm, user32::Hwnd, std::path::PathBuf) {
    let path = std::env::temp_dir().join(name);
    std::fs::write(&path, config_text).expect("write the config");
    let child = Command::new(EXE)
        .env_remove("RTERM_LATENCY_LOG")
        .arg("--config")
        .arg(&path)
        .args(["--measure-ram", ms, "--cmd", "ping.exe -n 61 127.0.0.1"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map(Rterm::new)
        .expect("spawn rterm");
    let hwnd = wait_window(&child, 15);
    std::thread::sleep(Duration::from_millis(700));
    (child, hwnd, path)
}

#[test]
fn the_window_loads_the_configured_icon_in_both_sizes() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if rterm::sys::is_wine() && std::env::var_os("DISPLAY").is_none() {
        eprintln!("NOTE: no DISPLAY under Wine; run through scripts/verify.sh (Xvfb). Skipped.");
        return;
    }
    // The debug build logs what it loaded: the choice, the two sizes, and whether both resources
    // were found in the executable (the group ids are in docs/ENVIRONMENT.md).
    for (icon, name) in [("rusted", "Rusted"), ("forged", "Forged")] {
        let (child, _hwnd, path) = start_window_with_config(
            "rterm-icon-test.conf",
            &format!("[window]\nicon = {icon}\n"),
            "3000",
        );
        let out = child.wait_with_output().expect("wait for rterm");
        let _ = std::fs::remove_file(&path);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "status: {:?}", out.status);
        assert!(
            stderr.contains(&format!("rterm: icon {name} 32/16 px loaded=true")),
            "stderr: {stderr}"
        );
    }
}

// ------------------------------------------------------------------------------ reload ---

#[test]
fn editing_the_config_file_reloads_it_and_an_invalid_file_keeps_the_previous_config() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if rterm::sys::is_wine() && std::env::var_os("DISPLAY").is_none() {
        eprintln!("NOTE: no DISPLAY under Wine; run through scripts/verify.sh (Xvfb). Skipped.");
        return;
    }
    let (child, _hwnd, path) =
        start_window_with_config("rterm-reload-test.conf", "[font]\nsize = 11\n", "8000");
    let write_and_wait = |text: &str| {
        std::fs::write(&path, text).expect("write the config");
        std::thread::sleep(Duration::from_millis(1000));
    };
    // A good file: theme, font, padding and icon change live.
    write_and_wait(
        "[font]\nsize = 14\n[colors]\ntheme = \"rusty-light\"\n[window]\npadding = 12\nicon = forged\n",
    );
    // A broken one is rejected, the running config stays.
    write_and_wait("[font]\nsize = banana\n");
    // Saving the same text again, or a file that only differs by a warning, is harmless.
    write_and_wait("[font]\nsize = banana\n");
    write_and_wait("[font]\nsize = 12\n[nothing]\nx = 1\n");
    let out = child.wait_with_output().expect("wait for rterm");
    let _ = std::fs::remove_file(&path);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "status: {:?}", out.status);
    let count = |needle: &str| stderr.lines().filter(|l| l.contains(needle)).count();
    assert_eq!(count("rterm: config reloaded"), 2, "stderr: {stderr}");
    assert_eq!(count("config not applied"), 1, "stderr: {stderr}");
    assert!(
        stderr.contains("`size`"),
        "the error names the key; stderr: {stderr}"
    );
    assert!(
        stderr.contains("unknown section [nothing]"),
        "stderr: {stderr}"
    );
    assert!(stderr.contains("icon Forged"), "stderr: {stderr}");
    // Watching needs no timer.
    let timers = stderr.lines().filter(|l| l.contains("SetTimer")).count();
    assert!(
        timers <= 1,
        "only the blink timer may exist; stderr: {stderr}"
    );
}

// ------------------------------------------------------------------------------ options ---

#[test]
fn size_and_cwd_options_shape_the_window_and_its_shell() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if rterm::sys::is_wine() && std::env::var_os("DISPLAY").is_none() {
        eprintln!("NOTE: no DISPLAY under Wine; run through scripts/verify.sh (Xvfb). Skipped.");
        return;
    }
    let child = Command::new(EXE)
        .args(["--size", "40x10", "--cwd"])
        .arg(std::env::temp_dir())
        .args(["--measure-ram", "2500", "--cmd", "ping.exe -n 61 127.0.0.1"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map(Rterm::new)
        .expect("spawn rterm");
    let hwnd = wait_window(&child, 15);
    std::thread::sleep(Duration::from_millis(700));
    let mut client = user32::Rect::default();
    // SAFETY: valid window handle and a live RECT.
    unsafe { user32::GetClientRect(hwnd, &mut client) };
    // 40 columns of any plausible font fit in far less than the default 120 columns need.
    assert!(client.width() < 600, "width {}", client.width());
    assert!(client.height() < 330, "height {}", client.height());
    let out = child.wait_with_output().expect("wait for rterm");
    assert!(out.status.success(), "status: {:?}", out.status);
}
