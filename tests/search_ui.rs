//! The search box end to end (Windows only; under Wine they need a display, which
//! `scripts/verify.sh` provides with Xvfb).
//!
//! The debug build logs what the box does to stderr (`rterm: search step: open=true focus=true
//! query="needle" sel=None case=false cur=12:3 count=7 done=true capped=false offset=0`) and how
//! many rows each paint redrew (`rterm: search paint rows=2`); the tests read that log while they
//! drive the real window with posted messages: `F2` is bound to `search` in the test config (so
//! no modifier state is needed), characters are `WM_CHAR`, `Up`/`Down` step, clicks are mouse
//! messages at positions computed from `core::chrome`, the geometry the window uses.
#![cfg(windows)]

use rterm::core::chrome::{body_rect, search_layout, ChromeMetrics, SearchLayout};
use rterm::sys::{to_wide, user32};
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The tests find "the" window by class name, so they must not run at the same time.
static ONE_WINDOW_AT_A_TIME: Mutex<()> = Mutex::new(());

const EXE: &str = env!("CARGO_BIN_EXE_rterm");

const F2: usize = 0x71;
const F5: usize = 0x74;
const F13: usize = 0x7C;
const ESCAPE: usize = 0x1B;
const BACK: usize = 0x08;
const UP: usize = 0x26;
const DOWN: usize = 0x28;
const RETURN: usize = 0x0D;

const CONFIG: &str = "[window]\ncols = 80\nrows = 20\n[cursor]\nblink = false\n\
    [keys]\nf2 = search\nf5 = split_vertical\nf13 = focus_left\n";

fn have_display() -> bool {
    if rterm::sys::is_wine() && std::env::var_os("DISPLAY").is_none() {
        eprintln!("NOTE: no DISPLAY under Wine; run through scripts/verify.sh (Xvfb). Skipped.");
        return false;
    }
    true
}

/// What a `rterm: search <what>:` line says.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Line {
    what: String,
    open: bool,
    focus: bool,
    query: String,
    sel: String,
    case: bool,
    cur: String,
    count: usize,
    done: bool,
    capped: bool,
    offset: usize,
}

fn parse(line: &str) -> Option<Line> {
    let rest = line.strip_prefix("rterm: search ")?;
    let (what, fields) = rest.split_once(": ")?;
    if what == "paint" {
        return None;
    }
    // The query is quoted and (in these tests) free of spaces; `sel` is `None` or `Some((a, b))`.
    let fields = fields.replace(", ", ",");
    let get = |key: &str| {
        fields
            .split(' ')
            .find_map(|f| f.strip_prefix(key)?.strip_prefix('='))
            .map(str::to_string)
    };
    let flag = |key: &str| get(key).map(|v| v == "true");
    Some(Line {
        what: what.to_string(),
        open: flag("open")?,
        focus: flag("focus")?,
        query: get("query")?.trim_matches('"').to_string(),
        sel: get("sel")?,
        case: flag("case")?,
        cur: get("cur")?,
        count: get("count")?.parse().ok()?,
        done: flag("done")?,
        capped: flag("capped")?,
        offset: get("offset")?.parse().ok()?,
    })
}

/// A running window and its stderr log.
struct Window {
    child: Child,
    hwnd: user32::Hwnd,
    log: Receiver<String>,
    seen: Vec<String>,
}

impl Window {
    /// Starts `rterm` with a first pane that prints `file` once (after the pseudo console is up,
    /// which Wine needs: `>CON` fails while it starts) and then idles.
    fn start(file: &std::path::Path) -> Window {
        let cmd = format!(
            "cmd.exe /v:on /c \"ping.exe -n 3 127.0.0.1 >nul & type {} >CON & ping.exe -n 61 127.0.0.1 >nul\"",
            file.display()
        );
        let config = std::env::temp_dir().join(format!("rterm-search-{}.conf", std::process::id()));
        std::fs::write(&config, CONFIG).expect("write the config");
        let mut child = Command::new(EXE)
            .env_remove("RTERM_LATENCY_LOG")
            .arg("--config")
            .arg(&config)
            .args(["--cmd", &cmd])
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn rterm");
        let stderr = child.stderr.take().expect("piped stderr");
        let (tx, log) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let deadline = Instant::now() + Duration::from_secs(20);
        let hwnd = loop {
            if let Some(h) = find_window() {
                break h;
            }
            assert!(Instant::now() < deadline, "the window never appeared");
            std::thread::sleep(Duration::from_millis(50));
        };
        let window = Window {
            child,
            hwnd,
            log,
            seen: Vec::new(),
        };
        // The child prints about two seconds after it starts.
        std::thread::sleep(Duration::from_millis(4500));
        window
    }

    fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    fn fail(&mut self, what: &str) -> ! {
        self.kill();
        panic!("{what}; log: {:#?}", self.seen);
    }

    /// The next search line named `what` (lines before it are kept in `seen`).
    fn expect(&mut self, what: &str) -> Line {
        self.expect_where(what, |_| true)
    }

    fn expect_where(&mut self, what: &str, ok: impl Fn(&Line) -> bool) -> Line {
        self.expect_any(&[what], ok)
    }

    /// The next search line named one of `names` that `ok` accepts.
    fn expect_any(&mut self, names: &[&str], ok: impl Fn(&Line) -> bool) -> Line {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.log.recv_timeout(left) {
                Ok(line) => {
                    self.seen.push(line.clone());
                    let fits = |l: &Line| names.contains(&l.what.as_str()) && ok(l);
                    if let Some(l) = parse(&line).filter(fits) {
                        return l;
                    }
                }
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {
                    self.fail(&format!("no `search {names:?}` line that fits"))
                }
            }
        }
    }

    /// Waits `ms` and reports whether a search line named `what` arrived meanwhile.
    fn quiet(&mut self, what: &str, ms: u64) -> bool {
        let deadline = Instant::now() + Duration::from_millis(ms);
        while let Ok(line) = self
            .log
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        {
            self.seen.push(line.clone());
            if parse(&line).is_some_and(|l| l.what == what) {
                return false;
            }
        }
        true
    }

    /// Throws away what is logged so far.
    fn drain(&mut self) {
        std::thread::sleep(Duration::from_millis(300));
        while let Ok(line) = self.log.try_recv() {
            self.seen.push(line);
        }
    }

    /// The rows the next paint after the next `what` line redrew.
    fn paint_rows_after(&mut self, what: &str) -> usize {
        self.expect(what);
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let Ok(line) = self.log.recv_timeout(left) else {
                self.fail("no paint after the step")
            };
            self.seen.push(line.clone());
            if let Some(n) = line.strip_prefix("rterm: search paint rows=") {
                return n.trim().parse().expect("a row count");
            }
        }
    }

    fn post(&self, msg: u32, wparam: usize, lparam: isize) {
        // SAFETY: valid window handle; posting plain messages.
        unsafe { user32::PostMessageW(self.hwnd, msg, wparam, lparam) };
        std::thread::sleep(Duration::from_millis(30));
    }

    fn key(&self, vk: usize) {
        self.post(user32::WM_KEYDOWN, vk, 1);
        self.post(user32::WM_KEYUP, vk, 1 | 3 << 30);
    }

    fn type_text(&self, text: &str) {
        for unit in text.encode_utf16() {
            self.post(user32::WM_CHAR, usize::from(unit), 1);
        }
    }

    fn click(&self, (x, y): (u32, u32)) {
        let at = ((x as u16 as u32) | (y as u16 as u32) << 16) as i32 as isize;
        self.post(user32::WM_MOUSEMOVE, 0, at);
        self.post(user32::WM_LBUTTONDOWN, 1, at);
        self.post(user32::WM_LBUTTONUP, 0, at);
    }

    /// The box of the single pane, at 96 DPI (the default under Wine).
    fn layout(&self) -> SearchLayout {
        let m = ChromeMetrics::default().scaled(96);
        let mut client = user32::Rect::default();
        // SAFETY: valid window handle and a live RECT.
        unsafe { user32::GetClientRect(self.hwnd, &mut client) };
        let body = body_rect(client.width() as u32, client.height() as u32, &m);
        search_layout(body, &m).expect("the box fits")
    }

    /// Types `query` into the open box and waits until the count says `count`. The child may
    /// still be printing when the first characters arrive, so an unexpected count re-types the
    /// last character until the output has settled.
    fn search_for(&mut self, query: &str, count: usize) -> Line {
        self.type_text(query);
        let deadline = Instant::now() + Duration::from_secs(25);
        loop {
            let want = |l: &Line| l.query == query && l.done;
            let l = self.expect_any(&["text", "counted"], want);
            if l.count == count {
                return l;
            }
            if Instant::now() > deadline {
                self.fail(&format!("the count stayed at {} (wanted {count})", l.count));
            }
            std::thread::sleep(Duration::from_secs(1));
            self.key(BACK);
            self.type_text(&query[query.len() - 1..]);
        }
    }

    /// Every one-shot search timer that was armed was killed again.
    fn assert_timers_balanced(&mut self) {
        std::thread::sleep(Duration::from_millis(300));
        while let Ok(line) = self.log.try_recv() {
            self.seen.push(line);
        }
        let timer: Vec<&str> = self
            .seen
            .iter()
            .map(String::as_str)
            .filter(|l| l.contains("Timer id=6"))
            .collect();
        let mut armed = false;
        for l in &timer {
            armed = l.contains("SetTimer");
        }
        assert!(!armed, "the search timer was left armed: {timer:?}");
    }
}

fn find_window() -> Option<user32::Hwnd> {
    let class = to_wide("rtermWindow");
    // SAFETY: NUL-terminated class name; a null title matches any window of the class.
    let h = unsafe { user32::FindWindowW(class.as_ptr(), std::ptr::null()) };
    (!h.is_null()).then_some(h)
}

/// 120 lines; "needle" on seven of them (one in capitals), the last two on screen.
fn log_file(name: &str) -> std::path::PathBuf {
    let file = std::env::temp_dir().join(name);
    let text: String = (0..120)
        .map(|i| match i {
            7 | 37 | 67 | 97 | 112 | 118 => format!("line {i:03} a needle here\r\n"),
            52 => format!("line {i:03} a NEEDLE here\r\n"),
            _ => format!("line {i:03} nothing to see\r\n"),
        })
        .collect();
    std::fs::write(&file, text).expect("write the log");
    file
}

#[test]
fn the_box_opens_types_steps_scrolls_and_closes() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !have_display() {
        return;
    }
    let file = log_file("rterm-search-ui-1.txt");
    let mut w = Window::start(&file);
    w.key(F2);
    let open = w.expect("open");
    assert!((open.open, open.focus, open.query.as_str()) == (true, true, ""));

    // Typing finds the matches as it goes; the first is the one nearest the bottom of the view.
    let found = w.search_for("needle", 7);
    assert_eq!((found.offset, found.capped), (0, false));
    let last = found.cur.clone();
    assert_ne!(last, "-");

    // Up goes to the previous match, which is still on screen: two rows change, not the screen.
    w.drain();
    w.key(UP);
    let rows = w.paint_rows_after("step");
    assert!((1..=3).contains(&rows), "repainted {rows} rows");
    // Further back the match is in the scrollback: the view scrolls to it.
    w.key(UP);
    let far = w.expect("step");
    assert_ne!(far.cur, last);
    assert!(far.offset > 0, "the view should have scrolled: {far:?}");
    // Down walks forward and wraps from the newest to the oldest.
    w.key(DOWN);
    w.expect("step");
    w.key(DOWN);
    let newest = w.expect("step");
    w.key(DOWN);
    let wrapped = w.expect("step");
    assert_eq!(newest.cur, last);
    assert!(wrapped.offset > 0 && wrapped.cur != last, "{wrapped:?}");
    w.key(RETURN);
    assert!(w.expect("step").cur != wrapped.cur);

    // The case button turns case sensitivity on: the capitals no longer match.
    let layout = w.layout();
    let centre = |r: rterm::core::layout::Rect| (r.x + r.w / 2, r.y + r.h / 2);
    w.click(centre(layout.case));
    let case = w.expect("case");
    assert!(case.case && case.count == 6, "{case:?}");
    // Clicking the buttons steps.
    w.click(centre(layout.next));
    assert_eq!(w.expect("step").what, "step");
    w.click(centre(layout.prev));
    assert_eq!(w.expect("step").what, "step");

    // A click on the terminal keeps the box but gives the keyboard back to it.
    let body = (layout.bounds.x / 2, layout.bounds.y + 120);
    w.click(body);
    let blur = w.expect("blur");
    assert!(blur.open && !blur.focus);
    w.type_text("zzz");
    assert!(w.quiet("text", 400), "typing must not reach the box");
    // A click in the field takes the keyboard again and places the caret.
    w.click(centre(layout.input));
    let click = w.expect("click");
    assert!(click.open && click.focus);
    w.type_text("!");
    assert_eq!(w.expect("text").query, "needle!");
    w.key(BACK);
    assert_eq!(w.expect("text").query, "needle");

    // Esc closes the box (the highlights go) and F2 brings the last query back, selected.
    w.key(ESCAPE);
    let close = w.expect("close");
    assert!(!close.open && !close.focus);
    w.key(F2);
    let again = w.expect("open");
    assert_eq!(
        (again.query.as_str(), again.sel.as_str()),
        ("needle", "Some((0,6))")
    );
    assert!(again.case, "the case flag stays with the pane");
    w.key(ESCAPE);
    w.expect("close");
    w.assert_timers_balanced();
    w.kill();
    let _ = std::fs::remove_file(&file);
}

#[test]
fn every_pane_has_its_own_box_and_query() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !have_display() {
        return;
    }
    let file = log_file("rterm-search-ui-2.txt");
    let mut w = Window::start(&file);
    w.key(F2);
    w.expect("open");
    w.search_for("needle", 7);
    // Splitting gives the new, focused pane a box of its own: closed, with no query.
    w.key(F5);
    std::thread::sleep(Duration::from_millis(800));
    w.key(F2);
    let other = w.expect("open");
    assert_eq!((other.query.as_str(), other.count), ("", 0), "{other:?}");
    w.type_text("x");
    assert_eq!(w.expect("text").query, "x");
    // Back in the first pane the keyboard is still the box's, with its own query.
    w.key(F13);
    std::thread::sleep(Duration::from_millis(300));
    w.type_text("s");
    assert_eq!(w.expect("text").query, "needles");
    // The new pane prints its own copy of the log a little later, which restarts its count.
    std::thread::sleep(Duration::from_secs(3));
    w.assert_timers_balanced();
    w.kill();
    let _ = std::fs::remove_file(&file);
}

#[test]
fn a_huge_count_stops_at_the_cap_and_the_box_stays_responsive() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !have_display() {
        return;
    }
    let file = std::env::temp_dir().join("rterm-search-ui-3.txt");
    let text: String = (0..3000).map(|i| format!("hit number {i}\r\n")).collect();
    std::fs::write(&file, text).expect("write the log");
    let mut w = Window::start(&file);
    w.key(F2);
    w.expect("open");
    w.type_text("hit");
    // More than 999 matches: the count stops there and says so.
    let counted = w.expect_any(&["text", "counted"], |l| l.done && l.capped);
    assert_eq!(counted.count, 999);
    // The box still answers at once.
    w.key(UP);
    w.expect("step");
    w.key(ESCAPE);
    assert!(!w.expect("close").open);
    w.assert_timers_balanced();
    w.kill();
    let _ = std::fs::remove_file(&file);
}
