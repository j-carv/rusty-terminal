use super::*;
use crate::core::vt::Terminal;

fn open(uri: &str) -> Option<Link> {
    classify_uri(uri)
}

#[test]
fn only_four_schemes_open() {
    assert_eq!(
        open("https://example.com/a?b=1#c"),
        Some(Link::Open("https://example.com/a?b=1#c".into()))
    );
    assert_eq!(
        open("HTTP://Example.com"),
        Some(Link::Open("HTTP://Example.com".into()))
    );
    assert_eq!(
        open("mailto:me@example.com"),
        Some(Link::Open("mailto:me@example.com".into()))
    );
    for bad in [
        "ftp://host/file",
        "ssh://host",
        "javascript:alert(1)",
        "ms-msdt:/id",
        "vbscript:x",
        "data:text/html,hi",
        "tel:123",
        "cmd.exe",
        "C:\\Tools\\calc.exe",
        "//host/share",
        "",
        "https:",
        "https://",
        "mailto:",
    ] {
        assert_eq!(open(bad), None, "{bad:?}");
    }
}

#[test]
fn links_with_spaces_controls_or_quotes_are_text() {
    for bad in [
        "https://a.com/x y",
        "https://a.com/\u{7}",
        "https://a.com/\"; calc",
        "https://a.com/\r\nHost: x",
    ] {
        assert_eq!(open(bad), None, "{bad:?}");
    }
    let long = format!("https://a.com/{}", "x".repeat(MAX_LINK));
    assert_eq!(open(&long), None);
}

#[test]
fn www_gets_https() {
    assert_eq!(
        open("www.example.com/x"),
        Some(Link::Open("https://www.example.com/x".into()))
    );
    assert_eq!(open("www."), None);
}

#[test]
fn file_links_need_a_local_path_that_is_not_a_program() {
    assert_eq!(
        open("file:///C:/Users/me/My%20Docs/a.txt"),
        Some(Link::OpenPath("C:\\Users\\me\\My Docs\\a.txt".into()))
    );
    assert_eq!(
        open("file:///C:/Users/me"),
        Some(Link::OpenPath("C:\\Users\\me".into()))
    );
    assert_eq!(open("file://server/share/a.txt"), None);
    for exe in [
        "file:///C:/Tools/calc.exe",
        "file:///C:/x/run.BAT",
        "file:///C:/x/a.ps1",
        "file:///C:/x/a.lnk",
        "file:///C:/x/a.Cmd",
    ] {
        assert_eq!(open(exe), None, "{exe}");
    }
    assert!(runnable("C:\\a\\b.EXE"));
    assert!(!runnable("C:\\a\\exe"));
    assert!(!runnable("C:\\a.exe\\notes.txt"));
}

#[test]
fn path_with_line_and_column() {
    let loc = |p: &str, l: u32, c: u32| {
        Some(PathLoc {
            path: p.into(),
            line: l,
            col: c,
        })
    };
    assert_eq!(
        parse_path_loc("src\\core\\grid.rs:1204:13"),
        loc("src\\core\\grid.rs", 1204, 13)
    );
    assert_eq!(parse_path_loc("src/main.rs:7"), loc("src/main.rs", 7, 1));
    assert_eq!(parse_path_loc("./a.c:7:5:"), loc("./a.c", 7, 5));
    assert_eq!(parse_path_loc("main.rs:12."), loc("main.rs", 12, 1));
    assert_eq!(parse_path_loc("C:\\x\\y.rs:3:4"), loc("C:\\x\\y.rs", 3, 4));
    assert_eq!(parse_path_loc("C:\\x\\y.rs:3)"), loc("C:\\x\\y.rs", 3, 1));
    for bad in [
        "src\\main.rs",
        "main.rs:0",
        "12:30",
        "10:30:45",
        "localhost:8080",
        "http://a.com:80",
        "//host/x.rs:3",
        "v1.2:3",
        ":12",
        "a.rs:99999999",
        "",
    ] {
        assert_eq!(parse_path_loc(bad), None, "{bad:?}");
    }
}

#[test]
fn editor_command_fills_the_template() {
    let loc = PathLoc {
        path: "C:\\my dir\\a.rs".into(),
        line: 12,
        col: 5,
    };
    assert_eq!(
        editor_command("code -g {path}:{line}:{col}", &loc),
        Some(("code".into(), "-g \"C:\\my dir\\a.rs:12:5\"".into()))
    );
    assert_eq!(
        editor_command("notepad", &loc),
        Some(("notepad".into(), "\"C:\\my dir\\a.rs\"".into()))
    );
    assert_eq!(
        editor_command("\"C:\\Program Files\\Ed\\ed.exe\" +{line} {path}", &loc),
        Some((
            "C:\\Program Files\\Ed\\ed.exe".into(),
            "+12 \"C:\\my dir\\a.rs\"".into()
        ))
    );
    assert_eq!(editor_command("", &loc), None);
    assert_eq!(editor_command("   ", &loc), None);
    for evil in ["a&calc.rs", "a\"b.rs", "%PATH%.rs", "a|b.rs", "a^b.rs"] {
        let bad = PathLoc {
            path: evil.into(),
            line: 1,
            col: 1,
        };
        assert_eq!(editor_command("code {path}", &bad), None, "{evil}");
    }
}

fn marks(spec: &[(u64, char, Option<i32>)]) -> Vec<(u64, MarkKind, Option<i32>)> {
    spec.iter()
        .map(|&(l, c, e)| (l, MarkKind::from_letter(c as u8).unwrap(), e))
        .collect()
}

#[test]
fn ticks_sit_at_the_prompt_of_commands_that_ran() {
    let m = marks(&[
        (0, 'A', None),
        (0, 'B', None),
        (1, 'C', None),
        (3, 'D', Some(0)),
        (4, 'A', None),
        (4, 'B', None),
        (5, 'C', None),
        (7, 'D', Some(1)),
        // An empty prompt: no `C`, so no tick.
        (8, 'A', None),
        (8, 'B', None),
        (9, 'D', Some(0)),
        (9, 'A', None),
    ]);
    let ticks = command_ticks(m, |line| line as u32 * 10);
    assert_eq!(ticks, vec![(0, false), (40, true)]);
}

#[test]
fn a_running_command_has_no_tick_and_failure_wins_a_shared_pixel() {
    let running = marks(&[(0, 'A', None), (1, 'C', None)]);
    assert!(command_ticks(running, |l| l as u32).is_empty());
    let shared = marks(&[
        (0, 'A', None),
        (0, 'C', None),
        (1, 'D', Some(0)),
        (2, 'A', None),
        (2, 'C', None),
        (3, 'D', Some(2)),
        (4, 'A', None),
        (4, 'C', None),
        (5, 'D', None),
    ]);
    assert_eq!(command_ticks(shared, |_| 7), vec![(7, true)]);
    let unknown = marks(&[(0, 'A', None), (0, 'C', None), (1, 'D', None)]);
    assert_eq!(command_ticks(unknown, |l| l as u32), vec![(0, false)]);
}

fn term_with(text: &str) -> Terminal {
    let mut t = Terminal::new(40, 6);
    t.feed(text.as_bytes());
    t
}

#[test]
fn ticks_follow_the_marks_of_a_grid() {
    let t = term_with(
        "\x1b]133;A\x07$ ok\r\n\x1b]133;C\x07fine\r\n\x1b]133;D;0\x07\
         \x1b]133;A\x07$ bad\r\n\x1b]133;C\x07oops\r\n\x1b]133;D;2\x07\x1b]133;A\x07$ ",
    );
    let track = Rect {
        x: 0,
        y: 10,
        w: 4,
        h: 100,
    };
    let ticks = grid_ticks(&t.grid, track);
    assert_eq!(ticks.len(), 2);
    assert!(!ticks[0].1 && ticks[1].1);
    assert!(ticks[0].0 >= 10 && ticks[1].0 > ticks[0].0);
}

#[test]
fn the_watch_pairs_start_and_end_and_counts_notices() {
    let mut t = term_with("\x1b]133;A\x07$ \x1b]133;C\x07");
    let mut w = ShellWatch::default();
    let t0 = Instant::now();
    w.absorb(&mut t.grid, t0);
    assert!(!w.pending());
    t.feed(b"out\r\n\x1b]133;D;3\x07\x1b]9;done\x07\x1b]777;notify;t;b\x07");
    w.absorb(&mut t.grid, t0 + Duration::from_secs(12));
    assert_eq!(
        w.finished,
        vec![Finished {
            exit: Some(3),
            took: Duration::from_secs(12)
        }]
    );
    assert_eq!(w.notices, 2);
    assert!(t.grid.command_started.is_empty() && t.grid.command_finished.is_empty());
    assert!(t.grid.notifications.is_empty());
    // A `D` with no `C` before it (Enter on an empty prompt) is not a command.
    let mut w = ShellWatch::default();
    t.feed(b"\x1b]133;A\x07\x1b]133;D;0\x07");
    w.absorb(&mut t.grid, t0);
    assert!(!w.pending());
}

#[test]
fn taking_the_events_keeps_the_commands_that_still_run() {
    let mut t = term_with("\x1b]133;A\x07$ \x1b]133;C\x07");
    let mut w = ShellWatch::default();
    let t0 = Instant::now();
    w.absorb(&mut t.grid, t0);
    assert!(!w.take().pending());
    t.feed(b"\x1b]133;D;0\x07");
    w.absorb(&mut t.grid, t0 + Duration::from_secs(5));
    let done = w.take();
    assert_eq!(done.finished.len(), 1);
    assert_eq!(done.finished[0].took, Duration::from_secs(5));
    assert!(!w.pending());
}

#[test]
fn recorded_events_for_the_mods_come_in_a_fixed_order_and_only_when_asked() {
    let mut t = term_with("");
    let t0 = Instant::now();
    let mut quiet = ShellWatch::default();
    t.feed(b"\x1b]133;C\x07\x07\x1b]7;file:///C:/src\x07\x1b]133;D;5\x07");
    quiet.absorb(&mut t.grid, t0);
    assert!(quiet.events.is_empty());
    // The same bytes again, recorded: started, ended, bell and directory, in that order.
    let mut t = term_with("");
    let mut w = ShellWatch {
        record: true,
        ..ShellWatch::default()
    };
    t.feed(b"\x1b]133;C\x07\x07\x1b]7;file:///C:/src\x07\x1b]133;D;5\x07");
    w.absorb(&mut t.grid, t0);
    assert_eq!(
        w.events,
        vec![
            ShellEvent::Started,
            ShellEvent::Ended {
                exit: Some(5),
                took: Duration::ZERO
            },
            ShellEvent::Bell,
            ShellEvent::Cwd,
        ]
    );
    assert!(!t.grid.cwd_changed, "the flag is the watch's to clear");
    let taken = w.take();
    assert_eq!(taken.events.len(), 4);
    assert!(w.events.is_empty());
}

fn watch(secs: u64, exit: i32) -> ShellWatch {
    ShellWatch {
        finished: vec![Finished {
            exit: Some(exit),
            took: Duration::from_secs(secs),
        }],
        ..ShellWatch::default()
    }
}

#[test]
fn alerts_need_a_long_command_out_of_sight() {
    let a = |w: &ShellWatch, focused, active| alert_for(w, 10, focused, active);
    let none = Alert::default();
    // In front of the user: nothing, however long it took.
    assert_eq!(a(&watch(60, 0), true, true), none);
    // Short commands: nothing.
    assert_eq!(a(&watch(9, 0), false, false), none);
    // Window out of focus, tab in front: flash only.
    let focus_lost = a(&watch(10, 0), false, true);
    assert!(focus_lost.flash && !focus_lost.dot && !focus_lost.failed);
    // Background tab of a focused window: dot only, red when it failed.
    let bg = a(&watch(30, 1), true, false);
    assert!(!bg.flash && bg.dot && bg.failed);
    // Both.
    let both = a(&watch(30, 0), false, false);
    assert!(both.flash && both.dot && !both.failed);
    // 0 turns it off, but notifications still count.
    assert_eq!(alert_for(&watch(999, 0), 0, false, false), none);
    let note = ShellWatch {
        notices: 1,
        ..ShellWatch::default()
    };
    assert!(alert_for(&note, 0, false, false).flash);
    assert_eq!(alert_for(&note, 10, true, true), none);
}
