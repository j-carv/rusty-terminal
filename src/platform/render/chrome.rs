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
use crate::core::chrome::palette::{
    blend, CLOSE_GLYPH_HOVER, CLOSE_HOVER, SCROLLBAR_ALPHA_HOVER, SCROLLBAR_ALPHA_IDLE,
};
use crate::core::chrome::{ellipsize, layout_strip, Hit, ScrollbarLayout, StripLayout, TabView};
use crate::core::config::Rgb;
use crate::core::layout::Rect as PxRect;
use crate::sys::gdi32::{self as gdi, Hfont};
use crate::sys::kernel32::Handle;
use crate::sys::user32;
use std::ptr::{null, null_mut};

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
    /// Control under the pointer.
    pub hover: Hit,
    /// Control being pressed.
    pub pressed: Option<Hit>,
    /// The window has the keyboard focus (otherwise the strip is dimmed).
    pub focused: bool,
    /// The window is maximized (the middle caption button shows "restore").
    pub maximized: bool,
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

/// Coverage (0 to 1) of a pixel centred at `(px, py)` by a line of `thickness` pixels from
/// `a` to `b`.
fn line_coverage(a: (f32, f32), b: (f32, f32), thickness: f32, (px, py): (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 == 0.0 {
        0.0
    } else {
        (((px - a.0) * dx + (py - a.1) * dy) / len2).clamp(0.0, 1.0)
    };
    let (cx, cy) = (a.0 + t * dx, a.1 + t * dy);
    let dist = ((px - cx).powi(2) + (py - cy).powi(2)).sqrt();
    (thickness / 2.0 + 0.5 - dist).clamp(0.0, 1.0)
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
            quality: gdi::CLEARTYPE_QUALITY,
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
            let solid = inset.ceil() as i32;
            let row = y + dy as i32;
            self.fill_px((x + solid, row, w - 2 * solid, 1), color);
            let edge = blend(color, under, ((solid as f32 - inset) * 255.0) as u8);
            self.fill_px((x + solid - 1, row, 1, 1), edge);
            self.fill_px((x + w - solid, row, 1, 1), edge);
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
    /// Layout of the strip for a window `width` pixels wide.
    pub fn strip_layout(&self, width: u32, tabs: &[TabView], maximized: bool) -> StripLayout {
        layout_strip(width, &self.metrics, tabs, maximized, 0)
    }

    /// Paints the whole strip into the back buffer.
    pub fn paint_strip(&mut self, v: &StripView) {
        let p = self.palette;
        self.fill_rect_px(v.layout.strip, p.strip);
        for tab in &v.layout.tabs {
            self.paint_tab(tab, v);
        }
        if let Some(r) = v.layout.new_tab {
            let hot = v.hover == Hit::NewTab || v.pressed == Some(Hit::NewTab);
            if hot {
                let radius = scale(6, self.dpi) as u32;
                self.round_rect(r, (radius, radius), p.strip, &|_| p.hover);
            }
            let color = self.dim(if hot { p.foreground } else { p.muted }, p.strip, v);
            self.draw_glyph(Glyph::Plus, r, color, if hot { p.hover } else { p.strip });
        }
        self.paint_caption_buttons(v);
    }

    /// `c` at 60% intensity over `under` when the window does not have the focus.
    fn dim(&self, c: Rgb, under: Rgb, v: &StripView) -> Rgb {
        if v.focused {
            c
        } else {
            blend(c, under, 153)
        }
    }

    fn paint_tab(&mut self, t: &crate::core::chrome::TabLayout, v: &StripView) {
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
        let under = fill.unwrap_or(p.strip);
        if let Some(fill) = fill {
            let radius = self.metrics.tab_radius;
            let filet = self.metrics.focus_border;
            let active = view.active;
            self.round_rect(t.rect, (radius, 0), p.strip, &|dy| {
                if active && dy < filet {
                    p.accent
                } else {
                    fill
                }
            });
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
        let (mut x, mut width) = (t.text.x as i32, t.text.w as i32);
        let icon = scale(ICON_PX, self.dpi);
        let gap = scale(6, self.dpi);
        if !v.icon.is_null() && width > icon + gap + scale(24, self.dpi) {
            let y = t.rect.y as i32 + (t.rect.h as i32 - icon) / 2;
            // SAFETY: live memory DC and an icon handle that outlives the call (the window
            // owns it); the scaled size is drawn by the system.
            unsafe {
                user32::DrawIconEx(
                    self.dc,
                    x,
                    y,
                    v.icon,
                    icon,
                    icon,
                    0,
                    null_mut(),
                    user32::DI_NORMAL,
                )
            };
            x += icon + gap;
            width -= icon + gap;
        }
        let measure = self.text_measurer();
        let shown = ellipsize(view.title, width, &measure);
        let ink = if view.active || hovered {
            p.foreground
        } else {
            p.muted
        };
        let y = t.rect.y as i32 + (t.rect.h as i32 - self.ui.text_h) / 2;
        let font = self.ui.text;
        let color = self.dim(ink, under, v);
        self.draw_text(font, (x, y), &shown, color);
        if let Some(close) = t.close.filter(|_| view.active || hovered) {
            self.paint_tab_close(close, v, (t.index, under));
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
    pub fn paint_scrollbar(&mut self, sb: &ScrollbarLayout, active: bool) {
        let p = self.palette;
        let alpha = if active {
            SCROLLBAR_ALPHA_HOVER
        } else {
            SCROLLBAR_ALPHA_IDLE
        };
        let color = blend(p.muted, p.background, alpha);
        let radius = sb.thumb.w / 2;
        self.round_rect(sb.thumb, (radius, radius), p.background, &|_| color);
    }

    /// Paints the background over `r` (where a scrollbar used to be; the caller redraws the
    /// grid rows on top).
    pub fn clear_area(&mut self, r: PxRect) {
        let bg = self.palette.background;
        self.fill_rect_px(r, bg);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::chrome::TabView;
    use crate::core::config::Config;
    use crate::platform::render::Surface;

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
        let layout = r.strip_layout(w as u32, &tabs, false);
        let mut view = StripView {
            layout: &layout,
            tabs: &tabs,
            icon: null_mut(),
            hover: Hit::None,
            pressed: None,
            focused: true,
            maximized: false,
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
        r.paint_scrollbar(&sb, false);
        let px = r.pixels().expect("pixels");
        let (x, y) = (sb.thumb.x + sb.thumb.w / 2, sb.thumb.y + sb.thumb.h / 2);
        let i = ((y as i32 * 300 + x as i32) * 4) as usize;
        let pal = *r.palette();
        let want = blend(pal.muted, pal.background, SCROLLBAR_ALPHA_IDLE);
        assert_eq!(Rgb::new(px[i + 2], px[i + 1], px[i]), want);
    }
}
