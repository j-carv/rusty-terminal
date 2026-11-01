//! End-to-end tests of `rterm --headless` (Windows only; Wine 9 caveats as in pty_conpty.rs).
#![cfg(windows)]

use std::process::{Command, Output};
use std::time::{Duration, Instant};

const EXE: &str = env!("CARGO_BIN_EXE_rterm");

fn headless(cmd: &str, timeout_ms: u32) -> (Output, Duration) {
    let start = Instant::now();
    let out = Command::new(EXE)
        .args([
            "--headless",
            "--cmd",
            cmd,
            "--timeout-ms",
            &timeout_ms.to_string(),
        ])
        .output()
        .expect("run rterm --headless");
    (out, start.elapsed())
}

#[test]
fn headless_dumps_child_output_and_exits_zero() {
    // Wine 9 does not route child stdout through the PTY (see BLOCKED.md): write to CON there.
    let cmd = if rterm::sys::is_wine() {
        eprintln!("NOTE: Wine detected; using `>CON`");
        "cmd.exe /c echo marker123 >CON"
    } else {
        "cmd.exe /c echo marker123"
    };
    let (out, _) = headless(cmd, 20_000);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("marker123"), "stdout was {text:?}");
    assert_eq!(out.status.code(), Some(0));
}

#[test]
fn headless_times_out_with_status_124() {
    let sleeper = format!("\"{EXE}\" --measure-ram 60000");
    let (out, took) = headless(&sleeper, 800);
    assert_eq!(out.status.code(), Some(124));
    assert!(took < Duration::from_secs(15), "took {took:?}");
}

#[test]
fn headless_reports_spawn_failure() {
    let (out, _) = headless("definitely-not-a-program.exe", 1000);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("cannot start"));
}
