//! gdi32 declarations used by the renderer (x64 layouts, as in the Windows SDK headers).

use super::user32::{Hdc, Rect};
use std::ffi::c_void;

pub type Hgdiobj = *mut c_void;
pub type Hbitmap = *mut c_void;
pub type Hfont = *mut c_void;
pub type Colorref = u32;

pub const SRCCOPY: u32 = 0x00CC_0020;
pub const ETO_OPAQUE: u32 = 0x0002;
pub const ETO_CLIPPED: u32 = 0x0004;
pub const TRANSPARENT: i32 = 1;
pub const OPAQUE: i32 = 2;
pub const FW_NORMAL: i32 = 400;
pub const FW_BOLD: i32 = 700;
pub const DEFAULT_CHARSET: u8 = 1;
pub const OUT_TT_PRECIS: u8 = 4;
pub const CLIP_DEFAULT_PRECIS: u8 = 0;
pub const NONANTIALIASED_QUALITY: u8 = 3;
pub const ANTIALIASED_QUALITY: u8 = 4;
pub const CLEARTYPE_QUALITY: u8 = 5;
pub const FIXED_PITCH: u8 = 1;
pub const FF_MODERN: u8 = 0x30;
pub const LOGPIXELSX: i32 = 88;
pub const LF_FACESIZE: usize = 32;
pub const BI_RGB: u32 = 0;
pub const DIB_RGB_COLORS: u32 = 0;
pub const SYSTEM_FIXED_FONT: i32 = 16;
pub const GGI_MARK_NONEXISTING_GLYPHS: u32 = 1;
pub const GDI_ERROR: u32 = 0xFFFF_FFFF;

/// `RGB(r, g, b)` as a COLORREF (`0x00BBGGRR`).
pub const fn rgb(r: u8, g: u8, b: u8) -> Colorref {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct LogFontW {
    pub height: i32,
    pub width: i32,
    pub escapement: i32,
    pub orientation: i32,
    pub weight: i32,
    pub italic: u8,
    pub underline: u8,
    pub strike_out: u8,
    pub char_set: u8,
    pub out_precision: u8,
    pub clip_precision: u8,
    pub quality: u8,
    pub pitch_and_family: u8,
    pub face_name: [u16; LF_FACESIZE],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct TextMetricW {
    pub height: i32,
    pub ascent: i32,
    pub descent: i32,
    pub internal_leading: i32,
    pub external_leading: i32,
    pub ave_char_width: i32,
    pub max_char_width: i32,
    pub weight: i32,
    pub overhang: i32,
    pub digitized_aspect_x: i32,
    pub digitized_aspect_y: i32,
    pub first_char: u16,
    pub last_char: u16,
    pub default_char: u16,
    pub break_char: u16,
    pub italic: u8,
    pub underlined: u8,
    pub struck_out: u8,
    pub pitch_and_family: u8,
    pub char_set: u8,
}

/// `ENUMLOGFONTEXW`, as passed to `EnumFontFamiliesExW` callbacks.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct EnumLogFontExW {
    pub log_font: LogFontW,
    pub full_name: [u16; 64],
    pub style: [u16; LF_FACESIZE],
    pub script: [u16; LF_FACESIZE],
}

/// `ABC`: left bearing, ink width and right bearing of a glyph.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Abc {
    pub a: i32,
    pub b: u32,
    pub c: i32,
}

/// `FONTENUMPROCW`; the second argument (a `NEWTEXTMETRICEXW`) is never read here.
pub type FontEnumProc =
    unsafe extern "system" fn(*const EnumLogFontExW, *const c_void, u32, isize) -> i32;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Size {
    pub cx: i32,
    pub cy: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct BitmapInfoHeader {
    pub size: u32,
    pub width: i32,
    pub height: i32,
    pub planes: u16,
    pub bit_count: u16,
    pub compression: u32,
    pub size_image: u32,
    pub x_pels_per_meter: i32,
    pub y_pels_per_meter: i32,
    pub clr_used: u32,
    pub clr_important: u32,
}

/// `BITMAPINFO` for the true-color DIBs used here (the color table is empty).
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct BitmapInfo {
    pub header: BitmapInfoHeader,
    pub colors: [u32; 1],
}

#[link(name = "gdi32")]
extern "system" {
    pub fn CreateCompatibleDC(dc: Hdc) -> Hdc;
    pub fn CreateCompatibleBitmap(dc: Hdc, width: i32, height: i32) -> Hbitmap;
    pub fn CreateDIBSection(
        dc: Hdc,
        info: *const BitmapInfo,
        usage: u32,
        bits: *mut *mut c_void,
        section: *mut c_void,
        offset: u32,
    ) -> Hbitmap;
    pub fn SelectObject(dc: Hdc, object: Hgdiobj) -> Hgdiobj;
    pub fn DeleteObject(object: Hgdiobj) -> i32;
    pub fn DeleteDC(dc: Hdc) -> i32;
    pub fn BitBlt(
        dest: Hdc,
        x: i32,
        y: i32,
        cx: i32,
        cy: i32,
        src: Hdc,
        sx: i32,
        sy: i32,
        rop: u32,
    ) -> i32;
    pub fn ExtTextOutW(
        dc: Hdc,
        x: i32,
        y: i32,
        options: u32,
        rect: *const Rect,
        text: *const u16,
        count: u32,
        dx: *const i32,
    ) -> i32;
    pub fn CreateFontIndirectW(font: *const LogFontW) -> Hfont;
    pub fn GetTextMetricsW(dc: Hdc, metrics: *mut TextMetricW) -> i32;
    pub fn GetTextExtentPoint32W(dc: Hdc, text: *const u16, count: i32, size: *mut Size) -> i32;
    pub fn GetTextFaceW(dc: Hdc, count: i32, face: *mut u16) -> i32;
    pub fn GetFontData(dc: Hdc, table: u32, offset: u32, buf: *mut c_void, len: u32) -> u32;
    pub fn GetGlyphIndicesW(
        dc: Hdc,
        text: *const u16,
        count: i32,
        out: *mut u16,
        flags: u32,
    ) -> u32;
    pub fn GetCharABCWidthsW(dc: Hdc, first: u32, last: u32, abc: *mut Abc) -> i32;
    pub fn EnumFontFamiliesExW(
        dc: Hdc,
        filter: *const LogFontW,
        callback: FontEnumProc,
        param: isize,
        flags: u32,
    ) -> i32;
    pub fn SetTextColor(dc: Hdc, color: Colorref) -> Colorref;
    pub fn SetBkColor(dc: Hdc, color: Colorref) -> Colorref;
    pub fn SetBkMode(dc: Hdc, mode: i32) -> i32;
    pub fn GetDeviceCaps(dc: Hdc, index: i32) -> i32;
    /// The colour at a pixel of `dc` (`CLR_INVALID` when it is outside the DC). Used by the
    /// window tests that check what is on screen.
    pub fn GetPixel(dc: Hdc, x: i32, y: i32) -> Colorref;
    pub fn GdiFlush() -> i32;
    pub fn GetStockObject(object: i32) -> Hgdiobj;
    pub fn CreateSolidBrush(color: Colorref) -> Hgdiobj;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::{offset_of, size_of};

    #[test]
    fn struct_layouts_match_win64_abi() {
        assert_eq!(size_of::<LogFontW>(), 92);
        assert_eq!(offset_of!(LogFontW, italic), 20);
        assert_eq!(offset_of!(LogFontW, face_name), 28);
        assert_eq!(size_of::<TextMetricW>(), 60);
        assert_eq!(offset_of!(TextMetricW, first_char), 44);
        assert_eq!(offset_of!(TextMetricW, italic), 52);
        assert_eq!(size_of::<EnumLogFontExW>(), 348);
        assert_eq!(size_of::<Abc>(), 12);
        assert_eq!(size_of::<BitmapInfoHeader>(), 40);
        assert_eq!(size_of::<BitmapInfo>(), 44);
    }

    #[test]
    fn colorref_is_bgr() {
        assert_eq!(rgb(0x11, 0x22, 0x33), 0x0033_2211);
    }
}
