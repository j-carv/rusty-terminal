//! The terminal window: class registration, message loop and the state behind the window
//! procedure.
//!
//! # Event flow
//!
//! The PTY reader thread (and the child-exit waiter) call a notifier that posts `WM_PTY` to the
//! window, but only when the previous post has been handled (an `AtomicBool` coalesces them).
//! `WM_PTY` drains the output channel into the `vt::Terminal`, writes the replies back to the
//! child, marks the cursor rows dirty and invalidates the dirty rows; the rows are redrawn
//! into the back buffer in `WM_PAINT`, which then blits only the invalid region.
//!
//! # Timers
//!
//! Nothing polls. A timer exists only (a) while the window has focus and the cursor is
//! visible and blinking (`TIMER_BLINK`, killed on `WM_KILLFOCUS` or when the cursor is hidden)
//! and (b) as a one-shot 150 ms safety net while synchronized output (`?2026`) holds painting
//! back (`TIMER_SYNC`). In debug builds every `SetTimer`/`KillTimer` is logged to stderr.
//!
//! # Re-entrancy
//!
//! The state lives in a thread-local `RefCell`. Win32 calls that can synchronously send
//! messages back to the window procedure (`UpdateWindow`, `SetWindowPos`, `DestroyWindow`) are
//! made only after the borrow is released, via [`Outcome`]; a message that arrives while the
//! state is borrowed goes to `DefWindowProcW`.

use crate::core::config::Config;
use crate::core::input::{self, InputModes, Key, Mods};
use crate::platform::render::{screen_dpi, CursorView, Renderer, Surface};
use crate::platform::session::Session;
use crate::sys::kernel32;
use crate::sys::user32::{self as u32api, DpiApi, Hwnd, Lparam, Lresult, Rect, Wparam};
use crate::sys::{self, last_error, to_wide};
use std::cell::RefCell;
use std::io::{self, Write};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::TryRecvError;
use std::sync::Arc;
use std::time::Duration;

/// Posted by the PTY notifier: output (or the end of the child) is waiting.
const WM_PTY: u32 = u32api::WM_APP + 1;
/// Posted once by the RAM-measuring helper thread.
const WM_MEASURE: u32 = u32api::WM_APP + 2;
const TIMER_BLINK: usize = 1;
const TIMER_SYNC: usize = 2;
const BLINK_MS: u32 = 530;
/// Longest a synchronized-output frame may hold painting back.
const SYNC_TIMEOUT_MS: u32 = 150;
/// Bytes fed to the terminal per `WM_PTY` before painting and yielding to other messages.
const FEED_BUDGET: usize = 256 * 1024;
const CLASS_NAME: &str = "rtermWindow";
const DEFAULT_TITLE: &str = "rterm";
const IDC_ARROW: usize = 32512;

/// What to run in the window.
pub struct Options {
    /// Command line of the child (normally the shell).
    pub cmd: String,
    /// `--measure-ram`: after this many milliseconds print the memory counters and close.
    pub measure_ms: Option<u64>,
}

/// Work to do after the state borrow ends, plus the window procedure's answer.
#[derive(Default)]
struct Outcome {
    /// `Some` = return this; `None` = pass the message to `DefWindowProcW`.
    result: Option<Lresult>,
    /// Paint synchronously now (`UpdateWindow`).
    update: bool,
    /// Destroy the window (child exited, measurement done).
    close: bool,
    /// Move/size the window to this rectangle (`WM_DPICHANGED`).
    reposition: Option<Rect>,
}

impl Outcome {
    fn handled() -> Outcome {
        Outcome {
            result: Some(0),
            ..Outcome::default()
        }
    }
}

struct State {
    hwnd: Hwnd,
    session: Session,
    renderer: Renderer,
    wake: Arc<AtomicBool>,
    focused: bool,
    /// Blink phase: false only during the "off" half of a blinking cursor.
    blink_on: bool,
    blink_timer: bool,
    sync_timer: bool,
    /// The sync-output timeout fired: the next paint ignores mode 2026.
    force_paint: bool,
    /// The cursor as drawn in the back buffer.
    drawn_cursor: Option<CursorView>,
    /// The cell metrics changed (DPI): the next `WM_SIZE` must redraw everything.
    relayout: bool,
    /// First half of a UTF-16 surrogate pair received in `WM_CHAR`.
    high_surrogate: Option<u16>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

// ------------------------------------------------------------------------- timers ---

fn set_timer(hwnd: Hwnd, id: usize, ms: u32) {
    if cfg!(debug_assertions) {
        eprintln!("rterm: SetTimer id={id} ms={ms}");
    }
    // SAFETY: plain call with a valid window handle; a null callback delivers WM_TIMER.
    unsafe { u32api::SetTimer(hwnd, id, ms, null()) };
}

fn kill_timer(hwnd: Hwnd, id: usize) {
    if cfg!(debug_assertions) {
        eprintln!("rterm: KillTimer id={id}");
    }
    // SAFETY: plain call with a valid window handle.
    unsafe { u32api::KillTimer(hwnd, id) };
}

// ---------------------------------------------------------------------- key input ---

/// Virtual-key code of a non-text key to its terminal key.
fn map_vk(vk: u32) -> Option<Key> {
    Some(match vk {
        u32api::VK_BACK => Key::Backspace,
        u32api::VK_TAB => Key::Tab,
        u32api::VK_RETURN => Key::Enter,
        u32api::VK_ESCAPE => Key::Escape,
        u32api::VK_PRIOR => Key::PageUp,
        u32api::VK_NEXT => Key::PageDown,
        u32api::VK_END => Key::End,
        u32api::VK_HOME => Key::Home,
        u32api::VK_LEFT => Key::Left,
        u32api::VK_UP => Key::Up,
        u32api::VK_RIGHT => Key::Right,
        u32api::VK_DOWN => Key::Down,
        u32api::VK_INSERT => Key::Insert,
        u32api::VK_DELETE => Key::Delete,
        0x70..=0x7B => Key::F((vk - 0x6F) as u8),
        _ => return None,
    })
}

fn current_mods() -> Mods {
    let down = |vk: i32| {
        // SAFETY: GetKeyState has no preconditions.
        let state = unsafe { u32api::GetKeyState(vk) };
        state < 0
    };
    Mods {
        shift: down(u32api::VK_SHIFT),
        ctrl: down(u32api::VK_CONTROL),
        alt: down(u32api::VK_MENU),
        meta: false,
    }
}

// --------------------------------------------------------------------------- state ---

impl State {
    fn input_modes(&self) -> InputModes {
        let m = &self.session.term.grid.modes;
        InputModes {
            cursor_keys_app: m.app_cursor_keys,
            keypad_app: m.app_keypad,
            bracketed_paste: m.bracketed_paste,
            focus_events: m.focus_events,
            newline_mode: m.newline,
            ..InputModes::default()
        }
    }

    fn send(&mut self, bytes: &[u8]) {
        if !bytes.is_empty() {
            // A write error means the child is gone; the exit notification closes the window.
            let _ = self.session.pty.write_input(bytes);
        }
    }

    fn handle(&mut self, msg: u32, wparam: Wparam, lparam: Lparam) -> Outcome {
        match msg {
            WM_PTY => self.on_pty(),
            WM_MEASURE => self.on_measure(),
            u32api::WM_PAINT => {
                self.on_paint();
                Outcome::handled()
            }
            u32api::WM_SIZE if wparam != u32api::SIZE_MINIMIZED => {
                let w = (lparam & 0xFFFF) as i32;
                let h = ((lparam >> 16) & 0xFFFF) as i32;
                self.on_size(w, h);
                Outcome::handled()
            }
            u32api::WM_DPICHANGED => self.on_dpi_changed(wparam, lparam),
            u32api::WM_TIMER => self.on_timer(wparam),
            u32api::WM_SETFOCUS => self.on_focus(true),
            u32api::WM_KILLFOCUS => self.on_focus(false),
            u32api::WM_KEYDOWN => self.on_keydown(wparam as u32),
            u32api::WM_CHAR => self.on_char(wparam as u16),
            _ => Outcome::default(),
        }
    }

    // ----- PTY output -----

    fn on_pty(&mut self) -> Outcome {
        // Cleared first: a chunk arriving from now on posts a new message.
        self.wake.store(false, Ordering::Release);
        let mut fed = 0;
        let mut ended = false;
        loop {
            match self.session.pty.output().try_recv() {
                Ok(chunk) => {
                    fed += chunk.len();
                    // Reply write errors mean the child is gone; see `send`.
                    let _ = self.session.feed(&chunk);
                    if fed >= FEED_BUDGET {
                        self.repost();
                        break;
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    ended = true;
                    break;
                }
            }
        }
        let update = self.after_output();
        let exited = ended || self.session.pty.wait_exit(Duration::ZERO);
        Outcome {
            result: Some(0),
            update,
            close: exited,
            reposition: None,
        }
    }

    /// Asks for another `WM_PTY` without waiting for the reader (budget exhausted).
    fn repost(&self) {
        if !self.wake.swap(true, Ordering::AcqRel) {
            // SAFETY: plain call; posting to our own window.
            unsafe { u32api::PostMessageW(self.hwnd, WM_PTY, 0, 0) };
        }
    }

    /// Reacts to terminal state changes; true when a synchronous paint should follow.
    fn after_output(&mut self) -> bool {
        let grid = &mut self.session.term.grid;
        if grid.title_changed {
            grid.title_changed = false;
            let title = if grid.title.is_empty() {
                DEFAULT_TITLE
            } else {
                &grid.title
            };
            let wide = to_wide(title);
            // SAFETY: NUL-terminated UTF-16 buffer and a valid window handle.
            unsafe { u32api::SetWindowTextW(self.hwnd, wide.as_ptr()) };
        }
        // Clipboard requests (OSC 52) are handled in M5; do not let them pile up.
        grid.clipboard_requests.clear();
        if self.renderer.set_reverse(grid.modes.reverse_video) {
            grid.mark_all_dirty();
        }
        // Output restarts the blink cycle with the cursor visible.
        self.blink_on = true;
        self.mark_cursor_rows();
        self.update_blink_timer();
        self.request_paint()
    }

    // ----- cursor and timers -----

    fn cursor_view(&self) -> Option<CursorView> {
        let grid = &self.session.term.grid;
        if !grid.modes.cursor_visible {
            return None;
        }
        if self.focused && grid.modes.cursor_blink && !self.blink_on {
            return None;
        }
        let c = grid.cursor();
        Some(CursorView {
            row: c.row,
            col: c.col,
            shape: grid.modes.cursor_shape,
            focused: self.focused,
        })
    }

    /// Moving the cursor does not dirty rows: mark the row it left and the row it is on.
    fn mark_cursor_rows(&mut self) {
        let now = self.cursor_view();
        if now != self.drawn_cursor {
            let grid = &mut self.session.term.grid;
            for view in [self.drawn_cursor, now].into_iter().flatten() {
                grid.mark_dirty(view.row);
            }
        }
    }

    /// The blink timer runs only while focused with a visible, blinking cursor.
    fn update_blink_timer(&mut self) {
        let modes = &self.session.term.grid.modes;
        let want = self.focused && modes.cursor_visible && modes.cursor_blink;
        if want && !self.blink_timer {
            set_timer(self.hwnd, TIMER_BLINK, BLINK_MS);
        } else if !want && self.blink_timer {
            kill_timer(self.hwnd, TIMER_BLINK);
            self.blink_on = true;
        }
        self.blink_timer = want;
    }

    fn on_timer(&mut self, id: Wparam) -> Outcome {
        match id {
            TIMER_BLINK => {
                self.blink_on = !self.blink_on;
                self.mark_cursor_rows();
                Outcome {
                    update: self.invalidate_dirty(),
                    ..Outcome::handled()
                }
            }
            TIMER_SYNC => {
                kill_timer(self.hwnd, TIMER_SYNC);
                self.sync_timer = false;
                self.force_paint = true;
                Outcome {
                    update: self.invalidate_dirty(),
                    ..Outcome::handled()
                }
            }
            _ => Outcome::default(),
        }
    }

    fn on_focus(&mut self, focused: bool) -> Outcome {
        self.focused = focused;
        self.blink_on = true;
        self.mark_cursor_rows();
        self.update_blink_timer();
        let mut bytes = Vec::new();
        input::encode_focus(focused, &self.input_modes(), &mut bytes);
        self.send(&bytes);
        Outcome {
            update: self.invalidate_dirty(),
            ..Outcome::handled()
        }
    }

    // ----- painting -----

    /// Invalidates the dirty rows, or arms the safety timeout while synchronized output holds
    /// painting back. True when a synchronous paint should follow.
    fn request_paint(&mut self) -> bool {
        if self.session.term.grid.modes.sync_output && !self.force_paint {
            if !self.sync_timer {
                set_timer(self.hwnd, TIMER_SYNC, SYNC_TIMEOUT_MS);
                self.sync_timer = true;
            }
            return false;
        }
        if self.sync_timer {
            kill_timer(self.hwnd, TIMER_SYNC);
            self.sync_timer = false;
        }
        self.invalidate_dirty()
    }

    /// `InvalidateRect` for each run of consecutive dirty rows. True if there were any.
    fn invalidate_dirty(&mut self) -> bool {
        let mut run: Option<(usize, usize)> = None;
        let mut any = false;
        let rows: Vec<usize> = self.session.term.grid.dirty_rows().collect();
        for row in rows {
            run = match run {
                Some((first, last)) if last + 1 == row => Some((first, row)),
                Some((first, last)) => {
                    self.invalidate_rows(first, last);
                    Some((row, row))
                }
                None => Some((row, row)),
            };
            any = true;
        }
        if let Some((first, last)) = run {
            self.invalidate_rows(first, last);
        }
        any
    }

    fn invalidate_rows(&self, first: usize, last: usize) {
        let mut rect = self.renderer.row_rect(first);
        rect.bottom = self.renderer.row_rect(last).bottom;
        // SAFETY: valid window handle and a live RECT; no background erase.
        unsafe { u32api::InvalidateRect(self.hwnd, &rect, 0) };
    }

    fn on_paint(&mut self) {
        let mut ps = u32api::PaintStruct {
            hdc: null_mut(),
            erase: 0,
            paint: Rect::default(),
            restore: 0,
            inc_update: 0,
            reserved: [0; 32],
        };
        // SAFETY: valid window handle and a live PAINTSTRUCT; paired with EndPaint below.
        let hdc = unsafe { u32api::BeginPaint(self.hwnd, &mut ps) };
        self.render_dirty();
        self.renderer.blit(hdc, &ps.paint);
        // SAFETY: matches the BeginPaint above.
        unsafe { u32api::EndPaint(self.hwnd, &ps) };
    }

    /// Redraws the dirty rows into the back buffer, unless synchronized output is holding the
    /// frame back (an exposure repaint then shows the previous complete frame).
    fn render_dirty(&mut self) {
        if self.session.term.grid.modes.sync_output && !self.force_paint {
            return;
        }
        self.force_paint = false;
        let cursor = self.cursor_view();
        let grid = &mut self.session.term.grid;
        let rows: Vec<usize> = grid.dirty_rows().collect();
        self.renderer.draw_rows(grid, rows, cursor);
        grid.clear_dirty();
        self.drawn_cursor = cursor;
    }

    // ----- geometry -----

    fn on_size(&mut self, width: i32, height: i32) {
        if width <= 0 || height <= 0 {
            return;
        }
        // Showing the window repeats the size it already has: reallocating the back buffer
        // (megabytes) for nothing would only add churn.
        let same_size = self.renderer.surface_size() == (width, height) && !self.relayout;
        self.relayout = false;
        if !same_size {
            self.renderer.resize(width, height);
        }
        let (cols, rows) = self.renderer.grid_size_for(width, height);
        let grid = &self.session.term.grid;
        if (cols, rows) != (grid.cols(), grid.rows()) {
            self.session.term.resize(cols, rows);
            // Failure is not fatal: the child just keeps the old size.
            let _ = self.session.pty.resize(cols as u16, rows as u16);
        } else if same_size {
            return;
        }
        self.session.term.grid.mark_all_dirty();
        self.drawn_cursor = None;
        // SAFETY: valid window handle; a null rect invalidates the whole client area.
        unsafe { u32api::InvalidateRect(self.hwnd, null(), 0) };
    }

    fn on_dpi_changed(&mut self, wparam: Wparam, lparam: Lparam) -> Outcome {
        let dpi = (wparam & 0xFFFF) as u32;
        // SAFETY: for WM_DPICHANGED, lparam points to the suggested RECT, valid during the call.
        let suggested = unsafe { *(lparam as *const Rect) };
        self.renderer.set_dpi(dpi);
        // The new cell size invalidates the back buffer contents even if its size stays.
        self.relayout = true;
        Outcome {
            reposition: Some(suggested),
            ..Outcome::handled()
        }
    }

    // ----- keyboard (minimal; the full mapping is M4) -----

    fn on_keydown(&mut self, vk: u32) -> Outcome {
        let Some(key) = map_vk(vk) else {
            return Outcome::default();
        };
        let mut bytes = Vec::new();
        input::encode_key(key, current_mods(), &self.input_modes(), &mut bytes);
        self.send(&bytes);
        self.typed()
    }

    fn on_char(&mut self, unit: u16) -> Outcome {
        // Enter, Tab, Backspace and Escape are sent from WM_KEYDOWN.
        if matches!(unit, 0x08 | 0x09 | 0x0D | 0x1B) {
            return Outcome::handled();
        }
        let ch = match (self.high_surrogate.take(), unit) {
            (Some(high), 0xDC00..=0xDFFF) => {
                char::decode_utf16([high, unit]).next().and_then(|r| r.ok())
            }
            (_, 0xD800..=0xDBFF) => {
                self.high_surrogate = Some(unit);
                return Outcome::handled();
            }
            _ => char::from_u32(unit as u32),
        };
        if let Some(ch) = ch {
            let mut buf = [0u8; 4];
            self.send(ch.encode_utf8(&mut buf).as_bytes());
        }
        self.typed()
    }

    /// Typing restarts the blink cycle with the cursor visible.
    fn typed(&mut self) -> Outcome {
        if !self.blink_on {
            self.blink_on = true;
            self.mark_cursor_rows();
        }
        Outcome {
            update: self.invalidate_dirty(),
            ..Outcome::handled()
        }
    }

    // ----- RAM measurement -----

    fn on_measure(&mut self) -> Outcome {
        let mut out = io::stdout().lock();
        let _ = match sys::memory_usage() {
            Some(m) => writeln!(
                out,
                "working_set_kb={} private_kb={}",
                m.working_set / 1024,
                m.private / 1024
            ),
            None => writeln!(io::stderr(), "rterm: GetProcessMemoryInfo failed"),
        };
        let _ = out.flush();
        Outcome {
            close: true,
            ..Outcome::handled()
        }
    }
}

// ------------------------------------------------------------------ window procedure ---

unsafe extern "system" fn wnd_proc(
    hwnd: Hwnd,
    msg: u32,
    wparam: Wparam,
    lparam: Lparam,
) -> Lresult {
    match msg {
        // The back buffer covers the client area; erasing would only flicker.
        u32api::WM_ERASEBKGND => return 1,
        u32api::WM_DESTROY => {
            // SAFETY: plain call.
            unsafe { u32api::PostQuitMessage(0) };
            return 0;
        }
        _ => {}
    }
    let outcome = STATE.with(|cell| match cell.try_borrow_mut() {
        Ok(mut guard) => guard
            .as_mut()
            .map(|state| state.handle(msg, wparam, lparam)),
        // Re-entered while the state is in use (a synchronous message sent by our own call).
        Err(_) => None,
    });
    let Some(outcome) = outcome else {
        // SAFETY: forwarding the unmodified arguments of this window procedure.
        return unsafe { u32api::DefWindowProcW(hwnd, msg, wparam, lparam) };
    };
    // The borrow is released: these calls may re-enter the window procedure.
    if let Some(r) = outcome.reposition {
        // SAFETY: valid window handle; synchronous WM_SIZE/WM_MOVE follow.
        unsafe {
            u32api::SetWindowPos(
                hwnd,
                null_mut(),
                r.left,
                r.top,
                r.width(),
                r.height(),
                u32api::SWP_NOZORDER | u32api::SWP_NOACTIVATE,
            )
        };
    }
    if outcome.update {
        // SAFETY: valid window handle; paints the invalid region through WM_PAINT.
        unsafe { u32api::UpdateWindow(hwnd) };
    }
    if outcome.close {
        // SAFETY: valid window handle.
        unsafe { u32api::DestroyWindow(hwnd) };
    }
    match outcome.result {
        Some(r) => r,
        // SAFETY: forwarding the unmodified arguments of this window procedure.
        None => unsafe { u32api::DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

// ------------------------------------------------------------------------ start-up ---

fn register_class() -> io::Result<Vec<u16>> {
    let class_name = to_wide(CLASS_NAME);
    // SAFETY: a null module name returns the handle of the running executable.
    let instance = unsafe { kernel32::GetModuleHandleW(null()) };
    // SAFETY: IDC_ARROW is a predefined cursor resource id.
    let cursor = unsafe { u32api::LoadCursorW(null_mut(), u32api::int_resource(IDC_ARROW)) };
    let class = u32api::WndClassExW {
        size: size_of::<u32api::WndClassExW>() as u32,
        style: 0,
        wnd_proc: Some(wnd_proc),
        cls_extra: 0,
        wnd_extra: 0,
        instance,
        icon: null_mut(),
        cursor,
        background: null_mut(),
        menu_name: null(),
        class_name: class_name.as_ptr(),
        icon_small: null_mut(),
    };
    // SAFETY: `class` is fully initialized and `class_name` outlives the call.
    if unsafe { u32api::RegisterClassExW(&class) } == 0 {
        return Err(last_error());
    }
    Ok(class_name)
}

fn create_window(class_name: &[u16]) -> io::Result<Hwnd> {
    // SAFETY: null module name = this executable.
    let instance = unsafe { kernel32::GetModuleHandleW(null()) };
    let title = to_wide(DEFAULT_TITLE);
    // SAFETY: both strings are NUL-terminated UTF-16 that outlive the call; the window is
    // created hidden (no WS_VISIBLE) and sized properly before it is shown.
    let hwnd = unsafe {
        u32api::CreateWindowExW(
            0,
            class_name.as_ptr(),
            title.as_ptr(),
            u32api::WS_OVERLAPPEDWINDOW | u32api::WS_CLIPCHILDREN,
            u32api::CW_USEDEFAULT,
            u32api::CW_USEDEFAULT,
            640,
            480,
            null_mut(),
            null_mut(),
            instance,
            null_mut(),
        )
    };
    if hwnd.is_null() {
        return Err(last_error());
    }
    Ok(hwnd)
}

/// DECSCUSR sequence that applies the configured default cursor style.
pub(crate) fn default_cursor_sequence(config: &Config) -> String {
    use crate::core::config::CursorStyle;
    let base = match config.cursor.style {
        CursorStyle::Block => 1,
        CursorStyle::Underline => 3,
        CursorStyle::Bar => 5,
    };
    let n = if config.cursor.blink { base } else { base + 1 };
    format!("\x1b[{n} q")
}

/// Opens the window, runs the child on a pseudo console and pumps messages until the window
/// closes (the user closed it, the child exited, or the RAM measurement finished).
pub fn run(config: &Config, options: &Options) -> io::Result<()> {
    let dpi_api = DpiApi::load();
    // Refusal (older Windows) only means the system scales the window; not an error.
    dpi_api.enable_per_monitor_v2();
    let class_name = register_class()?;
    let hwnd = create_window(&class_name)?;

    let dpi = dpi_api.dpi_for_window(hwnd).unwrap_or_else(screen_dpi);
    let renderer = Renderer::new(config, dpi, Surface::Window);
    let (cols, rows) = (config.window.cols as usize, config.window.rows as usize);
    let (cw, ch) = renderer.client_size_for(cols, rows);
    let mut outer = Rect {
        left: 0,
        top: 0,
        right: cw,
        bottom: ch,
    };
    dpi_api.adjust_window_rect(&mut outer, u32api::WS_OVERLAPPEDWINDOW, 0, dpi);
    // SAFETY: valid window handle; WM_SIZE arrives before the state exists and is ignored,
    // the size is applied explicitly below.
    unsafe {
        u32api::SetWindowPos(
            hwnd,
            null_mut(),
            0,
            0,
            outer.width(),
            outer.height(),
            u32api::SWP_NOZORDER | u32api::SWP_NOACTIVATE | u32api::SWP_NOMOVE,
        )
    };

    let wake = Arc::new(AtomicBool::new(false));
    let notifier = {
        let wake = wake.clone();
        let target = hwnd as usize;
        Box::new(move || {
            if !wake.swap(true, Ordering::AcqRel) {
                // SAFETY: PostMessageW is thread-safe; a destroyed window just fails.
                unsafe { u32api::PostMessageW(target as Hwnd, WM_PTY, 0, 0) };
            }
        })
    };
    let mut session = match Session::spawn(&options.cmd, cols as u16, rows as u16, Some(notifier)) {
        Ok(s) => s,
        Err(e) => {
            // SAFETY: valid window handle.
            unsafe { u32api::DestroyWindow(hwnd) };
            return Err(e);
        }
    };
    session
        .term
        .feed(default_cursor_sequence(config).as_bytes());
    if let Some(ms) = options.measure_ms {
        let target = hwnd as usize;
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(ms));
            // SAFETY: PostMessageW is thread-safe.
            unsafe { u32api::PostMessageW(target as Hwnd, WM_MEASURE, 0, 0) };
        });
    }
    let mut state = State {
        hwnd,
        session,
        renderer,
        wake,
        focused: false,
        blink_on: true,
        blink_timer: false,
        sync_timer: false,
        force_paint: false,
        drawn_cursor: None,
        relayout: false,
        high_surrogate: None,
    };
    let mut client = Rect::default();
    // SAFETY: valid window handle and a live RECT.
    unsafe { u32api::GetClientRect(hwnd, &mut client) };
    state.on_size(client.width(), client.height());
    STATE.with(|cell| *cell.borrow_mut() = Some(state));

    // SAFETY: valid window handle. SetFocus makes the cursor solid even when no window
    // manager activates the window.
    unsafe {
        u32api::ShowWindow(hwnd, u32api::SW_SHOW);
        u32api::SetFocus(hwnd);
    }
    message_loop();
    // Drops the session: the child is killed and the pseudo console closed.
    STATE.with(|cell| cell.borrow_mut().take());
    Ok(())
}

fn message_loop() {
    // SAFETY: all-zero is a valid MSG (null handle, zero integers).
    let mut msg: u32api::Msg = unsafe { std::mem::zeroed() };
    loop {
        // SAFETY: `msg` is a live MSG; GetMessageW blocks until a message arrives (no polling)
        // and returns 0 on WM_QUIT, -1 on error.
        let r = unsafe { u32api::GetMessageW(&mut msg, null_mut(), 0, 0) };
        if r <= 0 {
            break;
        }
        // SAFETY: `msg` was filled in by GetMessageW.
        unsafe {
            u32api::TranslateMessage(&msg);
            u32api::DispatchMessageW(&msg);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vk_mapping() {
        assert_eq!(map_vk(u32api::VK_RETURN), Some(Key::Enter));
        assert_eq!(map_vk(u32api::VK_LEFT), Some(Key::Left));
        assert_eq!(map_vk(0x70), Some(Key::F(1)));
        assert_eq!(map_vk(0x7B), Some(Key::F(12)));
        assert_eq!(map_vk(b'A' as u32), None);
    }

    #[test]
    fn cursor_sequences_follow_config() {
        let mut c = Config::default();
        assert_eq!(default_cursor_sequence(&c), "\x1b[1 q");
        c.cursor.blink = false;
        assert_eq!(default_cursor_sequence(&c), "\x1b[2 q");
        c.cursor.style = crate::core::config::CursorStyle::Bar;
        assert_eq!(default_cursor_sequence(&c), "\x1b[6 q");
    }
}
