//! `--cwd`: the child starts in the directory it was given (Windows only; under Wine the child
//! writes to the console explicitly, see `tests/pty_conpty.rs`).
#![cfg(windows)]

use rterm::platform::pty::Pty;
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

#[test]
fn the_child_starts_in_the_requested_directory() {
    let marker = format!("rterm-cwd-{}", std::process::id());
    let dir = std::env::temp_dir().join(&marker);
    std::fs::create_dir_all(&dir).expect("create the directory");
    // `cd` with no argument prints the current directory.
    let cmd = if rterm::sys::is_wine() {
        "cmd.exe /c cd >CON"
    } else {
        "cmd.exe /c cd"
    };
    let pty = Pty::spawn_in(cmd, Some(&dir), 120, 25, None).expect("spawn in the directory");
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut all = Vec::new();
    let found = loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match pty.output().recv_timeout(left) {
            Ok(chunk) => {
                all.extend_from_slice(&chunk);
                if String::from_utf8_lossy(&all).contains(&marker) {
                    break true;
                }
            }
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => break false,
        }
    };
    drop(pty);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        found,
        "{marker} not in the PTY output: {:?}",
        String::from_utf8_lossy(&all)
    );
}
