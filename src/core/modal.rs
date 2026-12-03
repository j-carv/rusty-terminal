//! The contract between `rterm.exe` and `rusty_ui.dll` (docs/MODAL-UI.md), as pure rules: the
//! action records the DLL queues, the notice kinds the host sends back, and the geometry of the
//! panel the settings modal is drawn in. The DLL's side is `ui::host`; the window's side is
//! `platform/window/modal.rs`.
//!
//! Actions are records `kind (u8) | length (u32, little endian) | payload`:
//!
//! * [`ACTION_CHANGED`]: a committed change; the payload is the whole new config text. The host
//!   parses it, applies it at once, and writes the file after a short pause (the DLL never writes).
//! * [`ACTION_CLOSE`]: the app wants to close (Esc, or Ctrl+C). Changes are already applied.
//! * [`ACTION_WAKE`]: the next frame is due in this many milliseconds, or [`NO_WAKE`] for none.
//! * [`ACTION_FLUSH`]: write the pending text now (Ctrl+S).
//! * [`ACTION_REVERT`]: restore the text the session was opened with (F5); the host sends it back.
//! * [`ACTION_PICK`]: the command palette's answer; the payload is the place (u32, little endian)
//!   of the row to run, in the list the host opened the palette with. A close follows it.

use super::chrome::{body_rect, ChromeMetrics};
use super::layout::Rect;

pub const ACTION_CHANGED: u8 = 1;
pub const ACTION_CLOSE: u8 = 2;
pub const ACTION_WAKE: u8 = 3;
pub const ACTION_FLUSH: u8 = 4;
pub const ACTION_REVERT: u8 = 5;
pub const ACTION_PICK: u8 = 6;
/// The payload of [`ACTION_WAKE`] when no wake-up is needed.
pub const NO_WAKE: u32 = u32::MAX;

/// Kinds of a notice the host sends to the app (`ru_notice`): shown as a toast in that colour.
pub const NOTICE_OK: u32 = 0;
pub const NOTICE_WARN: u32 = 1;
pub const NOTICE_ERR: u32 = 2;

/// `flags` bit of `ru_open`: the host draws pictures, so the header logo may be one.
pub const FLAG_PICTURES: u32 = 1;
/// `flags` bit of `ru_open`: the session is the command palette, and the text handed in is its
/// list of rows (`core::commands::encode`) instead of a config file.
pub const FLAG_COMMANDS: u32 = 2;

/// The panel never grows past this many cells (the settings screens are laid out for it).
pub const MAX_COLS: usize = 100;
pub const MAX_ROWS: usize = 34;
/// The command palette is smaller, and sits near the top of the body.
pub const COMMANDS_COLS: usize = 72;
pub const COMMANDS_ROWS: usize = 18;
/// Free cells kept between the panel and the edge of the body, on each side.
pub const MARGIN_COLS: u32 = 3;
pub const MARGIN_ROWS: u32 = 2;

/// Appends one action record.
pub fn push_action(out: &mut Vec<u8>, kind: u8, payload: &[u8]) {
    out.push(kind);
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(payload);
}

/// Splits an action list into `(kind, payload)` records; `None` when it is malformed.
pub fn records(mut bytes: &[u8]) -> Option<Vec<(u8, &[u8])>> {
    let mut out = Vec::new();
    while !bytes.is_empty() {
        let head = bytes.get(..5)?;
        let len = u32::from_le_bytes([head[1], head[2], head[3], head[4]]) as usize;
        let payload = bytes.get(5..5usize.checked_add(len)?)?;
        out.push((head[0], payload));
        bytes = &bytes[5 + len..];
    }
    Some(out)
}

/// Where the panel goes: its rectangle in pixels and its size in cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PanelLayout {
    pub outer: Rect,
    pub cols: usize,
    pub rows: usize,
}

/// The area the settings modal darkens, in client pixels: the body (everything under the tab
/// strip, the window padding included). The strip stays bright: it is the window's chrome.
/// Both the shade and the wipe that undoes it use this rectangle, so they cannot disagree.
pub fn backdrop_rect(client_w: u32, client_h: u32, m: &ChromeMetrics) -> Rect {
    body_rect(client_w, client_h, m)
}

/// The panel for a client area of `client_w` x `client_h` pixels, with the chrome sizes `m` and a
/// cell of `cell_w` x `cell_h` pixels. Every number is in physical pixels at the window's DPI:
/// `m` must be [`ChromeMetrics::scaled`] to that DPI and the cell must be measured at it.
pub fn panel_in_client(
    client_w: u32,
    client_h: u32,
    m: &ChromeMetrics,
    cell_w: u32,
    cell_h: u32,
) -> Option<PanelLayout> {
    panel_layout(backdrop_rect(client_w, client_h, m), cell_w, cell_h)
}

/// The panel centred in `body` (the area under the tab strip), at most [`MAX_COLS`] by
/// [`MAX_ROWS`] cells and never smaller than 2 x 1. `None` when a cell has no size.
pub fn panel_layout(body: Rect, cell_w: u32, cell_h: u32) -> Option<PanelLayout> {
    if cell_w == 0 || cell_h == 0 {
        return None;
    }
    let fit_cols = (body.w / cell_w).saturating_sub(2 * MARGIN_COLS);
    let fit_rows = (body.h / cell_h).saturating_sub(2 * MARGIN_ROWS);
    let cols = (fit_cols as usize).clamp(2, MAX_COLS);
    let rows = (fit_rows as usize).clamp(1, MAX_ROWS);
    let w = cols as u32 * cell_w;
    let h = rows as u32 * cell_h;
    let outer = Rect {
        x: body.x + body.w.saturating_sub(w) / 2,
        y: body.y + body.h.saturating_sub(h) / 2,
        w,
        h,
    };
    Some(PanelLayout { outer, cols, rows })
}

/// The command palette's panel in `body`: centred across, [`MARGIN_ROWS`] cells from the top, at
/// most [`COMMANDS_COLS`] by [`COMMANDS_ROWS`] cells. `None` when a cell has no size.
pub fn commands_layout(body: Rect, cell_w: u32, cell_h: u32) -> Option<PanelLayout> {
    let full = panel_layout(body, cell_w, cell_h)?;
    let cols = full.cols.min(COMMANDS_COLS);
    let rows = full.rows.min(COMMANDS_ROWS);
    let w = cols as u32 * cell_w;
    let top = (MARGIN_ROWS * cell_h).min(body.h.saturating_sub(rows as u32 * cell_h) / 2);
    let outer = Rect {
        x: body.x + body.w.saturating_sub(w) / 2,
        y: body.y + top,
        w,
        h: rows as u32 * cell_h,
    };
    Some(PanelLayout { outer, cols, rows })
}

/// The cell under the pixel `(x, y)` of the panel, 0-based and clamped to the panel.
pub fn panel_cell(panel: &PanelLayout, cell_w: u32, cell_h: u32, x: u32, y: u32) -> (u32, u32) {
    let col = x.saturating_sub(panel.outer.x) / cell_w.max(1);
    let row = y.saturating_sub(panel.outer.y) / cell_h.max(1);
    (
        col.min(panel.cols as u32 - 1),
        row.min(panel.rows as u32 - 1),
    )
}

/// Whether the pixel `(x, y)` is inside the panel.
pub fn panel_contains(panel: &PanelLayout, x: u32, y: u32) -> bool {
    let r = panel.outer;
    x >= r.x && y >= r.y && x < r.x + r.w && y < r.y + r.h
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::chrome::content_rect;

    fn body(w: u32, h: u32) -> Rect {
        Rect { x: 0, y: 30, w, h }
    }

    #[test]
    fn the_command_palette_is_near_the_top_centred_and_fits_small_windows() {
        let p = commands_layout(body(1000, 700), 8, 16).unwrap();
        assert_eq!((p.cols, p.rows), (COMMANDS_COLS, COMMANDS_ROWS));
        assert_eq!(p.outer.x, (1000 - 72 * 8) / 2);
        assert_eq!(p.outer.y, 30 + 2 * 16);
        // A small window: the palette shrinks with the settings panel's rules and stays inside.
        let p = commands_layout(body(320, 160), 8, 16).unwrap();
        assert!(p.cols <= 320 / 8 && p.rows <= 160 / 16);
        assert!(p.outer.y >= 30 && p.outer.y + p.outer.h <= 30 + 160);
        assert_eq!(commands_layout(body(320, 160), 0, 16), None);
    }

    #[test]
    fn records_round_trip_and_reject_truncation() {
        let mut out = Vec::new();
        push_action(&mut out, ACTION_CHANGED, b"abc");
        push_action(&mut out, ACTION_CLOSE, &[]);
        let got = records(&out).unwrap();
        assert_eq!(
            got,
            vec![(ACTION_CHANGED, &b"abc"[..]), (ACTION_CLOSE, &[][..])]
        );
        // A cut inside a record is malformed; a cut between records keeps the whole ones.
        for cut in 0..out.len() {
            let whole = records(&out[..cut]);
            assert!(whole.is_none_or(|r| r.len() < 2), "cut at {cut}");
        }
    }

    #[test]
    fn a_length_past_the_end_is_malformed_not_a_panic() {
        assert!(records(&[1, 0xff, 0xff, 0xff, 0x7f, 1]).is_none());
        assert!(records(&[1, 0xff, 0xff, 0xff, 0xff]).is_none());
    }

    #[test]
    fn the_panel_is_centred_and_capped() {
        let p = panel_layout(body(1000, 600), 10, 20).unwrap();
        assert_eq!((p.cols, p.rows), (94, 26));
        assert_eq!(p.outer.w, 940);
        assert_eq!(p.outer.x, 30);
        assert_eq!(p.outer.y, 30 + 40);
        let big = panel_layout(body(5000, 5000), 10, 20).unwrap();
        assert_eq!((big.cols, big.rows), (MAX_COLS, MAX_ROWS));
    }

    #[test]
    fn a_tiny_body_still_gets_a_panel_and_a_missing_cell_size_none() {
        let p = panel_layout(body(5, 5), 10, 20).unwrap();
        assert_eq!((p.cols, p.rows), (2, 1));
        assert!(panel_layout(body(100, 100), 0, 20).is_none());
    }

    /// Chrome and cell of a window at `dpi` the way the platform layer makes them: the 96 DPI
    /// metrics scaled, and a cell of 10 x 18 px at 96 DPI scaled the same way.
    fn at_dpi(dpi: u32) -> (ChromeMetrics, u32, u32) {
        let m = ChromeMetrics::default().with_padding(8).scaled(dpi);
        let scale = |v: u32| (v * dpi + 48) / 96;
        (m, scale(10), scale(18))
    }

    #[test]
    fn the_panel_is_centred_in_the_body_at_every_scale() {
        // 100 %, 125 %, 150 % and 200 %, with odd client sizes so the leftover pixels are odd.
        for dpi in [96, 120, 144, 192] {
            let (m, cw, ch) = at_dpi(dpi);
            for (w, h) in [
                (1017, 589),
                (1281, 801),
                (800, 600),
                (1366, 768),
                (1290, 811),
            ] {
                let body = backdrop_rect(w, h, &m);
                assert_eq!(
                    (body.x, body.y, body.w, body.h),
                    (0, m.strip_h, w, h - m.strip_h)
                );
                let p = panel_in_client(w, h, &m, cw, ch).unwrap();
                let r = p.outer;
                assert_eq!(
                    (r.w, r.h),
                    (p.cols as u32 * cw, p.rows as u32 * ch),
                    "{dpi} {w}x{h}"
                );
                // Left and right gaps (and top and bottom) differ by at most the odd pixel.
                let (left, right) = (r.x - body.x, body.x + body.w - (r.x + r.w));
                let (top, bottom) = (r.y - body.y, body.y + body.h - (r.y + r.h));
                assert!(left.abs_diff(right) <= 1, "{dpi} {w}x{h}: {left} {right}");
                assert!(top.abs_diff(bottom) <= 1, "{dpi} {w}x{h}: {top} {bottom}");
            }
        }
    }

    #[test]
    fn the_panel_stays_inside_the_content_area_at_every_scale() {
        for dpi in [96, 120, 144, 192] {
            let (m, cw, ch) = at_dpi(dpi);
            let (w, h) = (1280, 800);
            let content = content_rect(w, h, &m);
            let p = panel_in_client(w, h, &m, cw, ch).unwrap();
            let r = p.outer;
            assert!(
                r.x >= content.x && r.x + r.w <= content.x + content.w,
                "{dpi}"
            );
            assert!(
                r.y >= content.y && r.y + r.h <= content.y + content.h,
                "{dpi}"
            );
            // The strip is never covered: the panel starts under it.
            assert!(r.y >= m.strip_h, "{dpi}");
        }
    }

    #[test]
    fn scaled_cells_give_the_same_cell_count_at_the_same_scale() {
        // The same window at 96 and 192 DPI holds the same number of cells in the same client
        // area when the client is the scaled size of the 96 DPI one: no unit mixing.
        let (m96, cw96, ch96) = at_dpi(96);
        let (m192, cw192, ch192) = at_dpi(192);
        let p96 = panel_in_client(1016, 588, &m96, cw96, ch96).unwrap();
        let p192 = panel_in_client(2032, 1176, &m192, cw192, ch192).unwrap();
        assert_eq!((p96.cols, p96.rows), (p192.cols, p192.rows));
        assert_eq!(p192.outer.w, 2 * p96.outer.w);
        assert_eq!(p192.outer.h, 2 * p96.outer.h);
    }

    #[test]
    fn a_window_too_small_for_the_panel_clamps_it_to_its_minimum() {
        // Padding and strip leave no room at 200 %: the panel keeps its 2 x 1 cells.
        let (m, cw, ch) = at_dpi(192);
        let p = panel_in_client(60, 40, &m, cw, ch).unwrap();
        assert_eq!((p.cols, p.rows), (2, 1));
        assert!(panel_in_client(60, 40, &m, 0, ch).is_none());
    }

    #[test]
    fn cells_and_containment_follow_the_panel() {
        let p = panel_layout(body(1000, 600), 10, 20).unwrap();
        assert!(panel_contains(&p, p.outer.x, p.outer.y));
        assert!(!panel_contains(&p, p.outer.x - 1, p.outer.y));
        assert!(!panel_contains(&p, p.outer.x + p.outer.w, p.outer.y));
        assert_eq!(
            panel_cell(&p, 10, 20, p.outer.x + 25, p.outer.y + 45),
            (2, 2)
        );
        assert_eq!(panel_cell(&p, 10, 20, 0, 0), (0, 0));
    }
}
