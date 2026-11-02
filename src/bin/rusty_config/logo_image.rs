//! The RUSTY wordmark as a picture for the header, when the terminal draws pictures (the kitty
//! graphics protocol). The picture is `res/rusty-logo.png`, made by `scripts/icon/gen_logo.rs`:
//! it is sent once as PNG and placed over the cells of the text wordmark, so the header keeps
//! its size. Whether the terminal draws pictures is read from `RUSTY_GRAPHICS` (set by Rusty in
//! the sessions it starts), else from a kitty query that is answered before the DA1 reply.

use super::screen::Rect;
use rterm::core::graphics::base64;
use std::fmt::Write as _;

/// The wordmark: 624 x 224 pixels, an indexed PNG of about 12 KB.
pub const PNG: &[u8] = include_bytes!("../../../res/rusty-logo.png");
/// Id of the picture in the terminal: it is sent once, then placed and removed by id.
const ID: u32 = 7;
/// Base64 characters per escape sequence (a multiple of 4, as the protocol asks).
const CHUNK: usize = 4096;
/// A one-pixel kitty query, then DA1 (every terminal answers DA1, so the wait ends there).
pub const QUERY: &[u8] = b"\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\\x1b[c";

/// Sends the picture: PNG (`f=100`) in chunks, stored but not shown, with no replies (`q=2`).
pub fn transmit() -> String {
    let encoded = base64::encode(PNG);
    let chunks: Vec<&str> = encoded
        .as_bytes()
        .chunks(CHUNK)
        .filter_map(|c| std::str::from_utf8(c).ok())
        .collect();
    let mut out = String::new();
    for (i, chunk) in chunks.iter().enumerate() {
        let more = u8::from(i + 1 < chunks.len());
        let head = if i == 0 {
            format!("a=t,f=100,i={ID},q=2,")
        } else {
            String::new()
        };
        let _ = write!(out, "\x1b_G{head}m={more};{chunk}\x1b\\");
    }
    out
}

/// Shows the picture over `area` (in cells). The cursor goes to its top left and stays there.
pub fn place(area: Rect) -> String {
    format!(
        "\x1b[{};{}H\x1b_Ga=p,i={ID},p=1,c={},r={},C=1,q=2\x1b\\",
        area.y + 1,
        area.x + 1,
        area.w,
        area.h
    )
}

/// Takes the picture off the screen (its data stays in the terminal).
pub fn remove() -> String {
    format!("\x1b_Ga=d,d=i,i={ID},q=2\x1b\\")
}

/// Takes every placement off the screen, for a full repaint.
pub const REMOVE_ALL: &str = "\x1b_Ga=d,d=a,q=2\x1b\\";

/// What `RUSTY_GRAPHICS` says: `Some(true)` for `1`, `Some(false)` for `0`, `None` otherwise.
pub fn from_env(value: Option<&str>) -> Option<bool> {
    match value.map(str::trim) {
        Some("1") => Some(true),
        Some("0") => Some(false),
        _ => None,
    }
}

/// Whether the reply to [`QUERY`] says that pictures work (the terminal answers `OK`).
pub fn query_ok(reply: &[u8]) -> bool {
    reply.windows(8).any(|w| w == b"Gi=31;OK")
}

/// Whether the reply holds the DA1 answer `CSI ? ... c`. The ESC may be lost on the way (console
/// input), so the match starts at `[?`.
pub fn query_done(reply: &[u8]) -> bool {
    let Some(at) = reply.windows(2).position(|w| w == b"[?") else {
        return false;
    };
    for &b in &reply[at + 2..] {
        match b {
            b'0'..=b'9' | b';' => {}
            b'c' => return true,
            _ => return false,
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use rterm::core::graphics::png;

    #[test]
    fn the_picture_is_a_decodable_png_of_the_header_shape() {
        assert!(PNG.len() <= 12 * 1024, "{} bytes", PNG.len());
        let image = png::decode(PNG, 1 << 22).expect("a valid PNG");
        assert_eq!((image.width, image.height), (624, 224));
        // 39 x 7 cells of 16 x 32 pixels (a cell is twice as tall as it is wide).
        assert_eq!(image.width * 14, image.height * 39);
    }

    #[test]
    fn transmit_sends_png_in_chunks_with_more_flags() {
        let text = transmit();
        assert!(text.starts_with("\x1b_Ga=t,f=100,i=7,q=2,m="), "{text:.40}");
        let parts: Vec<&str> = text.split("\x1b\\").filter(|s| !s.is_empty()).collect();
        assert!(parts.len() >= 2, "{} chunks", parts.len());
        for (i, part) in parts.iter().enumerate() {
            let last = i + 1 == parts.len();
            let want = if last { "m=0;" } else { "m=1;" };
            assert!(part.contains(want), "chunk {i}: {part:.30}");
            let payload = part.split_once(';').map(|(_, p)| p).unwrap_or("");
            assert!((payload.len() <= CHUNK && payload.len() % 4 == 0) || last);
        }
        // The payload is the PNG itself.
        let joined: String = parts
            .iter()
            .map(|p| p.split_once(';').map(|(_, d)| d).unwrap_or(""))
            .collect();
        assert_eq!(joined, base64::encode(PNG));
    }

    #[test]
    fn place_and_remove_use_the_picture_id_and_the_cell_area() {
        let area = Rect::new(2, 0, 39, 7);
        assert_eq!(
            place(area),
            "\x1b[1;3H\x1b_Ga=p,i=7,p=1,c=39,r=7,C=1,q=2\x1b\\"
        );
        assert_eq!(remove(), "\x1b_Ga=d,d=i,i=7,q=2\x1b\\");
        assert_eq!(REMOVE_ALL, "\x1b_Ga=d,d=a,q=2\x1b\\");
    }

    #[test]
    fn the_environment_decides_only_for_0_and_1() {
        assert_eq!(from_env(Some("1")), Some(true));
        assert_eq!(from_env(Some(" 0 ")), Some(false));
        assert_eq!(from_env(Some("yes")), None);
        assert_eq!(from_env(None), None);
    }

    #[test]
    fn the_query_reply_is_recognised_with_or_without_escapes() {
        let ok = b"\x1b_Gi=31;OK\x1b\\\x1b[?62;4;22c";
        assert!(query_ok(ok));
        assert!(query_done(ok));
        // Console input may have dropped the ESC characters.
        assert!(query_ok(b"_Gi=31;OK\\[?62;22c"));
        assert!(query_done(b"[?62;22c"));
        // A terminal without pictures answers DA1 only.
        let plain = b"\x1b[?62;22c";
        assert!(!query_ok(plain));
        assert!(query_done(plain));
        // Not yet complete: the DA1 answer is still coming.
        assert!(!query_done(b"\x1b_Gi=31;OK\x1b\\\x1b[?62;4"));
        assert!(!query_done(b"\x1b_Gi=31;OK\x1b\\"));
    }
}
