//! The examples in `docs/mods-examples` (Windows only; under Wine in `scripts/verify.sh`).
//!
//! Two checks. Every example names only the functions this phase registers, or says "Needs
//! phase 2" where it uses others. Every example has a valid `mod.ini`, and its `init.luau`
//! compiles with the real engine (calls to missing functions fail when they run, which the
//! note allows; a syntax error does not).
#![cfg(windows)]

use rterm::core::mods::manifest;
use rterm::platform::mods::host::{Host, Options};
use std::fs;
use std::path::{Path, PathBuf};

/// The engine that `scripts/build-luau.sh` writes.
const ENGINE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/target/mods/rusty-luau.dll");

/// The mods DLL (`rusty_mods.dll`) in the profile folder of this test program (`verify.sh` builds it).
fn mods_dll() -> PathBuf {
    let exe = std::env::current_exe().expect("the test program");
    exe.parent()
        .and_then(Path::parent)
        .expect("the profile folder")
        .join("rusty_mods.dll")
}

/// The API the host registers in this phase, by path (`api_paths` in the mods DLL's host).
const REGISTERED: [&str; 58] = [
    "rusty.on",
    "rusty.off",
    "rusty.log",
    "rusty.api.version",
    "rusty.mod.info",
    "rusty.store.get",
    "rusty.store.set",
    "rusty.store.delete",
    "rusty.store.keys",
    "rusty.action",
    "rusty.notify",
    "rusty.pane.send_text",
    "rusty.time.now",
    "rusty.time.format",
    "rusty.os.name",
    "rusty.os.home",
    "rusty.env",
    "rusty.path.join",
    "rusty.path.basename",
    "rusty.path.dirname",
    "rusty.str.width",
    "rusty.str.truncate",
    "rusty.settings.get",
    "rusty.api.has",
    "rusty.tab.open",
    "rusty.tab.close",
    "rusty.tab.focus",
    "rusty.tab.set_title",
    "rusty.tab.list",
    "rusty.tab.focused",
    "rusty.pane.split",
    "rusty.pane.close",
    "rusty.pane.focus",
    "rusty.pane.focused",
    "rusty.pane.list",
    "rusty.pane.info",
    "rusty.pane.text",
    "rusty.pane.last_output",
    "rusty.pane.selection",
    "rusty.os.cwd",
    "rusty.clipboard.get",
    "rusty.clipboard.set",
    "rusty.open_url",
    "rusty.search.open",
    "rusty.timer.after",
    "rusty.timer.every",
    "rusty.timer.cancel",
    "rusty.keys.bind",
    "rusty.keys.unbind",
    "rusty.ui.palette.add",
    "rusty.ui.palette.remove",
    "rusty.ui.status.segment",
    "rusty.ui.status.remove",
    "rusty.ui.tab.decorate",
    "rusty.ui.tab.clear",
    "rusty.fs.read",
    "rusty.fs.kind",
    "rusty.fs.find_up",
];

/// The phrase an example uses to say it needs functions this phase lacks.
const NOTE: &str = "Needs phase 2";

/// The folders in `docs/mods-examples`.
fn example_dirs() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("docs")
        .join("mods-examples");
    let mut dirs: Vec<PathBuf> = fs::read_dir(&root)
        .expect("docs/mods-examples")
        .map(|entry| entry.expect("entry").path())
        .filter(|path| path.is_dir())
        .collect();
    dirs.sort();
    assert!(!dirs.is_empty(), "no examples in {}", root.display());
    dirs
}

/// The `rusty.` names a Luau file uses outside its comments.
fn api_names(source: &str) -> Vec<String> {
    let mut names: Vec<String> = source
        .lines()
        .map(|line| line.split("--").next().unwrap_or(""))
        .flat_map(|code| {
            code.split(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '_'))
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .filter(|word| word.starts_with("rusty."))
        .collect();
    names.sort();
    names.dedup();
    names
}

#[test]
fn examples_note_every_call_this_phase_does_not_have() {
    for dir in example_dirs() {
        let source = fs::read_to_string(dir.join("init.luau")).expect("init.luau");
        let missing: Vec<String> = api_names(&source)
            .into_iter()
            .filter(|name| !REGISTERED.contains(&name.as_str()))
            .collect();
        if !missing.is_empty() {
            assert!(
                source.contains(NOTE),
                "{} uses {missing:?} without a '{NOTE}' note",
                dir.display()
            );
        }
    }
}

#[test]
fn examples_have_valid_manifests_and_compile() {
    let dirs = example_dirs();
    for dir in &dirs {
        let text = fs::read_to_string(dir.join("mod.ini")).expect("mod.ini");
        if let Err(problems) = manifest::parse(&text) {
            panic!("{}: mod.ini does not parse: {problems:?}", dir.display());
        }
    }
    if !Path::new(ENGINE).is_file() || !mods_dll().is_file() {
        eprintln!("SKIP mods_examples: {ENGINE} or the mods DLL is missing; run scripts/build-luau.sh and cargo build -p rusty-mods");
        return;
    }
    let root = std::env::temp_dir().join(format!("rterm-examples-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let mods = root.join("mods");
    let data = root.join("data");
    for dir in &dirs {
        let name = dir
            .file_name()
            .expect("name")
            .to_string_lossy()
            .into_owned();
        // A copy with the settings sections cut off, so that the file compiles here too.
        let staged = mods.join(&name);
        fs::create_dir_all(&staged).expect("staged folder");
        let ini = fs::read_to_string(dir.join("mod.ini")).expect("mod.ini");
        let head: String = ini
            .lines()
            .take_while(|line| !line.starts_with('['))
            .map(|line| format!("{line}\n"))
            .collect();
        fs::write(staged.join("mod.ini"), head).expect("staged mod.ini");
        fs::copy(dir.join("init.luau"), staged.join("init.luau")).expect("staged init.luau");
        let mut host = Host::new(Options {
            mods_dir: mods.clone(),
            data_dir: Some(data.clone()),
            log_path: None,
            engine_path: Some(PathBuf::from(ENGINE)),
            module_path: Some(mods_dll()),
        });
        host.enable(&[name.as_str()]);
        let status = host.statuses().remove(0);
        // A call to a function this phase lacks fails when it runs, and the note allows that.
        // A syntax error is never allowed.
        let reason = status.reason.unwrap_or_default();
        assert!(!reason.starts_with("syntax error"), "{name}: {reason}");
    }
    let _ = fs::remove_dir_all(&root);
}
