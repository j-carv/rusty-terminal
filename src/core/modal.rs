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

use super::layout::Rect;

pub const ACTION_CHANGED: u8 = 1;
pub const ACTION_CLOSE: u8 = 2;
pub const ACTION_WAKE: u8 = 3;
pub const ACTION_FLUSH: u8 = 4;
pub const ACTION_REVERT: u8 = 5;
/// The payload of [`ACTION_WAKE`] when no wake-up is needed.
pub const NO_WAKE: u32 = u32::MAX;

/// Kinds of a notice the host sends to the app (`ru_notice`): shown as a toast in that colour.
pub const NOTICE_OK: u32 = 0;
pub const NOTICE_WARN: u32 = 1;
pub const NOTICE_ERR: u32 = 2;

/// `flags` bit of `ru_open`: the host draws pictures, so the header logo may be one.
pub const FLAG_PICTURES: u32 = 1;

/// The panel never grows past this many cells (the settings screens are laid out for it).
pub const MAX_COLS: usize = 100;
pub const MAX_ROWS: usize = 34;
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

    fn body(w: u32, h: u32) -> Rect {
        Rect { x: 0, y: 30, w, h }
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
