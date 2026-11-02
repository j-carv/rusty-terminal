//! Where everything goes for a given terminal size. Pure arithmetic.
//!
//! ```text
//! tall + wide (>= 24 rows, >= 80 cols)        short or narrow (>= 18 rows, >= 60 cols)
//!   (blank)                                      header, one line
//!   wordmark + title (3 rows)                    category tabs   (only when narrow)
//!   banner (warnings)                            panel
//!   sidebar | panel                              status line
//!   status line (unsaved mark, `? help`)
//! ```

use super::screen::Rect;

/// Smallest size the UI is laid out for.
pub const MIN_SIZE: (usize, usize) = (60, 18);
/// Columns of the sidebar, margins included on the left only.
const SIDEBAR_W: usize = 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    /// Narrow: no sidebar, a one-line category selector instead.
    pub compact: bool,
    /// Tall: the 3-row wordmark header, a banner row and padding.
    pub tall: bool,
    pub header: Rect,
    pub banner: Option<Rect>,
    pub sidebar: Option<Rect>,
    pub tabs: Option<Rect>,
    /// The main panel with its border.
    pub panel: Rect,
    /// Rows of settings inside the panel.
    pub list: Rect,
    /// Bottom of the panel: a divider row and one line of description.
    pub detail: Rect,
    pub status: Rect,
}

/// Rows between settings: 2 (a blank row between them) when every setting still fits, else 1.
pub fn row_step(list_h: usize, count: usize) -> usize {
    if count > 1 && 2 * count - 1 <= list_h {
        2
    } else {
        1
    }
}

/// The layout for `w` x `h`, or `None` below [`MIN_SIZE`].
pub fn compute(w: usize, h: usize) -> Option<Layout> {
    if w < MIN_SIZE.0 || h < MIN_SIZE.1 {
        return None;
    }
    let compact = w < 80;
    let tall = h >= 24;
    let (header, banner, mut body_y) = if tall {
        (Rect::new(0, 1, w, 3), Some(Rect::new(0, 4, w, 1)), 5)
    } else {
        (Rect::new(0, 0, w, 1), None, 1)
    };
    let tabs = compact.then(|| Rect::new(0, body_y, w, 1));
    if compact {
        body_y += 1;
    }
    let status = Rect::new(0, h - 1, w, 1);
    let body_h = h - 1 - body_y;
    let (sidebar, panel) = if compact {
        (None, Rect::new(1, body_y, w - 2, body_h))
    } else {
        (
            Some(Rect::new(1, body_y, SIDEBAR_W, body_h)),
            Rect::new(SIDEBAR_W + 2, body_y, w - SIDEBAR_W - 3, body_h),
        )
    };
    let inner = panel.inset(1, 1);
    // A divider and one line: the description of the focused setting.
    let detail_h = 2;
    let top_pad = usize::from(tall);
    let list = Rect::new(
        inner.x,
        inner.y + top_pad,
        inner.w,
        inner.h - detail_h - top_pad,
    );
    let detail = Rect::new(panel.x, inner.bottom() - detail_h, panel.w, detail_h);
    Some(Layout {
        compact,
        tall,
        header,
        banner,
        sidebar,
        tabs,
        panel,
        list,
        detail,
        status,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_lists_get_a_blank_row_between_settings() {
        assert_eq!(row_step(19, 5), 2);
        assert_eq!(row_step(19, 10), 2);
        assert_eq!(row_step(19, 11), 1);
        assert_eq!(row_step(19, 1), 1);
        assert_eq!(row_step(11, 7), 1);
        assert_eq!(row_step(11, 6), 2);
    }

    #[test]
    fn too_small_has_no_layout() {
        assert!(compute(59, 30).is_none());
        assert!(compute(100, 17).is_none());
        assert!(compute(60, 18).is_some());
    }

    #[test]
    fn wide_and_tall_has_a_sidebar_and_the_big_header() {
        let l = compute(100, 30).unwrap();
        assert!(!l.compact && l.tall);
        assert_eq!(l.header, Rect::new(0, 1, 100, 3));
        assert_eq!(l.sidebar, Some(Rect::new(1, 5, 24, 24)));
        assert_eq!(l.panel, Rect::new(26, 5, 73, 24));
        assert_eq!(l.status, Rect::new(0, 29, 100, 1));
        assert_eq!(l.tabs, None);
        // 24 rows of panel: border, padding, rows, divider, description, border.
        assert_eq!(l.list.h, 19);
        assert_eq!(l.detail.bottom() + 1, l.panel.bottom());
        assert_eq!(l.list.bottom() + l.detail.h, l.panel.bottom() - 1);
    }

    #[test]
    fn small_and_narrow_collapses_the_sidebar_into_tabs() {
        let l = compute(60, 18).unwrap();
        assert!(l.compact && !l.tall);
        assert_eq!(l.sidebar, None);
        assert_eq!(l.tabs, Some(Rect::new(0, 1, 60, 1)));
        assert_eq!(l.panel, Rect::new(1, 2, 58, 15));
        assert_eq!(l.list.h, 11);
        assert_eq!(l.banner, None);
    }

    #[test]
    fn nothing_overlaps_and_everything_fits_in_every_size() {
        for w in 60..=140 {
            for h in 18..=40 {
                let l = compute(w, h).unwrap();
                for r in [l.header, l.panel, l.list, l.detail, l.status] {
                    assert!(r.right() <= w && r.bottom() <= h, "{w}x{h} {r:?}");
                }
                assert!(l.list.bottom() <= l.detail.y, "{w}x{h}");
                assert!(l.panel.bottom() <= l.status.y, "{w}x{h}");
                assert!(l.list.h >= 8, "{w}x{h}");
                if let Some(s) = l.sidebar {
                    assert!(s.right() < l.panel.x, "{w}x{h}");
                }
            }
        }
    }
}
