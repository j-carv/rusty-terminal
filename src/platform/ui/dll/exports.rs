//! The C ABI of `rusty_ui.dll` (the `ui-dll/` crate), the other side of `platform/ui/loader.rs`.
//! It wraps `ui::host::Host`, which holds all the logic; this file only moves bytes across.
//!
//! Every function is `extern "C"`; the handle is opaque (`ru_open` returns it, `ru_close` frees
//! it). Byte buffers an export returns are owned by the handle and stay valid until the next
//! call on that same handle: copy them at once. Return codes: 0 is success, negative is an
//! error (-1 null handle, -2 bad input). The workspace builds with `panic = "abort"`, so a panic
//! ends the terminal (the crash log of `platform::crash` records it).
//!
//! | export | meaning |
//! | --- | --- |
//! | `ru_abi_version()` | the ABI version (`ABI_VERSION`); the host refuses any other |
//! | `ru_open(cfg, cfg_len, path, path_len, cols, rows, flags)` | a session on the config text, saving to `path`; null when it cannot start |
//! | `ru_input(h, bytes, len)` | one key or mouse report as VT bytes (decoded as a terminal's input) |
//! | `ru_resize(h, cols, rows)` | the size of the virtual screen, in cells |
//! | `ru_output(h, &ptr, &len)` | the VT bytes that redraw the changes (empty when none) |
//! | `ru_take_actions(h, &ptr, &len)` | the action records of `ui::host` (changed, flush, revert, close, wake-up) |
//! | `ru_set_text(h, cfg, len)` | replaces the working text (the file changed, or a revert); the cursor stays |
//! | `ru_notice(h, kind, msg, len)` | a toast for the user (`NOTICE_*` kinds) |
//! | `ru_close(h)` | frees the session |
//!
//! ABI 2 (docs/MODAL-UI.md): the DLL no longer writes the file; `ACTION_CHANGED` carries the text.
//! ABI 3: `ru_open` with `FLAG_COMMANDS` opens the command palette on the rows in `cfg`
//! (`core::commands::encode`); its answer is `ACTION_PICK`.

use crate::core::modal::{FLAG_COMMANDS, FLAG_PICTURES};
use crate::ui::host::Host;
use std::ffi::c_void;
use std::path::PathBuf;

/// The ABI version this DLL speaks; `platform/ui/loader.rs` checks it.
pub const ABI_VERSION: u32 = 3;

/// A session and the buffer its last byte-returning call handed out.
pub struct Handle {
    host: Host,
    out: Vec<u8>,
}

/// The bytes at `ptr` (`len` of them), or an empty slice for a null or empty input.
///
/// # Safety
/// When `len` is not zero, `ptr` must be valid for reads of `len` bytes for the duration of the
/// call. The caller (the host) passes a buffer it owns.
unsafe fn input_bytes<'a>(ptr: *const u8, len: usize) -> Option<&'a [u8]> {
    if len == 0 {
        return Some(&[]);
    }
    if ptr.is_null() {
        return None;
    }
    // SAFETY: the caller guarantees `ptr` is valid for `len` reads during this call (see above).
    Some(unsafe { std::slice::from_raw_parts(ptr, len) })
}

/// Stores `bytes` in the handle and returns them through `out`/`out_len`.
///
/// # Safety
/// `out` and `out_len` must be valid for writes; `h` must be a live handle from `ru_open`.
unsafe fn hand_out(
    h: &mut Handle,
    bytes: Vec<u8>,
    out: *mut *const u8,
    out_len: *mut usize,
) -> i32 {
    if out.is_null() || out_len.is_null() {
        return -2;
    }
    h.out = bytes;
    // SAFETY: `out` and `out_len` are valid for writes (checked above and guaranteed by the
    // caller); the pointer is into `h.out`, which lives until the next call on this handle.
    unsafe {
        *out = h.out.as_ptr();
        *out_len = h.out.len();
    }
    0
}

/// The ABI version of this DLL.
#[no_mangle]
pub extern "C" fn ru_abi_version() -> u32 {
    ABI_VERSION
}

/// Opens a session on `cfg` (UTF-8 config text) that saves to `path` (UTF-8), sized `cols` x `rows`.
/// `flags` takes [`FLAG_PICTURES`], or [`FLAG_COMMANDS`] for the command palette (`cfg` is then
/// its list of rows). Returns null when the arguments are not valid.
///
/// # Safety
/// `cfg` and `path` must be valid for reads of their lengths for the duration of the call.
#[no_mangle]
pub unsafe extern "C" fn ru_open(
    cfg: *const u8,
    cfg_len: usize,
    path: *const u8,
    path_len: usize,
    cols: u32,
    rows: u32,
    flags: u32,
) -> *mut c_void {
    // SAFETY: the caller guarantees both buffers are valid for their lengths during the call.
    let cfg = unsafe { input_bytes(cfg, cfg_len) };
    // SAFETY: as above, for the path buffer.
    let path = unsafe { input_bytes(path, path_len) };
    let (Some(cfg), Some(path)) = (cfg, path) else {
        return std::ptr::null_mut();
    };
    let text = String::from_utf8_lossy(cfg);
    let path = PathBuf::from(String::from_utf8_lossy(path).into_owned());
    let size = (cols.max(1) as usize, rows.max(1) as usize);
    let host = if flags & FLAG_COMMANDS != 0 {
        Host::commands(&text, size)
    } else {
        Host::open(&text, path, size, flags & FLAG_PICTURES != 0)
    };
    Box::into_raw(Box::new(Handle {
        host,
        out: Vec::new(),
    }))
    .cast()
}

/// Feeds one input (VT bytes) to the session.
///
/// # Safety
/// `h` must be a live handle from `ru_open`; `bytes` valid for reads of `len` bytes.
#[no_mangle]
pub unsafe extern "C" fn ru_input(h: *mut c_void, bytes: *const u8, len: usize) -> i32 {
    if h.is_null() {
        return -1;
    }
    // SAFETY: `h` came from `ru_open` and is live (the caller frees it only with `ru_close`).
    let handle = unsafe { &mut *h.cast::<Handle>() };
    // SAFETY: the caller guarantees `bytes` is valid for `len` reads during this call.
    let Some(bytes) = (unsafe { input_bytes(bytes, len) }) else {
        return -2;
    };
    handle.host.input(bytes);
    0
}

/// Sets the size of the virtual screen, in cells.
///
/// # Safety
/// `h` must be a live handle from `ru_open`.
#[no_mangle]
pub unsafe extern "C" fn ru_resize(h: *mut c_void, cols: u32, rows: u32) -> i32 {
    if h.is_null() {
        return -1;
    }
    // SAFETY: `h` came from `ru_open` and is live.
    let handle = unsafe { &mut *h.cast::<Handle>() };
    handle
        .host
        .resize(cols.max(1) as usize, rows.max(1) as usize);
    0
}

/// The VT bytes that bring the virtual screen up to date.
///
/// # Safety
/// `h` must be a live handle from `ru_open`; `out` and `out_len` valid for writes.
#[no_mangle]
pub unsafe extern "C" fn ru_output(
    h: *mut c_void,
    out: *mut *const u8,
    out_len: *mut usize,
) -> i32 {
    if h.is_null() {
        return -1;
    }
    // SAFETY: `h` came from `ru_open` and is live.
    let handle = unsafe { &mut *h.cast::<Handle>() };
    let bytes = handle.host.output();
    // SAFETY: `out` and `out_len` are valid for writes (guaranteed by the caller).
    unsafe { hand_out(handle, bytes, out, out_len) }
}

/// The action records queued since the last call (see `ui::host`).
///
/// # Safety
/// `h` must be a live handle from `ru_open`; `out` and `out_len` valid for writes.
#[no_mangle]
pub unsafe extern "C" fn ru_take_actions(
    h: *mut c_void,
    out: *mut *const u8,
    out_len: *mut usize,
) -> i32 {
    if h.is_null() {
        return -1;
    }
    // SAFETY: `h` came from `ru_open` and is live.
    let handle = unsafe { &mut *h.cast::<Handle>() };
    let bytes = handle.host.take_actions();
    // SAFETY: `out` and `out_len` are valid for writes (guaranteed by the caller).
    unsafe { hand_out(handle, bytes, out, out_len) }
}

/// Replaces the working text with `cfg` (UTF-8). Nothing is reported back for it.
///
/// # Safety
/// `h` must be a live handle from `ru_open`; `cfg` valid for reads of `cfg_len` bytes.
#[no_mangle]
pub unsafe extern "C" fn ru_set_text(h: *mut c_void, cfg: *const u8, cfg_len: usize) -> i32 {
    if h.is_null() {
        return -1;
    }
    // SAFETY: the caller guarantees `cfg` is valid for `cfg_len` reads during this call.
    let Some(cfg) = (unsafe { input_bytes(cfg, cfg_len) }) else {
        return -2;
    };
    // SAFETY: `h` came from `ru_open` and is live.
    let handle = unsafe { &mut *h.cast::<Handle>() };
    handle.host.set_text(&String::from_utf8_lossy(cfg));
    0
}

/// Shows `msg` (UTF-8) as a toast of kind `kind` (`NOTICE_*`).
///
/// # Safety
/// `h` must be a live handle from `ru_open`; `msg` valid for reads of `len` bytes.
#[no_mangle]
pub unsafe extern "C" fn ru_notice(h: *mut c_void, kind: u32, msg: *const u8, len: usize) -> i32 {
    if h.is_null() {
        return -1;
    }
    // SAFETY: the caller guarantees `msg` is valid for `len` reads during this call.
    let Some(msg) = (unsafe { input_bytes(msg, len) }) else {
        return -2;
    };
    // SAFETY: `h` came from `ru_open` and is live.
    let handle = unsafe { &mut *h.cast::<Handle>() };
    handle.host.notice(kind, &String::from_utf8_lossy(msg));
    0
}

/// Frees a session. Its buffers go with it.
///
/// # Safety
/// `h` must be a handle from `ru_open` that is not used again; null is ignored.
#[no_mangle]
pub unsafe extern "C" fn ru_close(h: *mut c_void) {
    if h.is_null() {
        return;
    }
    // SAFETY: `h` came from `Box::into_raw` in `ru_open` and is freed exactly once (the caller
    // does not use it again).
    drop(unsafe { Box::from_raw(h.cast::<Handle>()) });
}
