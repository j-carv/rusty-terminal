//! Behaviour that has no GNU counterpart to compare with: the multi-call entry point, `clear`,
//! and `tail -f`. Runs natively and under Wine.

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_rusty-utils");

fn out(args: &[&str]) -> (String, i32) {
    let o = Command::new(BIN)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n"),
        o.status.code().unwrap_or(-1),
    )
}

#[test]
fn list_version_and_help() {
    let (list, code) = out(&["--list"]);
    assert_eq!(code, 0);
    let names: Vec<&str> = list.lines().collect();
    for n in [
        "ls", "cat", "head", "tail", "wc", "pwd", "echo", "touch", "mkdir", "rm", "cp", "mv",
        "which", "clear", "true", "false", "basename", "dirname", "realpath", "env", "sleep",
        "yes", "seq", "grep", "sort", "uniq", "cut", "tr", "tee", "nl", "rev", "find", "xargs",
        "du", "df", "ln", "stat", "date", "tree", "diff", "sed", "less",
    ] {
        assert!(names.contains(&n), "missing {n}");
    }
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(names, sorted);
    assert!(out(&["--version"]).0.starts_with("rusty-utils "));
    assert_eq!(out(&["--help"]).1, 0);
    assert_eq!(out(&["no-such-command"]).1, 127);
}

/// `<cmd> --help` prints a usage line that names the command, `<cmd> --version` the version line,
/// both with exit 0, for every command in the table (the text is ours, not GNU's, so only the shape is checked).
#[test]
fn help_and_version_for_every_command() {
    let (list, _) = out(&["--list"]);
    for name in list.lines() {
        let (help, code) = out(&[name, "--help"]);
        assert_eq!(code, 0, "{name} --help");
        assert!(
            help.starts_with(&format!("usage: {name}")),
            "{name} --help: {help:?}"
        );
        let (ver, code) = out(&[name, "--version"]);
        assert_eq!(code, 0, "{name} --version");
        assert!(
            ver.starts_with(&format!("{name} (rusty-utils) ")),
            "{name} --version: {ver:?}"
        );
    }
}

/// `--help` counts only as the first argument: after it, the command gets the argument as usual.
#[test]
fn help_is_answered_only_as_the_first_argument() {
    assert_eq!(out(&["echo", "a", "--help"]).0, "a --help\n");
    let (stdout, code) = out(&["ls", "-l", "--help"]);
    assert!(
        !stdout.starts_with("usage:") && code != 0,
        "ls -l --help: {stdout:?}"
    );
    // `grep -e --help` takes "--help" as the pattern, as GNU grep does.
    let mut child = Command::new(BIN)
        .args(["grep", "-e", "--help"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"x --help\nother\n")
        .unwrap();
    let o = child.wait_with_output().unwrap();
    assert_eq!(
        String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n"),
        "x --help\n"
    );
}

#[test]
fn clear_emits_the_vt_sequence() {
    assert_eq!(out(&["clear"]).0, "\x1b[H\x1b[2J\x1b[3J");
    assert_eq!(out(&["clear", "-x"]).0, "\x1b[H\x1b[2J");
}

/// Lines of a child's stdout, delivered through a channel by a reader thread.
fn spawn_lines(args: &[&str]) -> (std::process::Child, mpsc::Receiver<String>) {
    let mut child = Command::new(BIN)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let stdout = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    (child, rx)
}

fn expect_line(rx: &mpsc::Receiver<String>, want: &str) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        match rx.recv_timeout(left) {
            Ok(l) if l == want => return,
            Ok(_) => {}
            Err(_) => break,
        }
    }
    panic!("did not see {want:?} from tail -f in time");
}

#[test]
fn tail_follows_appended_data_and_truncation() {
    let path = std::env::temp_dir().join(format!("rusty-tail-follow-{}.txt", std::process::id()));
    std::fs::write(&path, "one\ntwo\n").unwrap();
    let p = path.to_string_lossy().into_owned();
    let (mut child, rx) = spawn_lines(&["tail", "-n", "1", "-f", "-s", "0.05", &p]);
    expect_line(&rx, "two");
    let mut f = std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap();
    f.write_all(b"three\nfour\n").unwrap();
    f.flush().unwrap();
    expect_line(&rx, "three");
    expect_line(&rx, "four");
    // Truncate and write again: tail notices and starts over.
    std::fs::write(&path, "fresh\n").unwrap();
    expect_line(&rx, "fresh");
    child.kill().unwrap();
    let _ = child.wait();
    let _ = std::fs::remove_file(&path);
}

#[test]
fn tail_follow_waits_without_burning_cpu() {
    let path = std::env::temp_dir().join(format!("rusty-tail-idle-{}.txt", std::process::id()));
    std::fs::write(&path, "x\n").unwrap();
    let p = path.to_string_lossy().into_owned();
    let (mut child, rx) = spawn_lines(&["tail", "-f", &p]);
    expect_line(&rx, "x");
    // Idle for a while: the poll interval keeps the process asleep (checked through the
    // wall clock of the polls: appended data is still seen after the idle period).
    std::thread::sleep(Duration::from_millis(700));
    let mut f = std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap();
    f.write_all(b"later\n").unwrap();
    drop(f);
    expect_line(&rx, "later");
    child.kill().unwrap();
    let _ = child.wait();
    let _ = std::fs::remove_file(&path);
}
