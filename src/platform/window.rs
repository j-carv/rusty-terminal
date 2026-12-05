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
//! # Keyboard
//!
//! Key messages are decided in the message loop, *before* `TranslateMessage`
//! ([`route_key`], using the pure rules of `keyboard.rs`). A key that is special, bound to an
//! action or an Alt chord is consumed there: its bytes go straight to the PTY and no `WM_CHAR`
//! ever exists for it. A text key is translated and its `WM_CHAR` is the only thing sent, so
//! dead keys, AltGr and Caps Lock behave as the layout says and nothing is sent twice.
//! `Alt+F4`, `Alt+Space` and the IME keys are translated and dispatched for the system.
//! Typing scrolls the view back to the live screen and hides the mouse pointer until it moves
//! (`WM_SETCURSOR` keeps it hidden over the client area). IME text comes from
//! `WM_IME_COMPOSITION` only (see `ime.rs`). When the program turned on DECSET `?9001` the
//! loop instead translates the key-down itself, takes the character messages it produced out of
//! the queue and reports the key as an event (`report_key`, `docs/KEYS.md`).
//!
//! # Mouse
//!
//! Buttons, motion and the wheel are handled in `window/pointer.rs`: reported to the program
//! when it tracks the mouse (Shift forces local handling), otherwise used here (selection,
//! wheel scrolls the viewport; see that file's docs). Copy, paste, the smart `Ctrl+C`/`Ctrl+V`
//! and OSC 52 are in `window/clip.rs`. The selection lives in absolute coordinates; the grid
//! does not know it, so `State::pending_rows` adds the rows whose highlight differs from what
//! was drawn to the dirty ones, and typing, output that changes selected text and resizes clear
//! it (`Selection::validate`).
//!
//! # Latency
//!
//! Keys are written to the PTY from the message loop as soon as they are decided, and program
//! output is painted by a synchronous `UpdateWindow` right after it is fed (`WM_PAINT` has
//! low priority and would starve under a steady flow). With `RTERM_LATENCY_LOG=1` the time
//! from `WM_KEYDOWN` to the end of the blit that shows its echo is logged (`latency.rs`).
//!
//! # Timers
//!
//! Nothing polls. A timer exists only (a) while the window has focus and the cursor is
//! visible and blinking (`TIMER_BLINK`, killed on `WM_KILLFOCUS` or when the cursor is hidden),
//! (b) as a one-shot 150 ms safety net while synchronized output (`?2026`) holds painting
//! back (`TIMER_SYNC`), (c) every 50 ms while a selection is dragged above or below the rows
//! (`TIMER_SCROLL`, see `pointer.rs`) and (d) a one-shot 16 ms timer per slice of scrollback
//! reflow that a resize left pending (`TIMER_REFLOW`; none when nothing is pending). In debug
//! builds every `SetTimer`/`KillTimer` is logged to stderr.
//!
//! # Re-entrancy
//!
//! The state lives in a thread-local `RefCell`. Win32 calls that can synchronously send
//! messages back to the window procedure (`UpdateWindow`, `SetWindowPos`, `DestroyWindow`) are
//! made only after the borrow is released, via [`Outcome`]; a message that arrives while the
//! state is borrowed goes to `DefWindowProcW`.

mod clip;
mod frame;
mod fs_api;
mod idmap;
mod links;
mod modal;
mod mods;
mod mods_api;
mod panes;
mod pointer;
mod popup;
mod quake;
mod reload;
mod scrollbar;
mod search;
mod shellint;
mod status;
mod suggest;
mod tabs;
mod toast;

use crate::core::config::{Action, Config, RightClick};
use crate::core::grid::Grid;
use crate::core::input::win32_input;
use crate::core::input::{self, Button, InputModes};
use crate::core::layout::{self, Dir, Tabs};
use crate::core::selection::Selection;
use crate::platform::ime::{self, Ime};
use crate::platform::keyboard::{
    self, KeyEvent, KeyFlags, KeyResult, PressedUnits, Utf16Assembler, VkClass, Win32Route,
};
use crate::platform::keylayout::{current_mods, key_state, SystemLayout};
use crate::platform::latency::{self, Latency};
use crate::platform::perf;
use crate::platform::render::{row_selection, screen_dpi, CursorView, Renderer, Surface};
use crate::platform::session::Session;
use crate::platform::shell;
use crate::platform::watch::Watcher;
use crate::sys::dwmapi::Dwm;
use crate::sys::kernel32;
use crate::sys::user32::{self as u32api, DpiApi, Hwnd, Lparam, Lresult, Point, Rect, Wparam};
use crate::sys::{self, last_error, to_wide};
use idmap::IdMap;
use std::cell::RefCell;
use std::io::{self, Write};
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::TryRecvError;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Posted by the PTY notifier of a tab: output (or the end of its child) is waiting. The
/// `wparam` is the tab's id.
const WM_PTY: u32 = u32api::WM_APP + 1;
/// Posted once by the RAM-measuring helper thread.
const WM_MEASURE: u32 = u32api::WM_APP + 2;
/// Posted by the config watcher: the config directory changed.
const WM_CONFIG: u32 = u32api::WM_APP + 3;
/// Posted by the first paint: the work that is not needed for the first frame (the icons, the
/// config watcher).
const WM_DEFERRED: u32 = u32api::WM_APP + 5;
/// Posted when an entry of a context menu is picked; the `wparam` is its id (`popup.rs`).
const WM_MENU_ACTION: u32 = u32api::WM_APP + 7;
/// Posted by the thread that reads the clipboard: the paste asks first (`wparam` = pane id).
const WM_PASTE_ASK: u32 = u32api::WM_APP + 8;
/// The mods folder changed (posted by the watch thread of `mods.rs`).
const WM_MODS: u32 = u32api::WM_APP + 6;
const TIMER_BLINK: usize = 1;
const TIMER_SYNC: usize = 2;
/// Scrolls the view while a selection is dragged above or below the window.
const TIMER_SCROLL: usize = 3;
/// One-shot timer that rewraps the old scrollback after a resize, a slice at a time.
const TIMER_REFLOW: usize = 4;
/// One-shot timer that hides the scrollbar a while after the last scroll.
const TIMER_SCROLLBAR: usize = 5;
/// One-shot timer that counts the matches of an open search box (see `search.rs`).
const TIMER_SEARCH: usize = 6;
/// One-shot timer that paints the rows a steady flow of output left waiting (`hold_paint`).
const TIMER_FRAME: usize = 7;
/// One-shot wake-up of the settings modal (its app asked for a frame; see `modal.rs`).
const TIMER_MODAL: usize = 8;
/// One-shot: the settings modal applies its newest change on the next frame (`modal.rs`).
const TIMER_MODAL_APPLY: usize = 9;
/// One-shot: the settings modal writes the config file once its changes pause (`modal.rs`).
const TIMER_MODAL_SAVE: usize = 10;
/// One-shot: the next timer a mod asked for is due (`mods.rs`). It exists only while a mod has
/// a timer, and with the window not in front only for timers the mod marked `background`.
const TIMER_MODS: usize = 11;
/// One-shot: the toast of `rusty.notify` goes (`toast.rs`). It exists only while the toast is
/// on screen, for 3 to 8 seconds.
const TIMER_TOAST: usize = 12;
const REFLOW_MS: u32 = 16;
/// Scrollback rows rewrapped per `TIMER_REFLOW` tick.
const REFLOW_ROWS: usize = 4096;
const BLINK_MS: u32 = 530;
/// Font size change of the zoom actions, in points.
const FONT_STEP_PT: f32 = 1.0;
/// Longest a synchronized-output frame may hold painting back.
const SYNC_TIMEOUT_MS: u32 = 150;
/// Bytes fed to the terminal per `WM_PTY` before painting and yielding to other messages (the
/// time limit below normally comes first).
const FEED_BUDGET: usize = 1024 * 1024;
/// Longest one `WM_PTY` parses before it lets the other messages in (input first, see
/// `message_loop`) and asks for another turn.
const FEED_SLICE: Duration = Duration::from_millis(8);
/// Output that is not a few typed characters is painted at most this often while more of it is
/// waiting; the rows stay invalid and the next frame (or `WM_PAINT`, once the output stops)
/// shows them. A paint that took longer than a quarter of this stretches it (`frame_interval`).
const FRAME_MIN: Duration = Duration::from_millis(16);
/// Small output within this long of something the user sent to the program (a key, a mouse
/// report, a paste) is painted at once: its latency is what typing feels like.
const INTERACTIVE: Duration = Duration::from_millis(150);
/// Only small output counts as the echo of the user's input (a flood is not one).
const INTERACTIVE_BYTES: usize = 4 * 1024;
/// Output is "streaming" after this many `WM_PTY` turns in a row, each less than `STREAM_GAP`
/// after the one before (the start-up burst of the console host is shorter than that).
const STREAM_RUN: u32 = 8;
const STREAM_GAP: Duration = Duration::from_millis(30);
const VK_ESCAPE: u32 = 0x1B;
const CLASS_NAME: &str = "rtermWindow";
const DEFAULT_TITLE: &str = "rterm";
const IDC_ARROW: usize = 32512;
const IDC_HAND: usize = 32649;
const IDC_SIZEWE: usize = 32644;
const IDC_SIZENS: usize = 32645;

/// What to run in the window.
pub struct Options {
    /// `--cmd`: command line of the first tab, as written. `None` starts the default shell
    /// the way `[shell]` says (detection, Unix commands, start-up scripts).
    pub cmd: Option<String>,
    /// `--tab`: command lines of more tabs, opened in the background after the first.
    pub tabs: Vec<String>,
    /// `--measure-ram`: after this many milliseconds print the memory counters and close.
    pub measure_ms: Option<u64>,
    /// The config file in use (`--config`, else the default file): watched for changes and
    /// passed on to new windows when it exists.
    pub config_path: Option<PathBuf>,
    /// The text of the config file as applied at start (`None` when there is no valid file).
    pub config_text: Option<String>,
    /// `--cwd`: directory the shell starts in.
    pub cwd: Option<PathBuf>,
    /// `--size`: initial window size in cells (columns, rows), over the config's.
    pub size: Option<(u32, u32)>,
    /// `--split`: per tab (the first tab's list first), the command lines that split its newest
    /// pane (`true` puts the new pane on the right, `false` below).
    pub splits: Vec<Vec<(bool, String)>>,
}

/// Work to do after the state borrow ends, plus the window procedure's answer.
#[derive(Default)]
struct Outcome {
    /// `Some` = return this; `None` = pass the message to `DefWindowProcW`.
    result: Option<Lresult>,
    /// Show the system menu at this screen position (modal, so it runs after the borrow).
    menu: Option<(i32, i32)>,
    /// Show a context menu (modal too; see `popup.rs`).
    popup: Option<popup::Popup>,
    /// The quake key was pressed: hide the window or bring it down to this place (`quake.rs`).
    quake: Option<crate::core::config::Quake>,
    /// Paint synchronously now (`UpdateWindow`).
    update: bool,
    /// Destroy the window (child exited, measurement done).
    close: bool,
    /// Move/size the window to this rectangle (`WM_DPICHANGED`).
    reposition: Option<Rect>,
    /// With `result: None`: the `lparam` to give `DefWindowProcW` instead of the original.
    forward_lparam: Option<Lparam>,
}

impl Outcome {
    fn handled() -> Outcome {
        Outcome {
            result: Some(0),
            ..Outcome::default()
        }
    }
}

/// What the message loop does with a key message.
enum KeyRoute {
    /// Handled (bytes sent, action run or dropped): neither translated nor dispatched.
    Consumed(Outcome),
    /// Translate and dispatch: text keys, and the keys that belong to the system.
    Translate,
    /// Mode `?9001`: report this key event. The loop translates the message itself to learn
    /// the character, then calls `State::send_key_event` (see [`key_event_route`]).
    KeyEvent {
        event: win32_input::KeyEvent,
        /// A real key press: typing (clears the selection, returns to the live screen). A
        /// release or a modifier is not.
        typing: bool,
    },
}

struct State {
    hwnd: Hwnd,
    config: Config,
    /// Order, active tab and fallback titles of the tabs (see `tabs.rs`).
    tabs: Tabs,
    /// The panes whose data is not in the fields below (other tabs, unfocused panes), by id.
    parked: IdMap<tabs::Parked>,
    /// What the strip shows about each tab (activity, bell), by tab id.
    info: IdMap<tabs::TabInfo>,
    /// Id of the pane whose data is in the fields below: the focused pane of the active tab,
    /// except while `panes.rs` has another visible pane swapped in for a moment.
    cur: u32,
    /// The panes of the active tab and where they are, in client pixels.
    pane_rects: Vec<(u32, layout::Rect)>,
    /// The dividers and the focus ring must be painted again.
    panes_dirty: bool,
    /// A divider is being dragged.
    divider_drag: Option<panes::DividerDrag>,
    /// The divider under the pointer (or being dragged), drawn lighter.
    divider_hot: Option<layout::DividerHandle>,
    /// The horizontal and the vertical resize cursors (shared system cursors).
    size_we: u32api::Hcursor,
    size_ns: u32api::Hcursor,
    // The focused pane's data (every other pane keeps its own in `parked`):
    session: Session,
    renderer: Renderer,
    wake: Arc<AtomicBool>,
    focused: bool,
    /// Blink phase: false only during the "off" half of a blinking cursor.
    blink_on: bool,
    blink_timer: bool,
    sync_timer: bool,
    /// `TIMER_REFLOW` is armed (old scrollback rows still wait for their new layout).
    reflow_timer: bool,
    /// `TIMER_SEARCH` is armed (a search count is unfinished or stale).
    search_timer: bool,
    /// The sync-output timeout fired: the next paint ignores mode 2026.
    force_paint: bool,
    /// The cursor as drawn in the back buffer.
    drawn_cursor: Option<CursorView>,
    /// The cell metrics changed (DPI): the next `WM_SIZE` must redraw everything.
    relayout: bool,
    /// Joins the two `WM_CHAR` messages of a surrogate pair.
    chars: Utf16Assembler,
    /// The character of the last press of each key, for the key-up events of mode `?9001`.
    pressed: PressedUnits,
    /// The last text key was an Alt-context one (AltGr): its `WM_SYSCHAR` is text, not a
    /// system command such as the `Alt+Space` window menu.
    sys_char_is_text: bool,
    ime: Ime,
    /// `RTERM_LATENCY_LOG=1`: the key-to-pixel measurement.
    latency: Option<Latency>,
    /// `RTERM_INPUT_LOG=1`: every user input write to the PTY is logged (hex) to stderr, so
    /// tests can check the exact bytes without depending on what the console host does with
    /// them (`scripts/demo/keyecho.sh`).
    input_log: bool,
    /// The pointer is hidden because the user typed; where it was (screen coordinates), so a
    /// real movement can be told from the spurious `WM_MOUSEMOVE` the system sends.
    pointer_hidden_at: Option<Point>,
    /// The standard arrow, shown again when the pointer comes back.
    arrow: u32api::Hcursor,
    /// Buttons, capture and wheel state (see `pointer.rs`).
    mouse: pointer::MouseState,
    /// What the smart Ctrl+C / Ctrl+V keys remember (see `clip.rs`).
    clip: clip::ClipState,
    /// The text selection (absolute coordinates, so it survives scrolling).
    selection: Selection,
    /// The search box of the focused pane (see `search.rs`).
    search: search::SearchState,
    /// The command suggestions of the pane in the fields (see `suggest.rs`).
    suggest: suggest::Suggest,
    /// The line of the toast on screen (see `toast.rs`).
    toast: Option<String>,
    /// The commands the suggestions come from, for every pane.
    known: suggest::Known,
    /// Per viewport row, the highlighted columns as last drawn into the back buffer.
    drawn_sel: Vec<Option<(usize, usize)>>,
    /// The custom frame: strip hover and press state, maximized flag (see `frame.rs`).
    chrome: frame::ChromeState,
    /// The overlay scrollbar (see `scrollbar.rs`).
    sb: scrollbar::ScrollbarState,
    /// The taskbar button is flashing for an alert (see `shellint.rs`).
    flashing: bool,
    /// `RTERM_FEED=1`: `WM_COPYDATA` may feed output to a pane (see `shellint.rs`).
    feed_ok: bool,
    /// `RTERM_OPEN_LOG=1`: a clicked link is logged instead of opened (see `links.rs`).
    open_log: bool,
    /// The pointer over a link (the shared system hand).
    hand: u32api::Hcursor,
    /// The hovered link of the focused pane (see `links.rs`).
    links: links::LinkState,
    /// The context menu being shown, or the last one shown (see `popup.rs`).
    menu: popup::Shown,
    /// The extra entries the command palette last offered (`Command::Launch` picks one).
    launchers: Vec<crate::platform::shell::Entry>,
    /// The window wears a tab's own colours, or did (see `tabs.rs::apply_tab_theme`).
    tab_themed: bool,
    /// The config file in use, for the same and for the live reload.
    config_path: Option<PathBuf>,
    /// The text of the config file as last applied (the watcher wakes for any file).
    config_text: Option<String>,
    /// Watches the config directory (started after the first frame); dropped with the state.
    watcher: Option<Watcher>,
    /// The first paint has posted `WM_DEFERRED`.
    deferred_posted: bool,
    /// When the last paint ended, and how long it took.
    last_paint: Instant,
    paint_cost: Duration,
    /// The title last given to the window (`apply_window_title`).
    shown_title: RefCell<String>,
    /// `request_paint` leaves the rows invalid-but-unpainted: output is arriving faster than
    /// frames are worth, and `TIMER_FRAME` paints them when the frame interval is over.
    hold_paint: bool,
    /// `TIMER_FRAME` is armed.
    frame_timer: bool,
    /// When the user last sent something to the program, and the length of the run of `WM_PTY`
    /// turns that came close on each other's heels (and when the last one was).
    last_input: Instant,
    stream_run: u32,
    last_feed: Instant,
    /// A `WM_PTY` stopped at its time limit with output still waiting: the message loop lets
    /// keyboard and mouse input go first (a posted message would otherwise always win).
    feed_more: bool,
    dwm: Dwm,
    /// The enabled mods, when `[mods] enabled` names any (see `mods.rs`); `None` otherwise.
    mods: Option<Box<mods::ModsState>>,
    /// The settings modal, while it is open (see `modal.rs`).
    modal: Option<Box<modal::ModalState>>,
    /// `rusty_ui.dll`, once loaded for a modal (kept until the window closes).
    ui_module: Option<std::rc::Rc<crate::platform::ui::loader::Module>>,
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
            win32_input: m.win32_input,
            kitty_flags: self.session.term.grid.kitty_flags(),
            ..InputModes::default()
        }
    }

    fn send(&mut self, bytes: &[u8]) {
        if !bytes.is_empty() {
            self.last_input = Instant::now();
            // A write error means the child is gone; the exit notification closes the window.
            let _ = self.session.pty.write_input(bytes);
        }
    }

    /// Sends what the user typed: the view returns to the live screen first.
    fn send_user_input(&mut self, bytes: &[u8]) {
        self.hide_pointer();
        self.session.term.grid.input_begins();
        // Typing replaces the selection, as in Windows Terminal.
        self.selection.clear();
        let grid = &mut self.session.term.grid;
        if grid.display_offset() > 0 {
            grid.scroll_to_bottom();
        }
        self.send_logged(bytes);
    }

    /// Sends user input without the side effects of typing (see `send_user_input`).
    fn send_logged(&mut self, bytes: &[u8]) {
        if self.input_log {
            let hex: Vec<String> = bytes.iter().map(|b| format!("{b:02X}")).collect();
            eprintln!("rterm: input {}", hex.join(" "));
        }
        self.send(bytes);
    }

    /// Sends text that is not a key (`WM_CHAR` without a key message, an IME result): as UTF-8,
    /// or in mode `?9001` as key events without a key.
    fn send_text(&mut self, text: &str) {
        if self.input_modes().win32_input {
            let units: Vec<u16> = text.encode_utf16().collect();
            let mut bytes = Vec::new();
            win32_input::encode_text(&units, &mut bytes);
            self.send_user_input(&bytes);
        } else {
            self.send_user_input(text.as_bytes());
        }
    }

    /// Mode `?9001`: sends a key event with the character the key produced. `chars` are the
    /// text messages of the press (none for a release or a key without text, a dead key
    /// included); the first goes into the event, any other as a pair of events without a key.
    fn send_key_event(
        &mut self,
        mut event: win32_input::KeyEvent,
        chars: &[u16],
        typing: bool,
    ) -> Outcome {
        if event.down {
            event.unit = chars.first().copied().unwrap_or(event.unit);
            self.pressed.pressed(event.vk, event.unit);
        } else {
            let pressed = self.pressed.released(event.vk);
            event.unit = if event.unit == 0 { pressed } else { event.unit };
        }
        let mut bytes = Vec::new();
        event.encode(&mut bytes);
        if let Some(rest) = chars.get(1..) {
            win32_input::encode_text(rest, &mut bytes);
        }
        if typing {
            self.send_user_input(&bytes);
            self.typed()
        } else {
            self.send_logged(&bytes);
            Outcome::handled()
        }
    }

    fn handle(&mut self, msg: u32, wparam: Wparam, lparam: Lparam) -> Outcome {
        if self.mods.is_none() {
            return self.handle_message(msg, wparam, lparam);
        }
        // Mods hear about a selection that started or ended with this message.
        let selected = self.selection.is_active();
        let outcome = self.handle_message(msg, wparam, lparam);
        self.mods_selection(selected);
        outcome
    }

    fn handle_message(&mut self, msg: u32, wparam: Wparam, lparam: Lparam) -> Outcome {
        perf::trace_message(msg);
        match msg {
            WM_PTY => self.on_pty_message(wparam as u32),
            WM_MODS => self.on_mods_changed(),
            WM_MENU_ACTION => self.run_menu_entry(wparam),
            WM_PASTE_ASK => self.on_paste_ask(wparam as u32),
            u32api::WM_HOTKEY => Outcome {
                quake: Some(self.config.window.quake()),
                ..Outcome::handled()
            },
            u32api::WM_MEASUREITEM => self.measure_menu_entry(lparam),
            u32api::WM_DRAWITEM => self.draw_menu_entry(lparam),
            WM_MEASURE => self.on_measure(),
            WM_DEFERRED => self.on_deferred(),
            WM_CONFIG => self.on_config_changed(),
            // Closing with changes pending: they are applied and written before the window goes.
            u32api::WM_CLOSE => {
                self.modal_flush();
                Outcome::default()
            }
            u32api::WM_PAINT => {
                self.on_paint();
                Outcome::handled()
            }
            u32api::WM_NCHITTEST => self.on_nc_hit_test(lparam),
            u32api::WM_GETMINMAXINFO => self.on_get_min_max(lparam),
            u32api::WM_NCMOUSEMOVE => self.on_nc_mouse_move(wparam),
            u32api::WM_NCMOUSELEAVE => self.on_nc_mouse_leave(),
            u32api::WM_MOUSELEAVE => self.on_mouse_leave(),
            u32api::WM_NCLBUTTONDOWN
            | u32api::WM_NCLBUTTONUP
            | u32api::WM_NCLBUTTONDBLCLK
            | u32api::WM_NCRBUTTONUP => self.on_nc_button(msg, wparam, lparam),
            u32api::WM_SIZE if wparam != u32api::SIZE_MINIMIZED => {
                let maximized = wparam == u32api::SIZE_MAXIMIZED;
                if maximized != self.chrome.maximized {
                    self.chrome.maximized = maximized;
                    self.chrome.strip_dirty = true;
                }
                let w = (lparam & 0xFFFF) as i32;
                let h = ((lparam >> 16) & 0xFFFF) as i32;
                self.on_size(w, h);
                Outcome::handled()
            }
            u32api::WM_DPICHANGED => self.on_dpi_changed(wparam, lparam),
            u32api::WM_TIMER => self.on_timer(wparam),
            u32api::WM_SETFOCUS => self.on_focus(true),
            u32api::WM_KILLFOCUS => self.on_focus(false),
            u32api::WM_CHAR => self.on_char(wparam as u16),
            // A dead key only arms the layout's composition; the composed character arrives
            // as a `WM_CHAR`. The system versions (Alt held) are ours only after a text key.
            u32api::WM_DEADCHAR => Outcome::handled(),
            u32api::WM_SYSCHAR if self.sys_char_is_text => self.on_char(wparam as u16),
            u32api::WM_SYSDEADCHAR if self.sys_char_is_text => Outcome::handled(),
            u32api::WM_SETCURSOR => self.on_set_cursor(lparam),
            u32api::WM_MOUSEMOVE => self.on_pointer_move(wparam, lparam),
            u32api::WM_LBUTTONDOWN => self.on_button(Button::Left, true, wparam, lparam),
            u32api::WM_LBUTTONUP => self.on_button(Button::Left, false, wparam, lparam),
            u32api::WM_MBUTTONDOWN => self.on_button(Button::Middle, true, wparam, lparam),
            u32api::WM_MBUTTONUP => self.on_button(Button::Middle, false, wparam, lparam),
            u32api::WM_RBUTTONDOWN => self.on_button(Button::Right, true, wparam, lparam),
            u32api::WM_RBUTTONUP => self.on_button(Button::Right, false, wparam, lparam),
            u32api::WM_MOUSEWHEEL => self.on_wheel(wparam, lparam, false),
            u32api::WM_MOUSEHWHEEL => self.on_wheel(wparam, lparam, true),
            u32api::WM_COPYDATA => self.on_copy_data(lparam),
            u32api::WM_CAPTURECHANGED => self.on_capture_lost(),
            u32api::WM_CANCELMODE => self.on_cancel_mode(),
            u32api::WM_IME_STARTCOMPOSITION => {
                self.ime.start();
                self.place_ime();
                Outcome::default()
            }
            u32api::WM_IME_COMPOSITION => self.on_ime_composition(lparam),
            u32api::WM_IME_ENDCOMPOSITION => {
                self.ime.end();
                Outcome::default()
            }
            // The result string is taken from WM_IME_COMPOSITION; see `ime.rs`.
            u32api::WM_IME_CHAR if self.ime.reads_results() => Outcome::handled(),
            _ => Outcome::default(),
        }
    }

    // ----- PTY output -----

    fn on_pty(&mut self) -> Outcome {
        // Cleared first: a chunk arriving from now on posts a new message.
        self.wake.store(false, Ordering::Release);
        let begin = perf::pty_begin();
        let started = Instant::now();
        let slice = perf::feed_slice().unwrap_or(FEED_SLICE);
        let mut fed = 0;
        let mut ended = false;
        let mut more = false;
        loop {
            match self.session.pty.output().try_recv() {
                Ok(chunk) => {
                    fed += chunk.len();
                    // Reply write errors mean the child is gone; see `send`.
                    let _ = self.session.feed(&chunk);
                    if fed >= FEED_BUDGET || started.elapsed() >= slice {
                        more = true;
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
        self.feed_more = more;
        if more {
            self.repost();
        }
        if let (Some(latency), true) = (&mut self.latency, fed > 0) {
            latency.output();
        }
        perf::pty_fed(begin, fed);
        // A steady flow is painted every `frame_interval`, not after every chunk: the rows
        // stay dirty in the grid and one paint, by the frame timer, shows them all at once.
        self.stream_run = stream_run(self.stream_run, started.duration_since(self.last_feed));
        self.last_feed = started;
        let interactive = fed <= INTERACTIVE_BYTES && self.last_input.elapsed() < INTERACTIVE;
        self.hold_paint = hold_frame(
            self.stream_run,
            interactive,
            self.last_paint.elapsed(),
            self.frame_interval(),
        );
        let update = self.after_output();
        self.hold_paint = false;
        self.deliver_alerts(self.cur);
        let exited = ended || self.session.pty.wait_exit(Duration::ZERO);
        if exited {
            return self.active_child_exited();
        }
        Outcome {
            result: Some(0),
            update,
            ..Outcome::default()
        }
    }

    /// The least time between two paints while output keeps coming.
    fn frame_interval(&self) -> Duration {
        FRAME_MIN.max(self.paint_cost * 4)
    }

    /// Asks for another `WM_PTY` without waiting for the reader (budget exhausted).
    fn repost(&self) {
        if !self.wake.swap(true, Ordering::AcqRel) {
            // SAFETY: plain call; posting to our own window.
            unsafe { u32api::PostMessageW(self.hwnd, WM_PTY, self.cur as usize, 0) };
        }
    }

    /// Reacts to terminal state changes; true when a synchronous paint should follow.
    fn after_output(&mut self) -> bool {
        self.refresh_selection();
        self.search_on_output();
        self.handle_clipboard_requests();
        let mut title_changed = false;
        let grid = &mut self.session.term.grid;
        if grid.title_changed {
            grid.title_changed = false;
            title_changed = true;
        }
        if title_changed {
            self.mods_title(self.cur);
        }
        let reverse = self.session.term.grid.modes.reverse_video;
        if title_changed {
            // Some programs (and the Wine console host) set the same title again and again:
            // only a different one costs a repaint of the strip.
            let before = self.shown_title.borrow().clone();
            self.apply_window_title();
            title_changed = *self.shown_title.borrow() != before;
        }
        let grid = &mut self.session.term.grid;
        if self.renderer.set_reverse(reverse) {
            grid.mark_all_dirty();
        }
        // Output restarts the blink cycle with the cursor visible.
        self.blink_on = true;
        self.mark_cursor_rows();
        self.update_blink_timer();
        self.place_ime();
        if title_changed {
            self.invalidate_strip();
        }
        self.request_paint() || title_changed
    }

    // ----- cursor and timers -----

    fn cursor_view(&self) -> Option<CursorView> {
        let grid = &self.session.term.grid;
        // The cursor belongs to the live screen: scrolled back, it is out of the picture.
        if !grid.modes.cursor_visible || grid.display_offset() > 0 {
            return None;
        }
        // Only the focused pane of a focused window has a solid, blinking cursor.
        let focused = self.focused && self.cur == self.active_id();
        if focused && grid.modes.cursor_blink && !self.blink_on {
            return None;
        }
        let c = grid.cursor();
        Some(CursorView {
            row: c.row,
            col: c.col,
            shape: grid.modes.cursor_shape,
            focused,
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
            TIMER_FRAME => {
                kill_timer(self.hwnd, TIMER_FRAME);
                self.frame_timer = false;
                Outcome {
                    update: self.invalidate_dirty(),
                    ..Outcome::handled()
                }
            }
            TIMER_SCROLL => self.on_autoscroll(),
            TIMER_REFLOW => self.on_reflow_timer(),
            TIMER_SEARCH => self.on_search_timer(),
            TIMER_MODAL => self.on_modal_timer(),
            TIMER_MODAL_APPLY => self.on_modal_apply_timer(),
            TIMER_MODAL_SAVE => self.on_modal_save_timer(),
            TIMER_SCROLLBAR => self.on_scrollbar_timer(),
            TIMER_MODS => self.on_mods_timer(),
            TIMER_TOAST => self.on_toast_timer(),
            TIMER_SYNC => {
                kill_timer(self.hwnd, TIMER_SYNC);
                self.sync_timer = false;
                self.force_paint = true;
                Outcome {
                    update: self.invalidate_all_panes(),
                    ..Outcome::handled()
                }
            }
            _ => Outcome::default(),
        }
    }

    fn on_focus(&mut self, focused: bool) -> Outcome {
        self.focused = focused;
        if focused {
            self.stop_flash();
        }
        self.search_invalidate_box();
        self.invalidate_strip();
        if !focused {
            self.show_pointer();
            self.links_leave();
            self.mods_flush();
        }
        self.mods_arm_timer();
        self.blink_on = true;
        self.mark_cursor_rows();
        self.update_blink_timer();
        let mut bytes = Vec::new();
        input::encode_focus(focused, &self.input_modes(), &mut bytes);
        self.send(&bytes);
        self.invalidate_dirty();
        Outcome {
            update: true,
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
        if self.hold_paint {
            self.arm_frame_timer();
            return false;
        }
        self.invalidate_dirty()
    }

    /// Arms the one-shot timer that ends the wait for the next frame.
    fn arm_frame_timer(&mut self) {
        if !self.frame_timer {
            let left = self
                .frame_interval()
                .saturating_sub(self.last_paint.elapsed());
            set_timer(self.hwnd, TIMER_FRAME, left.as_millis().max(1) as u32);
            self.frame_timer = true;
        }
    }

    /// Clears the selection when output or a resize invalidated it.
    fn refresh_selection(&mut self) {
        if self.selection.is_active() {
            self.selection.validate(&self.session.term.grid);
        }
    }

    /// Viewport rows that need a repaint: the dirty ones, plus the ones whose selection
    /// highlight differs from what is drawn (the grid knows nothing of the selection).
    fn pending_rows(&self) -> Vec<usize> {
        let grid = &self.session.term.grid;
        // A new, moved or hidden scrollbar may have covered cells: redraw them all.
        if self.scrollbar_changed() {
            return (0..grid.rows()).collect();
        }
        (0..grid.rows())
            .filter(|&r| {
                let drawn = self.drawn_sel.get(r).copied().flatten();
                grid.is_dirty(r)
                    || row_selection(grid, &self.selection, r) != drawn
                    || self.search_row_changed(r)
                    || self.links.row_changed(r)
            })
            .collect()
    }

    /// `InvalidateRect` for each run of consecutive dirty rows. True if there were any.
    fn invalidate_dirty(&mut self) -> bool {
        self.suggest_refresh();
        self.links_refresh();
        self.note_scroll();
        self.search_refresh_rows();
        let mut run: Option<(usize, usize)> = None;
        let mut any = false;
        for row in self.pending_rows() {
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
        let painting = Instant::now();
        // SAFETY: valid window handle and a live PAINTSTRUCT; paired with EndPaint below.
        let hdc = unsafe { u32api::BeginPaint(self.hwnd, &mut ps) };
        let begin = perf::pty_begin();
        perf::mark("paint_begin");
        self.render_dirty();
        perf::mark("paint_rendered");
        self.renderer.blit(hdc, &ps.paint);
        perf::painted(begin);
        self.last_paint = Instant::now();
        self.paint_cost = self.last_paint - painting;
        if !self.deferred_posted {
            self.deferred_posted = true;
            // SAFETY: plain call; posting to our own window.
            unsafe { u32api::PostMessageW(self.hwnd, WM_DEFERRED, 0, 0) };
        }
        if let Some(micros) = self
            .latency
            .as_mut()
            .and_then(|l| l.painted(latency::now()))
        {
            eprintln!("{}", latency::line(micros));
        }
        // SAFETY: matches the BeginPaint above.
        unsafe { u32api::EndPaint(self.hwnd, &ps) };
    }

    /// Redraws what changed into the back buffer: the strip, the dividers and the dirty rows of
    /// every visible pane.
    fn render_dirty(&mut self) {
        let status = self.chrome.status_dirty || self.chrome.strip_dirty;
        if self.chrome.strip_dirty {
            self.paint_strip();
        }
        if status {
            self.status_paint();
        }
        // While the settings modal is open the body is not repainted (its backdrop is kept).
        if self.modal_open() {
            self.modal_paint();
        } else {
            self.render_panes();
        }
    }

    /// Redraws the dirty rows of the pane in the fields, unless synchronized output is holding
    /// its frame back (an exposure repaint then shows the previous complete frame).
    fn render_pane(&mut self) {
        if self.session.term.grid.modes.sync_output && !self.force_paint {
            return;
        }
        let cursor = self.cursor_view();
        self.search_refresh_rows();
        let rows = self.pending_rows();
        self.scrollbar_prepare_paint();
        self.search_drawn(&rows);
        self.links.drawn_rows(&rows);
        let grid = &mut self.session.term.grid;
        self.drawn_sel.resize(grid.rows(), None);
        for &row in &rows {
            self.drawn_sel[row] = row_selection(grid, &self.selection, row);
        }
        if cfg!(debug_assertions) && self.search.open {
            eprintln!("rterm: search paint rows={}", rows.len());
        }
        let marks = &self.search.rows;
        self.renderer
            .draw_rows_marked(grid, rows, cursor, &self.selection, marks);
        grid.clear_dirty();
        self.drawn_cursor = cursor;
        self.scrollbar_paint();
        self.link_paint();
        self.suggest_paint();
        self.search_paint();
        self.toast_paint();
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
            self.chrome.strip_dirty = true;
        }
        // Every pane of every tab gets the size of its rectangle (and is drawn again when it
        // moved, or when the back buffer is new).
        self.relayout_panes(!same_size);
        self.schedule_reflow();
        self.modal_relayout();
    }

    /// Arms the reflow timer when a resize left old scrollback rows with their previous layout.
    /// With nothing pending there is no timer at all.
    fn schedule_reflow(&mut self) {
        if !self.reflow_timer && self.any_reflow_pending() {
            set_timer(self.hwnd, TIMER_REFLOW, REFLOW_MS);
            self.reflow_timer = true;
        }
    }

    /// `TIMER_REFLOW`: rewraps the next slice of old rows of every visible pane and re-arms
    /// until none are left.
    fn on_reflow_timer(&mut self) -> Outcome {
        kill_timer(self.hwnd, TIMER_REFLOW);
        self.reflow_timer = false;
        let mut more = false;
        let mut update = false;
        for id in self
            .pane_rects
            .iter()
            .map(|(id, _)| *id)
            .collect::<Vec<_>>()
        {
            let (m, u) = self
                .with_pane(id, |s| {
                    let grid = &mut s.session.term.grid;
                    let more = grid.reflow_step(REFLOW_ROWS);
                    // The rewrapped rows only show when the view is scrolled back into them.
                    if grid.display_offset() > 0 {
                        grid.mark_all_dirty();
                    }
                    s.refresh_selection();
                    s.search_on_output();
                    (more, s.invalidate_dirty())
                })
                .unwrap_or((false, false));
            more |= m;
            update |= u;
        }
        if more {
            self.schedule_reflow();
        }
        Outcome {
            update,
            ..Outcome::handled()
        }
    }

    fn on_dpi_changed(&mut self, wparam: Wparam, lparam: Lparam) -> Outcome {
        // Sent by the system with the suggested rectangle; a message posted by another process
        // may come without one, and there is nothing to apply then.
        if lparam == 0 {
            return Outcome::handled();
        }
        let dpi = (wparam & 0xFFFF) as u32;
        // SAFETY: for WM_DPICHANGED, lparam points to the suggested RECT, valid during the call
        // (checked above for null).
        let suggested = unsafe { *(lparam as *const Rect) };
        self.renderer.set_dpi(dpi);
        self.apply_icons();
        // The new cell size invalidates the back buffer contents even if its size stays.
        self.relayout = true;
        Outcome {
            reposition: Some(suggested),
            ..Outcome::handled()
        }
    }

    // ----- keyboard -----

    /// Decides a key message before it is translated; see the module docs.
    fn route_key(&mut self, msg: &u32api::Msg) -> KeyRoute {
        let ev = KeyEvent {
            vk: msg.wparam as u32,
            flags: KeyFlags::from_lparam(msg.lparam),
            sys: matches!(msg.message, u32api::WM_SYSKEYDOWN | u32api::WM_SYSKEYUP),
            mods: current_mods(),
        };
        self.sys_char_is_text = false;
        self.links_modifiers(ev.mods.ctrl, ev.mods.shift);
        // The settings modal, while it is open, has every key (see `modal.rs`).
        if self.modal_open() {
            return self.modal_key(&ev);
        }
        // A mod's key handler sees the press first, before any binding or the program does.
        if self.mods_key(&ev) {
            return KeyRoute::Consumed(Outcome::handled());
        }
        // Esc while a tab is dragged puts it back where it was.
        if ev.vk == VK_ESCAPE && self.chrome.drag.is_some() {
            if !ev.flags.released {
                self.end_tab_drag(true);
                self.set_pressed(None);
                self.release_capture();
            }
            return KeyRoute::Consumed(Outcome {
                update: true,
                ..Outcome::handled()
            });
        }
        // An open search box that has the keyboard takes the keys (see `search.rs`).
        if let Some(route) = self.search_route(&ev) {
            return route;
        }
        // The command suggestions take the keys that choose from them (see `suggest.rs`).
        if let Some(route) = self.suggest_route(&ev) {
            return route;
        }
        if let Some(outcome) = self.smart_clipboard_key(&ev) {
            return KeyRoute::Consumed(outcome);
        }
        // The Menu key opens the context menu at the text cursor.
        if ev.vk == keyboard::vk::APPS && self.config.mouse.right_click == RightClick::Menu {
            let outcome = match ev.flags.released {
                true => Outcome::handled(),
                false => self.context_menu_at(None),
            };
            return KeyRoute::Consumed(outcome);
        }
        if let (Some(latency), false) = (&mut self.latency, ev.flags.released) {
            latency.key(latency::now());
        }
        let modes = self.input_modes();
        let layout = SystemLayout;
        if modes.win32_input {
            return self.key_event_route(&ev, msg);
        }
        let mut result = keyboard::process_key(&ev, &modes, &self.config, &layout);
        if let KeyResult::Action(action) = result {
            match self.run_action(action) {
                Some(outcome) => return KeyRoute::Consumed(outcome),
                // Not available here: the key is the program's, as if it had no binding.
                None => result = keyboard::decide(&ev, &modes, &layout),
            }
        }
        match result {
            KeyResult::Default => KeyRoute::Translate,
            KeyResult::Text => {
                self.sys_char_is_text = ev.sys;
                KeyRoute::Translate
            }
            KeyResult::Send(bytes) => {
                self.send_user_input(&bytes);
                KeyRoute::Consumed(self.typed())
            }
            KeyResult::Ignore | KeyResult::Action(_) => KeyRoute::Consumed(Outcome::handled()),
        }
    }

    /// `route_key` in mode `?9001`: bindings first, the system's keys to the system, the rest
    /// as key events.
    fn key_event_route(&mut self, ev: &KeyEvent, msg: &u32api::Msg) -> KeyRoute {
        match keyboard::process_key_win32(ev, &self.config, &SystemLayout) {
            Win32Route::Action(action) => {
                if let Some(outcome) = self.run_action(action) {
                    return KeyRoute::Consumed(outcome);
                }
            }
            // The release of a bound key; unless its press was reported (the action did not run
            // and the program got the key), then the program gets the release too.
            Win32Route::Ignore if !self.pressed.is_down(ev.vk) => {
                return KeyRoute::Consumed(Outcome::handled())
            }
            Win32Route::Ignore => {}
            Win32Route::Default => return KeyRoute::Translate,
            Win32Route::Event => {}
        }
        // The message says which transition it is; bit 31 of `lParam` is not set for every
        // injected key (text packets under Wine).
        let released = matches!(msg.message, u32api::WM_KEYUP | u32api::WM_SYSKEYUP);
        let modifier = keyboard::classify(ev.vk, ev.flags.extended) == VkClass::Modifier;
        KeyRoute::KeyEvent {
            event: keyboard::win32_event(msg.wparam, msg.lparam, key_state(), released),
            typing: !released && !modifier,
        }
    }

    /// Runs a key binding. `None` when this window does not implement it (yet) or it does
    /// not apply (a scroll key on the alternate screen, where the program owns the keys).
    fn run_action(&mut self, action: Action) -> Option<Outcome> {
        let pt = self.renderer.font_size();
        match action {
            Action::FontIncrease => Some(self.set_font_size(pt + FONT_STEP_PT)),
            Action::FontDecrease => Some(self.set_font_size(pt - FONT_STEP_PT)),
            Action::FontReset => Some(self.set_font_size(self.config.font.size)),
            Action::ScrollPageUp | Action::ScrollPageDown => {
                let page = self.session.term.grid.rows().saturating_sub(1).max(1) as isize;
                let up = action == Action::ScrollPageUp;
                self.scroll_view(|grid| grid.scroll_display(if up { page } else { -page }))
            }
            Action::ScrollToTop => self.scroll_view(|grid| grid.set_display_offset(usize::MAX)),
            Action::ScrollToBottom => self.scroll_view(|grid| grid.scroll_to_bottom()),
            Action::ScrollToPrevPrompt => self.jump_prompt(false),
            Action::ScrollToNextPrompt => self.jump_prompt(true),
            Action::SelectLastOutput => Some(self.select_last_output()),
            Action::CopyLastOutput => Some(self.copy_last_output()),
            // Without a selection the key does nothing (it must not become a Ctrl+C).
            Action::Copy => {
                self.copy_selection(false);
                Some(self.refreshed())
            }
            Action::Paste => {
                self.paste();
                Some(self.refreshed())
            }
            Action::Search => Some(self.search_open()),
            Action::OpenSettings => Some(self.open_settings()),
            Action::CommandPalette => Some(self.open_commands()),
            Action::ToggleQuake => Some(Outcome {
                quake: Some(self.config.window.quake()),
                ..Outcome::handled()
            }),
            Action::SplitVertical
            | Action::SplitHorizontal
            | Action::ClosePane
            | Action::Focus(_)
            | Action::Resize(_)
            | Action::ToggleZoomPane => self.run_pane_action(action),
            Action::NewTab
            | Action::NewTabProfile(_)
            | Action::CloseTab
            | Action::NextTab
            | Action::PrevTab
            | Action::MoveTabLeft
            | Action::MoveTabRight
            | Action::SelectTab(_) => self.run_tab_action(action),
        }
    }

    fn scroll_view(&mut self, scroll: impl FnOnce(&mut Grid)) -> Option<Outcome> {
        let grid = &mut self.session.term.grid;
        if grid.is_alt_screen() {
            return None;
        }
        scroll(grid);
        Some(Outcome {
            update: self.invalidate_dirty(),
            ..Outcome::handled()
        })
    }

    /// New font size: the window keeps its pixel size, the grid (and the child) get the
    /// number of rows and columns that fit.
    fn set_font_size(&mut self, pt: f32) -> Outcome {
        if !self.renderer.set_font_size(pt) {
            return Outcome::handled();
        }
        self.relayout = true;
        let (width, height) = self.renderer.surface_size();
        self.on_size(width, height);
        Outcome {
            update: true,
            ..Outcome::handled()
        }
    }

    // ----- mouse pointer -----

    /// Hides the pointer (until it moves) while the user types.
    fn hide_pointer(&mut self) {
        if self.pointer_hidden_at.is_some() {
            return;
        }
        let mut at = Point::default();
        // SAFETY: `at` is a live POINT.
        if unsafe { u32api::GetCursorPos(&mut at) } == 0 {
            return;
        }
        self.pointer_hidden_at = Some(at);
        // SAFETY: a null cursor hides the pointer; WM_SETCURSOR keeps it hidden.
        unsafe { u32api::SetCursor(null_mut()) };
    }

    fn show_pointer(&mut self) {
        if self.pointer_hidden_at.take().is_some() {
            // SAFETY: `arrow` is the shared system arrow cursor (never destroyed).
            unsafe { u32api::SetCursor(self.arrow) };
        }
    }

    /// `WM_SETCURSOR`: over the client area a hidden pointer stays hidden, and a divider
    /// between panes shows the resize cursor.
    fn on_set_cursor(&mut self, lparam: Lparam) -> Outcome {
        let hit_test = lparam & 0xFFFF;
        if hit_test != u32api::HTCLIENT {
            return Outcome::default();
        }
        let cursor = if self.pointer_hidden_at.is_some() {
            null_mut()
        } else if let Some(cursor) = self
            .divider_cursor()
            .or_else(|| self.search_cursor())
            .or_else(|| self.link_hovered().then_some(self.hand))
        {
            cursor
        } else {
            return Outcome::default();
        };
        // SAFETY: a null cursor hides the pointer; the others are shared system cursors.
        unsafe { u32api::SetCursor(cursor) };
        Outcome {
            result: Some(1),
            ..Outcome::default()
        }
    }

    /// `WM_MOUSEMOVE`: a real movement brings the pointer back. The system also sends this
    /// message when the window under a still pointer changes, so the position is compared.
    fn on_mouse_move(&mut self) -> Outcome {
        if let Some(hidden_at) = self.pointer_hidden_at {
            let mut now = Point::default();
            // SAFETY: `now` is a live POINT.
            let moved = unsafe { u32api::GetCursorPos(&mut now) } != 0 && now != hidden_at;
            if moved {
                self.show_pointer();
            }
        }
        Outcome::default()
    }

    /// `WM_IME_COMPOSITION`: sends the finished text and lets the system keep drawing the text
    /// being composed (with the result removed from the message, so it is not typed twice).
    fn on_ime_composition(&mut self, lparam: Lparam) -> Outcome {
        if !self.ime.reads_results() {
            return Outcome::default();
        }
        let forward_lparam = Some(ime::without_result(lparam));
        let mut outcome = match self.ime.result_text(self.hwnd, lparam) {
            Some(text) if self.search.open && self.search.focus => self.search_text(&text),
            Some(text) => {
                self.send_text(&text);
                self.typed()
            }
            None => Outcome::default(),
        };
        outcome.result = None;
        outcome.forward_lparam = forward_lparam;
        outcome
    }

    /// Anchors the IME windows at the cursor cell while a composition is open.
    fn place_ime(&mut self) {
        if !self.ime.is_composing() {
            return;
        }
        if self.search.open && self.search.focus {
            if let Some((at, text_h)) = self.search_caret_point() {
                self.ime.place(self.hwnd, at, text_h);
            }
            return;
        }
        let grid = &self.session.term.grid;
        let row = grid.cursor_view_row().unwrap_or(0);
        let (x, y) = self.renderer.origin(row, grid.cursor().col);
        let (_, cell_h) = self.renderer.cell_size();
        self.ime.place(self.hwnd, Point { x, y }, cell_h);
    }

    /// A text character (`WM_CHAR`); a surrogate pair arrives as two messages.
    fn on_char(&mut self, unit: u16) -> Outcome {
        let mut text = String::new();
        self.chars.push(unit, &mut text);
        if text.is_empty() {
            return Outcome::handled();
        }
        if self.modal_open() {
            return self.modal_text(&text);
        }
        if self.search.open && self.search.focus {
            return self.search_text(&text);
        }
        self.send_text(&text);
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

    // ----- work after the first frame -----

    /// `WM_DEFERRED`: what the first frame did not need. The icons are loaded (the window class
    /// has none, so the taskbar and the strip show them a moment later), the config watcher
    /// starts, and the file is compared with what is running in case it changed meanwhile.
    fn on_deferred(&mut self) -> Outcome {
        self.apply_icons();
        perf::mark_late("icons");
        self.watcher = watch_config(self.config_path.as_deref(), self.hwnd);
        quake::register(self.hwnd, self.config.keys.chord_of(Action::ToggleQuake));
        perf::mark_late("watcher");
        let reload = self.on_config_changed();
        Outcome {
            update: true,
            ..reload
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
        // The client area is the whole window: no system caption or frame (see `frame.rs`).
        u32api::WM_NCCALCSIZE if wparam != 0 => {
            frame::nc_calc_size(hwnd, lparam);
            return 0;
        }
        // lParam -1 keeps the system from repainting a frame we do not have.
        // SAFETY: forwarding the arguments of this window procedure.
        u32api::WM_NCACTIVATE => return unsafe { u32api::DefWindowProcW(hwnd, msg, wparam, -1) },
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
    run_deferred(hwnd, &outcome);
    match outcome.result {
        Some(r) => r,
        // SAFETY: forwarding the unmodified arguments of this window procedure.
        None => unsafe {
            u32api::DefWindowProcW(hwnd, msg, wparam, outcome.forward_lparam.unwrap_or(lparam))
        },
    }
}

/// The calls an [`Outcome`] asks for. The state borrow is released by now, so they may
/// re-enter the window procedure.
fn run_deferred(hwnd: Hwnd, outcome: &Outcome) {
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
    if let Some((x, y)) = outcome.menu {
        frame::show_system_menu(hwnd, x, y);
    }
    if let Some(place) = outcome.quake {
        quake::toggle(hwnd, place);
    }
    if let Some(menu) = &outcome.popup {
        popup::show(hwnd, menu);
    }
    if outcome.close {
        // SAFETY: valid window handle.
        unsafe { u32api::DestroyWindow(hwnd) };
    }
}

// ------------------------------------------------------------------------ start-up ---

/// A standard cursor (a shared resource: it is never destroyed).
fn load_system_cursor(id: usize) -> u32api::Hcursor {
    // SAFETY: the ids used are predefined cursor resource ids.
    unsafe { u32api::LoadCursorW(null_mut(), u32api::int_resource(id)) }
}

/// The standard arrow cursor.
fn load_arrow() -> u32api::Hcursor {
    load_system_cursor(IDC_ARROW)
}

/// Registers the window class. It has no icon: loading the two sizes costs milliseconds before
/// the first frame, so `WM_DEFERRED` sets them with `WM_SETICON` right after it.
fn register_class() -> io::Result<Vec<u16>> {
    let class_name = to_wide(CLASS_NAME);
    // SAFETY: a null module name returns the handle of the running executable.
    let instance = unsafe { kernel32::GetModuleHandleW(null()) };
    let cursor = load_arrow();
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
    let mut layout = Tabs::default();
    let first_id = layout.new_tab(String::new()).value();
    let first_key = layout.active().map_or(first_id, |t| t.id());
    // The first shell starts on a thread of its own, at the size the config gives the window,
    // while this one makes the window (no `--split`: those tabs are sized from the layout).
    let early = options
        .splits
        .first()
        .is_none_or(Vec::is_empty)
        .then(|| EarlyShell::start(config, options, first_id));
    let dpi_api = DpiApi::load();
    // Refusal (older Windows) only means the system scales the window; not an error.
    dpi_api.enable_per_monitor_v2();
    perf::mark("dpi");
    let class_name = register_class()?;
    perf::mark("class");
    let hwnd = create_window(&class_name)?;
    perf::mark("window");
    if let Some(early) = &early {
        early.window_ready(hwnd);
    }

    let dpi = dpi_api.dpi_for_window(hwnd).unwrap_or_else(screen_dpi);
    let renderer = Renderer::new(config, dpi, Surface::Window);
    perf::mark("renderer");
    let (cols, rows) = options
        .size
        .unwrap_or((config.window.cols, config.window.rows));
    let (cols, rows) = (cols as usize, rows as usize);
    let (cw, ch) = renderer.client_size_for(cols, rows);
    // The system frame is gone (`WM_NCCALCSIZE`), so the window is exactly as big as its
    // client area.
    // SAFETY: valid window handle; WM_SIZE arrives before the state exists and is ignored,
    // the size is applied explicitly below.
    unsafe {
        u32api::SetWindowPos(
            hwnd,
            null_mut(),
            0,
            0,
            cw,
            ch,
            u32api::SWP_NOZORDER
                | u32api::SWP_NOACTIVATE
                | u32api::SWP_NOMOVE
                | u32api::SWP_FRAMECHANGED,
        )
    };
    perf::mark("setpos");
    let dwm = Dwm::load();
    frame::apply_dwm(&dwm, hwnd, &config.colors);
    perf::mark("dwm");

    // The first tab: `--cmd` as written, else the default shell the way `[shell]` says. Without
    // `--split` it was started by `EarlyShell` while the window was being made.
    let (first, early_pane) = match early {
        Some(early) => match early.finish() {
            Ok((spec, pane)) => (spec, Some(pane)),
            Err(e) => {
                // SAFETY: valid window handle.
                unsafe { u32api::DestroyWindow(hwnd) };
                return Err(e);
            }
        },
        None => (first_spec(config, &options.cmd, &options.cwd), None),
    };
    layout.set_title(0, first.title.clone());
    let first_launch = first.launch.clone();
    // `--split` panes: the tree is built first, so every pane starts at the size it keeps.
    let mut specs = vec![first];
    let first_splits = options.splits.first().map_or(&[][..], Vec::as_slice);
    for (right, cmd) in first_splits {
        let dir = split_dir(*right);
        layout.split_focused(dir);
        specs.push(tabs::TabSpec {
            launch: shell::Launch {
                cmdline: cmd.clone(),
                path_prefix: None,
            },
            cwd: options.cwd.clone(),
            title: String::new(),
            icon: None,
        });
    }
    let mut spawned = IdMap::new();
    let ids = layout.active().map(|t| t.pane_ids()).unwrap_or_default();
    let focus = layout.active().map_or(first_id, |t| t.focused().value());
    if let Some(pane) = early_pane {
        spawned.insert(first_id, pane);
    } else {
        let mut sizes = panes::initial_sizes(&layout, &renderer, (cw, ch));
        if !first_splits.is_empty() {
            // A scripting aid (the screenshots): Wine's console host does not implement
            // ResizePseudoConsole and wraps coloured lines early in a narrow console, so the
            // panes start with a wide console and the window shrinks their grids at once.
            for size in &mut sizes {
                size.0 = size.0.max(200);
            }
        }
        for ((id, spec), size) in ids.iter().zip(&specs).zip(sizes) {
            match tabs::spawn_tab(hwnd, config, id.value(), spec, size) {
                Ok(pane) => spawned.insert(id.value(), pane),
                Err(e) => {
                    // SAFETY: valid window handle.
                    unsafe { u32api::DestroyWindow(hwnd) };
                    return Err(e);
                }
            };
        }
    }
    perf::mark("spawn");
    let Some(tabs::Parked {
        session,
        selection,
        search,
        suggest,
        drawn_sel,
        drawn_cursor,
        sb,
        links,
        wake,
        ..
    }) = spawned.remove(&focus)
    else {
        // SAFETY: valid window handle.
        unsafe { u32api::DestroyWindow(hwnd) };
        return Err(io::Error::other("no pane started"));
    };
    if let Some(ms) = options.measure_ms {
        let target = hwnd as usize;
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(ms));
            // SAFETY: PostMessageW is thread-safe.
            unsafe { u32api::PostMessageW(target as Hwnd, WM_MEASURE, 0, 0) };
        });
    }
    perf::mark("pre_state");
    let mut state = State {
        hwnd,
        config: config.clone(),
        tabs: layout,
        parked: spawned,
        info: IdMap::one(first_key, tabs::TabInfo::new(None, first_launch)),
        cur: focus,
        pane_rects: Vec::new(),
        panes_dirty: true,
        divider_drag: None,
        divider_hot: None,
        size_we: load_system_cursor(IDC_SIZEWE),
        size_ns: load_system_cursor(IDC_SIZENS),
        session,
        renderer,
        wake,
        focused: false,
        blink_on: true,
        blink_timer: false,
        sync_timer: false,
        reflow_timer: false,
        search_timer: false,
        force_paint: false,
        drawn_cursor,
        relayout: false,
        chars: Utf16Assembler::default(),
        pressed: PressedUnits::default(),
        sys_char_is_text: false,
        ime: Ime::load(),
        latency: Latency::from_env(),
        input_log: std::env::var_os("RTERM_INPUT_LOG").is_some_and(|v| v == "1"),
        pointer_hidden_at: None,
        arrow: load_arrow(),
        mouse: pointer::MouseState::default(),
        clip: clip::ClipState::default(),
        selection,
        search,
        suggest,
        toast: None,
        known: suggest::Known::default(),
        drawn_sel,
        chrome: frame::ChromeState::new(),
        sb,
        flashing: false,
        feed_ok: std::env::var_os("RTERM_FEED").is_some_and(|v| v == "1"),
        open_log: std::env::var_os("RTERM_OPEN_LOG").is_some_and(|v| v == "1"),
        hand: load_system_cursor(IDC_HAND),
        links,
        menu: popup::Shown::default(),
        launchers: Vec::new(),
        tab_themed: false,
        config_path: options.config_path.clone(),
        config_text: options.config_text.clone(),
        watcher: None,
        deferred_posted: false,
        last_paint: Instant::now(),
        paint_cost: Duration::ZERO,
        shown_title: RefCell::new(String::new()),
        last_input: Instant::now() - INTERACTIVE,
        stream_run: 0,
        last_feed: Instant::now(),
        hold_paint: false,
        frame_timer: false,
        feed_more: false,
        dwm,
        mods: None,
        modal: None,
        ui_module: None,
    };
    let mut client = Rect::default();
    // SAFETY: valid window handle and a live RECT.
    unsafe { u32api::GetClientRect(hwnd, &mut client) };
    perf::mark("state_built");
    state.on_size(client.width(), client.height());
    perf::mark("on_size");
    // The window is called what its tab is called (the shell sets a title of its own later).
    state.apply_window_title();
    // The mods start now, so they see the tabs of the command line too (none when none is enabled).
    state.mods_start();
    // More tabs from the command line start in the background, so the first one stays active.
    for (i, cmd) in options.tabs.iter().enumerate() {
        let spec = tabs::TabSpec {
            launch: shell::Launch {
                cmdline: cmd.clone(),
                path_prefix: None,
            },
            cwd: options.cwd.clone(),
            title: shell::display_name(cmd),
            icon: None,
        };
        let splits = options.splits.get(i + 1).map_or(&[][..], Vec::as_slice);
        // A tab with panes is split while it is the active one; the first tab gets the front
        // back afterwards.
        if let Err(e) = state.open_tab(&spec, !splits.is_empty()) {
            eprintln!("rterm: cannot open a tab: {e}");
            continue;
        }
        for (right, cmd) in splits {
            state.split_with(split_dir(*right), Some(cmd));
        }
        state.switch_to(0);
    }
    perf::mark("state");
    STATE.with(|cell| *cell.borrow_mut() = Some(state));

    // SAFETY: valid window handle. SetFocus makes the cursor solid even when no window
    // manager activates the window.
    unsafe {
        u32api::ShowWindow(hwnd, u32api::SW_SHOW);
        u32api::SetFocus(hwnd);
    }
    perf::mark("shown");
    message_loop();
    perf::summary();
    // Drops the session: the child is killed and the pseudo console closed.
    STATE.with(|cell| cell.borrow_mut().take());
    Ok(())
}

/// What the first tab runs: `--cmd` as written, else the default shell the way `[shell]` says.
fn first_spec(config: &Config, cmd: &Option<String>, cwd: &Option<PathBuf>) -> tabs::TabSpec {
    match cmd {
        Some(cmd) => tabs::TabSpec {
            launch: shell::Launch {
                cmdline: cmd.clone(),
                path_prefix: None,
            },
            cwd: cwd.clone(),
            title: shell::display_name(cmd),
            icon: None,
        },
        None => {
            let launch = shell::launch_for(&config.shell, None);
            let title = shell::display_name(&launch.cmdline);
            tabs::TabSpec {
                launch,
                cwd: cwd.clone(),
                title,
                icon: None,
            }
        }
    }
}

/// The first shell, started on its own thread before the window exists: finding the shell and
/// creating the pseudo console and the process take longer than the window does, so the two
/// run side by side. The session starts at the size the config gives the window (the grid the
/// first layout computes is that size; `relayout_panes` fixes it if the window ends up
/// different). Its notifier reads the window handle from a cell that [`EarlyShell::window_ready`]
/// fills; output that arrives before that stays in the channel, and the `WM_PTY` posted by
/// [`EarlyShell::finish`] picks it up.
struct EarlyShell {
    hwnd: Arc<AtomicUsize>,
    pane: u32,
    thread: std::thread::JoinHandle<io::Result<(tabs::TabSpec, tabs::Parked)>>,
}

impl EarlyShell {
    fn start(config: &Config, options: &Options, pane: u32) -> EarlyShell {
        let hwnd = Arc::new(AtomicUsize::new(0));
        let size = options
            .size
            .unwrap_or((config.window.cols, config.window.rows));
        let size = (size.0 as u16, size.1 as u16);
        let (cell, config) = (hwnd.clone(), config.clone());
        let (cmd, cwd) = (options.cmd.clone(), options.cwd.clone());
        let thread = std::thread::spawn(move || {
            let spec = first_spec(&config, &cmd, &cwd);
            let parked = tabs::spawn_tab_early(cell, &config, pane, &spec, size)?;
            Ok((spec, parked))
        });
        EarlyShell { hwnd, pane, thread }
    }

    fn window_ready(&self, hwnd: Hwnd) {
        self.hwnd.store(hwnd as usize, Ordering::Release);
    }

    /// Waits for the session and asks for one `WM_PTY` for whatever it said (or that it ended)
    /// before the window handle was known.
    fn finish(self) -> io::Result<(tabs::TabSpec, tabs::Parked)> {
        let (spec, parked) = self
            .thread
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("the shell start-up thread panicked")))?;
        if !parked.wake.swap(true, Ordering::AcqRel) {
            // SAFETY: plain call; the window exists, and the message waits in its queue until
            // the loop runs.
            unsafe {
                u32api::PostMessageW(
                    self.hwnd.load(Ordering::Acquire) as Hwnd,
                    WM_PTY,
                    self.pane as usize,
                    0,
                )
            };
        }
        Ok((spec, parked))
    }
}

fn split_dir(right: bool) -> Dir {
    if right {
        Dir::Vertical
    } else {
        Dir::Horizontal
    }
}

/// Starts the config watcher; every burst of changes in the directory posts `WM_CONFIG`.
fn watch_config(path: Option<&std::path::Path>, hwnd: Hwnd) -> Option<Watcher> {
    let target = hwnd as usize;
    Watcher::start(path?, move || {
        // SAFETY: PostMessageW is thread-safe; a destroyed window just fails.
        unsafe { u32api::PostMessageW(target as Hwnd, WM_CONFIG, 0, 0) };
    })
    .ok()
}

fn is_key_message(message: u32) -> bool {
    matches!(
        message,
        u32api::WM_KEYDOWN | u32api::WM_KEYUP | u32api::WM_SYSKEYDOWN | u32api::WM_SYSKEYUP
    )
}

/// Decides a key message for our window (see the module docs). Anything else, or a message
/// that arrives while the state is borrowed, is translated and dispatched as usual.
fn route_key(msg: &u32api::Msg) -> KeyRoute {
    let route = STATE.with(|cell| match cell.try_borrow_mut() {
        Ok(mut guard) => guard
            .as_mut()
            .filter(|state| state.hwnd == msg.hwnd)
            .map(|state| state.route_key(msg)),
        Err(_) => None,
    });
    route.unwrap_or(KeyRoute::Translate)
}

/// Mode `?9001`: translates a key-down to learn the character it produces, takes that
/// character's messages out of the queue (so they are not dispatched, and not sent twice) and
/// reports the event. Dead keys produce no character. The messages are looked for outside the
/// state borrow because `PeekMessageW` may run the window procedure for sent messages.
fn report_key(msg: &u32api::Msg, event: win32_input::KeyEvent, typing: bool) -> Outcome {
    let mut chars = [0u16; 4];
    let mut n = 0;
    if event.down {
        // The character messages of a `WM_SYSKEYDOWN` are the `SYS` ones.
        let (first, dead) = if msg.message == u32api::WM_SYSKEYDOWN {
            (u32api::WM_SYSCHAR, u32api::WM_SYSDEADCHAR)
        } else {
            (u32api::WM_CHAR, u32api::WM_DEADCHAR)
        };
        // SAFETY: `msg` was filled in by GetMessageW.
        unsafe { u32api::TranslateMessage(msg) };
        // SAFETY: all-zero is a valid MSG.
        let mut ch: u32api::Msg = unsafe { std::mem::zeroed() };
        // SAFETY: `ch` is a live MSG; PeekMessageW with a range and PM_REMOVE never blocks.
        while unsafe { u32api::PeekMessageW(&mut ch, msg.hwnd, first, dead, u32api::PM_REMOVE) }
            != 0
        {
            if ch.message == first && n < chars.len() {
                chars[n] = ch.wparam as u16;
                n += 1;
            }
        }
    }
    STATE
        .with(|cell| {
            let mut guard = cell.try_borrow_mut().ok()?;
            let state = guard.as_mut().filter(|state| state.hwnd == msg.hwnd)?;
            Some(state.send_key_event(event, &chars[..n], typing))
        })
        .unwrap_or_else(Outcome::handled)
}

/// The length of the run of `WM_PTY` turns after one that came `gap` after the previous turn.
fn stream_run(run: u32, gap: Duration) -> u32 {
    if gap < STREAM_GAP {
        run.saturating_add(1)
    } else {
        0
    }
}

/// Whether the rows of this turn wait for the frame timer: output has been streaming for a
/// while, the user is not waiting for the echo of something, and the last frame is too recent.
fn hold_frame(run: u32, interactive: bool, since_paint: Duration, interval: Duration) -> bool {
    run >= STREAM_RUN && !interactive && since_paint < interval
}

/// Output is waiting for another turn of `WM_PTY` (see `State::feed_more`).
fn feed_more() -> bool {
    STATE.with(|cell| {
        cell.try_borrow()
            .is_ok_and(|guard| guard.as_ref().is_some_and(|state| state.feed_more))
    })
}

fn message_loop() {
    // SAFETY: all-zero is a valid MSG (null handle, zero integers).
    let mut msg: u32api::Msg = unsafe { std::mem::zeroed() };
    loop {
        // While output waits for another turn (`feed_more`) its posted `WM_PTY` would be
        // retrieved before any keyboard or mouse message, always: input is taken first.
        // SAFETY: `msg` is a live MSG; PeekMessageW only looks at input and never blocks.
        let input = feed_more()
            && unsafe {
                u32api::PeekMessageW(
                    &mut msg,
                    null_mut(),
                    0,
                    0,
                    u32api::PM_REMOVE | u32api::PM_QS_INPUT,
                )
            } != 0;
        if !input {
            // SAFETY: `msg` is a live MSG; GetMessageW blocks until a message arrives (no
            // polling) and returns 0 on WM_QUIT, -1 on error.
            let r = unsafe { u32api::GetMessageW(&mut msg, null_mut(), 0, 0) };
            if r <= 0 {
                break;
            }
        }
        perf::message(msg.message, msg.time);
        if is_key_message(msg.message) {
            match route_key(&msg) {
                KeyRoute::Consumed(outcome) => {
                    run_deferred(msg.hwnd, &outcome);
                    continue;
                }
                KeyRoute::KeyEvent { event, typing } => {
                    let outcome = report_key(&msg, event, typing);
                    run_deferred(msg.hwnd, &outcome);
                    continue;
                }
                KeyRoute::Translate => {}
            }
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
    fn a_stream_needs_a_run_of_close_turns_and_a_pause_ends_it() {
        let close = STREAM_GAP / 2;
        let mut run = 0;
        for _ in 0..STREAM_RUN {
            run = stream_run(run, close);
        }
        assert_eq!(run, STREAM_RUN);
        assert_eq!(stream_run(run, STREAM_GAP), 0);
        // The start-up burst of the console host is shorter than a stream.
        assert!((0..STREAM_RUN - 1).fold(0, |r, _| stream_run(r, close)) < STREAM_RUN);
    }

    #[test]
    fn frames_are_held_only_for_streaming_output_nobody_waits_for() {
        let (soon, late) = (FRAME_MIN / 2, FRAME_MIN * 2);
        assert!(hold_frame(STREAM_RUN, false, soon, FRAME_MIN));
        // The frame is due, the output has not been streaming, or a key is waiting for its echo.
        assert!(!hold_frame(STREAM_RUN, false, late, FRAME_MIN));
        assert!(!hold_frame(STREAM_RUN - 1, false, soon, FRAME_MIN));
        assert!(!hold_frame(STREAM_RUN, true, soon, FRAME_MIN));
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
