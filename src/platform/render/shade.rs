//! The dimmed backdrop of the settings modal: a part of the back buffer is blended toward black
//! with `AlphaBlend`. The source is one 1x1 DIB section holding a premultiplied black pixel whose
//! alpha is the dimming, so the blend is `dst * (1 - alpha)`. The window's back buffer is a plain
//! window-compatible bitmap (no pixels to write to), which is why the blend, not a loop, does it.

use crate::sys::gdi32::{self as gdi, BitmapInfo, BitmapInfoHeader, Hbitmap};
use crate::sys::msimg32::{self, AlphaBlendFn, SRC_OVER_PREMULTIPLIED};
use crate::sys::user32::{Hdc, Rect};
use std::ffi::c_void;
use std::ptr::null_mut;

/// The memory DC and pixel of the shade, made on the first use.
pub struct Shade {
    dc: Hdc,
    bitmap: Hbitmap,
    /// Pixel of the 1x1 section: four bytes in memory, blue, green, red, alpha.
    bits: *mut u8,
    blend: Option<AlphaBlendFn>,
    looked_up: bool,
}

impl Shade {
    pub fn new() -> Shade {
        Shade {
            dc: null_mut(),
            bitmap: null_mut(),
            bits: null_mut(),
            blend: None,
            looked_up: false,
        }
    }

    /// Darkens `r` of `dest` by `alpha` (0 leaves it, 255 makes it black). Does nothing when
    /// `msimg32.dll` has no `AlphaBlend` or the section cannot be made.
    pub fn paint(&mut self, dest: Hdc, r: &Rect, alpha: u8) {
        if !self.looked_up {
            self.looked_up = true;
            self.blend = msimg32::load();
            self.make(dest);
        }
        let (Some(blend), false) = (self.blend, self.bits.is_null()) else {
            return;
        };
        // SAFETY: `bits` points to the 4 bytes of the 1x1 section, alive until `drop`; no other
        // code writes there.
        unsafe {
            *self.bits = 0;
            *self.bits.add(1) = 0;
            *self.bits.add(2) = 0;
            *self.bits.add(3) = alpha;
        }
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        if w <= 0 || h <= 0 {
            return;
        }
        // SAFETY: `dest` is the live back-buffer DC the caller paints into; `self.dc` is the
        // memory DC holding the section, and the source rectangle lies inside it.
        unsafe {
            blend(
                dest,
                r.left,
                r.top,
                w,
                h,
                self.dc,
                0,
                0,
                1,
                1,
                SRC_OVER_PREMULTIPLIED,
            )
        };
    }

    /// Makes the memory DC and the 1x1 section compatible with `dest`.
    fn make(&mut self, dest: Hdc) {
        let info = BitmapInfo {
            header: BitmapInfoHeader {
                size: std::mem::size_of::<BitmapInfoHeader>() as u32,
                width: 1,
                height: -1,
                planes: 1,
                bit_count: 32,
                compression: gdi::BI_RGB,
                ..Default::default()
            },
            colors: [0],
        };
        let mut bits: *mut c_void = null_mut();
        // SAFETY: `dest` is a live DC; `info` describes a 1x1 top-down 32-bit DIB and `bits`
        // receives its pixel pointer, valid until the section is deleted in `drop`.
        let dc = unsafe { gdi::CreateCompatibleDC(dest) };
        // SAFETY: as above; a null section means the call failed, which `paint` checks.
        let bitmap = unsafe {
            gdi::CreateDIBSection(dc, &info, gdi::DIB_RGB_COLORS, &mut bits, null_mut(), 0)
        };
        if dc.is_null() || bitmap.is_null() || bits.is_null() {
            if !bitmap.is_null() {
                // SAFETY: `bitmap` is ours and not selected anywhere.
                unsafe { gdi::DeleteObject(bitmap) };
            }
            if !dc.is_null() {
                // SAFETY: `dc` is ours and nothing was selected into it.
                unsafe { gdi::DeleteDC(dc) };
            }
            return;
        }
        // SAFETY: `dc` and `bitmap` are fresh and nothing else uses them.
        unsafe { gdi::SelectObject(dc, bitmap) };
        self.dc = dc;
        self.bitmap = bitmap;
        self.bits = bits.cast();
    }
}

impl Default for Shade {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Shade {
    fn drop(&mut self) {
        if !self.dc.is_null() {
            // SAFETY: `dc` was made by `make` and holds `bitmap` only; it is deleted first, then
            // the section that was selected into it.
            unsafe { gdi::DeleteDC(self.dc) };
        }
        if !self.bitmap.is_null() {
            // SAFETY: `bitmap` was made by `make` and is no longer selected anywhere.
            unsafe { gdi::DeleteObject(self.bitmap) };
        }
    }
}
