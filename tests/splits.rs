//! Split panes end to end (Windows only; under Wine they need a display, which
//! `scripts/verify.sh` provides with Xvfb).
//!
//! The debug build logs every pane event to stderr (`rterm: pane split: count=2 focus=1
//! zoomed=false grid=61x28 dropped=0`), and the tests read that log while they drive the real
//! window: key bindings are posted as key messages (the config binds the pane actions to F5 and
//! up, so no modifier state is needed) and the mouse as posted mouse messages at positions
//! computed from `core::layout`, the same geometry the window uses.
#![cfg(windows)]

use rterm::core::chrome::{body_rect, ChromeMetrics};
use rterm::core::layout::{Dir, Geometry, Tabs};
use rterm::sys::{to_wide, user32};
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The tests find "the" window by class name, so they must not run at the same time.
static ONE_WINDOW_AT_A_TIME: Mutex<()> = Mutex::new(());

const EXE: &str = env!("CARGO_BIN_EXE_rterm");
/// A child that lives long enough for any test and needs no input.
const LONG: &str = "ping.exe -n 61 127.0.0.1";

// Virtual-key codes of the keys the test config binds (F13 to F21 are free on every layout).
const F5: usize = 0x74;
const F6: usize = 0x75;
const F7: usize = 0x76;
const F13: usize = 0x7C;
const F14: usize = 0x7D;
const F15: usize = 0x7E;
const F16: usize = 0x7F;
const F18: usize = 0x81;
const F19: usize = 0x82;
const F21: usize = 0x84;
const ESCAPE: usize = 0x1B;

const KEYS: &str = "[keys]\nf5 = split_vertical\nf6 = split_horizontal\nf7 = close_pane\n\
    f13 = focus_left\nf14 = focus_right\nf15 = focus_up\nf16 = focus_down\n\
    f17 = resize_left\nf18 = resize_right\nf19 = resize_up\nf20 = resize_down\n\
    f21 = toggle_zoom_pane\n";

fn have_display() -> bool {
    if rterm::sys::is_wine() && std::env::var_os("DISPLAY").is_none() {
        eprintln!("NOTE: no DISPLAY under Wine; run through scripts/verify.sh (Xvfb). Skipped.");
        return false;
    }
    true
}

/// What the log says about the panes after an event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PaneLine {
    count: u32,
    focus: u32,
    zoomed: bool,
    cols: u32,
    rows: u32,
    dropped: u32,
}

/// The id of the first pane of a tab. Pane ids start at 1 (`core::layout`), so the first pane
/// that a window starts is 1.
const FIRST_PANE: u32 = 1;

/// Reads `rterm: pane <event>: count=2 focus=1 zoomed=false grid=61x28 dropped=0`.
fn parse_pane_line(line: &str) -> Option<PaneLine> {
    let rest = line.strip_prefix("rterm: pane ")?;
    let (_, fields) = rest.split_once(": ")?;
    let get = |key: &str| {
        fields
            .split(' ')
            .find_map(|f| f.strip_prefix(key)?.strip_prefix('='))
    };
    let (cols, rows) = get("grid")?.split_once('x')?;
    Some(PaneLine {
        count: get("count")?.parse().ok()?,
        focus: get("focus")?.parse().ok()?,
        zoomed: get("zoomed")? == "true",
        cols: cols.parse().ok()?,
        rows: rows.parse().ok()?,
        dropped: get("dropped")?.parse().ok()?,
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
    /// Starts `rterm` with the first tab running `first` and `args` after it.
    fn start(first: &str, args: &[&str]) -> Window {
        let config = std::env::temp_dir().join(format!("rterm-splits-{}.conf", std::process::id()));
        std::fs::write(&config, format!("[shell]\nprogram = \"{LONG}\"\n{KEYS}"))
            .expect("write the config");
        let mut child = Command::new(EXE)
            .env_remove("RTERM_LATENCY_LOG")
            .arg("--config")
            .arg(&config)
            .args(["--cmd", first])
            .args(args)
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
        std::thread::sleep(Duration::from_millis(500));
        window
    }

    /// Waits for a log line containing `needle`, keeping the lines before it. Returns the line.
    fn expect(&mut self, needle: &str) -> String {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.log.recv_timeout(left) {
                Ok(line) => {
                    let found = line.contains(needle);
                    self.seen.push(line.clone());
                    if found {
                        return line;
                    }
                }
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {
                    self.kill();
                    panic!("no log line with {needle:?}; saw {:#?}", self.seen);
                }
            }
        }
    }

    /// Waits for the next pane event named `event` and returns what it says.
    fn pane(&mut self, event: &str) -> PaneLine {
        let line = self.expect(&format!("pane {event}:"));
        parse_pane_line(&line).unwrap_or_else(|| panic!("unreadable pane line: {line}"))
    }

    fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    fn post(&self, msg: u32, wparam: usize, lparam: isize) {
        // SAFETY: valid window handle; posting plain messages.
        unsafe { user32::PostMessageW(self.hwnd, msg, wparam, lparam) };
        std::thread::sleep(Duration::from_millis(25));
    }

    /// Presses and releases key `vk`.
    fn key(&self, vk: usize) {
        self.post(user32::WM_KEYDOWN, vk, 1);
        self.post(user32::WM_KEYUP, vk, 1 | 3 << 30);
    }

    fn mouse(&self, msg: u32, wparam: usize, (x, y): (i32, i32)) {
        self.post(msg, wparam, lparam(x, y));
    }

    fn client(&self) -> (u32, u32) {
        let mut client = user32::Rect::default();
        // SAFETY: valid window handle and a live RECT.
        unsafe { user32::GetClientRect(self.hwnd, &mut client) };
        (client.width() as u32, client.height() as u32)
    }

    /// The geometry the window lays its panes out with, at 96 DPI (the default under Wine).
    fn geometry(&self) -> Geometry {
        let m = ChromeMetrics::default().scaled(96);
        let (w, h) = self.client();
        Geometry {
            area: body_rect(w, h, &m),
            divider: m.divider_w,
            // Only used to clamp a drag; the tests stay far from it.
            min_pane: 0,
        }
    }

    /// Closes the window the way the system's Close would and waits for the process to end.
    fn close_and_wait(mut self) -> std::process::ExitStatus {
        self.post(user32::WM_CLOSE, 0, 0);
        self.wait()
    }

    fn wait(&mut self) -> std::process::ExitStatus {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(status) = self.child.try_wait().expect("wait for rterm") {
                return status;
            }
            if Instant::now() > deadline {
                self.kill();
                panic!("rterm did not exit; log: {:#?}", self.seen);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Timers other than the cursor blink that were armed so far.
    fn unexpected_timers(&self) -> Vec<&String> {
        self.seen
            .iter()
            .filter(|l| l.contains("SetTimer") && !l.contains("id=1 "))
            .collect()
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // A failing test must not leave its window behind for the next one.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn find_window() -> Option<user32::Hwnd> {
    let class = to_wide("rtermWindow");
    // SAFETY: NUL-terminated UTF-16 class name; a null window name matches any title.
    let hwnd = unsafe { user32::FindWindowW(class.as_ptr(), std::ptr::null()) };
    (!hwnd.is_null()).then_some(hwnd)
}

/// `lParam` of a mouse message: client x in the low word, y in the high word (signed).
fn lparam(x: i32, y: i32) -> isize {
    ((x as u16 as u32) | (y as u16 as u32) << 16) as i32 as isize
}

/// Where the panes and the divider of a tab split once, side by side, are in `geo`.
fn side_by_side(geo: Geometry) -> (rterm::core::layout::Rect, rterm::core::layout::Rect, u32) {
    let mut tabs = Tabs::default();
    tabs.new_tab("t");
    tabs.split_focused(Dir::Vertical);
    let panes = tabs.layout(geo);
    let divider = tabs.dividers(geo)[0].1;
    (panes[0].1, panes[1].1, divider.x)
}

#[test]
fn keys_split_focus_resize_zoom_and_close_panes_and_free_their_sessions() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !have_display() {
        return;
    }
    let mut w = Window::start(LONG, &[]);
    // Side by side, then the new pane (right) split into two stacked ones: 0 | (1 over 2).
    w.key(F5);
    let split = w.pane("split");
    assert_eq!((split.count, split.zoomed), (2, false));
    let first = FIRST_PANE;
    assert_ne!(split.focus, first, "the new pane takes the focus");
    let right = split.focus;
    w.key(F6);
    let split = w.pane("split");
    assert_eq!(split.count, 3);
    let bottom = split.focus;
    assert_ne!(bottom, right);
    // Focus moves to the neighbour that shares an edge, and only there.
    w.key(F13);
    assert_eq!(w.pane("focus").focus, first);
    // Two panes share the edge on its right, each with half of it (the lower one may have a
    // pixel more): the one with the larger share wins.
    w.key(F14);
    let side = w.pane("focus").focus;
    assert!(side == right || side == bottom, "focus went to pane {side}");
    // Down from the upper one and up from the lower one lead to the other.
    let (key, other) = if side == right {
        (F16, bottom)
    } else {
        (F15, right)
    };
    w.key(key);
    let mut at = w.pane("focus");
    assert_eq!(at.focus, other);
    // The lower pane grows when its top edge moves up.
    if at.focus != bottom {
        w.key(F16);
        at = w.pane("focus");
        assert_eq!(at.focus, bottom);
    }
    w.key(F19);
    let taller = w.pane("resized");
    assert!(taller.rows > at.rows, "{at:?} -> {taller:?}");
    // Resize from the keyboard: the left pane grows when its right edge moves right.
    w.key(F13);
    let before = w.pane("focus");
    assert_eq!(before.focus, first);
    w.key(F18);
    let after = w.pane("resized");
    assert!(
        after.cols > before.cols,
        "the left pane did not grow: {before:?} -> {after:?}"
    );
    // Zoom: the focused pane fills the tab, and the same key brings the others back.
    w.key(F21);
    let zoomed = w.pane("zoom");
    assert!(zoomed.zoomed && zoomed.cols > after.cols, "{zoomed:?}");
    w.key(F21);
    let back = w.pane("zoom");
    assert!(!back.zoomed && back.cols == after.cols, "{back:?}");
    // Closing a pane gives its space to the sibling and frees its session.
    w.key(F7);
    let closed = w.pane("closed");
    assert_eq!(closed.count, 2);
    assert_eq!(
        closed.dropped,
        back.dropped + 1,
        "the session was not dropped"
    );
    assert!(
        closed.cols > back.cols,
        "the sibling did not take the space"
    );
    w.key(F7);
    let closed2 = w.pane("closed");
    assert_eq!(closed2.count, 1);
    assert_eq!(closed2.dropped, closed.dropped + 1);
    assert!(
        closed2.rows > closed.rows,
        "the last pane has the whole tab"
    );
    // No timer was armed besides the cursor blink, whatever the panes did.
    let timers = w.unexpected_timers();
    assert!(timers.is_empty(), "unexpected timers: {timers:?}");
    // The last pane of the last tab closes the window.
    w.key(F7);
    let status = w.wait();
    assert!(status.success(), "status: {status:?}");
}

#[test]
fn the_mouse_focuses_the_pane_under_it_and_drags_the_divider() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !have_display() {
        return;
    }
    // Two panes side by side; the newest (right) has the focus.
    let mut w = Window::start(LONG, &["--split", &format!("right={LONG}")]);
    let geo = w.geometry();
    let (left, right, divider_x) = side_by_side(geo);
    let at = |r: rterm::core::layout::Rect| ((r.x + r.w / 2) as i32, (r.y + r.h / 2) as i32);
    // A click on the left pane focuses it.
    let (x, y) = at(left);
    w.mouse(user32::WM_MOUSEMOVE, 0, (x, y));
    w.mouse(user32::WM_LBUTTONDOWN, 1, (x, y));
    w.mouse(user32::WM_LBUTTONUP, 0, (x, y));
    let focused = w.pane("focus");
    assert_eq!(focused.focus, FIRST_PANE);
    assert_eq!(focused.count, 2);
    // A press on the divider, a drag 80 pixels to the right and the release.
    let y = (geo.area.y + geo.area.h / 2) as i32;
    let start = (divider_x as i32, y);
    w.mouse(user32::WM_MOUSEMOVE, 0, start);
    w.mouse(user32::WM_LBUTTONDOWN, 1, start);
    for step in 1..=8 {
        w.mouse(user32::WM_MOUSEMOVE, 1, (start.0 + 10 * step, y));
    }
    w.mouse(user32::WM_LBUTTONUP, 0, (start.0 + 80, y));
    let mut resized = w.pane("resized");
    // Keep reading until the drag has settled on its last position (one line per change).
    while let Some(line) = w
        .log
        .recv_timeout(Duration::from_millis(500))
        .ok()
        .and_then(|l| parse_pane_line(&l))
    {
        resized = line;
    }
    assert_eq!(
        resized.focus, FIRST_PANE,
        "dragging a divider does not move the focus"
    );
    assert!(
        resized.cols >= focused.cols + 5,
        "80 pixels are at least 5 columns: {focused:?} -> {resized:?}"
    );
    // A click on the right pane (now narrower) focuses it again; the divider did not move.
    let (x, y) = (
        (right.x + right.w - 20) as i32,
        (right.y + right.h / 2) as i32,
    );
    w.mouse(user32::WM_LBUTTONDOWN, 1, (x, y));
    w.mouse(user32::WM_LBUTTONUP, 0, (x, y));
    let again = w.pane("focus");
    // The split is the second pane of the tab, so its id follows the first one.
    assert_eq!(
        again.focus,
        FIRST_PANE + 1,
        "the click focuses the pane it was on"
    );
    // Esc with nothing to cancel is harmless, and the window closes normally.
    w.key(ESCAPE);
    let status = w.close_and_wait();
    assert!(status.success(), "status: {status:?}");
}

#[test]
fn a_pane_whose_child_exits_closes_alone_and_frees_its_session() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !have_display() {
        return;
    }
    // The second pane exits after a couple of seconds; the first keeps the window alive.
    let short = "ping.exe -n 3 127.0.0.1";
    let mut w = Window::start(LONG, &["--split", &format!("right={short}")]);
    w.expect("tab child exited");
    let closed = w.pane("closed");
    assert_eq!(closed.count, 1);
    assert_eq!(closed.dropped, 1, "the exited pane's session was dropped");
    assert_eq!(closed.focus, FIRST_PANE, "the focus went to the sibling");
    let status = w.close_and_wait();
    assert!(status.success(), "status: {status:?}");
}

#[test]
fn four_tabs_with_two_panes_each_start_and_end_cleanly() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !have_display() {
        return;
    }
    let split = format!("right={LONG}");
    let mut args = vec!["--split", split.as_str()];
    for _ in 0..3 {
        args.extend(["--tab", LONG, "--split", split.as_str()]);
    }
    let mut w = Window::start(LONG, &args);
    // The three other tabs were split once each while they were the active one (the first
    // tab's panes exist before the window does): four tabs of two panes, the first in front.
    let mut counts = Vec::new();
    for _ in 0..3 {
        counts.push(w.pane("split").count);
    }
    assert_eq!(counts, [2, 2, 2]);
    // Closing the window drops all eight sessions and ends the process.
    let status = w.close_and_wait();
    assert!(status.success(), "status: {status:?}");
}
