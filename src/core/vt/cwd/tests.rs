use super::*;
use crate::core::vt::Terminal;

fn term(input: &[u8]) -> Terminal {
    let mut t = Terminal::new(40, 6);
    t.feed(input);
    t
}

/// Feeds `input` whole and one byte at a time; both must leave the same snapshot.
fn term_split(input: &[u8]) -> Terminal {
    let whole = term(input);
    let mut split = Terminal::new(40, 6);
    for b in input {
        split.feed(std::slice::from_ref(b));
    }
    assert_eq!(whole.grid.snapshot(), split.grid.snapshot());
    whole
}

// ----- OSC 7 -----

fn url(raw: &str) -> Option<(Option<String>, String)> {
    parse_file_url(raw.as_bytes()).map(|u| (u.host, u.path))
}

#[test]
fn file_urls() {
    let some = |h: Option<&str>, p: &str| Some((h.map(String::from), p.to_string()));
    assert_eq!(url("file:///home/me"), some(None, "/home/me"));
    assert_eq!(url("file://localhost/home/me"), some(None, "/home/me"));
    assert_eq!(url("FILE://LocalHost/x"), some(None, "/x"));
    assert_eq!(url("file://box/home/me"), some(Some("box"), "/home/me"));
    assert_eq!(url("file:///C:/Users/x"), some(None, "C:\\Users\\x"));
    assert_eq!(url("file:///c:/"), some(None, "c:\\"));
    assert_eq!(url("file:///C:"), some(None, "C:\\"));
    assert_eq!(
        url("file://PC/C:/Users/x"),
        some(Some("PC"), "C:\\Users\\x")
    );
    assert_eq!(url("file://C:/Users/x"), some(None, "C:\\Users\\x"));
    assert_eq!(
        url("file:///C:/My%20Docs/caf%C3%A9"),
        some(None, "C:\\My Docs\\caf\u{e9}")
    );
    assert_eq!(url("file:///a%2Fb%zz%4"), some(None, "/a/b%zz%4"));
    assert_eq!(url("file:///tmp/a?x=1#frag"), some(None, "/tmp/a"));
    // A path that only looks like a drive letter stays a path.
    assert_eq!(url("file:///C:foo/bar"), some(None, "/C:foo/bar"));
    assert_eq!(url("file:///ab:/x"), some(None, "/ab:/x"));
}

#[test]
fn bad_file_urls_are_ignored() {
    for bad in [
        "",
        "http://x/y",
        "file:",
        "file://",
        "file://host",
        "file:///a%00b",
        "file:///a%1Bb",
        "file:///a\u{7f}b",
    ] {
        assert!(url(bad).is_none(), "{bad:?}");
    }
    // The root of another host is fine.
    assert_eq!(url("file://host/"), Some((Some("host".into()), "/".into())));
    assert!(url(&format!("file:///{}", "a".repeat(5000))).is_none());
}

#[test]
fn osc7_sets_the_cwd_and_the_changed_flag() {
    let mut t = term_split(b"\x1b]7;file://PC/C:/Users/x%20y\x07");
    assert_eq!(t.grid.cwd.as_deref(), Some("C:\\Users\\x y"));
    assert_eq!(t.grid.cwd_host.as_deref(), Some("PC"));
    assert!(t.grid.cwd_changed);
    t.grid.cwd_changed = false;
    // The same directory again is not a change.
    t.feed(b"\x1b]7;file://PC/C:/Users/x%20y\x1b\\");
    assert!(!t.grid.cwd_changed);
    t.feed(b"\x1b]7;file://PC/C:/other\x07");
    assert!(t.grid.cwd_changed);
    t.grid.cwd_changed = false;
    // Garbage keeps the old value.
    t.feed(b"\x1b]7;not a url\x07\x1b]7;\x07\x1b]7\x07");
    assert_eq!(t.grid.cwd.as_deref(), Some("C:\\other"));
    assert!(!t.grid.cwd_changed);
}

#[test]
fn osc7_with_a_semicolon_in_the_path() {
    let t = term(b"\x1b]7;file:///a;b/c\x07");
    assert_eq!(t.grid.cwd.as_deref(), Some("/a;b/c"));
}

#[test]
fn foreign_hosts_are_ignored_once_the_local_host_is_known() {
    let mut t = Terminal::new(40, 4);
    t.grid.set_local_host("My-PC");
    t.feed(b"\x1b]7;file://my-pc/C:/here\x07");
    assert_eq!(t.grid.cwd.as_deref(), Some("C:\\here"));
    t.feed(b"\x1b]7;file://server/home/x\x07");
    assert_eq!(t.grid.cwd.as_deref(), Some("C:\\here"));
    t.feed(b"\x1b]7;file:///C:/local\x07\x1b]7;file://localhost/C:/local2\x07");
    assert_eq!(t.grid.cwd.as_deref(), Some("C:\\local2"));
    assert_eq!(t.grid.cwd_host, None);
}

#[test]
fn cwd_for_host_compares_the_host() {
    let t = term(b"\x1b]7;file://PC/C:/x\x07");
    assert_eq!(t.grid.cwd_for_host("pc"), Some("C:\\x"));
    assert_eq!(t.grid.cwd_for_host("other"), None);
    let t = term(b"\x1b]9;9;\"C:\\x\"\x07");
    assert_eq!(t.grid.cwd_for_host("other"), Some("C:\\x"));
    assert_eq!(Terminal::new(2, 2).grid.cwd_for_host("pc"), None);
}

// ----- OSC 9;9 and OSC 9 -----

#[test]
fn conemu_paths() {
    let path = |parts: &[&[u8]]| parse_conemu_path(parts);
    assert_eq!(
        path(&[b"\"C:\\Users\\x\""]).as_deref(),
        Some("C:\\Users\\x")
    );
    assert_eq!(path(&[b"C:\\Users\\x"]).as_deref(), Some("C:\\Users\\x"));
    assert_eq!(path(&[b" \"C:\\a b\" "]).as_deref(), Some("C:\\a b"));
    assert_eq!(path(&[b"\"C:\\a", b"b\""]).as_deref(), Some("C:\\a;b"));
    assert_eq!(path(&[b"/home/\xc3\xa9"]).as_deref(), Some("/home/\u{e9}"));
    assert_eq!(path(&[b"\"\""]), None);
    assert_eq!(path(&[b""]), None);
    assert_eq!(path(&[]), None);
    assert_eq!(path(&[b"a\x01b"]), None);
}

#[test]
fn osc_9_9_sets_the_cwd() {
    let mut t = term_split(b"\x1b]9;9;\"C:\\Users\\me\"\x07");
    assert_eq!(t.grid.cwd.as_deref(), Some("C:\\Users\\me"));
    assert_eq!(t.grid.cwd_host, None);
    assert!(t.grid.cwd_changed);
    assert!(t.grid.notifications.is_empty());
    // Unquoted, ST-terminated.
    t.feed(b"\x1b]9;9;D:\\tmp\x1b\\");
    assert_eq!(t.grid.cwd.as_deref(), Some("D:\\tmp"));
    // 9;9 without a path changes nothing and is no notification.
    t.feed(b"\x1b]9;9\x07\x1b]9;9;\x07");
    assert_eq!(t.grid.cwd.as_deref(), Some("D:\\tmp"));
    assert!(t.grid.notifications.is_empty());
}

#[test]
fn rusty_init_sequences_together() {
    // What shell/rusty-init.ps1 writes at every prompt.
    let t = term_split(
        b"\x1b]133;D;0\x07\x1b]133;A\x07\x1b]9;9;\"C:\\Users\\me\"\x07\x1b]7;file://PC/C:/Users/me\x07PS> \x1b]133;B\x07",
    );
    assert_eq!(t.grid.cwd.as_deref(), Some("C:\\Users\\me"));
    assert_eq!(t.grid.mark_count(), 3);
    assert!(t.grid.notifications.is_empty());
}

#[test]
fn osc_9_text_is_a_notification_but_conemu_codes_are_not() {
    let t = term_split(b"\x1b]9;Build done\x07");
    assert_eq!(
        t.grid.notifications,
        [Notification {
            title: String::new(),
            body: "Build done".into()
        }]
    );
    // Semicolons belong to the text.
    let t = term(b"\x1b]9;a;b; c\x07");
    assert_eq!(t.grid.notifications[0].body, "a;b; c");
    // ConEmu sub-commands (sleep, progress, message box, tab title, ...) are not text.
    let t = term(b"\x1b]9;1;500\x07\x1b]9;4;1;50\x07\x1b]9;2;hi\x07\x1b]9;3;tab\x07\x1b]9;12\x07\x1b]9;5\x07");
    assert!(t.grid.notifications.is_empty());
    assert_eq!(t.grid.cwd, None);
    // Text that starts with a digit, or a number out of the ConEmu range, is text.
    let t = term(b"\x1b]9;5 minutes left\x07\x1b]9;42\x07\x1b]9;13;x\x07\x1b]9;0\x07");
    let bodies: Vec<_> = t
        .grid
        .notifications
        .iter()
        .map(|n| n.body.as_str())
        .collect();
    assert_eq!(bodies, ["5 minutes left", "42", "13;x", "0"]);
}

#[test]
fn empty_and_control_only_notifications_are_dropped() {
    let t = term(
        b"\x1b]9\x07\x1b]9;\x07\x1b]9;\x01\x02\x07\x1b]777;notify;;\x07\x1b]777;other;a;b\x07",
    );
    assert!(t.grid.notifications.is_empty());
}

#[test]
fn osc_777_notify_has_a_title() {
    let t = term_split(b"\x1b]777;notify;Backup;done; 3 files\x07");
    assert_eq!(
        t.grid.notifications,
        [Notification {
            title: "Backup".into(),
            body: "done; 3 files".into()
        }]
    );
    let t = term(b"\x1b]777;notify;Only title\x07");
    assert_eq!(t.grid.notifications[0].title, "Only title");
    assert_eq!(t.grid.notifications[0].body, "");
}

#[test]
fn notification_queue_and_text_are_bounded() {
    let mut t = Terminal::new(20, 2);
    for i in 0..30 {
        t.feed(format!("\x1b]9;n{i}\x07").as_bytes());
    }
    assert_eq!(t.grid.notifications.len(), MAX_PENDING_NOTIFICATIONS);
    assert_eq!(t.grid.notifications.last().unwrap().body, "n29");
    assert_eq!(t.grid.notifications[0].body, "n22");
    let mut big = b"\x1b]777;notify;".to_vec();
    big.extend(std::iter::repeat_n(b't', 2000));
    big.push(b';');
    big.extend(std::iter::repeat_n(b'b', 5000));
    big.push(7);
    t.feed(&big);
    let n = t.grid.notifications.last().unwrap();
    assert_eq!(n.title.len(), MAX_NOTIFICATION_TITLE);
    assert_eq!(n.body.len(), MAX_NOTIFICATION_BODY);
}

#[test]
fn osc_sequences_do_not_touch_the_screen() {
    let t = term(b"ab\x1b]133;A\x07\x1b]7;file:///x\x07\x1b]9;hi\x07\x1b]9;9;/y\x07cd");
    let mut text = String::new();
    for c in 0..4 {
        t.grid.push_cell_text(t.grid.cell(0, c), &mut text);
    }
    assert_eq!(text, "abcd");
}
