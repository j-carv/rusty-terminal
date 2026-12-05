//! GDI renderer: draws grid rows into a persistent back buffer (a memory DC with a bitmap
//! the size of the client area) and copies regions of it to the window.
//!
//! Only the rows the caller names are redrawn. A row is split into runs of cells with the
//! same style; each run is one `ExtTextOutW` with `ETO_OPAQUE` (background and text) and a
//! per-character advance array, so glyphs stay on the cell grid whatever the font does.
//! Wide characters advance two cells; clusters (base plus combining marks) advance once, with
//! zero advance for the extra UTF-16 units. Underline, strike-through and the cursor are
//! plain filled rectangles drawn afterwards.
//!
//! The same code draws into an off-screen DIB section for `--screenshot`.

use crate::core::chrome::palette::Palette;
use crate::core::chrome::{body_rect, content_rect, grid_fit, ChromeMetrics};
use crate::core::config::{Antialias, Colors, Config};
use crate::core::fallback::Choice;
use crate::core::grid::{Cell, CursorShape, Grid};
use crate::core::layout::Rect as PxRect;
use crate::core::scrollback::LineBuf;
use crate::core::search::Span;
use crate::core::selection::Selection;
use crate::core::style::{attr, Color, Style, Underline};
use crate::platform::fonts::{self, Fallback};
use crate::sys::gdi32::{self as gdi, rgb, Colorref, Hbitmap, Hfont, Hgdiobj};
use crate::sys::user32::{self, Hdc, Rect};
use std::ffi::c_void;
use std::ptr::{null, null_mut};

mod chrome;
#[path = "glyphs_gdi.rs"]
mod glyphs_gdi;
mod images;
mod shade;
pub use chrome::{SearchView, StatusText, StripView};

/// Last-resort family, present on every Windows.
const LAST_RESORT_FONT: &str = "Courier New";
/// Font size limits in points (the same range `[font] size` accepts).
pub const MIN_FONT_PT: f32 = 4.0;
pub const MAX_FONT_PT: f32 = 100.0;

// ---------------------------------------------------------------------------- colors ---

/// Resolved colors: default fg/bg, cursor and the full 256-entry palette.
pub struct Theme {
    pub fg: Colorref,
    pub bg: Colorref,
    pub cursor: Colorref,
    /// Background of selected cells (the text keeps its color).
    pub selection: Colorref,
    pub palette: [Colorref; 256],
}

impl Theme {
    /// Colors 0-15 come from the config; 16-231 are the 6x6x6 cube and 232-255 the gray ramp.
    pub fn from_colors(c: &Colors) -> Theme {
        const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
        let mut palette = [0; 256];
        for (slot, p) in palette.iter_mut().zip(c.palette.iter()) {
            *slot = rgb(p.r, p.g, p.b);
        }
        for i in 0..216 {
            palette[16 + i] = rgb(LEVELS[i / 36], LEVELS[(i / 6) % 6], LEVELS[i % 6]);
        }
        for i in 0..24 {
            let v = 8 + 10 * i as u8;
            palette[232 + i] = rgb(v, v, v);
        }
        Theme {
            fg: rgb(c.foreground.r, c.foreground.g, c.foreground.b),
            bg: rgb(c.background.r, c.background.g, c.background.b),
            cursor: rgb(c.cursor.r, c.cursor.g, c.cursor.b),
            selection: rgb(c.selection.r, c.selection.g, c.selection.b),
            palette,
        }
    }

    fn color(&self, c: Color, default: Colorref) -> Colorref {
        match c {
            Color::Default => default,
            Color::Indexed(n) => self.palette[n as usize],
            Color::Rgb(r, g, b) => rgb(r, g, b),
        }
    }

    /// Foreground and background of a style. `reverse` is DECSCNM (screen-wide reverse video).
    pub fn resolve(&self, st: &Style, reverse: bool) -> (Colorref, Colorref) {
        let (dfg, dbg) = if reverse {
            (self.bg, self.fg)
        } else {
            (self.fg, self.bg)
        };
        let mut fg = self.color(st.fg, dfg);
        let mut bg = self.color(st.bg, dbg);
        if st.has(attr::INVERSE) {
            std::mem::swap(&mut fg, &mut bg);
        }
        if st.has(attr::DIM) {
            fg = mix(fg, bg);
        }
        if st.has(attr::HIDDEN) {
            fg = bg;
        }
        (fg, bg)
    }
}

/// Least contrast ratio (WCAG, 1 to 21) text keeps against the selection background; below it
/// the text takes the default foreground, so red or dark blue text stays readable when selected.
const MIN_SELECTION_CONTRAST: f32 = 3.0;

/// Alpha (of 255) of the accent tinted into the background of a search match, and into the
/// selection background where a match lies under it.
const MATCH_TINT: u8 = 68;
const MATCH_IN_SELECTION: u8 = 90;

/// Relative luminance of a `COLORREF` (0 to 1).
fn luminance(c: Colorref) -> f32 {
    let channel = |shift: u32| {
        let v = ((c >> shift) & 0xFF) as f32 / 255.0;
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(0) + 0.7152 * channel(8) + 0.0722 * channel(16)
}

/// WCAG contrast ratio of two colors.
fn contrast(a: Colorref, b: Colorref) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// Two thirds of `a` plus one third of `b` (the faint look of SGR 2).
fn mix(a: Colorref, b: Colorref) -> Colorref {
    let ch = |shift: u32| {
        let (x, y) = ((a >> shift) & 0xFF, (b >> shift) & 0xFF);
        ((2 * x + y) / 3) << shift
    };
    ch(0) | ch(8) | ch(16)
}

// ------------------------------------------------------------------------------ BMP ---

/// Encodes top-down 32-bit BGRA `pixels` (`width * height * 4` bytes) as a 24-bit BMP file.
pub fn encode_bmp24(width: usize, height: usize, pixels: &[u8]) -> Vec<u8> {
    let row_bytes = (width * 3).div_ceil(4) * 4;
    let image = row_bytes * height;
    let mut out = Vec::with_capacity(54 + image);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&((54 + image) as u32).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(width as i32).to_le_bytes());
    out.extend_from_slice(&(height as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(&[0; 4]); // BI_RGB
    out.extend_from_slice(&(image as u32).to_le_bytes());
    out.extend_from_slice(&[0; 16]); // resolution, palette counts
    for y in (0..height).rev() {
        let row = &pixels[y * width * 4..(y + 1) * width * 4];
        for px in row.chunks_exact(4) {
            out.extend_from_slice(&px[..3]);
        }
        out.resize(out.len() + row_bytes - width * 3, 0);
    }
    out
}

// ---------------------------------------------------------------------------- render ---

/// DPI of the primary screen, for when the per-window query is not available.
pub fn screen_dpi() -> u32 {
    // SAFETY: a null window gives the screen DC, released right after.
    unsafe {
        let dc = user32::GetDC(null_mut());
        let dpi = gdi::GetDeviceCaps(dc, gdi::LOGPIXELSX);
        user32::ReleaseDC(null_mut(), dc);
        if dpi > 0 {
            dpi as u32
        } else {
            user32::USER_DEFAULT_SCREEN_DPI
        }
    }
}

/// Inclusive columns of viewport row `row` that `sel` highlights, `None` for no highlight (no
/// selection, or a click that has not selected anything yet). Pure bookkeeping: the window
/// compares it with what was last drawn to know which rows to repaint.
pub fn row_selection(grid: &Grid, sel: &Selection, row: usize) -> Option<(usize, usize)> {
    if sel.is_empty() {
        return None;
    }
    let top = grid
        .screen_top_abs()
        .saturating_sub(grid.display_offset() as u64);
    let (lo, hi) = sel.col_range(top + row as u64)?;
    let last = grid.cols().checked_sub(1)?;
    (lo <= last).then_some((lo, hi.min(last)))
}

/// Widens `(lo, hi)` so a wide character is never cut in half.
fn snap_to_wide(cells: &[Cell], (mut lo, mut hi): (usize, usize)) -> (usize, usize) {
    if cells.get(lo).is_some_and(|c| c.is_spacer()) {
        lo = lo.saturating_sub(1);
    }
    if cells.get(hi).is_some_and(|c| c.is_wide()) {
        hi += 1;
    }
    (lo, hi.min(cells.len().saturating_sub(1)))
}

/// The cursor as it should be drawn this frame (absent when hidden or in the off blink phase).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CursorView {
    pub row: usize,
    pub col: usize,
    pub shape: CursorShape,
    /// A filled cursor when the window has focus, a hollow block otherwise.
    pub focused: bool,
}

/// Where the back buffer lives.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    /// Bitmap compatible with the screen (for windows).
    Window,
    /// 32-bit DIB section whose pixels can be read back (for `--screenshot`).
    Dib,
}

/// Family names tried in order for the terminal font.
struct FontPlan {
    families: Vec<String>,
    /// The `[font] fallback` families again, for glyphs the chosen font lacks.
    fallback: Vec<String>,
    size_pt: f32,
    antialias: Antialias,
}

/// A cell drawn with a fallback font: where it is in the run and which units are its text.
#[derive(Clone, Copy)]
struct FbCell {
    /// Column offset in the run.
    col: i32,
    /// Width in cells (1 or 2).
    cells: i32,
    face: u8,
    /// Range of `Renderer::fb_text`.
    units: (u32, u32),
}

pub struct Renderer {
    theme: Theme,
    plan: FontPlan,
    /// GDI quality of the terminal fonts: `[font] antialias`, or ClearType where the face
    /// refuses grayscale at this size.
    quality: u8,
    surface_kind: Surface,
    dc: Hdc,
    /// Bitmap that was selected into `dc` originally, restored before deleting ours.
    orig_bitmap: Hgdiobj,
    bitmap: Hbitmap,
    /// Pixels of the DIB section (null for window surfaces).
    bits: *mut u8,
    width: i32,
    height: i32,
    dpi: u32,
    /// `[window] padding` (96 DPI pixels), kept to rebuild the metrics when the DPI changes.
    padding_cfg: u32,
    /// Chrome sizes at the current DPI (no title strip for off-screen screenshots).
    metrics: ChromeMetrics,
    /// The status bar is shown: `metrics.footer_h` is its height (see [`Renderer::set_footer`]).
    footer_on: bool,
    /// What the mods put on each tab, indexed like the strip's tabs.
    tab_decor: Vec<Option<crate::core::mods::status::TabDecor>>,
    /// Colours of the title strip, caption buttons and scrollbar.
    palette: Palette,
    ui: chrome::UiFonts,
    /// Regular, bold, italic, bold italic (null until first used, except the regular one).
    fonts: [Hfont; 4],
    cell_w: i32,
    cell_h: i32,
    /// Client position of the top-left corner of the character grid (of the pane being drawn).
    origin: (i32, i32),
    /// The pane being drawn: the whole body for a single pane (see [`Renderer::set_pane`]).
    pane: PxRect,
    /// Line thickness for decorations: one pixel at 96 dpi, scaled.
    thick: i32,
    reverse: bool,
    cur_font: Hfont,
    cur_fg: Option<Colorref>,
    cur_bg: Option<Colorref>,
    text: Vec<u16>,
    dx: Vec<i32>,
    scratch: String,
    /// `[font] builtin_glyphs`: draw box, block and Powerline glyphs ourselves.
    builtin_glyphs: bool,
    /// Built-in glyphs of the run being drawn: `(column offset in the run, character)`.
    builtin: Vec<(i32, char)>,
    glyph_cache: glyphs_gdi::GlyphCache,
    /// Font fallback: choices per character and the fonts of the fallback families.
    fb: Fallback,
    /// Cells of the run being drawn that use a fallback font, and their UTF-16 text.
    fb_cells: Vec<FbCell>,
    fb_text: Vec<u16>,
    /// Text and advances of one batch of fallback cells.
    fb_run: (Vec<u16>, Vec<i32>),
    /// Scratch for decoding scrollback rows (`Grid::view_row`).
    line_buf: LineBuf,
    /// Scaled copies of the inline images on screen (empty until one is drawn).
    images: images::Images,
    /// The dimmed backdrop of the settings modal (see `shade.rs`).
    shade: shade::Shade,
    /// The row being drawn has images under its text (see `images.rs`).
    under_row: bool,
}

/// Families to try for the terminal font: the preferred one, the comma separated fallbacks and
/// the last resort.
fn font_families(font: &crate::core::config::Font) -> Vec<String> {
    std::iter::once(font.family.clone())
        .chain(fallback_families(font))
        .chain(std::iter::once(LAST_RESORT_FONT.to_string()))
        .filter(|f| !f.is_empty())
        .collect()
}

/// The comma separated `[font] fallback` list.
fn fallback_families(font: &crate::core::config::Font) -> Vec<String> {
    font.fallback
        .split(',')
        .map(|f| f.trim().to_string())
        .filter(|f| !f.is_empty())
        .collect()
}

fn plan_for(font: &crate::core::config::Font) -> FontPlan {
    FontPlan {
        families: font_families(font),
        fallback: fallback_families(font),
        size_pt: font.size,
        antialias: font.antialias,
    }
}

fn scale(v: u32, dpi: u32) -> i32 {
    ((v * dpi + 48) / 96) as i32
}

impl Renderer {
    /// Creates a renderer with fonts and metrics but no back buffer (call [`Renderer::resize`]).
    pub fn new(config: &Config, dpi: u32, surface_kind: Surface) -> Renderer {
        // SAFETY: a null reference DC asks for a memory DC compatible with the screen.
        let dc = unsafe { gdi::CreateCompatibleDC(null_mut()) };
        let mut r = Renderer {
            theme: Theme::from_colors(&config.colors),
            plan: plan_for(&config.font),
            quality: gdi::ANTIALIASED_QUALITY,
            surface_kind,
            dc,
            orig_bitmap: null_mut(),
            bitmap: null_mut(),
            bits: null_mut(),
            width: 0,
            height: 0,
            dpi: 96,
            padding_cfg: config.window.padding,
            metrics: ChromeMetrics::default(),
            footer_on: false,
            tab_decor: Vec::new(),
            palette: crate::platform::theme::chrome_palette(&config.colors),
            ui: chrome::UiFonts::default(),
            fonts: [null_mut(); 4],
            cell_w: 8,
            cell_h: 16,
            origin: (0, 0),
            pane: PxRect::default(),
            thick: 1,
            reverse: false,
            cur_font: null_mut(),
            cur_fg: None,
            cur_bg: None,
            text: Vec::new(),
            dx: Vec::new(),
            scratch: String::new(),
            builtin_glyphs: config.font.builtin_glyphs,
            builtin: Vec::new(),
            glyph_cache: glyphs_gdi::GlyphCache::default(),
            fb: Fallback::new(),
            fb_cells: Vec::new(),
            fb_text: Vec::new(),
            fb_run: (Vec::new(), Vec::new()),
            line_buf: LineBuf::new(),
            images: images::Images::new(),
            shade: shade::Shade::new(),
            under_row: false,
        };
        r.set_dpi(dpi);
        r
    }

    /// Darkens the rectangle `r` of the back buffer by `alpha` (0 to 255): the backdrop of the
    /// settings modal, painted after the rows it covers.
    pub fn shade(&mut self, r: &Rect, alpha: u8) {
        self.shade.paint(self.dc, r, alpha);
    }

    /// (Re)creates the fonts for `dpi` and recomputes the cell size. The caller then resizes
    /// the window and the back buffer and redraws everything.
    pub fn set_dpi(&mut self, dpi: u32) {
        self.dpi = dpi.clamp(24, 960);
        self.free_fonts();
        self.quality = fonts::quality_of(self.plan.antialias);
        let (mut family, mut regular) = self.pick_regular_font();
        // A face that refuses grayscale at this size would come out with no smoothing at all.
        self.select_font(regular);
        if self.quality == gdi::ANTIALIASED_QUALITY && !fonts::gray_allowed(self.dc, self.px()) {
            self.delete_font(regular);
            self.quality = gdi::CLEARTYPE_QUALITY;
            (family, regular) = self.pick_regular_font();
        }
        self.fonts[0] = regular;
        let size = (self.px(), self.quality);
        self.fb.reset(regular, &family, &self.plan.fallback, size);
        self.plan.families.insert(0, family);
        self.plan.families.truncate(1);
        self.select_font(regular);
        let mut tm = gdi::TextMetricW::default();
        // SAFETY: `dc` is a live memory DC with the regular font selected; `tm` is a live
        // TEXTMETRICW.
        unsafe { gdi::GetTextMetricsW(self.dc, &mut tm) };
        self.cell_w = tm.ave_char_width.max(1);
        self.cell_h = tm.height.max(1);
        self.metrics = ChromeMetrics::default()
            .with_padding(self.padding_cfg)
            .scaled(self.dpi);
        if self.surface_kind == Surface::Dib {
            self.metrics.strip_h = 0;
        }
        self.metrics.footer_h = self.footer_height();
        self.thick = scale(1, self.dpi).max(1);
        self.make_ui_fonts();
        self.relayout();
    }

    /// The DPI the sizes were computed for.
    pub fn dpi(&self) -> u32 {
        self.dpi
    }

    /// Chrome sizes at the current DPI.
    pub fn metrics(&self) -> &ChromeMetrics {
        &self.metrics
    }

    /// The height the status bar has while it is shown: one text row and a little air.
    fn footer_height(&self) -> u32 {
        if self.footer_on && self.surface_kind != Surface::Dib {
            self.cell_h.max(1) as u32 + 2 * scale(3, self.dpi) as u32
        } else {
            0
        }
    }

    /// Shows or hides the status bar. True when that changed the body: the caller then lays the
    /// panes out again.
    pub fn set_footer(&mut self, on: bool) -> bool {
        if self.footer_on == on {
            return false;
        }
        self.footer_on = on;
        self.metrics.footer_h = self.footer_height();
        self.relayout();
        true
    }

    /// Chrome colours of the current theme.
    pub fn palette(&self) -> &Palette {
        &self.palette
    }

    /// Where the grid sits: the padded body area, with the leftover pixels split evenly.
    fn relayout(&mut self) {
        let (w, h) = (self.width as u32, self.height as u32);
        let body = body_rect(w, h, &self.metrics);
        self.set_pane(body, content_rect(w, h, &self.metrics));
    }

    /// Makes `outer` the pane the drawing and the row rectangles refer to, with the character
    /// grid centred in `content` (the pane minus its padding). A window with one pane has the
    /// whole body as `outer`; the window layer sets the rectangle of each pane before it draws
    /// or invalidates rows of that pane.
    pub fn set_pane(&mut self, outer: PxRect, content: PxRect) {
        let fit = grid_fit(content, self.cell_w as u32, self.cell_h as u32);
        self.origin = (fit.origin_x as i32, fit.origin_y as i32);
        self.pane = outer;
    }

    /// Grid size (at least 2 x 1) that fits `content`.
    pub fn grid_size_in(&self, content: PxRect) -> (usize, usize) {
        let cols = (content.w / self.cell_w as u32).max(2);
        let rows = (content.h / self.cell_h as u32).max(1);
        (cols as usize, rows as usize)
    }

    /// Applies a reloaded config: colours, chrome palette, fonts, size and padding. The caller
    /// then lays the grid out again and redraws everything.
    /// The colours of a new config whose fonts and padding did not change: no font is rebuilt and
    /// no layout changes, so the change costs a repaint (`set_config` does the rest).
    pub fn set_palette_colors(&mut self, colors: &Colors) {
        self.theme = Theme::from_colors(colors);
        self.palette = crate::platform::theme::chrome_palette(colors);
    }

    pub fn set_config(&mut self, config: &Config) {
        self.theme = Theme::from_colors(&config.colors);
        self.palette = crate::platform::theme::chrome_palette(&config.colors);
        self.plan = plan_for(&config.font);
        self.padding_cfg = config.window.padding;
        self.builtin_glyphs = config.font.builtin_glyphs;
        self.set_dpi(self.dpi);
    }

    /// Current font size in points.
    pub fn font_size(&self) -> f32 {
        self.plan.size_pt
    }

    /// Changes the font size (clamped to `MIN_FONT_PT..=MAX_FONT_PT`) and recomputes the cell
    /// size. False when the size did not change. The caller then re-lays out the grid.
    pub fn set_font_size(&mut self, pt: f32) -> bool {
        let pt = crate::core::clamp_to(pt, MIN_FONT_PT, MAX_FONT_PT);
        if pt == self.plan.size_pt {
            return false;
        }
        self.plan.size_pt = pt;
        self.set_dpi(self.dpi);
        true
    }

    /// Size of one character cell in pixels.
    pub fn cell_size(&self) -> (i32, i32) {
        (self.cell_w, self.cell_h)
    }

    /// Client size in pixels that holds `cols` x `rows` cells plus the padding and the strip.
    pub fn client_size_for(&self, cols: usize, rows: usize) -> (i32, i32) {
        let pad = self.metrics.padding as i32;
        (
            cols as i32 * self.cell_w + 2 * pad,
            self.metrics.strip_h as i32
                + rows as i32 * self.cell_h
                + 2 * pad
                + self.metrics.footer_h as i32,
        )
    }

    /// Grid size (at least 2 x 1) that fits a client area of `width` x `height` pixels.
    pub fn grid_size_for(&self, width: i32, height: i32) -> (usize, usize) {
        let area = content_rect(width.max(0) as u32, height.max(0) as u32, &self.metrics);
        let cols = (area.w / self.cell_w as u32).max(2);
        let rows = (area.h / self.cell_h as u32).max(1);
        (cols as usize, rows as usize)
    }

    /// Client-area rectangle of grid row `row` of the current pane, padding included on the
    /// left and right.
    pub fn row_rect(&self, row: usize) -> Rect {
        let top = self.origin.1 + row as i32 * self.cell_h;
        Rect {
            left: self.pane.x as i32,
            top,
            right: (self.pane.x + self.pane.w) as i32,
            bottom: top + self.cell_h,
        }
    }

    pub fn set_reverse(&mut self, reverse: bool) -> bool {
        std::mem::replace(&mut self.reverse, reverse) != reverse
    }

    pub fn surface_size(&self) -> (i32, i32) {
        (self.width, self.height)
    }

    // ----- fonts -----

    /// Em height in pixels of the terminal font at the current size and DPI.
    fn px(&self) -> i32 {
        ((self.plan.size_pt * self.dpi as f32 / 72.0).round() as i32).max(4)
    }

    fn create_font(&self, family: &str, bold: bool, italic: bool) -> Hfont {
        let pitch = gdi::FIXED_PITCH | gdi::FF_MODERN;
        let lf = fonts::logfont(family, bold, italic, self.px(), pitch, self.quality);
        // SAFETY: `lf` is a fully initialized LOGFONTW.
        unsafe { gdi::CreateFontIndirectW(&lf) }
    }

    /// Face name GDI actually selected for `font` (the mapper substitutes silently).
    fn face_of(&mut self, font: Hfont) -> String {
        self.select_font(font);
        let mut buf = [0u16; gdi::LF_FACESIZE + 1];
        // SAFETY: `buf` holds `LF_FACESIZE + 1` UTF-16 units and `dc` is a live DC.
        let n = unsafe { gdi::GetTextFaceW(self.dc, buf.len() as i32, buf.as_mut_ptr()) };
        let n = (n.max(1) as usize - 1).min(buf.len());
        String::from_utf16_lossy(&buf[..n])
    }

    /// First family of the plan that GDI really has; the last resort otherwise.
    fn pick_regular_font(&mut self) -> (String, Hfont) {
        let families = self.plan.families.clone();
        for family in &families {
            let font = self.create_font(family, false, false);
            if font.is_null() {
                continue;
            }
            if self.face_of(font).eq_ignore_ascii_case(family) {
                return (family.clone(), font);
            }
            self.delete_font(font);
        }
        (
            LAST_RESORT_FONT.to_string(),
            self.create_font(LAST_RESORT_FONT, false, false),
        )
    }

    fn select_font(&mut self, font: Hfont) {
        if font != self.cur_font {
            // SAFETY: `dc` is a live memory DC and `font` a live font handle.
            unsafe { gdi::SelectObject(self.dc, font) };
            self.cur_font = font;
        }
    }

    /// Deletes a font of ours, first selecting a stock one if it is the DC's current font
    /// (GDI cannot delete a selected object).
    fn delete_font(&mut self, font: Hfont) {
        if font == self.cur_font {
            // SAFETY: GetStockObject returns a shared handle that is never deleted.
            let stock = unsafe { gdi::GetStockObject(gdi::SYSTEM_FIXED_FONT) };
            self.select_font(stock);
        }
        // SAFETY: `font` was created by us and is not selected into any DC.
        unsafe { gdi::DeleteObject(font) };
    }

    fn free_fonts(&mut self) {
        self.free_ui_fonts();
        // The fallback fonts may be selected here; hand them back before they are deleted.
        // SAFETY: a stock object is shared and never deleted.
        let stock = unsafe { gdi::GetStockObject(gdi::SYSTEM_FIXED_FONT) };
        self.select_font(stock);
        self.fb.release();
        let fonts = std::mem::replace(&mut self.fonts, [null_mut(); 4]);
        for (i, &f) in fonts.iter().enumerate() {
            // Bold/italic fall back to the regular handle when creation fails: delete once.
            if !f.is_null() && (i == 0 || f != fonts[0]) {
                self.delete_font(f);
            }
        }
    }

    /// Font for the given weight and slant; bold/italic variants are created on first use.
    fn font(&mut self, bold: bool, italic: bool) -> Hfont {
        let i = bold as usize | (italic as usize) << 1;
        if self.fonts[i].is_null() {
            let family = self.plan.families[0].clone();
            self.fonts[i] = self.create_font(&family, bold, italic);
            if self.fonts[i].is_null() {
                self.fonts[i] = self.fonts[0];
            }
        }
        self.fonts[i]
    }

    // ----- surface -----

    fn free_surface(&mut self) {
        if self.bitmap.is_null() {
            return;
        }
        // SAFETY: restores the DC's original bitmap, then deletes ours (no longer selected).
        unsafe {
            gdi::SelectObject(self.dc, self.orig_bitmap);
            gdi::DeleteObject(self.bitmap);
        }
        self.bitmap = null_mut();
        self.bits = null_mut();
    }

    /// Recreates the back buffer for a client area of `width` x `height` and clears it to the
    /// background color. Everything must be redrawn afterwards.
    pub fn resize(&mut self, width: i32, height: i32) {
        let (width, height) = (width.max(1), height.max(1));
        self.free_surface();
        // SAFETY: a null window gives the screen DC, released right after use.
        let screen = unsafe { user32::GetDC(null_mut()) };
        let mut bits: *mut c_void = null_mut();
        let bitmap = match self.surface_kind {
            // SAFETY: `screen` is a live DC.
            Surface::Window => unsafe { gdi::CreateCompatibleBitmap(screen, width, height) },
            Surface::Dib => {
                let info = gdi::BitmapInfo {
                    header: gdi::BitmapInfoHeader {
                        size: size_of::<gdi::BitmapInfoHeader>() as u32,
                        width,
                        height: -height, // top-down
                        planes: 1,
                        bit_count: 32,
                        compression: gdi::BI_RGB,
                        ..Default::default()
                    },
                    colors: [0],
                };
                // SAFETY: `info` describes a 32-bit top-down DIB; `bits` receives the pixel
                // pointer, which stays valid until the bitmap is deleted.
                unsafe {
                    gdi::CreateDIBSection(
                        screen,
                        &info,
                        gdi::DIB_RGB_COLORS,
                        &mut bits,
                        null_mut(),
                        0,
                    )
                }
            }
        };
        // SAFETY: matches the GetDC above.
        unsafe { user32::ReleaseDC(null_mut(), screen) };
        self.bitmap = bitmap;
        self.bits = bits.cast();
        self.width = width;
        self.height = height;
        // SAFETY: `dc` is live; `bitmap` is a fresh bitmap (or null on failure, which makes
        // SelectObject fail harmlessly).
        let old = unsafe { gdi::SelectObject(self.dc, bitmap) };
        if self.orig_bitmap.is_null() {
            self.orig_bitmap = old;
        }
        self.fill(
            &Rect {
                left: 0,
                top: 0,
                right: width,
                bottom: height,
            },
            self.theme.bg,
        );
        self.relayout();
    }

    /// Copies `rect` (client coordinates) of the back buffer to `dest`.
    // `dest` is only passed to GDI, which validates it: a bad handle makes BitBlt fail.
    #[allow(clippy::not_unsafe_ptr_arg_deref)]
    pub fn blit(&self, dest: Hdc, rect: &Rect) {
        let r = Rect {
            left: rect.left.max(0),
            top: rect.top.max(0),
            right: rect.right.min(self.width),
            bottom: rect.bottom.min(self.height),
        };
        if r.width() <= 0 || r.height() <= 0 {
            return;
        }
        // SAFETY: `dest` is a live DC from BeginPaint and `dc` the back buffer's memory DC;
        // the rectangle lies inside the bitmap.
        unsafe {
            gdi::BitBlt(
                dest,
                r.left,
                r.top,
                r.width(),
                r.height(),
                self.dc,
                r.left,
                r.top,
                gdi::SRCCOPY,
            )
        };
    }

    /// The back buffer as top-down BGRA bytes (DIB surfaces only).
    pub fn pixels(&self) -> Option<&[u8]> {
        if self.bits.is_null() {
            return None;
        }
        // SAFETY: flushing makes GDI finish drawing into the section.
        unsafe { gdi::GdiFlush() };
        // SAFETY: `bits` points to the DIB section's `width * height * 4` bytes, alive as long
        // as `bitmap`, which `self` owns; nothing writes to it during the borrow (`&self`).
        Some(unsafe {
            std::slice::from_raw_parts(self.bits, self.width as usize * self.height as usize * 4)
        })
    }

    // ----- drawing primitives -----

    fn set_colors(&mut self, fg: Colorref, bg: Colorref) {
        if self.cur_fg != Some(fg) {
            // SAFETY: live DC.
            unsafe { gdi::SetTextColor(self.dc, fg) };
            self.cur_fg = Some(fg);
        }
        if self.cur_bg != Some(bg) {
            // SAFETY: live DC.
            unsafe { gdi::SetBkColor(self.dc, bg) };
            self.cur_bg = Some(bg);
        }
    }

    /// Fills `rect` with `color` (the empty opaque `ExtTextOutW` idiom).
    fn fill(&mut self, rect: &Rect, color: Colorref) {
        let fg = self.cur_fg.unwrap_or(color);
        self.set_colors(fg, color);
        // SAFETY: live DC; no text is read (count 0) and `rect` is a live RECT.
        unsafe { gdi::ExtTextOutW(self.dc, 0, 0, gdi::ETO_OPAQUE, rect, null(), 0, null()) };
    }

    fn fill_xywh(&mut self, x: i32, y: i32, w: i32, h: i32, color: Colorref) {
        let rect = Rect {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        self.fill(&rect, color);
    }

    // ----- grid drawing -----

    /// Redraws the listed rows into the back buffer, with the cursor if it lies in one of them
    /// and the selection highlight.
    pub fn draw_rows(
        &mut self,
        grid: &Grid,
        rows: impl IntoIterator<Item = usize>,
        cursor: Option<CursorView>,
        sel: &Selection,
    ) {
        self.draw_rows_marked(grid, rows, cursor, sel, &[]);
    }

    /// [`Renderer::draw_rows`] with the search highlights: `marks[row]` are the spans of
    /// viewport row `row` (a shorter slice means no highlight on the rows past its end).
    pub fn draw_rows_marked(
        &mut self,
        grid: &Grid,
        rows: impl IntoIterator<Item = usize>,
        cursor: Option<CursorView>,
        sel: &Selection,
        marks: &[Vec<Span>],
    ) {
        self.set_reverse(grid.modes.reverse_video);
        self.images_prune(grid);
        for row in rows {
            if row < grid.rows() {
                let spans = marks.get(row).map_or(&[][..], |v| &v[..]);
                self.under_row = self.images_under(grid, row);
                self.draw_row(grid, row, cursor.filter(|c| c.row == row), (sel, spans));
                self.under_row = false;
                self.images_over(grid, row);
            }
        }
    }

    /// Redraws every row, nothing selected.
    pub fn draw_all(&mut self, grid: &Grid, cursor: Option<CursorView>) {
        self.draw_rows(grid, 0..grid.rows(), cursor, &Selection::new());
    }

    /// Draws viewport row `row`: the live screen, or scrollback when the view is scrolled back.
    fn draw_row(
        &mut self,
        grid: &Grid,
        row: usize,
        cursor: Option<CursorView>,
        (sel, spans): (&Selection, &[Span]),
    ) {
        // `view_row` borrows the buffer together with the grid; taking it out of `self` lets
        // the drawing helpers keep `&mut self`.
        let mut buf = std::mem::take(&mut self.line_buf);
        let (cells, _wrapped) = grid.view_row(row, &mut buf);
        let picked = row_selection(grid, sel, row).map(|range| snap_to_wide(cells, range));
        let selected = |c: usize| picked.is_some_and(|(lo, hi)| (lo..=hi).contains(&c));
        // 0 = none, 1 = a match, 2 = the current match.
        let marked = |c: usize| {
            spans.iter().fold(0u8, |m, &(lo, hi, cur)| {
                if (lo..=hi).contains(&c) {
                    m.max(1 + cur as u8)
                } else {
                    m
                }
            })
        };
        let mut col = 0;
        while col < cells.len() {
            let style = cells[col].style;
            let (highlight, mark) = (selected(col), marked(col));
            let mut end = col + 1;
            while end < cells.len()
                && cells[end].style == style
                && selected(end) == highlight
                && marked(end) == mark
            {
                end += 1;
            }
            self.draw_run(grid, row, &cells[col..end], col, (style, highlight, mark));
            col = end;
        }
        if let Some(c) = cursor {
            self.draw_cursor(grid, c);
        }
        self.line_buf = buf;
    }

    /// Pixel position (client coordinates) of the top-left corner of column `col` in `row`.
    pub fn origin(&self, row: usize, col: usize) -> (i32, i32) {
        (
            self.origin.0 + col as i32 * self.cell_w,
            self.origin.1 + row as i32 * self.cell_h,
        )
    }

    /// Fills `self.text` / `self.dx` with the characters of `cells` and their advances.
    /// Returns whether anything other than spaces is there to draw.
    fn layout_text(&mut self, grid: &Grid, cells: &[Cell], hidden: bool) -> bool {
        self.text.clear();
        self.dx.clear();
        self.builtin.clear();
        self.fb_cells.clear();
        self.fb_text.clear();
        let mut visible = false;
        for (i, &cell) in cells.iter().enumerate() {
            if cell.is_spacer() {
                continue;
            }
            let advance = if cell.is_wide() { 2 } else { 1 } * self.cell_w;
            self.scratch.clear();
            grid.push_cell_text(cell, &mut self.scratch);
            if hidden || self.scratch.is_empty() {
                self.text.push(b' ' as u16);
                self.dx.push(advance);
                continue;
            }
            if let Some(ch) = self.builtin_char(cell) {
                // Drawn by `paint_builtin` over the background the space leaves.
                self.builtin.push((i as i32, ch));
                self.text.push(b' ' as u16);
                self.dx.push(advance);
                continue;
            }
            if self.fallback_cell(i as i32, cell.is_wide()) {
                // Drawn by `paint_fallback`; the run leaves the background.
                self.text.push(b' ' as u16);
                self.dx.push(advance);
                continue;
            }
            visible |= self.scratch.chars().any(|c| c != ' ');
            // GDI takes dx[i] as the distance from the origin of unit i to the next one, so the
            // whole cell advance goes on the last character: combining marks then overlap their
            // base. A surrogate pair is one character and its second unit gets 0.
            let last = self.scratch.chars().count() - 1;
            for (i, ch) in self.scratch.chars().enumerate() {
                let mut units = [0u16; 2];
                let units = ch.encode_utf16(&mut units);
                self.text.extend_from_slice(units);
                self.dx.push(if i == last { advance } else { 0 });
                self.dx.extend(std::iter::repeat_n(0, units.len() - 1));
            }
        }
        visible
    }

    /// Decides whether the cell whose text is in `scratch` is drawn with a fallback font and
    /// records it. True also for blank characters the font may not know (ideographic space).
    fn fallback_cell(&mut self, col: i32, wide: bool) -> bool {
        let Some(base) = self.scratch.chars().next() else {
            return false;
        };
        if (base as u32) < fonts::FIRST_CHECKED {
            return false;
        }
        if base.is_whitespace() {
            return true;
        }
        let Choice::Face(face) = self.fb.choose(base) else {
            return false;
        };
        let start = self.fb_text.len();
        for c in self.scratch.chars() {
            fonts::push_drawable(&mut self.fb_text, c);
        }
        let end = self.fb_text.len();
        if end > start {
            self.fb_cells.push(FbCell {
                col,
                cells: 1 + wide as i32,
                face,
                units: (start as u32, end as u32),
            });
        }
        true
    }

    /// Draws the cells `layout_text` sent to fallback fonts, for a run whose first cell has its
    /// top-left corner at `(x, y)`. Consecutive cells that end up in the same font batch into
    /// one `ExtTextOutW`: each glyph gets its own origin (its advance is adjusted so the
    /// glyph sits centred in its cell) and the rectangle clips whatever still sticks out.
    fn paint_fallback(&mut self, x: i32, y: i32, (fg, bg): (Colorref, Colorref), style: u8) {
        if self.fb_cells.is_empty() {
            return;
        }
        let cells = std::mem::take(&mut self.fb_cells);
        let units = std::mem::take(&mut self.fb_text);
        let (mut text, mut dx) = std::mem::take(&mut self.fb_run);
        let (cw, ch) = (self.cell_w, self.cell_h);
        let mut i = 0;
        while i < cells.len() {
            text.clear();
            dx.clear();
            let first = cells[i];
            let mut batch: Option<(fonts::Placed, i32)> = None;
            let mut end_col = first.col;
            let mut prev_offset = 0;
            let mut j = i;
            while j < cells.len() {
                let cell = cells[j];
                let glyph = &units[cell.units.0 as usize..cell.units.1 as usize];
                let Some(p) = self.fb.place(cell.face, style, glyph, cell.cells * cw) else {
                    break;
                };
                match batch {
                    None => batch = Some((p, first.col * cw + p.offset)),
                    Some((b, _)) => {
                        if cell.col != end_col || p.font != b.font || p.dy != b.dy {
                            break;
                        }
                        // The previous glyph's advance reaches this glyph's origin.
                        if let Some(last) = dx.last_mut() {
                            *last += p.offset - prev_offset;
                        }
                    }
                }
                text.extend_from_slice(glyph);
                dx.extend(std::iter::repeat_n(0, glyph.len() - 1));
                dx.push(cell.cells * cw);
                prev_offset = p.offset;
                end_col = cell.col + cell.cells;
                j += 1;
            }
            let Some((p, origin_x)) = batch else {
                i += 1;
                continue;
            };
            let rect = Rect {
                left: x + first.col * cw,
                top: y,
                right: x + end_col * cw,
                bottom: y + ch,
            };
            self.select_font(p.font);
            self.set_colors(fg, bg);
            let clear = self.keeps_below(bg);
            let flags = self.run_flags(clear) | gdi::ETO_CLIPPED;
            // SAFETY: live DC; `text` and `dx` have the same length and outlive the call.
            unsafe {
                gdi::ExtTextOutW(
                    self.dc,
                    x + origin_x,
                    y + p.dy,
                    flags,
                    &rect,
                    text.as_ptr(),
                    text.len() as u32,
                    dx.as_ptr(),
                )
            };
            self.end_run(clear);
            i = j;
        }
        self.fb_run = (text, dx);
        self.fb_cells = cells;
        self.fb_text = units;
    }

    /// The character of `cell` when it is drawn with built-in shapes (a single narrow code point).
    fn builtin_char(&self, cell: Cell) -> Option<char> {
        let mut chars = self.scratch.chars();
        let ch = chars.next()?;
        let single = chars.next().is_none();
        (self.builtin_glyphs && single && !cell.is_wide() && crate::core::glyphs::builtin(ch))
            .then_some(ch)
    }

    /// Draws the built-in glyphs collected by `layout_text` for a run whose first cell has its
    /// top-left corner at `(x, y)`.
    fn paint_builtin(&mut self, x: i32, y: i32, fg: Colorref, bg: Colorref) {
        if self.builtin.is_empty() {
            return;
        }
        let cells = std::mem::take(&mut self.builtin);
        let mut cache = std::mem::take(&mut self.glyph_cache);
        let (cw, chh) = (self.cell_w, self.cell_h);
        for &(col, ch) in &cells {
            let (rects, alpha) = cache.get(ch, cw, chh, self.thick);
            let color = glyphs_gdi::blend(bg, fg, *alpha);
            for r in rects {
                let (gx, gy) = (x + col * cw + r.x0, y + r.y0);
                self.fill_xywh(gx, gy, r.x1 - r.x0, r.y1 - r.y0, color);
            }
        }
        self.glyph_cache = cache;
        self.builtin = cells;
    }

    /// Draws `cells`, a run of one style (selected or not) that starts at column `start` of
    /// viewport row `row`.
    fn draw_run(
        &mut self,
        grid: &Grid,
        row: usize,
        cells: &[Cell],
        start: usize,
        (style_id, highlight, mark): (u32, bool, u8),
    ) {
        let style = *grid.style(style_id);
        let (mut fg, mut bg) = self.theme.resolve(&style, self.reverse);
        let accent = rgb(
            self.palette.accent.r,
            self.palette.accent.g,
            self.palette.accent.b,
        );
        if mark == 2 {
            // The current search match: solid accent with the more readable of the two
            // terminal colours on it.
            bg = accent;
            fg = if contrast(self.theme.bg, accent) >= contrast(self.theme.fg, accent) {
                self.theme.bg
            } else {
                self.theme.fg
            };
        } else if highlight || mark == 1 {
            // Selected cells get the selection background (leaning to the accent where a match
            // is under it); a plain match tints the cell's own background. Text that would be
            // hard to read on it falls back to the default foreground.
            bg = match (highlight, mark) {
                (true, 1) => glyphs_gdi::blend(self.theme.selection, accent, MATCH_IN_SELECTION),
                (true, _) => self.theme.selection,
                _ => glyphs_gdi::blend(bg, accent, MATCH_TINT),
            };
            if contrast(fg, bg) < MIN_SELECTION_CONTRAST {
                fg = self.theme.fg;
            }
        }
        let (x, y) = self.origin(row, start);
        let rect = Rect {
            left: x,
            top: y,
            right: x + cells.len() as i32 * self.cell_w,
            bottom: y + self.cell_h,
        };
        let hidden = style.has(attr::HIDDEN);
        let visible = self.layout_text(grid, cells, hidden);
        // On a row with images under the text, the plain background is already painted and
        // must not cover them.
        let clear = self.keeps_below(bg);
        if !visible {
            if !clear {
                self.fill(&rect, bg);
            }
        } else {
            let font = self.font(style.has(attr::BOLD), style.has(attr::ITALIC));
            self.select_font(font);
            self.set_colors(fg, bg);
            let flags = self.run_flags(clear);
            // SAFETY: live DC; `text` and `dx` hold the same number of entries, and both stay
            // untouched during the call.
            unsafe {
                gdi::ExtTextOutW(
                    self.dc,
                    x,
                    y,
                    flags,
                    &rect,
                    self.text.as_ptr(),
                    self.text.len() as u32,
                    self.dx.as_ptr(),
                )
            };
            self.end_run(clear);
        }
        self.paint_builtin(x, y, fg, bg);
        self.paint_fallback(x, y, (fg, bg), style_bits(&style));
        self.draw_decorations(&style, fg, &rect);
    }

    fn draw_decorations(&mut self, style: &Style, fg: Colorref, rect: &Rect) {
        let t = self.thick;
        let (x, w) = (rect.left, rect.width());
        let ul_color = match style.ul_color {
            Color::Default => fg,
            c => self.theme.color(c, fg),
        };
        let base = rect.bottom - 2 * t;
        match style.underline {
            Underline::None => {}
            Underline::Single => self.fill_xywh(x, base, w, t, ul_color),
            Underline::Double => {
                self.fill_xywh(x, base, w, t, ul_color);
                self.fill_xywh(x, base - 2 * t, w, t, ul_color);
            }
            Underline::Dotted => self.dashes(x, base, w, t, 2 * t, ul_color),
            Underline::Dashed => self.dashes(x, base, w, t, 6 * t, ul_color),
            Underline::Curly => self.curly(x, base - t, w, ul_color),
        }
        if style.has(attr::STRIKE) {
            self.fill_xywh(x, rect.top + self.cell_h * 11 / 20, w, t, fg);
        }
        if style.has(attr::OVERLINE) {
            self.fill_xywh(x, rect.top, w, t, fg);
        }
    }

    /// Alternating on/off segments of `seg` pixels.
    fn dashes(&mut self, x: i32, y: i32, w: i32, t: i32, seg: i32, color: Colorref) {
        let mut off = 0;
        while off < w {
            self.fill_xywh(x + off, y, seg.min(w - off), t, color);
            off += 2 * seg;
        }
    }

    /// A zig-zag approximation of a curly underline: four steps per cell.
    fn curly(&mut self, x: i32, y: i32, w: i32, color: Colorref) {
        let step = (self.cell_w / 4).max(1);
        let t = self.thick;
        let mut off = 0;
        let mut up = false;
        while off < w {
            let dy = if up { -t } else { t };
            self.fill_xywh(x + off, y + dy, step.min(w - off), t, color);
            off += step;
            up = !up;
        }
    }

    fn draw_cursor(&mut self, grid: &Grid, c: CursorView) {
        if c.row >= grid.rows() || c.col >= grid.cols() {
            return;
        }
        let mut col = c.col;
        let mut cell = grid.cell(c.row, col);
        if cell.is_spacer() && col > 0 {
            col -= 1;
            cell = grid.cell(c.row, col);
        }
        let cells = if cell.is_wide() { 2 } else { 1 };
        let (x, y) = self.origin(c.row, col);
        let (w, h) = (cells * self.cell_w, self.cell_h);
        let color = self.theme.cursor;
        let t = self.thick;
        if !c.focused {
            // Hollow block.
            self.fill_xywh(x, y, w, t, color);
            self.fill_xywh(x, y + h - t, w, t, color);
            self.fill_xywh(x, y, t, h, color);
            self.fill_xywh(x + w - t, y, t, h, color);
            return;
        }
        match c.shape {
            CursorShape::Block => self.draw_block_cursor(grid, cell, (x, y, w, h)),
            CursorShape::Bar => self.fill_xywh(x, y, (2 * t).min(w), h, color),
            CursorShape::Underline => self.fill_xywh(x, y + h - 2 * t, w, 2 * t, color),
        }
    }

    /// Filled block: the cell's glyph is redrawn in the cell's background color on the cursor.
    fn draw_block_cursor(&mut self, grid: &Grid, cell: Cell, (x, y, w, h): (i32, i32, i32, i32)) {
        let style = *grid.style(cell.style);
        let (_, cell_bg) = self.theme.resolve(&style, self.reverse);
        let color = self.theme.cursor;
        let text_color = if cell_bg == color {
            self.theme.bg
        } else {
            cell_bg
        };
        let rect = Rect {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let visible = self.layout_text(grid, &[cell], style.has(attr::HIDDEN));
        if !visible {
            self.fill(&rect, color);
            self.paint_builtin(x, y, text_color, color);
            self.paint_fallback(x, y, (text_color, color), style_bits(&style));
            return;
        }
        let font = self.font(style.has(attr::BOLD), style.has(attr::ITALIC));
        self.select_font(font);
        self.set_colors(text_color, color);
        // SAFETY: as in `draw_run`.
        unsafe {
            gdi::ExtTextOutW(
                self.dc,
                x,
                y,
                gdi::ETO_OPAQUE,
                &rect,
                self.text.as_ptr(),
                self.text.len() as u32,
                self.dx.as_ptr(),
            )
        };
        self.paint_builtin(x, y, text_color, color);
        self.paint_fallback(x, y, (text_color, color), style_bits(&style));
    }
}

/// Font style of `style` as the fallback fonts take it: bit 0 bold, bit 1 italic.
fn style_bits(style: &Style) -> u8 {
    style.has(attr::BOLD) as u8 | (style.has(attr::ITALIC) as u8) << 1
}

impl Drop for Renderer {
    fn drop(&mut self) {
        self.free_surface();
        self.free_fonts();
        // SAFETY: `dc` was created by us and nothing of ours is selected into it anymore.
        unsafe { gdi::DeleteDC(self.dc) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::vt::Terminal;

    fn theme() -> Theme {
        Theme::from_colors(&Config::default().colors)
    }

    #[test]
    fn palette_has_cube_and_grays() {
        let t = theme();
        assert_eq!(t.palette[16], rgb(0, 0, 0));
        assert_eq!(t.palette[21], rgb(0, 0, 255));
        assert_eq!(t.palette[196], rgb(255, 0, 0));
        assert_eq!(t.palette[231], rgb(255, 255, 255));
        assert_eq!(t.palette[232], rgb(8, 8, 8));
        assert_eq!(t.palette[255], rgb(238, 238, 238));
        // Rusty Dark red from the config.
        assert_eq!(t.palette[1], rgb(0xE5, 0x64, 0x6E));
    }

    #[test]
    fn resolve_applies_inverse_dim_hidden_and_reverse() {
        let t = theme();
        let plain = Style::default();
        assert_eq!(t.resolve(&plain, false), (t.fg, t.bg));
        assert_eq!(t.resolve(&plain, true), (t.bg, t.fg));
        let mut inv = Style::default();
        inv.set(attr::INVERSE, true);
        assert_eq!(t.resolve(&inv, false), (t.bg, t.fg));
        let mut hidden = Style::default();
        hidden.set(attr::HIDDEN, true);
        assert_eq!(t.resolve(&hidden, false), (t.bg, t.bg));
        let mut dim = Style::default();
        dim.set(attr::DIM, true);
        let (fg, bg) = t.resolve(&dim, false);
        assert_eq!(bg, t.bg);
        assert_eq!(fg & 0xFF, (2 * (t.fg & 0xFF) + (t.bg & 0xFF)) / 3);
        let rgb_style = Style {
            fg: Color::Rgb(1, 2, 3),
            bg: Color::Indexed(4),
            ..Style::default()
        };
        assert_eq!(t.resolve(&rgb_style, false), (rgb(1, 2, 3), t.palette[4]));
    }

    #[test]
    fn bmp_header_and_padding() {
        // 3 x 2 image: rows are 9 bytes of pixels padded to 12.
        let px: Vec<u8> = (0..3 * 2 * 4).map(|i| i as u8).collect();
        let bmp = encode_bmp24(3, 2, &px);
        assert_eq!(&bmp[..2], b"BM");
        assert_eq!(bmp.len(), 54 + 12 * 2);
        assert_eq!(
            u32::from_le_bytes(bmp[2..6].try_into().unwrap()),
            bmp.len() as u32
        );
        assert_eq!(i32::from_le_bytes(bmp[18..22].try_into().unwrap()), 3);
        assert_eq!(i32::from_le_bytes(bmp[22..26].try_into().unwrap()), 2);
        assert_eq!(u16::from_le_bytes(bmp[28..30].try_into().unwrap()), 24);
        // Bottom-up: the first stored row is the last source row (pixels 12.. as BGR).
        assert_eq!(&bmp[54..57], &[12, 13, 14]);
        assert_eq!(&bmp[63..66], &[0, 0, 0]);
    }

    #[test]
    fn draws_text_and_cursor_into_a_dib() {
        let cfg = Config::default();
        let mut r = Renderer::new(&cfg, 96, Surface::Dib);
        let (cols, rows) = (20, 4);
        let (w, h) = r.client_size_for(cols, rows);
        r.resize(w, h);
        let mut term = Terminal::new(cols, rows);
        term.feed(b"\x1b[1;32mhello\x1b[0m \xe4\xb8\xad\xe6\x96\x87");
        let cursor = CursorView {
            row: 0,
            col: 9,
            shape: CursorShape::Block,
            focused: true,
        };
        r.draw_all(&term.grid, Some(cursor));
        let px = r.pixels().expect("dib pixels");
        assert_eq!(px.len(), (w * h * 4) as usize);
        let bg = cfg_bg();
        let at = |x: i32, y: i32| {
            let i = ((y * w + x) * 4) as usize;
            rgb(px[i + 2], px[i + 1], px[i])
        };
        // Bottom-right corner is untouched background; the text row has other colors.
        assert_eq!(at(w - 1, h - 1), bg);
        let (cw, ch) = r.cell_size();
        let (x0, y0) = r.origin(0, 0);
        let text_pixels = (0..cw * 5)
            .flat_map(|dx| (0..ch).map(move |dy| (dx, dy)))
            .filter(|&(dx, dy)| at(x0 + dx, y0 + dy) != bg)
            .count();
        assert!(text_pixels > 20, "only {text_pixels} non-background pixels");
        // The filled cursor cell shows the cursor color somewhere.
        let (cx, cy) = r.origin(0, 9);
        assert_eq!(at(cx, cy), cfg_cursor());
    }

    /// Renders a 20x4 terminal fed with `text` (cursor hidden) and returns its pixels.
    fn render_text(text: &[u8], scroll_back: usize) -> Vec<u8> {
        let mut r = Renderer::new(&Config::default(), 96, Surface::Dib);
        let (w, h) = r.client_size_for(20, 4);
        r.resize(w, h);
        let mut term = Terminal::new(20, 4);
        term.feed(text);
        term.grid.scroll_display(scroll_back as isize);
        assert_eq!(term.grid.display_offset(), scroll_back);
        r.draw_all(&term.grid, None);
        r.pixels().expect("dib pixels").to_vec()
    }

    #[test]
    fn scrolled_back_view_draws_the_scrollback() {
        // Six lines on four rows: A and B are in the scrollback.
        let six = b"AAAA\r\nBBBB\r\nCCCC\r\nDDDD\r\nEEEE\r\nFFFF";
        let live = render_text(six, 0);
        let back = render_text(six, 2);
        // Two lines back the screen shows A, B, C, D, exactly what a fresh four-line screen shows.
        assert_eq!(back, render_text(b"AAAA\r\nBBBB\r\nCCCC\r\nDDDD", 0));
        assert_ne!(back, live);
    }

    fn cfg_bg() -> Colorref {
        let c = Config::default().colors.background;
        rgb(c.r, c.g, c.b)
    }

    fn cfg_cursor() -> Colorref {
        let c = Config::default().colors.cursor;
        rgb(c.r, c.g, c.b)
    }

    use crate::core::search::Pos;
    use crate::core::selection::SelectionMode;

    fn select(grid: &Grid, row: usize, from: usize, to: usize) -> Selection {
        let top = grid.screen_top_abs() - grid.display_offset() as u64;
        let mut sel = Selection::new();
        let line = top + row as u64;
        sel.start(grid, Pos { line, col: from }, SelectionMode::Simple);
        sel.update(grid, Pos { line, col: to });
        sel
    }

    #[test]
    fn selected_cells_get_the_selection_background() {
        let cfg = Config::default();
        let mut r = Renderer::new(&cfg, 96, Surface::Dib);
        let (w, h) = r.client_size_for(20, 4);
        r.resize(w, h);
        let mut term = Terminal::new(20, 4);
        term.feed(b"hello world\r\nsecond row");
        let sel = select(&term.grid, 0, 2, 6);
        r.draw_rows(&term.grid, 0..4, None, &sel);
        let (cw, ch) = r.cell_size();
        let px = r.pixels().expect("dib pixels").to_vec();
        // Bottom-left pixel of a cell: no glyph reaches it, so it shows the cell background.
        let bg_at = |row: usize, col: usize| {
            let (x, y) = r.origin(row, col);
            let i = (((y + ch - 1) * w + x) * 4) as usize;
            rgb(px[i + 2], px[i + 1], px[i])
        };
        let picked = rgb(0x5F, 0x38, 0x28);
        let plain = cfg_bg();
        assert!(cw > 1);
        assert_eq!(bg_at(0, 1), plain);
        for col in 2..=6 {
            assert_eq!(bg_at(0, col), picked, "column {col}");
        }
        assert_eq!(bg_at(0, 7), plain);
        assert_eq!(bg_at(1, 2), plain);
    }

    #[test]
    fn contrast_follows_wcag() {
        assert!((contrast(rgb(0, 0, 0), rgb(255, 255, 255)) - 21.0).abs() < 0.01);
        assert!((contrast(rgb(9, 9, 9), rgb(9, 9, 9)) - 1.0).abs() < 1e-6);
        // Campbell red on the default selection color is too dim; the default text is not.
        let selection = rgb(0x26, 0x4F, 0x78);
        assert!(contrast(rgb(0xC5, 0x0F, 0x1F), selection) < MIN_SELECTION_CONTRAST);
        assert!(contrast(rgb(0xCC, 0xCC, 0xCC), selection) >= MIN_SELECTION_CONTRAST);
        assert!(contrast(rgb(0xF2, 0xF2, 0xF2), selection) >= MIN_SELECTION_CONTRAST);
    }

    #[test]
    fn a_click_without_a_drag_highlights_nothing() {
        let mut term = Terminal::new(20, 2);
        term.feed(b"abc");
        let top = term.grid.screen_top_abs();
        let mut sel = Selection::new();
        sel.start(&term.grid, Pos { line: top, col: 1 }, SelectionMode::Simple);
        assert_eq!(row_selection(&term.grid, &sel, 0), None);
        sel.update(&term.grid, Pos { line: top, col: 2 });
        assert_eq!(row_selection(&term.grid, &sel, 0), Some((1, 2)));
        sel.clear();
        assert_eq!(row_selection(&term.grid, &sel, 0), None);
    }

    #[test]
    fn a_wide_character_is_never_cut_by_the_highlight() {
        let mut term = Terminal::new(4, 1);
        term.feed("a\u{4e2d}".as_bytes());
        let mut buf = LineBuf::new();
        let (row, _) = term.grid.view_row(0, &mut buf);
        // Columns: a, lead of the wide character, its spacer.
        assert_eq!(snap_to_wide(row, (2, 2)), (1, 2));
        assert_eq!(snap_to_wide(row, (1, 1)), (1, 2));
        assert_eq!(snap_to_wide(row, (0, 0)), (0, 0));
    }

    #[test]
    fn selection_rows_follow_the_viewport() {
        let mut term = Terminal::new(10, 3);
        term.feed(b"A1\r\nB2\r\nC3\r\nD4\r\nE5");
        // On the live screen D4 is viewport row 1.
        let sel = select(&term.grid, 1, 0, 1);
        assert_eq!(row_selection(&term.grid, &sel, 0), None);
        assert_eq!(row_selection(&term.grid, &sel, 1), Some((0, 1)));
        assert_eq!(row_selection(&term.grid, &sel, 2), None);
        // Scrolled back one line it is row 2; the selection stays with the text.
        term.grid.scroll_display(1);
        assert_eq!(row_selection(&term.grid, &sel, 1), None);
        assert_eq!(row_selection(&term.grid, &sel, 2), Some((0, 1)));
    }
}

#[cfg(test)]
mod mark_tests {
    use super::*;
    use crate::core::search::Pos;
    use crate::core::selection::SelectionMode;
    use crate::core::vt::Terminal;

    fn cfg_bg() -> Colorref {
        let c = Config::default().colors.background;
        rgb(c.r, c.g, c.b)
    }

    /// Background of each cell column of `row` after drawing `marks`, from the bottom-left
    /// pixel of the cell (no glyph reaches it).
    fn backgrounds(sel: &Selection, marks: &[Vec<Span>], cols: usize) -> Vec<Colorref> {
        let mut r = Renderer::new(&Config::default(), 96, Surface::Dib);
        let (w, h) = r.client_size_for(20, 3);
        r.resize(w, h);
        let mut term = Terminal::new(20, 3);
        term.feed(b"hello world\r\nsecond row");
        r.draw_rows_marked(&term.grid, 0..3, None, sel, marks);
        let (_, ch) = r.cell_size();
        let px = r.pixels().expect("dib pixels").to_vec();
        (0..cols)
            .map(|col| {
                let (x, y) = r.origin(0, col);
                let i = (((y + ch - 1) * w + x) * 4) as usize;
                rgb(px[i + 2], px[i + 1], px[i])
            })
            .collect()
    }

    #[test]
    fn matches_are_tinted_and_the_current_one_is_solid_accent() {
        let marks = vec![vec![(1, 2, false), (6, 8, true)], vec![]];
        let bg = backgrounds(&Selection::new(), &marks, 10);
        let plain = cfg_bg();
        let accent = rgb(0xE8, 0x74, 0x3B);
        let tint = glyphs_gdi::blend(plain, accent, MATCH_TINT);
        assert_eq!(bg[0], plain);
        assert_eq!((bg[1], bg[2]), (tint, tint));
        assert_eq!(bg[3], plain);
        assert_eq!((bg[6], bg[7], bg[8]), (accent, accent, accent));
        assert_eq!(bg[9], plain);
        // The tint is a visible but gentle step away from the background.
        assert!(contrast(tint, plain) > 1.15 && contrast(tint, plain) < 2.0);
    }

    #[test]
    fn the_current_match_keeps_its_text_readable() {
        let accent = rgb(0xE8, 0x74, 0x3B);
        let t = Theme::from_colors(&Config::default().colors);
        let fg = if contrast(t.bg, accent) >= contrast(t.fg, accent) {
            t.bg
        } else {
            t.fg
        };
        assert!(contrast(fg, accent) >= 4.5, "{}", contrast(fg, accent));
    }

    #[test]
    fn a_selection_and_a_match_coexist_and_the_current_match_wins() {
        let mut term = Terminal::new(20, 3);
        term.feed(b"hello world");
        let top = term.grid.screen_top_abs();
        let mut sel = Selection::new();
        sel.start(&term.grid, Pos { line: top, col: 2 }, SelectionMode::Simple);
        sel.update(&term.grid, Pos { line: top, col: 6 });
        // A match over columns 4..=8: partly under the selection; the current one over 5..=6.
        let marks = vec![vec![(4, 8, false)], vec![]];
        let bg = backgrounds(&sel, &marks, 10);
        let picked = rgb(0x5F, 0x38, 0x28);
        let accent = rgb(0xE8, 0x74, 0x3B);
        assert_eq!((bg[2], bg[3]), (picked, picked));
        let both = glyphs_gdi::blend(picked, accent, MATCH_IN_SELECTION);
        assert_eq!((bg[4], bg[5], bg[6]), (both, both, both));
        assert_ne!(both, picked);
        // Beyond the selection the plain tint shows.
        let tint = glyphs_gdi::blend(cfg_bg(), accent, MATCH_TINT);
        assert_eq!((bg[7], bg[8]), (tint, tint));
        let current = vec![vec![(5, 6, true)], vec![]];
        let bg = backgrounds(&sel, &current, 10);
        assert_eq!((bg[5], bg[6]), (accent, accent));
        assert_eq!(bg[4], picked);
    }

    #[test]
    fn a_wide_character_under_a_match_is_tinted_whole() {
        let mut r = Renderer::new(&Config::default(), 96, Surface::Dib);
        let (w, h) = r.client_size_for(10, 2);
        r.resize(w, h);
        let mut term = Terminal::new(10, 2);
        term.feed("a\u{4e2d}b".as_bytes());
        // A match for the wide character covers its lead cell and the spacer.
        r.draw_rows_marked(
            &term.grid,
            0..2,
            None,
            &Selection::new(),
            &[vec![(1, 2, true)]],
        );
        let (cw, ch) = r.cell_size();
        let px = r.pixels().expect("dib pixels").to_vec();
        let at = |col: usize| {
            let (x, y) = r.origin(0, col);
            let i = (((y + ch - 1) * w + x + cw - 1) * 4) as usize;
            rgb(px[i + 2], px[i + 1], px[i])
        };
        let accent = rgb(0xE8, 0x74, 0x3B);
        // On a failure, the spacer's last column (top to bottom) and bottom row (left to right) show
        // whether the miss is one edge column of the run (GDI's rectangle) or the whole cell.
        let px_at = |x: u32, y: u32| {
            let i = ((y * w as u32 + x) * 4) as usize;
            rgb(px[i + 2], px[i + 1], px[i])
        };
        let (ox, oy) = r.origin(0, 2);
        let edge: Vec<Colorref> = (0..ch as u32)
            .map(|dy| px_at(ox as u32 + cw as u32 - 1, oy as u32 + dy))
            .collect();
        let bottom: Vec<Colorref> = (0..cw as u32)
            .map(|dx| px_at(ox as u32 + dx, oy as u32 + ch as u32 - 1))
            .collect();
        assert_eq!(
            (at(1), at(2)),
            (accent, accent),
            "spacer last column {edge:?}, bottom row {bottom:?}"
        );
        assert_eq!((at(0), at(3)), (cfg_bg(), cfg_bg()));
    }
}
