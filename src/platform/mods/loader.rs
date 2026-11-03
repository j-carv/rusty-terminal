//! Loads `rusty_mods.dll` (the mods host, built from `mods-dll/`) for `platform::mods::host`. The DLL
//! is loaded only when a mod is enabled, and every function is resolved with `GetProcAddress`, so
//! `rterm.exe` links nothing from it. The operations and the encoding are documented in
//! `platform/mods/dll/exports.rs`, the other side of this ABI.
//!
//! [`Module`] owns the loaded DLL; [`Session`] owns one open host and keeps its module alive.

use crate::sys::{kernel32, last_error, to_wide};
use std::ffi::{c_void, CStr};
use std::path::Path;
use std::rc::Rc;

/// The ABI version this side speaks; the DLL's `rm_abi_version` must answer the same.
pub const ABI_VERSION: u32 = 1;

type AbiVersionFn = unsafe extern "C" fn() -> u32;
type OpenFn = unsafe extern "C" fn(*const u8, usize) -> *mut c_void;
type CallFn =
    unsafe extern "C" fn(*mut c_void, u32, *const u8, usize, *mut *const u8, *mut usize) -> i32;
type CloseFn = unsafe extern "C" fn(*mut c_void);

/// A loaded `rusty_mods.dll` with a matching ABI.
pub struct Module {
    handle: kernel32::Handle,
    open: OpenFn,
    call: CallFn,
    close: CloseFn,
}

/// Resolves `name` in `module`; `None` when the DLL does not export it.
fn symbol(module: kernel32::Handle, name: &CStr) -> Option<*const c_void> {
    // SAFETY: `module` is a module handle from LoadLibraryW and `name` is NUL-terminated.
    let p = unsafe { kernel32::GetProcAddress(module, name.as_ptr().cast()) };
    (!p.is_null()).then_some(p)
}

/// Releases a module that is not kept.
fn unload(module: kernel32::Handle) {
    // SAFETY: `module` came from LoadLibraryW and nothing uses it after this.
    unsafe { kernel32::FreeLibrary(module) };
}

impl Module {
    /// Loads the DLL at `path` and checks its ABI version. The error is for the mod's notice.
    pub fn load(path: &Path) -> Result<Rc<Module>, String> {
        let text = path
            .to_str()
            .ok_or_else(|| format!("{}: path is not text", path.display()))?;
        let wide = to_wide(text);
        // SAFETY: `wide` is NUL-terminated UTF-16 and lives until the call returns.
        let handle = unsafe { kernel32::LoadLibraryW(wide.as_ptr()) };
        if handle.is_null() {
            return Err(format!("cannot load {}: {}", path.display(), last_error()));
        }
        let (Some(abi), Some(open), Some(call), Some(close)) = (
            symbol(handle, c"rm_abi_version"),
            symbol(handle, c"rm_open"),
            symbol(handle, c"rm_call"),
            symbol(handle, c"rm_close"),
        ) else {
            unload(handle);
            return Err(format!("{} is not the mods host", path.display()));
        };
        // SAFETY: each pointer is the export of the name it was looked up by, and `dll/exports.rs`
        // gives that export exactly the signature of the function type it is cast to.
        let (abi, open, call, close) = unsafe {
            (
                std::mem::transmute::<*const c_void, AbiVersionFn>(abi),
                std::mem::transmute::<*const c_void, OpenFn>(open),
                std::mem::transmute::<*const c_void, CallFn>(call),
                std::mem::transmute::<*const c_void, CloseFn>(close),
            )
        };
        // SAFETY: `rm_abi_version` takes no arguments.
        let found = unsafe { abi() };
        if found != ABI_VERSION {
            unload(handle);
            return Err(format!(
                "{} has ABI {found}, this host needs {ABI_VERSION}",
                path.display()
            ));
        }
        Ok(Rc::new(Module {
            handle,
            open,
            call,
            close,
        }))
    }
}

impl Drop for Module {
    fn drop(&mut self) {
        unload(self.handle);
    }
}

/// One open host (`rm_open`). Closed on drop, before its module can be released.
pub struct Session {
    module: Rc<Module>,
    raw: *mut c_void,
}

impl Session {
    /// Opens a host with the options encoded in `input`; `None` when the DLL refuses them.
    pub fn open(module: &Rc<Module>, input: &[u8]) -> Option<Session> {
        // SAFETY: `input` is valid for its length during the call.
        let raw = unsafe { (module.open)(input.as_ptr(), input.len()) };
        (!raw.is_null()).then(|| Session {
            module: Rc::clone(module),
            raw,
        })
    }

    /// Runs operation `op` with `input` and copies the reply out. `None` when the DLL refuses it.
    pub fn call(&self, op: u32, input: &[u8]) -> Option<Vec<u8>> {
        let mut out: *const u8 = std::ptr::null();
        let mut out_len: usize = 0;
        // SAFETY: `raw` is live (it is closed only in `drop`); `input` is valid for its length;
        // `out` and `out_len` are valid for writes.
        let rc = unsafe {
            (self.module.call)(
                self.raw,
                op,
                input.as_ptr(),
                input.len(),
                &mut out,
                &mut out_len,
            )
        };
        if rc != 0 {
            return None;
        }
        if out_len == 0 {
            return Some(Vec::new());
        }
        if out.is_null() {
            return None;
        }
        // SAFETY: on success the DLL set `out` to `out_len` readable bytes, valid until the next
        // call on this session; they are copied before any other call.
        Some(unsafe { std::slice::from_raw_parts(out, out_len) }.to_vec())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: `raw` came from `rm_open` and is closed only here. `module` (kept by this
        // session) is still loaded, since its field is dropped after this.
        unsafe { (self.module.close)(self.raw) };
    }
}
