//! imm32 (Input Method Manager) declarations. The library is never linked: [`Imm32Api::load`]
//! resolves the few functions at run time with `LoadLibraryW`/`GetProcAddress`, so the program
//! starts (and types) where imm32 is missing, and nothing pays for IME support until it is used.

use super::kernel32::{self, Bool};
use super::user32::{Hwnd, Point, Rect};
use std::ffi::c_void;

pub type Himc = *mut c_void;

/// `WM_IME_COMPOSITION` flag: the composition string changed.
pub const GCS_COMPSTR: u32 = 0x0008;
/// `WM_IME_COMPOSITION` flags that carry the finished (result) string.
pub const GCS_RESULTREADSTR: u32 = 0x0200;
pub const GCS_RESULTREADCLAUSE: u32 = 0x0400;
pub const GCS_RESULTSTR: u32 = 0x0800;
pub const GCS_RESULTCLAUSE: u32 = 0x1000;
/// `COMPOSITIONFORM::style`: the composition window starts at `pos`.
pub const CFS_POINT: u32 = 0x0002;
/// `CANDIDATEFORM::style`: the candidate window is placed at `pos`.
pub const CFS_CANDIDATEPOS: u32 = 0x0040;

/// `COMPOSITIONFORM` (imm.h).
#[repr(C)]
pub struct CompositionForm {
    pub style: u32,
    pub pos: Point,
    pub area: Rect,
}

/// `CANDIDATEFORM` (imm.h).
#[repr(C)]
pub struct CandidateForm {
    pub index: u32,
    pub style: u32,
    pub pos: Point,
    pub area: Rect,
}

type GetContextFn = unsafe extern "system" fn(Hwnd) -> Himc;
type ReleaseContextFn = unsafe extern "system" fn(Hwnd, Himc) -> Bool;
type GetCompositionStringFn = unsafe extern "system" fn(Himc, u32, *mut c_void, u32) -> i32;
type SetCompositionWindowFn = unsafe extern "system" fn(Himc, *const CompositionForm) -> Bool;
type SetCandidateWindowFn = unsafe extern "system" fn(Himc, *const CandidateForm) -> Bool;

/// The imm32 entry points the terminal uses.
#[derive(Clone, Copy)]
pub struct Imm32Api {
    get_context: GetContextFn,
    release_context: ReleaseContextFn,
    get_composition_string: GetCompositionStringFn,
    set_composition_window: SetCompositionWindowFn,
    set_candidate_window: SetCandidateWindowFn,
}

/// Looks up `name` (NUL-terminated ASCII) in `module`.
fn find(module: kernel32::Handle, name: &std::ffi::CStr) -> Option<*const c_void> {
    // SAFETY: `module` is a valid module handle and `name` is NUL-terminated ASCII.
    let p = unsafe { kernel32::GetProcAddress(module, name.as_ptr().cast()) };
    (!p.is_null()).then_some(p)
}

impl Imm32Api {
    /// Loads imm32 and resolves the functions; `None` when any of them is missing.
    pub fn load() -> Option<Imm32Api> {
        let name = super::to_wide("imm32.dll");
        // SAFETY: `name` is NUL-terminated UTF-16. The module stays loaded for the life of the
        // process (it is never freed), so the pointers below never dangle.
        let module = unsafe { kernel32::LoadLibraryW(name.as_ptr()) };
        if module.is_null() {
            return None;
        }
        let get_context = find(module, c"ImmGetContext")?;
        let release_context = find(module, c"ImmReleaseContext")?;
        let get_composition_string = find(module, c"ImmGetCompositionStringW")?;
        let set_composition_window = find(module, c"ImmSetCompositionWindow")?;
        let set_candidate_window = find(module, c"ImmSetCandidateWindow")?;
        // SAFETY: each pointer is the export of that name, whose documented signature matches
        // the function-pointer type it is cast to.
        unsafe {
            Some(Imm32Api {
                get_context: std::mem::transmute::<*const c_void, GetContextFn>(get_context),
                release_context: std::mem::transmute::<*const c_void, ReleaseContextFn>(
                    release_context,
                ),
                get_composition_string: std::mem::transmute::<*const c_void, GetCompositionStringFn>(
                    get_composition_string,
                ),
                set_composition_window: std::mem::transmute::<*const c_void, SetCompositionWindowFn>(
                    set_composition_window,
                ),
                set_candidate_window: std::mem::transmute::<*const c_void, SetCandidateWindowFn>(
                    set_candidate_window,
                ),
            })
        }
    }

    /// Runs `f` with the input context of `hwnd`; `None` when the window has none.
    // `hwnd` is only passed to the system, which validates it: a bad handle gives no context.
    #[allow(clippy::not_unsafe_ptr_arg_deref)]
    fn with_context<T>(&self, hwnd: Hwnd, f: impl FnOnce(Himc) -> T) -> Option<T> {
        // SAFETY: plain call; returns null when the window has no input context.
        let himc = unsafe { (self.get_context)(hwnd) };
        if himc.is_null() {
            return None;
        }
        let out = f(himc);
        // SAFETY: releases the context obtained above, exactly once.
        unsafe { (self.release_context)(hwnd, himc) };
        Some(out)
    }

    /// The finished string of the last `WM_IME_COMPOSITION` (`GCS_RESULTSTR`), as UTF-16 units.
    pub fn result_string(&self, hwnd: Hwnd) -> Option<Vec<u16>> {
        self.with_context(hwnd, |himc| {
            // SAFETY: a null buffer of length 0 asks for the size in bytes.
            let bytes = unsafe {
                (self.get_composition_string)(himc, GCS_RESULTSTR, std::ptr::null_mut(), 0)
            };
            if bytes <= 0 {
                return Vec::new();
            }
            let mut units = vec![0u16; bytes as usize / 2];
            // SAFETY: `units` holds `bytes` bytes, the size the call just reported.
            let got = unsafe {
                (self.get_composition_string)(
                    himc,
                    GCS_RESULTSTR,
                    units.as_mut_ptr().cast(),
                    bytes as u32,
                )
            };
            units.truncate(got.max(0) as usize / 2);
            units
        })
    }

    /// Puts the composition window at `pos` and the candidate window at `candidates` (client
    /// coordinates of `hwnd`).
    pub fn place_windows(&self, hwnd: Hwnd, pos: Point, candidates: Point) {
        self.with_context(hwnd, |himc| {
            let composition = CompositionForm {
                style: CFS_POINT,
                pos,
                area: Rect::default(),
            };
            let candidate = CandidateForm {
                index: 0,
                style: CFS_CANDIDATEPOS,
                pos: candidates,
                area: Rect::default(),
            };
            // SAFETY: `himc` is a live input context and the forms are live, correctly laid
            // out structures.
            unsafe {
                (self.set_composition_window)(himc, &composition);
                (self.set_candidate_window)(himc, &candidate);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::{offset_of, size_of};

    #[test]
    fn struct_layouts_match_the_sdk() {
        assert_eq!(size_of::<CompositionForm>(), 28);
        assert_eq!(offset_of!(CompositionForm, pos), 4);
        assert_eq!(offset_of!(CompositionForm, area), 12);
        assert_eq!(size_of::<CandidateForm>(), 32);
        assert_eq!(offset_of!(CandidateForm, pos), 8);
        assert_eq!(offset_of!(CandidateForm, area), 16);
    }

    #[test]
    fn library_loads_and_a_missing_context_is_harmless() {
        let api = Imm32Api::load().expect("imm32 is part of every Windows (and of Wine)");
        // A null window has no input context: nothing to read, nothing to place.
        assert_eq!(api.result_string(std::ptr::null_mut()), None);
        api.place_windows(std::ptr::null_mut(), Point::default(), Point::default());
    }
}
