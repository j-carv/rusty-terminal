//! Geometry of the custom window chrome (UI spec in `docs/DESIGN.md`). Pure integer maths: no
//! OS calls, no drawing. The platform layer measures text, asks this module for rectangles and
//! hit-test results, and paints them.
//!
//! All sizes live in [`ChromeMetrics`], defined at 96 DPI and scaled with
//! [`ChromeMetrics::scaled`]. Rectangles reuse [`Rect`] from the layout module (unsigned, so
//! `x + w` must fit in `u32`); pointer coordinates are signed because a captured pointer can
//! leave the window.
//!
//! Vertical structure (top to bottom): the strip ([`layout_strip`]), then the body
//! ([`body_rect`]) whose padded inner area ([`content_rect`]) holds the character grid
//! ([`grid_fit`]). The overlay scrollbar ([`scrollbar`]) floats over the right edge of a pane.

pub mod palette;

use std::borrow::Cow;

use super::layout::Rect;

#[cfg(test)]
mod tests;

/// Every chrome size in pixels. [`Default`] is the 96 DPI reference; use [`Self::scaled`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChromeMetrics {
    /// Height of the title strip (tabs and caption buttons).
    pub strip_h: u32,
    /// Gap above the tabs while the window is restored (0 while maximized).
    pub top_margin: u32,
    /// Gap before the first tab.
    pub left_inset: u32,
    /// Gap between neighbouring tabs.
    pub tab_gap: u32,
    /// Narrowest tab before the strip starts to overflow.
    pub tab_min_w: u32,
    /// Widest tab.
    pub tab_max_w: u32,
    /// Radius of the rounded top corners of a tab.
    pub tab_radius: u32,
    /// Horizontal padding inside a tab.
    pub tab_pad_x: u32,
    /// Side of the box holding the activity dot or the bell icon.
    pub indicator_size: u32,
    /// Gap between the indicator, the title and the close button.
    pub indicator_gap: u32,
    /// Side of the tab close button.
    pub close_size: u32,
    /// Gap between the close button and the tab's right edge.
    pub close_margin: u32,
    /// Width of the new-tab button.
    pub new_tab_w: u32,
    /// Width of each overflow scroll arrow.
    pub arrow_w: u32,
    /// Drag area kept free between the tabs and the caption buttons.
    pub drag_reserve: u32,
    /// Width of each caption button (height is `strip_h`).
    pub caption_w: u32,
    /// Thickness of the invisible resize border.
    pub resize_border: u32,
    /// Padding around the character grid.
    pub padding: u32,
    /// Gap kept around the text of a pane when there are several (room for the focus border).
    pub pane_inset: u32,
    /// Thickness of a split divider.
    pub divider_w: u32,
    /// Thickness of the focused-pane border.
    pub focus_border: u32,
    /// Scrollbar thumb width at rest.
    pub sb_idle_w: u32,
    /// Scrollbar thumb width while hovered or dragged.
    pub sb_hover_w: u32,
    /// Gap between the scrollbar and the pane edges.
    pub sb_margin: u32,
    /// Shortest scrollbar thumb.
    pub sb_min_thumb: u32,
    /// Width of the pointer-sensitive zone along the right edge.
    pub sb_hot_w: u32,
    /// Width of the floating search box.
    pub search_w: u32,
    /// Height of the floating search box.
    pub search_h: u32,
    /// Gap between the search box and the pane edges.
    pub search_margin: u32,
    /// Corner radius of the search box.
    pub search_radius: u32,
    /// Height of the status bar under the body, in pixels as they are (not scaled): 0 while no
    /// mod shows a segment. The window sets it from the cell height.
    pub footer_h: u32,
}

impl Default for ChromeMetrics {
    fn default() -> Self {
        ChromeMetrics {
            strip_h: 32,
            top_margin: 4,
            left_inset: 8,
            tab_gap: 2,
            tab_min_w: 96,
            tab_max_w: 240,
            tab_radius: 8,
            tab_pad_x: 12,
            indicator_size: 12,
            indicator_gap: 6,
            close_size: 20,
            close_margin: 6,
            new_tab_w: 32,
            arrow_w: 24,
            drag_reserve: 40,
            caption_w: 46,
            resize_border: 6,
            padding: 8,
            pane_inset: 4,
            divider_w: 1,
            focus_border: 2,
            sb_idle_w: 4,
            sb_hover_w: 8,
            sb_margin: 2,
            sb_min_thumb: 24,
            sb_hot_w: 14,
            search_w: 360,
            search_h: 40,
            search_margin: 12,
            search_radius: 8,
            footer_h: 0,
        }
    }
}

/// Scales a 96 DPI size to `dpi`, rounding to the nearest pixel. A `dpi` of 0 means 96.
fn scale(v: u32, dpi: u32) -> u32 {
    let dpi = if dpi == 0 { 96 } else { u64::from(dpi) };
    ((u64::from(v) * dpi + 48) / 96) as u32
}

impl ChromeMetrics {
    /// The metrics for a monitor at `dpi` (96 = 100%, 120 = 125%, 144 = 150%, 192 = 200%).
    /// `self` must hold 96 DPI values.
    pub fn scaled(&self, dpi: u32) -> ChromeMetrics {
        let s = |v: u32| scale(v, dpi);
        ChromeMetrics {
            strip_h: s(self.strip_h),
            top_margin: s(self.top_margin),
            left_inset: s(self.left_inset),
            tab_gap: s(self.tab_gap),
            tab_min_w: s(self.tab_min_w),
            tab_max_w: s(self.tab_max_w),
            tab_radius: s(self.tab_radius),
            tab_pad_x: s(self.tab_pad_x),
            indicator_size: s(self.indicator_size),
            indicator_gap: s(self.indicator_gap),
            close_size: s(self.close_size),
            close_margin: s(self.close_margin),
            new_tab_w: s(self.new_tab_w),
            arrow_w: s(self.arrow_w),
            drag_reserve: s(self.drag_reserve),
            caption_w: s(self.caption_w),
            resize_border: s(self.resize_border),
            padding: s(self.padding),
            pane_inset: s(self.pane_inset),
            divider_w: s(self.divider_w).max(1),
            focus_border: s(self.focus_border).max(1),
            sb_idle_w: s(self.sb_idle_w),
            sb_hover_w: s(self.sb_hover_w),
            sb_margin: s(self.sb_margin),
            sb_min_thumb: s(self.sb_min_thumb),
            sb_hot_w: s(self.sb_hot_w),
            search_w: s(self.search_w),
            search_h: s(self.search_h),
            search_margin: s(self.search_margin),
            search_radius: s(self.search_radius),
            footer_h: self.footer_h,
        }
    }

    /// Same metrics with the grid padding replaced (the `[window] padding` setting is given
    /// at 96 DPI, so call this on the unscaled metrics, then [`Self::scaled`]).
    pub fn with_padding(mut self, padding: u32) -> ChromeMetrics {
        self.padding = padding;
        self
    }

    /// Smallest window width at which one tab (even with the overflow arrows shown), the
    /// new-tab button, a drag area and the three caption buttons all fit. The platform layer
    /// should use it as the minimum track size.
    pub fn min_window_width(&self) -> u32 {
        self.left_inset
            + self.tab_min_w
            + self.tab_gap
            + 2 * self.arrow_w
            + self.tab_gap
            + self.new_tab_w
            + self.drag_reserve
            + 3 * self.caption_w
    }
}

/// What a tab needs to be laid out: only the flags that change the geometry. The title is
/// ellipsized by the caller, using [`ellipsize`] and the width of [`TabLayout::text`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TabView<'a> {
    /// Tab title (not measured here).
    pub title: &'a str,
    /// The tab is the selected one.
    pub active: bool,
    /// Output arrived while the tab was in the background.
    pub activity: bool,
    /// The bell rang while the tab was in the background.
    pub bell: bool,
}

/// Which icon a tab indicator box holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Indicator {
    /// Small dot: new output in a background tab.
    Activity,
    /// Subtle bell icon (wins over the dot).
    Bell,
}

/// Rectangles of one visible tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TabLayout {
    /// Index of the tab in the tab list.
    pub index: usize,
    /// Whole tab, including the rounded corners.
    pub rect: Rect,
    /// Close button; `None` when the tab is too narrow for it. Draw it only on the active tab
    /// and on hover.
    pub close: Option<Rect>,
    /// Activity or bell box, only on background tabs that have something to report.
    pub indicator: Option<(Rect, Indicator)>,
    /// Box for the title text; its width is the `max_w` for [`ellipsize`]. It never changes
    /// when the close button appears, so titles do not jump on hover.
    pub text: Rect,
}

/// Rectangles of the whole title strip for one window width.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StripLayout {
    /// The strip itself: `0, 0, width, strip_h`.
    pub strip: Rect,
    /// Visible tabs, left to right.
    pub tabs: Vec<TabLayout>,
    /// Total number of tabs (visible or not).
    pub total: usize,
    /// Index of the first visible tab (the effective scroll position).
    pub first: usize,
    /// The tabs do not fit and the scroll arrows are shown.
    pub overflow: bool,
    /// Overflow arrow that scrolls towards the first tab.
    pub scroll_left: Option<Rect>,
    /// Overflow arrow that scrolls towards the last tab.
    pub scroll_right: Option<Rect>,
    /// There are hidden tabs before `first`.
    pub can_scroll_left: bool,
    /// There are hidden tabs after the last visible one.
    pub can_scroll_right: bool,
    /// New-tab button; `None` when the window is too narrow for it.
    pub new_tab: Option<Rect>,
    /// Free area between the last control and the caption buttons. Everything in the strip
    /// that is not a control is a drag area too (see [`hit_test`]).
    pub drag: Rect,
    /// Minimize caption button.
    pub minimize: Rect,
    /// Maximize or restore caption button (reports the maximize hit for Snap Layouts).
    pub maximize: Rect,
    /// Close caption button.
    pub close: Rect,
}

/// Result of [`hit_test`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    /// Outside the strip.
    None,
    /// Strip background: drag the window, double-click maximizes, right-click opens the menu.
    Caption,
    /// Body of tab `i` (select, start a drag, middle-click closes).
    Tab(usize),
    /// Close button of tab `i`.
    TabClose(usize),
    /// New-tab button.
    NewTab,
    /// Overflow arrow towards the first tab.
    ScrollLeft,
    /// Overflow arrow towards the last tab.
    ScrollRight,
    /// Minimize caption button.
    Minimize,
    /// Maximize or restore caption button.
    Maximize,
    /// Close caption button.
    Close,
}

/// A resize edge or corner of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    /// Top edge.
    Top,
    /// Bottom edge.
    Bottom,
    /// Left edge.
    Left,
    /// Right edge.
    Right,
    /// Top-left corner.
    TopLeft,
    /// Top-right corner.
    TopRight,
    /// Bottom-left corner.
    BottomLeft,
    /// Bottom-right corner.
    BottomRight,
}

fn rect(x: u32, y: u32, w: u32, h: u32) -> Rect {
    Rect { x, y, w, h }
}

fn right(r: Rect) -> u32 {
    r.x + r.w
}

fn bottom(r: Rect) -> u32 {
    r.y + r.h
}

/// True if the signed point lies inside `r` (right and bottom edges excluded).
fn contains(r: Rect, x: i32, y: i32) -> bool {
    x >= 0 && y >= 0 && r.contains(x as u32, y as u32)
}

/// Widths of the visible tabs and whether the arrows are needed.
struct Plan {
    first: usize,
    widths: Vec<u32>,
    overflow: bool,
}

/// Splits `space` pixels (already net of gaps) among `k` slots, spreading the remainder over
/// the first slots so the widths differ by at most one pixel.
fn spread(space: u64, k: usize) -> Vec<u32> {
    let k64 = k as u64;
    let (base, extra) = (space / k64, (space % k64) as usize);
    (0..k)
        .map(|i| (base + u64::from(i < extra)) as u32)
        .collect()
}

/// Chooses the visible tabs for `avail` pixels between the left inset and the drag reserve.
/// The new-tab button always keeps its place; with overflow the arrows take two more slots.
fn plan_tabs(avail: u32, n: usize, m: &ChromeMetrics, scroll: usize) -> Plan {
    let none = Plan {
        first: 0,
        widths: Vec::new(),
        overflow: false,
    };
    if n == 0 {
        return none;
    }
    let (gap, min, max) = (
        u64::from(m.tab_gap),
        u64::from(m.tab_min_w),
        u64::from(m.tab_max_w),
    );
    let tail = gap + u64::from(m.new_tab_w);
    let avail_tabs = u64::from(avail).saturating_sub(tail);
    let n64 = n as u64;
    let gaps = (n64 - 1) * gap;
    if n64 * min + gaps <= avail_tabs {
        let widths = spread(avail_tabs - gaps, n);
        let widths = if widths[0] as u64 >= max {
            vec![max as u32; n]
        } else {
            widths
        };
        return Plan {
            first: 0,
            widths,
            overflow: false,
        };
    }
    if n == 1 {
        // A single tab is squeezed instead of showing arrows with nothing to scroll.
        let w = avail_tabs.min(max);
        let ok = w >= min / 2;
        return Plan {
            widths: if ok { vec![w as u32] } else { Vec::new() },
            ..none
        };
    }
    let arrows = gap + 2 * u64::from(m.arrow_w);
    let avail2 = u64::from(avail).saturating_sub(tail + arrows);
    let mut k = ((avail2 + gap) / (min + gap)) as usize;
    if k == 0 && avail2 >= min / 2 {
        k = 1;
    }
    if k == 0 {
        return none;
    }
    let k = k.min(n);
    Plan {
        first: scroll.min(n - k),
        widths: spread(avail2 - (k as u64 - 1) * gap, k),
        overflow: true,
    }
}

/// True if a tab of width `w` has room for the close button and the indicator.
fn roomy(m: &ChromeMetrics, w: u32) -> bool {
    w >= m.tab_min_w * 3 / 4
}

fn tab_layout(index: usize, r: Rect, view: &TabView, m: &ChromeMetrics) -> TabLayout {
    let roomy = roomy(m, r.w);
    let close = roomy.then(|| {
        let x = right(r) - m.close_margin - m.close_size;
        rect(
            x,
            r.y + r.h.saturating_sub(m.close_size) / 2,
            m.close_size,
            m.close_size,
        )
    });
    let kind = if view.bell {
        Some(Indicator::Bell)
    } else if view.activity {
        Some(Indicator::Activity)
    } else {
        None
    };
    let mut text_x = r.x + m.tab_pad_x;
    let indicator = kind.filter(|_| roomy && !view.active).map(|k| {
        let box_ = rect(
            text_x,
            r.y + r.h.saturating_sub(m.indicator_size) / 2,
            m.indicator_size,
            m.indicator_size,
        );
        text_x += m.indicator_size + m.indicator_gap;
        (box_, k)
    });
    let text_right = match close {
        Some(c) => c.x.saturating_sub(m.indicator_gap),
        None => right(r).saturating_sub(m.tab_pad_x),
    };
    TabLayout {
        index,
        rect: r,
        close,
        indicator,
        text: rect(text_x, r.y, text_right.saturating_sub(text_x), r.h),
    }
}

/// Lays out the title strip for a window `width` pixels wide.
///
/// Tabs grow up to `tab_max_w`, shrink evenly down to `tab_min_w`, and beyond that the strip
/// overflows: only the tabs that fit from `scroll` on are shown, with two arrows before the
/// new-tab button. `scroll` is clamped, and the effective value is [`StripLayout::first`];
/// use [`scroll_to_reveal`] to keep the active tab visible. The caption buttons are always
/// at the right edge and win over everything else when the window is narrow (see
/// [`ChromeMetrics::min_window_width`] for the width where nothing overlaps). While `maximized`
/// the top margin is 0, so the tabs touch the top of the screen.
pub fn layout_strip(
    width: u32,
    m: &ChromeMetrics,
    tabs: &[TabView],
    maximized: bool,
    scroll: usize,
) -> StripLayout {
    let top = if maximized { 0 } else { m.top_margin };
    let h = m.strip_h.saturating_sub(top);
    let minimize = rect(
        width.saturating_sub(3 * m.caption_w),
        0,
        m.caption_w,
        m.strip_h,
    );
    let maximize = rect(
        width.saturating_sub(2 * m.caption_w),
        0,
        m.caption_w,
        m.strip_h,
    );
    let close = rect(width.saturating_sub(m.caption_w), 0, m.caption_w, m.strip_h);
    let region_end = minimize.x.saturating_sub(m.drag_reserve);
    let plan = plan_tabs(
        region_end.saturating_sub(m.left_inset),
        tabs.len(),
        m,
        scroll,
    );

    let mut x = m.left_inset;
    let mut laid = Vec::with_capacity(plan.widths.len());
    for (j, &w) in plan.widths.iter().enumerate() {
        let i = plan.first + j;
        laid.push(tab_layout(i, rect(x, top, w, h), &tabs[i], m));
        x += w + m.tab_gap;
    }
    let mut end = if laid.is_empty() { x } else { x - m.tab_gap };
    let arrow = |x| rect(x, top, m.arrow_w, h);
    let (mut scroll_left, mut scroll_right) = (None, None);
    if plan.overflow {
        let l = arrow(end + m.tab_gap);
        let r = arrow(right(l));
        (scroll_left, scroll_right) = (Some(l), Some(r));
        end = right(r);
    }
    let new_x = if laid.is_empty() {
        end
    } else {
        end + m.tab_gap
    };
    let new_tab = (new_x + m.new_tab_w <= region_end).then(|| rect(new_x, top, m.new_tab_w, h));
    let drag_x = new_tab.map_or(end, right);
    StripLayout {
        strip: rect(0, 0, width, m.strip_h),
        total: tabs.len(),
        first: plan.first,
        overflow: plan.overflow,
        can_scroll_left: plan.first > 0,
        can_scroll_right: plan.first + laid.len() < tabs.len(),
        tabs: laid,
        scroll_left,
        scroll_right,
        new_tab,
        drag: rect(drag_x, 0, minimize.x.saturating_sub(drag_x), m.strip_h),
        minimize,
        maximize,
        close,
    }
}

/// What lies under the pointer at `(x, y)` (client coordinates). Caption buttons are checked
/// first, so they win over tabs in a narrow window; anything in the strip that is not a
/// control is [`Hit::Caption`].
pub fn hit_test(l: &StripLayout, x: i32, y: i32) -> Hit {
    if !contains(l.strip, x, y) {
        return Hit::None;
    }
    let controls = [
        (Some(l.close), Hit::Close),
        (Some(l.maximize), Hit::Maximize),
        (Some(l.minimize), Hit::Minimize),
        (l.scroll_left, Hit::ScrollLeft),
        (l.scroll_right, Hit::ScrollRight),
        (l.new_tab, Hit::NewTab),
    ];
    if let Some(&(_, hit)) = controls
        .iter()
        .find(|(r, _)| r.is_some_and(|r| contains(r, x, y)))
    {
        return hit;
    }
    for t in &l.tabs {
        if contains(t.rect, x, y) {
            let on_close = t.close.is_some_and(|c| contains(c, x, y));
            return if on_close {
                Hit::TabClose(t.index)
            } else {
                Hit::Tab(t.index)
            };
        }
    }
    Hit::Caption
}

/// Resize edge under `(x, y)` for a window of `width` x `height` pixels, or `None`. The edge is
/// `border_px` thick; corners extend to three times that along both sides. A maximized window
/// has no resize edges.
pub fn border_hit(
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    border_px: u32,
    maximized: bool,
) -> Option<Edge> {
    let inside = x >= 0 && y >= 0 && (x as u32) < width && (y as u32) < height;
    if maximized || border_px == 0 || !inside {
        return None;
    }
    let (x, y) = (x as u32, y as u32);
    let (b, c) = (border_px, border_px.saturating_mul(3));
    let (l, r) = (x < b, x >= width.saturating_sub(b));
    let (t, d) = (y < b, y >= height.saturating_sub(b));
    let (lc, rc) = (x < c, x >= width.saturating_sub(c));
    let (tc, dc) = (y < c, y >= height.saturating_sub(c));
    let edge = if (t && lc) || (l && tc) {
        Edge::TopLeft
    } else if (t && rc) || (r && tc) {
        Edge::TopRight
    } else if (d && lc) || (l && dc) {
        Edge::BottomLeft
    } else if (d && rc) || (r && dc) {
        Edge::BottomRight
    } else if t {
        Edge::Top
    } else if d {
        Edge::Bottom
    } else if l {
        Edge::Left
    } else if r {
        Edge::Right
    } else {
        return None;
    };
    Some(edge)
}

/// Scroll position that keeps tab `index` visible: unchanged when it already is, otherwise the
/// smallest change. Always 0 when the strip does not overflow.
pub fn scroll_to_reveal(l: &StripLayout, index: usize) -> usize {
    if !l.overflow || l.tabs.is_empty() {
        return 0;
    }
    let last = l.first + l.tabs.len() - 1;
    if index < l.first {
        index
    } else if index > last {
        l.first + (index - last)
    } else {
        l.first
    }
}

/// Where the tab being dragged should sit for a pointer at `x`: the number of other tabs
/// whose centre is left of the pointer. It changes exactly when the pointer crosses the centre
/// of a neighbour, and stays put after the swap (the neighbour's slot is taken over).
/// Feed the result to `Tabs::move_tab(dragged, target)` and keep dragging from `target`.
pub fn drag_target(l: &StripLayout, dragged: usize, x: i32) -> usize {
    let hidden_left = l.first.saturating_sub(usize::from(dragged < l.first));
    let visible_left = l
        .tabs
        .iter()
        .filter(|t| t.index != dragged)
        .filter(|t| i64::from(x) > i64::from(t.rect.x) + i64::from(t.rect.w / 2))
        .count();
    (hidden_left + visible_left).min(l.total.saturating_sub(1))
}

/// Fits `text` into `max_w` pixels, using `measure` (the real font) for widths. If it does not
/// fit, the longest prefix whose trimmed text plus `…` fits is returned. Cuts fall on `char`
/// boundaries, so a combining mark can be separated from its base in rare cases.
pub fn ellipsize<'a>(text: &'a str, max_w: i32, measure: &dyn Fn(&str) -> i32) -> Cow<'a, str> {
    if measure(text) <= max_w {
        return Cow::Borrowed(text);
    }
    let cut = |chars: usize| -> String {
        let end = text
            .char_indices()
            .nth(chars)
            .map_or(text.len(), |(i, _)| i);
        format!("{}…", text[..end].trim_end())
    };
    if measure("…") > max_w {
        return Cow::Borrowed("");
    }
    // Largest `lo` that fits; `hi` is the first prefix known not to fit (or the full text).
    let (mut lo, mut hi) = (0, text.chars().count());
    while hi - lo > 1 {
        let mid = (lo + hi) / 2;
        if measure(&cut(mid)) <= max_w {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Cow::Owned(cut(lo))
}

/// Area below the strip and above the status bar: where panes live and where the scrollbar
/// floats.
pub fn body_rect(width: u32, height: u32, m: &ChromeMetrics) -> Rect {
    let top = m.strip_h.min(height);
    rect(
        0,
        top,
        width,
        height.saturating_sub(top).saturating_sub(m.footer_h),
    )
}

/// The status bar along the bottom edge (empty while `footer_h` is 0).
pub fn footer_rect(width: u32, height: u32, m: &ChromeMetrics) -> Rect {
    let body = body_rect(width, height, m);
    let top = body.y + body.h;
    rect(0, top, width, m.footer_h.min(height.saturating_sub(top)))
}

/// Body area minus the padding on all four sides (empty if the window is too small).
pub fn content_rect(width: u32, height: u32, m: &ChromeMetrics) -> Rect {
    inset(body_rect(width, height, m), m.padding)
}

/// `r` shrunk by `d` pixels on every side, down to an empty rectangle at its centre.
pub fn inset(r: Rect, d: u32) -> Rect {
    let w = r.w.saturating_sub(d.saturating_mul(2));
    let h = r.h.saturating_sub(d.saturating_mul(2));
    rect(r.x + (r.w - w) / 2, r.y + (r.h - h) / 2, w, h)
}

/// How a character grid sits inside a rectangle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GridFit {
    /// Whole columns that fit (0 if the cell is wider than the area: the caller clamps).
    pub cols: u32,
    /// Whole rows that fit (0 if the cell is taller than the area: the caller clamps).
    pub rows: u32,
    /// Left edge of the grid in client coordinates.
    pub origin_x: u32,
    /// Top edge of the grid in client coordinates.
    pub origin_y: u32,
}

/// Fits as many whole cells as possible into `area` and centres the grid, so the leftover
/// pixels (less than one cell per axis) are split between both sides. The platform layer fills
/// the whole area with the background colour, so the leftover looks like extra padding.
pub fn grid_fit(area: Rect, cell_w: u32, cell_h: u32) -> GridFit {
    if cell_w == 0 || cell_h == 0 {
        return GridFit {
            cols: 0,
            rows: 0,
            origin_x: area.x,
            origin_y: area.y,
        };
    }
    let (cols, rows) = (area.w / cell_w, area.h / cell_h);
    GridFit {
        cols,
        rows,
        origin_x: area.x + (area.w - cols * cell_w) / 2,
        origin_y: area.y + (area.h - rows * cell_h) / 2,
    }
}

/// How long the scrollbar stays visible after the last scroll or pointer activity.
pub const SCROLLBAR_LINGER_MS: u32 = 1200;

/// Overlay scrollbar rectangles for a pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScrollbarLayout {
    /// Full-height rail at the current width.
    pub track: Rect,
    /// The thumb, inside `track`. Draw it rounded (radius half its width) and blended.
    pub thumb: Rect,
    /// Pointer-sensitive zone along the pane's right edge (wider than the thumb at rest).
    pub hot: Rect,
    /// Number of lines the view can scroll back from the bottom (total minus visible).
    pub scrollable: usize,
}

/// What a click on the scrollbar landed on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollbarHit {
    /// Not on the scrollbar.
    None,
    /// On the thumb: start a drag (see [`scrollbar_drag`]).
    Thumb,
    /// On the rail above the thumb: page towards older lines.
    TrackAbove,
    /// On the rail below the thumb: page towards newer lines.
    TrackBelow,
}

/// Whether the scrollbar should be drawn: while scrolled back, while hovered or dragged, and
/// for [`SCROLLBAR_LINGER_MS`] after the last activity.
pub fn scrollbar_visible(display_offset: usize, ms_since_activity: u32, hovered: bool) -> bool {
    display_offset > 0 || hovered || ms_since_activity < SCROLLBAR_LINGER_MS
}

/// Scrollbar for `area` (the pane, padding included), or `None` when there is no scrollback.
/// `total_lines` counts history plus screen, `view_top_line` is the first visible line
/// (0 = oldest) and `rows` the visible line count. `hover` selects the wide thumb (pass true
/// while dragging as well).
pub fn scrollbar(
    area: Rect,
    total_lines: usize,
    view_top_line: usize,
    rows: usize,
    hover: bool,
    m: &ChromeMetrics,
) -> Option<ScrollbarLayout> {
    if rows == 0 || total_lines <= rows {
        return None;
    }
    let track_h = area.h.checked_sub(2 * m.sb_margin).filter(|&h| h > 0)?;
    let w = if hover { m.sb_hover_w } else { m.sb_idle_w };
    let scrollable = total_lines - rows;
    let track = rect(
        right(area).saturating_sub(m.sb_margin + w).max(area.x),
        area.y + m.sb_margin,
        w.min(area.w),
        track_h,
    );
    let len = (u64::from(track_h) * rows as u64 / total_lines as u64)
        .max(u64::from(m.sb_min_thumb))
        .min(u64::from(track_h));
    let top = view_top_line.min(scrollable) as u64;
    let off = (u64::from(track_h) - len) * top / scrollable as u64;
    let hot_w = m.sb_hot_w.min(area.w);
    Some(ScrollbarLayout {
        track,
        thumb: rect(track.x, track.y + off as u32, track.w, len as u32),
        hot: rect(right(area) - hot_w, area.y, hot_w, area.h),
        scrollable,
    })
}

/// Classifies a pointer position against the scrollbar. The horizontal range is the `hot`
/// zone, so the thin rail is easy to grab.
pub fn scrollbar_hit(l: &ScrollbarLayout, x: i32, y: i32) -> ScrollbarHit {
    let in_x = contains(rect(l.hot.x, 0, l.hot.w, u32::MAX / 2), x, 0);
    let in_y = y >= l.track.y as i32 && y < bottom(l.track) as i32;
    if !in_x || !in_y {
        ScrollbarHit::None
    } else if y < l.thumb.y as i32 {
        ScrollbarHit::TrackAbove
    } else if y >= bottom(l.thumb) as i32 {
        ScrollbarHit::TrackBelow
    } else {
        ScrollbarHit::Thumb
    }
}

/// First visible line (0 = oldest) for a thumb dragged to pointer `y`. `grab_offset` is the
/// distance from the thumb's top to the pointer when the drag started, so the thumb does not
/// jump under the pointer.
pub fn scrollbar_drag(l: &ScrollbarLayout, grab_offset: i32, y: i32) -> usize {
    let range = i64::from(l.track.h) - i64::from(l.thumb.h);
    if range <= 0 {
        return 0;
    }
    let thumb_top = i64::from(y) - i64::from(grab_offset) - i64::from(l.track.y);
    let thumb_top = thumb_top.clamp(0, range);
    ((thumb_top * l.scrollable as i64 + range / 2) / range) as usize
}

/// Rectangles of the floating search box, in client coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchLayout {
    pub bounds: Rect,
    /// Where the query text goes.
    pub input: Rect,
    /// Right aligned counter ("3/17").
    pub counter: Rect,
    /// The `Aa` case toggle.
    pub case: Rect,
    pub prev: Rect,
    pub next: Rect,
    pub close: Rect,
}

/// What a point is over in the search box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchHit {
    Outside,
    /// The text field, the counter or the padding: all of them focus the field.
    Input,
    Case,
    Prev,
    Next,
    Close,
}

/// The search box in the top-right corner of `pane`, or `None` when the pane is too narrow
/// for a field of useful width. All sizes derive from the height: padding `h/6`, square
/// buttons `h - 2 * padding`, a counter one and a half heights wide.
pub fn search_layout(pane: Rect, m: &ChromeMetrics) -> Option<SearchLayout> {
    let h = m.search_h;
    let w = m.search_w.min(pane.w.saturating_sub(2 * m.search_margin));
    if w < m.search_w * 2 / 3 || pane.h < h + 2 * m.search_margin {
        return None;
    }
    let (pad, sep) = (h / 6, h / 20);
    let btn = h - 2 * pad;
    let bounds = rect(
        right(pane) - m.search_margin - w,
        pane.y + m.search_margin,
        w,
        h,
    );
    let y = bounds.y + pad;
    let mut x = right(bounds) - pad;
    let mut take = |width: u32, gap: u32| {
        x -= width + gap;
        rect(x, y, width, btn)
    };
    let (close, next, prev) = (take(btn, 0), take(btn, sep), take(btn, sep));
    let case = take(btn, sep);
    let counter = take(h * 3 / 2, pad);
    let left = bounds.x + 2 * pad;
    Some(SearchLayout {
        bounds,
        input: rect(left, y, counter.x.saturating_sub(left + pad / 2), btn),
        counter,
        case,
        prev,
        next,
        close,
    })
}

/// What the point `(x, y)` is over in the search box.
pub fn search_hit(l: &SearchLayout, x: i32, y: i32) -> SearchHit {
    if !contains(l.bounds, x, y) {
        return SearchHit::Outside;
    }
    [
        (l.case, SearchHit::Case),
        (l.prev, SearchHit::Prev),
        (l.next, SearchHit::Next),
        (l.close, SearchHit::Close),
    ]
    .into_iter()
    .find(|&(r, _)| contains(r, x, y))
    .map_or(SearchHit::Input, |(_, hit)| hit)
}

/// Pixel row of line `line` (0 = oldest of `total`) along a scrollbar track.
pub fn scroll_tick(track: Rect, total: u64, line: u64) -> u32 {
    let total = total.max(1);
    track.y + (u64::from(track.h) * line.min(total - 1) / total) as u32
}

/// Horizontal scroll (pixels) of a text field `field_w` wide whose text is `text_w` wide, so
/// the caret at `caret_x` stays inside it; `scroll` is the previous value.
pub fn field_scroll(scroll: i32, caret_x: i32, text_w: i32, field_w: i32) -> i32 {
    let max = (text_w + 1 - field_w).max(0);
    let mut s = scroll.clamp(0, max);
    if caret_x - s > field_w - 1 {
        s = caret_x - (field_w - 1);
    } else if caret_x < s {
        s = caret_x;
    }
    s.clamp(0, max)
}
