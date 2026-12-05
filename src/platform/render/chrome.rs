//! Painting of the window chrome into the back buffer: the title strip (tabs, "+" button,
//! caption buttons) and the overlay scrollbar. Geometry comes from `core::chrome`; colours from
//! the theme's [`Palette`]; this module only draws.
//!
//! GDI has no anti-aliased shapes and no alpha, so rounded corners are drawn scan line by
//! scan line with the edge pixels blended into the colour that is known to lie under them
//! (the strip or the terminal background), and the scrollbar thumb is a solid colour blended
//! from the palette. Glyphs come from Segoe Fluent Icons, then Segoe MDL2 Assets; without
//! either (Wine, a stripped Windows) the caption glyphs are drawn as lines.

use super::{rgb, scale, Colorref, Renderer};
/// Alpha (of 255) of the accent in a divider that is hovered or dragged.
const DIVIDER_HOT_ALPHA: u8 = 140;
/// Alpha (of 255) of the accent in a search match tick of the scrollbar.
const SEARCH_TICK_ALPHA: u8 = 170;
/// Alpha (of 255) of a finished command's tick on the scrollbar: a worked one is quiet.
const COMMAND_OK_ALPHA: u8 = 150;
/// Alpha of the tick of a failed command, in the theme's red.
const COMMAND_FAIL_ALPHA: u8 = 235;

use crate::core::chrome::palette::{
    blend, CLOSE_GLYPH_HOVER, CLOSE_HOVER, SCROLLBAR_ALPHA_HOVER, SCROLLBAR_ALPHA_IDLE,
};
use crate::core::chrome::{
    ellipsize, layout_strip, Hit, Indicator, ScrollbarLayout, StripLayout, TabView,
};
use crate::core::config::Rgb;
use crate::core::layout::Rect as PxRect;
use crate::sys::gdi32::{self as gdi, Hfont};
use crate::sys::kernel32::Handle;
use crate::sys::user32;
use std::ptr::{null, null_mut};

mod menu;
mod search;
mod status;
mod suggest;
pub use search::SearchView;
pub use status::StatusText;

/// Families tried for the strip text (the first one installed wins).
const TEXT_FAMILIES: [&str; 4] = [
    "Segoe UI Variable Text",
    "Segoe UI Variable",
    "Segoe UI",
    "Inter",
];
/// Families that hold the caption glyphs.
const GLYPH_FAMILIES: [&str; 2] = ["Segoe Fluent Icons", "Segoe MDL2 Assets"];
/// `VARIABLE_PITCH | FF_SWISS` of a `LOGFONT`.
const SANS_PITCH_FAMILY: u8 = 2 | 0x20;
/// Strip text size: 9 pt, which is 12 px at 96 DPI.
const TEXT_PX: u32 = 12;
/// Glyph box in pixels at 96 DPI.
const GLYPH_PX: u32 = 10;
/// Application icon drawn in the tab, in pixels at 96 DPI.
const ICON_PX: u32 = 16;
/// Activity dot and bell mark of a background tab, in pixels at 96 DPI.
const DOT_PX: u32 = 6;
const BELL_PX: u32 = 11;
/// Least room, at 96 DPI, that a title keeps before the tab's icon makes way for it.
const MIN_TITLE_PX: u32 = 56;

/// A small bell in the unit square (`u` to the right, `v` down): a knob, a dome that flares
/// into a skirt, a rim and the clapper.
fn bell_shape(u: f32, v: f32) -> bool {
    let dx = (u - 0.5).abs();
    let knob = dx * dx + (v - 0.1).powi(2) <= 0.07 * 0.07;
    let dome = v <= 0.45 && (dx / 0.28).powi(2) + ((v - 0.45) / 0.36).powi(2) <= 1.0;
    let skirt = (0.45..=0.76).contains(&v) && dx <= 0.28 + (v - 0.45) / 0.31 * 0.14;
    let rim = (0.76..=0.84).contains(&v) && dx <= 0.43;
    let clapper = dx * dx + (v - 0.93).powi(2) <= 0.075 * 0.075;
    knob || dome || skirt || rim || clapper
}

/// The fonts of the strip: text and (when installed) the icon glyphs.
pub(super) struct UiFonts {
    text: Hfont,
    glyph: Hfont,
    /// Height of the text font, for vertical centring.
    text_h: i32,
}

impl Default for UiFonts {
    fn default() -> Self {
        UiFonts {
            text: null_mut(),
            glyph: null_mut(),
            text_h: 16,
        }
    }
}

/// What the strip shows, for [`Renderer::paint_strip`].
pub struct StripView<'a> {
    /// Rectangles from `layout_strip` for the current width.
    pub layout: &'a StripLayout,
    /// The tabs, indexed like `layout.tabs[..].index`.
    pub tabs: &'a [TabView<'a>],
    /// Application icon drawn at the left of each tab (null for none).
    pub icon: Handle,
    /// A tab's own icon (a profile's `icon`), indexed like `tabs`; null (or past the end) means
    /// the application icon.
    pub tab_icons: &'a [Handle],
    /// Tabs whose dot is red (a command failed), indexed like `tabs`; past the end means no.
    pub failed: &'a [bool],
    /// Control under the pointer.
    pub hover: Hit,
    /// Control being pressed.
    pub pressed: Option<Hit>,
    /// The window has the keyboard focus (otherwise the strip is dimmed).
    pub focused: bool,
    /// The window is maximized (the middle caption button shows "restore").
    pub maximized: bool,
    /// A tab being dragged: its index and the x of its left edge. It is painted at that x
    /// (slightly see-through, over the strip) instead of in its slot.
    pub drag: Option<(usize, i32)>,
}

/// Icons of the strip's buttons.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Glyph {
    Minimize,
    Maximize,
    Restore,
    Close,
    /// The small "x" of a tab.
    Cancel,
    Plus,
    /// Overflow arrows of the strip.
    ChevronLeft,
    ChevronRight,
    /// Previous and next match of the search box.
    ChevronUp,
    ChevronDown,
}

impl Glyph {
    /// Code point in Segoe Fluent Icons / Segoe MDL2 Assets.
    fn code_point(self) -> u16 {
        match self {
            Glyph::Minimize => 0xE921,
            Glyph::Maximize => 0xE922,
            Glyph::Restore => 0xE923,
            Glyph::Close => 0xE8BB,
            Glyph::Cancel => 0xE711,
            Glyph::Plus => 0xE710,
            Glyph::ChevronLeft => 0xE76B,
            Glyph::ChevronRight => 0xE76C,
            Glyph::ChevronUp => 0xE70E,
            Glyph::ChevronDown => 0xE70D,
        }
    }
}

fn cref(c: Rgb) -> Colorref {
    rgb(c.r, c.g, c.b)
}

/// Horizontal inset of the rounded corner of radius `r` at row `d` (rows counted from the
/// corner's outer edge), so the edge of the quarter circle passes through the row's middle.
fn corner_inset(r: u32, d: u32) -> f32 {
    if d >= r {
        return 0.0;
    }
    let r = r as f32;
    let dy = r - d as f32 - 0.5;
    r - (r * r - dy * dy).max(0.0).sqrt()
}

/// How much (0 to 1) of the pixel at column `dx` and row `d`, both counted from the outer
/// corner of a quarter circle of radius `r`, lies inside the circle.
fn corner_cover(r: u32, dx: u32, d: u32) -> f32 {
    if dx >= r || d >= r {
        return 1.0;
    }
    let r = r as f32;
    let (cx, cy) = (r - dx as f32 - 0.5, r - d as f32 - 0.5);
    (r - (cx * cx + cy * cy).sqrt() + 0.5).clamp(0.0, 1.0)
}

/// Coverage (0 to 1) of a pixel centred at `(px, py)` by a line of `thickness` pixels from
/// `a` to `b`.
fn line_coverage(a: (f32, f32), b: (f32, f32), thickness: f32, (px, py): (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 == 0.0 {
        0.0
    } else {
        crate::core::clamp_to(((px - a.0) * dx + (py - a.1) * dy) / len2, 0.0, 1.0)
    };
    let (cx, cy) = (a.0 + t * dx, a.1 + t * dy);
    let dist = ((px - cx).powi(2) + (py - cy).powi(2)).sqrt();
    crate::core::clamp_to(thickness / 2.0 + 0.5 - dist, 0.0, 1.0)
}

// ------------------------------------------------------------------------- fonts ---

impl Renderer {
    /// Creates the strip fonts for the current DPI (the old ones are freed first).
    pub(super) fn make_ui_fonts(&mut self) {
        self.free_ui_fonts();
        let text_px = scale(TEXT_PX, self.dpi);
        let mut text = None;
        for family in TEXT_FAMILIES {
            text = self.installed_font(family, text_px, gdi::FW_NORMAL);
            if text.is_some() {
                break;
            }
        }
        // None installed: let GDI substitute a sans-serif font.
        self.ui.text =
            text.unwrap_or_else(|| self.create_ui_font(TEXT_FAMILIES[2], text_px, gdi::FW_NORMAL));
        let glyph_px = scale(GLYPH_PX, self.dpi);
        self.ui.glyph = GLYPH_FAMILIES
            .into_iter()
            .find_map(|family| self.installed_font(family, glyph_px, gdi::FW_NORMAL))
            .unwrap_or(null_mut());
        let font = self.ui.text;
        self.select_font(font);
        let mut tm = gdi::TextMetricW::default();
        // SAFETY: `dc` is a live memory DC with the text font selected; `tm` is a live struct.
        unsafe { gdi::GetTextMetricsW(self.dc, &mut tm) };
        self.ui.text_h = tm.height.max(1);
    }

    pub(super) fn free_ui_fonts(&mut self) {
        let fonts = std::mem::take(&mut self.ui);
        for font in [fonts.text, fonts.glyph] {
            if !font.is_null() {
                self.delete_font(font);
            }
        }
    }

    fn create_ui_font(&self, family: &str, px: i32, weight: i32) -> Hfont {
        let mut face = [0u16; gdi::LF_FACESIZE];
        for (slot, u) in face
            .iter_mut()
            .zip(family.encode_utf16().take(gdi::LF_FACESIZE - 1))
        {
            *slot = u;
        }
        let lf = gdi::LogFontW {
            height: -px.max(4),
            width: 0,
            escapement: 0,
            orientation: 0,
            weight,
            italic: 0,
            underline: 0,
            strike_out: 0,
            char_set: gdi::DEFAULT_CHARSET,
            out_precision: gdi::OUT_TT_PRECIS,
            clip_precision: gdi::CLIP_DEFAULT_PRECIS,
            quality: crate::platform::fonts::quality_of(self.plan.antialias),
            pitch_and_family: SANS_PITCH_FAMILY,
            face_name: face,
        };
        // SAFETY: `lf` is a fully initialized LOGFONTW.
        unsafe { gdi::CreateFontIndirectW(&lf) }
    }

    /// The font `family` at `px` pixels, only when GDI really has that family.
    fn installed_font(&mut self, family: &str, px: i32, weight: i32) -> Option<Hfont> {
        let font = self.create_ui_font(family, px, weight);
        if font.is_null() {
            return None;
        }
        if self.face_of(font).eq_ignore_ascii_case(family) {
            return Some(font);
        }
        self.delete_font(font);
        None
    }

    /// Width in pixels of `text` in the strip font. The closure owns what it needs, so it can
    /// be used while the renderer is borrowed for drawing.
    fn text_measurer(&mut self) -> impl Fn(&str) -> i32 {
        let font = self.ui.text;
        self.select_font(font);
        let dc = self.dc as usize;
        move |s: &str| {
            let wide: Vec<u16> = s.encode_utf16().collect();
            let mut size = gdi::Size::default();
            // SAFETY: the DC (kept alive by the renderer) has the strip font selected; `wide`
            // and `size` are live for the call.
            unsafe {
                gdi::GetTextExtentPoint32W(
                    dc as user32::Hdc,
                    wide.as_ptr(),
                    wide.len() as i32,
                    &mut size,
                )
            };
            size.cx
        }
    }
}

// -------------------------------------------------------------------- primitives ---

impl Renderer {
    fn fill_px(&mut self, (x, y, w, h): (i32, i32, i32, i32), color: Rgb) {
        if w > 0 && h > 0 {
            self.fill_xywh(x, y, w, h, cref(color));
        }
    }

    fn fill_rect_px(&mut self, r: PxRect, color: Rgb) {
        self.fill_px((r.x as i32, r.y as i32, r.w as i32, r.h as i32), color);
    }

    /// Fills `r` with rounded corners: `top_r` on the upper two, `bottom_r` on the lower two.
    /// `color_at(row)` is the colour of each row (a tab's accent line is its top rows);
    /// `under` is what the corner pixels blend into.
    fn round_rect(
        &mut self,
        r: PxRect,
        (top_r, bottom_r): (u32, u32),
        under: Rgb,
        color_at: &dyn Fn(u32) -> Rgb,
    ) {
        let max_r = (r.w / 2).min(r.h / 2);
        let (top_r, bottom_r) = (top_r.min(max_r), bottom_r.min(max_r));
        let (x, y, w) = (r.x as i32, r.y as i32, r.w as i32);
        // Rows with no inset are merged into one fill while their colour stays the same.
        let mut run: Option<(u32, u32, Rgb)> = None;
        for dy in 0..r.h {
            let color = color_at(dy);
            let inset = corner_inset(top_r, dy).max(corner_inset(bottom_r, r.h - 1 - dy));
            if inset == 0.0 {
                run = match run {
                    Some((start, n, c)) if c == color => Some((start, n + 1, c)),
                    other => {
                        self.flush_run(r, other);
                        Some((dy, 1, color))
                    }
                };
                continue;
            }
            self.flush_run(r, run.take());
            // The corner this row crosses, and the row counted from that corner's outer edge.
            let (radius, d) = if dy < top_r {
                (top_r, dy)
            } else {
                (bottom_r, r.h - 1 - dy)
            };
            let row = y + dy as i32;
            // Every pixel the arc touches gets its share of the colour: near the top of the arc
            // that is several pixels of the same row, not only the last one.
            let mut solid = 0;
            while solid < radius as i32 {
                let cover = corner_cover(radius, solid as u32, d);
                if cover >= 1.0 {
                    break;
                }
                if cover > 0.0 {
                    let edge = blend(color, under, (cover * 255.0) as u8);
                    self.fill_px((x + solid, row, 1, 1), edge);
                    self.fill_px((x + w - 1 - solid, row, 1, 1), edge);
                }
                solid += 1;
            }
            self.fill_px((x + solid, row, w - 2 * solid, 1), color);
        }
        self.flush_run(r, run);
    }

    fn flush_run(&mut self, r: PxRect, run: Option<(u32, u32, Rgb)>) {
        if let Some((start, rows, color)) = run {
            self.fill_px(
                (r.x as i32, (r.y + start) as i32, r.w as i32, rows as i32),
                color,
            );
        }
    }

    /// Draws `text` with its top-left corner at `(x, y)` over whatever is there.
    fn draw_text(&mut self, font: Hfont, (x, y): (i32, i32), text: &str, color: Rgb) {
        if text.is_empty() {
            return;
        }
        let wide: Vec<u16> = text.encode_utf16().collect();
        self.select_font(font);
        self.cur_fg = Some(cref(color));
        // SAFETY: live DC; `wide` is live for the call and its length is passed; no clipping
        // rectangle and no advance array.
        unsafe {
            gdi::SetTextColor(self.dc, cref(color));
            gdi::SetBkMode(self.dc, gdi::TRANSPARENT);
            gdi::ExtTextOutW(
                self.dc,
                x,
                y,
                0,
                null(),
                wide.as_ptr(),
                wide.len() as u32,
                null(),
            );
            gdi::SetBkMode(self.dc, gdi::OPAQUE);
        }
    }

    /// An anti-aliased line from `a` to `b` (pixel-centre coordinates) blended into `under`.
    fn draw_line(&mut self, a: (f32, f32), b: (f32, f32), color: Rgb, under: Rgb) {
        let thickness = self.thick as f32;
        let (x0, x1) = (
            a.0.min(b.0).floor() as i32 - 1,
            a.0.max(b.0).ceil() as i32 + 1,
        );
        let (y0, y1) = (
            a.1.min(b.1).floor() as i32 - 1,
            a.1.max(b.1).ceil() as i32 + 1,
        );
        for py in y0..=y1 {
            for px in x0..=x1 {
                let cover = line_coverage(a, b, thickness, (px as f32 + 0.5, py as f32 + 0.5));
                if cover > 0.02 {
                    self.fill_px((px, py, 1, 1), blend(color, under, (cover * 255.0) as u8));
                }
            }
        }
    }
}

// ------------------------------------------------------------------------ glyphs ---

impl Renderer {
    /// Draws `glyph` centred in `area`: from the icon font when there is one, as lines
    /// otherwise.
    fn draw_glyph(&mut self, glyph: Glyph, area: PxRect, color: Rgb, under: Rgb) {
        if self.ui.glyph.is_null() {
            self.draw_line_glyph(glyph, area, color, under);
            return;
        }
        let wide = [glyph.code_point()];
        let font = self.ui.glyph;
        self.select_font(font);
        let mut size = gdi::Size::default();
        // SAFETY: live DC with the glyph font selected; `wide` and `size` are live.
        unsafe { gdi::GetTextExtentPoint32W(self.dc, wide.as_ptr(), 1, &mut size) };
        let x = area.x as i32 + (area.w as i32 - size.cx) / 2;
        let y = area.y as i32 + (area.h as i32 - size.cy) / 2;
        let text = String::from_utf16_lossy(&wide);
        self.draw_text(font, (x, y), &text, color);
    }

    /// The fallback glyphs: 10 px (scaled) shapes of the line thickness `self.thick`.
    fn draw_line_glyph(&mut self, glyph: Glyph, area: PxRect, color: Rgb, under: Rgb) {
        let s = scale(GLYPH_PX, self.dpi);
        let t = self.thick;
        let x = area.x as i32 + (area.w as i32 - s) / 2;
        let y = area.y as i32 + (area.h as i32 - s) / 2;
        let (cx, cy) = (x + s / 2, y + s / 2);
        match glyph {
            Glyph::Minimize => self.fill_px((x, cy, s, t), color),
            Glyph::Maximize => self.outline((x, y, s, s), color),
            Glyph::Restore => {
                let d = scale(2, self.dpi).max(t + 1);
                self.fill_px((x + d, y, s - d, t), color);
                self.fill_px((x + s - t, y, t, s - d), color);
                self.outline((x, y + d, s - d, s - d), color);
            }
            Glyph::Close | Glyph::Cancel => {
                let far = s as f32 - 0.5;
                let (fx, fy) = (x as f32, y as f32);
                self.draw_line((fx + 0.5, fy + 0.5), (fx + far, fy + far), color, under);
                self.draw_line((fx + far, fy + 0.5), (fx + 0.5, fy + far), color, under);
            }
            Glyph::Plus => {
                self.fill_px((x, cy - t / 2, s, t), color);
                self.fill_px((cx - t / 2, y, t, s), color);
            }
            Glyph::ChevronLeft | Glyph::ChevronRight => {
                // A "<" or ">" about half as wide as it is tall.
                let (tip, back) = if glyph == Glyph::ChevronLeft {
                    (x as f32 + s as f32 * 0.3, x as f32 + s as f32 * 0.7)
                } else {
                    (x as f32 + s as f32 * 0.7, x as f32 + s as f32 * 0.3)
                };
                let (top, mid, low) = (y as f32 + 0.5, cy as f32 + 0.5, (y + s) as f32 - 0.5);
                self.draw_line((back, top), (tip, mid), color, under);
                self.draw_line((tip, mid), (back, low), color, under);
            }
            Glyph::ChevronUp | Glyph::ChevronDown => {
                let (tip, back) = if glyph == Glyph::ChevronUp {
                    (y as f32 + s as f32 * 0.3, y as f32 + s as f32 * 0.7)
                } else {
                    (y as f32 + s as f32 * 0.7, y as f32 + s as f32 * 0.3)
                };
                let (left, mid, right) = (x as f32 + 0.5, cx as f32 + 0.5, (x + s) as f32 - 0.5);
                self.draw_line((left, back), (mid, tip), color, under);
                self.draw_line((mid, tip), (right, back), color, under);
            }
        }
    }

    /// Outline of a rectangle, `self.thick` pixels thick, inside `(x, y, w, h)`.
    fn outline(&mut self, (x, y, w, h): (i32, i32, i32, i32), color: Rgb) {
        let t = self.thick;
        self.fill_px((x, y, w, t), color);
        self.fill_px((x, y + h - t, w, t), color);
        self.fill_px((x, y, t, h), color);
        self.fill_px((x + w - t, y, t, h), color);
    }
}

// ------------------------------------------------------------------------- strip ---

impl Renderer {
    /// Layout of the strip for a window `width` pixels wide, scrolled to tab `scroll` (only
    /// matters while the tabs overflow).
    pub fn strip_layout(
        &self,
        width: u32,
        tabs: &[TabView],
        maximized: bool,
        scroll: usize,
    ) -> StripLayout {
        layout_strip(width, &self.metrics, tabs, maximized, scroll)
    }

    /// Paints the whole strip into the back buffer.
    pub fn paint_strip(&mut self, v: &StripView) {
        let p = self.palette;
        self.fill_rect_px(v.layout.strip, p.strip);
        let dragged = v.drag.map(|(index, _)| index);
        for tab in v.layout.tabs.iter().filter(|t| Some(t.index) != dragged) {
            self.paint_tab(tab, v, false);
        }
        self.paint_overflow_arrows(v);
        if let Some(r) = v.layout.new_tab {
            let hot = v.hover == Hit::NewTab || v.pressed == Some(Hit::NewTab);
            if hot {
                let radius = scale(6, self.dpi) as u32;
                self.round_rect(r, (radius, radius), p.strip, &|_| p.hover);
            }
            let color = self.dim(if hot { p.foreground } else { p.muted }, p.strip, v);
            self.draw_glyph(Glyph::Plus, r, color, if hot { p.hover } else { p.strip });
        }
        self.paint_dragged_tab(v);
        self.paint_caption_buttons(v);
    }

    /// The tab being dragged, over everything else at the pointer's x, kept inside the area of
    /// the tabs.
    fn paint_dragged_tab(&mut self, v: &StripView) {
        let Some((index, left)) = v.drag else {
            return;
        };
        let Some(slot) = v.layout.tabs.iter().find(|t| t.index == index) else {
            return;
        };
        let (first, last) = match (v.layout.tabs.first(), v.layout.tabs.last()) {
            (Some(a), Some(b)) => (a.rect.x as i32, (b.rect.x + b.rect.w) as i32),
            _ => return,
        };
        let w = slot.rect.w as i32;
        let x = left.clamp(first, (last - w).max(first));
        let dx = x - slot.rect.x as i32;
        let shift = |r: PxRect| PxRect {
            x: (r.x as i32 + dx).max(0) as u32,
            ..r
        };
        let moved = crate::core::chrome::TabLayout {
            rect: shift(slot.rect),
            close: slot.close.map(shift),
            indicator: slot.indicator.map(|(r, k)| (shift(r), k)),
            text: shift(slot.text),
            ..*slot
        };
        self.paint_tab(&moved, v, true);
    }

    /// The overflow arrows: dimmed when there is nothing more to scroll to that way.
    fn paint_overflow_arrows(&mut self, v: &StripView) {
        let p = self.palette;
        let l = v.layout;
        let arrows = [
            (
                l.scroll_left,
                Hit::ScrollLeft,
                Glyph::ChevronLeft,
                l.can_scroll_left,
            ),
            (
                l.scroll_right,
                Hit::ScrollRight,
                Glyph::ChevronRight,
                l.can_scroll_right,
            ),
        ];
        for (rect, hit, glyph, enabled) in arrows {
            let Some(r) = rect else { continue };
            let hot = enabled && (v.hover == hit || v.pressed == Some(hit));
            if hot {
                let radius = scale(6, self.dpi) as u32;
                self.round_rect(r, (radius, radius), p.strip, &|_| p.hover);
            }
            let under = if hot { p.hover } else { p.strip };
            let ink = match (hot, enabled) {
                (true, _) => p.foreground,
                (false, true) => p.muted,
                (false, false) => blend(p.muted, p.strip, 90),
            };
            let ink = self.dim(ink, under, v);
            self.draw_glyph(glyph, r, ink, under);
        }
    }

    /// `c` at 60% intensity over `under` when the window does not have the focus.
    fn dim(&self, c: Rgb, under: Rgb, v: &StripView) -> Rgb {
        if v.focused {
            c
        } else {
            blend(c, under, 153)
        }
    }

    fn paint_tab(&mut self, t: &crate::core::chrome::TabLayout, v: &StripView, ghost: bool) {
        let p = self.palette;
        let Some(view) = v.tabs.get(t.index) else {
            return;
        };
        let on_tab = |h: Hit| matches!(h, Hit::Tab(i) | Hit::TabClose(i) if i == t.index);
        let hovered = on_tab(v.hover) || v.pressed.is_some_and(on_tab);
        let fill = if view.active {
            Some(p.background)
        } else if hovered {
            Some(p.hover)
        } else {
            None
        };
        // A dragged tab is a little see-through: 90% of its colour over the strip.
        let fill = fill.map(|c| if ghost { blend(c, p.strip, 230) } else { c });
        if ghost {
            // A one pixel rim lifts the dragged tab off the strip (GDI has no shadows).
            let rim = PxRect {
                x: t.rect.x.saturating_sub(1),
                y: t.rect.y.saturating_sub(1),
                w: t.rect.w + 2,
                h: t.rect.h + 1,
            };
            let radius = self.metrics.tab_radius + 1;
            self.round_rect(rim, (radius, 0), p.strip, &|_| p.border);
        }
        let under = fill.unwrap_or(p.strip);
        if let Some(fill) = fill {
            let radius = self.metrics.tab_radius;
            let filet = self.metrics.focus_border;
            let active = view.active;
            self.round_rect(t.rect, (radius, 0), p.strip, &|_| fill);
            if active {
                // The accent is a bar of its own along the flat part of the top edge, with soft
                // lower corners: cut by the corner arcs it would end in steps.
                let bar = PxRect {
                    x: t.rect.x + radius,
                    y: t.rect.y,
                    w: t.rect.w.saturating_sub(2 * radius),
                    h: filet,
                };
                self.round_rect(bar, (0, filet), fill, &|_| p.accent);
            }
        }
        self.paint_tab_content(t, view, v, (under, hovered));
    }

    fn paint_tab_content(
        &mut self,
        t: &crate::core::chrome::TabLayout,
        view: &TabView,
        v: &StripView,
        (under, hovered): (Rgb, bool),
    ) {
        let p = self.palette;
        let icon = scale(ICON_PX, self.dpi);
        let gap = scale(6, self.dpi);
        // Where the icon goes, and how much room there is from there to the right end of the
        // title box. A mark (activity, bell) takes the icon's place, so the title does not move
        // when it appears: the layout reserved its box in front of the text.
        let (left, room) = match t.indicator {
            Some((slot, _)) => (slot.x as i32, (t.text.x + t.text.w) as i32 - slot.x as i32),
            None => (t.text.x as i32, t.text.w as i32),
        };
        // The icon is dropped before the title gets too short to read.
        let handle = v
            .tab_icons
            .get(t.index)
            .copied()
            .filter(|h| !h.is_null())
            .unwrap_or(v.icon);
        let with_icon = !handle.is_null() && room > icon + gap + scale(MIN_TITLE_PX, self.dpi);
        if let Some((slot, kind)) = t.indicator {
            let slot_w = if with_icon { icon } else { slot.w as i32 };
            let failed = v.failed.get(t.index).copied().unwrap_or(false);
            self.paint_indicator(slot, slot_w, (kind, failed), under);
        } else if with_icon {
            let y = t.rect.y as i32 + (t.rect.h as i32 - icon) / 2;
            // SAFETY: live memory DC and an icon handle that outlives the call (the window
            // owns it); the scaled size is drawn by the system.
            unsafe {
                user32::DrawIconEx(
                    self.dc,
                    left,
                    y,
                    handle,
                    icon,
                    icon,
                    0,
                    null_mut(),
                    user32::DI_NORMAL,
                )
            };
        }
        let (x, width) = match (with_icon, t.indicator) {
            (true, _) => (left + icon + gap, room - icon - gap),
            (false, Some(_)) => (t.text.x as i32, t.text.w as i32),
            (false, None) => (left, room),
        };
        let measure = self.text_measurer();
        let decor = self.tab_decor.get(t.index).cloned().flatten();
        let (icon_text, badge) = match &decor {
            Some(d) => (d.icon.as_str(), d.badge.as_str()),
            None => ("", ""),
        };
        let badge_w = if badge.is_empty() {
            0
        } else {
            measure(badge) + gap
        };
        let title = if icon_text.is_empty() {
            view.title.to_string()
        } else {
            format!("{icon_text} {}", view.title)
        };
        let shown = ellipsize(&title, (width - badge_w).max(0), &measure);
        let ink = if view.active || hovered {
            p.foreground
        } else {
            p.muted
        };
        let y = t.rect.y as i32 + (t.rect.h as i32 - self.ui.text_h) / 2;
        let font = self.ui.text;
        let color = self.dim(ink, under, v);
        self.draw_text(font, (x, y), &shown, color);
        let tint = decor.as_ref().and_then(|d| d.color);
        if badge_w > 0 {
            let at = x + measure(&shown) + gap;
            let ink = self.mod_color(tint);
            self.draw_text(font, (at, y), badge, ink);
        }
        if tint.is_some() {
            // A band along the bottom edge, inside the rounded corners.
            let band = scale(2, self.dpi);
            let inset = self.metrics.tab_radius as i32;
            let r = t.rect;
            let ink = self.mod_color(tint);
            self.fill_px(
                (
                    r.x as i32 + inset,
                    (r.y + r.h) as i32 - band,
                    (r.w as i32 - 2 * inset).max(0),
                    band,
                ),
                ink,
            );
        }
        if let Some(close) = t.close.filter(|_| view.active || hovered) {
            self.paint_tab_close(close, v, (t.index, under));
        }
    }

    /// The mark of a background tab: a small accent dot for new output, a small bell in the
    /// muted colour for the bell (which wins). Both are drawn here, never from a font, so they
    /// look the same everywhere. The mark is centred in the first `slot_w` pixels of the box
    /// the layout reserved (the icon's slot, or the whole box when there is no icon).
    fn paint_indicator(
        &mut self,
        r: PxRect,
        slot_w: i32,
        (kind, failed): (Indicator, bool),
        under: Rgb,
    ) {
        let p = self.palette;
        let cx = r.x as f32 + slot_w as f32 / 2.0;
        let cy = r.y as f32 + r.h as f32 / 2.0;
        match kind {
            Indicator::Activity => {
                let radius = scale(DOT_PX, self.dpi) as f32 / 2.0;
                // One pixel of margin around the dot, for its soft edge.
                let side = 2.0 * radius + 2.0;
                let reach = radius / side;
                self.draw_shape(
                    (cx - side / 2.0, cy - side / 2.0, side),
                    &|u, v| (u - 0.5).powi(2) + (v - 0.5).powi(2) <= reach * reach,
                    // The theme's red after a failed command.
                    if failed { p.ansi[1] } else { p.accent },
                    under,
                );
            }
            Indicator::Bell => {
                let side = scale(BELL_PX, self.dpi) as f32;
                self.draw_shape(
                    (cx - side / 2.0, cy - side / 2.0, side),
                    &bell_shape,
                    p.muted,
                    under,
                );
            }
        }
    }

    /// Fills the shape `inside(u, v)` (unit square coordinates) into the square of `side`
    /// pixels at `(x, y)`, anti-aliased by 4 x 4 supersampling and blended into `under`.
    fn draw_shape(
        &mut self,
        (x, y, side): (f32, f32, f32),
        inside: &dyn Fn(f32, f32) -> bool,
        color: Rgb,
        under: Rgb,
    ) {
        let (x0, y0) = (x.floor() as i32, y.floor() as i32);
        let n = side.ceil() as i32 + 1;
        const SUB: i32 = 4;
        for py in 0..n {
            for px in 0..n {
                let mut hits = 0;
                for sy in 0..SUB {
                    for sx in 0..SUB {
                        let fx = (x0 + px) as f32 + (sx as f32 + 0.5) / SUB as f32;
                        let fy = (y0 + py) as f32 + (sy as f32 + 0.5) / SUB as f32;
                        let (u, v) = ((fx - x) / side, (fy - y) / side);
                        if (0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v) && inside(u, v) {
                            hits += 1;
                        }
                    }
                }
                if hits > 0 {
                    let alpha = (hits * 255 / (SUB * SUB)) as u8;
                    self.fill_px((x0 + px, y0 + py, 1, 1), blend(color, under, alpha));
                }
            }
        }
    }

    fn paint_tab_close(&mut self, r: PxRect, v: &StripView, (index, under): (usize, Rgb)) {
        let p = self.palette;
        let hot = v.hover == Hit::TabClose(index) || v.pressed == Some(Hit::TabClose(index));
        let mut backdrop = under;
        if hot {
            backdrop = blend(p.foreground, under, 32);
            let radius = scale(4, self.dpi) as u32;
            self.round_rect(r, (radius, radius), under, &|_| backdrop);
        }
        let color = self.dim(if hot { p.foreground } else { p.muted }, backdrop, v);
        self.draw_glyph(Glyph::Cancel, r, color, backdrop);
    }

    fn paint_caption_buttons(&mut self, v: &StripView) {
        let l = v.layout;
        let max_glyph = if v.maximized {
            Glyph::Restore
        } else {
            Glyph::Maximize
        };
        for (hit, rect, glyph) in [
            (Hit::Minimize, l.minimize, Glyph::Minimize),
            (Hit::Maximize, l.maximize, max_glyph),
            (Hit::Close, l.close, Glyph::Close),
        ] {
            self.paint_caption_button(hit, rect, glyph, v);
        }
    }

    fn paint_caption_button(&mut self, hit: Hit, r: PxRect, glyph: Glyph, v: &StripView) {
        let p = self.palette;
        let pressed = v.pressed == Some(hit);
        let hovered = v.hover == hit;
        let closing = hit == Hit::Close;
        let (backdrop, ink) = match (closing, pressed, hovered) {
            (true, true, _) => (
                blend(CLOSE_HOVER, p.strip, 204),
                blend(CLOSE_GLYPH_HOVER, CLOSE_HOVER, 179),
            ),
            (true, false, true) => (CLOSE_HOVER, CLOSE_GLYPH_HOVER),
            (false, true, _) => (blend(Rgb::new(255, 255, 255), p.hover, 15), p.foreground),
            (false, false, true) => (p.hover, p.foreground),
            _ => (p.strip, self.dim(p.foreground, p.strip, v)),
        };
        if backdrop != p.strip {
            self.fill_rect_px(r, backdrop);
        }
        self.draw_glyph(glyph, r, ink, backdrop);
    }
}

// --------------------------------------------------------------------- scrollbar ---

impl Renderer {
    /// Draws the scrollbar thumb: a pill in a solid colour blended from the palette (wider
    /// and stronger while `active`: hovered or dragged).
    pub fn paint_scrollbar(
        &mut self,
        sb: &ScrollbarLayout,
        active: bool,
        ticks: &[(u32, bool)],
        marks: &[(u32, bool)],
    ) {
        let p = self.palette;
        let alpha = if active {
            SCROLLBAR_ALPHA_HOVER
        } else {
            SCROLLBAR_ALPHA_IDLE
        };
        let color = blend(p.muted, p.background, alpha);
        let radius = sb.thumb.w / 2;
        self.round_rect(sb.thumb, (radius, radius), p.background, &|_| color);
        // Finished commands: a quiet tick each, in the theme's red when the command failed.
        let t = (2 * self.thick) as u32;
        for &(y, failed) in marks {
            let tick = PxRect {
                x: sb.track.x,
                y: y.saturating_sub(t / 2),
                w: sb.track.w,
                h: t,
            };
            let color = if failed {
                blend(p.ansi[1], p.background, COMMAND_FAIL_ALPHA)
            } else {
                blend(p.muted, p.background, COMMAND_OK_ALPHA)
            };
            self.fill_rect_px(tick, color);
        }
        // Search matches: small accent ticks along the rail, the current one stronger.
        for &(y, current) in ticks {
            let tick = PxRect {
                x: sb.track.x,
                y: y.saturating_sub(t / 2),
                w: sb.track.w,
                h: t + current as u32 * t / 2,
            };
            let alpha = if current { 255 } else { SEARCH_TICK_ALPHA };
            let color = blend(p.accent, p.background, alpha);
            self.fill_rect_px(tick, color);
        }
    }

    /// Underlines cells `c0..=c1` of viewport row `row` in the accent colour (a hovered link),
    /// over the row as it was painted.
    pub fn underline_cells(&mut self, row: usize, c0: usize, c1: usize) {
        let (x, y) = self.origin(row, c0);
        let (cw, ch) = self.cell_size();
        let t = self.thick.max(1);
        let color = self.palette.accent;
        self.fill_px((x, y + ch - t - 1, (c1 + 1 - c0) as i32 * cw, t), color);
    }

    /// Paints the background over `r` (where a scrollbar used to be; the caller redraws the
    /// grid rows on top).
    pub fn clear_area(&mut self, r: PxRect) {
        let bg = self.palette.background;
        self.fill_rect_px(r, bg);
    }

    /// Paints what lies between and around the panes of a split tab: the dividers in the
    /// border colour (`hot`, the one under the pointer or being dragged, tinted with the
    /// accent), and a ring of `ring` pixels along the edge of each pane's rectangle,
    /// accent for the focused pane and background for the others (so a ring that moved is
    /// wiped). `focus` is the index of the focused pane in `panes`; `None` paints no rings
    /// at all (a tab with one pane).
    pub fn paint_pane_chrome(
        &mut self,
        panes: &[PxRect],
        dividers: &[PxRect],
        hot: Option<usize>,
        focus: Option<usize>,
        ring: u32,
    ) {
        let p = self.palette;
        for (i, &d) in dividers.iter().enumerate() {
            let color = if Some(i) == hot {
                blend(p.accent, p.border, DIVIDER_HOT_ALPHA)
            } else {
                p.border
            };
            self.fill_rect_px(d, color);
        }
        let Some(focus) = focus else { return };
        for (i, r) in panes.iter().enumerate() {
            let color = if i == focus { p.accent } else { p.background };
            let t = ring.min(r.w / 2).min(r.h / 2);
            let rect = |x, y, w, h| PxRect { x, y, w, h };
            let bands = [
                rect(r.x, r.y, r.w, t),
                rect(r.x, r.y + r.h - t, r.w, t),
                rect(r.x, r.y + t, t, r.h - 2 * t),
                rect(r.x + r.w - t, r.y + t, t, r.h - 2 * t),
            ];
            for band in bands {
                self.fill_rect_px(band, color);
            }
            // Soft corners: the outermost pixels of each corner go back to the background
            // (a ring of `t` pixels loses `t + 1` of them per corner), which reads as a
            // small radius without anti-aliasing.
            if i == focus && t >= 2 {
                let (right, bottom) = (r.x + r.w - 1, r.y + r.h - 1);
                for (cx, cy, dx, dy) in [
                    (r.x, r.y, 1i32, 1i32),
                    (right, r.y, -1, 1),
                    (r.x, bottom, 1, -1),
                    (right, bottom, -1, -1),
                ] {
                    for (ox, oy) in [(0, 0), (1, 0), (0, 1)] {
                        let (x, y) = (cx as i32 + dx * ox, cy as i32 + dy * oy);
                        self.fill_px((x, y, 1, 1), p.background);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::chrome::TabView;
    use crate::core::config::Config;
    use crate::platform::render::Surface;

    #[test]
    fn corner_cover_fades_over_every_pixel_the_arc_crosses() {
        // Outside the corner square everything is inside the shape.
        assert_eq!(corner_cover(8, 8, 0), 1.0);
        assert_eq!(corner_cover(8, 0, 8), 1.0);
        // The outer corner pixel is empty and the top row fades in over several pixels.
        assert_eq!(corner_cover(8, 0, 0), 0.0);
        let top: Vec<f32> = (0..8).map(|dx| corner_cover(8, dx, 0)).collect();
        assert!(top.windows(2).all(|w| w[0] <= w[1]), "{top:?}");
        let partial = top.iter().filter(|c| **c > 0.0 && **c < 1.0).count();
        assert!(
            partial >= 3,
            "a shallow arc is soft over 3+ pixels: {top:?}"
        );
        // The arc is the same seen from either side.
        assert_eq!(corner_cover(8, 2, 5), corner_cover(8, 5, 2));
    }

    #[test]
    fn corner_inset_follows_a_quarter_circle() {
        assert_eq!(corner_inset(0, 0), 0.0);
        assert_eq!(corner_inset(8, 8), 0.0);
        let rows: Vec<f32> = (0..8).map(|d| corner_inset(8, d)).collect();
        assert!(rows.windows(2).all(|w| w[0] > w[1]), "{rows:?}");
        assert!(rows[0] > 4.0 && rows[7] < 0.1, "{rows:?}");
    }

    #[test]
    fn line_coverage_is_full_on_the_line_and_zero_far_away() {
        let (a, b) = ((0.5, 0.5), (9.5, 9.5));
        assert_eq!(line_coverage(a, b, 1.0, (5.5, 5.5)), 1.0);
        assert_eq!(line_coverage(a, b, 1.0, (5.5, 9.5)), 0.0);
        let side = line_coverage(a, b, 1.0, (5.5, 6.5));
        assert!(side > 0.0 && side < 1.0, "{side}");
    }

    /// A DIB renderer with the strip metrics at 96 DPI, `w` pixels wide.
    fn strip_renderer(w: i32) -> Renderer {
        let mut r = Renderer::new(&Config::default(), 96, Surface::Dib);
        r.metrics = crate::core::chrome::ChromeMetrics::default().scaled(96);
        r.resize(w, 120);
        r
    }

    fn pixel(r: &Renderer, w: i32, x: u32, y: u32) -> Rgb {
        let px = r.pixels().expect("pixels");
        let i = ((y as i32 * w + x as i32) * 4) as usize;
        Rgb::new(px[i + 2], px[i + 1], px[i])
    }

    fn views(n: usize, mark: impl Fn(usize) -> (bool, bool)) -> Vec<TabView<'static>> {
        (0..n)
            .map(|i| TabView {
                title: "tab",
                active: i == 0,
                activity: mark(i).0,
                bell: mark(i).1,
            })
            .collect()
    }

    #[test]
    fn a_background_tab_shows_a_dot_or_a_bell_where_the_icon_would_be() {
        let w = 900;
        let mut r = strip_renderer(w);
        // Tab 0 is active; 1 has new output; 2 rang the bell (which wins over the dot); 3 has neither.
        let tabs = views(4, |i| (i == 1 || i == 2, i == 2));
        let layout = r.strip_layout(w as u32, &tabs, false, 0);
        let view = StripView {
            layout: &layout,
            tabs: &tabs,
            icon: null_mut(),
            tab_icons: &[],
            failed: &[],
            hover: Hit::None,
            pressed: None,
            focused: true,
            maximized: false,
            drag: None,
        };
        r.paint_strip(&view);
        let pal = *r.palette();
        let centre = |i: usize| {
            let (slot, kind) = layout.tabs[i].indicator.expect("a mark");
            ((slot.x + slot.w / 2, slot.y + slot.h / 2), kind)
        };
        let ((dx, dy), kind) = centre(1);
        assert_eq!(kind, crate::core::chrome::Indicator::Activity);
        assert_eq!(
            pixel(&r, w, dx, dy),
            pal.accent,
            "the dot is the accent colour"
        );
        let ((bx, by), kind) = centre(2);
        assert_eq!(kind, crate::core::chrome::Indicator::Bell);
        assert_eq!(pixel(&r, w, bx, by), pal.muted, "the bell is muted");
        // Marks are small: a few pixels away from the centre the tab shows again.
        assert_ne!(pixel(&r, w, dx + 8, dy), pal.accent);
        assert!(layout.tabs[0].indicator.is_none() && layout.tabs[3].indicator.is_none());
    }

    #[test]
    fn the_dot_of_a_tab_whose_command_failed_is_the_themes_red() {
        let w = 900;
        let mut r = strip_renderer(w);
        let tabs = views(3, |i| (i > 0, false));
        let layout = r.strip_layout(w as u32, &tabs, false, 0);
        let view = StripView {
            layout: &layout,
            tabs: &tabs,
            icon: null_mut(),
            tab_icons: &[],
            failed: &[false, false, true],
            hover: Hit::None,
            pressed: None,
            focused: true,
            maximized: false,
            drag: None,
        };
        r.paint_strip(&view);
        let pal = *r.palette();
        let centre = |i: usize| {
            let (slot, _) = layout.tabs[i].indicator.expect("a mark");
            (slot.x + slot.w / 2, slot.y + slot.h / 2)
        };
        let (x, y) = centre(1);
        assert_eq!(pixel(&r, w, x, y), pal.accent);
        let (x, y) = centre(2);
        assert_eq!(pixel(&r, w, x, y), pal.ansi[1]);
    }

    #[test]
    fn overflow_arrows_light_up_only_when_there_is_more_to_scroll_to() {
        let w = 700;
        let mut r = strip_renderer(w);
        let tabs = views(9, |_| (false, false));
        let layout = r.strip_layout(w as u32, &tabs, false, 0);
        assert!(layout.overflow && !layout.can_scroll_left && layout.can_scroll_right);
        let (left, right) = (layout.scroll_left.unwrap(), layout.scroll_right.unwrap());
        let mut view = StripView {
            layout: &layout,
            tabs: &tabs,
            icon: null_mut(),
            tab_icons: &[],
            failed: &[],
            hover: Hit::ScrollRight,
            pressed: None,
            focused: true,
            maximized: false,
            drag: None,
        };
        r.paint_strip(&view);
        let pal = *r.palette();
        let edge = |a: PxRect| (a.x + 3, a.y + a.h / 2);
        let (rx, ry) = edge(right);
        assert_eq!(
            pixel(&r, w, rx, ry),
            pal.hover,
            "the enabled arrow lights up"
        );
        // The arrow with nothing behind it stays dark even under the pointer.
        view.hover = Hit::ScrollLeft;
        r.paint_strip(&view);
        let (lx, ly) = edge(left);
        assert_eq!(pixel(&r, w, lx, ly), pal.strip);
    }

    #[test]
    fn a_dragged_tab_floats_over_the_strip_with_a_rim_and_leaves_its_slot_empty() {
        let w = 900;
        let mut r = strip_renderer(w);
        let tabs = views(3, |_| (false, false));
        let layout = r.strip_layout(w as u32, &tabs, false, 0);
        let slot = layout.tabs[0].rect;
        let view = StripView {
            layout: &layout,
            tabs: &tabs,
            icon: null_mut(),
            tab_icons: &[],
            failed: &[],
            hover: Hit::None,
            pressed: None,
            focused: true,
            maximized: false,
            drag: Some((0, 400)),
        };
        r.paint_strip(&view);
        let pal = *r.palette();
        let y = slot.y + slot.h / 2;
        // Its slot is empty, the tab sits where the pointer took it, 90% over the strip.
        assert_eq!(pixel(&r, w, slot.x + 4, y), pal.strip);
        let body = blend(pal.background, pal.strip, 230);
        assert_eq!(pixel(&r, w, 400 + slot.w / 2, y), body);
        // A one pixel rim outside its left edge.
        assert_eq!(pixel(&r, w, 399, y), pal.border);
    }

    /// Paints a strip into an off-screen buffer and checks a few landmark pixels.
    #[test]
    fn strip_paints_tab_caption_buttons_and_hover_states() {
        let cfg = Config::default();
        let mut r = Renderer::new(&cfg, 96, Surface::Dib);
        // A DIB surface has no strip; ask for one the way the window does.
        r.metrics = crate::core::chrome::ChromeMetrics::default().scaled(96);
        let (w, h) = (900, 120);
        r.resize(w, h);
        let tabs = [TabView {
            title: "Rusty",
            active: true,
            activity: false,
            bell: false,
        }];
        let layout = r.strip_layout(w as u32, &tabs, false, 0);
        let mut view = StripView {
            layout: &layout,
            tabs: &tabs,
            icon: null_mut(),
            tab_icons: &[],
            failed: &[],
            hover: Hit::None,
            pressed: None,
            focused: true,
            maximized: false,
            drag: None,
        };
        let pal = *r.palette();
        let at = |r: &Renderer, x: u32, y: u32| {
            let px = r.pixels().expect("pixels");
            let i = ((y as i32 * w + x as i32) * 4) as usize;
            Rgb::new(px[i + 2], px[i + 1], px[i])
        };
        r.paint_strip(&view);
        // Strip background, active tab body, accent line on the tab's top edge.
        assert_eq!(at(&r, 600, 10), pal.strip);
        let tab = layout.tabs[0].rect;
        assert_eq!(at(&r, tab.x + tab.w / 2, tab.y + 1), pal.accent);
        assert_eq!(at(&r, tab.x + tab.w / 2, tab.y + 12), pal.background);
        // The rounded corner leaves the outermost top-left pixel as the strip.
        assert_eq!(at(&r, tab.x, tab.y), pal.strip);
        // Close button: red only while hovered.
        let close = layout.close;
        assert_ne!(at(&r, close.x + 2, close.y + 2), CLOSE_HOVER);
        view.hover = Hit::Close;
        r.paint_strip(&view);
        assert_eq!(at(&r, close.x + 2, close.y + 2), CLOSE_HOVER);
        view.hover = Hit::Minimize;
        r.paint_strip(&view);
        let min = layout.minimize;
        assert_eq!(at(&r, min.x + 2, min.y + 2), pal.hover);
    }

    #[test]
    fn scrollbar_thumb_is_a_blend_of_muted_over_background() {
        let cfg = Config::default();
        let mut r = Renderer::new(&cfg, 96, Surface::Dib);
        r.resize(300, 200);
        let m = *r.metrics();
        let area = crate::core::layout::Rect {
            x: 0,
            y: 0,
            w: 300,
            h: 200,
        };
        let sb = crate::core::chrome::scrollbar(area, 400, 100, 50, false, &m).expect("thumb");
        r.paint_scrollbar(&sb, false, &[], &[]);
        let px = r.pixels().expect("pixels");
        let (x, y) = (sb.thumb.x + sb.thumb.w / 2, sb.thumb.y + sb.thumb.h / 2);
        let i = ((y as i32 * 300 + x as i32) * 4) as usize;
        let pal = *r.palette();
        let want = blend(pal.muted, pal.background, SCROLLBAR_ALPHA_IDLE);
        assert_eq!(Rgb::new(px[i + 2], px[i + 1], px[i]), want);
    }

    #[test]
    fn command_ticks_are_quiet_when_it_worked_and_red_when_it_failed() {
        let cfg = Config::default();
        let mut r = Renderer::new(&cfg, 96, Surface::Dib);
        r.resize(300, 200);
        let m = *r.metrics();
        let area = crate::core::layout::Rect {
            x: 0,
            y: 0,
            w: 300,
            h: 200,
        };
        // The view is at the top, so the thumb does not cover the ticks below it.
        let sb = crate::core::chrome::scrollbar(area, 400, 0, 50, false, &m).expect("rail");
        let (ok, bad) = (150, 180);
        r.paint_scrollbar(&sb, false, &[], &[(ok, false), (bad, true)]);
        let pal = *r.palette();
        let x = sb.track.x + sb.track.w / 2;
        let at = |r: &Renderer, y: u32| {
            let px = r.pixels().expect("pixels");
            let i = ((y as i32 * 300 + x as i32) * 4) as usize;
            Rgb::new(px[i + 2], px[i + 1], px[i])
        };
        assert_eq!(
            at(&r, ok),
            blend(pal.muted, pal.background, COMMAND_OK_ALPHA)
        );
        assert_eq!(
            at(&r, bad),
            blend(pal.ansi[1], pal.background, COMMAND_FAIL_ALPHA)
        );
        // A tick is a short mark, not a line across the rail.
        assert_eq!(at(&r, ok + 8), pal.background);
        assert_ne!(at(&r, ok), at(&r, bad));
    }
}
