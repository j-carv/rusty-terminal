//! The mods on the window's side. The host (manifests, subscriptions, permissions, stores, the Luau
//! VMs) is `rusty_mods.dll`, built from `mods-dll/` and loaded by [`super::loader`] only when a mod
//! is enabled. This module encodes the events some mod listens to, sends them to the DLL, and hands
//! back what the mods asked for, already checked against their permissions. The rules are in
//! `docs/MODS.md`; the DLL's side of the protocol is `platform/mods/dll/exports.rs`.
//!
//! Everything runs on the thread that owns the window. Nothing here starts a thread or a timer.
//! With no mod enabled, nothing is loaded at all.

use super::loader::{Module, Session};
use crate::core::mods::actions::Action;
use crate::core::mods::events::{Event, EventKind, PaneId, Verdict};
use crate::core::mods::value::{self, Value};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// The file name of the mods host, next to `rterm.exe` or in `%LOCALAPPDATA%\Rusty`.
const DLL_FILE: &str = "rusty_mods.dll";
const LOG_FILE: &str = "mods.log";

/// The operations of the DLL (`dll/exports.rs`).
const OP_ENABLE: u32 = 1;
const OP_DISPATCH: u32 = 2;
const OP_TAKE: u32 = 3;
const OP_FLUSH: u32 = 4;
const OP_STATE: u32 = 5;
const OP_SETTINGS: u32 = 6;
const OP_INVOKE: u32 = 7;
const OP_TIMERS: u32 = 8;
const OP_TICK: u32 = 9;

/// What answers `rusty.<name>(args)` of mod `who` when only the window can: the value, or a
/// message that becomes the mod's error. It runs inside a call into the DLL, so it must not
/// use the [`Host`] it was given to.
pub type Ask<'a> = dyn FnMut(&str, &str, &[Value]) -> Result<Value, String> + 'a;

/// The answer when there is no window (tests of the host alone).
fn no_window(_who: &str, name: &str, _args: &[Value]) -> Result<Value, String> {
    Err(format!("rusty.{name}: there is no window to ask"))
}

/// Where the host finds mods, its data and its log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    /// One folder per mod: `%APPDATA%\Rusty\mods`.
    pub mods_dir: PathBuf,
    /// `%LOCALAPPDATA%\Rusty\mod-data`: one folder per mod, with its `store.txt`.
    /// `None` keeps the stores in memory only (nothing is saved).
    pub data_dir: Option<PathBuf>,
    /// `%LOCALAPPDATA%\Rusty\mods.log`; `None` writes no log.
    pub log_path: Option<PathBuf>,
    /// The Luau engine to load, instead of searching for it (tests use this).
    pub engine_path: Option<PathBuf>,
    /// The mods DLL to load, instead of searching for it (tests use this).
    pub module_path: Option<PathBuf>,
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
            module_path: None,
        }
    }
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

/// The mods of one window, as seen from the window: an open session of the DLL, once a mod was
/// enabled.
pub struct Host {
    options: Options,
    session: Option<Session>,
    /// Bit `kind as u8` is set when some mod listens to that kind (from the last reply).
    mask: u64,
    engine_loaded: bool,
    requests: Vec<Request>,
    notices: Vec<Notice>,
    /// The mods that could not be started because the DLL would not load: disabled, with why.
    unloaded: Vec<ModStatus>,
}

impl Host {
    /// A host that runs nothing yet. Loading waits for the first mod.
    pub fn new(options: Options) -> Host {
        Host {
            options,
            session: None,
            mask: 0,
            engine_loaded: false,
            requests: Vec::new(),
            notices: Vec::new(),
            unloaded: Vec::new(),
        }
    }

    /// Enables the mods `names`, in this order (which is the order events reach them). A mod that
    /// fails to load is reported and left disabled; the others load as usual. With an empty list
    /// nothing is loaded.
    pub fn enable(&mut self, names: &[&str]) {
        self.enable_with(names, &[], &mut no_window);
    }

    /// [`Host::enable`] with the values of `[mods.<name>]` (`(mod, key, text)`) and with `ask`
    /// answering what the mods want from the window while they start.
    pub fn enable_with(
        &mut self,
        names: &[&str],
        settings: &[(String, String, String)],
        ask: &mut Ask,
    ) {
        if names.is_empty() {
            return;
        }
        if self.session.is_none() {
            match self.open_session() {
                Ok(session) => {
                    self.session = Some(session);
                    self.unloaded.clear();
                }
                Err(reason) => {
                    self.disable_unloaded(names, &reason);
                    return;
                }
            }
        }
        self.set_settings(settings);
        let list = Value::List(names.iter().map(|n| text(n)).collect());
        let input = value::encode(&list).unwrap_or_default();
        if let Some(values) = self.exchange(OP_ENABLE, &input, ask) {
            self.engine_loaded = matches!(values.first(), Some(Value::Bool(true)));
        }
    }

    /// Gives the mods the values of `[mods.<name>]`: `(mod, key, text)`.
    pub fn set_settings(&mut self, settings: &[(String, String, String)]) {
        let triple =
            |(m, k, t): &(String, String, String)| Value::List(vec![text(m), text(k), text(t)]);
        let list = Value::List(settings.iter().map(triple).collect());
        let input = value::encode(&list).unwrap_or_default();
        self.exchange(OP_SETTINGS, &input, &mut no_window);
    }

    /// The mask of the event kinds some mod listens to (see [`Host::listens`]).
    pub fn mask(&self) -> u64 {
        self.mask
    }

    /// Passes an event to the mods that listen to it. Returns `Consume` when a `key` handler asked
    /// for the key to be swallowed.
    pub fn dispatch(&mut self, event: &Event) -> Verdict {
        self.dispatch_with(event, &mut no_window)
    }

    /// [`Host::dispatch`] with `ask` answering what the handlers want from the window.
    pub fn dispatch_with(&mut self, event: &Event, ask: &mut Ask) -> Verdict {
        let kind = event.kind();
        if !self.listens(kind) {
            return Verdict::Pass;
        }
        let Ok(args) = value::encode_args(&[event.payload()]) else {
            return Verdict::Pass;
        };
        let mut input = Vec::with_capacity(args.len() + 1);
        input.push(kind as u8);
        input.extend_from_slice(&args);
        match self.exchange(OP_DISPATCH, &input, ask).as_deref() {
            Some([Value::Bool(true)]) => Verdict::Consume,
            _ => Verdict::Pass,
        }
    }

    /// Runs callback `id` of mod `who` (the function it gave to a key or to a palette entry).
    /// False when the mod no longer runs or has no such callback.
    pub fn invoke_with(&mut self, who: &str, id: u32, ask: &mut Ask) -> bool {
        let call = Value::List(vec![text(who), Value::Number(f64::from(id))]);
        let input = value::encode(&call).unwrap_or_default();
        let reply = self.exchange(OP_INVOKE, &input, ask);
        matches!(reply.as_deref(), Some([Value::Bool(true)]))
    }

    /// Milliseconds until the next timer of a mod is due: of all the timers, and of those that
    /// run while the window is not in front. `None` when there is none.
    pub fn timers(&mut self) -> (Option<u64>, Option<u64>) {
        let wait = |value: Option<&Value>| match value {
            Some(Value::Number(ms)) => Some(*ms as u64),
            _ => None,
        };
        match self.exchange(OP_TIMERS, &[], &mut no_window) {
            Some(values) => (wait(values.first()), wait(values.get(1))),
            None => (None, None),
        }
    }

    /// Runs the timers that are due; with `focused` false, only the background ones.
    pub fn tick_with(&mut self, focused: bool, ask: &mut Ask) {
        let input = value::encode(&Value::List(vec![Value::Bool(focused)])).unwrap_or_default();
        self.exchange(OP_TICK, &input, ask);
    }

    /// The requests the mods made since the last call, in the order they were made.
    pub fn take_requests(&mut self) -> Vec<Request> {
        self.pull();
        std::mem::take(&mut self.requests)
    }

    /// The notices since the last call.
    pub fn take_notices(&mut self) -> Vec<Notice> {
        self.pull();
        std::mem::take(&mut self.notices)
    }

    /// Whether some mod listens to `kind`. The window checks this before it builds an event.
    pub fn listens(&self, kind: EventKind) -> bool {
        self.mask & (1u64 << (kind as u8)) != 0
    }

    /// Whether the mods engine is loaded (by the first mod that is enabled).
    pub fn engine_loaded(&self) -> bool {
        self.engine_loaded
    }

    /// The folder the mods are read from.
    pub fn mods_dir(&self) -> &Path {
        &self.options.mods_dir
    }

    /// Every enabled mod and whether it runs.
    pub fn statuses(&self) -> Vec<ModStatus> {
        if self.session.is_none() {
            return self.unloaded.clone();
        }
        let Some((_, values)) = self.reply(OP_STATE, &[], &mut no_window) else {
            return Vec::new();
        };
        match values.as_slice() {
            [Value::Bool(_), Value::List(list)] => list.iter().filter_map(status_from).collect(),
            _ => Vec::new(),
        }
    }

    /// Saves the data of every mod whose store changed.
    pub fn flush(&mut self) {
        self.exchange(OP_FLUSH, &[], &mut no_window);
    }

    /// The DLL, from the options or from the places rterm.exe looks in: next to it, then in
    /// `%LOCALAPPDATA%\Rusty`.
    fn module(&self) -> Result<Rc<Module>, String> {
        if let Some(path) = &self.options.module_path {
            return Module::load(path);
        }
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(Path::to_path_buf));
        let local = std::env::var_os("LOCALAPPDATA")
            .filter(|v| !v.is_empty())
            .map(|dir| PathBuf::from(dir).join("Rusty"));
        let mut problems = Vec::new();
        for path in exe_dir
            .into_iter()
            .chain(local)
            .map(|dir| dir.join(DLL_FILE))
            .filter(|path| path.is_file())
        {
            match Module::load(&path) {
                Ok(module) => return Ok(module),
                Err(problem) => problems.push(problem),
            }
        }
        if problems.is_empty() {
            Err(format!(
                "{DLL_FILE} not found next to rterm.exe or in %LOCALAPPDATA%\\Rusty"
            ))
        } else {
            Err(problems.join("; "))
        }
    }

    /// Loads the DLL and opens a host in it with the options.
    fn open_session(&self) -> Result<Session, String> {
        let module = self.module()?;
        let input = options_input(&self.options);
        Session::open(&module, &input).ok_or_else(|| "the mods host did not start".to_string())
    }

    /// The reply of `op` as its mask and its values, without the reply's own call bookkeeping.
    fn reply(&self, op: u32, input: &[u8], ask: &mut Ask) -> Option<(u64, Vec<Value>)> {
        let mut answer = |question: &[u8]| answer(question, ask);
        let bytes = self.session.as_ref()?.call(op, input, &mut answer)?;
        let Ok(Value::List(mut items)) = value::decode(&bytes) else {
            return None;
        };
        let mask = match items.first() {
            Some(Value::Number(n)) => *n as u64,
            _ => return None,
        };
        items.remove(0);
        Some((mask, items))
    }

    /// Runs `op`, keeps the mask it replies with, and returns the values after it.
    fn exchange(&mut self, op: u32, input: &[u8], ask: &mut Ask) -> Option<Vec<Value>> {
        let (mask, values) = self.reply(op, input, ask)?;
        self.mask = mask;
        Some(values)
    }

    /// Fetches the requests and notices the DLL has queued. Both `take_*` functions use it.
    fn pull(&mut self) {
        let Some(values) = self.exchange(OP_TAKE, &[], &mut no_window) else {
            return;
        };
        let [Value::List(requests), Value::List(notices)] = values.as_slice() else {
            return;
        };
        for item in requests {
            let Value::List(fields) = item else { continue };
            let (Some(Value::Str(mod_name)), Some(Value::Str(kind))) =
                (fields.first(), fields.get(1))
            else {
                continue;
            };
            match action_from(kind, &fields[2..]) {
                Some(action) => self.requests.push(Request {
                    mod_name: mod_name.clone(),
                    action,
                }),
                None => self.notice(
                    mod_name,
                    "refused request: not part of this version of the mod API".into(),
                ),
            }
        }
        for item in notices {
            let Value::List(fields) = item else { continue };
            if let [Value::Str(mod_name), Value::Str(message)] = fields.as_slice() {
                self.notices.push(Notice {
                    mod_name: mod_name.clone(),
                    message: message.clone(),
                });
            }
        }
    }

    /// The mods in `names` are disabled because the DLL would not load: one status and one notice
    /// each, and the reason is the same for all of them.
    fn disable_unloaded(&mut self, names: &[&str], reason: &str) {
        for name in names {
            if self.unloaded.iter().any(|s| s.name == *name) {
                continue;
            }
            self.unloaded.push(ModStatus {
                name: (*name).to_string(),
                version: String::new(),
                active: false,
                reason: Some(reason.to_string()),
            });
            self.notice(name, format!("disabled: {reason}"));
        }
    }

    /// Records a message about mod `name`: a notice for the user, and a line in the log.
    fn notice(&mut self, name: &str, message: String) {
        if let Some(path) = &self.options.log_path {
            append_line(path, &format!("{name} [host] {}", one_line(&message)));
        }
        self.notices.push(Notice {
            mod_name: name.to_string(),
            message,
        });
    }
}

fn text(s: &str) -> Value {
    Value::Str(s.to_string())
}

/// Answers one question of the DLL (`dll/host.rs`, `ask`): `[mod, function, arguments]`.
fn answer(question: &[u8], ask: &mut Ask) -> Result<Vec<u8>, String> {
    let Ok(Value::List(fields)) = value::decode(question) else {
        return Err("malformed question".into());
    };
    let [Value::Str(who), Value::Str(name), Value::List(args)] = fields.as_slice() else {
        return Err("malformed question".into());
    };
    let reply = ask(who, name, args)?;
    value::encode(&reply).map_err(|problem| problem.to_string())
}

/// The options as the DLL reads them (`dll/exports.rs`, `rm_open`).
fn options_input(options: &Options) -> Vec<u8> {
    let path = |p: &Path| Value::Str(p.display().to_string());
    let optional = |p: &Option<PathBuf>| p.as_deref().map_or(Value::Nil, path);
    let list = Value::List(vec![
        path(&options.mods_dir),
        optional(&options.data_dir),
        optional(&options.log_path),
        optional(&options.engine_path),
    ]);
    value::encode(&list).unwrap_or_default()
}

/// A request's kind and fields (`dll/exports.rs`, `action_fields`) as an action. `None` for a kind
/// this version of the window does not carry out.
fn action_from(kind: &str, fields: &[Value]) -> Option<Action> {
    Some(match (kind, fields) {
        ("run_action", [Value::Str(name)]) => Action::RunAction(name.clone()),
        ("send_text", [Value::Number(pane), Value::Str(text)]) => Action::SendText {
            pane: *pane as PaneId,
            text: text.clone(),
        },
        ("notify", [Value::Str(text)]) => Action::Notify(text.clone()),
        _ => return None,
    })
}

/// A status as the DLL sends it: `[name, version, active, reason | nil]`.
fn status_from(item: &Value) -> Option<ModStatus> {
    let Value::List(fields) = item else {
        return None;
    };
    match fields.as_slice() {
        [Value::Str(name), Value::Str(version), Value::Bool(active), reason] => Some(ModStatus {
            name: name.clone(),
            version: version.clone(),
            active: *active,
            reason: match reason {
                Value::Str(text) => Some(text.clone()),
                _ => None,
            },
        }),
        _ => None,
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
