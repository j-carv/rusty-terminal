//! Desktop Window Manager attributes, loaded from `dwmapi.dll` at run time.
//!
//! Nothing here is linked statically: the DLL or any of its exports may be missing (Wine has
//! no compositor, old Windows lacks the newer attributes), and every call then just reports
//! `false`. Callers ignore failures; the window looks plainer but works.

use super::kernel32::{self, Handle};
use super::user32::Hwnd;
use std::ffi::c_void;

/// `DWMWA_USE_IMMERSIVE_DARK_MODE`: dark system menu and title bar (Windows 10 20H1+).
const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
/// `DWMWA_WINDOW_CORNER_PREFERENCE` (Windows 11).
const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
/// `DWMWA_BORDER_COLOR` (Windows 11).
const DWMWA_BORDER_COLOR: u32 = 34;
/// `DWMWA_CAPTION_COLOR` (Windows 11).
const DWMWA_CAPTION_COLOR: u32 = 35;
/// `DWMWCP_ROUND`.
const DWMWCP_ROUND: u32 = 2;

/// `MARGINS` for `DwmExtendFrameIntoClientArea`.
#[repr(C)]
struct Margins {
    left: i32,
    right: i32,
    top: i32,
    bottom: i32,
}

type SetAttributeFn = unsafe extern "system" fn(Hwnd, u32, *const c_void, u32) -> i32;
type ExtendFrameFn = unsafe extern "system" fn(Hwnd, *const Margins) -> i32;

/// The DWM entry points that were found.
#[derive(Clone, Copy, Default)]
pub struct Dwm {
    set_attribute: Option<SetAttributeFn>,
    extend_frame: Option<ExtendFrameFn>,
}

impl Dwm {
    /// Loads `dwmapi.dll` and looks the functions up; whatever is missing stays `None`.
    pub fn load() -> Dwm {
        let name = super::to_wide("dwmapi.dll");
        // SAFETY: `name` is NUL-terminated UTF-16.
        let module: Handle = unsafe { kernel32::LoadLibraryW(name.as_ptr()) };
        if module.is_null() {
            return Dwm::default();
        }
        let find = |name: &std::ffi::CStr| {
            // SAFETY: `module` is a valid module handle and `name` is NUL-terminated ASCII.
            unsafe { kernel32::GetProcAddress(module, name.as_ptr().cast()) }
        };
        let (set, extend) = (
            find(c"DwmSetWindowAttribute"),
            find(c"DwmExtendFrameIntoClientArea"),
        );
        // SAFETY (both): a non-null pointer is the export of that name, whose documented
        // signature matches the function-pointer type it is cast to.
        unsafe {
            Dwm {
                set_attribute: (!set.is_null())
                    .then(|| std::mem::transmute::<*const c_void, SetAttributeFn>(set)),
                extend_frame: (!extend.is_null())
                    .then(|| std::mem::transmute::<*const c_void, ExtendFrameFn>(extend)),
            }
        }
    }

    fn set(&self, hwnd: Hwnd, attribute: u32, value: u32) -> bool {
        match self.set_attribute {
            // SAFETY: `value` is a live u32 and its size is passed; a bad window handle or an
            // unknown attribute only makes the call fail.
            Some(f) => unsafe { f(hwnd, attribute, (&raw const value).cast(), 4) >= 0 },
            None => false,
        }
    }

    /// Dark or light system menu and frame.
    pub fn set_dark_mode(&self, hwnd: Hwnd, dark: bool) -> bool {
        self.set(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, u32::from(dark))
    }

    /// Round window corners (Windows 11; ignored elsewhere).
    pub fn set_round_corners(&self, hwnd: Hwnd) -> bool {
        self.set(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND)
    }

    /// Colour of the 1 px window border (Windows 11) as a `COLORREF`.
    pub fn set_border_color(&self, hwnd: Hwnd, color: u32) -> bool {
        self.set(hwnd, DWMWA_BORDER_COLOR, color)
    }

    /// Colour of the (hidden) caption (Windows 11) as a `COLORREF`.
    pub fn set_caption_color(&self, hwnd: Hwnd, color: u32) -> bool {
        self.set(hwnd, DWMWA_CAPTION_COLOR, color)
    }

    /// Extends the frame one pixel into the top of the client area. With the system caption
    /// removed (`WM_NCCALCSIZE`), this is what keeps the DWM shadow and border alive.
    // A bad window handle only makes the call fail, so it is sound for any `hwnd`.
    #[allow(clippy::not_unsafe_ptr_arg_deref)]
    pub fn extend_top_one_pixel(&self, hwnd: Hwnd) -> bool {
        let margins = Margins {
            left: 0,
            right: 0,
            top: 1,
            bottom: 0,
        };
        match self.extend_frame {
            // SAFETY: `margins` is a live MARGINS; failure is reported through the result.
            Some(f) => unsafe { f(hwnd, &margins) >= 0 },
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loading_and_calling_on_a_null_window_never_crashes() {
        let dwm = Dwm::load();
        // Wine and headless machines may lack the DLL; either way these just return a bool.
        let null = std::ptr::null_mut();
        let _ = dwm.set_dark_mode(null, true);
        let _ = dwm.set_round_corners(null);
        let _ = dwm.set_border_color(null, 0);
        let _ = dwm.set_caption_color(null, 0);
        let _ = dwm.extend_top_one_pixel(null);
        assert_eq!(size_of::<Margins>(), 16);
    }
}
