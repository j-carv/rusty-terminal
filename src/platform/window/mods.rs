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
//! * What a mod asks and needs answered at once (`rusty.tab.*`, `rusty.pane.*`, the clipboard:
//!   `mods_api.rs`) is answered while the call into the mods runs. The host is lent out of
//!   [`ModsState`] for that call, so nothing can call into the mods from inside it: an event
//!   raised by an answer (a tab the mod opened) waits in the backlog until the call returns.
//!
//! Requests the window does not carry out are refused with a message; see `mods_request`.

use super::{Outcome, State, WM_MODS};
use crate::core::config::{self, Config, KeyChord};
use crate::core::mods::actions::Action;
use crate::core::mods::events::{
    CommandEnd, Event, EventKind, KeyPress, PaneCwd, PaneRef, PaneSize, PaneTitle, SelectionChange,
    Verdict,
};
use crate::core::mods::status::Segment;
use crate::core::shellui::ShellEvent;
use crate::platform::keyboard::{self, KeyEvent};
use crate::platform::mods::host::{Ask, Host, Notice, Options, Request};
use crate::platform::watch::Watcher;
use crate::sys::user32::{self as u32api, Hwnd};
use std::collections::VecDeque;
use std::path::Path;

/// Requests and notices one round may carry out before the rest is dropped (a mod that keeps
/// asking for more would otherwise keep the window busy for good).
const ROUND_MAX: usize = 256;

/// A key a mod bound: the chord, the mod, and the callback to run.
pub(super) struct Bind {
    pub chord: KeyChord,
    pub who: String,
    pub callback: u32,
}

/// An entry a mod added to the command palette.
pub(super) struct PaletteEntry {
    pub who: String,
    pub id: String,
    pub title: String,
    pub callback: u32,
}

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
    /// `None` while a call into the mods runs (see [`State::mods_call`]).
    host: Option<Host>,
    /// The event kinds some mod listens to (the host's mask, kept for while it is lent).
    mask: u64,
    /// Events raised while a call into the mods ran.
    backlog: Vec<Event>,
    /// The call that runs started from something the user did: a key press, a key a mod bound
    /// or a palette entry (the gesture `rusty.open_url` needs).
    pub(super) gesture: bool,
    /// The keys the mods bound (`rusty.keys.bind`).
    pub(super) binds: Vec<Bind>,
    /// The entries the mods added to the command palette (`rusty.ui.palette.add`).
    pub(super) palette: Vec<PaletteEntry>,
    /// The segments the mods put in the status bar (`rusty.ui.status.segment`).
    pub(super) status: Vec<Segment>,
    /// The folder of the mods (each mod is in a folder of its name), for `rusty.fs`.
    pub(super) mods_dir: std::path::PathBuf,
    /// What the command palette last listed of `palette`: the mod and callback of each row.
    offered: Vec<(String, u32)>,
    /// `TIMER_MODS` is set.
    timer: bool,
    queue: VecDeque<Job>,
    /// A round is running: events raised by its requests add to the queue instead of nesting.
    draining: bool,
    /// `RTERM_MODS_LOG=1`: one line per request on stderr (the tests read them).
    pub(super) log: bool,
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
    /// The mods `names`, not started yet: their host and the watches on their folders.
    fn new(names: &[String], hwnd: Hwnd) -> ModsState {
        let host = Host::new(Options::from_environment());
        let log = std::env::var_os("RTERM_MODS_LOG").is_some_and(|v| v == "1");
        // One watch per folder that matters: the mods folder (a mod added or removed) and each
        // enabled mod's folder (a file edited). The watcher only watches the folder of the path it
        // is given, so the path names a file that need not exist.
        let mods_dir = host.mods_dir().to_path_buf();
        let mut watchers = vec![watch_folder(&mods_dir, hwnd)];
        for name in names {
            watchers.push(watch_folder(&mods_dir.join(name), hwnd));
        }
        ModsState {
            _watchers: watchers.into_iter().flatten().collect(),
            host: Some(host),
            mask: 0,
            backlog: Vec::new(),
            gesture: false,
            binds: Vec::new(),
            palette: Vec::new(),
            status: Vec::new(),
            mods_dir: mods_dir.clone(),
            offered: Vec::new(),
            timer: false,
            queue: VecDeque::new(),
            draining: false,
            log,
        }
    }

    /// Moves what the host has (requests and notices) to the queue.
    fn collect(&mut self, gesture: bool) {
        let Some(host) = self.host.as_mut() else {
            return;
        };
        for request in host.take_requests() {
            self.queue.push_back(Job::Request { request, gesture });
        }
        for notice in host.take_notices() {
            self.queue.push_back(Job::Notice(notice));
        }
    }

    fn listens(&self, kind: EventKind) -> bool {
        self.mask & (1u64 << (kind as u8)) != 0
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
        let names = self.config.mods.enabled.clone();
        let settings = self.config.mod_settings.clone();
        self.mods = Some(Box::new(ModsState::new(&names, self.hwnd)));
        let loaded = self.mods_call(false, |host, ask| {
            let list: Vec<&str> = names.iter().map(String::as_str).collect();
            host.enable_with(&list, &settings, ask);
            host.engine_loaded()
        });
        if self.mods.as_ref().is_some_and(|m| m.log) {
            eprintln!("rterm: mods: enabled {}", names.join(", "));
            if loaded == Some(true) {
                eprintln!("rterm: mods: engine loaded");
            }
        }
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
        self.tab_decor_clear_all();
        self.mods_start();
        self.status_sync();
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
    /// announced with `config_reloaded`, after the mods got the new values of their settings.
    pub(super) fn mods_config_changed(&mut self, old: &Config) {
        if self.config.mods.enabled != old.mods.enabled {
            return self.mods_restart();
        }
        let settings = &self.config.mod_settings;
        if let Some(host) = self.mods.as_mut().and_then(|m| m.host.as_mut()) {
            if *settings != old.mod_settings {
                host.set_settings(settings);
            }
        }
        self.mods_dispatch(Event::ConfigReloaded, false);
    }

    /// Saves the mods' data now (focus lost). Nothing is written when nothing changed.
    pub(super) fn mods_flush(&mut self) {
        if let Some(host) = self.mods.as_mut().and_then(|m| m.host.as_mut()) {
            host.flush();
        }
    }

    /// Whether a mod listens to `kind`. Callers check this before they build an event whose
    /// fields cost something (strings).
    pub(super) fn mods_listens(&self, kind: EventKind) -> bool {
        self.mods.as_ref().is_some_and(|m| m.listens(kind))
    }

    /// Runs `run` with the host lent out of the state, so that what the mods ask meanwhile is
    /// answered by [`State::mods_answer`] with the whole window at hand. `None` when there are
    /// no mods or a call already runs. Afterwards the host's requests are queued and the events
    /// the answers raised are passed on.
    fn mods_call<R>(
        &mut self,
        gesture: bool,
        run: impl FnOnce(&mut Host, &mut Ask) -> R,
    ) -> Option<R> {
        let mods = self.mods.as_mut()?;
        let mut host = mods.host.take()?;
        mods.gesture = gesture;
        let result = run(&mut host, &mut |who, name, args| {
            self.mods_answer(who, name, args)
        });
        // Without the state the host is dropped here, which shuts the mods down.
        let mods = self.mods.as_mut()?;
        mods.mask = host.mask();
        mods.host = Some(host);
        mods.gesture = false;
        mods.collect(gesture);
        for event in std::mem::take(&mut mods.backlog) {
            self.mods_dispatch(event, false);
        }
        self.mods_arm_timer();
        Some(result)
    }

    /// Sets `TIMER_MODS` for the next timer a mod has, or stops it when there is none. With the
    /// window not in front only the timers marked `background` count: the others wait, and
    /// run once when the window is back.
    pub(super) fn mods_arm_timer(&mut self) {
        let (hwnd, focused) = (self.hwnd, self.mods_in_front());
        let Some(mods) = self.mods.as_mut() else {
            return;
        };
        let Some(host) = mods.host.as_mut() else {
            return;
        };
        let (all, background) = host.timers();
        match if focused { all } else { background } {
            Some(wait) => {
                let ms = u32::try_from(wait).unwrap_or(u32::MAX).max(1);
                super::set_timer(hwnd, super::TIMER_MODS, ms);
                mods.timer = true;
            }
            None if mods.timer => {
                super::kill_timer(hwnd, super::TIMER_MODS);
                mods.timer = false;
            }
            None => {}
        }
    }

    /// The window has the focus and is not minimized: every timer of the mods runs.
    fn mods_in_front(&self) -> bool {
        // SAFETY: plain call on our own window.
        self.focused && unsafe { u32api::IsIconic(self.hwnd) } == 0
    }

    /// `TIMER_MODS`: the timers that are due run, and the next one is awaited.
    pub(super) fn on_mods_timer(&mut self) -> Outcome {
        super::kill_timer(self.hwnd, super::TIMER_MODS);
        if let Some(mods) = self.mods.as_mut() {
            mods.timer = false;
        }
        let focused = self.mods_in_front();
        self.mods_call(false, |host, ask| host.tick_with(focused, ask));
        self.mods_drain();
        Outcome::handled()
    }

    /// Runs callback `callback` of mod `who` as something the user did. False when it is gone.
    pub(super) fn mods_invoke(&mut self, who: &str, callback: u32) -> bool {
        let ran = self.mods_call(true, |host, ask| host.invoke_with(who, callback, ask));
        self.mods_drain();
        ran == Some(true)
    }

    /// The entries of the mods for the command palette, as "mod: title". What each one runs is
    /// kept for [`State::mods_palette_run`].
    pub(super) fn mods_palette_rows(&mut self) -> Vec<String> {
        let Some(mods) = self.mods.as_mut() else {
            return Vec::new();
        };
        mods.offered = mods
            .palette
            .iter()
            .map(|e| (e.who.clone(), e.callback))
            .collect();
        let row = |e: &PaletteEntry| format!("{}: {}", e.who, e.title);
        mods.palette.iter().map(row).collect()
    }

    /// Row `index` of the mods' entries was picked in the command palette.
    pub(super) fn mods_palette_run(&mut self, index: usize) {
        let picked = self
            .mods
            .as_ref()
            .and_then(|m| m.offered.get(index).cloned());
        let Some((who, callback)) = picked else {
            return;
        };
        if !self.mods_invoke(&who, callback) {
            // The mod stopped since it added the entry: the entry goes.
            if let Some(mods) = self.mods.as_mut() {
                mods.palette
                    .retain(|e| !(e.who == who && e.callback == callback));
            }
        }
        self.invalidate_strip();
        self.invalidate_dirty();
    }

    /// Passes `event` to the mods that subscribed to it, then carries out what they asked for.
    /// `gesture`: the event is a key press (the only gesture that lets a mod open a link).
    pub(super) fn mods_dispatch(&mut self, event: Event, gesture: bool) -> Verdict {
        let Some(mods) = self.mods.as_mut() else {
            return Verdict::Pass;
        };
        if !mods.listens(event.kind()) {
            return Verdict::Pass;
        }
        if mods.host.is_none() {
            // A call into the mods runs: the event waits for it to return.
            if mods.backlog.len() < ROUND_MAX {
                mods.backlog.push(event);
            }
            return Verdict::Pass;
        }
        if mods.log {
            eprintln!("rterm: mods: event {}", event.kind().name());
        }
        let verdict = self.mods_call(gesture, |host, ask| host.dispatch_with(&event, ask));
        self.mods_drain();
        verdict.unwrap_or(Verdict::Pass)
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
            if let Some(host) = mods.host.as_mut() {
                host.flush();
            }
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
    fn mods_request(&mut self, request: Request, _gesture: bool) {
        let who = request.mod_name;
        match request.action {
            Action::RunAction(name) => self.mods_run_action(&who, &name),
            Action::SendText { pane, text } => self.mods_send_text(&who, pane, &text),
            Action::Notify(text) => {
                self.mods_done(&who, &format!("notify {text}"));
                self.toast_show(&who, &text);
                self.mods_attention();
            }
            // The host API (dll/exports.rs) sends only the three kinds above; the bridge turns
            // anything else into a notice, so these are refused here as well.
            _ => self.mods_refuse(&who, "request", "not part of this version of the mod API"),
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

    /// Pane 0 is the focused one (the mod named none).
    fn mods_send_text(&mut self, who: &str, pane: u32, text: &str) {
        let pane = if pane == 0 { self.cur } else { pane };
        if pane == self.cur {
            self.send_user_input(text.as_bytes());
        } else if let Some(other) = self.parked.get_mut(&pane) {
            let _ = other.session.pty.write_input(text.as_bytes());
        } else {
            return self.mods_refuse(who, "send_text", &format!("no pane {pane}"));
        }
        self.mods_done(who, &format!("send_text pane={pane} bytes={}", text.len()));
    }

    /// A request was carried out (logged when `RTERM_MODS_LOG=1`).
    pub(super) fn mods_done(&self, who: &str, what: &str) {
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
        let bound = self.mods.as_ref().is_some_and(|m| !m.binds.is_empty());
        if ev.flags.released || !(bound || self.mods_listens(EventKind::Key)) {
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
        if self.mods_dispatch(Event::Key(KeyPress { pane, chord }), true) == Verdict::Consume {
            return true;
        }
        self.mods_bound_key(chord)
    }

    /// Runs the function a mod bound to `chord`, if one did. True when the key is used up.
    fn mods_bound_key(&mut self, chord: KeyChord) -> bool {
        let bound = self.mods.as_ref().and_then(|mods| {
            let bind = mods.binds.iter().find(|b| b.chord == chord)?;
            Some((bind.who.clone(), bind.callback))
        });
        let Some((who, callback)) = bound else {
            return false;
        };
        if self.mods_invoke(&who, callback) {
            return true;
        }
        // The mod stopped since it bound the key: the key is free again.
        if let Some(mods) = self.mods.as_mut() {
            mods.binds.retain(|b| b.chord != chord);
        }
        false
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
    pub(super) fn with_pane_grid<R>(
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
