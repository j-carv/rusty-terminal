//! Painting of the floating search box (see `docs/DESIGN.md` 4.8).
//!
//! A rounded box in the strip's colours: a 1-pixel outline (accent-tinted while the field has
//! the keyboard), the query text with its selection and caret, a muted counter, the `Aa` case
//! toggle and three icon buttons. It is painted over the grid after the rows, in full each
//! time (the fill comes first, so repainting is idempotent); the caret does not blink, so the
//! box never needs a timer.

use super::{blend, cref, scale, Glyph, Renderer};
use crate::core::chrome::palette::{luminance, Rgb};
use crate::core::chrome::{SearchHit, SearchLayout};
use crate::core::layout::Rect as PxRect;
use crate::sys::gdi32 as gdi;
use crate::sys::user32::Rect;
use std::ptr::null;

/// Alpha (of 255) of black in the box's outer contour, on dark and on light themes.
const SHADOW_DARK: u8 = 70;
const SHADOW_LIGHT: u8 = 30;

/// Everything the box shows, for [`Renderer::paint_search`].
pub struct SearchView<'a> {
    pub layout: &'a SearchLayout,
    pub text: &'a str,
    /// Caret and selection, in characters.
    pub caret: usize,
    pub selection: Option<(usize, usize)>,
    /// Pixels the text is scrolled to the left.
    pub scroll: i32,
    pub counter: &'a str,
    pub counter_muted: bool,
    pub case_on: bool,
    /// The field has the keyboard: caret and a tinted outline.
    pub focused: bool,
    pub hover: SearchHit,
    pub pressed: Option<SearchHit>,
}

/// Byte offset of character `n` of `text`.
fn byte_of(text: &str, n: usize) -> usize {
    text.char_indices().nth(n).map_or(text.len(), |(b, _)| b)
}

impl Renderer {
    /// Width in pixels of the first `chars` characters of `text` in the box's font.
    pub fn search_text_x(&mut self, text: &str, chars: usize) -> i32 {
        let measure = self.text_measurer();
        measure(&text[..byte_of(text, chars)])
    }

    /// The character boundary of `text` nearest to `x` pixels from the start of the text.
    pub fn search_char_at(&mut self, text: &str, x: i32) -> usize {
        let measure = self.text_measurer();
        let n = text.chars().count();
        let mut best = (i32::MAX, 0);
        for i in 0..=n {
            let d = (measure(&text[..byte_of(text, i)]) - x).abs();
            if d < best.0 {
                best = (d, i);
            }
        }
        best.1
    }

    /// Height of the box's text, for placing the field and the IME window.
    pub fn search_text_h(&self) -> i32 {
        self.ui.text_h
    }

    /// Text clipped to `clip`, drawn over what is there.
    fn draw_text_clipped(&mut self, (x, y): (i32, i32), text: &str, color: Rgb, clip: PxRect) {
        let wide: Vec<u16> = text.encode_utf16().collect();
        let font = self.ui.text;
        self.select_font(font);
        self.cur_fg = Some(cref(color));
        let rect = Rect {
            left: clip.x as i32,
            top: clip.y as i32,
            right: (clip.x + clip.w) as i32,
            bottom: (clip.y + clip.h) as i32,
        };
        // SAFETY: live DC; `wide` is live for the call and its length is passed; `rect` is a
        // live RECT; no advance array.
        unsafe {
            gdi::SetTextColor(self.dc, cref(color));
            gdi::SetBkMode(self.dc, gdi::TRANSPARENT);
            gdi::ExtTextOutW(
                self.dc,
                x,
                y,
                gdi::ETO_CLIPPED,
                &rect,
                wide.as_ptr(),
                wide.len() as u32,
                null(),
            );
            gdi::SetBkMode(self.dc, gdi::OPAQUE);
        }
    }

    /// Paints the search box into the back buffer.
    pub fn paint_search(&mut self, v: &SearchView) {
        let p = self.palette;
        let (l, t) = (v.layout, self.thick as u32);
        let radius = self.metrics.search_radius;
        let b = l.bounds;
        let grow = |r: PxRect, d: u32| PxRect {
            x: r.x - d,
            y: r.y - d,
            w: r.w + 2 * d,
            h: r.h + 2 * d,
        };
        let alpha = if luminance(p.background) < 0.4 {
            SHADOW_DARK
        } else {
            SHADOW_LIGHT
        };
        let shadow = blend(Rgb::new(0, 0, 0), p.background, alpha);
        self.round_rect(grow(b, 1), (radius + 1, radius + 1), p.background, &|_| {
            shadow
        });
        let outline = if v.focused {
            blend(p.accent, p.border, 90)
        } else {
            p.border
        };
        self.round_rect(b, (radius, radius), shadow, &|_| outline);
        let inner = PxRect {
            x: b.x + t,
            y: b.y + t,
            w: b.w - 2 * t,
            h: b.h - 2 * t,
        };
        let r_in = radius.saturating_sub(t);
        self.round_rect(inner, (r_in, r_in), outline, &|_| p.hover);
        self.paint_search_field(v);
        // The counter, right aligned and muted.
        let measure = self.text_measurer();
        let text_h = self.ui.text_h;
        let c = l.counter;
        let x = (c.x + c.w) as i32 - measure(v.counter);
        let y = c.y as i32 + (c.h as i32 - text_h) / 2;
        let ink = if v.counter_muted {
            blend(p.muted, p.hover, 150)
        } else {
            p.muted
        };
        self.draw_text_clipped((x, y), v.counter, ink, c);
        for (r, hit, glyph) in [
            (l.case, SearchHit::Case, None),
            (l.prev, SearchHit::Prev, Some(Glyph::ChevronUp)),
            (l.next, SearchHit::Next, Some(Glyph::ChevronDown)),
            (l.close, SearchHit::Close, Some(Glyph::Cancel)),
        ] {
            self.paint_search_button(v, r, hit, glyph);
        }
    }

    /// The query: selection, text and caret, clipped to the field.
    fn paint_search_field(&mut self, v: &SearchView) {
        let p = self.palette;
        let inp = v.layout.input;
        let measure = self.text_measurer();
        let text_h = self.ui.text_h;
        let y = inp.y as i32 + (inp.h as i32 - text_h) / 2;
        let x0 = inp.x as i32 - v.scroll;
        let at = |chars: usize| x0 + measure(&v.text[..byte_of(v.text, chars)]);
        let (lo, hi) = (inp.x as i32, (inp.x + inp.w) as i32);
        if let Some((a, b)) = v.selection {
            let (xa, xb) = (at(a).clamp(lo, hi), at(b).clamp(lo, hi));
            self.fill_px((xa, y, xb - xa, text_h), p.selection);
        }
        self.draw_text_clipped((x0, y), v.text, p.foreground, inp);
        if v.focused {
            let cx = at(v.caret).clamp(lo, hi - self.thick);
            self.fill_px((cx, y, self.thick, text_h), p.foreground);
        }
    }

    /// One of the four buttons: a rounded backdrop when hovered, pressed or (for `Aa`) on, then
    /// the glyph. `None` is the `Aa` toggle.
    fn paint_search_button(
        &mut self,
        v: &SearchView,
        r: PxRect,
        hit: SearchHit,
        glyph: Option<Glyph>,
    ) {
        let p = self.palette;
        let pressed = v.pressed == Some(hit);
        let hot = v.hover == hit || pressed;
        let on = hit == SearchHit::Case && v.case_on;
        let backdrop = if pressed {
            Some(blend(p.foreground, p.hover, 40))
        } else if hot {
            Some(p.border)
        } else if on {
            Some(blend(p.accent, p.hover, 50))
        } else {
            None
        };
        let radius = scale(5, self.dpi) as u32;
        if let Some(color) = backdrop {
            self.round_rect(r, (radius, radius), p.hover, &|_| color);
        }
        let under = backdrop.unwrap_or(p.hover);
        let ink = if on {
            p.accent
        } else if hot {
            p.foreground
        } else {
            p.muted
        };
        match glyph {
            Some(g) => self.draw_glyph(g, r, ink, under),
            None => {
                let measure = self.text_measurer();
                let w = measure("Aa");
                let x = r.x as i32 + (r.w as i32 - w) / 2;
                let y = r.y as i32 + (r.h as i32 - self.ui.text_h) / 2;
                self.draw_text_clipped((x, y), "Aa", ink, r);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::chrome::{scroll_tick, search_layout};
    use crate::core::config::Config;
    use crate::platform::render::chrome::SEARCH_TICK_ALPHA;
    use crate::platform::render::Surface;

    fn renderer() -> Renderer {
        let mut r = Renderer::new(&Config::default(), 96, Surface::Dib);
        r.resize(600, 300);
        r
    }

    fn pixel(r: &Renderer, x: u32, y: u32) -> Rgb {
        let px = r.pixels().expect("pixels");
        let i = ((y as i32 * 600 + x as i32) * 4) as usize;
        Rgb::new(px[i + 2], px[i + 1], px[i])
    }

    fn pane() -> PxRect {
        PxRect {
            x: 0,
            y: 0,
            w: 600,
            h: 300,
        }
    }

    fn view<'a>(l: &'a SearchLayout, text: &'a str) -> SearchView<'a> {
        SearchView {
            layout: l,
            text,
            caret: text.chars().count(),
            selection: None,
            scroll: 0,
            counter: "3/12",
            counter_muted: false,
            case_on: false,
            focused: true,
            hover: SearchHit::Outside,
            pressed: None,
        }
    }

    /// The pixels of `r` that differ from the colour `under` the box.
    fn inked(r: &Renderer, area: PxRect, not: Rgb) -> usize {
        (area.y..area.y + area.h)
            .flat_map(|y| (area.x..area.x + area.w).map(move |x| (x, y)))
            .filter(|&(x, y)| pixel(r, x, y) != not)
            .count()
    }

    #[test]
    fn the_box_is_a_hover_coloured_rounded_rectangle_with_a_border() {
        let mut r = renderer();
        let l = search_layout(pane(), r.metrics()).unwrap();
        let p = *r.palette();
        r.paint_search(&view(&l, ""));
        let b = l.bounds;
        // Interior (between the field and the counter, where nothing is drawn) is the fill.
        assert_eq!(pixel(&r, l.counter.x - 2, b.y + b.h / 2), p.hover);
        // The first inner row is the outline, accent tinted while the field has the keyboard.
        let edge = pixel(&r, b.x + b.w / 2, b.y);
        assert_ne!(edge, p.hover);
        assert_ne!(edge, p.border);
        // The corner pixel is outside the rounded shape: not the fill.
        assert_ne!(pixel(&r, b.x, b.y), p.hover);
        r.paint_search(&SearchView {
            focused: false,
            ..view(&l, "")
        });
        assert_eq!(pixel(&r, b.x + b.w / 2, b.y), p.border);
    }

    #[test]
    fn text_counter_and_glyphs_draw_ink_where_they_belong() {
        let mut r = renderer();
        let l = search_layout(pane(), r.metrics()).unwrap();
        let p = *r.palette();
        r.paint_search(&SearchView {
            focused: false,
            ..view(&l, "")
        });
        let empty = inked(&r, l.input, p.hover);
        r.paint_search(&view(&l, "warning"));
        assert_eq!(empty, 0, "an empty field shows no text and no hint");
        // The field is clipped to its rectangle: nothing lands in the counter.
        assert!(inked(&r, l.input, p.hover) > 20);
        assert!(inked(&r, l.counter, p.hover) > 10);
        for b in [l.case, l.prev, l.next, l.close] {
            assert!(inked(&r, b, p.hover) > 6, "{b:?}");
        }
    }

    #[test]
    fn long_text_never_leaks_out_of_the_field() {
        let mut r = renderer();
        let l = search_layout(pane(), r.metrics()).unwrap();
        let p = *r.palette();
        let long = "m".repeat(80);
        r.paint_search(&SearchView {
            scroll: 40,
            ..view(&l, &long)
        });
        let gap = PxRect {
            x: l.input.x + l.input.w,
            y: l.input.y,
            w: l.counter.x - (l.input.x + l.input.w),
            h: l.input.h,
        };
        assert_eq!(inked(&r, gap, p.hover), 0);
        let before = PxRect {
            x: l.bounds.x + 3,
            y: l.input.y,
            w: l.input.x - l.bounds.x - 3,
            h: l.input.h,
        };
        assert_eq!(inked(&r, before, p.hover), 0);
    }

    #[test]
    fn the_case_toggle_turns_accent_and_hover_lights_a_button() {
        let mut r = renderer();
        let l = search_layout(pane(), r.metrics()).unwrap();
        let p = *r.palette();
        fn corner(r: &Renderer, b: PxRect) -> Rgb {
            pixel(r, b.x + 3, b.y + b.h / 2)
        }
        r.paint_search(&view(&l, "x"));
        assert_eq!(corner(&r, l.case), p.hover);
        r.paint_search(&SearchView {
            case_on: true,
            ..view(&l, "x")
        });
        assert_eq!(corner(&r, l.case), blend(p.accent, p.hover, 50));
        r.paint_search(&SearchView {
            hover: SearchHit::Next,
            ..view(&l, "x")
        });
        assert_eq!(corner(&r, l.next), p.border);
        assert_eq!(corner(&r, l.prev), p.hover);
        r.paint_search(&SearchView {
            hover: SearchHit::Next,
            pressed: Some(SearchHit::Next),
            ..view(&l, "x")
        });
        assert_eq!(corner(&r, l.next), blend(p.foreground, p.hover, 40));
    }

    #[test]
    fn a_selection_and_the_caret_follow_the_text() {
        let mut r = renderer();
        let l = search_layout(pane(), r.metrics()).unwrap();
        let p = *r.palette();
        let mid = l.input.y + l.input.h / 2;
        // The selection rectangle spans the text height, and its last row is under the baseline of
        // "hello" (no descenders): no glyph ink reaches it. The middle row crosses the strokes of
        // the "ll", where ClearType fringes on a real Windows font leave no pixel exactly `selection`.
        let text_h = r.search_text_h();
        let top = l.input.y as i32 + (l.input.h as i32 - text_h) / 2;
        let y = (top + text_h - 1) as u32;
        let x2 = l.input.x as i32 + r.search_text_x("hello", 2);
        let x4 = l.input.x as i32 + r.search_text_x("hello", 4);
        r.paint_search(&SearchView {
            selection: Some((2, 4)),
            focused: false,
            ..view(&l, "hello")
        });
        // Inside the selected span the selection colour shows.
        let picked = (x2..x4)
            .filter(|&x| pixel(&r, x as u32, y) == p.selection)
            .count();
        assert!(picked > 2, "{picked}");
        assert_ne!(pixel(&r, (x4 + 6) as u32, y), p.selection);
        // The caret is a vertical bar at the end of the text.
        r.paint_search(&view(&l, "hello"));
        let end = l.input.x as i32 + r.search_text_x("hello", 5);
        assert_eq!(pixel(&r, end as u32, mid), p.foreground);
    }

    #[test]
    fn caret_positions_round_trip_through_pixels() {
        let mut r = renderer();
        let text = "build log \u{4e2d}\u{6587}";
        let n = text.chars().count();
        let mut last = -1;
        for i in 0..=n {
            let x = r.search_text_x(text, i);
            assert!(x > last || i == 0, "widths must grow: {x} after {last}");
            last = x;
            assert_eq!(r.search_char_at(text, x), i);
            assert_eq!(r.search_char_at(text, x + 1), i);
        }
        assert_eq!(r.search_char_at(text, -50), 0);
        assert_eq!(r.search_char_at(text, 10_000), n);
        assert_eq!(r.search_char_at("", 5), 0);
    }

    #[test]
    fn scrollbar_ticks_are_accent_marks_on_the_rail() {
        let mut r = renderer();
        let m = *r.metrics();
        let sb = crate::core::chrome::scrollbar(pane(), 400, 100, 50, false, &m).expect("rail");
        let y1 = scroll_tick(sb.track, 400, 20);
        let y2 = scroll_tick(sb.track, 400, 300);
        r.paint_scrollbar(&sb, false, &[(y1, false), (y2, true)], &[]);
        let p = *r.palette();
        let x = sb.track.x + sb.track.w / 2;
        let calm = blend(p.accent, p.background, SEARCH_TICK_ALPHA);
        assert_eq!(pixel(&r, x, y1), calm);
        assert_eq!(pixel(&r, x, y2), p.accent);
        // A tick is a short mark, not a line across the rail.
        assert_eq!(pixel(&r, x, y1 + 6), p.background);
        assert_ne!(calm, p.accent);
    }
}
