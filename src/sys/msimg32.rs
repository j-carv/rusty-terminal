//! msimg32: `AlphaBlend`, loaded from `msimg32.dll` at run time. Nothing is linked statically:
//! if the library or the export is missing, [`load`] says so and the caller draws without it.

use super::kernel32;
use super::user32::Hdc;
use std::ffi::c_void;

/// `AlphaBlend(dest, x, y, w, h, src, xs, ys, ws, hs, blend)`; the blend function is passed as
/// the four bytes of a `BLENDFUNCTION`.
pub type AlphaBlendFn =
    unsafe extern "system" fn(Hdc, i32, i32, i32, i32, Hdc, i32, i32, i32, i32, u32) -> i32;

/// `BLENDFUNCTION` for premultiplied pixels drawn source-over: `BlendOp` = `AC_SRC_OVER` (0),
/// `BlendFlags` = 0, `SourceConstantAlpha` = 255, `AlphaFormat` = `AC_SRC_ALPHA` (1). In memory
/// order those bytes are `0, 0, 255, 1`, which is this value read little-endian. The structure is
/// four bytes, so the Win64 ABI passes it in one integer register, as it passes this `u32`.
pub const SRC_OVER_PREMULTIPLIED: u32 = 0x01FF_0000;

/// The `AlphaBlend` export, or `None` when `msimg32.dll` does not have it. The module is never
/// freed, so the function pointer stays valid for the life of the process.
pub fn load() -> Option<AlphaBlendFn> {
    let lib = super::to_wide("msimg32.dll");
    // SAFETY: `lib` is NUL-terminated UTF-16.
    let module = unsafe { kernel32::LoadLibraryW(lib.as_ptr()) };
    if module.is_null() {
        return None;
    }
    // SAFETY: `module` is a valid module handle and the name is NUL-terminated ASCII.
    let proc = unsafe { kernel32::GetProcAddress(module, c"AlphaBlend".as_ptr().cast()) };
    if proc.is_null() {
        return None;
    }
    // SAFETY: the export of that name has the documented `AlphaBlend` signature.
    Some(unsafe { std::mem::transmute::<*const c_void, AlphaBlendFn>(proc) })
}
