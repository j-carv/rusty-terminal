//! Pure helpers for the mouse (M5): no Win32 calls, no `unsafe`. The window passes in the
//! system values (double-click time and distance, wheel lines per notch) and the renderer's
//! cell metrics, so every rule below is testable without a window.
//!
//! * [`CellGeometry`]: client pixel to cell, with the padding, and how far outside the grid
//!   the pointer is (for auto-scroll while dragging a selection).
//! * [`ClickTracker`]: single, double and triple clicks from the system double-click rules.
//! * [`WheelAccumulator`]: high-resolution wheels send deltas smaller than `WHEEL_DELTA`
//!   (120); partial deltas are kept until they add up to a whole line.
//! * [`wheel_target`]: where a wheel notch goes (the program, arrow keys, or the viewport).

use crate::core::grid::{MouseEncoding as GridEncoding, MouseMode};
use crate::core::input::{Button, Mods, MouseEncoding, MouseTracking};
use crate::core::selection::SelectionMode;

/// One wheel notch, in the units of `WM_MOUSEWHEEL`.
pub const WHEEL_DELTA: i32 = 120;
/// Interval of the timer that scrolls while a selection is dragged outside the window.
pub const AUTOSCROLL_MS: u32 = 50;
/// Fastest auto-scroll, in lines per tick.
const AUTOSCROLL_MAX_LINES: i32 = 10;
/// `wParam` flags of the mouse messages.
const MK_SHIFT: usize = 0x0004;
const MK_CONTROL: usize = 0x0008;

// ------------------------------------------------------------------------ message words ---

/// Client position packed in the `lParam` of a mouse message (two signed 16-bit values: the
/// pointer can be outside the window while it is captured).
pub fn point_from_lparam(lparam: isize) -> (i32, i32) {
    let bits = lparam as u32;
    (
        i32::from(bits as u16 as i16),
        i32::from((bits >> 16) as u16 as i16),
    )
}

/// Wheel delta in the high word of `wParam` (signed).
pub fn wheel_delta(wparam: usize) -> i32 {
    i32::from((wparam >> 16) as u16 as i16)
}

/// Shift and Ctrl as the mouse message reports them (`MK_SHIFT`, `MK_CONTROL`). Alt is not
/// in the message; the caller adds it from the key state.
pub fn mods_from_wparam(wparam: usize) -> Mods {
    Mods {
        shift: wparam & MK_SHIFT != 0,
        ctrl: wparam & MK_CONTROL != 0,
        ..Mods::NONE
    }
}

// ------------------------------------------------------------------------- program modes ---

/// The grid's mouse tracking mode in the input encoder's terms.
pub fn tracking_from_grid(mode: MouseMode) -> MouseTracking {
    match mode {
        MouseMode::Off => MouseTracking::Off,
        MouseMode::X10 => MouseTracking::X10,
        MouseMode::Normal => MouseTracking::Normal,
        MouseMode::Button => MouseTracking::ButtonEvent,
        MouseMode::Any => MouseTracking::AnyEvent,
    }
}

/// The grid's mouse encoding in the input encoder's terms. The encoder has no urxvt (1015)
/// format, so that one falls back to the default encoding.
pub fn encoding_from_grid(encoding: GridEncoding) -> MouseEncoding {
    match encoding {
        GridEncoding::X10 | GridEncoding::Urxvt => MouseEncoding::Default,
        GridEncoding::Utf8 => MouseEncoding::Utf8,
        GridEncoding::Sgr => MouseEncoding::Sgr,
    }
}

// ----------------------------------------------------------------------------- geometry ---

/// The cell grid as the renderer lays it out in the client area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellGeometry {
    /// Client position of the grid's top-left corner (padding and title strip).
    pub origin: (i32, i32),
    pub cell_w: i32,
    pub cell_h: i32,
    pub cols: usize,
    pub rows: usize,
}

impl CellGeometry {
    /// Cell `(col, row)` under the client pixel `(x, y)`; positions outside the grid (the
    /// padding, or beyond the window while the pointer is captured) clamp to the nearest cell.
    pub fn cell_at(&self, x: i32, y: i32) -> (usize, usize) {
        let col = (x - self.origin.0).div_euclid(self.cell_w.max(1));
        let row = (y - self.origin.1).div_euclid(self.cell_h.max(1));
        (
            col.clamp(0, self.cols.saturating_sub(1) as i32) as usize,
            row.clamp(0, self.rows.saturating_sub(1) as i32) as usize,
        )
    }

    /// Pixel position inside the grid area (padding removed, never negative), for the
    /// pixel-precise mouse encoding.
    pub fn grid_pixel(&self, x: i32, y: i32) -> (u32, u32) {
        let w = self.cols as i32 * self.cell_w;
        let h = self.rows as i32 * self.cell_h;
        (
            (x - self.origin.0).clamp(0, (w - 1).max(0)) as u32,
            (y - self.origin.1).clamp(0, (h - 1).max(0)) as u32,
        )
    }

    /// How far `y` is outside the rows: negative above the first row, positive below the last,
    /// zero inside. The padding counts as inside.
    pub fn vertical_overshoot(&self, y: i32) -> i32 {
        let top = self.origin.1;
        let bottom = self.origin.1 + self.rows as i32 * self.cell_h;
        if y < top {
            y - top
        } else if y >= bottom {
            y - bottom + 1
        } else {
            0
        }
    }
}

/// Lines to scroll per auto-scroll tick when the pointer is `overshoot` pixels outside the
/// grid (see [`CellGeometry::vertical_overshoot`]): one line right outside, one more for every
/// cell of distance, at most [`AUTOSCROLL_MAX_LINES`]. Positive scrolls toward older lines
/// (the pointer is above the window).
pub fn autoscroll_lines(overshoot: i32, cell_h: i32) -> isize {
    if overshoot == 0 {
        return 0;
    }
    let cells = overshoot.abs() / cell_h.max(1);
    let lines = (1 + cells).min(AUTOSCROLL_MAX_LINES) as isize;
    if overshoot < 0 {
        lines
    } else {
        -lines
    }
}

// ------------------------------------------------------------------------------- clicks ---

/// The system's double-click rules: `GetDoubleClickTime` and `SM_CXDOUBLECLK` /
/// `SM_CYDOUBLECLK` (the full width and height of the rectangle around the first click).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClickLimits {
    pub time_ms: u32,
    pub width: i32,
    pub height: i32,
}

impl Default for ClickLimits {
    /// The Windows defaults: 500 ms and 4 x 4 pixels.
    fn default() -> Self {
        ClickLimits {
            time_ms: 500,
            width: 4,
            height: 4,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct LastClick {
    time: u32,
    x: i32,
    y: i32,
    count: u8,
    button: Button,
}

/// Counts consecutive clicks: 1, 2, 3, then 1 again.
#[derive(Clone, Copy, Debug, Default)]
pub struct ClickTracker {
    last: Option<LastClick>,
}

impl ClickTracker {
    /// Registers a button press at client `(x, y)` at message time `time` (milliseconds, the
    /// 32-bit tick count that wraps) and returns its click count. A click continues the
    /// series when it is the same button, within the time and inside the rectangle of the
    /// previous click.
    pub fn click(&mut self, time: u32, x: i32, y: i32, button: Button, limits: ClickLimits) -> u8 {
        let count = match self.last {
            Some(last)
                if last.button == button
                    && time.wrapping_sub(last.time) <= limits.time_ms
                    && (x - last.x).abs() <= limits.width / 2
                    && (y - last.y).abs() <= limits.height / 2 =>
            {
                last.count % 3 + 1
            }
            _ => 1,
        };
        self.last = Some(LastClick {
            time,
            x,
            y,
            count,
            button,
        });
        count
    }

    /// Forgets the series (the next click counts as the first).
    pub fn reset(&mut self) {
        self.last = None;
    }
}

/// Selection mode of a press: one click selects characters (a rectangle with Alt), two a
/// word, three a line.
pub fn selection_mode(count: u8, alt: bool) -> SelectionMode {
    match count {
        0 | 1 if alt => SelectionMode::Block,
        0 | 1 => SelectionMode::Simple,
        2 => SelectionMode::Word,
        _ => SelectionMode::Line,
    }
}

// -------------------------------------------------------------------------------- wheel ---

/// Turns wheel deltas into whole lines (or notches), keeping what is left over.
#[derive(Clone, Copy, Debug, Default)]
pub struct WheelAccumulator {
    /// Delta times lines per notch that has not added up to a whole line yet (in 1/120 line).
    rest: i64,
}

impl WheelAccumulator {
    /// Adds a wheel `delta` (positive = away from the user = scroll up) worth `per_notch`
    /// lines per `WHEEL_DELTA` and returns the whole lines that are due now, with the sign of
    /// `delta`. With `per_notch = 1` the result counts notches. A delta in the opposite
    /// direction of the leftover drops it, so reversing the wheel reacts at once.
    pub fn add(&mut self, delta: i32, per_notch: u32) -> i32 {
        if delta == 0 {
            return 0;
        }
        let added = i64::from(delta) * i64::from(per_notch.min(1000));
        if (self.rest > 0) != (added > 0) {
            self.rest = 0;
        }
        self.rest += added;
        let lines = self.rest / i64::from(WHEEL_DELTA);
        self.rest -= lines * i64::from(WHEEL_DELTA);
        lines as i32
    }

    pub fn reset(&mut self) {
        self.rest = 0;
    }
}

/// Where a vertical wheel notch goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WheelTarget {
    /// The program asked for mouse events: buttons 64 and 65.
    Program,
    /// Alternate screen without mouse tracking: arrow keys (xterm's alternate scroll).
    Arrows,
    /// Scroll the view through the history.
    Viewport,
}

/// Decides where the wheel goes. `program_has_mouse` already accounts for Shift forcing
/// local handling.
pub fn wheel_target(
    program_has_mouse: bool,
    alt_screen: bool,
    alternate_scroll: bool,
) -> WheelTarget {
    if program_has_mouse {
        WheelTarget::Program
    } else if alt_screen && alternate_scroll {
        WheelTarget::Arrows
    } else {
        WheelTarget::Viewport
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GEO: CellGeometry = CellGeometry {
        origin: (4, 4),
        cell_w: 10,
        cell_h: 20,
        cols: 80,
        rows: 24,
    };

    #[test]
    fn pixels_map_to_cells_with_the_padding() {
        assert_eq!(GEO.cell_at(4, 4), (0, 0));
        assert_eq!(GEO.cell_at(13, 23), (0, 0));
        assert_eq!(GEO.cell_at(14, 24), (1, 1));
        assert_eq!(GEO.cell_at(4 + 79 * 10 + 9, 4 + 23 * 20 + 19), (79, 23));
        // The padding and anything outside clamp to the edge cells.
        assert_eq!(GEO.cell_at(0, 0), (0, 0));
        assert_eq!(GEO.cell_at(-50, -50), (0, 0));
        assert_eq!(GEO.cell_at(5000, 5000), (79, 23));
        assert_eq!(GEO.cell_at(4 + 80 * 10, 4 + 24 * 20), (79, 23));
    }

    #[test]
    fn degenerate_geometry_does_not_panic() {
        let g = CellGeometry {
            origin: (0, 0),
            cell_w: 0,
            cell_h: 0,
            cols: 0,
            rows: 0,
        };
        assert_eq!(g.cell_at(10, 10), (0, 0));
        assert_eq!(g.grid_pixel(10, 10), (0, 0));
        assert_eq!(g.vertical_overshoot(10), 11);
    }

    #[test]
    fn pixel_positions_are_relative_to_the_grid() {
        assert_eq!(GEO.grid_pixel(4, 4), (0, 0));
        assert_eq!(GEO.grid_pixel(0, 0), (0, 0));
        assert_eq!(GEO.grid_pixel(14, 29), (10, 25));
        assert_eq!(GEO.grid_pixel(9999, 9999), (799, 479));
    }

    #[test]
    fn overshoot_is_zero_inside_and_signed_outside() {
        assert_eq!(GEO.vertical_overshoot(0), -4);
        assert_eq!(GEO.vertical_overshoot(3), -1);
        assert_eq!(GEO.vertical_overshoot(4), 0);
        assert_eq!(GEO.vertical_overshoot(4 + 24 * 20 - 1), 0);
        assert_eq!(GEO.vertical_overshoot(4 + 24 * 20), 1);
        assert_eq!(GEO.vertical_overshoot(-100), -104);
        assert_eq!(GEO.vertical_overshoot(4 + 24 * 20 + 59), 60);
    }

    #[test]
    fn autoscroll_speeds_up_with_distance_and_is_capped() {
        assert_eq!(autoscroll_lines(0, 20), 0);
        // Just above: one line toward the past; just below: one line toward the present.
        assert_eq!(autoscroll_lines(-1, 20), 1);
        assert_eq!(autoscroll_lines(1, 20), -1);
        assert_eq!(autoscroll_lines(-19, 20), 1);
        assert_eq!(autoscroll_lines(-20, 20), 2);
        assert_eq!(autoscroll_lines(-59, 20), 3);
        assert_eq!(autoscroll_lines(41, 20), -3);
        assert_eq!(autoscroll_lines(-100_000, 20), 10);
        assert_eq!(autoscroll_lines(100_000, 20), -10);
        // A zero cell height must not divide by zero.
        assert_eq!(autoscroll_lines(-5, 0), 6);
    }

    #[test]
    fn lparam_points_are_signed() {
        let pack = |x: i16, y: i16| ((x as u16 as u32) | (y as u16 as u32) << 16) as i32 as isize;
        assert_eq!(point_from_lparam(pack(10, 20)), (10, 20));
        assert_eq!(point_from_lparam(pack(-5, 7)), (-5, 7));
        assert_eq!(point_from_lparam(pack(3, -9)), (3, -9));
        assert_eq!(point_from_lparam(pack(i16::MIN, i16::MAX)), (-32768, 32767));
        assert_eq!(point_from_lparam(0), (0, 0));
    }

    #[test]
    fn wparam_words_decode() {
        let w = |delta: i16, flags: usize| (delta as u16 as usize) << 16 | flags;
        assert_eq!(wheel_delta(w(120, 0)), 120);
        assert_eq!(wheel_delta(w(-120, 0)), -120);
        assert_eq!(wheel_delta(w(-30, 0x0C)), -30);
        assert_eq!(mods_from_wparam(w(120, 0)), Mods::NONE);
        assert_eq!(mods_from_wparam(MK_SHIFT), Mods::SHIFT);
        assert_eq!(mods_from_wparam(MK_CONTROL), Mods::CTRL);
        let both = mods_from_wparam(MK_SHIFT | MK_CONTROL | 0x0001 | 0x0002);
        assert!(both.shift && both.ctrl && !both.alt);
    }

    fn click(t: &mut ClickTracker, time: u32, x: i32, y: i32) -> u8 {
        t.click(time, x, y, Button::Left, ClickLimits::default())
    }

    #[test]
    fn clicks_count_up_to_three_and_wrap() {
        let mut t = ClickTracker::default();
        assert_eq!(click(&mut t, 1000, 50, 50), 1);
        assert_eq!(click(&mut t, 1200, 50, 50), 2);
        assert_eq!(click(&mut t, 1400, 51, 49), 3);
        assert_eq!(click(&mut t, 1600, 50, 50), 1);
        assert_eq!(click(&mut t, 1700, 50, 50), 2);
    }

    #[test]
    fn slow_or_distant_or_other_button_clicks_start_over() {
        let mut t = ClickTracker::default();
        assert_eq!(click(&mut t, 1000, 50, 50), 1);
        // Exactly the double-click time still counts; one millisecond later does not.
        assert_eq!(click(&mut t, 1500, 50, 50), 2);
        assert_eq!(click(&mut t, 2001, 50, 50), 1);
        // Half of the 4 pixel rectangle is the most the pointer may move.
        assert_eq!(click(&mut t, 2100, 52, 50), 2);
        assert_eq!(click(&mut t, 2200, 55, 50), 1);
        assert_eq!(click(&mut t, 2300, 55, 53), 1);
        // Another button starts its own series.
        assert_eq!(click(&mut t, 2400, 55, 53), 2);
        assert_eq!(
            t.click(2450, 55, 53, Button::Right, ClickLimits::default()),
            1
        );
        assert_eq!(click(&mut t, 2500, 55, 53), 1);
    }

    #[test]
    fn click_time_survives_the_tick_counter_wrapping() {
        let mut t = ClickTracker::default();
        assert_eq!(click(&mut t, u32::MAX - 100, 0, 0), 1);
        assert_eq!(click(&mut t, 100, 0, 0), 2);
        assert_eq!(click(&mut t, 700, 0, 0), 1);
    }

    #[test]
    fn click_limits_come_from_the_caller() {
        let wide = ClickLimits {
            time_ms: 900,
            width: 20,
            height: 20,
        };
        let mut t = ClickTracker::default();
        assert_eq!(t.click(0, 0, 0, Button::Left, wide), 1);
        assert_eq!(t.click(800, 10, -10, Button::Left, wide), 2);
        t.reset();
        assert_eq!(t.click(900, 10, -10, Button::Left, wide), 1);
    }

    #[test]
    fn click_count_picks_the_selection_mode() {
        assert_eq!(selection_mode(1, false), SelectionMode::Simple);
        assert_eq!(selection_mode(1, true), SelectionMode::Block);
        assert_eq!(selection_mode(2, false), SelectionMode::Word);
        assert_eq!(selection_mode(2, true), SelectionMode::Word);
        assert_eq!(selection_mode(3, false), SelectionMode::Line);
    }

    #[test]
    fn wheel_notches_are_lines_per_notch() {
        let mut w = WheelAccumulator::default();
        assert_eq!(w.add(120, 3), 3);
        assert_eq!(w.add(-120, 3), -3);
        assert_eq!(w.add(240, 1), 2);
        assert_eq!(w.add(120, 0), 0);
        assert_eq!(w.add(0, 3), 0);
    }

    #[test]
    fn high_resolution_wheel_deltas_accumulate() {
        let mut w = WheelAccumulator::default();
        // Eight deltas of 15 make one notch: three lines come out in total, and none at first.
        assert_eq!(w.add(15, 3), 0);
        let total: i32 = (0..7).map(|_| w.add(15, 3)).sum();
        assert_eq!(total, 3);
        // Nothing is lost: the sum of many small deltas matches one big one.
        let mut small = WheelAccumulator::default();
        let sum: i32 = (0..1200).map(|_| small.add(1, 3)).sum();
        assert_eq!(sum, 30);
    }

    #[test]
    fn wheel_reversal_drops_the_leftover() {
        let mut w = WheelAccumulator::default();
        assert_eq!(w.add(100, 1), 0);
        // Reversing: the 100 units of the other direction do not have to be unwound first.
        assert_eq!(w.add(-120, 1), -1);
        assert_eq!(w.add(-60, 1), 0);
        assert_eq!(w.add(-60, 1), -1);
        w.add(50, 1);
        w.reset();
        assert_eq!(w.add(70, 1), 0);
    }

    #[test]
    fn wheel_page_scroll_does_not_overflow() {
        let mut w = WheelAccumulator::default();
        // `WHEEL_PAGESCROLL` is u32::MAX; callers turn it into a page, but a stray value
        // must still not overflow.
        assert_eq!(w.add(i16::MAX as i32, u32::MAX), 273_058);
    }

    #[test]
    fn grid_mouse_modes_map_to_the_encoder_modes() {
        assert_eq!(tracking_from_grid(MouseMode::Off), MouseTracking::Off);
        assert_eq!(tracking_from_grid(MouseMode::X10), MouseTracking::X10);
        assert_eq!(tracking_from_grid(MouseMode::Normal), MouseTracking::Normal);
        assert_eq!(
            tracking_from_grid(MouseMode::Button),
            MouseTracking::ButtonEvent
        );
        assert_eq!(tracking_from_grid(MouseMode::Any), MouseTracking::AnyEvent);
        assert_eq!(
            encoding_from_grid(GridEncoding::X10),
            MouseEncoding::Default
        );
        assert_eq!(
            encoding_from_grid(GridEncoding::Urxvt),
            MouseEncoding::Default
        );
        assert_eq!(encoding_from_grid(GridEncoding::Utf8), MouseEncoding::Utf8);
        assert_eq!(encoding_from_grid(GridEncoding::Sgr), MouseEncoding::Sgr);
    }

    #[test]
    fn wheel_goes_to_the_program_arrows_or_the_viewport() {
        assert_eq!(wheel_target(true, false, true), WheelTarget::Program);
        assert_eq!(wheel_target(true, true, true), WheelTarget::Program);
        assert_eq!(wheel_target(false, true, true), WheelTarget::Arrows);
        assert_eq!(wheel_target(false, true, false), WheelTarget::Viewport);
        assert_eq!(wheel_target(false, false, true), WheelTarget::Viewport);
    }
}
