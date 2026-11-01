//! End-to-end checks of the real window (Windows only; under Wine it needs a display, which
//! `scripts/verify.sh` provides with Xvfb).
//!
//! The debug build logs every `SetTimer`/`KillTimer` to stderr, which lets the test prove that
//! no timer outlives the focus: the blink timer starts when the window gets focus and is gone
//! once focus is lost, and nothing else ever arms a timer while the window sits idle.
#![cfg(windows)]

use rterm::sys::{to_wide, user32};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const EXE: &str = env!("CARGO_BIN_EXE_rterm");

fn find_window() -> Option<user32::Hwnd> {
    let class = to_wide("rtermWindow");
    // SAFETY: NUL-terminated UTF-16 class name; a null window name matches any title.
    let hwnd = unsafe { user32::FindWindowW(class.as_ptr(), std::ptr::null()) };
    (!hwnd.is_null()).then_some(hwnd)
}

#[test]
fn no_timer_runs_while_unfocused_and_idle() {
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
