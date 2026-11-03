//! Inline images: the store of decoded images and where they are placed.
//!
//! Two protocols feed it: the kitty graphics protocol (APC `G`, see `kitty.rs`) and sixel
//! (DCS `q`, see `sixel.rs`). Both end in the same two things:
//!
//! * an [`Image`]: decoded RGBA pixels, kept under a memory budget (least recently used
//!   images go first, so a flood of pictures can never grow the terminal without bound);
//! * a [`Placement`]: where the image is drawn. A placement of the main screen is anchored to
//!   an *absolute line* (the same numbering as `Grid::first_abs_line`), so it scrolls with the
//!   text, goes into the scrollback with it and disappears when its lines do. A placement of
//!   the alternate screen is anchored to a screen row and is dropped when that screen is left.
//!
//! The store knows nothing about the cursor or the grid: the VT handler tells it where the
//! cursor is ([`Anchor`]) and applies the cursor movement it asks for ([`Output`]). The
//! platform layer tells it the size of a cell in pixels ([`Graphics::set_cell_size`]) and
//! draws the placements ([`Graphics::placements_on`]), scaling each image once to the pixel
//! size of its placement ([`scale::resample_bgra`]).
//!
//! Nothing is allocated until the first image arrives.

pub mod base64;
pub mod inflate;
mod kitty;
pub mod png;
pub mod scale;
mod sixel;

#[cfg(test)]
mod tests;

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;

/// Default budget for decoded pixels, in MiB, per terminal.
pub const DEFAULT_MEMORY_MB: usize = 32;
/// Largest budget the configuration accepts, in MiB.
pub const MAX_MEMORY_MB: usize = 512;
/// Most placements kept; the oldest go first.
const MAX_PLACEMENTS: usize = 1024;
/// Most cells a placement covers in one direction.
const MAX_CELLS: u32 = 1024;
/// Ids given to images the client did not name start here, far from the ones clients pick.
const AUTO_ID_BASE: u32 = 0x8000_0000;
/// A first and last line, both included.
pub type LineRange = Option<(u64, u64)>;

/// Cell size assumed until the platform reports the real one.
const DEFAULT_CELL: (u32, u32) = (8, 16);

static NEXT_UID: AtomicU64 = AtomicU64::new(1);

/// Stores that held pictures and were dropped; the renderer frees what it cached for them.
static RELEASED: Mutex<Vec<u64>> = Mutex::new(Vec::new());
/// Length of `RELEASED`, so that the renderer can skip the lock when there is nothing to take.
static RELEASED_LEN: AtomicUsize = AtomicUsize::new(0);

/// The `uid`s of the stores dropped since the last call (only those that held images).
pub fn take_released() -> Vec<u64> {
    if RELEASED_LEN.load(Ordering::Acquire) == 0 {
        return Vec::new();
    }
    let mut list = RELEASED.lock().unwrap_or_else(|e| e.into_inner());
    RELEASED_LEN.store(0, Ordering::Release);
    std::mem::take(&mut *list)
}

impl Drop for Graphics {
    fn drop(&mut self) {
        if self.revision != 0 {
            let mut list = RELEASED.lock().unwrap_or_else(|e| e.into_inner());
            list.push(self.uid);
            RELEASED_LEN.store(list.len(), Ordering::Release);
        }
    }
}

/// A decoded image.
pub struct Image {
    pub id: u32,
    /// The client's image number (`I=`), 0 when none.
    pub number: u32,
    pub width: u32,
    pub height: u32,
    /// Straight (not premultiplied) RGBA, row by row, top first.
    pub rgba: Vec<u8>,
    /// Changes whenever the pixels of an id change; part of the renderer's cache key.
    pub generation: u64,
    last_used: u64,
    /// Nobody can name this image (no id was given): it goes with its last placement.
    anonymous: bool,
}

/// Where and how an image is shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placement {
    pub image: u32,
    /// The client's placement id (`p=`), 0 when none.
    pub id: u32,
    /// Placed on the alternate screen: `line` is then a screen row.
    pub alt: bool,
    /// Absolute line of the first row (main screen) or screen row (alternate screen).
    pub line: u64,
    pub col: u32,
    /// Cells covered.
    pub cols: u32,
    pub rows: u32,
    /// Offset inside the first cell and size of the drawn image, in pixels at the cell size
    /// `cell0` the placement was made with (the renderer scales them with the cells).
    pub x_off: u32,
    pub y_off: u32,
    pub width: u32,
    pub height: u32,
    pub cell0: (u32, u32),
    /// Part of the image shown: `(x, y, w, h)` in image pixels.
    pub src: (u32, u32, u32, u32),
    pub z: i32,
    seq: u64,
}

impl Placement {
    /// The drawn rectangle `(x, y, w, h)` in pixels for cells of `cw` x `ch` pixels: `x` from
    /// the left edge of the grid, `y` from the top of the placement's first line.
    pub fn rect(&self, cw: i32, ch: i32) -> (i32, i32, i32, i32) {
        let sx = |v: u32| (i64::from(v) * i64::from(cw) / i64::from(self.cell0.0.max(1))) as i32;
        let sy = |v: u32| (i64::from(v) * i64::from(ch) / i64::from(self.cell0.1.max(1))) as i32;
        (
            self.col as i32 * cw + sx(self.x_off),
            sy(self.y_off),
            sx(self.width).max(1),
            sy(self.height).max(1),
        )
    }

    /// Identifies the placement within its store (it stays the same when the placement moves).
    pub fn seq(&self) -> u64 {
        self.seq
    }

    /// Last line covered.
    fn last_line(&self) -> u64 {
        self.line + u64::from(self.rows.max(1)) - 1
    }

    fn covers_cell(&self, line: u64, col: u32) -> bool {
        (self.line..=self.last_line()).contains(&line)
            && (self.col..self.col + self.cols.max(1)).contains(&col)
    }
}

/// The pixels of `img` as `p` shows them, scaled to the pixel size of the placement at cells
/// of `cw` x `ch` pixels: premultiplied BGRA, plus the width and height.
pub fn scaled_bgra(img: &Image, p: &Placement, cw: i32, ch: i32) -> (Vec<u8>, u32, u32) {
    let (_, _, w, h) = p.rect(cw, ch);
    let (w, h) = (w.max(1) as u32, h.max(1) as u32);
    let pixels = scale::resample_bgra(&img.rgba, (img.width, img.height), p.src, (w, h));
    (pixels, w, h)
}

/// Where the cursor is, as the handler sees it.
#[derive(Clone, Copy, Debug)]
pub struct Anchor {
    pub alt: bool,
    /// Line number of screen row 0: the absolute line on the main screen, 0 on the alternate one.
    pub top: u64,
    pub rows: u32,
    pub cols: u32,
    /// Cursor row (0-based, on the screen) and column.
    pub row: u32,
    pub col: u32,
}

impl Anchor {
    fn line(&self) -> u64 {
        self.top + u64::from(self.row)
    }
}

/// Cursor movement a command asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Advance {
    /// Lines down (scrolling at the bottom margin).
    pub down: u32,
    /// New column: `Some(n)` moves right by `n` columns, `None` goes to column 0.
    pub right: Option<u32>,
}

/// What a command leaves for the handler.
#[derive(Default, Debug, PartialEq, Eq)]
pub struct Output {
    /// Bytes for the program (kitty replies).
    pub reply: Vec<u8>,
    pub advance: Option<Advance>,
}

/// Parameters of a new placement.
pub(crate) struct PlaceSpec {
    pub image: u32,
    pub id: u32,
    /// Source rectangle; zero width or height means "to the edge".
    pub src: (u32, u32, u32, u32),
    pub x_off: u32,
    pub y_off: u32,
    /// Requested size in cells; 0 = natural size.
    pub cols: u32,
    pub rows: u32,
    pub z: i32,
}

pub struct Graphics {
    uid: u64,
    enabled: bool,
    budget: usize,
    used: usize,
    images: Vec<Image>,
    placements: Vec<Placement>,
    clock: u64,
    seq: u64,
    next_auto: u32,
    cell: (u32, u32),
    revision: u64,
    dirty_main: Option<(u64, u64)>,
    dirty_alt: Option<(u64, u64)>,
    apc: kitty::Apc,
    pending: Option<kitty::Transfer>,
    sixel: Option<Box<sixel::Decoder>>,
}

impl Default for Graphics {
    fn default() -> Self {
        Self::new()
    }
}

impl Graphics {
    pub fn new() -> Graphics {
        Graphics {
            uid: NEXT_UID.fetch_add(1, Ordering::Relaxed),
            enabled: true,
            budget: DEFAULT_MEMORY_MB << 20,
            used: 0,
            images: Vec::new(),
            placements: Vec::new(),
            clock: 0,
            seq: 0,
            next_auto: AUTO_ID_BASE,
            cell: DEFAULT_CELL,
            revision: 0,
            dirty_main: None,
            dirty_alt: None,
            apc: kitty::Apc::default(),
            pending: None,
            sixel: None,
        }
    }

    // ----- configuration -----

    /// Turns the protocols on or off. Turning them off forgets every image.
    pub fn set_enabled(&mut self, on: bool) {
        if self.enabled == on {
            return;
        }
        self.enabled = on;
        if !on {
            self.clear();
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Sets the budget for decoded pixels (clamped to 1..=[`MAX_MEMORY_MB`] MiB) and evicts
    /// images until they fit.
    pub fn set_memory_mb(&mut self, mb: usize) {
        self.budget = mb.clamp(1, MAX_MEMORY_MB) << 20;
        self.evict_for(0, None);
    }

    pub fn memory_budget(&self) -> usize {
        self.budget
    }

    /// Bytes of decoded pixels held.
    pub fn memory_used(&self) -> usize {
        self.used
    }

    /// Reports the size of a cell in pixels (the platform calls it whenever the font changes).
    pub fn set_cell_size(&mut self, w: u32, h: u32) {
        self.cell = (w.max(1), h.max(1));
    }

    pub fn cell_size(&self) -> (u32, u32) {
        self.cell
    }

    // ----- read access -----

    /// Identifies this store among others (the renderer keys its caches with it).
    pub fn uid(&self) -> u64 {
        self.uid
    }

    /// Changes whenever an image or a placement is added, changed or removed.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn image(&self, id: u32) -> Option<&Image> {
        self.images.iter().find(|i| i.id == id)
    }

    pub fn image_count(&self) -> usize {
        self.images.len()
    }

    /// No placement exists (the renderer skips all image work).
    pub fn has_placements(&self) -> bool {
        !self.placements.is_empty()
    }

    pub fn placements(&self) -> &[Placement] {
        &self.placements
    }

    /// The placements of one screen that touch lines `first..=last`, back to front (by
    /// z-index, then creation order).
    pub fn placements_on(&self, alt: bool, first: u64, last: u64) -> Vec<&Placement> {
        let mut v: Vec<&Placement> = self
            .placements
            .iter()
            .filter(|p| p.alt == alt && p.line <= last && p.last_line() >= first)
            .collect();
        // Insertion sort by (z, seq): a few placements per screen, and it keeps a generic sort
        // (about 3 KB of `.exe`) out of the binary. Keys are unique, so stability does not matter.
        for i in 1..v.len() {
            let mut j = i;
            while j > 0 && (v[j - 1].z, v[j - 1].seq) > (v[j].z, v[j].seq) {
                v.swap(j - 1, j);
                j -= 1;
            }
        }
        v
    }

    /// Lines changed since the last call, as `(first, last)` of the main screen (absolute
    /// lines) and of the alternate one (rows).
    pub fn take_dirty(&mut self) -> (LineRange, LineRange) {
        (self.dirty_main.take(), self.dirty_alt.take())
    }

    /// True while a chunked kitty transfer or a sixel image is being received.
    pub fn is_receiving(&self) -> bool {
        self.pending.is_some() || self.sixel.is_some()
    }

    // ----- internals shared by the protocols -----

    fn tick(&mut self) -> u64 {
        self.clock += 1;
        self.clock
    }

    fn touch_rows(&mut self, alt: bool, first: u64, last: u64) {
        let slot = if alt {
            &mut self.dirty_alt
        } else {
            &mut self.dirty_main
        };
        *slot = Some(match *slot {
            Some((a, b)) => (a.min(first), b.max(last)),
            None => (first, last),
        });
        self.revision += 1;
    }

    fn fresh_id(&mut self) -> u32 {
        loop {
            let id = self.next_auto;
            self.next_auto = if id == u32::MAX { AUTO_ID_BASE } else { id + 1 };
            if self.image(id).is_none() {
                return id;
            }
        }
    }

    /// Stores `img` (replacing an image with the same id) after making room for it.
    pub(crate) fn store_image(&mut self, mut img: Image) -> Result<(), &'static str> {
        let size = img.rgba.len();
        if size > self.budget {
            return Err("ENOMEM:Image is larger than the graphics memory limit");
        }
        self.remove_image(img.id);
        self.evict_for(size, None);
        img.last_used = self.tick();
        img.generation = self.clock;
        self.used += size;
        self.images.push(img);
        self.revision += 1;
        Ok(())
    }

    pub(crate) fn new_image(
        &mut self,
        id: u32,
        number: u32,
        (width, height): (u32, u32),
        rgba: Vec<u8>,
    ) -> Image {
        let anonymous = id == 0;
        let id = if anonymous { self.fresh_id() } else { id };
        Image {
            id,
            number,
            width,
            height,
            rgba,
            generation: 0,
            last_used: 0,
            anonymous,
        }
    }

    /// An id for an image the client numbered with `I=`.
    pub(crate) fn id_for_number(&mut self) -> u32 {
        self.fresh_id()
    }

    /// Drops images, least recently used first (those without placements before the rest),
    /// until `extra` more bytes fit in the budget. `keep` is never dropped.
    fn evict_for(&mut self, extra: usize, keep: Option<u32>) {
        while self.used + extra > self.budget {
            let victim = self
                .images
                .iter()
                .filter(|i| Some(i.id) != keep)
                .min_by_key(|i| {
                    let placed = self.placements.iter().any(|p| p.image == i.id);
                    (placed, i.last_used)
                })
                .map(|i| i.id);
            match victim {
                Some(id) => self.remove_image(id),
                None => break,
            }
        }
    }

    /// Removes an image and every placement of it.
    pub(crate) fn remove_image(&mut self, id: u32) {
        let Some(at) = self.images.iter().position(|i| i.id == id) else {
            return;
        };
        let img = self.images.swap_remove(at);
        self.used -= img.rgba.len();
        self.remove_placements(|p| p.image == id);
        self.revision += 1;
    }

    /// Removes the placements `pred` selects; the images only they kept alive (anonymous
    /// ones) go too.
    fn remove_placements(&mut self, mut pred: impl FnMut(&Placement) -> bool) {
        let mut touched: Vec<u32> = Vec::new();
        let mut dirty: Vec<(bool, u64, u64)> = Vec::new();
        self.placements.retain(|p| {
            if pred(p) {
                touched.push(p.image);
                dirty.push((p.alt, p.line, p.last_line()));
                false
            } else {
                true
            }
        });
        for (alt, a, b) in dirty {
            self.touch_rows(alt, a, b);
        }
        touched.sort_unstable();
        touched.dedup();
        for id in touched {
            let orphan = !self.placements.iter().any(|p| p.image == id);
            if orphan && self.image(id).is_some_and(|i| i.anonymous) {
                self.remove_image(id);
            }
        }
    }

    /// Creates a placement of `spec.image` at the cursor. Returns it (for the cursor
    /// movement) or an error message in the protocol's wording.
    pub(crate) fn place(
        &mut self,
        a: &Anchor,
        spec: &PlaceSpec,
    ) -> Result<Placement, &'static str> {
        let (cw, ch) = self.cell;
        let (iw, ih) = {
            let img = self.image(spec.image).ok_or("ENOENT:Image not found")?;
            (img.width, img.height)
        };
        let (mut sx, mut sy, mut sw, mut sh) = spec.src;
        sx = sx.min(iw - 1);
        sy = sy.min(ih - 1);
        sw = if sw == 0 { iw - sx } else { sw.min(iw - sx) };
        sh = if sh == 0 { ih - sy } else { sh.min(ih - sy) };
        let (x_off, y_off) = (spec.x_off.min(cw - 1), spec.y_off.min(ch - 1));
        let cap = |cells: u32, cell: u32| u64::from(cells.min(MAX_CELLS)) * u64::from(cell);
        let (dw, dh) = match (spec.cols, spec.rows) {
            (0, 0) => (
                u64::from(sw).min(cap(MAX_CELLS, cw)),
                u64::from(sh).min(cap(MAX_CELLS, ch)),
            ),
            (c, 0) => {
                let w = cap(c, cw);
                (
                    w,
                    (w * u64::from(sh) / u64::from(sw)).clamp(1, cap(MAX_CELLS, ch)),
                )
            }
            (0, r) => {
                let h = cap(r, ch);
                (
                    (h * u64::from(sw) / u64::from(sh)).clamp(1, cap(MAX_CELLS, cw)),
                    h,
                )
            }
            (c, r) => (cap(c, cw), cap(r, ch)),
        };
        let (dw, dh) = (dw.max(1) as u32, dh.max(1) as u32);
        let cols = (x_off + dw).div_ceil(cw).clamp(1, MAX_CELLS);
        let rows = (y_off + dh).div_ceil(ch).clamp(1, MAX_CELLS);
        self.seq += 1;
        let p = Placement {
            image: spec.image,
            id: spec.id,
            alt: a.alt,
            line: a.line(),
            col: a.col,
            cols,
            rows,
            x_off,
            y_off,
            width: dw,
            height: dh,
            cell0: (cw, ch),
            src: (sx, sy, sw, sh),
            z: spec.z,
            seq: self.seq,
        };
        if spec.id != 0 {
            let (alt, image, id) = (p.alt, p.image, p.id);
            self.remove_placements(|q| q.alt == alt && q.image == image && q.id == id);
        }
        if self.placements.len() >= MAX_PLACEMENTS {
            let oldest = self.placements.iter().map(|q| q.seq).min().unwrap_or(0);
            self.remove_placements(|q| q.seq == oldest);
        }
        let now = self.tick();
        if let Some(img) = self.images.iter_mut().find(|i| i.id == spec.image) {
            img.last_used = now;
        }
        self.touch_rows(p.alt, p.line, p.last_line());
        self.placements.push(p.clone());
        Ok(p)
    }

    // ----- events from the grid -----

    /// Forgets every image and placement (also the data of unfinished transfers).
    pub fn clear(&mut self) {
        self.pending = None;
        self.sixel = None;
        self.apc = kitty::Apc::default();
        for p in std::mem::take(&mut self.placements) {
            self.touch_rows(p.alt, p.line, p.last_line());
        }
        self.images = Vec::new();
        self.used = 0;
        self.revision += 1;
    }

    /// Forgets a half-received transfer (RIS).
    pub fn clear_receiving(&mut self) {
        self.pending = None;
        self.sixel = None;
        self.apc.cancel();
    }

    /// Placements of the alternate screen go when it is entered or left.
    pub fn drop_alt(&mut self) {
        if self.placements.iter().any(|p| p.alt) {
            self.remove_placements(|p| p.alt);
        }
    }

    /// Main screen lines before `first` left the scrollback: their placements are gone.
    pub fn prune_before(&mut self, first: u64) {
        if self
            .placements
            .iter()
            .any(|p| !p.alt && p.last_line() < first)
        {
            self.remove_placements(|p| !p.alt && p.last_line() < first);
        }
    }

    /// Whole rows `from..to` of a screen were blanked (`top` is the line of row 0).
    pub fn erase_rows(&mut self, alt: bool, top: u64, from: usize, to: usize) {
        if self.placements.is_empty() || from >= to {
            return;
        }
        let (a, b) = (top + from as u64, top + to as u64);
        self.remove_placements(|p| p.alt == alt && p.line < b && p.last_line() >= a);
    }

    /// Lines at or after `line` no longer exist (the screen got shorter, or was reset): the
    /// placements that start there go.
    pub fn truncate_from(&mut self, alt: bool, line: u64) {
        if self
            .placements
            .iter()
            .any(|p| p.alt == alt && p.line >= line)
        {
            self.remove_placements(|p| p.alt == alt && p.line >= line);
        }
    }

    /// Lines `lo..=hi` (a scroll region) moved by `n`; `up` moves them toward `lo`.
    /// Placements inside move with their lines, the ones pushed out of the region go.
    pub fn scroll_region(&mut self, alt: bool, lo: u64, hi: u64, n: u64, up: bool) {
        if !self
            .placements
            .iter()
            .any(|p| p.alt == alt && p.line >= lo && p.line <= hi)
        {
            return;
        }
        let mut moved: Vec<(u64, u64)> = Vec::new();
        let mut gone: Vec<u64> = Vec::new();
        for p in self.placements.iter_mut().filter(|p| p.alt == alt) {
            if p.line < lo || p.line > hi {
                continue;
            }
            let new = if up {
                p.line.checked_sub(n).filter(|&l| l >= lo)
            } else {
                Some(p.line + n).filter(|&l| l + u64::from(p.rows.max(1)) - 1 <= hi)
            };
            match new {
                Some(l) => {
                    moved.push((
                        p.line.min(l),
                        p.last_line().max(l + u64::from(p.rows.max(1)) - 1),
                    ));
                    p.line = l;
                }
                None => gone.push(p.seq),
            }
        }
        for (a, b) in moved {
            self.touch_rows(alt, a, b);
        }
        if !gone.is_empty() {
            self.remove_placements(|p| gone.contains(&p.seq));
        }
    }

    /// Re-anchors placements after a rewrap. `map` gives the new line for an old one, or
    /// `None` when the line is gone.
    pub fn remap_main(&mut self, mut map: impl FnMut(u64) -> Option<u64>) {
        if !self.placements.iter().any(|p| !p.alt) {
            return;
        }
        let mut gone: Vec<u64> = Vec::new();
        for p in self.placements.iter_mut().filter(|p| !p.alt) {
            match map(p.line) {
                Some(l) => p.line = l,
                None => gone.push(p.seq),
            }
        }
        self.revision += 1;
        self.dirty_main = Some((0, u64::MAX));
        if !gone.is_empty() {
            self.remove_placements(|p| gone.contains(&p.seq));
        }
    }

    /// Main screen placements, as `(index, line)`, for callers that rewrap lines.
    pub fn main_lines(&self) -> Vec<u64> {
        self.placements
            .iter()
            .filter(|p| !p.alt)
            .map(|p| p.line)
            .collect()
    }
}

impl Graphics {
    /// Consistency checks for tests: the budget is kept, the accounting adds up and every
    /// placement has its image and starts above `end` (the first line past the main screen)
    /// or `rows` (the alternate screen).
    pub fn check(&self, end: u64, rows: u64) -> Result<(), String> {
        let total: usize = self.images.iter().map(|i| i.rgba.len()).sum();
        if total != self.used || self.used > self.budget {
            return Err(format!(
                "memory {} / {} (budget {})",
                total, self.used, self.budget
            ));
        }
        for (n, i) in self.images.iter().enumerate() {
            if i.rgba.len() != i.width as usize * i.height as usize * 4 || i.rgba.is_empty() {
                return Err(format!("image {} has a bad size", i.id));
            }
            if self.images[..n].iter().any(|o| o.id == i.id) {
                return Err(format!("image id {} twice", i.id));
            }
        }
        if self.placements.len() > MAX_PLACEMENTS {
            return Err("too many placements".into());
        }
        for p in &self.placements {
            if self.image(p.image).is_none() {
                return Err(format!("placement of the missing image {}", p.image));
            }
            let limit = if p.alt { rows } else { end };
            if p.line >= limit
                || p.cols == 0
                || p.rows == 0
                || p.cols > MAX_CELLS
                || p.rows > MAX_CELLS
            {
                return Err(format!(
                    "placement out of range: line {} of {limit}",
                    p.line
                ));
            }
        }
        Ok(())
    }
}
