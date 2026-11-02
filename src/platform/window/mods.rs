//! The mods in the window (docs/MODS.md, phase 2a): the host runs the enabled mods, the window
//! tells them what happens and carries out what they ask for. A child module of `window`, so it
//! shares the state.
//!
//! * Nothing happens while `[mods] enabled` is empty: `State::mods` stays `None`, no engine is
//!   loaded and no thread starts.
//! * Events go to the host only when some mod subscribed to their kind
//!   ([`ModsState::listens`]). The host's answers (requests and notices) are queued in order and
//!   carried out right after the event, one round at a time: a request that makes an event
//!   queues its own requests for the same round instead of running them inside the first.
//! * The mods folder has a watch thread of its own, which exists only while mods are enabled. A
//!   change there (after the quiet time) posts `WM_MODS`, and the mods are started again.
//!
//! Requests the window does not carry out are refused with a message; see `mods_request`.

use super::{Outcome, State, WM_MODS};
use crate::core::config::{self, KeyChord, Mods};
use crate::core::layout::Dir;
use crate::core::mods::actions::Action;
use crate::core::mods::events::{
    CommandEnd, Event, EventKind, KeyPress, PaneCwd, PaneRef, PaneSize, PaneTitle, SelectionChange,
    Verdict,
};
use crate::core::shellui::{self, Link, ShellEvent};
use crate::platform::clipboard;
use crate::platform::keyboard::{self, KeyEvent};
use crate::platform::mods::host::{Host, Notice, Options, Request};
use crate::platform::watch::Watcher;
use crate::sys::user32::{self as u32api, Hwnd};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

/// Requests and notices one round may carry out before the rest is dropped (a mod that keeps
/// asking for more would otherwise keep the window busy for good).
const ROUND_MAX: usize = 256;

/// Something to carry out, in the order the mods made it.
enum Job {
    /// A request, and whether a key press led to it (only a key press may open a link).
    Request { request: Request, gesture: bool },
    /// A message for the user.
    Notice(Notice),
}

/// The mods of one window: the host, the watch on their folder and the requests not yet carried
/// out. Dropping it shuts the mods down (their `shutdown` runs, their data is saved).
pub(super) struct ModsState {
    /// Watch threads on the mods folder and on each enabled mod's folder. A change posts
    /// `WM_MODS`. Dropped with the mods, which stops the threads.
    _watchers: Vec<Watcher>,
    host: Host,
    queue: VecDeque<Job>,
    /// A round is running: events raised by its requests add to the queue instead of nesting.
    draining: bool,
    /// `RTERM_MODS_LOG=1`: one line per request on stderr (the tests read them).
    log: bool,
}

/// Watches folder `dir` (not its subfolders) and posts `WM_MODS` to `hwnd` after each quiet
/// burst of changes there. `None` when the folder does not exist.
fn watch_folder(dir: &Path, hwnd: Hwnd) -> Option<Watcher> {
    let target = hwnd as usize;
    Watcher::start(&dir.join("mod.ini"), move || {
        // SAFETY: PostMessageW is thread-safe; a destroyed window just fails.
        unsafe { u32api::PostMessageW(target as Hwnd, WM_MODS, 0, 0) };
    })
    .ok()
}

impl ModsState {
    /// Starts the mods `names`: the host loads the engine and runs each mod's `startup`.
    fn start(names: &[String], hwnd: Hwnd) -> ModsState {
        let mut host = Host::new(Options::from_environment());
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        host.enable(&names);
        let log = std::env::var_os("RTERM_MODS_LOG").is_some_and(|v| v == "1");
        if log {
            eprintln!("rterm: mods: enabled {}", names.join(", "));
            if host.engine_loaded() {
                eprintln!("rterm: mods: engine loaded");
            }
        }
        // One watch per folder that matters: the mods folder (a mod added or removed) and each
        // enabled mod's folder (a file edited). The watcher only watches the folder of the path it
        // is given, so the path names a file that need not exist.
        let mods_dir = host.mods_dir().to_path_buf();
        let mut watchers = vec![watch_folder(&mods_dir, hwnd)];
        for name in &names {
            watchers.push(watch_folder(&mods_dir.join(name), hwnd));
        }
        let mut mods = ModsState {
            _watchers: watchers.into_iter().flatten().collect(),
            host,
            queue: VecDeque::new(),
            draining: false,
            log,
        };
        mods.collect(false);
        mods
    }

    /// Moves what the host has (requests and notices) to the queue.
    fn collect(&mut self, gesture: bool) {
        for request in self.host.take_requests() {
            self.queue.push_back(Job::Request { request, gesture });
        }
        for notice in self.host.take_notices() {
            self.queue.push_back(Job::Notice(notice));
        }
    }
}

impl State {
    /// Starts the enabled mods, once the first tab exists and before the other tabs of the
    /// command line open. With no mod enabled this returns at once.
    pub(super) fn mods_start(&mut self) {
        if self.config.mods.enabled.is_empty() {
            return;
        }
        crate::platform::session::record_shell_events(true);
        self.for_each_session(|session| session.watch.record = true);
        self.mods = Some(Box::new(ModsState::start(
            &self.config.mods.enabled,
            self.hwnd,
        )));
        if let Some(key) = self.tabs.active().map(|t| t.id()) {
            let pane = self.cur;
            self.mods_dispatch(Event::TabOpened(key), false);
            self.mods_dispatch(Event::PaneOpened(PaneRef { tab: key, pane }), false);
            self.mods_dispatch(Event::TabFocused(key), false);
            self.mods_dispatch(Event::PaneFocused(PaneRef { tab: key, pane }), false);
        }
        self.mods_drain();
    }

    /// Shuts the mods down and starts them again from their folder (`WM_MODS`, or a change of
    /// `[mods] enabled`). The old host goes first, so its `shutdown` runs before the new `startup`.
    pub(super) fn mods_restart(&mut self) {
        self.mods = None;
        self.mods_start();
    }

    /// `WM_MODS`: a file in the mods folder changed.
    pub(super) fn on_mods_changed(&mut self) -> Outcome {
        if self.config.mods.enabled.is_empty() {
            return Outcome::handled();
        }
        eprintln!(
            "rterm: mods: reloading {}",
            self.config.mods.enabled.join(", ")
        );
        self.mods_restart();
        Outcome::handled()
    }

    /// The config was reloaded: a new `[mods] enabled` restarts the mods, anything else is
    /// announced with `config_reloaded`.
    pub(super) fn mods_config_changed(&mut self, old: &Mods) {
        if self.config.mods.enabled != old.enabled {
            self.mods_restart();
        } else {
            self.mods_dispatch(Event::ConfigReloaded, false);
        }
    }

    /// Saves the mods' data now (focus lost). Nothing is written when nothing changed.
    pub(super) fn mods_flush(&mut self) {
        if let Some(mods) = self.mods.as_mut() {
            mods.host.flush();
        }
    }

    /// Whether a mod listens to `kind`. Callers check this before they build an event whose
    /// fields cost something (strings).
    pub(super) fn mods_listens(&self, kind: EventKind) -> bool {
        self.mods.as_ref().is_some_and(|m| m.host.listens(kind))
    }

    /// Passes `event` to the mods that subscribed to it, then carries out what they asked for.
    /// `gesture`: the event is a key press (the only gesture that lets a mod open a link).
    pub(super) fn mods_dispatch(&mut self, event: Event, gesture: bool) -> Verdict {
        let Some(mods) = self.mods.as_mut() else {
            return Verdict::Pass;
        };
        if !mods.host.listens(event.kind()) {
            return Verdict::Pass;
        }
        if mods.log {
            eprintln!("rterm: mods: event {}", event.kind().name());
        }
        let verdict = mods.host.dispatch(&event);
        mods.collect(gesture);
        self.mods_drain();
        verdict
    }

    /// Carries out the queued jobs, in order, unless a round is already running (then that round
    /// picks them up).
    fn mods_drain(&mut self) {
        let Some(mods) = self.mods.as_mut() else {
            return;
        };
        if mods.draining {
            return;
        }
        mods.draining = true;
        let mut done = 0;
        while let Some(job) = self.mods.as_mut().and_then(|m| m.queue.pop_front()) {
            done += 1;
            if done > ROUND_MAX {
                if let Some(mods) = self.mods.as_mut() {
                    mods.queue.clear();
                }
                eprintln!(
                    "rterm: mods: more than {ROUND_MAX} requests at once, the rest is dropped"
                );
                break;
            }
            match job {
                Job::Notice(notice) => {
                    eprintln!("rterm: mods: {}: {}", notice.mod_name, notice.message);
                    self.mods_attention();
                }
                Job::Request { request, gesture } => self.mods_request(request, gesture),
            }
        }
        if let Some(mods) = self.mods.as_mut() {
            mods.draining = false;
            mods.host.flush();
        }
    }

    /// Something the user should notice from a mod: the taskbar button flashes while the window
    /// is not in front (the window has no toast; this is its notification).
    fn mods_attention(&mut self) {
        if !self.focused {
            self.flash_taskbar();
        }
        self.invalidate_strip();
    }

    /// Carries out one request of mod `request.mod_name`, after the host checked its permissions.
    fn mods_request(&mut self, request: Request, gesture: bool) {
        let who = request.mod_name;
        match request.action {
            Action::RunAction(name) => self.mods_run_action(&who, &name),
            Action::SendText { pane, text } => self.mods_send_text(&who, pane, &text),
            Action::OpenTab { profile, cwd } => self.mods_open_tab(&who, profile, cwd),
            Action::Split { vertical } => {
                let dir = if vertical {
                    Dir::Vertical
                } else {
                    Dir::Horizontal
                };
                self.split_with(dir, None);
                self.mods_done(&who, "split");
            }
            Action::SetTitle { tab, title } => self.mods_set_title(&who, tab, &title),
            Action::Notify(text) => {
                self.mods_done(&who, &format!("notify {text}"));
                self.mods_attention();
            }
            Action::CopyText(text) => match clipboard::set_text(self.hwnd, &text) {
                Ok(()) => self.mods_done(&who, "copy_text"),
                Err(e) => self.mods_refuse(&who, "copy_text", &e.to_string()),
            },
            Action::OpenUrl(url) => self.mods_open_url(&who, &url, gesture),
            Action::SetStatusSegment { .. }
            | Action::DecorateTab { .. }
            | Action::RegisterPaletteEntry { .. }
            | Action::RegisterKeybinding { .. }
            | Action::RegisterSetting(_) => {
                self.mods_refuse(&who, "request", "not part of this version of the mod API");
            }
        }
    }

    fn mods_run_action(&mut self, who: &str, name: &str) {
        let action = match config::parse_action(name) {
            Ok(action) => action,
            Err(why) => return self.mods_refuse(who, &format!("run_action {name}"), &why),
        };
        if self.run_action(action).is_none() {
            return self.mods_refuse(who, &format!("run_action {name}"), "not here");
        }
        self.mods_done(who, &format!("run_action {name}"));
        self.invalidate_strip();
        self.invalidate_dirty();
    }

    fn mods_send_text(&mut self, who: &str, pane: u32, text: &str) {
        if pane == self.cur {
            self.send_user_input(text.as_bytes());
        } else if let Some(other) = self.parked.get_mut(&pane) {
            let _ = other.session.pty.write_input(text.as_bytes());
        } else {
            return self.mods_refuse(who, "send_text", &format!("no pane {pane}"));
        }
        self.mods_done(who, &format!("send_text pane={pane} bytes={}", text.len()));
    }

    fn mods_open_tab(&mut self, who: &str, profile: Option<String>, cwd: Option<String>) {
        let entries = self.profile_entries();
        let entry = match &profile {
            None => None,
            Some(name) => match entries.iter().find(|e| &e.name == name) {
                Some(entry) => Some(entry),
                None => return self.mods_refuse(who, "open_tab", &format!("no profile {name}")),
            },
        };
        let mut spec = self.plan_tab(entry);
        if let Some(cwd) = cwd {
            spec.cwd = Some(PathBuf::from(cwd));
        }
        match self.open_tab(&spec, true) {
            Ok(()) => self.mods_done(who, "open_tab"),
            Err(e) => self.mods_refuse(who, "open_tab", &e.to_string()),
        }
    }

    fn mods_set_title(&mut self, who: &str, tab: u32, title: &str) {
        let Some(index) = self.tabs.tabs().iter().position(|t| t.id() == tab) else {
            return self.mods_refuse(who, "set_title", &format!("no tab {tab}"));
        };
        self.tabs.set_title(index, title);
        self.apply_window_title();
        self.invalidate_strip();
        self.mods_done(who, "set_title");
    }

    fn mods_open_url(&mut self, who: &str, url: &str, gesture: bool) {
        if !gesture {
            return self.mods_refuse(who, "open_url", "only after a key press");
        }
        match shellui::classify_uri(url) {
            Some(Link::Open(text)) => self.shell_open("url", &text, None),
            Some(Link::OpenPath(path)) => self.shell_open("path", &path, None),
            _ => return self.mods_refuse(who, "open_url", "not a link the terminal opens"),
        }
        self.mods_done(who, "open_url");
    }

    /// A request was carried out (logged when `RTERM_MODS_LOG=1`).
    fn mods_done(&self, who: &str, what: &str) {
        if self.mods.as_ref().is_some_and(|m| m.log) {
            eprintln!("rterm: mods: {who}: {what}");
        }
    }

    /// A request was not carried out. Always on stderr: a refused request is worth a look.
    fn mods_refuse(&self, who: &str, what: &str, why: &str) {
        eprintln!("rterm: mods: {who}: refused {what}: {why}");
    }

    // ----- events from the window -----

    /// The key handlers of the mods see a press before the terminal does. True when one of them
    /// consumed it, so the key goes nowhere.
    pub(super) fn mods_key(&mut self, ev: &KeyEvent) -> bool {
        if ev.flags.released || !self.mods_listens(EventKind::Key) {
            return false;
        }
        let Some(key) = keyboard::chord_key(ev.vk) else {
            return false;
        };
        let chord = KeyChord {
            ctrl: ev.mods.ctrl,
            alt: ev.mods.alt,
            shift: ev.mods.shift,
            key,
        };
        let pane = self.cur;
        self.mods_dispatch(Event::Key(KeyPress { pane, chord }), true) == Verdict::Consume
    }

    /// The selection of the focused pane changed since `before` (checked around each message).
    pub(super) fn mods_selection(&mut self, before: bool) {
        let now = self.selection.is_active();
        if now == before || !self.mods_listens(EventKind::SelectionChanged) {
            return;
        }
        let pane = self.cur;
        let tab = self.tab_key_of(pane);
        self.mods_dispatch(
            Event::SelectionChanged(SelectionChange {
                pane,
                tab,
                active: now,
            }),
            false,
        );
    }

    /// The title of pane `pane` changed (OSC 0 or 2).
    pub(super) fn mods_title(&mut self, pane: u32) {
        if !self.mods_listens(EventKind::TitleChanged) {
            return;
        }
        let Some(title) = self.with_pane_grid(pane, |grid| grid.title.clone()) else {
            return;
        };
        let tab = self.tab_key_of(pane);
        self.mods_dispatch(Event::TitleChanged(PaneTitle { pane, tab, title }), false);
    }

    /// The shell and the program of pane `pane` said things since the window last looked.
    pub(super) fn mods_shell(&mut self, pane: u32, events: Vec<ShellEvent>) {
        if events.is_empty() || self.mods.is_none() {
            return;
        }
        let tab = self.tab_key_of(pane);
        for event in events {
            let event = match event {
                ShellEvent::Started => Event::CommandStarted(PaneRef { tab, pane }),
                ShellEvent::Ended { exit, took } => Event::CommandFinished(CommandEnd {
                    pane,
                    tab,
                    exit_code: exit,
                    duration_ms: u64::try_from(took.as_millis()).unwrap_or(u64::MAX),
                }),
                ShellEvent::Bell => Event::Bell(PaneRef { tab, pane }),
                ShellEvent::Cwd => {
                    match self.with_pane_grid(pane, |grid| grid.cwd.clone()).flatten() {
                        Some(cwd) => Event::CwdChanged(PaneCwd { pane, tab, cwd }),
                        None => continue,
                    }
                }
            };
            self.mods_dispatch(event, false);
        }
    }

    /// The panes of a tab that was just laid out changed size (`changed`: pane, cols, rows).
    pub(super) fn mods_resized(&mut self, changed: &[(u32, usize, usize)]) {
        if changed.is_empty() || !self.mods_listens(EventKind::Resize) {
            return;
        }
        for &(pane, cols, rows) in changed {
            let tab = self.tab_key_of(pane);
            let size = PaneSize {
                pane,
                tab,
                cols: u16::try_from(cols).unwrap_or(u16::MAX),
                rows: u16::try_from(rows).unwrap_or(u16::MAX),
            };
            self.mods_dispatch(Event::Resize(size), false);
        }
    }

    /// The id of the tab that holds pane `pane` (0 when there is none).
    pub(super) fn tab_key_of(&self, pane: u32) -> u32 {
        self.tab_index_of_pane(pane)
            .and_then(|i| self.key_at(i))
            .unwrap_or(0)
    }

    /// Runs `read` on the grid of pane `pane`, focused or parked.
    fn with_pane_grid<R>(
        &self,
        pane: u32,
        read: impl FnOnce(&crate::core::grid::Grid) -> R,
    ) -> Option<R> {
        if pane == self.cur {
            return Some(read(&self.session.term.grid));
        }
        self.parked
            .get(&pane)
            .map(|parked| read(&parked.session.term.grid))
    }
}
