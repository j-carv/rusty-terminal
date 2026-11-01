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

/// The tests find "the" window by class name, so they must not run at the same time.
static ONE_WINDOW_AT_A_TIME: Mutex<()> = Mutex::new(());

const EXE: &str = env!("CARGO_BIN_EXE_rterm");

fn find_window() -> Option<user32::Hwnd> {
    let class = to_wide("rtermWindow");
    // SAFETY: NUL-terminated UTF-16 class name; a null window name matches any title.
    let hwnd = unsafe { user32::FindWindowW(class.as_ptr(), std::ptr::null()) };
    (!hwnd.is_null()).then_some(hwnd)
}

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
        .expect("spawn rterm");

    let deadline = Instant::now() + Duration::from_secs(15);
    let hwnd = loop {
        if let Some(h) = find_window() {
            break h;
        }
        assert!(Instant::now() < deadline, "the window never appeared");
        std::thread::sleep(Duration::from_millis(50));
    };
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
        .expect("spawn rterm");
    let deadline = Instant::now() + Duration::from_secs(15);
    let hwnd = loop {
        if let Some(h) = find_window() {
            break h;
        }
        assert!(Instant::now() < deadline, "the window never appeared");
        std::thread::sleep(Duration::from_millis(50));
    };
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
        .expect("spawn rterm");
    let deadline = Instant::now() + Duration::from_secs(15);
    let hwnd = loop {
        if let Some(h) = find_window() {
            break h;
        }
        assert!(Instant::now() < deadline, "the window never appeared");
        std::thread::sleep(Duration::from_millis(50));
    };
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

// ------------------------------------------------------------------------------- mouse ---

/// `lParam` of a mouse message: client x in the low word, y in the high word (signed).
fn mouse_lparam(x: i32, y: i32) -> isize {
    ((x as u16 as u32) | (y as u16 as u32) << 16) as i32 as isize
}

/// Starts a window that stays up for `ms` and waits for it to appear and settle.
fn start_window(ms: &str, cmd: &str) -> (std::process::Child, user32::Hwnd) {
    let child = Command::new(EXE)
        .env_remove("RTERM_LATENCY_LOG")
        .args(["--measure-ram", ms, "--cmd", cmd])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn rterm");
    let deadline = Instant::now() + Duration::from_secs(15);
    let hwnd = loop {
        if let Some(h) = find_window() {
            break h;
        }
        assert!(Instant::now() < deadline, "the window never appeared");
        std::thread::sleep(Duration::from_millis(50));
    };
    std::thread::sleep(Duration::from_millis(700));
    (child, hwnd)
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
