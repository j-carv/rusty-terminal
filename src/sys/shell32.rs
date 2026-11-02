//! shell32: `ShellExecuteW`. The library is never linked: [`open`] resolves the function when a
//! link is clicked, so the program starts without shell32 and pays for it only when used.

use super::kernel32;
use super::user32::Hwnd;
use std::ptr::{null, null_mut};

type ShellExecuteFn =
    unsafe extern "system" fn(Hwnd, *const u16, *const u16, *const u16, *const u16, i32) -> isize;

/// `SW_SHOWNORMAL`.
const SW_SHOWNORMAL: i32 = 1;

/// `ShellExecuteW(NULL, "open", file, params, NULL, SW_SHOWNORMAL)`: the shell opens a URL or a
/// file with its default program, or starts `file` with `params`. True when the shell took the
/// request (it answers with a value above 32).
pub fn open(file: &str, params: Option<&str>) -> bool {
    let lib = super::to_wide("shell32.dll");
    // SAFETY: `lib` is NUL-terminated UTF-16. The module stays loaded for the life of the
    // process (it is never freed), so the pointer below never dangles.
    let module = unsafe { kernel32::LoadLibraryW(lib.as_ptr()) };
    if module.is_null() {
        return false;
    }
    // SAFETY: `module` is a valid module handle and the name is NUL-terminated ASCII.
    let proc = unsafe { kernel32::GetProcAddress(module, c"ShellExecuteW".as_ptr().cast()) };
    if proc.is_null() {
        return false;
    }
    // SAFETY: the export of that name has the documented ShellExecuteW signature.
    let execute: ShellExecuteFn = unsafe { std::mem::transmute(proc) };
    let (verb, file) = (super::to_wide("open"), super::to_wide(file));
    let params = params.map(super::to_wide);
    let params_ptr = params.as_ref().map_or(null(), |p| p.as_ptr());
    // SAFETY: every string is NUL-terminated UTF-16 that outlives the call; a null window and
    // directory are allowed.
    let result = unsafe {
        execute(
            null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            params_ptr,
            null(),
            SW_SHOWNORMAL,
        )
    };
    result > 32
}
