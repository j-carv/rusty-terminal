//! Painting of the context menus (`core::menu`, see `docs/DESIGN.md`).
//!
//! The menu is a popup of the system whose entries the window measures and draws itself, so
//! it takes the theme: the strip's colour behind, the hover colour under the entry the
//! pointer or the keys are on, the label in the text colour (muted when greyed) and the bound
//! key in the muted colour at the right. An entry is drawn on the DC the system hands in, in
//! full each time, so nothing here is kept between two paints.

use super::{cref, Renderer};
use crate::core::menu::{Entry, Sizes};
use crate::sys::gdi32::{self as gdi, Colorref};
use crate::sys::user32::{Hdc, Rect};
use std::ptr::null;

impl Renderer {
    /// The colour behind the entries (the brush of the popup's own background).
    pub fn menu_background(&self) -> Colorref {
        cref(self.palette().strip)
    }

    /// Width and height of `entry` in pixels at the current DPI.
    pub fn menu_entry_size(&mut self, entry: &Entry) -> (i32, i32) {
        let sizes = Sizes::scaled(self.dpi);
        let text_h = self.ui.text_h;
        let (text_w, key_w) = match entry {
            Entry::Separator => (0, 0),
            Entry::Item { text, key, .. } => {
                let measure = self.text_measurer();
                (measure(text), measure(key))
            }
        };
        sizes.entry_size(entry, text_w, key_w, text_h)
    }

    /// Draws `entry` over `rect` of `dc` (the popup's DC); `selected` is the highlight.
    pub(crate) fn paint_menu_entry(&self, dc: Hdc, rect: Rect, entry: &Entry, selected: bool) {
        let p = *self.palette();
        let sizes = Sizes::scaled(self.dpi);
        fill(dc, rect, cref(p.strip));
        let (text, key, enabled) = match entry {
            Entry::Separator => {
                let y = rect.top + rect.height() / 2;
                let line = Rect {
                    top: y,
                    bottom: y + 1,
                    ..rect
                };
                return fill(dc, line, cref(p.border));
            }
            Entry::Item {
                text, key, enabled, ..
            } => (text, key, *enabled),
        };
        if selected && enabled {
            let inner = Rect {
                left: rect.left + sizes.inset,
                right: rect.right - sizes.inset,
                ..rect
            };
            fill(dc, inner, cref(p.hover));
        }
        let y = rect.top + (rect.height() - self.ui.text_h) / 2;
        let label = if enabled { p.foreground } else { p.muted };
        // SAFETY: `dc` is the live DC of the item being drawn and the font is a live font of
        // ours; the font that was selected is put back below, before the system uses the DC.
        let old = unsafe { gdi::SelectObject(dc, self.ui.text) };
        // SAFETY: live DC.
        unsafe { gdi::SetBkMode(dc, gdi::TRANSPARENT) };
        text_out(dc, (rect.left + sizes.pad_x, y), text, cref(label));
        if !key.is_empty() {
            let x = rect.right - sizes.pad_x - text_width(dc, key);
            text_out(dc, (x, y), key, cref(p.muted));
        }
        // SAFETY: live DC; `old` is the object it had selected.
        unsafe { gdi::SelectObject(dc, old) };
    }
}

fn fill(dc: Hdc, rect: Rect, color: Colorref) {
    // SAFETY: live DC; no text is read (count 0) and `rect` is a live RECT.
    unsafe {
        gdi::SetBkColor(dc, color);
        gdi::ExtTextOutW(dc, 0, 0, gdi::ETO_OPAQUE, &rect, null(), 0, null());
    }
}

fn text_width(dc: Hdc, text: &str) -> i32 {
    let wide: Vec<u16> = text.encode_utf16().collect();
    let mut size = gdi::Size::default();
    // SAFETY: live DC; `wide` and `size` are live for the call and the length is passed.
    unsafe { gdi::GetTextExtentPoint32W(dc, wide.as_ptr(), wide.len() as i32, &mut size) };
    size.cx
}

fn text_out(dc: Hdc, (x, y): (i32, i32), text: &str, color: Colorref) {
    let wide: Vec<u16> = text.encode_utf16().collect();
    // SAFETY: live DC; `wide` is live for the call and its length is passed; no clipping
    // rectangle and no advance array.
    unsafe {
        gdi::SetTextColor(dc, color);
        gdi::ExtTextOutW(
            dc,
            x,
            y,
            0,
            null(),
            wide.as_ptr(),
            wide.len() as u32,
            null(),
        );
    }
}
