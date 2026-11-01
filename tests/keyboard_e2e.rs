//! End-to-end keyboard check (M4 item 7): real key presses (`SendInput`) in the real rterm window
//! under Wine, with `keyecho.exe` running inside it as the console program.
//!
//! The run itself is `scripts/demo/check-keys.sh` (Linux + Wine + Xvfb, about a minute, a private
//! Wine prefix). It is **not** part of `scripts/verify.sh`: it depends on the X server focusing
//! the window and on real-time key delivery, which is more than a gate should. This file has
//!
//! * a cheap test, run by the gate, that keeps the case files and the expected tables in step
//!   (a case without an expectation, or two tables that disagree about the bytes of a key, would
//!   silently weaken the check), and
//! * an `#[ignore]`d test that runs the whole thing:
//!   `CHECK_DISPLAY=104 cargo test --test keyboard_e2e -- --ignored` (build the release `.exe`
//!   for `x86_64-pc-windows-gnu` first).
#![cfg(unix)]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;

fn demo(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("scripts/demo")
        .join(name)
}

fn read(name: &str) -> String {
    std::fs::read_to_string(demo(name)).unwrap_or_else(|e| panic!("read {name}: {e}"))
}

/// `(name, steps)` of every case in a cases file, in order.
fn cases(name: &str) -> Vec<(String, String)> {
    read(name)
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with('@'))
        .map(|l| {
            let (n, steps) = l.split_once('|').unwrap_or_else(|| panic!("bad case: {l}"));
            (n.trim().to_string(), steps.trim().to_string())
        })
        .collect()
}

/// `(name, sent, seen)` of every line of an expected table, in order.
fn expected(name: &str) -> Vec<(String, String, String)> {
    read(name)
        .lines()
        .map(|l| {
            let fields: Vec<&str> = l.split('\t').collect();
            assert_eq!(
                fields.len(),
                3,
                "{name}: want name<TAB>sent<TAB>seen: {l:?}"
            );
            (
                fields[0].to_string(),
                fields[1].to_string(),
                fields[2].to_string(),
            )
        })
        .collect()
}

fn check_table(cases_file: &str, expected_file: &str) {
    let cases = cases(cases_file);
    let table = expected(expected_file);
    let case_names: Vec<&String> = cases.iter().map(|c| &c.0).collect();
    let table_names: Vec<&String> = table.iter().map(|t| &t.0).collect();
    assert_eq!(
        case_names, table_names,
        "{cases_file} and {expected_file} must list the same cases in the same order"
    );
    let mut seen_names = std::collections::BTreeSet::new();
    for (name, sent, _) in &table {
        assert!(seen_names.insert(name), "{expected_file}: {name} twice");
        for byte in sent.split_whitespace() {
            assert!(
                byte.len() == 2
                    && byte
                        .bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_lowercase()),
                "{expected_file}: {name}: bad byte {byte:?}"
            );
        }
    }
}

#[test]
fn every_case_has_an_expectation() {
    check_table("keys.txt", "keys.expected");
    check_table("keys-bytes.txt", "keys-bytes.expected");
}

#[test]
fn both_runs_agree_on_what_rterm_sends() {
    // The raw-VT run presses a subset of the keys of the records run, in the same order and
    // modes; rterm must have sent the same bytes in both.
    let records: BTreeMap<String, String> = expected("keys.expected")
        .into_iter()
        .map(|(n, sent, _)| (n, sent))
        .collect();
    let steps: BTreeMap<String, String> = cases("keys.txt").into_iter().collect();
    for (name, step) in cases("keys-bytes.txt") {
        assert_eq!(
            steps.get(&name),
            Some(&step),
            "{name}: pressed differently in keys.txt and keys-bytes.txt"
        );
    }
    for (name, sent, _) in expected("keys-bytes.expected") {
        assert_eq!(
            records.get(&name),
            Some(&sent),
            "{name}: the two runs disagree on the bytes sent"
        );
    }
}

/// The real thing. Needs Wine and Xvfb; see the module docs.
#[test]
#[ignore = "runs rterm and keyecho under Wine (about a minute); see the module docs"]
fn keys_pressed_in_the_window_reach_the_console_program() {
    let exe = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target/x86_64-pc-windows-gnu/release/rterm.exe");
    assert!(
        exe.exists(),
        "build it first: cargo build --release --target x86_64-pc-windows-gnu"
    );
    let out = Command::new(demo("check-keys.sh"))
        .output()
        .expect("run check-keys.sh");
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "check-keys.sh failed:\n{text}");
    assert!(text.contains("PASS  keys-records"), "{text}");
    assert!(text.contains("PASS  keys-bytes"), "{text}");
}
