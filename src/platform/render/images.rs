//! Inline images on the grid. The store and the placements are in `core::graphics`; this module
//! draws them with GDI, one viewport row at a time, as the rows are drawn:
//!
//! * A placement with `z < 0` is drawn under the text. The row is first painted with the plain
//!   background, then the image, then the text, and the cells that keep the plain background
//!   are drawn without it, so the image shows through them (cells with another background cover
//!   it, as in kitty). See [`Renderer::images_under`].
//! * A placement with `z >= 0` is drawn over the text of its rows ([`Renderer::images_over`]).
//! * Every piece is clipped to the cells of its row: the pane (splits, tabs) and the padding
//!   are never drawn over.
//! * Each placement is scaled once to its size in pixels and kept as a DIB section in a cache
//!   with a byte limit (least recently drawn first). Copies of placements that left the grid
//!   are freed when the grid is drawn again, and copies of stores that were dropped (closed
//!   panes) are freed by [`Renderer::reap_images`].
//! * Nothing is allocated until a placement is drawn: the DC, the cache and `AlphaBlend` start
//!   empty.

use super::Renderer;
use crate::core::graphics::{scaled_bgra, Image, Placement};
use crate::core::grid::Grid;
use crate::sys::gdi32::{self as gdi, Hbitmap, Hgdiobj};
use crate::sys::msimg32::{self, AlphaBlendFn, SRC_OVER_PREMULTIPLIED};
use crate::sys::user32::{Hdc, Rect};
use std::ffi::c_void;
use std::ptr::{copy_nonoverlapping, null_mut};

/// Most scaled pixels kept, in bytes. A single copy above this is not drawn at all.
const CACHE_LIMIT: usize = 64 << 20;

/// What a scaled copy was made from: if any of it changes, the copy is made again.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Key {
    generation: u64,
    src: (u32, u32, u32, u32),
    size: (u32, u32),
    cell: (i32, i32),
}

/// A scaled copy of one placement: a DIB section with premultiplied BGRA pixels.
struct Entry {
    /// Store and placement it belongs to (`Graphics::uid`, `Placement::seq`).
    uid: u64,
    seq: u64,
    key: Key,
    bitmap: Hbitmap,
    bytes: usize,
    /// Value of the clock when it was last drawn.
    used: u64,
}

/// The image cache of one renderer. Its handles belong to GDI and are freed by [`Drop`].
pub struct Images {
    /// Memory DC the copies are selected into; null until the first image is drawn.
    mem: Hdc,
    /// The bitmap `mem` had before the first copy was selected: selected back before a copy is
    /// deleted, since GDI refuses to delete a bitmap that is selected into a DC.
    mem_default: Hgdiobj,
    /// The copy selected into `mem` now (null if none).
    selected: Hbitmap,
    /// `AlphaBlend`, looked up on first use.
    blend: Option<AlphaBlendFn>,
    looked_up: bool,
    entries: Vec<Entry>,
    bytes: usize,
    clock: u64,
}

impl Images {
    pub fn new() -> Images {
        Images {
            mem: null_mut(),
            mem_default: null_mut(),
            selected: null_mut(),
            blend: None,
            looked_up: false,
            entries: Vec::new(),
            bytes: 0,
            clock: 0,
        }
    }

    /// Frees the copies of placements of the grid's store that no longer exist.
    fn prune(&mut self, grid: &Grid) {
        if self.entries.is_empty() {
            return;
        }
        let uid = grid.gfx.uid();
        let mut i = 0;
        while i < self.entries.len() {
            let e = &self.entries[i];
            let live = e.uid != uid || grid.gfx.placements().iter().any(|p| p.seq() == e.seq);
            if live {
                i += 1;
            } else {
                self.free_at(i);
            }
        }
    }

    /// Frees the copies of the stores that were dropped since the last call.
    fn reap(&mut self) {
        let gone = crate::core::graphics::take_released();
        if gone.is_empty() {
            return;
        }
        let mut i = 0;
        while i < self.entries.len() {
            if gone.contains(&self.entries[i].uid) {
                self.free_at(i);
            } else {
                i += 1;
            }
        }
    }

    /// The copy of `p` drawn at `cell` pixels per cell, made now if needed. `dc` is a DC the
    /// copy is compatible with (the back buffer's).
    fn copy_of(
        &mut self,
        dc: Hdc,
        uid: u64,
        p: &Placement,
        img: &Image,
        cell: (i32, i32),
    ) -> Option<Hbitmap> {
        let (_, _, w, h) = p.rect(cell.0, cell.1);
        let key = Key {
            generation: img.generation,
            src: p.src,
            size: (w.max(1) as u32, h.max(1) as u32),
            cell,
        };
        self.clock += 1;
        let seq = p.seq();
        if let Some(e) = self
            .entries
            .iter_mut()
            .find(|e| e.uid == uid && e.seq == seq)
        {
            if e.key == key {
                e.used = self.clock;
                return Some(e.bitmap);
            }
        }
        self.forget(uid, seq);
        let bytes = key.size.0 as usize * key.size.1 as usize * 4;
        if bytes > CACHE_LIMIT {
            return None;
        }
        let (pixels, w, h) = scaled_bgra(img, p, cell.0, cell.1);
        self.ensure_mem();
        let bitmap = create_dib(dc, w, h, &pixels)?;
        while self.bytes + bytes > CACHE_LIMIT && !self.entries.is_empty() {
            let oldest = (0..self.entries.len()).min_by_key(|&i| self.entries[i].used)?;
            self.free_at(oldest);
        }
        self.entries.push(Entry {
            uid,
            seq,
            key,
            bitmap,
            bytes,
            used: self.clock,
        });
        self.bytes += bytes;
        Some(bitmap)
    }

    /// Draws `(x, y, w, h)` of the copy `bitmap` (from `(sx, sy)`) onto `dc` with `blend`.
    fn blit(
        &mut self,
        dc: Hdc,
        blend: AlphaBlendFn,
        bitmap: Hbitmap,
        dest: (i32, i32, i32, i32),
        src: (i32, i32),
    ) {
        if self.mem.is_null() || bitmap.is_null() {
            return;
        }
        if self.selected != bitmap {
            // SAFETY: `mem` is our memory DC and `bitmap` a live DIB section of ours.
            let old = unsafe { gdi::SelectObject(self.mem, bitmap) };
            if self.mem_default.is_null() {
                self.mem_default = old;
            }
            self.selected = bitmap;
        }
        let (x, y, w, h) = dest;
        // SAFETY: `dc` is the live back buffer and `mem` holds the selected copy, whose size
        // covers `src` plus the extent (the caller clips to the copy's rectangle).
        unsafe {
            blend(
                dc,
                x,
                y,
                w,
                h,
                self.mem,
                src.0,
                src.1,
                w,
                h,
                SRC_OVER_PREMULTIPLIED,
            )
        };
    }

    /// Creates the memory DC the copies are selected into, on the first copy.
    fn ensure_mem(&mut self) {
        if self.mem.is_null() {
            // SAFETY: a null reference DC asks for a memory DC compatible with the screen.
            self.mem = unsafe { gdi::CreateCompatibleDC(null_mut()) };
        }
    }

    fn blend_fn(&mut self) -> Option<AlphaBlendFn> {
        if !self.looked_up {
            self.looked_up = true;
            self.blend = msimg32::load();
        }
        self.blend
    }

    /// Frees the copy of one placement, if there is one.
    fn forget(&mut self, uid: u64, seq: u64) {
        if let Some(i) = self
            .entries
            .iter()
            .position(|e| e.uid == uid && e.seq == seq)
        {
            self.free_at(i);
        }
    }

    fn free_at(&mut self, i: usize) {
        let e = self.entries.swap_remove(i);
        self.bytes -= e.bytes;
        self.delete_bitmap(e.bitmap);
    }

    fn delete_bitmap(&mut self, bitmap: Hbitmap) {
        if bitmap.is_null() {
            return;
        }
        if bitmap == self.selected {
            // SAFETY: `mem_default` is the bitmap `mem` had before we selected anything into it.
            unsafe { gdi::SelectObject(self.mem, self.mem_default) };
            self.selected = null_mut();
        }
        // SAFETY: `bitmap` is one of our DIB sections and is no longer selected into `mem`.
        unsafe { gdi::DeleteObject(bitmap) };
    }
}

impl Default for Images {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Images {
    fn drop(&mut self) {
        while let Some(e) = self.entries.pop() {
            self.delete_bitmap(e.bitmap);
        }
        if !self.mem.is_null() {
            if !self.mem_default.is_null() {
                // SAFETY: nothing of ours is selected into `mem` once the copies are gone.
                unsafe { gdi::SelectObject(self.mem, self.mem_default) };
            }
            // SAFETY: `mem` was created by us and holds no selected object now.
            unsafe { gdi::DeleteDC(self.mem) };
        }
    }
}

/// A 32-bit top-down DIB section of `w` x `h` pixels holding `pixels` (premultiplied BGRA, top
/// row first). None if the sizes do not match or GDI refuses the section.
fn create_dib(dc: Hdc, w: u32, h: u32, pixels: &[u8]) -> Option<Hbitmap> {
    if w == 0 || h == 0 || pixels.len() != w as usize * h as usize * 4 {
        return None;
    }
    let info = gdi::BitmapInfo {
        header: gdi::BitmapInfoHeader {
            size: std::mem::size_of::<gdi::BitmapInfoHeader>() as u32,
            width: w as i32,
            height: -(h as i32),
            planes: 1,
            bit_count: 32,
            compression: gdi::BI_RGB,
            ..Default::default()
        },
        colors: [0],
    };
    let mut bits: *mut c_void = null_mut();
    // SAFETY: `info` describes a 32-bit top-down DIB; `bits` receives its pixel pointer, which
    // stays valid until the section is deleted.
    let bitmap =
        unsafe { gdi::CreateDIBSection(dc, &info, gdi::DIB_RGB_COLORS, &mut bits, null_mut(), 0) };
    if bitmap.is_null() {
        return None;
    }
    if bits.is_null() {
        // SAFETY: `bitmap` is a section we just created and nothing selected it.
        unsafe { gdi::DeleteObject(bitmap) };
        return None;
    }
    // SAFETY: `bits` points to `w * h * 4` writable bytes (checked above) and `pixels` holds
    // exactly that many, so the copy stays inside both.
    unsafe { copy_nonoverlapping(pixels.as_ptr(), bits.cast::<u8>(), pixels.len()) };
    Some(bitmap)
}

/// The part of `[start, start + len)` inside `[lo, hi)`, as `(first, end)`; None if empty.
fn overlap(start: i64, len: i64, lo: i64, hi: i64) -> Option<(i64, i64)> {
    let (a, b) = (start.max(lo), (start + len).min(hi));
    (b > a).then_some((a, b))
}

/// The placements of viewport row `row` whose `z` passes `keep`, back to front.
fn row_placements(grid: &Grid, row: usize, keep: impl Fn(i32) -> bool) -> Vec<&Placement> {
    if !grid.gfx.has_placements() {
        return Vec::new();
    }
    let alt = grid.is_alt_screen();
    let line = if alt {
        row as u64
    } else {
        grid.view_top_abs() + row as u64
    };
    grid.gfx
        .placements_on(alt, line, line)
        .into_iter()
        .filter(|p| keep(p.z))
        .collect()
}

impl Renderer {
    /// Frees the cached copies of the stores that were dropped (closed tabs and panes). Called
    /// before the rows are painted.
    pub fn reap_images(&mut self) {
        self.images.reap();
    }

    /// Frees the copies of placements that left `grid`; called once per redraw of its rows.
    pub(super) fn images_prune(&mut self, grid: &Grid) {
        self.images.prune(grid);
    }

    /// Paints the images under the text of viewport row `row`. True when there were any: the
    /// row was then painted with the plain background, and its plain cells must be drawn
    /// without it (see [`Renderer::keeps_below`]).
    pub(super) fn images_under(&mut self, grid: &Grid, row: usize) -> bool {
        let list = row_placements(grid, row, |z| z < 0);
        if list.is_empty() {
            return false;
        }
        let top = self.row_top(row);
        let band = Rect {
            left: self.pane.x as i32,
            top,
            right: (self.pane.x + self.pane.w) as i32,
            bottom: top + self.cell_h,
        };
        self.fill(&band, self.theme.bg);
        self.blit_row(grid, row, &list);
        true
    }

    /// Paints the images over the text of viewport row `row` (`z >= 0`).
    pub(super) fn images_over(&mut self, grid: &Grid, row: usize) {
        let list = row_placements(grid, row, |z| z >= 0);
        self.blit_row(grid, row, &list);
    }

    /// Top edge (client y) of viewport row `row`.
    fn row_top(&self, row: usize) -> i32 {
        self.origin.1 + row as i32 * self.cell_h
    }

    /// Text on the plain background of a row with images under it keeps what is below: the
    /// background is not painted.
    pub(super) fn keeps_below(&self, bg: u32) -> bool {
        self.under_row && bg == self.theme.bg
    }

    /// Text flags for a run that is drawn with `clear` (see [`Renderer::keeps_below`]): the
    /// background is opaque unless `clear`, and then the text is drawn transparent.
    pub(super) fn run_flags(&mut self, clear: bool) -> u32 {
        if clear {
            // SAFETY: `dc` is the live back buffer's memory DC.
            unsafe { gdi::SetBkMode(self.dc, gdi::TRANSPARENT) };
            0
        } else {
            gdi::ETO_OPAQUE
        }
    }

    /// Ends a run started with [`Renderer::run_flags`].
    pub(super) fn end_run(&mut self, clear: bool) {
        if clear {
            // SAFETY: as in `run_flags`.
            unsafe { gdi::SetBkMode(self.dc, gdi::OPAQUE) };
        }
    }

    /// Blits the placements of `list` (of viewport row `row`) clipped to that row's cells.
    fn blit_row(&mut self, grid: &Grid, row: usize, list: &[&Placement]) {
        if list.is_empty() {
            return;
        }
        let Some(blend) = self.images.blend_fn() else {
            return;
        };
        let top_line = if grid.is_alt_screen() {
            0
        } else {
            grid.view_top_abs()
        };
        for p in list {
            self.blit_placement(grid, p, row, top_line, blend);
        }
    }

    fn blit_placement(
        &mut self,
        grid: &Grid,
        p: &Placement,
        row: usize,
        top_line: u64,
        blend: AlphaBlendFn,
    ) {
        let Some(img) = grid.gfx.image(p.image) else {
            return;
        };
        let cell = (self.cell_w, self.cell_h);
        let (rx, ry, rw, rh) = p.rect(cell.0, cell.1);
        // Left edge of the grid and the top of the row, in client pixels (64 bits: a placement
        // can start far above the viewport).
        let (ox, oy) = (i64::from(self.origin.0), i64::from(self.origin.1));
        let (ch, row_top) = (i64::from(self.cell_h), i64::from(self.row_top(row)));
        let left = ox + i64::from(rx);
        let top = oy + (p.line as i64 - top_line as i64) * ch + i64::from(ry);
        let grid_right = ox + grid.cols() as i64 * i64::from(self.cell_w);
        let Some((x0, x1)) = overlap(left, i64::from(rw), ox, grid_right) else {
            return;
        };
        let Some((y0, y1)) = overlap(top, i64::from(rh), row_top, row_top + ch) else {
            return;
        };
        let uid = grid.gfx.uid();
        let dc = self.dc;
        let Some(bitmap) = self.images.copy_of(dc, uid, p, img, cell) else {
            return;
        };
        let dest = (x0 as i32, y0 as i32, (x1 - x0) as i32, (y1 - y0) as i32);
        let src = ((x0 - left) as i32, (y0 - top) as i32);
        self.images.blit(dc, blend, bitmap, dest, src);
    }
}

#[cfg(test)]
mod tests {
    use super::overlap;

    #[test]
    fn overlap_clips_to_the_band() {
        // A piece of 10 pixels from 5 inside the band [0, 8): 5..8.
        assert_eq!(overlap(5, 10, 0, 8), Some((5, 8)));
        // Starts above the band and ends inside it.
        assert_eq!(overlap(-4, 10, 0, 8), Some((0, 6)));
        // Covers the band.
        assert_eq!(overlap(-20, 100, 0, 8), Some((0, 8)));
        // Touching the band from above or below is nothing.
        assert_eq!(overlap(-10, 10, 0, 8), None);
        assert_eq!(overlap(8, 4, 0, 8), None);
        // Empty pieces are nothing, and far-away placements do not overflow.
        assert_eq!(overlap(3, 0, 0, 8), None);
        assert_eq!(overlap(i64::MAX / 2, 1000, 0, 8), None);
    }
}
