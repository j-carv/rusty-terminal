//! End-to-end test of the crash log (`platform::crash`): `RTERM_TEST_PANIC=1` makes the real
//! `rterm.exe` panic half a second after start-up; the process must leave through the hook
//! (status 101, no message box because of `RTERM_NO_DIALOG`) after writing
//! `%LOCALAPPDATA%\Rusty\crash.log`. Needs a display under Wine (scripts/verify.sh).
#![cfg(windows)]

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
#[path = "support/rterm.rs"]
mod rsup;
use rsup::Rterm;

const EXE: &str = env!("CARGO_BIN_EXE_rterm");

fn no_display() -> bool {
    let skip = rterm::sys::is_wine() && std::env::var_os("DISPLAY").is_none();
    if skip {
        eprintln!("NOTE: no DISPLAY under Wine; run through scripts/verify.sh (Xvfb). Skipped.");
    }
    skip
}

/// A fresh `LOCALAPPDATA` for one run.
fn local_app_data(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rterm-crashlog-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Runs the window until it panics; returns the exit code and stderr.
fn run_until_panic(local: &PathBuf, extra: &[&str]) -> (Option<i32>, String) {
    let mut child = Command::new(EXE)
        .args(extra)
        .args(["--cmd", "ping.exe -n 61 127.0.0.1"])
        .env("LOCALAPPDATA", local)
        .env("RTERM_TEST_PANIC", "1")
        .env("RTERM_NO_DIALOG", "1")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map(Rterm::new)
        .expect("spawn rterm");
    let started = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break s;
        }
        if started.elapsed() > Duration::from_secs(20) {
            let _ = child.kill();
            panic!("rterm did not exit after the test panic");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let mut err = String::new();
    std::io::Read::read_to_string(&mut child.stderr.take().unwrap(), &mut err).unwrap();
    (status.code(), err)
}

#[test]
fn a_panic_in_the_window_writes_the_crash_log_and_exits_with_101() {
    if no_display() {
        return;
    }
    let local = local_app_data("window");
    let (code, stderr) = run_until_panic(&local, &[]);
    assert_eq!(code, Some(101), "stderr: {stderr}");
    let log = std::fs::read_to_string(local.join("Rusty").join("crash.log")).expect("crash.log");
    assert!(log.starts_with("=== 20"), "{log}");
    assert!(
        log.contains(&format!(" rterm {} ===\n", env!("CARGO_PKG_VERSION"))),
        "{log}"
    );
    assert!(log.contains("\nthread: test-panic\n"), "{log}");
    assert!(log.contains("\npanic: RTERM_TEST_PANIC\n"), "{log}");
    assert!(log.contains("\nat: src"), "{log}");
    assert!(log.contains("crash.rs:"), "{log}");
    assert!(
        log.contains("\nargs: --cmd ping.exe -n 61 127.0.0.1\n"),
        "{log}"
    );
    assert!(
        stderr.contains("panic: RTERM_TEST_PANIC"),
        "the entry also goes to stderr: {stderr}"
    );
    let _ = std::fs::remove_dir_all(&local);
}

#[test]
fn a_second_crash_appends_and_a_big_log_rotates_once() {
    if no_display() {
        return;
    }
    let local = local_app_data("rotate");
    let dir = local.join("Rusty");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("crash.log"), vec![b'x'; 300 * 1024]).unwrap();
    let (code, stderr) = run_until_panic(&local, &["--measure-ram", "30000"]);
    assert_eq!(code, Some(101), "stderr: {stderr}");
    let old = std::fs::metadata(dir.join("crash.log.old")).expect("rotated file");
    assert_eq!(old.len(), 300 * 1024);
    let log = std::fs::read_to_string(dir.join("crash.log")).unwrap();
    assert_eq!(log.matches("=== 20").count(), 1, "{log}");
    let (code, _) = run_until_panic(&local, &["--measure-ram", "30000"]);
    assert_eq!(code, Some(101));
    let log = std::fs::read_to_string(dir.join("crash.log")).unwrap();
    assert_eq!(log.matches("panic: RTERM_TEST_PANIC").count(), 2, "{log}");
    assert_eq!(
        std::fs::metadata(dir.join("crash.log.old")).unwrap().len(),
        300 * 1024
    );
    let _ = std::fs::remove_dir_all(&local);
}
