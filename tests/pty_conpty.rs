//! ConPTY integration tests (Windows only; under Wine via the cargo runner).
//!
//! The child is created with NULL standard handles (`STARTF_USESTDHANDLES`, see
//! `src/platform/pty.rs`, "Standard handles"), so on real Windows its stdout and stdin are the
//! pseudo console and the plain commands below go through the PTY. Before that fix the child
//! took the standard handles of the test process, which CI redirects, and the text never reached
//! the PTY (CI run 41726037237).
//!
//! Wine 9 limitation (see BLOCKED.md): it does not attach a child with NULL standard handles to
//! the pseudo console either (the child writes to a null handle), so the tests still detect Wine
//! (`sys::is_wine`) and, only there, make the child talk to the console explicitly (`>CON`,
//! `<CON`). That still exercises the whole pipeline: pipes, conhost, the reader thread, the
//! notifier, resize and shutdown. On real Windows the tests use the plain commands.
#![cfg(windows)]

use rterm::platform::pty::Pty;
use rterm::sys;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::Arc;
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(20);

/// Reads output until `needle` appears or `TIMEOUT` passes. Returns everything read.
fn read_until(pty: &Pty, needle: &str) -> (bool, String) {
    let deadline = Instant::now() + TIMEOUT;
    let mut all = Vec::new();
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match pty.output().recv_timeout(left) {
            Ok(chunk) => {
                all.extend_from_slice(&chunk);
                let text = String::from_utf8_lossy(&all);
                if text.contains(needle) {
                    return (true, text.into_owned());
                }
            }
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {
                return (false, String::from_utf8_lossy(&all).into_owned())
            }
        }
    }
}

fn expect_marker(pty: &Pty, needle: &str) {
    let (found, out) = read_until(pty, needle);
    assert!(found, "{needle:?} not found in PTY output: {out:?}");
}

/// A command that prints `marker123` and exits.
fn echo_command() -> &'static str {
    if sys::is_wine() {
        eprintln!(
            "NOTE: Wine detected; using `>CON` (Wine 9 does not route child stdout to the PTY)"
        );
        "cmd.exe /c echo marker123 >CON"
    } else {
        "cmd.exe /c echo marker123"
    }
}

/// A child that stays alive for a minute: our own binary in `--measure-ram` mode.
/// A child that runs for about a minute without needing stdin or a display.
fn sleeper_command() -> String {
    "ping.exe -n 61 127.0.0.1".to_string()
}

#[test]
fn cmd_c_echo_marker() {
    let pty = Pty::spawn(echo_command(), 80, 25).expect("spawn");
    expect_marker(&pty, "marker123");
    assert!(pty.wait_exit(TIMEOUT), "cmd /c did not exit");
    assert_eq!(pty.exit_code(), Some(0));
}

#[test]
fn interactive_input_roundtrip() {
    if sys::is_wine() {
        // Wine: `set /p` reads the console, whose line editor echoes what we type.
        eprintln!("NOTE: Wine detected; checking the typed text is echoed back by the console");
        let pty = Pty::spawn("cmd.exe /c set /p L=<CON", 80, 25).expect("spawn");
        std::thread::sleep(Duration::from_millis(500));
        pty.write_input(b"marker123\r\n").unwrap();
        expect_marker(&pty, "marker123");
    } else {
        let pty = Pty::spawn("cmd.exe", 80, 25).expect("spawn");
        // `^1` makes the typed line differ from its output: "marker123" can only come from
        // cmd running the command, not from the line editor echoing our keystrokes.
        pty.write_input(b"echo marker^123\r\n").unwrap();
        expect_marker(&pty, "marker123");
    }
}

#[test]
fn resize_succeeds() {
    let pty = Pty::spawn(&sleeper_command(), 80, 25).expect("spawn");
    let results = [pty.resize(120, 40), pty.resize(20, 5)];
    for r in results {
        match r {
            Ok(()) => {}
            // Wine 9 stubs ResizePseudoConsole and returns E_NOTIMPL (0x80004001).
            Err(e) if sys::is_wine() && e.raw_os_error() == Some(0x8000_4001u32 as i32) => {
                eprintln!("NOTE: Wine detected; ResizePseudoConsole is E_NOTIMPL in Wine 9");
            }
            Err(e) => panic!("resize failed: {e}"),
        }
    }
}

#[test]
fn notifier_called_after_chunks() {
    let calls = Arc::new(AtomicUsize::new(0));
    let c = Arc::clone(&calls);
    let notify: rterm::platform::pty::Notifier = Box::new(move || {
        c.fetch_add(1, Ordering::SeqCst);
    });
    let pty = Pty::spawn_with_notifier(echo_command(), 80, 25, Some(notify)).expect("spawn");
    expect_marker(&pty, "marker123");
    // The notifier runs after the chunk is queued, so at least one call is visible by now
    // (allow the reader thread a moment to finish the call that follows the send).
    let deadline = Instant::now() + Duration::from_secs(5);
    while calls.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(calls.load(Ordering::SeqCst) >= 1, "notifier never called");
}

#[test]
fn child_dies_when_pty_is_dropped() {
    let pty = Pty::spawn(&sleeper_command(), 80, 25).expect("spawn");
    let pid = pty.pid();
    assert!(
        !pty.wait_exit(Duration::from_millis(500)),
        "sleeper exited early"
    );
    assert!(!sys::wait_for_pid_exit(pid, 0).unwrap());
    drop(pty);
    assert!(
        sys::wait_for_pid_exit(pid, 10_000).unwrap(),
        "child {pid} survived Pty drop"
    );
}

#[test]
fn no_handle_leak_over_spawn_drop_cycles() {
    const CYCLES: u32 = 15;
    let cycle = || {
        let pty = Pty::spawn(echo_command(), 80, 25).expect("spawn");
        expect_marker(&pty, "marker123");
    };
    cycle(); // warm-up: lazily created process-wide handles are not leaks
    let before = sys::process_handle_count().expect("handle count");
    for _ in 0..CYCLES {
        cycle();
    }
    let after = sys::process_handle_count().expect("handle count");
    // A leak of even one handle per cycle would add CYCLES; allow a little noise from
    // other test threads running in parallel (thread/event handles of the harness).
    assert!(
        after <= before + 6,
        "handle count grew from {before} to {after} over {CYCLES} cycles"
    );
}

#[test]
fn drop_with_unread_output_does_not_hang() {
    // Lots of output nobody reads: ClosePseudoConsole must not deadlock against a full pipe.
    let tail = if sys::is_wine() { " >CON" } else { "" };
    let cmd = format!("cmd.exe /c for /L %i in (1,1,4000) do @echo line%i-xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx{tail}");
    let pty = Pty::spawn(&cmd, 80, 25).expect("spawn");
    std::thread::sleep(Duration::from_millis(300));
    let start = Instant::now();
    drop(pty);
    assert!(
        start.elapsed() < Duration::from_secs(4),
        "drop took {:?}",
        start.elapsed()
    );
}

/// Runs only in the child process started by `child_output_stays_on_the_pty_and_off_our_stdout`
/// (`--exact stdio_isolation_helper`, with `RUSTY_STDIO_CAPTURE` naming a file). It spawns a plain
/// `cmd.exe /c echo marker123` (no `>CON`, so the Wine branch is not taken) and writes what the
/// PTY returned to that file. Its own stdout is a pipe owned by the regression test.
#[test]
fn stdio_isolation_helper() {
    let Some(path) = std::env::var_os("RUSTY_STDIO_CAPTURE") else {
        return;
    };
    let pty = Pty::spawn("cmd.exe /c echo marker123", 80, 25).expect("spawn");
    let text = if sys::is_wine() {
        // Wine never routes this echo to the PTY, so only wait for the child to finish: any
        // leak into our stdout has happened by then.
        pty.wait_exit(TIMEOUT);
        String::new()
    } else {
        read_until(&pty, "marker123").1
    };
    std::fs::write(path, text).expect("write the capture");
}

/// Regression test for the standard-handle inheritance bug (CI run 41726037237): the child of a
/// PTY must write to the pseudo console, never to the standard output of the process that
/// spawned it. The test runs this binary again as `stdio_isolation_helper`, with its stdout piped
/// (the state of the test harness and of CI), and checks two things: the marker arrives through
/// the PTY, and the helper's raw stdout does not contain it. Before the fix, Wine also printed the
/// marker on the raw stdout, so the second check fails there without any Windows machine.
#[test]
fn child_output_stays_on_the_pty_and_off_our_stdout() {
    let capture = std::env::temp_dir().join(format!("rterm-stdio-{}.txt", std::process::id()));
    let _ = std::fs::remove_file(&capture);
    let out = Command::new(std::env::current_exe().expect("this test binary's path"))
        .args(["--exact", "stdio_isolation_helper", "--test-threads=1"])
        .env("RUSTY_STDIO_CAPTURE", &capture)
        .stdin(Stdio::null())
        .output()
        .expect("run the helper");
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    let captured = std::fs::read_to_string(&capture).unwrap_or_default();
    let _ = std::fs::remove_file(&capture);
    assert!(out.status.success(), "helper failed: {stderr}");
    assert!(
        !stdout.contains("marker123"),
        "the child wrote to our redirected stdout: {stdout:?}"
    );
    if sys::is_wine() {
        eprintln!("NOTE: Wine detected; the PTY side of this check is skipped (see module docs)");
        return;
    }
    assert!(
        captured.contains("marker123"),
        "marker123 not in the PTY output: {captured:?}"
    );
}
