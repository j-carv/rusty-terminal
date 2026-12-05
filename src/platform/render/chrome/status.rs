//! Painting of the status bar the mods fill (see `window/mods_api.rs`): a thin band under the
//! panes, one text row on the terminal's font, in full each time.

use super::Renderer;
use crate::core::chrome::footer_rect;
use crate::core::config::Rgb;
use crate::core::mods::color::ModColor;
use crate::core::mods::status::{Placed, TabDecor};

/// What the bar shows of one segment.
pub struct StatusText<'a> {
    pub text: &'a str,
    pub color: Option<ModColor>,
}

impl Renderer {
    /// The decorations for the next strip painting.
    pub fn set_tab_decor(&mut self, decor: Vec<Option<TabDecor>>) {
        self.tab_decor = decor;
    }

    /// The status bar's rectangle `(x, y, w, h)` in client pixels (empty while it is hidden).
    pub fn footer(&self) -> (i32, i32, i32, i32) {
        let (w, h) = (self.width.max(0) as u32, self.height.max(0) as u32);
        let r = footer_rect(w, h, &self.metrics);
        (r.x as i32, r.y as i32, r.w as i32, r.h as i32)
    }

    /// Whole cells that fit along the bar.
    pub fn footer_cols(&self) -> usize {
        let (_, cw) = (0, self.cell_w.max(1));
        (self.width.max(0) / cw) as usize
    }

    /// The colour a mod's colour name stands for in the current theme.
    pub(super) fn mod_color(&self, color: Option<ModColor>) -> Rgb {
        let p = self.palette;
        match color {
            None | Some(ModColor::Muted) => p.muted,
            Some(ModColor::Text) => p.foreground,
            Some(ModColor::Accent) => p.accent,
            Some(ModColor::Success) => p.ansi[2],
            Some(ModColor::Warning) => p.ansi[3],
            Some(ModColor::Error) => p.ansi[1],
            Some(ModColor::Rgb(c)) => Rgb::new(c.r, c.g, c.b),
        }
    }

    /// Paints the bar: its band, a hairline on top, and the `placed` segments of `list`.
    pub fn paint_status(&mut self, list: &[StatusText], placed: &[Placed]) {
        let (x, y, w, h) = self.footer();
        if h <= 0 {
            return;
        }
        let p = self.palette;
        let font = self.fonts[0];
        let (cw, ch) = self.cell_size();
        self.fill_px((x, y, w, h), p.strip);
        self.fill_px((x, y, w, self.thick.max(1)), p.border);
        let top = y + (h - ch) / 2;
        for place in placed {
            let Some(segment) = list.get(place.index) else {
                continue;
            };
            let ink = self.mod_color(segment.color);
            self.draw_text(font, (x + place.col as i32 * cw, top), segment.text, ink);
        }
    }
}

impl Renderer {
    /// Paints a toast: `line` in a box against the right edge of the pane, on `row`.
    pub fn paint_toast(&mut self, line: &str, row: usize) {
        let p = self.palette;
        let font = self.fonts[0];
        let (cw, ch) = self.cell_size();
        let cells = crate::core::mods::env::width(line) as i32 + 2;
        let (_, y) = self.origin(row, 0);
        let right = (self.pane.x + self.pane.w) as i32 - cw;
        let (x, w) = ((right - cells * cw).max(self.pane.x as i32), cells * cw);
        self.fill_px((x, y, w, ch), p.hover);
        self.fill_px((x, y, self.thick.max(1) * 2, ch), p.accent);
        self.draw_text(font, (x + cw, y), line, p.foreground);
    }
}
