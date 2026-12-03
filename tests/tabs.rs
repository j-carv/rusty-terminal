//! Tabs end to end (Windows only; under Wine they need a display, which `scripts/verify.sh`
//! provides with Xvfb).
//!
//! The debug build logs every tab event to stderr (`rterm: tab opened: count=3 active=0`), and
//! the tests read that log while they drive the real window with posted mouse messages at
//! positions computed from `core::chrome` (the same geometry the window uses). Closing a tab
//! frees its session: the first test proves that with the drop counter, the child's death and
//! the process handle count.
#![cfg(windows)]

use rterm::core::chrome::{layout_strip, ChromeMetrics, StripLayout, TabView};
use rterm::platform::session::{dropped_count, Session};
use rterm::sys::user32;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::Mutex;
use std::time::{Duration, Instant};
#[path = "support/rterm.rs"]
mod rsup;
use rsup::{wait_window, Rterm};

/// The tests find "the" window by class name, so they must not run at the same time.
static ONE_WINDOW_AT_A_TIME: Mutex<()> = Mutex::new(());

const EXE: &str = env!("CARGO_BIN_EXE_rterm");
/// A child that lives long enough for any test and needs no input.
const LONG: &str = "ping.exe -n 61 127.0.0.1";

fn have_display() -> bool {
    if rterm::sys::is_wine() && std::env::var_os("DISPLAY").is_none() {
        eprintln!("NOTE: no DISPLAY under Wine; run through scripts/verify.sh (Xvfb). Skipped.");
        return false;
    }
    true
}

/// A running window and its stderr log.
struct Window {
    child: Rterm,
    hwnd: user32::Hwnd,
    log: Receiver<String>,
    seen: Vec<String>,
}

impl Window {
    /// Starts `rterm` with the first tab running `first` and one more tab per `more`.
    fn start(first: &str, more: &[&str]) -> Window {
        // The "+" button and the profile keys start what the config says, so they are as steady
        // as the other tabs (the detected shell would be Wine's own PowerShell stub, which exits).
        let config = std::env::temp_dir().join(format!("rterm-tabs-{}.conf", std::process::id()));
        std::fs::write(
            &config,
            format!(
                "[shell]\nprogram = \"{LONG}\"\n[profile.Waiter]\ncommand = \"{LONG}\"\n\
                 [profile.Classic]\ncommand = \"{LONG}\"\ntheme = campbell\n\
                 [keys]\nf6 = new_tab_profile_2\n"
            ),
        )
        .expect("write the config");
        let mut cmd = Command::new(EXE);
        cmd.env_remove("RTERM_LATENCY_LOG")
            .arg("--config")
            .arg(&config)
            .args(["--cmd", first]);
        for tab in more {
            cmd.args(["--tab", tab]);
        }
        let mut child = cmd
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map(Rterm::new)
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
        let hwnd = wait_window(&child, 20);
        let mut window = Window {
            child,
            hwnd,
            log,
            seen: Vec::new(),
        };
        // Every tab asked for on the command line is open before the test starts.
        if !more.is_empty() {
            window.expect(&format!("tab opened: count={}", more.len() + 1));
        }
        std::thread::sleep(Duration::from_millis(500));
        window
    }

    /// Waits for a log line containing `needle`, ignoring (but keeping) the lines before it.
    fn expect(&mut self, needle: &str) {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.log.recv_timeout(left) {
                Ok(line) => {
                    let found = line.contains(needle);
                    self.seen.push(line);
                    if found {
                        return;
                    }
                }
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {
                    self.kill();
                    panic!("no log line with {needle:?}; saw {:#?}", self.seen);
                }
            }
        }
    }

    fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    fn post(&self, msg: u32, wparam: usize, x: i32, y: i32) {
        // SAFETY: valid window handle; posting plain messages.
        unsafe { user32::PostMessageW(self.hwnd, msg, wparam, lparam(x, y)) };
        std::thread::sleep(Duration::from_millis(25));
    }

    fn client_width(&self) -> i32 {
        let mut client = user32::Rect::default();
        // SAFETY: valid window handle and a live RECT.
        unsafe { user32::GetClientRect(self.hwnd, &mut client) };
        client.width()
    }

    /// The strip for `n` tabs with tab `active` selected, at 96 DPI (the default under Wine).
    fn strip(&self, n: usize, active: usize) -> StripLayout {
        let tabs: Vec<TabView> = (0..n)
            .map(|i| TabView {
                title: "",
                active: i == active,
                activity: false,
                bell: false,
            })
            .collect();
        let m = ChromeMetrics::default().scaled(96);
        layout_strip(self.client_width() as u32, &m, &tabs, false, 0)
    }

    fn click(&self, button: Button, (x, y): (i32, i32)) {
        let (down, up, held) = match button {
            Button::Left => (user32::WM_LBUTTONDOWN, user32::WM_LBUTTONUP, 1),
            Button::Middle => (user32::WM_MBUTTONDOWN, user32::WM_MBUTTONUP, 16),
            Button::Right => (user32::WM_RBUTTONDOWN, user32::WM_RBUTTONUP, 2),
        };
        self.post(user32::WM_MOUSEMOVE, 0, x, y);
        self.post(down, held, x, y);
        self.post(up, 0, x, y);
    }

    /// Closes the window the way the system's Close would and waits for the process to end.
    fn close_and_wait(mut self) -> std::process::ExitStatus {
        self.post(user32::WM_CLOSE, 0, 0, 0);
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
}

impl Drop for Window {
    fn drop(&mut self) {
        // A failing test must not leave its window behind for the next one.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Clone, Copy)]
enum Button {
    Left,
    Middle,
    Right,
}

/// `lParam` of a mouse message: client x in the low word, y in the high word (signed).
fn lparam(x: i32, y: i32) -> isize {
    ((x as u16 as u32) | (y as u16 as u32) << 16) as i32 as isize
}

fn centre(r: rterm::core::layout::Rect) -> (i32, i32) {
    ((r.x + r.w / 2) as i32, (r.y + r.h / 2) as i32)
}

#[test]
fn tabs_open_switch_close_and_the_last_one_ends_the_window() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !have_display() {
        return;
    }
    let mut w = Window::start(LONG, &[LONG, LONG]);
    // Click the third tab: it becomes the active one.
    let strip = w.strip(3, 0);
    w.click(Button::Left, centre(strip.tabs[2].rect));
    w.expect("tab active: count=3 active=2");
    // "+" opens a tab with the default shell and makes it active.
    let strip = w.strip(3, 2);
    w.click(Button::Left, centre(strip.new_tab.expect("new tab button")));
    w.expect("tab opened: count=4 active=3");
    // A middle click closes a tab that is not the active one; the active one stays active.
    let strip = w.strip(4, 3);
    w.click(Button::Middle, centre(strip.tabs[0].rect));
    w.expect("tab closed: count=3 active=2");
    // The "x" of the active tab closes it and its right neighbour (here: the left one, since
    // it was the last) takes over.
    let strip = w.strip(3, 2);
    let close = strip.tabs[2].close.expect("the active tab has an x");
    w.click(Button::Left, centre(close));
    w.expect("tab closed: count=2 active=1");
    let strip = w.strip(2, 1);
    w.click(Button::Left, centre(strip.tabs[1].close.expect("x")));
    w.expect("tab closed: count=1 active=0");
    // The last tab's "x" closes the window.
    let strip = w.strip(1, 0);
    w.click(Button::Left, centre(strip.tabs[0].close.expect("x")));
    let status = w.wait();
    assert!(status.success(), "status: {status:?}");
}

/// The popup menu on screen (the system's menu class), once it is there.
fn menu_window() -> Option<user32::Hwnd> {
    let class = rterm::sys::to_wide("#32768");
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        // SAFETY: `class` is NUL-terminated UTF-16 that outlives the call.
        let hwnd = unsafe { user32::FindWindowW(class.as_ptr(), std::ptr::null()) };
        if !hwnd.is_null() {
            return Some(hwnd);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    None
}

/// How many pixels of a grid over the window have colour `rgb`, and how many were read.
fn count_pixels(hwnd: user32::Hwnd, (r, g, b): (u32, u32, u32)) -> (usize, usize) {
    let mut rect = user32::Rect::default();
    // SAFETY: valid window handle and a live RECT; the DC is released below and only read.
    let dc = unsafe {
        user32::GetWindowRect(hwnd, &mut rect);
        user32::GetDC(hwnd)
    };
    let want = r | g << 8 | b << 16;
    let (mut hits, mut total) = (0, 0);
    for y in (6..rect.height() - 6).step_by(3) {
        for x in (6..rect.width() - 6).step_by(3) {
            // SAFETY: `dc` is the window's DC, valid until the ReleaseDC below.
            hits += usize::from(unsafe { rterm::sys::gdi32::GetPixel(dc, x, y) } == want);
            total += 1;
        }
    }
    // SAFETY: matches the GetDC above.
    unsafe { user32::ReleaseDC(hwnd, dc) };
    (hits, total)
}

/// A right click on a tab makes it the active one and opens its menu, which is drawn with the
/// theme (the strip's colour behind the entries, not the system's menu colour); its last entry
/// closes every other tab.
#[test]
fn a_right_click_on_a_tab_opens_its_themed_menu_and_close_other_tabs_leaves_it_alone() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !have_display() {
        return;
    }
    const VK_RETURN: usize = 0x0D;
    const VK_DOWN: usize = 0x28;
    let mut w = Window::start(LONG, &[LONG, LONG]);
    let strip = w.strip(3, 0);
    w.click(Button::Right, centre(strip.tabs[1].rect));
    w.expect("tab active: count=3 active=1");
    w.expect("rterm: tab menu at ");
    let Some(menu) = menu_window() else {
        w.kill();
        panic!("no menu window; log: {:#?}", w.seen);
    };
    // Painted by now: the strip colour of the default (dark) theme is behind the entries.
    std::thread::sleep(Duration::from_millis(400));
    let (hits, total) = count_pixels(menu, (0x0F, 0x11, 0x15));
    assert!(
        total > 100 && hits * 100 >= total * 70,
        "the menu is not in the theme's colours: {hits} of {total} pixels"
    );
    // New tab, Move left, Move right, Close tab, Close other tabs (separators are skipped).
    for vk in [VK_DOWN, VK_DOWN, VK_DOWN, VK_DOWN, VK_DOWN, VK_RETURN] {
        let scan: u32 = if vk == VK_DOWN { 0x50 } else { 0x1C };
        // SAFETY: valid window handle; posting plain key messages.
        unsafe {
            user32::PostMessageW(w.hwnd, user32::WM_KEYDOWN, vk, (1 | scan << 16) as isize);
            user32::PostMessageW(
                w.hwnd,
                user32::WM_KEYUP,
                vk,
                (1 | scan << 16 | 3 << 30) as i32 as isize,
            );
        }
        std::thread::sleep(Duration::from_millis(80));
    }
    w.expect("menu command CloseOtherTabs(1)");
    w.expect("tab closed: count=1 active=0");
    let status = w.close_and_wait();
    assert!(status.success(), "status: {status:?}");
}

/// A profile with a `theme` dresses the window in it while its tab is in front, and the
/// window's own colours come back with the other tabs.
#[test]
fn a_tab_of_a_profile_with_a_theme_wears_it_only_while_it_is_in_front() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !have_display() {
        return;
    }
    const VK_F6: usize = 0x75;
    let mut w = Window::start(LONG, &[]);
    let body = |w: &Window| {
        std::thread::sleep(Duration::from_millis(400));
        // SAFETY: valid window handle; the DC is released at once and only read.
        unsafe {
            let dc = user32::GetDC(w.hwnd);
            let px = rterm::sys::gdi32::GetPixel(dc, w.client_width() - 40, 300);
            user32::ReleaseDC(w.hwnd, dc);
            (px & 0xFF, px >> 8 & 0xFF, px >> 16 & 0xFF)
        }
    };
    assert_eq!(
        body(&w),
        (0x16, 0x18, 0x1D),
        "the default theme's background"
    );
    // SAFETY: valid window handle; posting plain key messages.
    unsafe {
        user32::PostMessageW(w.hwnd, user32::WM_KEYDOWN, VK_F6, 1);
        user32::PostMessageW(w.hwnd, user32::WM_KEYUP, VK_F6, 1 | 3 << 30);
    }
    w.expect("tab opened: count=2 active=1");
    w.expect("rterm: tab theme: campbell");
    assert_eq!(body(&w), (0x0C, 0x0C, 0x0C), "campbell's background");
    let strip = w.strip(2, 1);
    w.click(Button::Left, centre(strip.tabs[0].rect));
    w.expect("rterm: tab theme: rusty-dark");
    assert_eq!(body(&w), (0x16, 0x18, 0x1D));
    let status = w.close_and_wait();
    assert!(status.success(), "status: {status:?}");
}

#[test]
fn a_background_tab_keeps_reading_gets_the_dot_and_closes_when_its_child_exits() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !have_display() {
        return;
    }
    // The second tab waits out the start-up grace, prints a few lines to the console (under
    // Wine a child reaches the pseudo console only through CON) and exits. (The bell mark is not
    // tested here: the Wine console host does not pass BEL on; `bell_count` has its golden.)
    let talker = "cmd.exe /v:on /c \"ping.exe -n 3 127.0.0.1 >nul & for /l %i in (1,1,3) do (echo x >CON & ping.exe -n 2 127.0.0.1 >nul)\"";
    let mut w = Window::start(LONG, &[talker]);
    // Past the start-up grace its output is activity...
    w.expect("tab activity: id=");
    // ...and the end of its child closes the tab, without touching the active one.
    w.expect("tab closed: count=1 active=0");
    // Only the blink timer ever ran (a background tab arms nothing).
    let timers: Vec<&String> = w
        .seen
        .iter()
        .filter(|l| l.contains("SetTimer") && !l.contains("id=1 "))
        .collect();
    assert!(timers.is_empty(), "unexpected timers: {timers:?}");
    let status = w.close_and_wait();
    assert!(status.success(), "status: {status:?}");
}

#[test]
fn dragging_a_tab_reorders_it_and_escape_puts_it_back() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !have_display() {
        return;
    }
    let mut w = Window::start(LONG, &[LONG, LONG]);
    let strip = w.strip(3, 0);
    let (from, to) = (centre(strip.tabs[0].rect), centre(strip.tabs[2].rect));
    // Press the first tab, drag it past the centre of the second and then of the third.
    w.post(user32::WM_MOUSEMOVE, 0, from.0, from.1);
    w.post(user32::WM_LBUTTONDOWN, 1, from.0, from.1);
    for step in 1..=10 {
        let x = from.0 + (to.0 - from.0 + 20) * step / 10;
        w.post(user32::WM_MOUSEMOVE, 1, x, from.1);
    }
    w.expect("tab moved: count=3 active=1");
    w.expect("tab moved: count=3 active=2");
    // Esc puts it back and swallows the release that follows.
    w.post(user32::WM_KEYDOWN, 0x1B, 1, 0);
    w.expect("tab moved: count=3 active=0");
    w.post(user32::WM_LBUTTONUP, 0, to.0 + 20, from.1);
    // The same drag, released: the tab stays where it was dropped.
    w.post(user32::WM_MOUSEMOVE, 0, from.0, from.1);
    w.post(user32::WM_LBUTTONDOWN, 1, from.0, from.1);
    for step in 1..=10 {
        let x = from.0 + (to.0 - from.0 + 20) * step / 10;
        w.post(user32::WM_MOUSEMOVE, 1, x, from.1);
    }
    w.post(user32::WM_LBUTTONUP, 0, to.0 + 20, from.1);
    w.expect("tab moved: count=3 active=2");
    let status = w.close_and_wait();
    assert!(status.success(), "status: {status:?}");
}

#[test]
fn the_overflowing_strip_scrolls_with_the_wheel_and_the_arrows() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !have_display() {
        return;
    }
    // Eleven tabs never fit at 96 pixels each in the default window.
    let more = [LONG; 10];
    let mut w = Window::start(LONG, &more);
    let strip = w.strip(11, 0);
    assert!(strip.overflow, "the test window is too wide for the tabs");
    let (right, left) = (
        strip.scroll_right.expect("right arrow"),
        strip.scroll_left.expect("left arrow"),
    );
    // The wheel over the strip scrolls a tab per notch (its lParam is in screen coordinates).
    let mut at = user32::Point { x: 300, y: 16 };
    // SAFETY: valid window handle and a live POINT.
    unsafe { user32::ClientToScreen(w.hwnd, &mut at) };
    let wheel = |delta: i16| (delta as u16 as usize) << 16;
    w.post(user32::WM_MOUSEWHEEL, wheel(-120), at.x, at.y);
    w.expect("strip scroll: first=1");
    w.post(user32::WM_MOUSEWHEEL, wheel(120), at.x, at.y);
    w.expect("strip scroll: first=0");
    // The arrows do the same.
    w.click(Button::Left, centre(right));
    w.expect("strip scroll: first=1");
    w.click(Button::Left, centre(left));
    w.expect("strip scroll: first=0");
    let status = w.close_and_wait();
    assert!(status.success(), "status: {status:?}");
}

#[test]
fn a_new_tab_starts_in_the_folder_the_active_shell_reported() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !have_display() {
        return;
    }
    // The active tab announces its folder with OSC 9;9, once a second (under Wine a child
    // reaches the pseudo console only through CON, and not while it is starting).
    let talker = "cmd.exe /v:on /c \"ping.exe -n 3 127.0.0.1 >nul & for /l %i in (1,1,30) do (echo \x1b]9;9;C:\\windows\x07>CON & ping.exe -n 2 127.0.0.1 >nul)\"";
    let mut w = Window::start(talker, &[]);
    std::thread::sleep(Duration::from_secs(5));
    let strip = w.strip(1, 0);
    w.click(Button::Left, centre(strip.new_tab.expect("new tab button")));
    w.expect("tab spawn: ");
    let spawned = w.seen.last().cloned().unwrap_or_default();
    assert!(
        spawned.contains(r#"in Some("C:\\windows")"#),
        "the new tab did not start in the reported folder: {spawned}"
    );
    let status = w.close_and_wait();
    assert!(status.success(), "status: {status:?}");
}

#[test]
fn closing_sessions_releases_the_child_the_threads_and_the_handles() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let spawn = || Session::spawn(LONG, 80, 25, Some(Box::new(|| {}))).expect("spawn a session");
    // Warm up: the first session loads libraries and starts threads that stay.
    drop(spawn());
    std::thread::sleep(Duration::from_millis(300));
    let handles = rterm::sys::process_handle_count().expect("handle count");
    let dropped = dropped_count();
    let private = || rterm::sys::memory_usage().expect("memory counters").private;
    let private_before = private();
    let sessions: Vec<Session> = (0..4).map(|_| spawn()).collect();
    let private_with = private();
    let pids: Vec<u32> = sessions.iter().map(|s| s.pty.pid()).collect();
    // Wine does not implement the handle count (it reports 0); Windows does.
    let held = rterm::sys::process_handle_count().expect("handle count");
    assert!(
        handles == 0 || held > handles,
        "four sessions should hold handles ({handles} -> {held})"
    );
    drop(sessions);
    assert_eq!(dropped_count() - dropped, 4, "every session was dropped");
    // Their memory goes back too: most of what four sessions took is given up again.
    let (grown, kept) = (
        private_with.saturating_sub(private_before),
        private().saturating_sub(private_before),
    );
    assert!(
        grown < 512 * 1024 || kept < grown / 2,
        "memory kept after closing four sessions: grew {} KB, {} KB still held",
        grown / 1024,
        kept / 1024
    );
    for pid in pids {
        let gone = rterm::sys::wait_for_pid_exit(pid, 5000).expect("wait for the child");
        assert!(gone, "the child {pid} outlived its session");
    }
    // The handles are back to where they were (a little slack for the system's own).
    let mut after = rterm::sys::process_handle_count().expect("handle count");
    for _ in 0..20 {
        if after <= handles + 3 {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
        after = rterm::sys::process_handle_count().expect("handle count");
    }
    assert!(
        after <= handles + 3,
        "handles leaked: {handles} before, {after} after closing four sessions"
    );
}
