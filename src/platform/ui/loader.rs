//! Loads `rusty_ui.dll` (the settings TUI, built from `ui-dll/`) when the settings modal opens. The
//! DLL is loaded by its first opening and kept until the window closes, and every function is
//! resolved with `GetProcAddress`, so `rterm.exe` links nothing from it. The ABI is documented in
//! `platform/ui/dll/exports.rs`, the other side of this file.
//!
//! [`Module`] owns the loaded DLL; [`Session`] owns one open settings session and keeps its
//! module alive.

use crate::sys::{kernel32, last_error, to_wide};
use std::ffi::{c_void, CStr};
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// The ABI version this side speaks; the DLL's `ru_abi_version` must answer the same.
pub const ABI_VERSION: u32 = 2;

/// The file name of the DLL, next to `rterm.exe` or in `%LOCALAPPDATA%\Rusty`.
pub const DLL_FILE: &str = "rusty_ui.dll";

type AbiVersionFn = unsafe extern "C" fn() -> u32;
type OpenFn =
    unsafe extern "C" fn(*const u8, usize, *const u8, usize, u32, u32, u32) -> *mut c_void;
type InputFn = unsafe extern "C" fn(*mut c_void, *const u8, usize) -> i32;
type ResizeFn = unsafe extern "C" fn(*mut c_void, u32, u32) -> i32;
type BytesFn = unsafe extern "C" fn(*mut c_void, *mut *const u8, *mut usize) -> i32;
type CloseFn = unsafe extern "C" fn(*mut c_void);
type SetTextFn = unsafe extern "C" fn(*mut c_void, *const u8, usize) -> i32;
type NoticeFn = unsafe extern "C" fn(*mut c_void, u32, *const u8, usize) -> i32;

/// The functions of a loaded `rusty_ui.dll`.
struct Functions {
    open: OpenFn,
    input: InputFn,
    resize: ResizeFn,
    output: BytesFn,
    actions: BytesFn,
    close: CloseFn,
    set_text: SetTextFn,
    notice: NoticeFn,
}

/// A loaded `rusty_ui.dll` with a matching ABI.
pub struct Module {
    handle: kernel32::Handle,
    functions: Functions,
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
    /// Loads the DLL at `path` and checks its ABI version. The error is for the user's notice.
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
        let names = (
            symbol(handle, c"ru_abi_version"),
            symbol(handle, c"ru_open"),
            symbol(handle, c"ru_input"),
            symbol(handle, c"ru_resize"),
            symbol(handle, c"ru_output"),
            symbol(handle, c"ru_take_actions"),
            symbol(handle, c"ru_close"),
            symbol(handle, c"ru_set_text"),
            symbol(handle, c"ru_notice"),
        );
        let (
            Some(abi),
            Some(open),
            Some(input),
            Some(resize),
            Some(output),
            Some(actions),
            Some(close),
            Some(set_text),
            Some(notice),
        ) = names
        else {
            unload(handle);
            return Err(format!("{} is not the settings DLL", path.display()));
        };
        // SAFETY: each pointer is the export of the name it was looked up by, and
        // `platform/ui/dll/exports.rs` gives that export exactly the signature of the function
        // type it is cast to.
        let (abi, functions) = unsafe {
            (
                std::mem::transmute::<*const c_void, AbiVersionFn>(abi),
                Functions {
                    open: std::mem::transmute::<*const c_void, OpenFn>(open),
                    input: std::mem::transmute::<*const c_void, InputFn>(input),
                    resize: std::mem::transmute::<*const c_void, ResizeFn>(resize),
                    output: std::mem::transmute::<*const c_void, BytesFn>(output),
                    actions: std::mem::transmute::<*const c_void, BytesFn>(actions),
                    close: std::mem::transmute::<*const c_void, CloseFn>(close),
                    set_text: std::mem::transmute::<*const c_void, SetTextFn>(set_text),
                    notice: std::mem::transmute::<*const c_void, NoticeFn>(notice),
                },
            )
        };
        // SAFETY: `ru_abi_version` takes no arguments.
        let found = unsafe { abi() };
        if found != ABI_VERSION {
            unload(handle);
            return Err(format!(
                "{} has ABI {found}, this terminal needs {ABI_VERSION}",
                path.display()
            ));
        }
        Ok(Rc::new(Module { handle, functions }))
    }

    /// The DLL, from the places `rterm.exe` looks in: next to it, then in `%LOCALAPPDATA%\Rusty`.
    pub fn find() -> Result<Rc<Module>, String> {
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
}

impl Drop for Module {
    fn drop(&mut self) {
        unload(self.handle);
    }
}

/// One open settings session (`ru_open`). Closed on drop, before its module can be released.
pub struct Session {
    module: Rc<Module>,
    raw: *mut c_void,
}

impl Session {
    /// Opens a session on the config text `cfg` that saves to `path`, sized `cols` x `rows`.
    /// `None` when the DLL refuses it.
    pub fn open(
        module: &Rc<Module>,
        cfg: &str,
        path: &Path,
        (cols, rows): (u32, u32),
        pictures: bool,
    ) -> Option<Session> {
        let path = path.to_string_lossy();
        let flags = u32::from(pictures);
        // SAFETY: both buffers are valid for their lengths during the call; `ru_open` copies what
        // it keeps.
        let raw = unsafe {
            (module.functions.open)(
                cfg.as_ptr(),
                cfg.len(),
                path.as_ptr(),
                path.len(),
                cols,
                rows,
                flags,
            )
        };
        (!raw.is_null()).then(|| Session {
            module: Rc::clone(module),
            raw,
        })
    }

    /// Feeds one input (VT bytes) to the session. Negative when the DLL refuses it.
    pub fn input(&self, bytes: &[u8]) -> i32 {
        // SAFETY: `raw` is live (closed only in `drop`); `bytes` is valid for its length.
        unsafe { (self.module.functions.input)(self.raw, bytes.as_ptr(), bytes.len()) }
    }

    /// Sets the size of the session's screen, in cells.
    pub fn resize(&self, cols: u32, rows: u32) -> i32 {
        // SAFETY: `raw` is live (closed only in `drop`).
        unsafe { (self.module.functions.resize)(self.raw, cols, rows) }
    }

    /// Replaces the session's working text (the file changed, or a revert). Nothing is reported
    /// back for it.
    pub fn set_text(&self, text: &str) -> i32 {
        // SAFETY: `raw` is live (closed only in `drop`); `text` is valid for its length.
        unsafe { (self.module.functions.set_text)(self.raw, text.as_ptr(), text.len()) }
    }

    /// Shows `text` to the user as a toast of kind `kind` (`core::modal::NOTICE_*`).
    pub fn notice(&self, kind: u32, text: &str) -> i32 {
        // SAFETY: `raw` is live (closed only in `drop`); `text` is valid for its length.
        unsafe { (self.module.functions.notice)(self.raw, kind, text.as_ptr(), text.len()) }
    }

    /// The VT bytes that redraw the session's screen since the last call.
    pub fn output(&self) -> Option<Vec<u8>> {
        self.copy_out(self.module.functions.output)
    }

    /// The action records the session queued since the last call.
    pub fn actions(&self) -> Option<Vec<u8>> {
        self.copy_out(self.module.functions.actions)
    }

    /// Calls one of the byte-returning exports and copies its buffer out; the buffer is the DLL's
    /// until the next call on this session, so it is copied before anything else runs.
    fn copy_out(&self, f: BytesFn) -> Option<Vec<u8>> {
        let mut out: *const u8 = std::ptr::null();
        let mut out_len: usize = 0;
        // SAFETY: `raw` is live; `out` and `out_len` are valid for writes.
        let rc = unsafe { f(self.raw, &mut out, &mut out_len) };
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
        // call on this session; they are copied here.
        Some(unsafe { std::slice::from_raw_parts(out, out_len) }.to_vec())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: `raw` came from `ru_open` and is closed only here. `module` (kept by this
        // session) is still loaded, since its field is dropped after this.
        unsafe { (self.module.functions.close)(self.raw) };
    }
}
