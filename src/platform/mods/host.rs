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

use super::ffi::{self, Engine, Failure, HostFn, Vm};
use crate::core::mods::actions::{Action, Permissions, Refusal};
use crate::core::mods::events::{Event, EventKind, PaneId, Subscriptions, Verdict};
use crate::core::mods::limits::{
    ErrorWindow, RateLimit, ACTION_QUEUE_MAX, CODE_MAX, HANDLERS_MAX, LOG_PER_SECOND,
    NOTIFY_PER_SECOND,
};
use crate::core::mods::manifest::{self, Manifest};
use crate::core::mods::store::{Store, StoreError, Value as StoredValue};
use crate::core::mods::value::{self, Value};
use std::cell::RefCell;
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

/// Ids the engine calls the host with (`RL_HOST_REQUIRE`, `RL_HOST_PRINT`, `RL_HOST_WARN`).
const REQUIRE: u32 = 0xFFFF_FFF0;
const PRINT: u32 = 0xFFFF_FFF1;
const WARN: u32 = 0xFFFF_FFF2;

/// The API a mod sees, as dotted paths and their ids. Every path is a function.
const API: [(&str, u32); 12] = [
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
];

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

impl Options {
    /// The defaults, from the environment.
    pub fn from_environment() -> Options {
        let var = |name: &str| {
            std::env::var_os(name)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        let roaming = var("APPDATA").unwrap_or_default();
        let local = var("LOCALAPPDATA").map(|dir| dir.join("Rusty"));
        Options {
            mods_dir: roaming.join("Rusty").join("mods"),
            data_dir: local.as_ref().map(|dir| dir.join("mod-data")),
            log_path: local.map(|dir| dir.join(LOG_FILE)),
            engine_path: None,
        }
    }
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
        }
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

    /// Passes an event to every mod that subscribed to it, in order. Returns `Consume` when a
    /// `key` handler asked for the key to be swallowed; the first such handler ends the dispatch.
    pub fn dispatch(&mut self, event: &Event) -> Verdict {
        if !self.subs.listens(event.kind()) {
            return Verdict::Pass;
        }
        self.deliver(None, event)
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
                self.deliver(Some(index), &Event::Startup);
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
    fn deliver(&mut self, only: Option<usize>, event: &Event) -> Verdict {
        let kind = event.kind();
        let Ok(args) = value::encode_args(&[event.payload()]) else {
            return Verdict::Pass;
        };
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
                if let Some(Value::Str(verdict)) = self.invoke(index, handle, &args) {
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
            self.deliver(Some(index), &Event::Shutdown);
        }
        self.stop(index);
        self.mods[index].state = State::Disabled("closed".into());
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
                let pane = pane_arg(&args, 1, "rusty.pane.send_text")?;
                let action = Action::SendText {
                    pane,
                    text: text.into(),
                };
                Value::Bool(request(ctx, action)?)
            }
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
    // The same function may still be subscribed to another event: then the handle stays.
    if !ctx
        .handlers
        .iter()
        .any(|handler| handler.handle == removed.handle)
    {
        ctx.released.push(removed.handle);
    }
    Ok(Value::Bool(true))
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
