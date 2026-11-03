//! The settings modal's DLL, end to end through the real loader (Windows only; the tests run
//! under Wine in `scripts/verify.sh`): `rusty_ui.dll` is loaded by `platform::ui::loader`, the
//! session's VT output is fed to `core::vt::Terminal` (as the window does), and the screens are
//! compared with golden snapshots in `tests/golden_modal/`. `UPDATE_GOLDEN=1 cargo test --test
//! modal_dll` rewrites them: review the diff by hand.
#![cfg(windows)]

use rterm::core::modal::{
    records, ACTION_CHANGED, ACTION_CLOSE, ACTION_FLUSH, ACTION_REVERT, ACTION_WAKE, NOTICE_ERR,
};
use rterm::core::vt::Terminal;
use rterm::platform::ui::loader::{Module, Session};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

const GOLDEN_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden_modal");

const ESC: &[u8] = b"\x1b";
const DOWN: &[u8] = b"\x1b[B";
const LEFT: &[u8] = b"\x1b[D";
const CTRL_S: &[u8] = b"\x13";
const F5: &[u8] = b"\x1b[15~";

/// The settings DLL of this test program's profile folder (`verify.sh` builds it there).
fn dll_path() -> PathBuf {
    let exe = std::env::current_exe().expect("the test program");
    exe.parent()
        .and_then(Path::parent)
        .expect("the profile folder")
        .join("rusty_ui.dll")
}

fn module() -> Rc<Module> {
    Module::load(&dll_path()).unwrap_or_else(|e| panic!("{e}"))
}

/// A session and the virtual screen it draws into, like the window's modal.
struct Screen {
    session: Session,
    term: Terminal,
}

impl Screen {
    fn open(module: &Rc<Module>, cfg: &str, path: &Path, cols: usize, rows: usize) -> Screen {
        let session = Session::open(module, cfg, path, (cols as u32, rows as u32), false)
            .expect("the DLL opens a session");
        let mut screen = Screen {
            session,
            term: Terminal::new(cols, rows),
        };
        screen.pump();
        screen
    }

    /// Takes the output (the window feeds it to the virtual screen) and the action records.
    fn pump(&mut self) -> Vec<(u8, Vec<u8>)> {
        let bytes = self.session.output().expect("output");
        self.term.feed(&bytes);
        let actions = self.session.actions().expect("actions");
        records(&actions)
            .expect("well-formed actions")
            .into_iter()
            .map(|(kind, payload)| (kind, payload.to_vec()))
            .collect()
    }

    fn input(&mut self, bytes: &[u8]) -> Vec<(u8, Vec<u8>)> {
        assert_eq!(self.session.input(bytes), 0);
        self.pump()
    }

    fn snapshot(&self) -> String {
        self.term.grid.snapshot()
    }
}

/// Compares `actual` with the golden file `name`, or writes it when `UPDATE_GOLDEN` is set.
fn golden(name: &str, actual: &str) {
    let path = Path::new(GOLDEN_DIR).join(format!("{name}.out"));
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        fs::create_dir_all(GOLDEN_DIR).expect("the golden folder");
        fs::write(&path, actual).expect("write the golden file");
        return;
    }
    let expected = fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{}: {e} (run with UPDATE_GOLDEN=1)", path.display()));
    assert_eq!(actual, expected, "{name} differs from {}", path.display());
}

fn kinds(actions: &[(u8, Vec<u8>)]) -> Vec<u8> {
    actions.iter().map(|(kind, _)| *kind).collect()
}

/// A path the tests that never save do not write (and that shows the same in every golden).
fn scratch_path() -> PathBuf {
    PathBuf::from("rusty.conf")
}

#[test]
fn the_dll_speaks_the_abi_version_of_this_terminal() {
    // `Module::load` refuses any other version, so loading is the check.
    let _ = module();
}

#[test]
fn the_settings_screen_is_drawn_into_the_virtual_screen() {
    let module = module();
    let screen = Screen::open(&module, "", &scratch_path(), 100, 30);
    let text = screen.snapshot();
    assert!(!text.trim().is_empty(), "the first frame is drawn");
    golden("main_100x30", &text);
}

#[test]
fn a_key_moves_the_selection_and_is_drawn_again() {
    let module = module();
    let mut screen = Screen::open(&module, "", &scratch_path(), 100, 30);
    let before = screen.snapshot();
    screen.input(DOWN);
    let after = screen.snapshot();
    assert_ne!(before, after, "Down changes the screen");
    golden("down_100x30", &after);
}

#[test]
fn a_resize_redraws_at_the_new_size() {
    let module = module();
    let mut screen = Screen::open(&module, "", &scratch_path(), 100, 30);
    assert_eq!(screen.session.resize(60, 18), 0);
    screen.term.resize(60, 18);
    screen.pump();
    golden("main_60x18", &screen.snapshot());
}

#[test]
fn esc_on_a_clean_file_closes_and_says_so_once() {
    let module = module();
    let mut screen = Screen::open(&module, "", &scratch_path(), 100, 30);
    let actions = screen.input(ESC);
    assert!(kinds(&actions).contains(&ACTION_CLOSE), "{actions:?}");
    // A session that asked to close stays quiet.
    assert!(!kinds(&screen.input(ESC)).contains(&ACTION_CLOSE));
}

#[test]
fn every_frame_asks_for_a_wake_up() {
    let module = module();
    let mut screen = Screen::open(&module, "", &scratch_path(), 100, 30);
    assert!(kinds(&screen.pump()).contains(&ACTION_WAKE));
}

/// Category 4 (Cursor), its first row's option to the left (cursor blink off): a committed
/// change is reported as the whole new text, and the DLL does not write the file itself. Ctrl+S
/// asks the host to write now.
#[test]
fn a_change_is_reported_as_the_whole_text_and_the_dll_never_writes() {
    let module = module();
    let dir = std::env::temp_dir().join(format!("rusty-modal-dll-save-{}", std::process::id()));
    fs::create_dir_all(&dir).expect("a scratch folder");
    let path = dir.join("rusty.conf");
    fs::write(&path, "").expect("the config");
    let mut screen = Screen::open(&module, "", &path, 100, 30);
    screen.input(b"4");
    screen.input(DOWN);
    let actions = screen.input(LEFT);
    let changed = actions
        .iter()
        .find(|(kind, _)| *kind == ACTION_CHANGED)
        .expect("a change action");
    let text = String::from_utf8(changed.1.clone()).expect("UTF-8");
    assert!(text.contains("blink = false"), "{text}");
    assert_eq!(
        fs::read_to_string(&path).expect("the file"),
        "",
        "not written"
    );
    let actions = screen.input(CTRL_S);
    assert!(kinds(&actions).contains(&ACTION_FLUSH), "{actions:?}");
    assert_eq!(
        fs::read_to_string(&path).expect("the file"),
        "",
        "still not written"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn set_text_replaces_the_file_without_a_change_and_keeps_the_place() {
    let module = module();
    let mut screen = Screen::open(&module, "", &scratch_path(), 100, 30);
    screen.input(b"4");
    screen.input(DOWN);
    let rc = screen.session.set_text("[cursor]\nblink = true\n");
    assert_eq!(rc, 0);
    let actions = screen.pump();
    assert!(!kinds(&actions).contains(&ACTION_CHANGED), "{actions:?}");
    // Still on the Cursor category, on the row that was selected.
    assert!(
        screen.snapshot().contains("Cursor"),
        "{}",
        screen.snapshot()
    );
}

#[test]
fn an_invalid_text_is_shown_as_a_warning_and_nothing_panics() {
    let module = module();
    let mut screen = Screen::open(&module, "", &scratch_path(), 100, 30);
    assert_eq!(screen.session.set_text("[window]\ncols = nope\n"), 0);
    screen.pump();
    assert!(screen.snapshot().contains("Line"), "{}", screen.snapshot());
    // Still a working session.
    assert!(!kinds(&screen.input(DOWN)).contains(&ACTION_CLOSE));
}

#[test]
fn f5_asks_for_a_revert_and_a_notice_is_drawn() {
    let module = module();
    let mut screen = Screen::open(&module, "", &scratch_path(), 100, 30);
    let actions = screen.input(F5);
    assert!(kinds(&actions).contains(&ACTION_REVERT), "{actions:?}");
    assert_eq!(screen.session.notice(NOTICE_ERR, "boom marker"), 0);
    screen.pump();
    assert!(
        screen.snapshot().contains("boom marker"),
        "{}",
        screen.snapshot()
    );
}
