//! The settings modal's panel and backdrop in the real window, at the window's DPI (Windows only;
//! under Wine `scripts/verify.sh` provides a display). The debug build logs where the modal is
//! (`rterm: modal open panel=CxR outer=x,y,w,h backdrop=x,y,w,h cell=WxH dpi=N client=WxH`); the
//! tests read that line and then sample the window's own pixels with `GetPixel`:
//!
//! * the title strip keeps its colours while the modal is open;
//! * the body under the strip, padding and leftover pixels included, is darkened by the shade
//!   (`SHADE_ALPHA`) everywhere except under the panel, and the panel is centred on the backdrop;
//! * after the modal closes, the window is painted exactly as it was before it opened (no shade
//!   left on the padding);
//! * a resize while the modal is open lays the panel out again and darkens the new body, so the
//!   window looks the same as a modal opened fresh at the new size.
//!
//! The DPI is the one Windows gives the window. `scripts/modal-dpi.sh` runs this file under Wine
//! at LogPixels 96, 144 and 192; on Windows it runs at the monitor's DPI.
#![cfg(windows)]

use rterm::core::chrome::ChromeMetrics;
use rterm::core::modal::panel_in_client;
use rterm::sys::gdi32::{self, Colorref};
use rterm::sys::{is_wine, kernel32, to_wide, user32};
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::Mutex;
use std::time::{Duration, Instant};
#[path = "support/rterm.rs"]
mod rsup;
use rsup::Rterm;

/// The tests find their window by process, but they still run one at a time.
static ONE_WINDOW_AT_A_TIME: Mutex<()> = Mutex::new(());

const EXE: &str = env!("CARGO_BIN_EXE_rterm");
const F2: usize = 0x71;
const ESCAPE: usize = 0x1B;
/// Alpha of the shade (`SHADE_ALPHA` in `platform/window/modal.rs`).
const SHADE_ALPHA: u32 = 110;
/// Distance between two sample points: fine enough to catch a shifted edge, coarse enough to be quick.
const STEP: usize = 13;
/// `SWP_NOSIZE`-free move/size without changing the z-order or activating the window.
const SWP_NOMOVE: u32 = 0x0002;
const SWP_NOZORDER: u32 = 0x0004;
const SWP_NOACTIVATE: u32 = 0x0010;

/// `[window] padding` is 8 at 96 DPI (the default); the chrome sizes are scaled from it. The
/// cursor is magenta, a colour the shell's text does not use, so [`marker`] can find it.
const CONFIG: &str = "[window]\ncols = 60\nrows = 18\n[cursor]\nblink = false\n[colors]\ncursor = #ff00ff\n[keys]\nf2 = open_settings\n";

/// `x, y, w, h` in client pixels.
type Rect4 = (i32, i32, i32, i32);

/// What the debug build logs when the modal opens.
#[derive(Debug, Clone, Copy)]
struct Geometry {
    cols: u32,
    rows: u32,
    outer: Rect4,
    backdrop: Rect4,
    cell: (i32, i32),
    dpi: u32,
    client: (i32, i32),
}

/// A running window and its stderr log. Dropping it kills the child, pass or fail.
struct Window {
    child: Rterm,
    hwnd: user32::Hwnd,
    log: Receiver<String>,
}

impl Drop for Window {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Window {
    fn start() -> Window {
        Window::start_with("cmd.exe /d /c ping.exe -n 61 127.0.0.1 >nul")
    }

    /// A window whose shell runs `cmd`.
    fn start_with(cmd: &str) -> Window {
        let config =
            std::env::temp_dir().join(format!("rterm-modal-dpi-{}.conf", std::process::id()));
        std::fs::write(&config, CONFIG).expect("write the config");
        let mut child = Command::new(EXE)
            .env_remove("RTERM_LATENCY_LOG")
            .arg("--config")
            .arg(&config)
            .args(["--cmd", cmd])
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
        let deadline = Instant::now() + Duration::from_secs(20);
        let hwnd = loop {
            if let Some(h) = window_of(child.id()) {
                break h;
            }
            assert!(Instant::now() < deadline, "the window never appeared");
            std::thread::sleep(Duration::from_millis(50));
        };
        // The first pane needs a moment before it takes input, and the window its first paint.
        std::thread::sleep(Duration::from_millis(2000));
        Window { child, hwnd, log }
    }

    /// The next log line that starts with `prefix`, within 20 seconds.
    fn expect(&self, prefix: &str) -> String {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.log.recv_timeout(left) {
                Ok(line) if line.starts_with(prefix) => return line,
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout) => panic!("no `{prefix}` line in the log"),
                Err(RecvTimeoutError::Disconnected) => panic!("rterm exited before `{prefix}`"),
            }
        }
    }

    /// Opens the modal (F2 is bound to it) and reads where it went.
    fn open(&self) -> Geometry {
        self.key(F2);
        let line = self.expect("rterm: modal open");
        // The panel is drawn by the paint that follows; give it a moment.
        std::thread::sleep(Duration::from_millis(400));
        parse_open(&line)
    }

    fn close(&self) {
        self.key(ESCAPE);
        self.expect("rterm: modal closed");
        std::thread::sleep(Duration::from_millis(400));
    }

    fn key(&self, vk: usize) {
        self.post(user32::WM_KEYDOWN, vk, 1);
        self.post(user32::WM_KEYUP, vk, 1 | 3 << 30);
    }

    fn post(&self, msg: u32, wparam: usize, lparam: isize) {
        // SAFETY: the window handle is live (the child runs until the window is dropped); the
        // message carries plain values.
        unsafe { user32::PostMessageW(self.hwnd, msg, wparam, lparam) };
        std::thread::sleep(Duration::from_millis(30));
    }

    /// The client area, in pixels.
    fn client(&self) -> (i32, i32) {
        let mut r = user32::Rect::default();
        // SAFETY: valid window handle and a live RECT.
        unsafe { user32::GetClientRect(self.hwnd, &mut r) };
        (r.right - r.left, r.bottom - r.top)
    }

    /// Sizes the window's client area to `w` x `h` pixels, keeping its place.
    fn resize(&self, w: i32, h: i32) {
        let (cw, ch) = self.client();
        let mut rc = user32::Rect::default();
        // SAFETY: valid window handle and a live RECT.
        unsafe { user32::GetWindowRect(self.hwnd, &mut rc) };
        let (ww, wh) = (rc.right - rc.left + (w - cw), rc.bottom - rc.top + (h - ch));
        // SAFETY: valid window handle; the window's own frame is gone, so the window is the client.
        unsafe {
            user32::SetWindowPos(
                self.hwnd,
                std::ptr::null_mut(),
                0,
                0,
                ww,
                wh,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            )
        };
        std::thread::sleep(Duration::from_millis(600));
    }
}

/// Reads the geometry from the `rterm: modal open` line.
fn parse_open(line: &str) -> Geometry {
    let field = |key: &str| -> &str {
        line.split_whitespace()
            .find_map(|t| t.strip_prefix(key))
            .unwrap_or_else(|| panic!("`{key}` missing in: {line}"))
    };
    let rect = |key: &str| -> Rect4 {
        let v: Vec<i32> = field(key).split(',').map(|n| n.parse().unwrap()).collect();
        (v[0], v[1], v[2], v[3])
    };
    let pair = |key: &str| -> (i32, i32) {
        let (a, b) = field(key).split_once('x').expect("WxH");
        (a.parse().unwrap(), b.parse().unwrap())
    };
    let (cols, rows) = pair("panel=");
    let (cw, ch) = pair("cell=");
    let (w, h) = pair("client=");
    Geometry {
        cols: cols as u32,
        rows: rows as u32,
        outer: rect("outer="),
        backdrop: rect("backdrop="),
        cell: (cw, ch),
        dpi: field("dpi=").parse().unwrap(),
        client: (w, h),
    }
}

/// `COLORREF` as (r, g, b).
fn rgb(c: Colorref) -> (u32, u32, u32) {
    (c & 0xFF, (c >> 8) & 0xFF, (c >> 16) & 0xFF)
}

/// The colour of `c` under the shade: black at `SHADE_ALPHA` over 255.
fn shaded(c: u32) -> u32 {
    c * (255 - SHADE_ALPHA) / 255
}

/// The pixels at `points` of the window's client area (`CLR_INVALID` outside the window).
fn sample(hwnd: user32::Hwnd, points: &[(i32, i32)]) -> Vec<(u32, u32, u32)> {
    // SAFETY: the window's DC is released below; GetPixel only reads.
    let dc = unsafe { user32::GetDC(hwnd) };
    let out = points
        .iter()
        // SAFETY: `dc` is the window's DC, valid until the ReleaseDC below.
        .map(|&(x, y)| rgb(unsafe { gdi32::GetPixel(dc, x, y) }))
        .collect();
    // SAFETY: matches the GetDC above.
    unsafe { user32::ReleaseDC(hwnd, dc) };
    out
}

/// A grid of sample points over a `w` x `h` client area.
fn grid(w: i32, h: i32) -> Vec<(i32, i32)> {
    (0..h)
        .step_by(STEP)
        .flat_map(|y| (0..w).step_by(STEP).map(move |x| (x, y)))
        .collect()
}

/// Whether a sample is the cursor: magenta (`CONFIG`), or magenta under the shade. The shell
/// writes while the window runs, so the cursor may stand in another cell at each sample; such
/// samples are left out of the comparisons (everything else must match).
fn marker(c: (u32, u32, u32)) -> bool {
    let (r, g, b) = c;
    let magenta = |v: u32| v.abs_diff(255) <= 3 || v.abs_diff(shaded(255)) <= 3;
    magenta(r) && g <= 3 && magenta(b)
}

fn inside(r: Rect4, x: i32, y: i32) -> bool {
    x >= r.0 && y >= r.1 && x < r.0 + r.2 && y < r.1 + r.3
}

/// Asserts that the body samples are darkened and the strip samples unchanged, outside the panel.
fn assert_shade(
    g: &Geometry,
    points: &[(i32, i32)],
    closed: &[(u32, u32, u32)],
    open: &[(u32, u32, u32)],
) -> usize {
    let mut shaded_points = 0;
    for (i, &(x, y)) in points.iter().enumerate() {
        if marker(closed[i]) || marker(open[i]) || inside(g.outer, x, y) {
            continue;
        }
        if y < g.backdrop.1 {
            assert_eq!(
                open[i], closed[i],
                "strip pixel ({x},{y}) changed with the modal open"
            );
            continue;
        }
        shaded_points += 1;
        let (c, o) = (closed[i], open[i]);
        for (before, after, ch) in [(c.0, o.0, "r"), (c.1, o.1, "g"), (c.2, o.2, "b")] {
            let want = shaded(before);
            assert!(
                after.abs_diff(want) <= 2,
                "body pixel ({x},{y}) {ch}: {after}, want {want} (closed {before}), outside the panel {:?}",
                g.outer
            );
        }
    }
    shaded_points
}

/// The panel sits in the middle of the backdrop: the gaps on each side differ by at most the odd
/// pixel, and its size is whole cells.
fn assert_centred(g: &Geometry) {
    let (o, b) = (g.outer, g.backdrop);
    assert_eq!(
        (o.2, o.3),
        (g.cols as i32 * g.cell.0, g.rows as i32 * g.cell.1),
        "{g:?}"
    );
    let (left, right) = (o.0 - b.0, b.0 + b.2 - (o.0 + o.2));
    let (top, bottom) = (o.1 - b.1, b.1 + b.3 - (o.1 + o.3));
    assert!(
        left.abs_diff(right) <= 1,
        "horizontal gaps {left} and {right}: {g:?}"
    );
    assert!(
        top.abs_diff(bottom) <= 1,
        "vertical gaps {top} and {bottom}: {g:?}"
    );
}

/// The chrome sizes the window uses at the DPI of the modal log line.
fn metrics_at(g: &Geometry) -> ChromeMetrics {
    ChromeMetrics::default().with_padding(8).scaled(g.dpi)
}

/// Compares two sample sets point by point (`tolerance` per channel), cursor samples aside.
fn assert_same(
    points: &[(i32, i32)],
    a: &[(u32, u32, u32)],
    b: &[(u32, u32, u32)],
    tolerance: u32,
    what: &str,
) {
    let mut compared = 0;
    for (i, (p, q)) in a.iter().zip(b).enumerate() {
        if marker(*p) || marker(*q) {
            continue;
        }
        compared += 1;
        let (x, y) = points[i];
        assert!(
            p.0.abs_diff(q.0) <= tolerance
                && p.1.abs_diff(q.1) <= tolerance
                && p.2.abs_diff(q.2) <= tolerance,
            "{what}: pixel ({x},{y}) {p:?} != {q:?}"
        );
    }
    assert!(
        compared > points.len() / 2,
        "{what}: only {compared} samples compared"
    );
}

/// The search state of [`window_of`]: the process, the class name and the window found.
struct Search {
    pid: u32,
    class: Vec<u16>,
    found: Option<usize>,
}

/// Called by `EnumWindows` for each top-level window until the right one is found.
unsafe extern "system" fn visit(hwnd: user32::Hwnd, param: user32::Lparam) -> kernel32::Bool {
    // SAFETY: `param` is the `Search` that `window_of` passes, alive for the whole enumeration.
    let search = unsafe { &mut *(param as *mut Search) };
    let mut owner = 0u32;
    // SAFETY: `hwnd` is a window the enumeration reported; `owner` is valid for a write.
    unsafe { user32::GetWindowThreadProcessId(hwnd, &mut owner) };
    let mut name = [0u16; 256];
    // SAFETY: `name` is valid for `name.len()` UTF-16 units.
    let n = unsafe { user32::GetClassNameW(hwnd, name.as_mut_ptr(), name.len() as i32) };
    let wanted = &search.class[..search.class.len() - 1];
    if n > 0 && &name[..n as usize] == wanted && owner == search.pid {
        search.found = Some(hwnd as usize);
        return 0;
    }
    1
}

/// The `rtermWindow` window that belongs to process `pid`, if it exists.
fn window_of(pid: u32) -> Option<user32::Hwnd> {
    let mut search = Search {
        pid,
        class: to_wide("rtermWindow"),
        found: None,
    };
    // SAFETY: `visit` only reads and writes `search`, which lives for the whole call.
    unsafe { user32::EnumWindows(visit, &mut search as *mut Search as user32::Lparam) };
    search.found.map(|h| h as user32::Hwnd)
}

/// Makes the test process DPI aware like rterm, so the client sizes it reads and the sizes it
/// sets are in the window's physical pixels.
fn per_monitor_aware() {
    let api = user32::DpiApi::load();
    api.enable_per_monitor_v2();
}

#[test]
fn the_backdrop_is_the_body_and_the_panel_is_centred_on_it() {
    let _one = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if is_wine() && std::env::var_os("DISPLAY").is_none() {
        eprintln!("NOTE: no DISPLAY under Wine; run through scripts/verify.sh (Xvfb). Skipped.");
        return;
    }
    per_monitor_aware();
    let window = Window::start();
    let (w, h) = window.client();
    let points = grid(w, h);
    let closed = sample(window.hwnd, &points);
    let g = window.open();
    println!(
        "modal_dpi: dpi={} cell={:?} client={:?} outer={:?} backdrop={:?}",
        g.dpi, g.cell, g.client, g.outer, g.backdrop
    );
    let metrics = metrics_at(&g);
    assert_eq!(
        g.client,
        (w, h),
        "the window the log describes is the one we sampled"
    );
    assert_eq!(
        g.backdrop,
        (0, metrics.strip_h as i32, w, h - metrics.strip_h as i32),
        "{g:?}"
    );
    assert_centred(&g);
    // The panel is where core::modal says it goes for this window at this DPI.
    let expected = panel_in_client(
        w as u32,
        h as u32,
        &metrics,
        g.cell.0 as u32,
        g.cell.1 as u32,
    )
    .expect("a cell");
    assert_eq!(
        g.outer,
        (
            expected.outer.x as i32,
            expected.outer.y as i32,
            expected.outer.w as i32,
            expected.outer.h as i32
        ),
        "panel {g:?} against the core layout"
    );
    let open = sample(window.hwnd, &points);
    let shaded_points = assert_shade(&g, &points, &closed, &open);
    assert!(
        shaded_points > 50,
        "too few body samples outside the panel: {shaded_points}"
    );
    window.close();
    // Nothing of the shade is left behind: the window is painted as it was before the modal.
    let after = sample(window.hwnd, &points);
    assert_same(&points, &after, &closed, 1, "after the modal closed");
}

#[test]
fn the_backdrop_and_the_panel_follow_a_resize_while_open() {
    let _one = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if is_wine() && std::env::var_os("DISPLAY").is_none() {
        eprintln!("NOTE: no DISPLAY under Wine; run through scripts/verify.sh (Xvfb). Skipped.");
        return;
    }
    per_monitor_aware();
    let window = Window::start();
    let g0 = window.open();
    let metrics = metrics_at(&g0);
    // A smaller window (50 x 16 cells at this DPI) while the modal is open.
    let (cw, ch) = g0.cell;
    let pad = metrics.padding as i32;
    let (w, h) = (
        50 * cw + 2 * pad,
        metrics.strip_h as i32 + 16 * ch + 2 * pad,
    );
    window.resize(w, h);
    let (rw, rh) = window.client();
    assert_eq!((rw, rh), (w, h), "the window did not take the new size");
    let resized_open_points = grid(rw, rh);
    let resized_open = sample(window.hwnd, &resized_open_points);
    window.close();
    let closed_points = grid(rw, rh);
    let closed = sample(window.hwnd, &closed_points);
    // A modal opened fresh at the new size must look like the resized one.
    let g1 = window.open();
    assert_eq!(g1.client, (rw, rh), "{g1:?}");
    assert_centred(&g1);
    let fresh = sample(window.hwnd, &resized_open_points);
    assert_same(
        &resized_open_points,
        &resized_open,
        &fresh,
        2,
        "resized while open vs opened fresh",
    );
    let shaded_points = assert_shade(&g1, &resized_open_points, &closed, &fresh);
    assert!(
        shaded_points > 20,
        "too few body samples outside the panel: {shaded_points}"
    );
    window.close();
    let after = sample(window.hwnd, &closed_points);
    assert_same(&closed_points, &after, &closed, 1, "after the second close");
}

/// The shell's text stays where it was after the modal closes. The panel is drawn with the
/// renderer pointed at it; a renderer left there draws every row of the shell at the panel's
/// place afterwards (seen in a real window: the text slid towards the bottom right corner).
#[test]
fn the_text_of_the_shell_is_where_it_was_after_the_modal_closes() {
    let _one = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if is_wine() && std::env::var_os("DISPLAY").is_none() {
        eprintln!("NOTE: no DISPLAY under Wine; run through scripts/verify.sh (Xvfb). Skipped.");
        return;
    }
    per_monitor_aware();
    // The child leaves CON alone while the pseudo console starts (see `repeating` in window.rs).
    let row = "echo ################################>CON";
    let quiet = "ping.exe -n 3 127.0.0.1 >nul";
    let window = Window::start_with(&format!(
        "cmd.exe /d /c \"{quiet} & {row} & {row} & {row} & ping.exe -n 61 127.0.0.1 >nul\""
    ));
    let (w, h) = window.client();
    let strip = ChromeMetrics::default()
        .with_padding(8)
        .scaled(
            user32::DpiApi::load()
                .dpi_for_window(window.hwnd)
                .unwrap_or(96),
        )
        .strip_h as i32;
    // Every third pixel of the body's left half: a glyph stroke cannot slip between the samples.
    let points: Vec<(i32, i32)> = (strip..h)
        .step_by(3)
        .flat_map(|y| (0..w / 2).step_by(3).map(move |x| (x, y)))
        .collect();
    let ink = |samples: &[(u32, u32, u32)]| {
        let background = samples[samples.len() - 1];
        samples
            .iter()
            .filter(|c| **c != background && !marker(**c))
            .count()
    };
    let deadline = Instant::now() + Duration::from_secs(15);
    let before = loop {
        let now = sample(window.hwnd, &points);
        if ink(&now) > 100 {
            // The rows may still be arriving: take them once they stopped.
            std::thread::sleep(Duration::from_millis(700));
            break sample(window.hwnd, &points);
        }
        assert!(
            Instant::now() < deadline,
            "the shell's text never reached the screen"
        );
        std::thread::sleep(Duration::from_millis(200));
    };
    window.open();
    window.close();
    let after = sample(window.hwnd, &points);
    assert_same(
        &points,
        &after,
        &before,
        1,
        "the text after the modal closed",
    );
    // And again: the second opening starts from what the first one left.
    window.open();
    window.close();
    let again = sample(window.hwnd, &points);
    assert_same(&points, &again, &before, 1, "the text after a second modal");
}
