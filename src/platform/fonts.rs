//! On-demand font fallback for the GDI renderer.
//!
//! GDI draws a box when the configured font has no glyph for a character. For each character
//! of at least U+00A0 the first time it is seen, [`Fallback::choose`] asks the primary font
//! (`GetGlyphIndicesW` with `GGI_MARK_NONEXISTING_GLYPHS`: index 0xFFFF means missing) and, if
//! it lacks the glyph, walks a chain of families: the `[font] fallback` list, Nerd Fonts for
//! private-use characters (found once with `EnumFontFamiliesExW`, only when such a character
//! shows up) and the built-in chain of its script class (`core::fallback`). The first family
//! that is installed and has the glyph wins, and the answer is remembered per character.
//! Fonts are created lazily at the em size of the primary font.
//!
//! [`Fallback::place`] then fits one glyph to its cell: it shrinks the font when the ink is
//! wider than the cell and returns where the glyph origin goes so the advance box is centred
//! and the baseline matches the primary font's. Drawing is up to the renderer.
//!
//! Characters outside the Basic Multilingual Plane are two UTF-16 units, which the glyph
//! index query cannot test: they take the first installed family of their class chain (and
//! the Nerd Fonts, for private use planes) without checking, and never the user's list.
//! Colour emoji need DirectWrite; GDI draws the monochrome outlines of the font.

use crate::core::config::Antialias;
use crate::core::fallback::{self, Choice, ChoiceCache, Class, Ink};
use crate::sys::gdi32::{self as gdi, Hfont};
use crate::sys::user32::Hdc;
use std::ffi::c_void;
use std::ptr::null_mut;

/// Sized fonts kept per face beyond the base one (shrunk variants for wide glyphs).
const MAX_SIZED: usize = 16;
/// Nerd Font families kept.
const MAX_NERD: usize = 4;
/// Characters below this never go through fallback (ASCII and C1 controls).
pub const FIRST_CHECKED: u32 = 0xA0;

/// `LOGFONTW` of `family` at an em height of `px` pixels. `pitch` is the pitch and family
/// byte (the primary font asks for a fixed-pitch modern face, fallback faces for anything) and
/// `quality` the smoothing (a `*_QUALITY` constant, see [`quality_of`]).
pub fn logfont(
    family: &str,
    bold: bool,
    italic: bool,
    px: i32,
    pitch: u8,
    quality: u8,
) -> gdi::LogFontW {
    let mut face = [0u16; gdi::LF_FACESIZE];
    for (slot, u) in face
        .iter_mut()
        .zip(family.encode_utf16().take(gdi::LF_FACESIZE - 1))
    {
        *slot = u;
    }
    gdi::LogFontW {
        height: -px.max(fallback::MIN_PX),
        width: 0,
        escapement: 0,
        orientation: 0,
        weight: if bold { gdi::FW_BOLD } else { gdi::FW_NORMAL },
        italic: italic as u8,
        underline: 0,
        strike_out: 0,
        char_set: gdi::DEFAULT_CHARSET,
        out_precision: gdi::OUT_TT_PRECIS,
        clip_precision: gdi::CLIP_DEFAULT_PRECIS,
        quality,
        pitch_and_family: pitch,
        face_name: face,
    }
}

/// The GDI font quality of `[font] antialias`.
pub fn quality_of(antialias: Antialias) -> u8 {
    match antialias {
        Antialias::Grayscale => gdi::ANTIALIASED_QUALITY,
        Antialias::ClearType => gdi::CLEARTYPE_QUALITY,
        Antialias::Off => gdi::NONANTIALIASED_QUALITY,
    }
}

/// Whether the font selected into `dc` lets GDI smooth it in grayscale at `px` pixels per em.
/// Older faces (Courier New, Lucida Console) turn it off for a range of sizes in their `gasp`
/// table, and GDI then draws them with no smoothing at all; ClearType ignores that table.
pub(crate) fn gray_allowed(dc: Hdc, px: i32) -> bool {
    const GASP: u32 = u32::from_le_bytes(*b"gasp");
    let mut table = [0u8; 4 + 4 * 16];
    // SAFETY: `dc` is a live DC and `table` is valid for `table.len()` bytes; the call fails
    // (GDI_ERROR) when the font has no such table or it is longer than the buffer.
    let n = unsafe { gdi::GetFontData(dc, GASP, 0, table.as_mut_ptr().cast(), table.len() as u32) };
    let len = if n == gdi::GDI_ERROR {
        0
    } else {
        (n as usize).min(table.len())
    };
    fallback::gasp_gray(&table[..len], px.max(0) as u32)
}

/// One size of one style of a face.
struct Sized {
    /// Bit 0 bold, bit 1 italic.
    style: u8,
    px: i32,
    font: Hfont,
    ascent: i32,
}

struct Face {
    name: String,
    /// `None` until the first use asks GDI whether the family exists.
    installed: Option<bool>,
    /// Em size that fits the face's line to the cell.
    base_px: i32,
    fonts: Vec<Sized>,
}

/// Where and in which font one fallback glyph is drawn.
#[derive(Clone, Copy)]
pub struct Placed {
    pub font: Hfont,
    /// Added to the cell's top so the baselines match.
    pub dy: i32,
    /// From the cell's left edge to the glyph origin.
    pub offset: i32,
}

pub struct Fallback {
    /// Private memory DC for queries, so the renderer's font selection is left alone.
    dc: Hdc,
    /// Font currently selected into `dc`.
    cur: Hfont,
    /// Regular primary font (owned by the renderer).
    primary: Hfont,
    primary_name: String,
    /// Ascent and descent of the primary font.
    metrics: (i32, i32),
    px: i32,
    /// Smoothing of the fonts made here (the primary font's).
    quality: u8,
    user: Vec<String>,
    nerd: Option<Vec<String>>,
    faces: Vec<Face>,
    cache: ChoiceCache,
}

impl Fallback {
    pub fn new() -> Fallback {
        // SAFETY: a null reference DC asks for a memory DC compatible with the screen.
        let dc = unsafe { gdi::CreateCompatibleDC(null_mut()) };
        Fallback {
            dc,
            cur: null_mut(),
            primary: null_mut(),
            primary_name: String::new(),
            metrics: (1, 1),
            px: 16,
            quality: gdi::ANTIALIASED_QUALITY,
            user: Vec::new(),
            nerd: None,
            faces: Vec::new(),
            cache: ChoiceCache::default(),
        }
    }

    fn select(&mut self, font: Hfont) {
        if font != self.cur {
            // SAFETY: `dc` is our live memory DC and `font` a live font handle.
            unsafe { gdi::SelectObject(self.dc, font) };
            self.cur = font;
        }
    }

    fn metrics_of(&mut self, font: Hfont) -> gdi::TextMetricW {
        self.select(font);
        let mut tm = gdi::TextMetricW::default();
        // SAFETY: live DC with `font` selected; `tm` is a live TEXTMETRICW.
        unsafe { gdi::GetTextMetricsW(self.dc, &mut tm) };
        tm
    }

    /// Drops every font of ours and the DC's reference to the primary font. The renderer calls
    /// it before it deletes the primary font and the fonts it selected into its own DC.
    pub fn release(&mut self) {
        // SAFETY: a stock object is shared and never deleted; it only frees our fonts for deletion.
        let stock = unsafe { gdi::GetStockObject(gdi::SYSTEM_FIXED_FONT) };
        self.select(stock);
        for face in self.faces.drain(..) {
            for s in face.fonts {
                // SAFETY: created by us and no longer selected into any DC of ours.
                unsafe { gdi::DeleteObject(s.font) };
            }
        }
        self.primary = null_mut();
        self.cache.clear();
    }

    /// Starts over for a new primary font (`regular`, named `family`, `px` em pixels) and the
    /// user's fallback families.
    pub fn reset(
        &mut self,
        regular: Hfont,
        family: &str,
        user: &[String],
        (px, quality): (i32, u8),
    ) {
        self.release();
        self.quality = quality;
        self.primary = regular;
        self.primary_name = family.to_string();
        self.px = px;
        self.user = user.to_vec();
        self.nerd = None;
        let tm = self.metrics_of(regular);
        self.metrics = (tm.ascent, tm.descent);
    }

    /// Whether GDI has a family called `name` (the mapper's silent substitutes do not count).
    pub fn has_family(&mut self, name: &str) -> bool {
        self.face(name).is_some()
    }

    /// Whether `font` has a glyph for the BMP character `c`.
    fn has_glyph(&mut self, font: Hfont, c: char) -> bool {
        self.select(font);
        let unit = [c as u16];
        let mut glyph = 0u16;
        // SAFETY: live DC; one input unit and one output slot.
        let n = unsafe {
            gdi::GetGlyphIndicesW(
                self.dc,
                unit.as_ptr(),
                1,
                &mut glyph,
                gdi::GGI_MARK_NONEXISTING_GLYPHS,
            )
        };
        n != gdi::GDI_ERROR && glyph != 0xFFFF
    }

    /// The font to draw `c` with: remembered per character.
    pub fn choose(&mut self, c: char) -> Choice {
        if let Some(choice) = self.cache.get(c) {
            return choice;
        }
        let primary_has = !self.primary.is_null()
            && !fallback::is_supplementary(c)
            && self.has_glyph(self.primary, c);
        let choice = if primary_has || self.primary.is_null() {
            Choice::Primary
        } else {
            self.search(c)
        };
        self.cache.set(c, choice);
        choice
    }

    /// Walks the chain for `c`: the first installed family with the glyph.
    fn search(&mut self, c: char) -> Choice {
        let class = fallback::classify(c);
        let supp = fallback::is_supplementary(c);
        if class == Class::Pua && self.nerd.is_none() {
            self.nerd = Some(self.scan_nerd());
        }
        let mut names: Vec<String> = Vec::new();
        if !supp {
            names.extend(self.user.iter().cloned());
        }
        if class == Class::Pua {
            names.extend(self.nerd.iter().flatten().cloned());
        }
        names.extend(fallback::builtin_chain(class).iter().map(|s| s.to_string()));
        for name in &names {
            if name.eq_ignore_ascii_case(&self.primary_name) {
                continue;
            }
            let Some(face) = self.face(name) else {
                continue;
            };
            if supp || self.face_has(face, c) {
                return Choice::Face(face as u8);
            }
        }
        Choice::Nowhere
    }

    /// Index of the installed face called `name` (registered on first use).
    fn face(&mut self, name: &str) -> Option<usize> {
        let i = match self
            .faces
            .iter()
            .position(|f| f.name.eq_ignore_ascii_case(name))
        {
            Some(i) => i,
            None if self.faces.len() < 250 => {
                self.faces.push(Face {
                    name: name.to_string(),
                    installed: None,
                    base_px: self.px,
                    fonts: Vec::new(),
                });
                self.faces.len() - 1
            }
            None => return None,
        };
        if self.faces[i].installed.is_none() {
            let ok = self.install(i);
            self.faces[i].installed = Some(ok);
        }
        self.faces[i].installed.unwrap_or(false).then_some(i)
    }

    /// Creates the regular font of face `i` at the primary size, checks GDI really picked that
    /// family (the font mapper substitutes silently) and fits its line box to the cell.
    fn install(&mut self, i: usize) -> bool {
        let name = self.faces[i].name.clone();
        let Some(mut font) = self.create(&name, 0, self.px) else {
            return false;
        };
        if !self.face_matches(font, &name) {
            self.discard(font);
            return false;
        }
        let tm = self.metrics_of(font);
        let px = fallback::fit_height(self.px, (tm.ascent, tm.descent), self.metrics);
        if px != self.px {
            self.discard(font);
            match self.create(&name, 0, px) {
                Some(f) => font = f,
                None => return false,
            }
        }
        let ascent = self.metrics_of(font).ascent;
        let face = &mut self.faces[i];
        face.base_px = px;
        face.fonts.push(Sized {
            style: 0,
            px,
            font,
            ascent,
        });
        true
    }

    fn create(&mut self, name: &str, style: u8, px: i32) -> Option<Hfont> {
        let lf = logfont(name, style & 1 != 0, style & 2 != 0, px, 0, self.quality);
        // SAFETY: `lf` is a fully initialized LOGFONTW.
        let font = unsafe { gdi::CreateFontIndirectW(&lf) };
        (!font.is_null()).then_some(font)
    }

    fn discard(&mut self, font: Hfont) {
        if font == self.cur {
            // SAFETY: shared stock object, never deleted.
            let stock = unsafe { gdi::GetStockObject(gdi::SYSTEM_FIXED_FONT) };
            self.select(stock);
        }
        // SAFETY: created by us and not selected into any DC.
        unsafe { gdi::DeleteObject(font) };
    }

    /// Whether the family GDI gave for `font` is `name` (compared as far as a LOGFONT keeps it).
    fn face_matches(&mut self, font: Hfont, name: &str) -> bool {
        self.select(font);
        let mut buf = [0u16; gdi::LF_FACESIZE + 1];
        // SAFETY: `buf` holds `LF_FACESIZE + 1` units and `dc` is live.
        let n = unsafe { gdi::GetTextFaceW(self.dc, buf.len() as i32, buf.as_mut_ptr()) };
        let got = String::from_utf16_lossy(&buf[..(n.max(1) as usize - 1).min(buf.len())]);
        let want: String = String::from_utf16_lossy(
            &name
                .encode_utf16()
                .take(gdi::LF_FACESIZE - 1)
                .collect::<Vec<_>>(),
        );
        got.eq_ignore_ascii_case(&want)
    }

    fn face_has(&mut self, face: usize, c: char) -> bool {
        match self.faces[face].fonts.first().map(|s| s.font) {
            Some(font) => self.has_glyph(font, c),
            None => false,
        }
    }

    /// The font of `face` in `style` at `px` (made on first use). When the per-face limit of
    /// sized fonts is reached the base size is used instead.
    fn sized(&mut self, face: usize, style: u8, px: i32) -> Option<(Hfont, i32)> {
        let faces = &self.faces[face];
        if let Some(s) = faces.fonts.iter().find(|s| s.style == style && s.px == px) {
            return Some((s.font, s.ascent));
        }
        let (name, base) = (faces.name.clone(), faces.base_px);
        if faces.fonts.len() >= MAX_SIZED && px != base {
            return self.sized(face, style, base);
        }
        let font = self.create(&name, style, px)?;
        let ascent = self.metrics_of(font).ascent;
        self.faces[face].fonts.push(Sized {
            style,
            px,
            font,
            ascent,
        });
        Some((font, ascent))
    }

    /// Ink metrics of the first character of `text` (UTF-16) in `font`.
    fn measure(&mut self, font: Hfont, text: &[u16]) -> Ink {
        self.select(font);
        let units = if (0xD800..0xDC00).contains(&text[0]) && text.len() > 1 {
            2
        } else {
            1
        };
        if units == 1 {
            let mut abc = gdi::Abc::default();
            let u = text[0] as u32;
            // SAFETY: live DC; one character, one ABC slot.
            if unsafe { gdi::GetCharABCWidthsW(self.dc, u, u, &mut abc) } != 0 {
                return Ink {
                    advance: abc.a + abc.b as i32 + abc.c,
                    a: abc.a,
                    b: abc.b as i32,
                };
            }
        }
        let mut size = gdi::Size::default();
        // SAFETY: live DC; `units` units of `text`; `size` is live.
        unsafe { gdi::GetTextExtentPoint32W(self.dc, text.as_ptr(), units, &mut size) };
        Ink {
            advance: size.cx,
            a: 0,
            b: size.cx,
        }
    }

    /// Picks the font size and origin that fit the glyph `text` of `face` into `avail` pixels.
    pub fn place(&mut self, face: u8, style: u8, text: &[u16], avail: i32) -> Option<Placed> {
        let face = face as usize;
        let base = self.faces.get(face)?.base_px;
        let (mut font, mut ascent) = self.sized(face, style, base)?;
        let mut ink = self.measure(font, text);
        if ink.b > avail {
            // Hinting makes widths jump: after the proportional guess, step down one pixel
            // at a time until the ink fits (a few tries at most).
            let mut px = fallback::fit_width(base, ink.b, avail);
            for _ in 0..4 {
                let Some((f, asc)) = self.sized(face, style, px) else {
                    break;
                };
                (font, ascent) = (f, asc);
                ink = self.measure(font, text);
                if ink.b <= avail || px <= fallback::MIN_PX {
                    break;
                }
                px = (px - 1).max(fallback::MIN_PX);
            }
        }
        Some(Placed {
            font,
            dy: self.metrics.0 - ascent,
            offset: fallback::glyph_offset(ink, avail),
        })
    }

    /// Families patched with Nerd Font icons that are installed, "Mono" variants first.
    fn scan_nerd(&mut self) -> Vec<String> {
        let mut found: Vec<String> = Vec::new();
        let filter = logfont("", false, false, 0, 0, 0);
        // SAFETY: live DC; `collect` only touches `found`, which outlives the call, through
        // the pointer passed as the parameter.
        unsafe {
            gdi::EnumFontFamiliesExW(
                self.dc,
                &filter,
                collect_nerd,
                &mut found as *mut Vec<String> as isize,
                0,
            )
        };
        // Mono variants first, proportional ones last (a stable order by rank).
        let ranked =
            (0..3).flat_map(|rank| found.iter().filter(move |n| fallback::nerd_rank(n) == rank));
        ranked.take(MAX_NERD).cloned().collect()
    }
}

impl Default for Fallback {
    fn default() -> Self {
        Fallback::new()
    }
}

impl Drop for Fallback {
    fn drop(&mut self) {
        self.release();
        // SAFETY: `dc` was created by us and nothing of ours is selected into it anymore.
        unsafe { gdi::DeleteDC(self.dc) };
    }
}

/// `EnumFontFamiliesExW` callback: collects the names of Nerd Font families.
unsafe extern "system" fn collect_nerd(
    font: *const gdi::EnumLogFontExW,
    _metrics: *const c_void,
    _kind: u32,
    param: isize,
) -> i32 {
    // SAFETY: `param` is the `&mut Vec<String>` `scan_nerd` passed and `font` points to a live
    // ENUMLOGFONTEXW for the duration of the callback.
    let (found, face) = unsafe {
        (
            &mut *(param as *mut Vec<String>),
            &(*font).log_font.face_name,
        )
    };
    let len = face.iter().position(|&u| u == 0).unwrap_or(face.len());
    let name = String::from_utf16_lossy(&face[..len]);
    if fallback::is_nerd_font(&name) && !found.iter().any(|n| n.eq_ignore_ascii_case(&name)) {
        found.push(name);
    }
    1
}

/// Removes characters that must not reach a fallback font: variation selectors, zero-width
/// and bidirectional marks draw as boxes in fonts without a glyph for them.
pub fn push_drawable(out: &mut Vec<u16>, c: char) {
    if !matches!(c as u32, 0xFE00..=0xFE0F | 0x200B..=0x200F | 0x2060 | 0xFEFF) {
        let mut units = [0u16; 2];
        out.extend_from_slice(c.encode_utf16(&mut units));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NO_USER: &[String] = &[];

    /// A primary font to measure against: the first family GDI really has.
    fn primary() -> (Hfont, String) {
        for name in [
            "Cascadia Mono",
            "Consolas",
            "Courier New",
            "Liberation Mono",
        ] {
            let lf = logfont(name, false, false, 16, gdi::FIXED_PITCH | gdi::FF_MODERN, 4);
            // SAFETY: fully initialized LOGFONTW.
            let font = unsafe { gdi::CreateFontIndirectW(&lf) };
            if !font.is_null() {
                return (font, name.to_string());
            }
        }
        panic!("no font");
    }

    #[test]
    fn logfont_truncates_long_names_and_sets_style() {
        let lf = logfont(&"x".repeat(80), true, true, 20, 0, 5);
        assert_eq!(lf.quality, 5);
        assert_eq!(lf.height, -20);
        assert_eq!(lf.weight, gdi::FW_BOLD);
        assert_eq!(lf.italic, 1);
        assert_eq!(lf.face_name[gdi::LF_FACESIZE - 1], 0);
        assert_eq!(lf.face_name[gdi::LF_FACESIZE - 2], b'x' as u16);
        assert_eq!(
            logfont("a", false, false, 1, 0, 4).height,
            -fallback::MIN_PX
        );
    }

    #[test]
    fn drawable_text_drops_invisible_format_characters() {
        let mut out = Vec::new();
        for c in "a\u{FE0F}\u{200D}b😀\u{200B}".chars() {
            push_drawable(&mut out, c);
        }
        assert_eq!(String::from_utf16(&out).unwrap(), "ab😀");
    }

    #[test]
    fn ascii_never_asks_gdi_and_the_answer_is_remembered() {
        let (font, name) = primary();
        let mut fb = Fallback::new();
        fb.reset(font, &name, NO_USER, (16, 4));
        // A letter every font has.
        assert_eq!(fb.choose('a'), Choice::Primary);
        assert_eq!(fb.cache.get('a'), Some(Choice::Primary));
        // No font has a noncharacter: the primary font keeps it (and its box).
        assert_eq!(fb.choose('\u{FFFF}'), Choice::Nowhere);
        assert_eq!(fb.cache.get('\u{FFFF}'), Some(Choice::Nowhere));
        fb.release();
        // SAFETY: released from our DC above.
        unsafe { gdi::DeleteObject(font) };
    }

    #[test]
    fn an_uninstalled_family_is_never_chosen() {
        let (font, name) = primary();
        let mut fb = Fallback::new();
        let user = vec!["No Such Family Anywhere".to_string()];
        fb.reset(font, &name, &user, (16, 4));
        assert_eq!(fb.face("No Such Family Anywhere"), None);
        assert_eq!(fb.faces[0].installed, Some(false));
        fb.release();
        // SAFETY: released from our DC above.
        unsafe { gdi::DeleteObject(font) };
    }
}
