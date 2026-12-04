//! The C ABI of `rusty_mods.dll` (the `mods-dll/` crate), the mods host that `rterm.exe` loads
//! when a mod is enabled (`platform::mods::loader` is the other side). Every value crosses as
//! `core::mods::value` encoding, so the two sides share one format.
//!
//! * `rm_abi_version()` gives the version of this ABI; rterm refuses another one.
//! * `rm_open(input, len)` returns a session, or null for bad input. `input` is an encoded list:
//!   `[mods_dir, data_dir | nil, log_path | nil, engine_path | nil]`.
//! * `rm_call(session, op, input, len, &out, &out_len, exe, user)` returns 0 or 1. `exe` (or
//!   null) is the caller's function for what only the window can answer while the call runs
//!   (`host::ExeFn`); `user` is passed back to it. `out` is valid until the
//!   next call on the same session, so the caller copies it first. Each operation is documented
//!   with its input and reply below. Every reply starts with the mask of event kinds some mod
//!   listens to (bit `kind as u8`), so the caller can skip events nobody wants.
//! * `rm_close(session)` runs each mod's `shutdown` and saves its data.
//!
//! A panic in this DLL aborts the whole terminal (`panic = "abort"`, as in every crate here). So
//! every path below validates its input and answers with an error code instead of unwrapping.

use super::host::{Exe, ExeFn, Host, Notice, Options, Request};
use crate::core::mods::actions::Action;
use crate::core::mods::events::{EventKind, Verdict};
use crate::core::mods::value::{self, Value};
use std::ffi::c_void;
use std::path::PathBuf;

/// The ABI version: rterm and this DLL must agree (`platform::mods::loader::ABI_VERSION`).
pub const ABI_VERSION: u32 = 2;

/// `OP_ENABLE`: input is a list of mod names; reply is `[mask, engine_loaded]`.
pub const OP_ENABLE: u32 = 1;
/// `OP_DISPATCH`: input is one byte (the event kind, `kind as u8`) then the encoded argument list
/// of the event; reply is `[mask, consume]`.
pub const OP_DISPATCH: u32 = 2;
/// `OP_TAKE`: no input; reply is `[mask, requests, notices]`. A request is
/// `[mod, kind, fields...]` (see [`action_fields`]); a notice is `[mod, message]`.
pub const OP_TAKE: u32 = 3;
/// `OP_FLUSH`: no input; saves the stores that changed. Reply is `[mask]`.
pub const OP_FLUSH: u32 = 4;
/// `OP_STATE`: no input; reply is `[mask, engine_loaded, statuses]`, a status being
/// `[name, version, active, reason | nil]`.
pub const OP_STATE: u32 = 5;
/// `OP_SETTINGS`: input is a list of `[mod, key, text]`, the `[mods.<name>]` values of the
/// config; reply is `[mask]`. Sent before `OP_ENABLE` and again when the config changes.
pub const OP_SETTINGS: u32 = 6;
/// `OP_INVOKE`: input is `[mod, id]`, a callback the mod gave to a key or a palette entry;
/// reply is `[mask, ran]`.
pub const OP_INVOKE: u32 = 7;
/// `OP_TIMERS`: no input; reply is `[mask, wait | nil, background wait | nil]`, the ms until
/// the next timer of all and of those that run with the window not in front.
pub const OP_TIMERS: u32 = 8;
/// `OP_TICK`: input is `[focused]`; runs the timers that are due. Reply is `[mask]`.
pub const OP_TICK: u32 = 9;

/// One open host and the reply of its last call.
pub struct Session {
    host: Host,
    reply: Vec<u8>,
}

#[no_mangle]
pub extern "C" fn rm_abi_version() -> u32 {
    ABI_VERSION
}

/// Opens a session with the options in `input`.
///
/// # Safety
/// `input` must be valid for `len` bytes (or null with `len` 0) for the duration of the call. The
/// result must be passed to [`rm_close`] once, and to no other function after that.
#[no_mangle]
pub unsafe extern "C" fn rm_open(input: *const u8, len: usize) -> *mut Session {
    // SAFETY: the caller's guarantee for `bytes`.
    let Some(options) = options_from(unsafe { bytes(input, len) }) else {
        return std::ptr::null_mut();
    };
    Box::into_raw(Box::new(Session {
        host: Host::new(options),
        reply: Vec::new(),
    }))
}

/// Runs operation `op` of `session`. Returns 0 and sets `out`/`out_len` to the reply, or 1 when
/// the operation is unknown or its input is malformed.
///
/// # Safety
/// `session` must come from [`rm_open`] and not be closed. `input` is as for `rm_open`. `out` and
/// `out_len` must be valid for writes. `exe`, when given, must be callable with `user` until this
/// call returns, and must not call into this session.
#[no_mangle]
pub unsafe extern "C" fn rm_call(
    session: *mut Session,
    op: u32,
    input: *const u8,
    len: usize,
    out: *mut *const u8,
    out_len: *mut usize,
    exe: Option<ExeFn>,
    user: *mut c_void,
) -> i32 {
    if session.is_null() || out.is_null() || out_len.is_null() {
        return 1;
    }
    // SAFETY: a live session from `rm_open`; the caller makes no other call on it meanwhile.
    let session = unsafe { &mut *session };
    // SAFETY: the caller's guarantee for `bytes`.
    let input = unsafe { bytes(input, len) };
    // The caller's function is good for this call only.
    session.host.exe().set(exe.map(|call| Exe { call, user }));
    let reply = session.serve(op, input);
    session.host.exe().set(None);
    let Some(reply) = reply else {
        return 1;
    };
    session.reply = reply;
    // SAFETY: `out` and `out_len` are valid for writes (checked above). The reply stays in the
    // session until the next call on it, which is as long as the caller reads it.
    unsafe {
        *out = session.reply.as_ptr();
        *out_len = session.reply.len();
    }
    0
}

/// Closes a session: its mods are shut down and their data saved.
///
/// # Safety
/// `session` must come from [`rm_open`] and be closed only once.
#[no_mangle]
pub unsafe extern "C" fn rm_close(session: *mut Session) {
    if session.is_null() {
        return;
    }
    // SAFETY: from `Box::into_raw` in `rm_open`, and the caller does not use it again.
    drop(unsafe { Box::from_raw(session) });
}

/// The bytes at `input`, or nothing when there are none.
///
/// # Safety
/// `input` must be valid for `len` bytes (or null with `len` 0) for the lifetime `'a`.
unsafe fn bytes<'a>(input: *const u8, len: usize) -> &'a [u8] {
    if input.is_null() || len == 0 {
        return &[];
    }
    // SAFETY: the caller guarantees `len` readable bytes at `input`.
    unsafe { std::slice::from_raw_parts(input, len) }
}

impl Session {
    /// The reply of operation `op` on `input`, encoded; `None` when the call is refused.
    fn serve(&mut self, op: u32, input: &[u8]) -> Option<Vec<u8>> {
        let values = match op {
            OP_ENABLE => {
                let names = names_from(input)?;
                let refs: Vec<&str> = names.iter().map(String::as_str).collect();
                self.host.enable(&refs);
                vec![Value::Bool(self.host.engine_loaded())]
            }
            OP_DISPATCH => {
                let (&byte, args) = input.split_first()?;
                let kind = kind_from(byte)?;
                let verdict = self.host.dispatch(kind, args);
                vec![Value::Bool(verdict == Verdict::Consume)]
            }
            OP_TAKE => {
                let requests = self
                    .host
                    .take_requests()
                    .iter()
                    .map(request_value)
                    .collect();
                let notices = self.host.take_notices().iter().map(notice_value).collect();
                vec![Value::List(requests), Value::List(notices)]
            }
            OP_FLUSH => {
                self.host.flush();
                Vec::new()
            }
            OP_SETTINGS => {
                self.host.set_settings(settings_from(input)?);
                Vec::new()
            }
            OP_INVOKE => {
                let Ok(Value::List(fields)) = value::decode(input) else {
                    return None;
                };
                let [Value::Str(who), Value::Number(id)] = fields.as_slice() else {
                    return None;
                };
                vec![Value::Bool(self.host.invoke_callback(who, *id as u32))]
            }
            OP_TIMERS => {
                let (all, background) = self.host.timers();
                let wait = |w: Option<u64>| w.map_or(Value::Nil, |ms| Value::Number(ms as f64));
                vec![wait(all), wait(background)]
            }
            OP_TICK => {
                let focused = matches!(value::decode(input), Ok(Value::List(f)) if f.first() == Some(&Value::Bool(true)));
                self.host.tick(focused);
                Vec::new()
            }
            OP_STATE => {
                let statuses = self
                    .host
                    .statuses()
                    .into_iter()
                    .map(|s| {
                        Value::List(vec![
                            Value::Str(s.name),
                            Value::Str(s.version),
                            Value::Bool(s.active),
                            s.reason.map_or(Value::Nil, Value::Str),
                        ])
                    })
                    .collect();
                vec![
                    Value::Bool(self.host.engine_loaded()),
                    Value::List(statuses),
                ]
            }
            _ => return None,
        };
        // Every reply starts with the listen mask, then the operation's own values.
        let mut reply = vec![Value::Number(listen_mask(&self.host) as f64)];
        reply.extend(values);
        value::encode(&Value::List(reply)).ok()
    }
}

/// The event kinds some mod listens to, one bit each (`kind as u8`).
fn listen_mask(host: &Host) -> u64 {
    EventKind::ALL
        .iter()
        .filter(|kind| host.listens(**kind))
        .fold(0u64, |mask, kind| mask | (1u64 << (*kind as u8)))
}

/// The event kind with discriminant `byte`, if there is one.
fn kind_from(byte: u8) -> Option<EventKind> {
    EventKind::ALL
        .iter()
        .copied()
        .find(|kind| *kind as u8 == byte)
}

fn options_from(input: &[u8]) -> Option<Options> {
    let Ok(Value::List(items)) = value::decode(input) else {
        return None;
    };
    let path = |at: usize| match items.get(at) {
        Some(Value::Str(text)) => Some(PathBuf::from(text)),
        _ => None,
    };
    Some(Options {
        mods_dir: path(0)?,
        data_dir: path(1),
        log_path: path(2),
        engine_path: path(3),
    })
}

fn settings_from(input: &[u8]) -> Option<Vec<(String, String, String)>> {
    let Ok(Value::List(items)) = value::decode(input) else {
        return None;
    };
    items
        .into_iter()
        .map(|item| match item {
            Value::List(fields) => match fields.as_slice() {
                [Value::Str(name), Value::Str(key), Value::Str(text)] => {
                    Some((name.clone(), key.clone(), text.clone()))
                }
                _ => None,
            },
            _ => None,
        })
        .collect()
}

fn names_from(input: &[u8]) -> Option<Vec<String>> {
    let Ok(Value::List(items)) = value::decode(input) else {
        return None;
    };
    items
        .into_iter()
        .map(|item| match item {
            Value::Str(name) => Some(name),
            _ => None,
        })
        .collect()
}

/// `[mod, kind, fields...]`: the kinds are `run_action`, `send_text`, `notify` (what the host API
/// makes). Anything else is sent as `unsupported`, and the window refuses it.
fn request_value(request: &Request) -> Value {
    let mut fields = vec![Value::Str(request.mod_name.clone())];
    fields.extend(action_fields(&request.action));
    Value::List(fields)
}

fn action_fields(action: &Action) -> Vec<Value> {
    match action {
        Action::RunAction(name) => vec![text("run_action"), Value::Str(name.clone())],
        Action::SendText { pane, text: sent } => vec![
            text("send_text"),
            Value::Number(f64::from(*pane)),
            Value::Str(sent.clone()),
        ],
        Action::Notify(message) => vec![text("notify"), Value::Str(message.clone())],
        _ => vec![text("unsupported")],
    }
}

fn notice_value(notice: &Notice) -> Value {
    Value::List(vec![
        Value::Str(notice.mod_name.clone()),
        Value::Str(notice.message.clone()),
    ])
}

fn text(s: &str) -> Value {
    Value::Str(s.to_string())
}
