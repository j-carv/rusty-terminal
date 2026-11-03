//! The C ABI of `rusty-luau.dll` (`mods/engine/rusty_luau.h`), bound by hand.
//!
//! The DLL is loaded with `LoadLibraryW` only when a mod is enabled, and every function is
//! resolved with `GetProcAddress`, so `rterm.exe` links nothing from it. [`Engine`] owns the
//! module; [`Vm`] owns one `rl_vm` and keeps the engine alive for as long as it exists.
//!
//! Status codes become [`Failure`]s with the engine's message. Bytes the engine hands back are
//! copied before the next call into the same VM, as the header requires.

use crate::sys::{kernel32, last_error, to_wide};
use std::ffi::{c_char, c_void, CStr, CString};
use std::path::Path;
use std::rc::Rc;

/// The ABI version this host speaks (`RL_ABI_VERSION`).
pub const ABI_VERSION: u32 = 1;

pub const RL_OK: i32 = 0;
pub const RL_ERR_RUNTIME: i32 = 1;
pub const RL_ERR_COMPILE: i32 = 2;
pub const RL_ERR_BUDGET: i32 = 3;
pub const RL_ERR_MEMORY: i32 = 4;
pub const RL_ERR_USAGE: i32 = 5;
pub const RL_ERR_INTERNAL: i32 = 6;

/// A host function the engine calls: `(user, id, args, args_len, out, out_len) -> status`.
/// Zero is success and `*out` holds the encoded result; nonzero is an error whose message is the
/// bytes in `*out`. The buffer must stay valid until the next host call or until the VM call returns.
pub type HostFn = unsafe extern "C" fn(
    user: *mut c_void,
    id: u32,
    args: *const u8,
    args_len: usize,
    out: *mut *const u8,
    out_len: *mut usize,
) -> i32;

/// `rl_config`.
#[repr(C)]
struct Config {
    memory_limit: usize,
    host: Option<HostFn>,
    user: *mut c_void,
}

/// Opaque `rl_vm`.
#[repr(C)]
struct RlVm {
    _private: [u8; 0],
}

type AbiVersionFn = unsafe extern "C" fn() -> u32;
type CreateFn = unsafe extern "C" fn(*const Config) -> *mut RlVm;
type DestroyFn = unsafe extern "C" fn(*mut RlVm);
type RegisterFn = unsafe extern "C" fn(*mut RlVm, *const c_char, u32) -> i32;
type SealFn = unsafe extern "C" fn(*mut RlVm) -> i32;
type RunFn = unsafe extern "C" fn(*mut RlVm, *const c_char, *const u8, usize, u32) -> i32;
type CallFn =
    unsafe extern "C" fn(*mut RlVm, u32, *const u8, usize, u32, *mut *const u8, *mut usize) -> i32;
type ReleaseFn = unsafe extern "C" fn(*mut RlVm, u32);
type LastErrorFn = unsafe extern "C" fn(*mut RlVm) -> *const c_char;
type MemoryUsedFn = unsafe extern "C" fn(*mut RlVm) -> usize;

/// The resolved functions of one loaded DLL. Plain function pointers, so copying is free.
#[derive(Clone, Copy)]
struct Api {
    create: CreateFn,
    destroy: DestroyFn,
    register: RegisterFn,
    seal: SealFn,
    run: RunFn,
    call: CallFn,
    release: ReleaseFn,
    last_error: LastErrorFn,
    memory_used: MemoryUsedFn,
}

/// A failed engine call: its status code and the message the engine gave.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub code: i32,
    pub message: String,
}

/// A loaded `rusty-luau.dll` with a matching ABI.
pub struct Engine {
    module: kernel32::Handle,
    api: Api,
}

/// Resolves `name` in `module`; `None` when the DLL does not export it.
fn symbol(module: kernel32::Handle, name: &CStr) -> Option<*const c_void> {
    // SAFETY: `module` is a module handle from LoadLibraryW and `name` is NUL-terminated.
    let p = unsafe { kernel32::GetProcAddress(module, name.as_ptr().cast()) };
    (!p.is_null()).then_some(p)
}

/// Resolves every function of the ABI, or `None` if one is missing.
fn resolve(module: kernel32::Handle) -> Option<(AbiVersionFn, Api)> {
    let abi = symbol(module, c"rl_abi_version")?;
    let create = symbol(module, c"rl_create")?;
    let destroy = symbol(module, c"rl_destroy")?;
    let register = symbol(module, c"rl_register")?;
    let seal = symbol(module, c"rl_seal")?;
    let run = symbol(module, c"rl_run")?;
    let call = symbol(module, c"rl_call")?;
    let release = symbol(module, c"rl_release")?;
    let last_error = symbol(module, c"rl_last_error")?;
    let memory_used = symbol(module, c"rl_memory_used")?;
    // SAFETY: each pointer is the export of the name it was looked up by, and the header gives
    // that export exactly the signature of the function type it is cast to.
    unsafe {
        Some((
            std::mem::transmute::<*const c_void, AbiVersionFn>(abi),
            Api {
                create: std::mem::transmute::<*const c_void, CreateFn>(create),
                destroy: std::mem::transmute::<*const c_void, DestroyFn>(destroy),
                register: std::mem::transmute::<*const c_void, RegisterFn>(register),
                seal: std::mem::transmute::<*const c_void, SealFn>(seal),
                run: std::mem::transmute::<*const c_void, RunFn>(run),
                call: std::mem::transmute::<*const c_void, CallFn>(call),
                release: std::mem::transmute::<*const c_void, ReleaseFn>(release),
                last_error: std::mem::transmute::<*const c_void, LastErrorFn>(last_error),
                memory_used: std::mem::transmute::<*const c_void, MemoryUsedFn>(memory_used),
            },
        ))
    }
}

impl Engine {
    /// Loads the DLL at `path` and checks its ABI version. Errors are for the mod's notice.
    pub fn load(path: &Path) -> Result<Rc<Engine>, String> {
        let text = path
            .to_str()
            .ok_or_else(|| format!("{}: path is not text", path.display()))?;
        let wide = to_wide(text);
        // SAFETY: `wide` is NUL-terminated UTF-16 and lives until the call returns.
        let module = unsafe { kernel32::LoadLibraryW(wide.as_ptr()) };
        if module.is_null() {
            return Err(format!("cannot load {}: {}", path.display(), last_error()));
        }
        let Some((abi_version, api)) = resolve(module) else {
            // SAFETY: `module` came from LoadLibraryW and nothing uses it after this.
            unsafe { kernel32::FreeLibrary(module) };
            return Err(format!("{} does not export the mod engine", path.display()));
        };
        // SAFETY: `abi_version` is the export `rl_abi_version`, which takes no arguments.
        let found = unsafe { abi_version() };
        if found != ABI_VERSION {
            // SAFETY: as above.
            unsafe { kernel32::FreeLibrary(module) };
            return Err(format!(
                "{} has ABI {found}, this host needs {ABI_VERSION}",
                path.display()
            ));
        }
        Ok(Rc::new(Engine { module, api }))
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        // SAFETY: `module` is ours (from LoadLibraryW) and every `Vm` that used it is gone, since
        // each one holds an `Rc` to this engine.
        unsafe { kernel32::FreeLibrary(self.module) };
    }
}

/// One VM of the engine. Not `Send`: it is used by the thread that owns the window.
pub struct Vm {
    engine: Rc<Engine>,
    raw: *mut RlVm,
}

impl Vm {
    /// Creates a VM with `memory_limit` bytes and `host` as its host function.
    ///
    /// # Safety
    /// `user` is handed to `host` on every host call. It must stay valid until this `Vm` is
    /// dropped, and Rust code must not touch what it points to while a call into this VM runs.
    pub unsafe fn create(
        engine: &Rc<Engine>,
        memory_limit: usize,
        host: HostFn,
        user: *mut c_void,
    ) -> Result<Vm, Failure> {
        let config = Config {
            memory_limit,
            host: Some(host),
            user,
        };
        // SAFETY: `config` is a live rl_config; the engine copies it before returning.
        let raw = unsafe { (engine.api.create)(&config) };
        if raw.is_null() {
            return Err(Failure {
                code: RL_ERR_INTERNAL,
                message: "the engine could not create a VM".into(),
            });
        }
        Ok(Vm {
            engine: Rc::clone(engine),
            raw,
        })
    }

    /// Registers a host function at a dotted path, such as `rusty.log`. Before `seal`.
    pub fn register(&mut self, path: &str, id: u32) -> Result<(), Failure> {
        let path = cstring(path)?;
        // SAFETY: `raw` is a live VM and `path` is NUL-terminated.
        let rc = unsafe { (self.engine.api.register)(self.raw, path.as_ptr(), id) };
        self.check(rc)
    }

    /// Runs the prelude and locks the API. After this, `run` and `call` are allowed.
    pub fn seal(&mut self) -> Result<(), Failure> {
        // SAFETY: `raw` is a live VM.
        let rc = unsafe { (self.engine.api.seal)(self.raw) };
        self.check(rc)
    }

    /// Compiles and runs a chunk in the mod's environment, within `budget_ms` (0 = unlimited).
    pub fn run(&mut self, chunk: &str, source: &[u8], budget_ms: u32) -> Result<(), Failure> {
        let chunk = cstring(chunk)?;
        // SAFETY: `raw` is live; `chunk` is NUL-terminated and `source` is valid for its length.
        let rc = unsafe {
            (self.engine.api.run)(
                self.raw,
                chunk.as_ptr(),
                source.as_ptr(),
                source.len(),
                budget_ms,
            )
        };
        self.check(rc)
    }

    /// Calls the function behind `handle` with an encoded argument list and returns the encoded
    /// first result (empty for nil), copied out of the engine's buffer.
    pub fn call(&mut self, handle: u32, args: &[u8], budget_ms: u32) -> Result<Vec<u8>, Failure> {
        let mut out: *const u8 = std::ptr::null();
        let mut out_len: usize = 0;
        // SAFETY: `raw` is live; `args` is valid for its length; `out` and `out_len` are valid
        // locations the engine writes on success only.
        let rc = unsafe {
            (self.engine.api.call)(
                self.raw,
                handle,
                args.as_ptr(),
                args.len(),
                budget_ms,
                &mut out,
                &mut out_len,
            )
        };
        self.check(rc)?;
        if out.is_null() || out_len == 0 {
            return Ok(Vec::new());
        }
        // SAFETY: on RL_OK the engine set `out` to `out_len` readable bytes, valid until the next
        // call into this VM, and we copy them before making one.
        Ok(unsafe { std::slice::from_raw_parts(out, out_len) }.to_vec())
    }

    /// Drops the engine's reference to a function handle.
    pub fn release(&mut self, handle: u32) {
        // SAFETY: `raw` is a live VM.
        unsafe { (self.engine.api.release)(self.raw, handle) };
    }

    /// Bytes the VM currently holds.
    pub fn memory_used(&self) -> usize {
        // SAFETY: `raw` is a live VM.
        unsafe { (self.engine.api.memory_used)(self.raw) }
    }

    fn check(&self, code: i32) -> Result<(), Failure> {
        if code == RL_OK {
            return Ok(());
        }
        // SAFETY: `raw` is a live VM; the message is valid until the next call, and is copied now.
        let message = unsafe { CStr::from_ptr((self.engine.api.last_error)(self.raw)) };
        Err(Failure {
            code,
            message: message.to_string_lossy().into_owned(),
        })
    }
}

impl Drop for Vm {
    fn drop(&mut self) {
        // SAFETY: `raw` is a live VM that nothing else destroys, and the engine is still loaded
        // because `self.engine` is dropped only after this.
        unsafe { (self.engine.api.destroy)(self.raw) };
    }
}

fn cstring(text: &str) -> Result<CString, Failure> {
    CString::new(text).map_err(|_| Failure {
        code: RL_ERR_USAGE,
        message: "text with a NUL character".into(),
    })
}
