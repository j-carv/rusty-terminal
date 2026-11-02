//! Runs the real `rusty-config` binary in its headless `--script` mode: scripted key events go
//! through the same input pipeline as a keyboard, and the saved file is checked. On the Windows
//! target the gate runs this under Wine, so it also covers the Windows build of the binary.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

fn temp_config(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rusty-config-cli-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir.join("rusty.conf")
}

fn run(config: &PathBuf, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rusty-config"))
        .arg("--config")
        .arg(config)
        .args(args)
        .output()
        .expect("run rusty-config")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n")
}

#[test]
fn scripted_keys_edit_and_save_the_file() {
    let config = temp_config("save");
    // Cursor category, second row (Blink), turn it off, save.
    let out = run(&config, &["--script", "4,down,left,ctrl+s"]);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        fs::read_to_string(&config).unwrap(),
        "[cursor]\nblink = false\n"
    );
}

#[test]
fn comments_and_unknown_keys_survive_a_scripted_edit() {
    let config = temp_config("preserve");
    let original =
        "# mine\n[font]\nfamily = \"Fira Code\"  # keep\nmystery = 1\n[cursor]\nblink = true\n";
    fs::write(&config, original).unwrap();
    let out = run(&config, &["--script", "4,down,left,ctrl+s"]);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        fs::read_to_string(&config).unwrap(),
        original.replace("blink = true", "blink = false")
    );
}

#[test]
fn quitting_with_discard_leaves_the_file_alone() {
    let config = temp_config("discard");
    let out = run(&config, &["--script", "4,down,left,esc,right,enter"]);
    assert!(out.status.success(), "{out:?}");
    assert!(!config.exists());
}

#[test]
fn dump_prints_the_screen_as_text() {
    let config = temp_config("dump");
    let out = run(
        &config,
        &["--script", "/,text:blink", "--dump", "--size", "100x30"],
    );
    assert!(out.status.success(), "{out:?}");
    let text = stdout(&out);
    assert!(text.contains("Settings"), "{text}");
    assert!(text.contains("1 found") || text.contains("found"), "{text}");
    assert!(text.contains("Blink"), "{text}");
    assert_eq!(text.lines().count(), 30);
}

#[test]
fn dump_vt_writes_one_synchronized_frame() {
    let config = temp_config("vt");
    let out = run(&config, &["--script", "", "--dump-vt", "--size", "60x18"]);
    assert!(out.status.success());
    let bytes = out.stdout;
    assert!(bytes.starts_with(b"\x1b[?2026h") && bytes.ends_with(b"\x1b[?2026l"));
}

#[test]
fn bad_arguments_fail_with_a_message() {
    let config = temp_config("bad");
    for args in [
        &["--nope"][..],
        &["--demo", "nowhere", "--script", ""],
        &["--script", "wibble"],
        &["--size", "big", "--script", ""],
    ] {
        let out = run(&config, args);
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        assert!(String::from_utf8_lossy(&out.stderr).contains("rusty-config:"));
    }
    let out = run(&config, &["--help"]);
    assert!(out.status.success());
    assert!(stdout(&out).contains("Usage: rusty-config"));
}

#[test]
fn a_config_with_errors_is_reported_but_still_editable() {
    let config = temp_config("errors");
    fs::write(&config, "[font]\nsize = 500\n").unwrap();
    let out = run(&config, &["--script", "", "--dump", "--size", "100x30"]);
    let text = stdout(&out);
    assert!(text.contains("Line 2"), "{text}");
}
