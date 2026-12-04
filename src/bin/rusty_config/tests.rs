//! Golden screens and end-to-end flows of the settings UI, driven with plain events.
//!
//! Golden files live in `tests/golden_settings/<screen>_<W>x<H>.out`: the frame is presented to
//! VT bytes, fed to `rterm::core::vt::Terminal` and compared as a grid snapshot (text plus
//! colours and attributes). `UPDATE_GOLDEN=1 cargo test --bin rusty-config` rewrites them;
//! review the diff by hand.

use super::app::{App, Mode};
use super::event::{Button, Event, MouseEvent, MouseKind};
use super::screen::{Buffer, Presenter, Rect};
use super::script;
use rterm::core::config::LogoMode;
use rterm::core::settings::schema::{Setting, SETTINGS};
use rterm::core::settings::Store;
use rterm::core::vt::Terminal;
use std::fs;
use std::path::{Path, PathBuf};

const GOLDEN_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden_settings");
const SHOWN_PATH: &str = "~/.config/rusty/rusty.conf";

/// A config path no test shares and no test leaves behind in the repository.
fn scratch_path() -> PathBuf {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir()
        .join(format!("rusty-config-ui-app-{}-{n}", std::process::id()))
        .join("rusty.conf")
}

fn app_with(text: &str, size: (usize, usize)) -> App {
    App::new(Store::new(text), scratch_path(), size)
}

fn run(app: &mut App, keys: &str) {
    for event in script::parse(keys).unwrap() {
        app.handle(event);
    }
}

fn screen(text: &str, size: (usize, usize), keys: &str) -> App {
    let mut app = app_with(text, size);
    run(&mut app, keys);
    app
}

fn snapshot_of(frame: &Buffer) -> String {
    let mut term = Terminal::new(frame.w, frame.h);
    term.feed(&Presenter::new().render(frame));
    assert_eq!(term.grid.check_invariants(), Ok(()));
    term.grid.snapshot()
}

fn golden(name: &str, app: &mut App) {
    let (w, h) = app.size;
    // The header shows the path: use a fixed one so the files do not depend on the machine.
    let real = std::mem::replace(&mut app.path, PathBuf::from(SHOWN_PATH));
    let actual = snapshot_of(&app.render());
    app.path = real;
    let path = Path::new(GOLDEN_DIR).join(format!("{name}_{w}x{h}.out"));
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        fs::create_dir_all(GOLDEN_DIR).unwrap();
        fs::write(&path, &actual).unwrap();
    }
    let expected = fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{}: {e} (run with UPDATE_GOLDEN=1)", path.display()));
    assert!(
        expected == actual,
        "{name} {w}x{h} differs from {}\n--- actual ---\n{actual}",
        path.display()
    );
}

/// A config with a few user changes, so modified markers and badges show.
const SAMPLE: &str = "\
# my settings
[font]
size = 13.5

[cursor]
blink = false

[keys]
ctrl+t = new_tab
ctrl+shift+t = none
";

const SIZES: [(usize, usize); 2] = [(100, 30), (60, 18)];

#[test]
fn golden_screens_at_both_sizes() {
    let screens = [
        ("main", ""),
        ("font", "3"),
        ("cursor", "4"),
        ("window", "5"),
        ("scrolling", "6"),
        ("mouse", "7"),
        ("clipboard", "8,down,down"),
        ("shortcuts", "9"),
        ("shell", "0"),
        ("palette", "2,down,down"),
        ("themes", "enter"),
        ("color", "down,enter"),
        ("fonts", "3,enter"),
        ("edit", "5,enter,backspace,text:9x"),
        ("capture", "9,enter"),
        ("conflict", "9,enter,ctrl+shift+w"),
        ("search", "/,text:col"),
        ("search_empty", "/,text:zzzz"),
        ("confirm", "4,right,esc"),
        ("help", "?"),
        ("light", "enter,down,enter"),
        ("sidebar_focus", "shift+tab"),
    ];
    for (w, h) in SIZES {
        for (name, keys) in screens {
            let mut app = screen(SAMPLE, (w, h), keys);
            golden(name, &mut app);
        }
    }
}

/// The header wordmark in each `[graphics] logo` mode, on the Window screen where the setting is
/// listed. Text and image are pinned by the config; auto is pinned with the terminal's yes.
#[test]
fn golden_header_logo_modes() {
    for mode in ["text", "image"] {
        let mut app = screen(
            &format!("{SAMPLE}[graphics]\nlogo = {mode}\n"),
            (100, 30),
            "5",
        );
        golden(&format!("logo_{mode}"), &mut app);
    }
    let mut app = screen(SAMPLE, (100, 30), "5");
    app.answer_picture_query(true);
    golden("logo_auto", &mut app);
}

/// The header has three forms: the 5-row wordmark (100x30 above), the 3-row one for shorter or
/// narrower windows and the plain-text line (60x18 above). Pinned here for the middle form, in
/// both palettes and with the file warning that then gets its own banner row.
#[test]
fn golden_compact_wordmark_sizes() {
    for size in [(80, 27), (60, 24)] {
        let mut app = screen(SAMPLE, size, "");
        golden("main", &mut app);
        let mut app = screen(SAMPLE, size, "enter,down,enter");
        golden("light", &mut app);
        let mut app = screen("[font]\nsize = 500\n", size, "");
        golden("file_error", &mut app);
    }
}

#[test]
fn the_header_can_show_a_neutral_path_instead_of_the_real_one() {
    let mut app = screen(SAMPLE, (100, 30), "");
    app.shown_path = Some("C:\\Users\\dev\\AppData\\Roaming\\Rusty\\rusty.conf".into());
    let frame = app.render();
    let header: String = (0..7).map(|y| frame.row_text(y)).collect();
    assert!(header.contains("C:\\Users\\dev\\AppData\\Roaming\\Rusty\\rusty.conf"));
    assert!(!header.contains("rusty-config-ui-app"));
}

#[test]
fn golden_toasts_and_file_errors() {
    let mut app = screen("[font]\nsize = 500\n", (100, 30), "");
    golden("file_error", &mut app);
    let mut app = screen("[font]\nsize = 500\n", (60, 18), "");
    golden("file_error", &mut app);
    app.toast(super::app::ToastKind::Ok, "Saved ✓");
    golden("toast", &mut app);
}

#[test]
fn every_golden_screen_is_pure_vt_that_a_terminal_accepts() {
    // No screen may leave the terminal in a odd mode: sync output is closed on every frame.
    for (name, keys) in [("main", ""), ("themes", "enter"), ("help", "?")] {
        let mut app = screen(SAMPLE, (100, 30), keys);
        let bytes = Presenter::new().render(&app.render());
        let text = String::from_utf8(bytes).unwrap();
        assert!(text.starts_with("\x1b[?2026h"), "{name}");
        assert!(text.ends_with("\x1b[?2026l"), "{name}");
        assert_eq!(text.matches("\x1b[?2026h").count(), 1, "{name}");
    }
}

#[test]
fn frames_diffed_across_a_whole_session_equal_fresh_paints() {
    let mut app = app_with(SAMPLE, (100, 30));
    let mut presenter = Presenter::new();
    let mut screen = Terminal::new(100, 30);
    let session = "down,down,right,right,enter,down,enter,esc,/,text:size,enter,right,\
                   left,end,pageup,9,enter,esc,esc,?,x,3,enter,text:fira,esc,tab,down";
    for event in script::parse(session).unwrap() {
        app.handle(event);
        let frame = app.render();
        screen.feed(&presenter.render(&frame));
        let fresh = snapshot_of(&frame);
        let body = |s: &str| s[s.find("--- text").unwrap()..].to_string();
        assert_eq!(body(&screen.grid.snapshot()), body(&fresh));
    }
}

#[test]
fn rendering_works_at_every_size_down_to_the_minimum() {
    for w in 60..=120 {
        for h in 18..=34 {
            for keys in ["", "enter", "9,enter", "/,text:a", "?"] {
                let mut app = screen(SAMPLE, (w, h), keys);
                let frame = app.render();
                assert_eq!((frame.w, frame.h), (w, h));
            }
        }
    }
}

#[test]
fn a_terminal_below_the_minimum_gets_a_message_instead_of_a_crash() {
    let mut app = app_with("", (40, 10));
    let frame = app.render();
    assert!(frame.row_text(5).contains("Make the window larger"));
    run(&mut app, "enter,down,esc");
}

// ----- editing flows -------------------------------------------------------------------------

fn setting(section: &str, key: &str) -> &'static Setting {
    Setting::find(section, key).unwrap()
}

#[test]
fn sliders_toggles_and_choices_edit_the_text() {
    let mut app = screen("", (100, 30), "3,down,down,right,right,right,right");
    assert_eq!(app.store.plain(setting("font", "size")), "14");
    run(&mut app, "pageup");
    assert_eq!(app.store.plain(setting("font", "size")), "16");
    run(&mut app, "pagedown,pagedown,left");
    assert_eq!(app.store.plain(setting("font", "size")), "11.5");
    run(&mut app, "4");
    assert!(app.rows()[0].label == "Shape");
    run(&mut app, "right");
    assert_eq!(app.store.plain(setting("cursor", "style")), "bar");
    run(&mut app, "space,space");
    assert_eq!(app.store.plain(setting("cursor", "style")), "block");
    run(&mut app, "down,left");
    assert_eq!(app.store.plain(setting("cursor", "blink")), "false");
    run(&mut app, "right");
    assert_eq!(app.store.plain(setting("cursor", "blink")), "true");
    run(&mut app, "enter");
    assert_eq!(app.store.plain(setting("cursor", "blink")), "false");
}

#[test]
fn backspace_restores_the_default_of_the_selected_row() {
    let mut app = screen(SAMPLE, (100, 30), "3,down,down");
    assert_eq!(app.store.plain(setting("font", "size")), "13.5");
    run(&mut app, "backspace");
    assert_eq!(app.store.plain(setting("font", "size")), "12");
    assert!(!app.store.text().contains("size"));
    assert!(app.toast.as_ref().unwrap().text.contains("reset"));
    run(&mut app, "delete");
    assert!(app.toast.as_ref().unwrap().text.contains("already"));
}

#[test]
fn typing_an_exact_number_validates_it() {
    let mut app = screen("", (100, 30), "5,enter");
    let Mode::Edit(state) = &app.mode else {
        panic!("expected the inline editor");
    };
    assert_eq!(state.input.text(), "120");
    run(&mut app, "backspace,backspace,backspace,text:5000,enter");
    let Mode::Edit(state) = &app.mode else {
        panic!("a bad value keeps the editor open");
    };
    assert!(state.error.as_deref().unwrap().contains("10 to 1000"));
    run(
        &mut app,
        "backspace,backspace,backspace,backspace,text:90,enter",
    );
    assert!(matches!(app.mode, Mode::Browse));
    assert_eq!(app.store.plain(setting("window", "cols")), "90");
    run(&mut app, "down,enter,esc");
    assert_eq!(app.store.plain(setting("window", "rows")), "30");
}

#[test]
fn text_settings_are_edited_inline() {
    let mut app = screen("", (100, 30), "0,enter");
    run(&mut app, "ctrl+u,text:pwsh.exe -NoLogo,enter");
    assert_eq!(
        app.store.plain(setting("shell", "program")),
        "pwsh.exe -NoLogo"
    );
    assert!(app.store.text().contains("program = \"pwsh.exe -NoLogo\""));
    run(&mut app, "enter,ctrl+u,enter");
    let Mode::Edit(state) = &app.mode else {
        panic!("empty is rejected");
    };
    assert!(state.error.is_some());
}

#[test]
fn the_theme_picker_applies_a_theme_and_survives_cancel() {
    let mut app = screen("", (100, 30), "enter,down,esc");
    assert_eq!(app.store.config().colors.theme, "rusty-dark");
    assert!(!app.store.is_dirty());
    run(&mut app, "enter,down,enter");
    assert_eq!(app.store.config().colors.theme, "rusty-light");
    assert!(app.store.is_dirty());
    assert!(app.toast.as_ref().unwrap().text.contains("Rusty Light"));
    run(&mut app, "enter,end,enter");
    assert_eq!(app.store.config().colors.theme, "solarized-light");
    // A light terminal theme makes the UI itself light.
    let frame = app.render();
    assert!(rterm::core::chrome::palette::luminance(frame.cell(0, 0).bg) > 0.8);
}

#[test]
fn the_colour_editor_changes_channels_and_hex() {
    let mut app = screen("", (100, 30), "down,down,enter");
    assert!(matches!(&app.mode, Mode::Color(s) if s.rgb == [0x16, 0x18, 0x1d]));
    run(&mut app, "right,right,shift+right,tab,end,tab,home");
    let Mode::Color(state) = &app.mode else {
        panic!("colour editor expected");
    };
    assert_eq!(state.rgb, [0x16 + 2 + 16, 255, 0]);
    run(&mut app, "enter");
    assert_eq!(app.store.plain(setting("colors", "background")), "#28ff00");
    run(&mut app, "enter,tab,tab,tab,ctrl+u,text:#336699,enter");
    assert_eq!(app.store.plain(setting("colors", "background")), "#336699");
    run(&mut app, "enter,tab,tab,tab,ctrl+u,text:zz,esc");
    assert_eq!(app.store.plain(setting("colors", "background")), "#336699");
    run(&mut app, "enter,tab,tab,tab,ctrl+u,text:12,enter");
    assert!(
        matches!(app.mode, Mode::Color(_)),
        "an invalid hex keeps the editor"
    );
}

#[test]
fn the_font_picker_filters_and_accepts_free_text() {
    let mut app = screen("", (100, 30), "3,enter,text:fira,down");
    let Mode::Font(state) = &app.mode else {
        panic!("font picker expected");
    };
    let items = state.items();
    assert_eq!(items.len(), 2, "{items:?}");
    run(&mut app, "up,enter");
    assert_eq!(app.store.plain(setting("font", "family")), "Fira Code");
    run(&mut app, "down,enter,text:My Custom Mono,down,enter");
    assert_eq!(
        app.store.plain(setting("font", "fallback")),
        "My Custom Mono"
    );
}

#[test]
fn shortcut_capture_binds_replaces_and_removes() {
    let mut app = screen("", (100, 30), "9,enter,ctrl+t");
    assert_eq!(
        app.store.bindings("new_tab"),
        [rterm::core::settings::chords::parse_chord("ctrl+t").unwrap()]
    );
    assert!(matches!(app.mode, Mode::Browse));
    // A chord owned by another action asks first.
    run(&mut app, "enter,ctrl+shift+w");
    assert!(matches!(&app.mode, Mode::Capture(s) if s.pending.is_some()));
    run(&mut app, "esc");
    assert_eq!(
        app.store.owner(&chord("ctrl+shift+w")).as_deref(),
        Some("close_pane")
    );
    run(&mut app, "enter,ctrl+shift+w,enter");
    assert_eq!(
        app.store.owner(&chord("ctrl+shift+w")).as_deref(),
        Some("new_tab")
    );
    assert!(app.store.bindings("close_pane").is_empty());
    run(&mut app, "enter,backspace");
    assert!(app.store.bindings("new_tab").is_empty());
    run(&mut app, "backspace");
    assert_eq!(app.store.bindings("new_tab"), [chord("ctrl+shift+t")]);
    // Plain Esc cancels; a lone modifier-less letter is a valid chord.
    run(&mut app, "enter,esc");
    assert!(matches!(app.mode, Mode::Browse));
}

fn chord(text: &str) -> rterm::core::config::KeyChord {
    rterm::core::settings::chords::parse_chord(text).unwrap()
}

#[test]
fn search_jumps_to_the_setting() {
    let mut app = screen("", (100, 30), "/,text:blink");
    let Mode::Search(state) = &app.mode else {
        panic!("search expected");
    };
    assert_eq!(SETTINGS[state.hits[0].index].label, "Blink");
    run(&mut app, "enter");
    assert!(matches!(app.mode, Mode::Browse));
    assert_eq!(app.current().unwrap().label, "Blink");
    assert_eq!(app.cats[app.cat].label(), "Cursor");
    run(&mut app, "/,esc");
    assert_eq!(app.current().unwrap().label, "Blink");
    run(&mut app, "/,text:zzz,enter");
    assert!(matches!(app.mode, Mode::Browse));
}

#[test]
fn navigation_between_sidebar_and_panel() {
    let mut app = screen("", (100, 30), "shift+tab,down,down");
    assert_eq!(app.cats[app.cat].label(), "Font");
    run(&mut app, "right,down");
    assert_eq!(app.sel, 1);
    run(&mut app, "tab,j,j");
    assert_eq!(app.cats[app.cat].label(), "Window");
    run(&mut app, "l,end");
    assert_eq!(
        app.sel, 10,
        "the Window page has eleven rows (the header logo is the last)"
    );
    run(&mut app, "home,left");
    // Rows 0 is a slider here, so left adjusts instead of leaving the panel.
    assert!(app.store.is_dirty());
    run(&mut app, "6,down,left");
    assert_eq!(app.cats[app.cat].label(), "Scrolling");
}

#[test]
fn left_on_a_row_without_a_slider_goes_back_to_the_sidebar() {
    let mut app = screen("", (100, 30), "enter,esc,left,up");
    assert_eq!(app.cats.len(), 11);
    assert_eq!(app.cat, 0);
    assert_eq!(app.focus, super::app::Focus::Sidebar);
    run(&mut app, "k,j,end");
    assert_eq!(app.cat, 10);
}

// ----- save and quit -----------------------------------------------------------------------------

fn temp_path(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rusty-config-ui-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir.join("rusty.conf")
}

fn app_on(path: &Path) -> App {
    let text = rterm::core::settings::file::load(path).unwrap();
    App::new(Store::new(&text), path.to_path_buf(), (100, 30))
}

#[test]
fn ctrl_s_saves_atomically_and_toasts() {
    let path = temp_path("save");
    let mut app = app_on(&path);
    run(&mut app, "4,down,left,ctrl+s");
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "[cursor]\nblink = false\n"
    );
    assert!(!app.store.is_dirty());
    let toast = app.toast.as_ref().unwrap();
    assert_eq!(toast.text, "Saved ✓");
    assert_eq!(toast.kind, super::app::ToastKind::Ok);
    run(&mut app, "ctrl+s");
    assert_eq!(app.toast.as_ref().unwrap().text, "Nothing to save");
    run(&mut app, "esc");
    assert!(app.quit, "quitting without changes needs no question");
}

#[test]
fn quitting_with_unsaved_changes_asks_first() {
    let path = temp_path("quit");
    let mut app = app_on(&path);
    run(&mut app, "4,down,left,esc");
    assert!(matches!(app.mode, Mode::Confirm(0)));
    assert!(!app.quit);
    run(&mut app, "esc");
    assert!(matches!(app.mode, Mode::Browse) && !app.quit);
    run(&mut app, "q,right,enter");
    assert!(app.quit, "Discard quits");
    assert!(!path.exists(), "nothing was written");
    let mut app = app_on(&path);
    run(&mut app, "4,down,left,q,enter");
    assert!(app.quit);
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "[cursor]\nblink = false\n"
    );
    let mut app = app_on(&path);
    run(&mut app, "4,down,right,ctrl+c,d");
    assert!(app.quit);
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "[cursor]\nblink = false\n"
    );
}

#[test]
fn a_read_only_file_reports_the_error_and_stays_open() {
    let path = temp_path("readonly");
    fs::write(&path, "[cursor]\nblink = true\n").unwrap();
    let mut perms = fs::metadata(&path).unwrap().permissions();
    perms.set_readonly(true);
    fs::set_permissions(&path, perms).unwrap();
    let mut app = app_on(&path);
    run(&mut app, "4,down,left,ctrl+s");
    let toast = app.toast.as_ref().unwrap();
    assert_eq!(toast.kind, super::app::ToastKind::Err);
    assert!(toast.text.contains("read-only"), "{}", toast.text);
    assert!(app.store.is_dirty());
    run(&mut app, "q,enter");
    assert!(!app.quit, "a failed save keeps the dialog");
    assert!(matches!(app.mode, Mode::Confirm(_)));
    let mut perms = fs::metadata(&path).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    perms.set_readonly(false);
    fs::set_permissions(&path, perms).unwrap();
}

#[test]
fn a_file_that_still_has_errors_after_saving_warns() {
    let path = temp_path("broken");
    fs::write(&path, "this is not valid\n[cursor]\nblink = true\n").unwrap();
    let mut app = app_on(&path);
    assert!(app.file_warning().unwrap().starts_with("Line 1"));
    run(&mut app, "4,down,left,ctrl+s");
    let toast = app.toast.as_ref().unwrap();
    assert_eq!(toast.kind, super::app::ToastKind::Warn);
    assert!(toast.text.starts_with("Saved, but line 1"));
    assert!(fs::read_to_string(&path)
        .unwrap()
        .contains("this is not valid"));
}

#[test]
fn toasts_expire() {
    use std::time::{Duration, Instant};
    let mut app = app_with("", (100, 30));
    assert_eq!(app.tick(Instant::now()), None);
    app.toast(super::app::ToastKind::Ok, "Saved ✓");
    let left = app.tick(Instant::now()).unwrap();
    assert!(left <= Duration::from_secs(3));
    assert_eq!(app.tick(Instant::now() + Duration::from_secs(10)), None);
    assert!(app.toast.is_none());
}

// ----- mouse ---------------------------------------------------------------------------------------

fn mouse(kind: MouseKind, col: usize, row: usize) -> Event {
    Event::Mouse(MouseEvent { kind, col, row })
}

fn click(app: &mut App, col: usize, row: usize) {
    app.render();
    app.handle(mouse(MouseKind::Down(Button::Left), col, row));
    app.handle(mouse(MouseKind::Up(Button::Left), col, row));
}

#[test]
fn clicking_categories_rows_and_toggles() {
    let mut app = screen("", (100, 30), "");
    app.render();
    // The eleven sidebar items sit two rows apart starting at row 7, right under the 7-row
    // wordmark: the column has no frame, so they fill its 22 rows.
    click(&mut app, 8, 7 + 2 * 3);
    assert_eq!(app.cats[app.cat].label(), "Cursor");
    // The second row is the Blink toggle: its value area toggles it.
    app.render();
    let row_y = app.layout().unwrap().list.y + 2;
    click(&mut app, 70, row_y);
    assert_eq!(app.store.plain(setting("cursor", "blink")), "false");
    assert_eq!(app.sel, 1);
    // Clicking a chip of the shape control chooses that option.
    let first = app.layout().unwrap().list.y;
    app.render();
    let chip = (30..100)
        .find(|&x| {
            matches!(
                app.hits.at(x, first),
                Some((_, super::app::Hit::Choice(0, 2)))
            )
        })
        .expect("underline chip");
    click(&mut app, chip, first);
    assert_eq!(app.store.plain(setting("cursor", "style")), "underline");
}

#[test]
fn the_row_under_the_pointer_is_highlighted_until_a_dialog_covers_it() {
    let mut app = screen("", (100, 30), "");
    let list = app.layout().unwrap().list;
    let (x, y) = (list.x + 6, list.y + 4);
    let plain = app.render().cell(x, y).bg;
    app.handle(mouse(MouseKind::Moved, x, y));
    let hot = app.render().cell(x, y).bg;
    assert_ne!(hot, plain, "the row under the pointer changes colour");
    assert_eq!(app.sel, 0, "hovering selects nothing");
    // The selected row keeps its own colour under the pointer.
    let selected = app.render().cell(x, list.y).bg;
    app.handle(mouse(MouseKind::Moved, x, list.y));
    assert_eq!(app.render().cell(x, list.y).bg, selected);
    // Moving away puts the first colour back.
    assert_eq!(app.render().cell(x, y).bg, plain);
}

#[test]
fn dragging_a_slider_sets_the_value() {
    let mut app = screen("", (100, 30), "3,down,down");
    app.render();
    let y = app.layout().unwrap().list.y + 4;
    let (track, _) = (26..100)
        .filter_map(|x| app.hits.at(x, y))
        .find(|(_, h)| matches!(h, super::app::Hit::Slider(2)))
        .unwrap();
    app.handle(mouse(MouseKind::Down(Button::Left), track.x, y));
    assert_eq!(app.store.plain(setting("font", "size")), "4");
    app.handle(mouse(MouseKind::Drag(Button::Left), track.right() - 1, y));
    assert_eq!(app.store.plain(setting("font", "size")), "100");
    app.handle(mouse(MouseKind::Drag(Button::Left), track.x + 7, y + 3));
    let size: f64 = app.store.plain(setting("font", "size")).parse().unwrap();
    assert!((40.0..60.0).contains(&size), "{size}");
    app.handle(mouse(MouseKind::Up(Button::Left), track.x, y));
    app.handle(mouse(MouseKind::Drag(Button::Left), track.x, y));
    assert_eq!(app.store.plain(setting("font", "size")), format!("{size}"));
}

#[test]
fn the_wheel_moves_the_selection_and_the_categories() {
    let mut app = screen("", (100, 30), "9");
    app.render();
    app.handle(mouse(MouseKind::ScrollDown, 60, 12));
    assert_eq!(app.sel, 3);
    app.handle(mouse(MouseKind::ScrollUp, 60, 12));
    assert_eq!(app.sel, 0);
    app.handle(mouse(MouseKind::ScrollDown, 5, 12));
    assert_eq!(app.cats[app.cat].label(), "Shell");
}

#[test]
fn clicks_work_inside_dialogs() {
    let mut app = screen("", (100, 30), "enter");
    app.render();
    let (row, _) = (0..30)
        .flat_map(|y| (0..100).map(move |x| (x, y)))
        .filter_map(|(x, y)| app.hits.at(x, y).map(|(_, h)| (h, (x, y))))
        .find(|(h, _)| *h == super::app::Hit::Item(3))
        .map(|(_, pos)| (pos, ()))
        .unwrap();
    click(&mut app, row.0, row.1);
    assert!(matches!(&app.mode, Mode::Theme(s) if s.nav.sel == 3));
    click(&mut app, row.0, row.1);
    assert!(matches!(app.mode, Mode::Browse));
    assert_eq!(app.store.config().colors.theme, "one-dark");
    // Clicking outside a dialog cancels it.
    run(&mut app, "enter");
    click(&mut app, 0, 0);
    assert!(matches!(app.mode, Mode::Browse));
    // The Cancel button of the confirm dialog.
    let mut app = screen("", (100, 30), "4,right,esc");
    app.render();
    let button = (0..100)
        .find(|&x| matches!(app.hits.at(x, 15), Some((_, super::app::Hit::Button(2)))))
        .unwrap();
    click(&mut app, button, 15);
    assert!(matches!(app.mode, Mode::Browse) && !app.quit);
}

#[test]
fn colour_dialog_sliders_respond_to_clicks() {
    let mut app = screen("", (100, 30), "down,enter");
    app.render();
    let (track, _) = (0..100)
        .filter_map(|x| app.hits.at(x, 15))
        .find(|(_, h)| matches!(h, super::app::Hit::Slider(1)))
        .unwrap();
    click(&mut app, track.right() - 1, 15);
    assert!(matches!(&app.mode, Mode::Color(s) if s.rgb[1] == 255 && s.field == 1));
    app.handle(mouse(MouseKind::Drag(Button::Left), track.x, 15));
    assert!(matches!(&app.mode, Mode::Color(s) if s.rgb[1] == 0));
}

#[test]
fn resizing_keeps_the_state() {
    let mut app = screen("", (100, 30), "6,down");
    app.handle(Event::Resize(60, 18));
    let frame = app.render();
    assert_eq!((frame.w, frame.h), (60, 18));
    assert_eq!(app.cats[app.cat].label(), "Scrolling");
}

#[test]
fn long_lists_scroll_to_keep_the_selection_visible() {
    let mut app = screen("", (100, 18), "9");
    let list = app.layout().unwrap().list;
    run(&mut app, "end");
    app.render();
    // The Shortcuts category lists one row per action (the count grows with the actions).
    let last = SETTINGS.iter().filter(|s| s.is_chord()).count() - 1;
    assert_eq!(app.sel, last);
    assert!(app.scroll + list.h > last && app.scroll <= last);
    run(&mut app, "home");
    app.render();
    assert_eq!(app.scroll, 0);
    run(&mut app, "pagedown");
    assert_eq!(app.sel, list.h);
}

#[test]
fn the_sidebar_collapses_into_tabs_when_narrow() {
    let mut app = screen("", (60, 18), "");
    app.render();
    assert!(app.layout().unwrap().compact);
    // The dots at the right edge select categories.
    click(&mut app, 60 - 23 + 2 * 3, 1);
    assert_eq!(app.cats[app.cat].label(), "Cursor");
}

#[test]
fn help_closes_on_any_key() {
    let mut app = screen("", (100, 30), "?");
    assert!(matches!(app.mode, Mode::Help));
    run(&mut app, "x");
    assert!(matches!(app.mode, Mode::Browse));
    assert!(!app.store.is_dirty());
}

#[test]
fn digit_keys_reach_all_ten_categories_and_mouse_and_clipboard_settings_edit() {
    let mut app = screen("", (100, 30), "0");
    assert_eq!(app.cats[app.cat].label(), "Shell");
    run(&mut app, "7");
    assert_eq!(app.cats[app.cat].label(), "Mouse & selection");
    run(&mut app, "down,right");
    assert_eq!(
        app.store.plain(setting("mouse", "right_click")),
        "copy_or_paste"
    );
    // Three more steps go through paste and none and wrap to the first choice.
    run(&mut app, "right,right,right");
    assert_eq!(app.store.plain(setting("mouse", "right_click")), "menu");
    run(&mut app, "up,left");
    assert_eq!(
        app.store.plain(setting("mouse", "alternate_scroll")),
        "false"
    );
    run(&mut app, "8,end,enter");
    assert!(matches!(&app.mode, Mode::Edit(s) if s.input.text() == "1000000"));
    run(&mut app, "esc,right,right");
    assert_eq!(
        app.store.plain(setting("clipboard", "osc52_max_bytes")),
        "1020000"
    );
    run(&mut app, "pagedown");
    assert_eq!(
        app.store.plain(setting("clipboard", "osc52_max_bytes")),
        "20000"
    );
    assert!(app.store.text().contains("osc52_max_bytes = 20000"));
}

#[test]
fn an_action_with_two_default_chords_keeps_both_until_rebound() {
    let mut app = screen("", (100, 30), "9");
    assert_eq!(
        app.store.bindings("copy"),
        [chord("ctrl+shift+c"), chord("ctrl+insert")]
    );
    let copy = SETTINGS
        .iter()
        .find(|s| s.action() == Some("copy"))
        .unwrap();
    assert!(!app.store.is_modified(copy));
    app.store.bind("copy", chord("ctrl+shift+x"));
    assert_eq!(app.store.bindings("copy"), [chord("ctrl+shift+x")]);
    assert!(app.store.owner(&chord("ctrl+insert")).is_none());
    app.store.reset(copy);
    assert!(!app.store.is_modified(copy));
}

/// With the terminal drawing pictures the header wordmark is one picture over the same cells
/// (39 x 7 from column 2): the cells stay blank in the text, and the terminal holds the placement.
#[test]
fn the_header_picture_takes_the_wordmark_cells() {
    let mut app = screen(SAMPLE, (100, 30), "");
    app.answer_picture_query(true);
    golden("main_picture", &mut app);
    let frame = app.render();
    assert_eq!(frame.picture, Some(Rect::new(2, 0, 39, 7)));
    let mut term = Terminal::new(100, 30);
    term.grid.set_cell_pixels(8, 16);
    term.feed(&Presenter::new().render(&frame));
    let placements = term.grid.gfx.placements();
    assert_eq!(placements.len(), 1);
    let p = &placements[0];
    assert_eq!((p.line, p.col, p.cols, p.rows), (0, 2, 39, 7));
    // Off the picture the header is unchanged: the title sits at column 44.
    assert!(frame.row_text(3).contains("Settings"));
    // Text mode has no picture and paints the wordmark cells.
    let mut text = screen(SAMPLE, (100, 30), "");
    assert_eq!(text.render().picture, None);
}

/// Feeds every frame, in order, into a terminal (each frame is a diff of the one before).
fn feed_all(term: &mut Terminal, frames: &[Vec<u8>]) {
    for frame in frames {
        term.feed(frame);
    }
}

/// Sends frames through one presenter, the way the loop does, and returns the bytes of each.
fn presented(app: &mut App, keys: &str, presenter: &mut Presenter) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    for event in script::parse(keys).unwrap() {
        app.handle(event);
        out.push(presenter.render(&app.render()));
    }
    out
}

/// `[graphics] logo` with `--logo` left out: `text` never shows the picture and never asks the
/// terminal, `image` shows it without asking, and `auto` asks once and follows the answer.
#[test]
fn the_config_picks_the_header_wordmark() {
    let with = |mode: &str| format!("{SAMPLE}[graphics]\nlogo = {mode}\n");
    let mut text = app_with(&with("text"), (100, 30));
    assert!(!text.wants_picture_query());
    text.answer_picture_query(true);
    assert_eq!(text.render().picture, None);

    let mut image = app_with(&with("image"), (100, 30));
    assert!(!image.wants_picture_query());
    assert_eq!(image.render().picture, Some(Rect::new(2, 0, 39, 7)));

    let mut auto = app_with(SAMPLE, (100, 30));
    assert!(auto.wants_picture_query());
    assert_eq!(auto.render().picture, None);
    auto.answer_picture_query(true);
    assert!(!auto.wants_picture_query());
    assert_eq!(auto.render().picture, Some(Rect::new(2, 0, 39, 7)));
    let mut auto_no = app_with(SAMPLE, (100, 30));
    auto_no.answer_picture_query(false);
    assert_eq!(auto_no.render().picture, None);
}

/// `RUSTY_GRAPHICS` decides auto without a query, and `image` gives way to it when it says 0.
#[test]
fn the_environment_and_the_flag_outrank_the_config_as_documented() {
    let mut auto = app_with(SAMPLE, (100, 30));
    auto.graphics_env = Some(true);
    assert!(!auto.wants_picture_query());
    auto.resolve_logo();
    assert!(auto.image_logo);
    auto.graphics_env = Some(false);
    auto.answer_picture_query(true);
    assert!(!auto.image_logo);

    let mut image = app_with(&format!("{SAMPLE}[graphics]\nlogo = image\n"), (100, 30));
    image.graphics_env = Some(false);
    assert_eq!(image.render().picture, None);
    image.graphics_env = None;
    assert_eq!(image.render().picture, Some(Rect::new(2, 0, 39, 7)));

    // `--logo` wins over the file, both ways, and then nothing asks the terminal.
    let mut flag = app_with(&format!("{SAMPLE}[graphics]\nlogo = image\n"), (100, 30));
    flag.logo_flag = Some(LogoMode::Text);
    assert!(!flag.wants_picture_query());
    assert_eq!(flag.render().picture, None);
    let mut flag = app_with(&format!("{SAMPLE}[graphics]\nlogo = text\n"), (100, 30));
    flag.logo_flag = Some(LogoMode::Image);
    assert_eq!(flag.render().picture, Some(Rect::new(2, 0, 39, 7)));
}

/// Text mode never emits kitty graphics; image mode does; the TUI switch between them takes the
/// placement off by id and puts it back, with no orphan picture left behind.
#[test]
fn the_logo_setting_toggles_the_picture_without_orphans() {
    const DELETE: &[u8] = b"\x1b_Ga=d,d=i,i=7";
    let logo = || Setting::find("graphics", "logo").unwrap();
    let mut app = app_with(SAMPLE, (100, 30));
    app.answer_picture_query(true);
    let mut presenter = Presenter::new();
    let mut term = Terminal::new(100, 30);
    term.grid.set_cell_pixels(8, 16);
    term.feed(&presenter.render(&app.render()));
    assert_eq!(term.grid.gfx.placements().len(), 1);

    // Window screen, then the last row (Header logo). Enter cycles auto, image, text, auto.
    let frames = presented(
        &mut app,
        "5,down,down,down,down,down,down,down,down,down,down",
        &mut presenter,
    );
    feed_all(&mut term, &frames);
    assert_eq!(app.store.plain(logo()), "auto");
    assert_eq!(term.grid.gfx.placements().len(), 1);

    // Auto -> image: still one picture, the same placement.
    let frames = presented(&mut app, "enter", &mut presenter);
    feed_all(&mut term, &frames);
    assert_eq!(app.store.plain(logo()), "image");
    assert_eq!(term.grid.gfx.placements().len(), 1);

    // Image -> text: the picture comes off by its id, and the wordmark cells are painted.
    let frames = presented(&mut app, "enter", &mut presenter);
    assert_eq!(app.store.plain(logo()), "text");
    assert!(
        frames[0].windows(DELETE.len()).any(|w| w == DELETE),
        "no delete by id"
    );
    term.feed(&frames[0]);
    assert!(term.grid.gfx.placements().is_empty());
    assert!(app.render().picture.is_none());
    // The diffed screen shows the same text as a fresh paint of the frame (the wordmark is back).
    assert_eq!(text_of(&term), fresh_text(&mut app));

    // From here on text emits no graphics at all.
    let frames = presented(&mut app, "?,esc", &mut presenter);
    for bytes in &frames {
        assert!(
            !bytes.windows(3).any(|w| w == b"\x1b_G"),
            "{}",
            String::from_utf8_lossy(bytes)
        );
    }
    feed_all(&mut term, &frames);
    assert!(term.grid.gfx.placements().is_empty());

    // Text -> image (left goes back one): the picture comes back once, the data is not resent.
    let frames = presented(&mut app, "left", &mut presenter);
    assert_eq!(app.store.plain(logo()), "image");
    let back = String::from_utf8_lossy(&frames[0]).to_string();
    assert!(!back.contains("a=t,"), "picture data sent again");
    assert!(
        back.contains("a=p,i=7,p=1,c=39,r=7"),
        "no placement: {back:.80}"
    );
    term.feed(&frames[0]);
    assert_eq!(term.grid.gfx.placements().len(), 1);
    assert_eq!(text_of(&term), fresh_text(&mut app));
}

/// The text of a terminal from its `--- text` part on (the cursor line before it is left out).
fn text_of(term: &Terminal) -> String {
    let s = term.grid.snapshot();
    s[s.find("--- text").unwrap()..].to_string()
}

/// The text a fresh paint of the app's current frame gives, as `text_of` reads it.
fn fresh_text(app: &mut App) -> String {
    let mut fresh = Terminal::new(100, 30);
    fresh.grid.set_cell_pixels(8, 16);
    fresh.feed(&Presenter::new().render(&app.render()));
    text_of(&fresh)
}

/// Dialogs cover the header, so the picture goes and the header is blank under the scrim.
#[test]
fn a_dialog_takes_the_picture_off_the_header() {
    let mut app = screen(SAMPLE, (100, 30), "?");
    app.answer_picture_query(true);
    let frame = app.render();
    assert_eq!(frame.picture, None);
    let mut presenter = Presenter::new();
    let mut shown = Terminal::new(100, 30);
    shown.grid.set_cell_pixels(8, 16);
    let mut main = screen(SAMPLE, (100, 30), "");
    main.answer_picture_query(true);
    shown.feed(&presenter.render(&main.render()));
    assert_eq!(shown.grid.gfx.placements().len(), 1);
    shown.feed(&presenter.render(&frame));
    assert!(shown.grid.gfx.placements().is_empty());
}

/// A session with the picture: every diffed frame leaves the same text and the same placements
/// as a fresh paint, through dialogs, resizes and back.
#[test]
fn frames_diffed_with_the_picture_equal_fresh_paints() {
    let mut app = app_with(SAMPLE, (100, 30));
    app.answer_picture_query(true);
    let mut presenter = Presenter::new();
    let mut screen = Terminal::new(100, 30);
    screen.grid.set_cell_pixels(8, 16);
    let session = "down,enter,esc,?,esc,/,text:size,esc,2,enter,esc,tab,down";
    let placed = |t: &Terminal| -> Vec<(u64, u32, u32, u32)> {
        t.grid
            .gfx
            .placements()
            .iter()
            .map(|p| (p.line, p.col, p.cols, p.rows))
            .collect()
    };
    for event in script::parse(session).unwrap() {
        app.handle(event);
        let frame = app.render();
        screen.feed(&presenter.render(&frame));
        let mut fresh = Terminal::new(100, 30);
        fresh.grid.set_cell_pixels(8, 16);
        fresh.feed(&Presenter::new().render(&frame));
        assert_eq!(placed(&screen), placed(&fresh));
        let body = |s: &str| s[s.find("--- text").unwrap()..].to_string();
        assert_eq!(body(&screen.grid.snapshot()), body(&fresh.grid.snapshot()));
    }
    // A resize repaints everything and the picture comes back once, in place.
    app.size = (90, 30);
    let frame = app.render();
    presenter.invalidate();
    screen.feed(&presenter.render(&frame));
    assert_eq!(placed(&screen), vec![(0, 2, 39, 7)]);
}

// ----- profiles -------------------------------------------------------------------------------

/// Two profiles, one of them with every optional key.
const PROFILES: &str = "\
[font]
size = 13.5

[profile.PowerShell]
command = \"pwsh.exe -NoLogo\"

# the server
[profile.VPS]
command = \"ssh.exe deploy@example.org\"
cwd = \"C:\\\\work\"
title = \"prod\"
icon = \"forged\"
theme = \"campbell\"
";

/// Keys that reach the Profiles page from the start, with the list focused.
const TO_PROFILES: &str = "tab,end,tab";

#[test]
fn golden_profiles_page_and_form() {
    let screens = [
        ("profiles", TO_PROFILES.to_string()),
        ("profile_edit", format!("{TO_PROFILES},down,enter,tab,tab")),
        (
            "profile_new",
            format!("{TO_PROFILES},end,enter,text:WSL,enter"),
        ),
    ];
    for (w, h) in SIZES {
        for (name, keys) in &screens {
            let mut app = screen(PROFILES, (w, h), keys);
            golden(name, &mut app);
        }
    }
    let mut empty = screen(SAMPLE, (100, 30), TO_PROFILES);
    golden("profiles_empty", &mut empty);
}

#[test]
fn a_profile_is_created_from_the_last_row() {
    let mut app = screen(PROFILES, (100, 30), TO_PROFILES);
    assert_eq!(app.row_count(), 3);
    run(&mut app, "end,enter");
    assert!(matches!(app.mode, Mode::Profile(_)));
    // Enter with no name, then with no command: the form stays and says why.
    run(&mut app, "enter");
    let Mode::Profile(s) = &app.mode else {
        panic!("the form closed without a name");
    };
    assert!(s.error.is_some());
    run(&mut app, "text:WSL,enter");
    assert!(matches!(&app.mode, Mode::Profile(s) if s.error.is_some() && s.focus == 1));
    run(&mut app, "text:wsl.exe,tab,text:~,enter");
    assert!(matches!(app.mode, Mode::Browse));
    assert!(app
        .store
        .text()
        .ends_with("\n[profile.WSL]\ncommand = \"wsl.exe\"\ncwd = \"~\"\n"));
    // The new profile is the selected row.
    assert_eq!((app.row_count(), app.sel), (4, 2));
}

#[test]
fn a_profile_is_edited_renamed_and_keeps_the_rest_of_the_file() {
    let mut app = screen(PROFILES, (100, 30), TO_PROFILES);
    // The name gets " 7" at its end; Space on the fifth field steps the icon to the first one.
    run(&mut app, "enter,text: 7,tab,tab,tab,tab,space,enter");
    let text = app.store.text();
    assert!(text
        .contains("[profile.PowerShell 7]\ncommand = \"pwsh.exe -NoLogo\"\nicon = \"rusted\"\n"));
    assert!(text.contains("# the server\n[profile.VPS]\n"));
    assert!(text.starts_with("[font]\nsize = 13.5\n"));
    assert_eq!(app.store.config().profiles[0].name, "PowerShell 7");
}

#[test]
fn escape_and_cancel_leave_the_file_alone() {
    let mut app = screen(PROFILES, (100, 30), TO_PROFILES);
    run(&mut app, "enter,text:zzz,esc");
    assert!(matches!(app.mode, Mode::Browse));
    // Cancel is the last button: Shift+Tab from the first field reaches it.
    run(&mut app, "enter,text:zzz,shift+tab,enter");
    assert!(matches!(app.mode, Mode::Browse));
    assert_eq!(app.store.text(), PROFILES);
}

#[test]
fn a_profile_is_deleted_from_the_list_and_from_the_form() {
    let mut app = screen(PROFILES, (100, 30), TO_PROFILES);
    run(&mut app, "delete");
    assert_eq!(
        app.store
            .profiles()
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>(),
        ["VPS"]
    );
    // Delete on "New profile" does nothing.
    run(&mut app, "end,delete");
    assert_eq!(app.row_count(), 2);
    // In the form: past the six fields, Save, then Delete.
    run(&mut app, "home,enter,tab,tab,tab,tab,tab,tab,tab,enter");
    assert!(matches!(app.mode, Mode::Browse));
    assert!(app.store.profiles().is_empty());
    assert_eq!(app.store.text(), "[font]\nsize = 13.5\n\n# the server\n");
    assert_eq!((app.row_count(), app.sel), (1, 0));
}

#[test]
fn the_profile_form_answers_the_mouse() {
    let mut app = screen(PROFILES, (100, 30), TO_PROFILES);
    app.render();
    // The right part of a row opens it.
    let row = app.hits.find(super::app::Hit::Control(1)).unwrap();
    click(&mut app, row.x + 2, row.y);
    assert!(matches!(&app.mode, Mode::Profile(s) if s.original.as_deref() == Some("VPS")));
    let spot = |app: &mut App, hit: super::app::Hit| {
        app.render();
        let r = app.hits.find(hit).unwrap();
        (r.x + 1, r.y)
    };
    // A click focuses a field; a second click on a list field steps it.
    let (x, y) = spot(&mut app, super::app::Hit::Field(4));
    click(&mut app, x, y);
    assert!(matches!(&app.mode, Mode::Profile(s) if s.focus == 4 && s.picked[0] == 2));
    click(&mut app, x, y);
    assert!(matches!(&app.mode, Mode::Profile(s) if s.picked[0] == 0));
    // The first button saves: the icon key left the file.
    let (x, y) = spot(&mut app, super::app::Hit::Button(0));
    click(&mut app, x, y);
    assert!(matches!(app.mode, Mode::Browse));
    assert!(!app.store.text().contains("icon"));
}
