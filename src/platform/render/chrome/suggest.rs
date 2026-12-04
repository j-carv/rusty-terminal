//! Painting of the command suggestions (see `window/suggest.rs`): the rest of the likely
//! command, dimmed after the cursor, and the list of commands under the command line.
//!
//! Both are drawn with the terminal's font on the cell grid, over the rows, in full each time
//! (the fill comes first, so repainting is idempotent).

use super::{blend, Renderer};
use crate::core::suggest::Place;

impl Renderer {
    /// `ghost` from the cursor cell `(row, col)` to the end of its row, and the first
    /// `place.height` of `items` in the cells of `place`, the `selected` one highlighted.
    pub fn paint_suggest(
        &mut self,
        (row, col): (usize, usize),
        ghost: &str,
        place: Option<Place>,
        items: &[String],
        selected: Option<usize>,
    ) {
        let p = self.palette;
        let font = self.fonts[0];
        let (cw, ch) = self.cell_size();
        let fits = |text: &str, cells: usize| text.chars().take(cells).collect::<String>();
        let room = ((self.pane.x + self.pane.w) as i32 - self.origin(row, col).0) / cw.max(1);
        let dim = blend(p.muted, p.background, 190);
        let at = self.origin(row, col);
        self.draw_text(font, at, &fits(ghost, room.max(0) as usize), dim);
        let Some(place) = place else {
            return;
        };
        let (x, y) = self.origin(place.top, place.left);
        let (w, h) = (place.width as i32 * cw, place.height as i32 * ch);
        self.fill_px((x, y, w, h), p.hover);
        for (i, item) in items.iter().take(place.height).enumerate() {
            let top = y + i as i32 * ch;
            let chosen = selected == Some(i);
            if chosen {
                self.fill_px((x, top, w, ch), blend(p.accent, p.hover, 70));
                self.fill_px((x, top, self.thick.max(1) * 2, ch), p.accent);
            }
            let ink = if chosen { p.foreground } else { p.muted };
            let text = fits(item, place.width.saturating_sub(2));
            self.draw_text(font, (x + cw, top), &text, ink);
        }
        let t = self.thick.max(1);
        for edge in [
            (x, y, w, t),
            (x, y + h - t, w, t),
            (x, y, t, h),
            (x + w - t, y, t, h),
        ] {
            self.fill_px(edge, p.border);
        }
    }
}
