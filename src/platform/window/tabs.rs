//! Tabs (a child module of `window`, so it shares the state).
//!
//! Every pane of a tab is one session: a PTY with its `vt::Terminal`, plus the view state that
//! belongs to it (selection, what was drawn for its rows, the scrollbar). `core::layout::Tabs`
//! keeps the order, the active tab, the split tree of each tab and the fallback titles; the
//! platform data hangs off the id of each pane (`PaneId::value`, which is also the `wparam` of
//! its `WM_PTY`). What the strip shows about a tab (`TabInfo`) hangs off the id of the tab
//! (`Tab::id`), which stays the same while its panes come and go.
//!
//! The *focused pane of the active tab* has its data in `State` itself, under the names the
//! one-session window always used (`session`, `selection`, `sb`...), so keyboard, mouse,
//! clipboard code keeps working on "the" session. Every other pane, visible or not, is parked
//! in `State::parked`. Activating a tab or focusing a pane swaps the two sets of fields
//! ([`State::swap_tab`]); `panes.rs` also swaps a visible pane in for a moment to paint it or
//! to give it the wheel. Closing a pane drops its parked session: the pseudo console is closed,
//! the child is killed, the reader thread is joined and the terminal's memory goes with it.
//!
//! Panes that are not focused keep reading their PTY: each session has its own notifier that
//! posts `WM_PTY` with the pane id (and its own coalescing flag), and
//! [`State::on_background_pty`] feeds the terminal. A pane of a background tab paints nothing;
//! only the strip changes (the activity dot and the bell mark), so a build streaming there
//! costs no repaint of the active tab. A visible pane repaints its own dirty rows.

use super::scrollbar::ScrollbarState;
use super::{default_cursor_sequence, frame, Outcome, State, FEED_BUDGET, FEED_SLICE, WM_PTY};
use crate::core::chrome::{scroll_to_reveal, Hit, StripLayout, TabView};
use crate::core::config::{Colors, Config};
use crate::core::input;
use crate::core::mods::events::{Event, PaneRef};
use crate::core::mods::status::TabDecor;
use crate::core::selection::Selection;
use crate::platform::pty::{self, SpawnSpec};
use crate::platform::render::CursorView;
use crate::platform::session::Session;
use crate::platform::shell::{self, Entry, Launch};
use crate::sys::to_wide;
use crate::sys::user32::{self as u32api, Hwnd};
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::TryRecvError;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Output in the first moments of a tab is the shell starting up, not activity worth a dot.
const STARTUP_GRACE: Duration = Duration::from_millis(1500);

/// What a tab keeps while another one is active (the fields the active tab keeps in `State`).
pub(super) struct Parked {
    pub session: Session,
    pub selection: Selection,
    pub search: super::search::SearchState,
    pub suggest: super::suggest::Suggest,
    pub drawn_sel: Vec<Option<(usize, usize)>>,
    pub drawn_cursor: Option<CursorView>,
    pub sb: ScrollbarState,
    pub links: super::links::LinkState,
    pub wake: Arc<AtomicBool>,
    /// `grid.bell_count` when the pane was last looked at (a background pane compares it).
    pub bells_seen: u32,
}

/// What the strip shows about a tab besides its title.
pub(super) struct TabInfo {
    created: Instant,
    /// Output arrived while the tab was in the background.
    pub activity: bool,
    /// The bell rang while the tab was in the background.
    pub bell: bool,
    /// A command that failed (or a notification) lit the dot: it is red.
    pub failed: bool,
    /// The profile's `icon` (`rusted`, `forged` or the path of an `.ico`); `None` shows the
    /// application icon.
    pub icon: Option<String>,
    /// How the tab's first pane started: a split starts its new pane the same way.
    pub launch: Launch,
    /// The colours the tab wears while it is in front (its profile's `theme`); `None` is the
    /// window's.
    pub colors: Option<Colors>,
    /// A title a mod fixed (`rusty.tab.set_title`): shown instead of the program's until it
    /// is cleared.
    pub pinned: Option<String>,
    /// What the mods put on the tab, by mod; the last one set is the one shown.
    pub decor: Vec<(String, TabDecor)>,
}

impl TabInfo {
    pub(super) fn new(icon: Option<String>, launch: Launch) -> TabInfo {
        TabInfo {
            created: Instant::now(),
            activity: false,
            bell: false,
            failed: false,
            icon,
            launch,
            colors: None,
            pinned: None,
            decor: Vec::new(),
        }
    }
}

/// How to start a tab.
pub(super) struct TabSpec {
    pub launch: Launch,
    pub cwd: Option<PathBuf>,
    /// Title until the program sets one.
    pub title: String,
    /// The tab's own icon, from its profile.
    pub icon: Option<String>,
}

/// The notifier of tab `id`: posts `WM_PTY` with the id, unless one is already on its way.
pub(super) fn tab_notifier(
    hwnd: Hwnd,
    id: u32,
    wake: Arc<AtomicBool>,
) -> crate::platform::pty::Notifier {
    let target = hwnd as usize;
    Box::new(move || {
        if !wake.swap(true, Ordering::AcqRel) {
            // SAFETY: PostMessageW is thread-safe; a destroyed window just fails.
            unsafe { u32api::PostMessageW(target as Hwnd, WM_PTY, id as usize, 0) };
        }
    })
}

/// Starts the session of tab `id` (the notifier needs it) with the view state of a fresh tab.
pub(super) fn spawn_tab(
    hwnd: Hwnd,
    config: &Config,
    id: u32,
    spec: &TabSpec,
    (cols, rows): (u16, u16),
) -> io::Result<Parked> {
    let wake = Arc::new(AtomicBool::new(false));
    let notifier = tab_notifier(hwnd, id, wake.clone());
    start_tab(notifier, wake, config, spec, (cols, rows))
}

/// [`spawn_tab`] for a session started before the window exists (see `EarlyShell`): the
/// notifier posts to the window handle in `hwnd` once that is not 0. Output that arrives before
/// stays queued, and whoever stores the handle posts one `WM_PTY` after the session is back.
pub(super) fn spawn_tab_early(
    hwnd: Arc<AtomicUsize>,
    config: &Config,
    id: u32,
    spec: &TabSpec,
    size: (u16, u16),
) -> io::Result<Parked> {
    let wake = Arc::new(AtomicBool::new(false));
    let flag = wake.clone();
    let notifier: crate::platform::pty::Notifier = Box::new(move || {
        let target = hwnd.load(Ordering::Acquire);
        if target != 0 && !flag.swap(true, Ordering::AcqRel) {
            // SAFETY: PostMessageW is thread-safe; a destroyed window just fails.
            unsafe { u32api::PostMessageW(target as Hwnd, WM_PTY, id as usize, 0) };
        }
    });
    start_tab(notifier, wake, config, spec, size)
}

fn start_tab(
    notifier: crate::platform::pty::Notifier,
    wake: Arc<AtomicBool>,
    config: &Config,
    spec: &TabSpec,
    (cols, rows): (u16, u16),
) -> io::Result<Parked> {
    let pty = SpawnSpec {
        cmdline: &spec.launch.cmdline,
        cwd: spec.cwd.as_deref(),
        path_prefix: spec.launch.path_prefix.as_deref(),
    };
    pty::set_graphics_env(config.graphics.enabled);
    let mut session = Session::spawn_with(&pty, cols, rows, Some(notifier))?;
    session
        .term
        .grid
        .set_scrollback_limit(config.scrollback.lines as usize);
    session
        .term
        .grid
        .set_graphics(config.graphics.enabled, config.graphics.memory_mb as usize);
    session
        .term
        .feed(default_cursor_sequence(config).as_bytes());
    Ok(Parked {
        session,
        selection: Selection::new(),
        search: super::search::SearchState::default(),
        suggest: super::suggest::Suggest::default(),
        drawn_sel: Vec::new(),
        drawn_cursor: None,
        sb: ScrollbarState::default(),
        links: super::links::LinkState::default(),
        wake,
        bells_seen: 0,
    })
}

/// The title a tab shows: what the program set, unless that is just the path of a program
/// (ConPTY starts every console with the path of its executable), else the fallback.
pub(super) fn display_title(set_by_program: &str, fallback: &str) -> String {
    let title = set_by_program.trim().trim_matches('"');
    let is_program_path = title.rsplit_once('.').is_some_and(|(stem, ext)| {
        ext.eq_ignore_ascii_case("exe") && (stem.contains(['\\', '/']) || !stem.contains(' '))
    });
    if title.is_empty() || is_program_path {
        fallback.to_string()
    } else {
        title.to_string()
    }
}

/// The tab that takes over when tab `closing` of `len` is closed: the one on its right, or
/// the one on its left when it was the last.
pub(super) fn neighbour_after_close(closing: usize, len: usize) -> Option<usize> {
    match len {
        0 | 1 => None,
        _ if closing + 1 < len => Some(closing + 1),
        _ => Some(closing - 1),
    }
}

/// Index of tab `n` (1 to 9; 9 is the last tab) among `len` tabs, if there is one.
pub(super) fn select_target(n: u8, len: usize) -> Option<usize> {
    match n {
        0 => None,
        9 => len.checked_sub(1),
        n => Some(usize::from(n) - 1).filter(|&i| i < len),
    }
}

impl State {
    pub(super) fn tab_count(&self) -> usize {
        self.tabs.len()
    }

    pub(super) fn active_id(&self) -> u32 {
        self.tabs.active().map_or(0, |t| t.focused().value())
    }

    /// The focused pane of tab `index`: whose data stands for the tab.
    fn id_at(&self, index: usize) -> Option<u32> {
        self.tabs.tabs().get(index).map(|t| t.focused().value())
    }

    /// The key of tab `index` in `info`.
    pub(super) fn key_at(&self, index: usize) -> Option<u32> {
        self.tabs.tabs().get(index).map(|t| t.id())
    }

    /// Index of the tab that holds the pane with this id.
    pub(super) fn tab_index_of_pane(&self, pane: u32) -> Option<usize> {
        self.tabs
            .tabs()
            .iter()
            .position(|t| t.pane_ids().iter().any(|p| p.value() == pane))
    }

    /// Title of tab `index`: set by its program, else the profile or shell name.
    pub(super) fn tab_title_at(&self, index: usize) -> String {
        let Some(tab) = self.tabs.tabs().get(index) else {
            return String::new();
        };
        if let Some(pinned) = self.info.get(&tab.id()).and_then(|i| i.pinned.clone()) {
            return pinned;
        }
        let grid = if Some(index) == self.tabs.active_index() {
            Some(&self.session.term.grid)
        } else {
            self.parked
                .get(&tab.focused().value())
                .map(|p| &p.session.term.grid)
        };
        display_title(grid.map_or("", |g| g.title.as_str()), tab.title())
    }

    /// The icon key (see `frame::TabIcons`) of tab `index`, if its profile names one.
    pub(super) fn tab_icon_key(&self, index: usize) -> Option<String> {
        let key = self.key_at(index)?;
        self.info.get(&key)?.icon.clone()
    }

    /// The tabs as the strip lays them out (titles are not needed for geometry).
    pub(super) fn tab_views<'a>(&self, titles: &'a [String]) -> Vec<TabView<'a>> {
        let active = self.tabs.active_index();
        (0..self.tabs.len())
            .map(|i| {
                let info = self.key_at(i).and_then(|key| self.info.get(&key));
                TabView {
                    title: titles.get(i).map_or("", String::as_str),
                    active: Some(i) == active,
                    activity: info.is_some_and(|t| t.activity),
                    bell: info.is_some_and(|t| t.bell),
                }
            })
            .collect()
    }

    /// Per tab, what a mod put on it (the last one set).
    pub(super) fn tab_decorations(&self) -> Vec<Option<TabDecor>> {
        (0..self.tabs.len())
            .map(|i| {
                let info = self.key_at(i).and_then(|key| self.info.get(&key));
                info.and_then(|t| t.decor.last()).map(|(_, d)| d.clone())
            })
            .collect()
    }

    /// Per tab, whether its dot is red.
    pub(super) fn tab_failed_flags(&self) -> Vec<bool> {
        (0..self.tabs.len())
            .map(|i| {
                let info = self.key_at(i).and_then(|key| self.info.get(&key));
                info.is_some_and(|t| t.failed)
            })
            .collect()
    }

    /// The strip's rectangles now.
    pub(super) fn strip_layout_now(&self) -> StripLayout {
        let views = self.tab_views(&[]);
        self.renderer.strip_layout(
            self.renderer.surface_size().0.max(0) as u32,
            &views,
            self.chrome.maximized,
            self.chrome.scroll,
        )
    }

    /// Scrolls the strip, if needed, so the active tab can be seen.
    pub(super) fn reveal_active_tab(&mut self) {
        if let Some(active) = self.tabs.active_index() {
            self.chrome.scroll = scroll_to_reveal(&self.strip_layout_now(), active);
        }
    }

    /// Scrolls the overflowing strip by `delta` tabs.
    pub(super) fn scroll_strip(&mut self, delta: isize) {
        let layout = self.strip_layout_now();
        if !layout.overflow {
            return;
        }
        let hidden = layout.total.saturating_sub(layout.tabs.len()) as isize;
        let target = (layout.first as isize + delta).clamp(0, hidden) as usize;
        if target != layout.first {
            self.chrome.scroll = target;
            self.invalidate_strip();
            if cfg!(debug_assertions) {
                eprintln!("rterm: strip scroll: first={target}");
            }
        }
    }

    // ----- opening -----

    /// The entries of the "+" menu (see `shell::menu_entries`).
    pub(super) fn profile_entries(&self) -> Vec<Entry> {
        shell::entries_for(&self.config.profiles)
    }

    /// The folder the active tab's shell reported through OSC 7 or 9;9.
    fn active_cwd(&self) -> Option<String> {
        self.session.term.grid.cwd.clone()
    }

    /// How a new tab starts: the default shell, or `entry`.
    pub(super) fn plan_tab(&self, entry: Option<&Entry>) -> TabSpec {
        let launch = shell::launch_for(&self.config.shell, entry.map(|e| e.command.as_str()));
        let cwd = shell::start_dir_for(
            self.active_cwd().as_deref(),
            entry.and_then(|e| e.cwd.as_deref()),
        );
        let title = entry
            .and_then(|e| e.title.clone().or_else(|| Some(e.name.clone())))
            .unwrap_or_else(|| shell::display_name(&launch.cmdline));
        TabSpec {
            launch,
            cwd,
            title,
            icon: entry.and_then(|e| e.icon.clone()),
        }
    }

    /// Opens a tab. `foreground` makes it the active one; otherwise it starts in the
    /// background (the tabs `--tab` asks for).
    pub(super) fn open_tab(&mut self, spec: &TabSpec, foreground: bool) -> io::Result<()> {
        let (width, height) = self.renderer.surface_size();
        let (cols, rows) = self.renderer.grid_size_for(width, height);
        let size = (cols as u16, rows as u16);
        let previous = self.cur;
        let previous_tab = self.tabs.active_index();
        if cfg!(debug_assertions) {
            eprintln!(
                "rterm: tab spawn: {} in {:?} prefix {:?}",
                spec.launch.cmdline, spec.cwd, spec.launch.path_prefix
            );
        }
        let id = self.tabs.new_tab(spec.title.clone()).value();
        let key = self.tabs.active().map_or(id, |t| t.id());
        let parked = match spawn_tab(self.hwnd, &self.config, id, spec, size) {
            Ok(parked) => parked,
            Err(e) => {
                // Back to the tabs there were.
                self.tabs.close_tab(self.tabs.len() - 1);
                if let Some(i) = previous_tab {
                    self.tabs.select(i);
                }
                return Err(e);
            }
        };
        self.info
            .insert(key, TabInfo::new(spec.icon.clone(), spec.launch.clone()));
        if foreground {
            // `Tabs::new_tab` already made it the active one: bring its data in.
            self.leave_tab();
            let outgoing = self.swap_tab(parked);
            self.parked.insert(previous, outgoing);
            self.cur = id;
            self.enter_tab();
        } else {
            self.parked.insert(id, parked);
            if let Some(i) = previous_tab {
                self.tabs.select(i);
            }
            self.invalidate_strip();
        }
        self.log_tabs("opened");
        self.mods_dispatch(Event::TabOpened(key), false);
        self.mods_dispatch(Event::PaneOpened(PaneRef { tab: key, pane: id }), false);
        Ok(())
    }

    /// A new tab with the default shell (the "+" button, `new_tab`).
    pub(super) fn open_default_tab(&mut self) {
        let spec = self.plan_tab(None);
        if let Err(e) = self.open_tab(&spec, true) {
            eprintln!("rterm: cannot open a tab: {e}");
        }
    }

    /// A new tab with profile `n` of the "+" menu (1 to 9).
    pub(super) fn open_profile_tab(&mut self, n: u8) {
        let entries = self.profile_entries();
        let Some(entry) = usize::from(n).checked_sub(1).and_then(|i| entries.get(i)) else {
            return;
        };
        self.open_entry_tab(&entry.clone());
    }

    /// A new tab that starts `entry` (a profile, or one of the palette's extra entries) and
    /// wears its colours.
    pub(super) fn open_entry_tab(&mut self, entry: &Entry) {
        let spec = self.plan_tab(Some(entry));
        if let Err(e) = self.open_tab(&spec, true) {
            eprintln!("rterm: cannot open a tab: {e}");
            return;
        }
        let key = self.tabs.active().map(|t| t.id());
        if let Some(info) = key.and_then(|k| self.info.get_mut(&k)) {
            info.colors = entry.colors.clone();
        }
        self.apply_tab_theme();
    }

    /// Dresses the window in the active tab's colours, or back in the config's when the tab
    /// has none of its own. Nothing happens while no tab ever had its own.
    pub(super) fn apply_tab_theme(&mut self) {
        let key = self.tabs.active().map(|t| t.id());
        let own = key
            .and_then(|k| self.info.get(&k))
            .and_then(|info| info.colors.clone());
        if own.is_none() && !self.tab_themed {
            return;
        }
        self.tab_themed = own.is_some();
        let colors = own.unwrap_or_else(|| self.config.colors.clone());
        if cfg!(debug_assertions) {
            eprintln!("rterm: tab theme: {}", colors.theme);
        }
        self.renderer.set_palette_colors(&colors);
        frame::apply_dwm(&self.dwm, self.hwnd, &colors);
        self.repaint_all();
    }

    // ----- switching -----

    /// Puts `incoming` in the place of the active tab's data and returns what was there.
    pub(super) fn swap_tab(&mut self, incoming: Parked) -> Parked {
        use std::mem::replace;
        Parked {
            bells_seen: self.session.term.grid.bell_count,
            session: replace(&mut self.session, incoming.session),
            selection: replace(&mut self.selection, incoming.selection),
            search: replace(&mut self.search, incoming.search),
            suggest: replace(&mut self.suggest, incoming.suggest),
            drawn_sel: replace(&mut self.drawn_sel, incoming.drawn_sel),
            drawn_cursor: replace(&mut self.drawn_cursor, incoming.drawn_cursor),
            sb: replace(&mut self.sb, incoming.sb),
            links: replace(&mut self.links, incoming.links),
            wake: replace(&mut self.wake, incoming.wake),
        }
    }

    /// Before the focused pane's data is swapped out (another tab or pane takes over): the
    /// program learns it lost the focus and a drag in progress ends.
    pub(super) fn leave_tab(&mut self) {
        self.links_leave();
        if self.focused {
            let mut bytes = Vec::new();
            input::encode_focus(false, &self.input_modes(), &mut bytes);
            self.send(&bytes);
        }
        self.end_drag();
        self.release_capture();
        self.end_divider_drag();
    }

    /// After the new tab's data is in: everything drawn belongs to the tab that left, so the
    /// body is wiped and every pane of the tab painted again.
    fn enter_tab(&mut self) {
        let key = self.tabs.active().map(|t| t.id());
        if let Some(info) = key.and_then(|k| self.info.get_mut(&k)) {
            info.activity = false;
            info.bell = false;
            info.failed = false;
        }
        // Whatever rang while the tab was away is not news once it is in front.
        for tab in self.parked.values_mut() {
            tab.bells_seen = tab.session.term.grid.bell_count;
        }
        self.sb.reset_for_activation();
        if self.sync_timer {
            super::kill_timer(self.hwnd, super::TIMER_SYNC);
            self.sync_timer = false;
        }
        self.force_paint = false;
        self.session.term.grid.title_changed = false;
        self.enter_pane_view(true);
        self.apply_tab_theme();
        self.reveal_active_tab();
        self.apply_window_title();
        self.invalidate_strip();
        self.log_tabs("active");
        // The mods hear about it once the tab is in place (their requests may switch again).
        if let Some(tab) = key {
            let pane = self.cur;
            self.mods_dispatch(Event::TabFocused(tab), false);
            self.mods_dispatch(Event::PaneFocused(PaneRef { tab, pane }), false);
        }
    }

    /// The window's title is the active tab's.
    pub(super) fn apply_window_title(&self) {
        let title = self.tab_title_at(self.tabs.active_index().unwrap_or(0));
        let title = if title.is_empty() {
            super::DEFAULT_TITLE.to_string()
        } else {
            title
        };
        if *self.shown_title.borrow() == title {
            return;
        }
        let wide = to_wide(&title);
        // SAFETY: NUL-terminated UTF-16 buffer and a valid window handle.
        unsafe { u32api::SetWindowTextW(self.hwnd, wide.as_ptr()) };
        *self.shown_title.borrow_mut() = title;
    }

    /// Makes tab `index` the active one. False when it already is, or does not exist.
    pub(super) fn switch_to(&mut self, index: usize) -> bool {
        let (Some(old), Some(new_id)) = (self.tabs.active_index(), self.id_at(index)) else {
            return false;
        };
        if index == old {
            return false;
        }
        let old_id = self.cur;
        let Some(incoming) = self.parked.remove(&new_id) else {
            return false;
        };
        self.leave_tab();
        self.tabs.select(index);
        let outgoing = self.swap_tab(incoming);
        self.parked.insert(old_id, outgoing);
        self.cur = new_id;
        self.enter_tab();
        true
    }

    /// `next_tab` / `prev_tab`: wraps around.
    pub(super) fn switch_relative(&mut self, step: isize) -> bool {
        let n = self.tabs.len() as isize;
        let Some(active) = self.tabs.active_index() else {
            return false;
        };
        self.switch_to((active as isize + step).rem_euclid(n) as usize)
    }

    /// Moves the active tab `step` places (no wrap-around). The strip follows it.
    pub(super) fn move_active(&mut self, step: isize) -> bool {
        let Some(active) = self.tabs.active_index() else {
            return false;
        };
        let to = active as isize + step;
        if to < 0 || !self.tabs.move_tab(active, to as usize) {
            return false;
        }
        self.reveal_active_tab();
        self.invalidate_strip();
        self.log_tabs("moved");
        true
    }

    // ----- closing -----

    /// Closes tab `index`. True when it was the last one: the window has to close instead.
    pub(super) fn close_tab_at(&mut self, index: usize) -> bool {
        let Some(key) = self.key_at(index) else {
            return false;
        };
        let Some(next) = neighbour_after_close(index, self.tabs.len()) else {
            return true;
        };
        // The tab leaves the front first, which parks its focused pane with the others.
        if Some(index) == self.tabs.active_index() {
            self.switch_to(next);
        }
        // Switching does not move the tabs, but look the tab up again all the same.
        let index = self.tabs.tabs().iter().position(|t| t.id() == key);
        let mut closed = Vec::new();
        for pane in index.map_or_else(Vec::new, |i| self.tabs.close_tab(i)) {
            // The session is dropped here: pseudo console closed, child killed, reader joined.
            drop(self.parked.remove(&pane.value()));
            closed.push(pane.value());
        }
        self.info.remove(&key);
        self.reveal_active_tab();
        self.invalidate_strip();
        self.log_tabs("closed");
        for pane in closed {
            self.mods_dispatch(Event::PaneClosed(PaneRef { tab: key, pane }), false);
        }
        self.mods_dispatch(Event::TabClosed(key), false);
        false
    }

    /// Debug builds log the tab state (the tests read it).
    fn log_tabs(&self, what: &str) {
        if cfg!(debug_assertions) {
            eprintln!(
                "rterm: tab {what}: count={} active={}",
                self.tabs.len(),
                self.tabs.active_index().unwrap_or(0)
            );
        }
    }

    // ----- output -----

    /// `WM_PTY` for pane `id`.
    pub(super) fn on_pty_message(&mut self, id: u32) -> Outcome {
        // Set again below if this turn ends at its time limit.
        self.feed_more = false;
        if id == self.active_id() {
            self.on_pty()
        } else {
            self.on_background_pty(id)
        }
    }

    /// The child of the focused pane ended: the pane closes (the tab with its last pane, the
    /// window with the last tab).
    pub(super) fn active_child_exited(&mut self) -> Outcome {
        let id = self.active_id();
        self.pane_exited(id)
    }

    /// Output (or the end) of a pane that is not focused: feeds its terminal. A pane of the
    /// active tab then repaints its own dirty rows; a pane of a background tab only updates
    /// the strip (the activity dot and the bell).
    fn on_background_pty(&mut self, id: u32) -> Outcome {
        let Some(tab) = self.parked.get_mut(&id) else {
            return Outcome::handled();
        };
        tab.wake.store(false, Ordering::Release);
        let started = Instant::now();
        let slice = crate::platform::perf::feed_slice().unwrap_or(FEED_SLICE);
        let mut fed = 0;
        let mut ended = false;
        let mut more = false;
        loop {
            match tab.session.pty.output().try_recv() {
                Ok(chunk) => {
                    fed += chunk.len();
                    // Reply write errors mean the child is gone; see `send`.
                    let _ = tab.session.feed(&chunk);
                    if fed >= FEED_BUDGET || started.elapsed() >= slice {
                        more = true;
                        if !tab.wake.swap(true, Ordering::AcqRel) {
                            // SAFETY: plain call; posting to our own window.
                            unsafe { u32api::PostMessageW(self.hwnd, WM_PTY, id as usize, 0) };
                        }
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
        let exited = ended || tab.session.pty.wait_exit(Duration::ZERO);
        self.feed_more = more;
        self.finish_background(id, fed, exited)
    }

    /// What follows output of a pane that is not focused (`fed` bytes were just fed to it).
    pub(super) fn finish_background(&mut self, id: u32, fed: usize, exited: bool) -> Outcome {
        let visible = self.pane_rects.iter().any(|(p, _)| *p == id);
        let Some(tab) = self.parked.get_mut(&id) else {
            return Outcome::handled();
        };
        let grid = &mut tab.session.term.grid;
        let title_changed = std::mem::take(&mut grid.title_changed);
        // A pane nobody is typing into does not get to write to the clipboard.
        grid.clipboard_requests.clear();
        let (bells, sync) = (grid.bell_count, grid.modes.sync_output);
        let rang = bells != tab.bells_seen;
        if visible {
            tab.bells_seen = bells;
            if title_changed {
                self.mods_title(id);
            }
            self.deliver_alerts(id);
            if exited {
                return self.pane_exited(id);
            }
            return self.repaint_visible_pane(id, sync);
        }
        if title_changed {
            self.mods_title(id);
        }
        let key = self
            .tab_index_of_pane(id)
            .and_then(|i| self.key_at(i))
            .unwrap_or(0);
        let mut repaint = title_changed | self.deliver_alerts(id);
        if let Some(info) = self.info.get_mut(&key) {
            let started = info.created.elapsed() >= STARTUP_GRACE;
            if started && fed > 0 && !info.activity {
                info.activity = true;
                repaint = true;
                if cfg!(debug_assertions) {
                    eprintln!("rterm: tab activity: id={id}");
                }
            }
            if rang {
                if let Some(tab) = self.parked.get_mut(&id) {
                    tab.bells_seen = bells;
                }
                if started && !info.bell {
                    info.bell = true;
                    repaint = true;
                    if cfg!(debug_assertions) {
                        eprintln!("rterm: tab bell: id={id}");
                    }
                }
            }
        }
        if exited {
            return self.pane_exited(id);
        }
        if repaint {
            self.invalidate_strip();
        }
        Outcome {
            update: repaint,
            ..Outcome::handled()
        }
    }

    /// Runs `f` on the session of every tab, the active one first.
    pub(super) fn for_each_session(&mut self, mut f: impl FnMut(&mut Session)) {
        f(&mut self.session);
        for tab in self.parked.values_mut() {
            f(&mut tab.session);
        }
    }

    // ----- tab actions -----

    /// What a click on the strip's tab "x" or a middle click does.
    pub(super) fn close_tab_request(&mut self, index: usize) -> Outcome {
        if self.close_tab_at(index) {
            // The last tab: the window goes with it.
            // SAFETY: plain call; posting to our own window.
            unsafe { u32api::PostMessageW(self.hwnd, u32api::WM_CLOSE, 0, 0) };
        }
        Outcome {
            update: true,
            ..Outcome::handled()
        }
    }

    /// A tab-related key binding; `None` for any other action.
    pub(super) fn run_tab_action(
        &mut self,
        action: crate::core::config::Action,
    ) -> Option<Outcome> {
        use crate::core::config::Action;
        let active = self.tabs.active_index().unwrap_or(0);
        let outcome = |changed: bool| {
            Some(Outcome {
                update: changed,
                ..Outcome::handled()
            })
        };
        match action {
            Action::NewTab => {
                self.open_default_tab();
                outcome(true)
            }
            Action::NewTabProfile(n) => {
                self.open_profile_tab(n);
                outcome(true)
            }
            Action::CloseTab => Some(self.close_tab_request(active)),
            Action::NextTab => {
                let moved = self.switch_relative(1);
                outcome(moved)
            }
            Action::PrevTab => {
                let moved = self.switch_relative(-1);
                outcome(moved)
            }
            Action::MoveTabLeft => {
                let moved = self.move_active(-1);
                outcome(moved)
            }
            Action::MoveTabRight => {
                let moved = self.move_active(1);
                outcome(moved)
            }
            Action::SelectTab(n) => {
                let moved = select_target(n, self.tabs.len()).is_some_and(|i| self.switch_to(i));
                outcome(moved)
            }
            _ => None,
        }
    }

    /// A drag of a tab ended or was cancelled with `Esc`: puts the tab back where it started
    /// when `restore` is set.
    pub(super) fn end_tab_drag(&mut self, restore: bool) {
        let Some(drag) = self.chrome.drag.take() else {
            return;
        };
        if restore && self.tabs.move_tab(drag.index, drag.origin) {
            self.reveal_active_tab();
            self.log_tabs("moved");
        }
        self.invalidate_strip();
    }

    /// The hit that decides what a press at `x` starts: the tab body begins a drag.
    pub(super) fn begin_tab_press(&mut self, index: usize, x: i32) {
        let layout = self.strip_layout_now();
        let left = layout
            .tabs
            .iter()
            .find(|t| t.index == index)
            .map_or(x, |t| t.rect.x as i32);
        self.switch_to(index);
        // No other tab lights up under the pointer while this one is held.
        self.chrome.hover = Hit::None;
        self.chrome.drag = Some(frame::TabDrag {
            index,
            origin: index,
            press_x: x,
            grab_dx: x - left,
            x,
            started: false,
        });
    }

    /// Pointer motion while a tab is held: after a few pixels the tab follows the pointer and
    /// swaps places each time it crosses the centre of a neighbour.
    pub(super) fn drag_tab_to(&mut self, x: i32) {
        let Some(mut drag) = self.chrome.drag else {
            return;
        };
        let threshold = (4 * self.renderer.dpi() as i32 / 96).max(1);
        drag.x = x;
        if !drag.started && (x - drag.press_x).abs() >= threshold {
            drag.started = true;
        }
        if drag.started {
            let layout = self.strip_layout_now();
            let target = crate::core::chrome::drag_target(&layout, drag.index, x);
            if target != drag.index && self.tabs.move_tab(drag.index, target) {
                drag.index = target;
                // The press follows the tab to its new place.
                self.set_pressed(Some(Hit::Tab(target)));
                self.log_tabs("moved");
            }
            self.chrome.drag = Some(drag);
            self.reveal_active_tab();
        }
        self.chrome.drag = Some(drag);
        self.invalidate_strip();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_path_is_not_a_title() {
        let fallback = "PowerShell";
        for path in [
            r"C:\Program Files\PowerShell\7\pwsh.exe",
            r"C:\WINDOWS\system32\cmd.exe",
            r#""C:\Windows\System32\cmd.exe""#,
            "pwsh.exe",
            "",
            "   ",
        ] {
            assert_eq!(display_title(path, fallback), fallback, "{path:?}");
        }
        for title in [
            "~/repo",
            "cargo build",
            "Administrator: Windows PowerShell",
            "vim main.rs",
        ] {
            assert_eq!(display_title(title, fallback), title);
        }
        assert_eq!(display_title("  git  ", fallback), "git");
    }

    #[test]
    fn closing_hands_over_to_the_right_neighbour_else_the_left() {
        assert_eq!(neighbour_after_close(0, 1), None);
        assert_eq!(neighbour_after_close(0, 3), Some(1));
        assert_eq!(neighbour_after_close(1, 3), Some(2));
        assert_eq!(neighbour_after_close(2, 3), Some(1));
        assert_eq!(neighbour_after_close(0, 0), None);
    }

    #[test]
    fn tab_numbers_pick_a_tab_and_nine_is_the_last() {
        assert_eq!(select_target(1, 4), Some(0));
        assert_eq!(select_target(4, 4), Some(3));
        assert_eq!(select_target(5, 4), None);
        assert_eq!(select_target(9, 4), Some(3));
        assert_eq!(select_target(9, 1), Some(0));
        assert_eq!(select_target(9, 0), None);
        assert_eq!(select_target(0, 4), None);
    }
}
