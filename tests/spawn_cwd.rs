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

#[test]
fn the_child_sees_the_prefix_in_front_of_its_path() {
    use rterm::platform::pty::SpawnSpec;
    let marker = format!("rterm-bin-{}", std::process::id());
    let dir = std::env::temp_dir().join(&marker);
    let cmd = if rterm::sys::is_wine() {
        "cmd.exe /c echo PATH-IS-%PATH% >CON"
    } else {
        "cmd.exe /c echo PATH-IS-%PATH%"
    };
    let spec = SpawnSpec {
        cmdline: cmd,
        cwd: None,
        path_prefix: Some(&dir),
    };
    let pty = Pty::spawn_with(&spec, 400, 25, None).expect("spawn with a path prefix");
    let want = format!("PATH-IS-{}", dir.display());
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut all = Vec::new();
    let found = loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match pty.output().recv_timeout(left) {
            Ok(chunk) => {
                all.extend_from_slice(&chunk);
                if String::from_utf8_lossy(&all).contains(&want) {
                    break true;
                }
            }
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => break false,
        }
    };
    drop(pty);
    assert!(
        found,
        "the prefix is not first in the child's PATH: {:?}",
        String::from_utf8_lossy(&all)
    );
}
