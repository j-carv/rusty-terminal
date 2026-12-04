//! The status bar the mods share (`rusty.ui.status.*`, docs/MODS.md, 9.9): the pure parts, the
//! limits and where each segment sits. Drawing and clicks are the window's.

use super::color::ModColor;

/// The most segments one mod may have, and the widest text of one, in cells.
pub const SEGMENTS_MAX: usize = 16;
pub const TEXT_CELLS_MAX: usize = 64;
/// The longest id, in bytes, and tooltip, in characters.
pub const ID_MAX: usize = 64;
pub const TOOLTIP_MAX: usize = 200;
/// Empty cells between two segments of a side, and before the first one.
pub const GAP: usize = 2;

/// The widest icon and badge a mod may put on a tab, in cells.
pub const ICON_CELLS_MAX: usize = 2;
pub const BADGE_CELLS_MAX: usize = 4;

/// What a mod put on a tab (`rusty.ui.tab.decorate`): a colour band along its bottom edge, a
/// short icon before the title and a short badge after it. Empty text is none.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TabDecor {
    pub color: Option<ModColor>,
    pub icon: String,
    pub badge: String,
}

/// One segment of the bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    /// The mod that owns it.
    pub who: String,
    pub id: String,
    pub text: String,
    pub color: Option<ModColor>,
    /// On the right side of the bar (the left side otherwise).
    pub right: bool,
    /// The callback of the mod to run on a click (see `dll/host.rs`).
    pub callback: Option<u32>,
}

/// Where segment `index` of the list sits: its first cell and its width in cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placed {
    pub index: usize,
    pub col: usize,
    pub cells: usize,
}

/// Places the segments in a bar `cols` cells wide. The left side grows from the left edge and
/// the right side from the right edge, each in the order the segments were added; a segment
/// that does not fit in what is left is not shown.
pub fn place(segments: &[(bool, usize)], cols: usize) -> Vec<Placed> {
    let mut out = Vec::new();
    let (mut left, mut right) = (GAP, cols.saturating_sub(GAP));
    for (index, &(on_right, cells)) in segments.iter().enumerate() {
        if cells == 0 || left + cells > right {
            continue;
        }
        let col = if on_right {
            right -= cells;
            right
        } else {
            let col = left;
            left += cells + GAP;
            col
        };
        out.push(Placed { index, col, cells });
        if on_right {
            right = right.saturating_sub(GAP);
        }
    }
    out
}

/// The segment under cell `col`, if any.
pub fn at(placed: &[Placed], col: usize) -> Option<usize> {
    placed
        .iter()
        .find(|p| col >= p.col && col < p.col + p.cells)
        .map(|p| p.index)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_left_grows_from_the_left_and_the_right_from_the_right() {
        let list = [(false, 5), (true, 4), (false, 3), (true, 2)];
        let placed = place(&list, 40);
        let at = |i: usize| placed.iter().find(|p| p.index == i).map(|p| p.col);
        assert_eq!(at(0), Some(2));
        assert_eq!(at(2), Some(2 + 5 + GAP));
        assert_eq!(at(1), Some(40 - GAP - 4));
        assert_eq!(at(3), Some(40 - GAP - 4 - GAP - 2));
    }

    #[test]
    fn a_segment_that_does_not_fit_is_left_out() {
        let placed = place(&[(false, 10), (false, 20), (true, 6)], 24);
        let shown: Vec<usize> = placed.iter().map(|p| p.index).collect();
        assert_eq!(shown, [0, 2]);
        assert!(place(&[(false, 5)], 4).is_empty());
        assert!(place(&[(false, 0)], 40).is_empty());
    }

    #[test]
    fn a_cell_finds_its_segment() {
        let placed = place(&[(false, 5), (true, 4)], 40);
        assert_eq!(at(&placed, 2), Some(0));
        assert_eq!(at(&placed, 6), Some(0));
        assert_eq!(at(&placed, 7), None);
        assert_eq!(at(&placed, 34), Some(1));
        assert_eq!(at(&placed, 38), None);
    }
}
