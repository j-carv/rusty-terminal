//! Glue between the pure glyph geometry (`core::glyphs`) and the GDI renderer: caches the
//! rasterized rectangles per character and blends shade glyphs in software (GDI has no alpha).

use crate::core::glyphs::{self, Rect};
use crate::sys::gdi32::Colorref;

/// Rectangles of built-in glyphs for one cell size.
#[derive(Default)]
pub struct GlyphCache {
    /// `(cell width, cell height, line width)` the entries were made for.
    key: (i32, i32, i32),
    /// Sorted by character (a few hundred entries at most, so a binary search beats hashing
    /// and keeps the hash table code out of the binary).
    map: Vec<(char, (Vec<Rect>, u8))>,
}

impl GlyphCache {
    /// Rectangles (cell-relative) and alpha of `ch`, computed on first use.
    pub fn get(&mut self, ch: char, w: i32, h: i32, line: i32) -> &(Vec<Rect>, u8) {
        if self.key != (w, h, line) {
            self.key = (w, h, line);
            self.map.clear();
        }
        let at = match self.map.binary_search_by_key(&ch, |e| e.0) {
            Ok(at) => at,
            Err(at) => {
                let s = glyphs::shapes(ch, w, h, line);
                self.map.insert(at, (ch, (s.rasterize(w, h), s.alpha)));
                at
            }
        };
        &self.map[at].1
    }
}

/// `fg` over `bg` with `alpha` (0..=255) per channel.
pub fn blend(bg: Colorref, fg: Colorref, alpha: u8) -> Colorref {
    if alpha == 255 {
        return fg;
    }
    let a = alpha as u32;
    let ch = |shift: u32| {
        let (b, f) = ((bg >> shift) & 0xFF, (fg >> shift) & 0xFF);
        ((b * (255 - a) + f * a + 127) / 255) << shift
    };
    ch(0) | ch(8) | ch(16)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blend_endpoints_and_middle() {
        assert_eq!(blend(0x0010_2030, 0x00FF_FFFF, 255), 0x00FF_FFFF);
        assert_eq!(blend(0, 0x00FF_FFFF, 0), 0);
        assert_eq!(blend(0, 0x00FF_FFFF, 128) & 0xFF, 128);
    }

    #[test]
    fn cache_follows_the_cell_size() {
        let mut c = GlyphCache::default();
        let a = c.get('█', 8, 16, 1).0.clone();
        let b = c.get('█', 10, 20, 1).0.clone();
        assert_ne!(a, b);
        assert_eq!(c.get('░', 8, 16, 1).1, 64);
    }
}
