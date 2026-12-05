//! The mod host: loads the engine when a mod is enabled, runs each mod in its own VM, routes
//! events to the handlers each mod subscribed, and collects what the mods ask the terminal to do.
//!
//! Everything runs on the thread that owns the window. Nothing here starts a thread or a timer:
//! the window calls [`Host::dispatch`] for events and [`Host::take_requests`] and
//! [`Host::take_notices`] to pick up results. With no mod enabled, nothing is loaded at all.
//!
//! Failures never reach the window as panics. A mod that runs past its time budget or memory
//! cap, or that keeps failing, is disabled and reported as a [`Notice`]; the other mods go on.
//!
//! Rules that come from the engine's header: a host function must not call back into its own
//! VM, so `rusty.off` only queues a handle release and [`Host`] performs it after the call.
//!
//! What only the window knows or can do (tabs, panes, their text, the clipboard) is asked for
//! while the call runs, through the function the window passes with each `rm_call` ([`Exe`],
//! [`ask`]). The window answers at once and never calls back into this DLL meanwhile.

use super::luau::{self as ffi, Engine, Failure, HostFn, Vm};
use crate::core::mods::actions::{Action, Permission, Permissions, Refusal};
use crate::core::mods::color::ModColor;
use crate::core::mods::env::{self, Clock};
use crate::core::mods::events::{Event, EventKind, PaneId, Subscriptions, Verdict};
use crate::core::mods::limits::{
    ErrorWindow, RateLimit, ACTION_QUEUE_MAX, CODE_MAX, HANDLERS_MAX, LOG_PER_SECOND,
    NOTIFY_PER_SECOND,
};
use crate::core::mods::manifest::{self, Manifest};
use crate::core::mods::settings::Setting;
use crate::core::mods::status;
use crate::core::mods::store::{Store, StoreError, Value as StoredValue};
use crate::core::mods::value::{self, Value};
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

/// Host function ids: the numbers `rl_register` gives each path. The engine's own ids follow.
const ON: u32 = 1;
const OFF: u32 = 2;
const LOG: u32 = 3;
const API_VERSION: u32 = 4;
const MOD_INFO: u32 = 5;
const STORE_GET: u32 = 6;
const STORE_SET: u32 = 7;
const STORE_DELETE: u32 = 8;
const STORE_KEYS: u32 = 9;
const ACTION: u32 = 10;
const NOTIFY: u32 = 11;
const SEND_TEXT: u32 = 12;
const TIME_NOW: u32 = 13;
const TIME_FORMAT: u32 = 14;
const OS_NAME: u32 = 15;
const OS_HOME: u32 = 16;
const ENV: u32 = 17;
const PATH_JOIN: u32 = 18;
const PATH_BASENAME: u32 = 19;
const PATH_DIRNAME: u32 = 20;
const STR_WIDTH: u32 = 21;
const STR_TRUNCATE: u32 = 22;
const SETTINGS_GET: u32 = 23;
const API_HAS: u32 = 24;
const TIMER_AFTER: u32 = 25;
const TIMER_EVERY: u32 = 26;
const TIMER_CANCEL: u32 = 27;
const KEYS_BIND: u32 = 28;
const KEYS_UNBIND: u32 = 29;
const PALETTE_ADD: u32 = 30;
const PALETTE_REMOVE: u32 = 31;
const STATUS_SEGMENT: u32 = 32;
const STATUS_REMOVE: u32 = 33;
const TAB_DECORATE: u32 = 34;
const TAB_CLEAR: u32 = 35;

/// The most timers, key bindings and palette entries one mod may hold.
const TIMERS_MAX: usize = 64;
const KEYS_MAX: usize = 32;
const PALETTE_MAX: usize = 64;
/// The shortest period of `rusty.timer.every` and the longest wait of either timer, in ms.
const TIMER_EVERY_MIN: f64 = 250.0;
const TIMER_MAX: f64 = 86_400_000.0;
/// The most characters of a palette entry's title, and bytes of its id.
const PALETTE_TITLE_MAX: usize = 80;
const PALETTE_ID_MAX: usize = 64;
/// The first id of [`WINDOW_API`]; entry `n` of it has id `WINDOW + n`.
const WINDOW: u32 = 100;

/// Ids the engine calls the host with (`RL_HOST_REQUIRE`, `RL_HOST_PRINT`, `RL_HOST_WARN`).
const REQUIRE: u32 = 0xFFFF_FFF0;
const PRINT: u32 = 0xFFFF_FFF1;
const WARN: u32 = 0xFFFF_FFF2;

/// The API a mod sees, as dotted paths and their ids. Every path is a function.
const API: [(&str, u32); 35] = [
    ("rusty.on", ON),
    ("rusty.off", OFF),
    ("rusty.log", LOG),
    ("rusty.api.version", API_VERSION),
    ("rusty.mod.info", MOD_INFO),
    ("rusty.store.get", STORE_GET),
    ("rusty.store.set", STORE_SET),
    ("rusty.store.delete", STORE_DELETE),
    ("rusty.store.keys", STORE_KEYS),
    ("rusty.action", ACTION),
    ("rusty.notify", NOTIFY),
    ("rusty.pane.send_text", SEND_TEXT),
    ("rusty.time.now", TIME_NOW),
    ("rusty.time.format", TIME_FORMAT),
    ("rusty.os.name", OS_NAME),
    ("rusty.os.home", OS_HOME),
    ("rusty.env", ENV),
    ("rusty.path.join", PATH_JOIN),
    ("rusty.path.basename", PATH_BASENAME),
    ("rusty.path.dirname", PATH_DIRNAME),
    ("rusty.str.width", STR_WIDTH),
    ("rusty.str.truncate", STR_TRUNCATE),
    ("rusty.settings.get", SETTINGS_GET),
    ("rusty.api.has", API_HAS),
    ("rusty.timer.after", TIMER_AFTER),
    ("rusty.timer.every", TIMER_EVERY),
    ("rusty.timer.cancel", TIMER_CANCEL),
    ("rusty.keys.bind", KEYS_BIND),
    ("rusty.keys.unbind", KEYS_UNBIND),
    ("rusty.ui.palette.add", PALETTE_ADD),
    ("rusty.ui.palette.remove", PALETTE_REMOVE),
    ("rusty.ui.status.segment", STATUS_SEGMENT),
    ("rusty.ui.status.remove", STATUS_REMOVE),
    ("rusty.ui.tab.decorate", TAB_DECORATE),
    ("rusty.ui.tab.clear", TAB_CLEAR),
];

/// The functions the window answers (`platform/window/mods_api.rs`): the name after `rusty.`,
/// which is also the name the window gets, and the permission the call needs. The arguments
/// go as the mod gave them; the window checks them.
const WINDOW_API: [(&str, Option<Permission>); 23] = [
    ("tab.open", Some(Permission::Spawn)),
    ("tab.close", None),
    ("tab.focus", None),
    ("tab.set_title", None),
    ("tab.list", None),
    ("tab.focused", None),
    ("pane.split", Some(Permission::Spawn)),
    ("pane.close", None),
    ("pane.focus", None),
    ("pane.focused", None),
    ("pane.list", None),
    ("pane.info", None),
    ("pane.text", Some(Permission::PaneText)),
    ("pane.last_output", Some(Permission::PaneText)),
    ("pane.selection", Some(Permission::PaneText)),
    ("os.cwd", None),
    ("clipboard.get", Some(Permission::Clipboard)),
    ("clipboard.set", Some(Permission::Clipboard)),
    ("open_url", None),
    ("search.open", None),
    ("fs.read", Some(Permission::FsRead)),
    ("fs.kind", Some(Permission::FsRead)),
    ("fs.find_up", Some(Permission::FsRead)),
];

/// Every function of the API, as `rusty.` paths (the tests and `rusty.api.has` read it).
pub fn api_paths() -> Vec<String> {
    let own = API.iter().map(|(path, _)| (*path).to_string());
    let window = WINDOW_API.iter().map(|(name, _)| format!("rusty.{name}"));
    own.chain(window).collect()
}

/// The window's function for the call in progress: `call(user, input, len, &out, &out_len)`
/// returns 0 with an encoded value in `out`, or 1 with a message. `input` is an encoded list
/// `[mod, function, arguments]`. `out` stays valid until the next call of it.
pub type ExeFn =
    unsafe extern "C" fn(*mut c_void, *const u8, usize, *mut *const u8, *mut usize) -> i32;

#[derive(Clone, Copy)]
pub struct Exe {
    pub call: ExeFn,
    pub user: *mut c_void,
}

/// Where the function of the call in progress is kept; empty between calls.
pub type ExeLink = Rc<Cell<Option<Exe>>>;

const MB: usize = 1024 * 1024;
const ENGINE_FILE: &str = "rusty-luau.dll";
const STORE_FILE: &str = "store.txt";
const LOG_FILE: &str = "mods.log";

/// Where the host finds mods, the engine and the log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    /// One folder per mod: `%APPDATA%\Rusty\mods`.
    pub mods_dir: PathBuf,
    /// `%LOCALAPPDATA%\Rusty\mod-data`: one folder per mod, with its `store.txt`.
    /// `None` keeps the stores in memory only (nothing is saved).
    pub data_dir: Option<PathBuf>,
    /// `%LOCALAPPDATA%\Rusty\mods.log`; `None` writes no log.
    pub log_path: Option<PathBuf>,
    /// The engine to load, instead of searching for it (tests use this).
    pub engine_path: Option<PathBuf>,
}

/// Where the engine is looked for, in order: next to `rterm.exe`, then in `%LOCALAPPDATA%\Rusty`.
pub fn engine_candidates(exe_dir: Option<&Path>, local_data: Option<&Path>) -> Vec<PathBuf> {
    exe_dir
        .into_iter()
        .chain(local_data)
        .map(|dir| dir.join(ENGINE_FILE))
        .collect()
}

/// Something a mod asked the terminal to do, already checked against the mod's permissions.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub mod_name: String,
    pub action: Action,
}

/// A message about a mod for the user: a mod was disabled, or its data was set aside.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub mod_name: String,
    pub message: String,
}

/// What the settings screen shows for one mod.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModStatus {
    pub name: String,
    pub version: String,
    pub active: bool,
    /// Why the mod is not running, when it is not.
    pub reason: Option<String>,
}

/// The mods the host runs, and the engine they share.
pub struct Host {
    options: Options,
    engine: Option<Rc<Engine>>,
    started: Instant,
    mods: Vec<Slot>,
    subs: Subscriptions,
    notices: Vec<Notice>,
    /// Requests of mods that were stopped before the window collected them. They were checked
    /// when they were made, so they still go out.
    orphaned: Vec<Request>,
    exe: ExeLink,
    /// `[mods.<name>]` of the config: `(mod, key, text)`.
    settings: Vec<(String, String, String)>,
}

/// One enabled mod. The slot stays in the list after it is disabled, so the status shows why.
struct Slot {
    name: String,
    version: String,
    time_ms: u32,
    memory_mb: u32,
    errors: ErrorWindow,
    state: State,
    runtime: Option<Runtime>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum State {
    Active,
    Disabled(String),
}

/// A mod's VM and the state its host functions use. The VM is declared first, so it is dropped
/// before the state its `user` pointer refers to.
struct Runtime {
    vm: Vm,
    ctx: Rc<RefCell<Ctx>>,
}

/// What the host functions of one mod read and change.
struct Ctx {
    name: String,
    version: String,
    mod_dir: PathBuf,
    permissions: Permissions,
    started: Instant,
    log_path: Option<PathBuf>,
    store: Store,
    store_path: Option<PathBuf>,
    store_dirty: bool,
    handlers: Vec<Handler>,
    next_handler: u32,
    /// Handles whose last subscription went away; released once the call returns.
    released: Vec<u32>,
    requests: Vec<Action>,
    notify_limit: RateLimit,
    log_limit: RateLimit,
    /// The last reply, which the engine reads after the host function returns.
    reply: Vec<u8>,
    exe: ExeLink,
    /// The settings the mod declared, each with its current value.
    settings: Vec<(Setting, Value)>,
    /// The functions the mod gave to a timer, a key or a palette entry.
    callbacks: Vec<Callback>,
    next_callback: u32,
}

/// A function of the mod that runs when its timer is due, its key is pressed or its palette
/// entry is picked.
struct Callback {
    id: u32,
    handle: u32,
    what: What,
}

enum What {
    /// Due at `due` (ms on the mod's clock); `every` is the period of a repeating one;
    /// `background` keeps it running while the window is not in front.
    Timer {
        due: u64,
        every: Option<u64>,
        background: bool,
    },
    /// A key binding, by the chord as the mod wrote it.
    Key(String),
    /// A palette entry, by its id.
    Palette(String),
    /// The click on a status bar segment, by its id.
    Status(String),
}

/// One `rusty.on` subscription.
struct Handler {
    id: u32,
    kind: EventKind,
    handle: u32,
}

impl Ctx {
    fn now(&self) -> u64 {
        u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn log(&mut self, level: &str, text: &str) {
        let now = self.now();
        let Some(path) = self.log_path.as_deref() else {
            return;
        };
        if self.log_limit.allow(now) {
            let line = format!("{} [{level}] {}", self.name, one_line(text));
            append_line(path, &line);
        }
    }
}

impl Host {
    /// A host that runs nothing yet. Loading the engine waits for the first mod.
    pub fn new(options: Options) -> Host {
        Host {
            options,
            engine: None,
            started: Instant::now(),
            mods: Vec::new(),
            subs: Subscriptions::default(),
            notices: Vec::new(),
            orphaned: Vec::new(),
            exe: Rc::new(Cell::new(None)),
            settings: Vec::new(),
        }
    }

    /// Where `exports` puts the window's function for the duration of a call.
    pub fn exe(&self) -> &ExeLink {
        &self.exe
    }

    /// The values of `[mods.<name>]`, as `(mod, key, text)`. They apply to the mods started
    /// from now on and, at once, to the settings of the ones that run.
    pub fn set_settings(&mut self, settings: Vec<(String, String, String)>) {
        self.settings = settings;
        for index in 0..self.mods.len() {
            let Some(runtime) = &self.mods[index].runtime else {
                continue;
            };
            let declared: Vec<Setting> = runtime
                .ctx
                .borrow()
                .settings
                .iter()
                .map(|(setting, _)| setting.clone())
                .collect();
            let values = self.resolve(index, declared);
            if let Some(runtime) = &self.mods[index].runtime {
                runtime.ctx.borrow_mut().settings = values;
            }
        }
    }

    /// The value of each declared setting of mod `index`; what does not fit is reported.
    fn resolve(&mut self, index: usize, declared: Vec<Setting>) -> Vec<(Setting, Value)> {
        let name = self.mods[index].name.clone();
        let given: Vec<(String, String)> = self
            .settings
            .iter()
            .filter(|(m, _, _)| *m == name)
            .map(|(_, key, text)| (key.clone(), text.clone()))
            .collect();
        for (key, _) in &given {
            if !declared.iter().any(|s| s.key == *key) {
                self.notice(index, format!("[mods.{name}] has no setting `{key}`"));
            }
        }
        let mut out = Vec::new();
        for setting in declared {
            let raw = given.iter().find(|(k, _)| *k == setting.key);
            let (value, problem) = setting.read(raw.map(|(_, text)| text.as_str()));
            if let Some(problem) = problem {
                self.notice(index, problem);
            }
            out.push((setting, value));
        }
        out
    }

    /// Enables the mods `names`, in this order (which is the order events reach them). A mod that
    /// fails to load is reported and left disabled; the others load as usual. Names already
    /// enabled are skipped. With an empty list nothing is loaded.
    pub fn enable(&mut self, names: &[&str]) {
        for name in names {
            if self.mods.iter().any(|slot| slot.name == *name) {
                continue;
            }
            self.mods.push(Slot {
                name: (*name).to_string(),
                version: String::new(),
                time_ms: manifest::DEFAULT_TIME_MS,
                memory_mb: manifest::DEFAULT_MEMORY_MB,
                errors: ErrorWindow::default(),
                state: State::Disabled("not loaded".into()),
                runtime: None,
            });
            let index = self.mods.len() - 1;
            self.subs.add_mod(name);
            self.start(index);
        }
    }

    /// Passes an event to every mod that subscribed to it, in order. `args` is the event's payload
    /// already encoded as the argument list of a call (`value::encode_args`). Returns `Consume`
    /// when a `key` handler asked for the key to be swallowed; the first such handler ends the
    /// dispatch.
    pub fn dispatch(&mut self, kind: EventKind, args: &[u8]) -> Verdict {
        if !self.subs.listens(kind) {
            return Verdict::Pass;
        }
        self.deliver(None, kind, args)
    }

    /// The requests the mods made since the last call, in the order they were made.
    pub fn take_requests(&mut self) -> Vec<Request> {
        let mut out = std::mem::take(&mut self.orphaned);
        for slot in &self.mods {
            let Some(runtime) = &slot.runtime else {
                continue;
            };
            for action in runtime.ctx.borrow_mut().requests.drain(..) {
                out.push(Request {
                    mod_name: slot.name.clone(),
                    action,
                });
            }
        }
        out
    }

    /// The notices since the last call.
    pub fn take_notices(&mut self) -> Vec<Notice> {
        std::mem::take(&mut self.notices)
    }

    /// Whether some mod subscribed to `kind`. The window checks this before it builds an event.
    pub fn listens(&self, kind: EventKind) -> bool {
        self.subs.listens(kind)
    }

    /// Whether the engine is loaded (it is loaded by the first mod that is enabled).
    pub fn engine_loaded(&self) -> bool {
        self.engine.is_some()
    }

    /// The folder the mods are read from.
    pub fn mods_dir(&self) -> &Path {
        &self.options.mods_dir
    }

    /// Every enabled mod and whether it runs.
    pub fn statuses(&self) -> Vec<ModStatus> {
        self.mods
            .iter()
            .map(|slot| ModStatus {
                name: slot.name.clone(),
                version: slot.version.clone(),
                active: slot.state == State::Active,
                reason: match &slot.state {
                    State::Active => None,
                    State::Disabled(reason) => Some(reason.clone()),
                },
            })
            .collect()
    }

    /// Saves the data of every mod whose store changed.
    pub fn flush(&mut self) {
        for slot in &self.mods {
            if let Some(runtime) = &slot.runtime {
                save_store(&mut runtime.ctx.borrow_mut());
            }
        }
    }

    fn is_active(&self, index: usize) -> bool {
        self.mods[index].state == State::Active
    }

    fn now(&self) -> u64 {
        u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// Loads mod `index`: manifest, VM, API, seal, main file, then the `startup` event.
    fn start(&mut self, index: usize) {
        match self.build(index) {
            Ok(runtime) => {
                self.mods[index].runtime = Some(runtime);
                self.mods[index].state = State::Active;
                self.sync_subscriptions(index);
                self.deliver_event(Some(index), &Event::Startup);
            }
            Err(reason) => self.disable(index, reason),
        }
    }

    fn build(&mut self, index: usize) -> Result<Runtime, String> {
        let name = self.mods[index].name.clone();
        let dir = self.options.mods_dir.join(&name);
        let text = fs::read_to_string(dir.join("mod.ini")).map_err(|e| format!("mod.ini: {e}"))?;
        let manifest = manifest::parse(&text).map_err(join_errors)?;
        if manifest.name != name {
            return Err(format!(
                "mod.ini says `{}`, but the folder is `{name}`",
                manifest.name
            ));
        }
        self.configure(index, &manifest);
        let source = read_code(&dir.join(&manifest.main))?;
        let engine = self.engine()?;
        let store_path = self
            .options
            .data_dir
            .as_ref()
            .map(|data| data.join(&name).join(STORE_FILE));
        let (store, warning) = match &store_path {
            Some(path) => load_store(path),
            None => (Store::new(), None),
        };
        if let Some(warning) = warning {
            self.notice(index, warning);
        }
        let settings = self.resolve(index, manifest.settings.clone());
        let ctx = Rc::new(RefCell::new(Ctx {
            name: name.clone(),
            version: manifest.version.clone(),
            mod_dir: dir,
            permissions: manifest.permissions,
            started: self.started,
            log_path: self.options.log_path.clone(),
            store,
            store_path,
            store_dirty: false,
            handlers: Vec::new(),
            next_handler: 0,
            released: Vec::new(),
            requests: Vec::new(),
            notify_limit: RateLimit::per_second(NOTIFY_PER_SECOND),
            log_limit: RateLimit::per_second(LOG_PER_SECOND),
            reply: Vec::new(),
            exe: Rc::clone(&self.exe),
            settings,
            callbacks: Vec::new(),
            next_callback: 0,
        }));
        let user = Rc::as_ptr(&ctx).cast_mut().cast::<c_void>();
        let memory = manifest.memory_mb as usize * MB;
        // SAFETY: `user` points into `ctx`, which the returned Runtime keeps alive; the Runtime's
        // VM is dropped before `ctx`. The host never borrows the cell while the engine runs.
        let mut vm = unsafe { Vm::create(&engine, memory, trampoline as HostFn, user) }
            .map_err(|f| describe(&f))?;
        for (path, id) in API {
            vm.register(path, id).map_err(|f| describe(&f))?;
        }
        for (n, (name, _)) in WINDOW_API.iter().enumerate() {
            vm.register(&format!("rusty.{name}"), WINDOW + n as u32)
                .map_err(|f| describe(&f))?;
        }
        vm.seal().map_err(|f| describe(&f))?;
        vm.run(&manifest.main, &source, manifest.time_ms)
            .map_err(|f| describe(&f))?;
        Ok(Runtime { vm, ctx })
    }

    fn configure(&mut self, index: usize, manifest: &Manifest) {
        let slot = &mut self.mods[index];
        slot.version = manifest.version.clone();
        slot.time_ms = manifest.time_ms;
        slot.memory_mb = manifest.memory_mb;
    }

    /// The engine, loaded on first use. A failure is returned, not remembered, so a later mod
    /// (or a later enable) can try again once the DLL is in place.
    fn engine(&mut self) -> Result<Rc<Engine>, String> {
        if let Some(engine) = &self.engine {
            return Ok(Rc::clone(engine));
        }
        let candidates = match &self.options.engine_path {
            Some(path) => vec![path.clone()],
            None => {
                let exe_dir = std::env::current_exe()
                    .ok()
                    .and_then(|exe| exe.parent().map(Path::to_path_buf));
                let local = std::env::var_os("LOCALAPPDATA")
                    .filter(|v| !v.is_empty())
                    .map(|dir| PathBuf::from(dir).join("Rusty"));
                engine_candidates(exe_dir.as_deref(), local.as_deref())
            }
        };
        let mut problems = Vec::new();
        for path in candidates.iter().filter(|path| path.is_file()) {
            match Engine::load(path) {
                Ok(engine) => {
                    self.engine = Some(Rc::clone(&engine));
                    return Ok(engine);
                }
                Err(problem) => problems.push(problem),
            }
        }
        if problems.is_empty() {
            Err(format!(
                "{ENGINE_FILE} not found next to rterm.exe or in %LOCALAPPDATA%\\Rusty"
            ))
        } else {
            Err(problems.join("; "))
        }
    }

    /// Delivers `event` to the handlers of mod `only` (or of every mod that subscribed).
    fn deliver_event(&mut self, only: Option<usize>, event: &Event) -> Verdict {
        let Ok(args) = value::encode_args(&[event.payload()]) else {
            return Verdict::Pass;
        };
        self.deliver(only, event.kind(), &args)
    }

    /// Delivers an event of `kind` whose encoded payload is `args` to the handlers of mod `only`.
    fn deliver(&mut self, only: Option<usize>, kind: EventKind, args: &[u8]) -> Verdict {
        for index in 0..self.mods.len() {
            if only.is_some_and(|wanted| wanted != index) {
                continue;
            }
            let handlers = self.handlers_of(index, kind);
            for (id, handle) in handlers {
                if !self.is_active(index) {
                    break;
                }
                if !self.still_subscribed(index, id) {
                    continue;
                }
                if let Some(Value::Str(verdict)) = self.invoke(index, handle, args) {
                    if kind == EventKind::Key && verdict == "consume" {
                        return Verdict::Consume;
                    }
                }
            }
        }
        Verdict::Pass
    }

    /// The (subscription id, handle) pairs of mod `index` for `kind`, copied out of the cell.
    fn handlers_of(&self, index: usize, kind: EventKind) -> Vec<(u32, u32)> {
        match &self.mods[index].runtime {
            Some(runtime) => runtime
                .ctx
                .borrow()
                .handlers
                .iter()
                .filter(|handler| handler.kind == kind)
                .map(|handler| (handler.id, handler.handle))
                .collect(),
            None => Vec::new(),
        }
    }

    fn still_subscribed(&self, index: usize, id: u32) -> bool {
        self.mods[index]
            .runtime
            .as_ref()
            .is_some_and(|runtime| runtime.ctx.borrow().handlers.iter().any(|h| h.id == id))
    }

    /// Calls `handle` of mod `index`. Returns the result, or `None` when the call failed (the
    /// failure is already handled: logged, counted, or the mod disabled).
    fn invoke(&mut self, index: usize, handle: u32, args: &[u8]) -> Option<Value> {
        let budget = self.mods[index].time_ms;
        let outcome = self.mods[index]
            .runtime
            .as_mut()?
            .vm
            .call(handle, args, budget);
        self.after_call(index);
        match outcome {
            Err(failure) => {
                self.failed(index, failure);
                None
            }
            Ok(bytes) if bytes.is_empty() => Some(Value::Nil),
            Ok(bytes) => match value::decode(&bytes) {
                Ok(result) => Some(result),
                Err(problem) => {
                    self.runtime_error(index, &format!("malformed result: {problem}"));
                    None
                }
            },
        }
    }

    /// Work that must wait until the engine is out of a call: releasing handles, and bringing the
    /// subscriptions in line with the handlers the call added or removed.
    fn after_call(&mut self, index: usize) {
        let Some(runtime) = self.mods[index].runtime.as_mut() else {
            return;
        };
        let released = std::mem::take(&mut runtime.ctx.borrow_mut().released);
        for handle in released {
            runtime.vm.release(handle);
        }
        self.sync_subscriptions(index);
    }

    fn sync_subscriptions(&mut self, index: usize) {
        let name = self.mods[index].name.clone();
        let Some(runtime) = &self.mods[index].runtime else {
            return;
        };
        let wanted: Vec<EventKind> = runtime
            .ctx
            .borrow()
            .handlers
            .iter()
            .map(|handler| handler.kind)
            .collect();
        for kind in EventKind::ALL {
            let want = wanted.contains(&kind);
            if want != self.subs.is_subscribed(&name, kind) {
                if want {
                    self.subs.subscribe(&name, kind);
                } else {
                    self.subs.unsubscribe(&name, kind);
                }
            }
        }
    }

    /// Reacts to a failed call: budget, memory and internal failures disable the mod at once;
    /// other errors are counted and disable it when they pile up.
    fn failed(&mut self, index: usize, failure: Failure) {
        match failure.code {
            ffi::RL_ERR_BUDGET => {
                let budget = self.mods[index].time_ms;
                self.disable(index, format!("ran past its time budget of {budget} ms"));
            }
            ffi::RL_ERR_MEMORY => {
                let memory = self.mods[index].memory_mb;
                self.disable(index, format!("reached its memory limit of {memory} MB"));
            }
            ffi::RL_ERR_INTERNAL => {
                let reason = format!("internal engine error: {}", failure.message);
                self.disable(index, reason);
            }
            _ => self.runtime_error(index, &failure.message),
        }
    }

    fn runtime_error(&mut self, index: usize, message: &str) {
        let now = self.now();
        if let Some(runtime) = &self.mods[index].runtime {
            runtime.ctx.borrow_mut().log("error", message);
        }
        if self.mods[index].errors.record(now) {
            self.disable(index, format!("too many errors, the last: {message}"));
        }
    }

    /// Stops mod `index` for good (until it is enabled again). The VM is destroyed without a
    /// `shutdown` call, since its state can no longer be trusted.
    fn disable(&mut self, index: usize, reason: String) {
        self.notice(index, format!("disabled: {reason}"));
        self.stop(index);
        self.mods[index].state = State::Disabled(reason);
    }

    /// Drops the VM of mod `index`, after saving its store and keeping what it had requested.
    fn stop(&mut self, index: usize) {
        self.subs.remove_mod(&self.mods[index].name.clone());
        if let Some(runtime) = self.mods[index].runtime.take() {
            let mut ctx = runtime.ctx.borrow_mut();
            save_store(&mut ctx);
            let name = self.mods[index].name.clone();
            self.orphaned
                .extend(ctx.requests.drain(..).map(|action| Request {
                    mod_name: name.clone(),
                    action,
                }));
            drop(ctx);
            drop(runtime);
        }
    }

    /// Records a message about mod `index`: a notice for the user, and a line in the log.
    fn notice(&mut self, index: usize, message: String) {
        let name = self.mods[index].name.clone();
        if let Some(path) = &self.options.log_path {
            append_line(path, &format!("{name} [host] {}", one_line(&message)));
        }
        self.notices.push(Notice {
            mod_name: name,
            message,
        });
    }

    /// Unloads mod `index` cleanly: `shutdown` runs (within the budget), then the store is saved.
    fn unload(&mut self, index: usize) {
        if self.is_active(index) {
            self.deliver_event(Some(index), &Event::Shutdown);
        }
        self.stop(index);
        self.mods[index].state = State::Disabled("closed".into());
    }

    /// Runs callback `id` of mod `who` (a key binding or a palette entry). False when the mod
    /// does not run or has no such callback.
    pub fn invoke_callback(&mut self, who: &str, id: u32) -> bool {
        let Some(index) = self.mods.iter().position(|m| m.name == who) else {
            return false;
        };
        if !self.is_active(index) {
            return false;
        }
        let handle = self.mods[index].runtime.as_ref().and_then(|runtime| {
            let ctx = runtime.ctx.borrow();
            let found = ctx.callbacks.iter().find(|c| c.id == id);
            found
                .filter(|c| !matches!(c.what, What::Timer { .. }))
                .map(|c| c.handle)
        });
        let Some(handle) = handle else {
            return false;
        };
        self.invoke(index, handle, &no_args());
        true
    }

    /// How long until the next timer is due, in ms: of all the timers, and of those that run
    /// in the background. `None` when there is none.
    pub fn timers(&self) -> (Option<u64>, Option<u64>) {
        let (mut all, mut background) = (None::<u64>, None::<u64>);
        let earlier =
            |slot: &mut Option<u64>, wait: u64| *slot = Some(slot.map_or(wait, |w| w.min(wait)));
        for index in 0..self.mods.len() {
            let Some(runtime) = self.mods[index]
                .runtime
                .as_ref()
                .filter(|_| self.is_active(index))
            else {
                continue;
            };
            let ctx = runtime.ctx.borrow();
            let now = ctx.now();
            for callback in &ctx.callbacks {
                if let What::Timer {
                    due,
                    background: bg,
                    ..
                } = callback.what
                {
                    let wait = due.saturating_sub(now);
                    earlier(&mut all, wait);
                    if bg {
                        earlier(&mut background, wait);
                    }
                }
            }
        }
        (all, background)
    }

    /// Runs the timers that are due. With the window not in front (`focused` false) only the
    /// background ones run; the others wait and run once when it is back.
    pub fn tick(&mut self, focused: bool) {
        for index in 0..self.mods.len() {
            for (id, handle) in self.due_timers(index, focused) {
                if !self.is_active(index) {
                    break;
                }
                if self.timer_fired(index, id) {
                    self.invoke(index, handle, &no_args());
                }
            }
        }
    }

    /// The (id, handle) of the timers of mod `index` that are due now.
    fn due_timers(&self, index: usize, focused: bool) -> Vec<(u32, u32)> {
        let Some(runtime) = self.mods[index]
            .runtime
            .as_ref()
            .filter(|_| self.is_active(index))
        else {
            return Vec::new();
        };
        let ctx = runtime.ctx.borrow();
        let now = ctx.now();
        let due = |c: &&Callback| match c.what {
            What::Timer {
                due, background, ..
            } => due <= now && (focused || background),
            _ => false,
        };
        ctx.callbacks
            .iter()
            .filter(due)
            .map(|c| (c.id, c.handle))
            .collect()
    }

    /// Timer `id` of mod `index` is about to run: a repeating one gets its next time (from now:
    /// a timer that waited does not catch up), a single one is forgotten. False when an earlier
    /// timer of this round cancelled it.
    fn timer_fired(&mut self, index: usize, id: u32) -> bool {
        let Some(runtime) = self.mods[index].runtime.as_ref() else {
            return false;
        };
        let mut ctx = runtime.ctx.borrow_mut();
        let now = ctx.now();
        let Some(at) = ctx.callbacks.iter().position(|c| c.id == id) else {
            return false;
        };
        match &mut ctx.callbacks[at].what {
            What::Timer {
                due,
                every: Some(period),
                ..
            } => *due = now + *period,
            _ => {
                let gone = ctx.callbacks.remove(at);
                release_unused(&mut ctx, gone.handle);
            }
        }
        true
    }

    /// Host function dispatch: runs the call, and turns the answer into the encoded reply.
    fn serve(ctx: &mut Ctx, id: u32, input: &[u8]) -> Result<Vec<u8>, String> {
        let args = value::decode_args(input).map_err(|problem| format!("bad call: {problem}"))?;
        let result = match id {
            ON => on(ctx, &args)?,
            OFF => off(ctx, &args)?,
            LOG => {
                let text = text_arg(&args, 0, "rusty.log")?;
                let level = match args.get(1) {
                    None | Some(Value::Nil) => "info",
                    Some(Value::Str(level))
                        if matches!(level.as_str(), "info" | "warn" | "error") =>
                    {
                        level.as_str()
                    }
                    Some(_) => {
                        return Err("bad argument #2 to 'rusty.log' (info, warn or error)".into())
                    }
                };
                ctx.log(level, text);
                Value::Nil
            }
            API_VERSION => Value::Number(f64::from(manifest::API_VERSION)),
            MOD_INFO => Value::Map(vec![
                ("name".into(), Value::Str(ctx.name.clone())),
                ("version".into(), Value::Str(ctx.version.clone())),
                ("dir".into(), Value::Str(ctx.mod_dir.display().to_string())),
                (
                    "api".into(),
                    Value::Number(f64::from(manifest::API_VERSION)),
                ),
            ]),
            STORE_GET => match ctx.store.get(text_arg(&args, 0, "rusty.store.get")?) {
                None => Value::Nil,
                Some(StoredValue::Text(text)) => Value::Str(text.clone()),
                Some(StoredValue::Number(n)) => Value::Number(*n),
                Some(StoredValue::Bool(b)) => Value::Bool(*b),
            },
            STORE_SET => store_set(ctx, &args)?,
            STORE_DELETE => {
                let key = text_arg(&args, 0, "rusty.store.delete")?;
                let removed = ctx.store.remove(key).is_some();
                ctx.store_dirty |= removed;
                Value::Bool(removed)
            }
            STORE_KEYS => Value::List(ctx.store.keys().map(|key| Value::Str(key.into())).collect()),
            ACTION => {
                let name = text_arg(&args, 0, "rusty.action")?;
                Value::Bool(request(ctx, Action::RunAction(name.into()))?)
            }
            NOTIFY => notify(ctx, &args)?,
            SEND_TEXT => {
                let text = text_arg(&args, 0, "rusty.pane.send_text")?;
                // Without a pane the text goes to the focused one (pane 0 for the window).
                let pane = match args.get(1) {
                    None | Some(Value::Nil) => 0,
                    Some(_) => pane_arg(&args, 1, "rusty.pane.send_text")?,
                };
                let action = Action::SendText {
                    pane,
                    text: text.into(),
                };
                Value::Bool(request(ctx, action)?)
            }
            TIME_NOW => now_clock().to_value(unix_now()),
            TIME_FORMAT => {
                let fmt = text_arg(&args, 0, "rusty.time.format")?;
                let clock = match args.get(1) {
                    None | Some(Value::Nil) => now_clock(),
                    Some(table) => Clock::from_value(table)?,
                };
                Value::Str(clock.format(fmt)?)
            }
            OS_NAME => Value::Str("windows".into()),
            OS_HOME => env_text("USERPROFILE").map_or(Value::Nil, Value::Str),
            ENV => {
                let name = text_arg(&args, 0, "rusty.env")?;
                let hidden =
                    env::secret_name(name) || name.is_empty() || name.contains(['=', '\0']);
                match hidden {
                    true => Value::Nil,
                    false => env_text(name).map_or(Value::Nil, Value::Str),
                }
            }
            PATH_JOIN => {
                let mut parts = Vec::new();
                for at in 0..args.len() {
                    parts.push(text_arg(&args, at, "rusty.path.join")?);
                }
                Value::Str(env::path_join(&parts))
            }
            PATH_BASENAME => {
                Value::Str(env::path_basename(text_arg(&args, 0, "rusty.path.basename")?).into())
            }
            PATH_DIRNAME => {
                Value::Str(env::path_dirname(text_arg(&args, 0, "rusty.path.dirname")?).into())
            }
            STR_WIDTH => Value::Number(env::width(text_arg(&args, 0, "rusty.str.width")?) as f64),
            STR_TRUNCATE => {
                let text = text_arg(&args, 0, "rusty.str.truncate")?;
                let cells = match args.get(1) {
                    Some(Value::Number(n)) if *n >= 0.0 && *n <= 100_000.0 => *n as usize,
                    _ => {
                        return Err(
                            "bad argument #2 to 'rusty.str.truncate' (cells expected)".into()
                        )
                    }
                };
                let ellipsis = match args.get(2) {
                    None | Some(Value::Nil) => "…",
                    Some(_) => text_arg(&args, 2, "rusty.str.truncate")?,
                };
                Value::Str(env::truncate(text, cells, ellipsis))
            }
            SETTINGS_GET => {
                let key = text_arg(&args, 0, "rusty.settings.get")?;
                let found = ctx.settings.iter().find(|(setting, _)| setting.key == key);
                match found {
                    Some((_, value)) => value.clone(),
                    None => return Err(format!("no setting `{key}` in mod.ini")),
                }
            }
            API_HAS => {
                let name = text_arg(&args, 0, "rusty.api.has")?;
                let path = format!("rusty.{name}");
                Value::Bool(
                    api_paths()
                        .iter()
                        .any(|known| *known == path || known == name),
                )
            }
            id if id >= WINDOW && ((id - WINDOW) as usize) < WINDOW_API.len() => {
                let (name, permission) = WINDOW_API[(id - WINDOW) as usize];
                if let Some(permission) = permission.filter(|p| !ctx.permissions.has(*p)) {
                    return Err(Refusal::Denied(permission).to_string());
                }
                if name == "open_url" {
                    let url = text_arg(&args, 0, "rusty.open_url")?;
                    Action::OpenUrl(url.into())
                        .check(ctx.permissions)
                        .map_err(|refusal| refusal.to_string())?;
                }
                ask(ctx, name, args)?
            }
            TIMER_AFTER => timer(ctx, &args, false)?,
            TIMER_EVERY => timer(ctx, &args, true)?,
            TIMER_CANCEL => timer_cancel(ctx, &args)?,
            KEYS_BIND => keys_bind(ctx, &args)?,
            KEYS_UNBIND => keys_unbind(ctx, &args)?,
            PALETTE_ADD => palette_add(ctx, &args)?,
            PALETTE_REMOVE => palette_remove(ctx, &args)?,
            STATUS_SEGMENT => status_segment(ctx, &args)?,
            STATUS_REMOVE => status_remove(ctx, &args)?,
            TAB_DECORATE => tab_decorate(ctx, &args)?,
            TAB_CLEAR => tab_clear(ctx, &args)?,
            REQUIRE => require(ctx, &args)?,
            PRINT => {
                ctx.log("info", &joined(&args));
                Value::Nil
            }
            WARN => {
                ctx.log("warn", &joined(&args));
                Value::Nil
            }
            _ => return Err(format!("unknown host function {id}")),
        };
        value::encode(&result).map_err(|problem| problem.to_string())
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        for index in (0..self.mods.len()).rev() {
            self.unload(index);
        }
    }
}

/// The host function the engine calls. It is the only code that runs inside an engine call, so it
/// touches the mod's state and nothing else, and never panics.
unsafe extern "C" fn trampoline(
    user: *mut c_void,
    id: u32,
    args: *const u8,
    args_len: usize,
    out: *mut *const u8,
    out_len: *mut usize,
) -> i32 {
    // SAFETY: `user` is the pointer `build` gave the VM; it points into the `Rc<RefCell<Ctx>>`
    // that the VM's Runtime keeps alive. The host holds no borrow of the cell during a call.
    let cell = unsafe { &*user.cast::<RefCell<Ctx>>() };
    let input: &[u8] = if args.is_null() {
        &[]
    } else {
        // SAFETY: the engine passes `args_len` readable bytes that stay valid for this call.
        unsafe { std::slice::from_raw_parts(args, args_len) }
    };
    let mut ctx = cell.borrow_mut();
    let (status, reply) = match Host::serve(&mut ctx, id, input) {
        Ok(bytes) => (0, bytes),
        Err(message) => (1, message.into_bytes()),
    };
    ctx.reply = reply;
    // SAFETY: the engine gave valid `out` and `out_len` pointers. The reply stays in the cell
    // until the next host call, which is as long as the engine may read it.
    unsafe {
        *out = ctx.reply.as_ptr();
        *out_len = ctx.reply.len();
    }
    status
}

/// Asks the window to answer `rusty.<name>(args)` for this mod, now.
fn ask(ctx: &Ctx, name: &str, args: Vec<Value>) -> Result<Value, String> {
    let Some(exe) = ctx.exe.get() else {
        return Err(format!("rusty.{name}: there is no window to ask"));
    };
    let call = Value::List(vec![
        Value::Str(ctx.name.clone()),
        Value::Str(name.to_string()),
        Value::List(args),
    ]);
    let input = value::encode(&call).map_err(|problem| problem.to_string())?;
    let mut out: *const u8 = std::ptr::null();
    let mut out_len: usize = 0;
    // SAFETY: `exe` is the function and the pointer the window passed with the `rm_call` that
    // is running (`exports` clears the link when that call returns); `input` is valid for its
    // length during the call and `out`/`out_len` are valid for writes.
    let status = unsafe {
        (exe.call)(
            exe.user,
            input.as_ptr(),
            input.len(),
            &mut out,
            &mut out_len,
        )
    };
    let bytes: &[u8] = if out.is_null() || out_len == 0 {
        &[]
    } else {
        // SAFETY: the window set `out` to `out_len` readable bytes, valid until its next call.
        unsafe { std::slice::from_raw_parts(out, out_len) }
    };
    if status != 0 {
        return Err(format!("rusty.{name}: {}", String::from_utf8_lossy(bytes)));
    }
    if bytes.is_empty() {
        return Ok(Value::Nil);
    }
    value::decode(bytes).map_err(|problem| problem.to_string())
}

/// The local date and time.
fn now_clock() -> Clock {
    let [year, month, day, hour, min, sec] = crate::sys::diag::local_time().map(u32::from);
    Clock {
        year,
        month,
        day,
        hour,
        min,
        sec,
        wday: env::weekday(year, month, day),
    }
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// An environment variable of this process, when it is set and is text.
fn env_text(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

fn on(ctx: &mut Ctx, args: &[Value]) -> Result<Value, String> {
    let event = text_arg(args, 0, "rusty.on")?;
    let Some(Value::Function(handle)) = args.get(1) else {
        return Err("bad argument #2 to 'rusty.on' (function expected)".into());
    };
    let kind = EventKind::from_name(event).ok_or_else(|| format!("unknown event `{event}`"))?;
    if let Some(permission) = kind.missing(ctx.permissions) {
        return Err(Refusal::Denied(permission).to_string());
    }
    if ctx.handlers.len() >= HANDLERS_MAX {
        return Err(format!("too many event handlers (at most {HANDLERS_MAX})"));
    }
    ctx.next_handler += 1;
    let id = ctx.next_handler;
    ctx.handlers.push(Handler {
        id,
        kind,
        handle: *handle,
    });
    Ok(Value::Number(f64::from(id)))
}

fn off(ctx: &mut Ctx, args: &[Value]) -> Result<Value, String> {
    let Some(Value::Number(id)) = args.first() else {
        return Err("bad argument #1 to 'rusty.off' (subscription number expected)".into());
    };
    let Some(at) = ctx
        .handlers
        .iter()
        .position(|handler| f64::from(handler.id) == *id)
    else {
        return Ok(Value::Bool(false));
    };
    let removed = ctx.handlers.remove(at);
    release_unused(ctx, removed.handle);
    Ok(Value::Bool(true))
}

/// Lets go of `handle` once the call returns, unless the same function is still subscribed to
/// an event or held by a timer, a key or a palette entry.
fn release_unused(ctx: &mut Ctx, handle: u32) {
    let subscribed = ctx.handlers.iter().any(|h| h.handle == handle);
    let held = ctx.callbacks.iter().any(|c| c.handle == handle);
    if !subscribed && !held {
        ctx.released.push(handle);
    }
}

/// The encoded empty argument list, for a callback that takes nothing.
fn no_args() -> Vec<u8> {
    value::encode_args(&[]).unwrap_or_default()
}

fn function_arg(args: &[Value], at: usize, func: &str) -> Result<u32, String> {
    match args.get(at) {
        Some(Value::Function(handle)) => Ok(*handle),
        _ => Err(format!(
            "bad argument #{} to '{func}' (function expected)",
            at + 1
        )),
    }
}

/// Field `key` of table `table` (`None` when the table is nil, empty or lacks it).
fn field<'a>(table: Option<&'a Value>, key: &str) -> Option<&'a Value> {
    match table {
        Some(Value::Map(pairs)) => pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v),
        _ => None,
    }
}

/// Keeps `handle` as a new callback and returns its id.
fn add_callback(ctx: &mut Ctx, handle: u32, what: What) -> u32 {
    ctx.next_callback += 1;
    let id = ctx.next_callback;
    ctx.callbacks.push(Callback { id, handle, what });
    id
}

/// Forgets the callbacks `gone` picks, letting go of their functions.
fn drop_callbacks(ctx: &mut Ctx, gone: impl Fn(&Callback) -> bool) -> bool {
    let mut handles = Vec::new();
    ctx.callbacks.retain(|callback| {
        let keep = !gone(callback);
        if !keep {
            handles.push(callback.handle);
        }
        keep
    });
    for handle in &handles {
        release_unused(ctx, *handle);
    }
    !handles.is_empty()
}

/// `rusty.timer.after(ms, fn, opts?)` and `rusty.timer.every(ms, fn, opts?)`: the timer's id.
fn timer(ctx: &mut Ctx, args: &[Value], every: bool) -> Result<Value, String> {
    let func = if every {
        "rusty.timer.every"
    } else {
        "rusty.timer.after"
    };
    let least = if every { TIMER_EVERY_MIN } else { 0.0 };
    let ms = match args.first() {
        Some(Value::Number(n)) if *n >= least && *n <= TIMER_MAX => *n as u64,
        _ => {
            return Err(format!(
                "bad argument #1 to '{func}' (milliseconds from {least} to {TIMER_MAX} expected)"
            ))
        }
    };
    let handle = function_arg(args, 1, func)?;
    let background = matches!(field(args.get(2), "background"), Some(Value::Bool(true)));
    let timers = ctx
        .callbacks
        .iter()
        .filter(|c| matches!(c.what, What::Timer { .. }));
    if timers.count() >= TIMERS_MAX {
        return Err(format!("too many timers (at most {TIMERS_MAX})"));
    }
    let what = What::Timer {
        due: ctx.now() + ms,
        every: every.then_some(ms),
        background,
    };
    Ok(Value::Number(f64::from(add_callback(ctx, handle, what))))
}

/// `rusty.timer.cancel(id)`: false when there is no such timer (any more).
fn timer_cancel(ctx: &mut Ctx, args: &[Value]) -> Result<Value, String> {
    let Some(Value::Number(id)) = args.first() else {
        return Err("bad argument #1 to 'rusty.timer.cancel' (timer number expected)".into());
    };
    let gone = |c: &Callback| matches!(c.what, What::Timer { .. }) && f64::from(c.id) == *id;
    Ok(Value::Bool(drop_callbacks(ctx, gone)))
}

/// `rusty.keys.bind(chord, fn)`: the window checks the chord and refuses one that `[keys]` or
/// another mod has.
fn keys_bind(ctx: &mut Ctx, args: &[Value]) -> Result<Value, String> {
    let chord = text_arg(args, 0, "rusty.keys.bind")?.to_string();
    let handle = function_arg(args, 1, "rusty.keys.bind")?;
    let keys = ctx
        .callbacks
        .iter()
        .filter(|c| matches!(c.what, What::Key(_)));
    if keys.count() >= KEYS_MAX {
        return Err(format!("too many key bindings (at most {KEYS_MAX})"));
    }
    let id = ctx.next_callback + 1;
    let asked = vec![Value::Str(chord.clone()), Value::Number(f64::from(id))];
    // The window answers with the id this mod had on the same key, when it had one.
    if let Value::Number(old) = ask(ctx, "keys.bind", asked)? {
        drop_callbacks(ctx, |c| f64::from(c.id) == old);
    }
    add_callback(ctx, handle, What::Key(chord));
    Ok(Value::Bool(true))
}

/// `rusty.keys.unbind(chord)`: false when this mod has no binding on that key.
fn keys_unbind(ctx: &mut Ctx, args: &[Value]) -> Result<Value, String> {
    let chord = text_arg(args, 0, "rusty.keys.unbind")?.to_string();
    match ask(ctx, "keys.unbind", vec![Value::Str(chord)])? {
        Value::Number(id) => Ok(Value::Bool(drop_callbacks(ctx, |c| f64::from(c.id) == id))),
        _ => Ok(Value::Bool(false)),
    }
}

/// `rusty.ui.palette.add({ id, title, keywords?, run })`: an entry of the command palette.
fn palette_add(ctx: &mut Ctx, args: &[Value]) -> Result<Value, String> {
    let bad = |what: &str| format!("bad argument #1 to 'rusty.ui.palette.add' ({what})");
    let opts = args.first();
    let (Some(Value::Str(entry)), Some(Value::Str(title))) =
        (field(opts, "id"), field(opts, "title"))
    else {
        return Err(bad("a table with `id`, `title` and `run` expected"));
    };
    let Some(Value::Function(handle)) = field(opts, "run") else {
        return Err(bad("`run` must be a function"));
    };
    if entry.is_empty() || entry.len() > PALETTE_ID_MAX {
        return Err(bad("`id` must have 1 to 64 bytes"));
    }
    if title.trim().is_empty() || title.chars().count() > PALETTE_TITLE_MAX {
        return Err(bad("`title` must have 1 to 80 characters"));
    }
    let same = |c: &Callback| matches!(&c.what, What::Palette(id) if id == entry);
    let entries = ctx
        .callbacks
        .iter()
        .filter(|c| matches!(c.what, What::Palette(_)));
    if !ctx.callbacks.iter().any(same) && entries.count() >= PALETTE_MAX {
        return Err(format!("too many palette entries (at most {PALETTE_MAX})"));
    }
    let id = ctx.next_callback + 1;
    let asked = vec![
        Value::Str(entry.clone()),
        Value::Str(title.clone()),
        Value::Number(f64::from(id)),
    ];
    ask(ctx, "palette.add", asked)?;
    drop_callbacks(ctx, same);
    add_callback(ctx, *handle, What::Palette(entry.clone()));
    Ok(Value::Bool(true))
}

/// `rusty.ui.palette.remove(id)`: false when this mod has no such entry.
fn palette_remove(ctx: &mut Ctx, args: &[Value]) -> Result<Value, String> {
    let entry = text_arg(args, 0, "rusty.ui.palette.remove")?.to_string();
    let same = |c: &Callback| matches!(&c.what, What::Palette(id) if *id == entry);
    if !ctx.callbacks.iter().any(same) {
        return Ok(Value::Bool(false));
    }
    ask(ctx, "palette.remove", vec![Value::Str(entry.clone())])?;
    Ok(Value::Bool(drop_callbacks(ctx, same)))
}

/// `rusty.ui.status.segment({ id, text, color?, align?, tooltip?, on_click? })`: adds (or
/// replaces) a segment of the status bar.
fn status_segment(ctx: &mut Ctx, args: &[Value]) -> Result<Value, String> {
    let bad = |what: &str| format!("bad argument #1 to 'rusty.ui.status.segment' ({what})");
    let opts = args.first();
    let (Some(Value::Str(segment)), Some(Value::Str(text))) =
        (field(opts, "id"), field(opts, "text"))
    else {
        return Err(bad("a table with `id` and `text` expected"));
    };
    if segment.is_empty() || segment.len() > status::ID_MAX {
        return Err(bad("`id` must have 1 to 64 bytes"));
    }
    if env::width(text) > status::TEXT_CELLS_MAX || text.contains(['\n', '\r']) {
        return Err(bad("`text` must be one line of at most 64 cells"));
    }
    let color = match field(opts, "color") {
        None | Some(Value::Nil) => Value::Nil,
        Some(Value::Str(name)) if ModColor::parse(name).is_some() => Value::Str(name.clone()),
        _ => return Err(bad("`color` must be a theme name or #rrggbb")),
    };
    let right = match field(opts, "align") {
        None | Some(Value::Nil) => false,
        Some(Value::Str(side)) if side == "left" || side == "right" => side == "right",
        _ => return Err(bad("`align` must be \"left\" or \"right\"")),
    };
    match field(opts, "tooltip") {
        None | Some(Value::Nil) => {}
        Some(Value::Str(tip)) if tip.chars().count() <= status::TOOLTIP_MAX => {}
        _ => return Err(bad("`tooltip` must be a string of at most 200 characters")),
    }
    let click = match field(opts, "on_click") {
        None | Some(Value::Nil) => None,
        Some(Value::Function(handle)) => Some(*handle),
        _ => return Err(bad("`on_click` must be a function")),
    };
    let same = |c: &Callback| matches!(&c.what, What::Status(id) if id == segment);
    let next = ctx.next_callback + 1;
    let asked = vec![
        Value::Str(segment.clone()),
        Value::Str(text.clone()),
        color,
        Value::Bool(right),
        click.map_or(Value::Nil, |_| Value::Number(f64::from(next))),
    ];
    ask(ctx, "status.segment", asked)?;
    drop_callbacks(ctx, same);
    if let Some(handle) = click {
        add_callback(ctx, handle, What::Status(segment.clone()));
    }
    Ok(Value::Bool(true))
}

/// `rusty.ui.tab.decorate(tab, { color?, icon?, badge? })`: false when the tab does not exist.
fn tab_decorate(ctx: &mut Ctx, args: &[Value]) -> Result<Value, String> {
    let bad = |what: &str| format!("bad argument #2 to 'rusty.ui.tab.decorate' ({what})");
    let Some(Value::Number(tab)) = args.first() else {
        return Err("bad argument #1 to 'rusty.ui.tab.decorate' (tab number expected)".into());
    };
    let opts = args.get(1);
    let color = match field(opts, "color") {
        None | Some(Value::Nil) => Value::Nil,
        Some(Value::Str(name)) if ModColor::parse(name).is_some() => Value::Str(name.clone()),
        _ => return Err(bad("`color` must be a theme name or #rrggbb")),
    };
    let short = |key: &str, max: usize| match field(opts, key) {
        None | Some(Value::Nil) => Ok(Value::Nil),
        Some(Value::Str(text)) if env::width(text) <= max && !text.contains(['\n', '\r']) => {
            Ok(Value::Str(text.clone()))
        }
        _ => Err(bad(&format!(
            "`{key}` must be one line of at most {max} cells"
        ))),
    };
    let icon = short("icon", status::ICON_CELLS_MAX)?;
    let badge = short("badge", status::BADGE_CELLS_MAX)?;
    ask(
        ctx,
        "tab.decorate",
        vec![Value::Number(*tab), color, icon, badge],
    )
}

/// `rusty.ui.tab.clear(tab)`: takes this mod's decoration off the tab.
fn tab_clear(ctx: &mut Ctx, args: &[Value]) -> Result<Value, String> {
    let Some(Value::Number(tab)) = args.first() else {
        return Err("bad argument #1 to 'rusty.ui.tab.clear' (tab number expected)".into());
    };
    ask(ctx, "tab.clear", vec![Value::Number(*tab)])
}

/// `rusty.ui.status.remove(id)`: false when this mod has no such segment.
fn status_remove(ctx: &mut Ctx, args: &[Value]) -> Result<Value, String> {
    let segment = text_arg(args, 0, "rusty.ui.status.remove")?.to_string();
    let found = ask(ctx, "status.remove", vec![Value::Str(segment.clone())])?;
    drop_callbacks(
        ctx,
        |c| matches!(&c.what, What::Status(id) if *id == segment),
    );
    Ok(found)
}

fn store_set(ctx: &mut Ctx, args: &[Value]) -> Result<Value, String> {
    let key = text_arg(args, 0, "rusty.store.set")?;
    let value = match args.get(1) {
        Some(Value::Str(text)) => StoredValue::Text(text.clone()),
        Some(Value::Number(n)) => StoredValue::Number(*n),
        Some(Value::Bool(b)) => StoredValue::Bool(*b),
        _ => {
            return Err(
                "bad argument #2 to 'rusty.store.set' (string, number or boolean expected)".into(),
            )
        }
    };
    match ctx.store.set(key, value) {
        Ok(()) => {
            ctx.store_dirty = true;
            Ok(Value::Bool(true))
        }
        // A full store is a condition the mod can handle, so it gets false rather than an error.
        Err(StoreError::TooManyKeys | StoreError::TooLarge) => Ok(Value::Bool(false)),
        Err(problem) => Err(format!("rusty.store.set: {problem}")),
    }
}

/// `rusty.notify`: a notification is `name: text`, and at most one per second per mod.
fn notify(ctx: &mut Ctx, args: &[Value]) -> Result<Value, String> {
    let text = text_arg(args, 0, "rusty.notify")?;
    let action = Action::Notify(format!("{}: {text}", ctx.name));
    action
        .check(ctx.permissions)
        .map_err(|refusal| refusal.to_string())?;
    let now = ctx.now();
    if !ctx.notify_limit.allow(now) {
        return Ok(Value::Bool(false));
    }
    Ok(Value::Bool(request(ctx, action)?))
}

/// Checks `action` against the mod's permissions and queues it. False when the queue is full.
fn request(ctx: &mut Ctx, action: Action) -> Result<bool, String> {
    action
        .check(ctx.permissions)
        .map_err(|refusal| refusal.to_string())?;
    if ctx.requests.len() >= ACTION_QUEUE_MAX {
        return Ok(false);
    }
    ctx.requests.push(action);
    Ok(true)
}

/// `require(name)`: the source of `name.luau` in the mod's folder.
fn require(ctx: &mut Ctx, args: &[Value]) -> Result<Value, String> {
    let name = text_arg(args, 0, "require")?;
    let file = manifest::module_file(name).ok_or_else(|| format!("bad module name `{name}`"))?;
    let path = ctx.mod_dir.join(file);
    let size = fs::metadata(&path)
        .map_err(|_| format!("module `{name}` not found"))?
        .len();
    if size > CODE_MAX as u64 {
        return Err(format!("module `{name}` is larger than {CODE_MAX} bytes"));
    }
    let source = fs::read_to_string(&path).map_err(|e| format!("module `{name}`: {e}"))?;
    Ok(Value::Str(source))
}

fn text_arg<'a>(args: &'a [Value], at: usize, func: &str) -> Result<&'a str, String> {
    match args.get(at) {
        Some(Value::Str(text)) => Ok(text),
        _ => Err(format!(
            "bad argument #{} to '{func}' (string expected)",
            at + 1
        )),
    }
}

fn pane_arg(args: &[Value], at: usize, func: &str) -> Result<PaneId, String> {
    match args.get(at) {
        Some(Value::Number(n)) if n.fract() == 0.0 && *n >= 1.0 && *n <= f64::from(u32::MAX) => {
            Ok(*n as PaneId)
        }
        _ => Err(format!(
            "bad argument #{} to '{func}' (pane number expected)",
            at + 1
        )),
    }
}

/// The text of a `print` or `warn` call: the engine sends its arguments as strings, joined.
fn joined(args: &[Value]) -> String {
    let texts: Vec<&str> = args
        .iter()
        .filter_map(|arg| match arg {
            Value::Str(text) => Some(text.as_str()),
            _ => None,
        })
        .collect();
    texts.join("\t")
}

/// Reads a mod's source file, refusing files over the code limit before reading them.
fn read_code(path: &Path) -> Result<Vec<u8>, String> {
    let name = path.display();
    let size = fs::metadata(path)
        .map_err(|e| format!("{name}: {e}"))?
        .len();
    if size > CODE_MAX as u64 {
        return Err(format!("{name} is larger than {CODE_MAX} bytes"));
    }
    fs::read(path).map_err(|e| format!("{name}: {e}"))
}

/// The store on disk. A damaged file is set aside as `store.corrupt.txt` and the mod starts with
/// an empty store; the returned message tells the user.
fn load_store(path: &Path) -> (Store, Option<String>) {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return (Store::new(), None),
        Err(e) => return (Store::new(), Some(format!("store not read: {e}"))),
    };
    match Store::parse(&text) {
        Ok(store) => (store, None),
        Err(problem) => {
            let set_aside = path.with_file_name("store.corrupt.txt");
            let _ = fs::rename(path, &set_aside);
            (
                Store::new(),
                Some(format!(
                    "stored data was damaged ({problem}), set aside as store.corrupt.txt"
                )),
            )
        }
    }
}

/// Writes the store if it changed: to a temporary file, then renamed over the old one.
fn save_store(ctx: &mut Ctx) {
    if !ctx.store_dirty {
        return;
    }
    let Some(path) = ctx.store_path.clone() else {
        ctx.store_dirty = false;
        return;
    };
    let tmp = path.with_extension("txt.tmp");
    let result = path
        .parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|()| fs::write(&tmp, ctx.store.to_text()))
        .and_then(|()| fs::rename(&tmp, &path));
    match result {
        Ok(()) => ctx.store_dirty = false,
        Err(e) => ctx.log("error", &format!("store not saved: {e}")),
    }
}

fn append_line(path: &Path, line: &str) {
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{line}");
    }
}

/// A message on one line, with its control characters turned into spaces.
fn one_line(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

fn join_errors(errors: Vec<manifest::ManifestError>) -> String {
    errors
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ")
}

/// The words for a failed engine call, as the mod's notice shows them.
fn describe(failure: &Failure) -> String {
    match failure.code {
        ffi::RL_ERR_BUDGET => "ran past its time budget".into(),
        ffi::RL_ERR_MEMORY => "reached its memory limit".into(),
        ffi::RL_ERR_INTERNAL => format!("internal engine error: {}", failure.message),
        ffi::RL_ERR_COMPILE => format!("syntax error: {}", failure.message),
        _ => failure.message.clone(),
    }
}
