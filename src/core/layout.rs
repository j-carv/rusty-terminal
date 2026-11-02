//! Tree of tabs and splits (M7/M8). Pure logic: no OS calls and no raw pointers.
//!
//! [`Tabs`] owns the tabs of the window. Each [`Tab`] holds a binary tree of
//! [`Node`]s whose leaves are panes. Positions and sizes are plain integers in
//! the caller's unit (cells or pixels); `x + w` and `y + h` must fit in `u32`.
//!
//! Pane operations act on the active tab. Geometry (area, divider width and
//! minimum pane size) is passed per call, so the tree only stores split ratios.

use std::cmp::Reverse;

/// Permille scale of split ratios: 1000 is the whole space.
pub const RATIO_ONE: u16 = 1000;
/// Even split.
const HALF: u16 = 500;
/// Permille moved by one keyboard resize step (5%).
const RESIZE_STEP: u16 = 50;

/// Opaque pane identifier. Allocated by [`Tabs`] and unique across all tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PaneId(u32);

impl PaneId {
    /// The number behind the identifier, for hosts that need a plain key (a window message
    /// parameter, a log line). Unique across the tabs of one [`Tabs`].
    pub fn value(self) -> u32 {
        self.0
    }
}

/// Axis-aligned rectangle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    /// Left edge.
    pub x: u32,
    /// Top edge.
    pub y: u32,
    /// Width.
    pub w: u32,
    /// Height.
    pub h: u32,
}

impl Rect {
    /// True if the point `(px, py)` lies inside, with the right and bottom edges excluded.
    pub fn contains(&self, px: u32, py: u32) -> bool {
        (self.x..self.x.saturating_add(self.w)).contains(&px)
            && (self.y..self.y.saturating_add(self.h)).contains(&py)
    }

    fn right(self) -> u32 {
        self.x + self.w
    }

    fn bottom(self) -> u32 {
        self.y + self.h
    }
}

/// Orientation of a split, named after its divider line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    /// Horizontal divider: the children are stacked (`a` above `b`).
    Horizontal,
    /// Vertical divider: the children sit side by side (`a` left of `b`).
    Vertical,
}

/// Direction for focus and resize.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// Towards the left edge.
    Left,
    /// Towards the right edge.
    Right,
    /// Towards the top edge.
    Up,
    /// Towards the bottom edge.
    Down,
}

impl Direction {
    /// The split orientation whose divider this direction crosses.
    fn axis(self) -> Dir {
        match self {
            Direction::Left | Direction::Right => Dir::Vertical,
            Direction::Up | Direction::Down => Dir::Horizontal,
        }
    }

    /// True for right and down: the moving edge is the trailing edge of the first child.
    fn forward(self) -> bool {
        matches!(self, Direction::Right | Direction::Down)
    }
}

/// Node of a tab's layout tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Node {
    /// A pane.
    Leaf(PaneId),
    /// A split. `a` gets `ratio` permille of the space left after the divider; `b` gets the rest.
    Split {
        /// Orientation of the divider.
        dir: Dir,
        /// Share of `a`, in permille (0..=1000).
        ratio: u16,
        /// First child: left or top.
        a: Box<Node>,
        /// Second child: right or bottom.
        b: Box<Node>,
    },
}

/// Where a tab is drawn and how dividers and panes are sized.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Geometry {
    /// Area the tab fills.
    pub area: Rect,
    /// Width of each divider, in the unit of `area`.
    pub divider: u32,
    /// Smallest size a resize or drag may leave a pane, along the split axis.
    pub min_pane: u32,
}

/// Identifies one split (its divider) of the active tab. Valid until the tree changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DividerHandle(Vec<bool>);

/// Result of [`Tabs::close_pane`] and [`Tabs::close_focused`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseOutcome {
    /// No pane with that id exists.
    NotFound,
    /// The pane was removed. `focus` is the tab's focused pane afterwards.
    Closed {
        /// Focused pane of the tab after the close.
        focus: PaneId,
    },
    /// It was the tab's last pane, so the tab was removed too.
    TabEmpty,
}

/// One tab: a layout tree, the focused pane and a title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tab {
    /// Stable identity: the id of the pane the tab was created with (never reused).
    id: u32,
    root: Node,
    focused: PaneId,
    title: String,
    /// The focused pane fills the whole area (the other panes keep their place in the tree).
    zoomed: bool,
}

impl Tab {
    /// A number that identifies the tab for as long as it lives, wherever it moves in the
    /// order. Unique among tabs, and distinct from every pane id ever allocated after it.
    pub fn id(&self) -> u32 {
        self.id
    }

    /// True while the focused pane is zoomed to fill the tab.
    pub fn zoomed(&self) -> bool {
        self.zoomed
    }

    /// Root of the layout tree.
    pub fn root(&self) -> &Node {
        &self.root
    }

    /// The focused pane.
    pub fn focused(&self) -> PaneId {
        self.focused
    }

    /// The tab title.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Every pane of the tab, first to last in tree order.
    pub fn pane_ids(&self) -> Vec<PaneId> {
        let mut out = Vec::new();
        self.root.leaves(&mut out);
        out
    }

    /// Number of panes.
    pub fn pane_count(&self) -> usize {
        self.root.count()
    }

    /// Where the panes and dividers are. A zoomed tab shows its focused pane alone.
    fn placement(&self, geo: Geometry) -> Placement {
        if self.zoomed {
            return Placement {
                panes: vec![(self.focused, geo.area)],
                dividers: Vec::new(),
            };
        }
        self.full_placement(geo)
    }

    /// The placement of the whole tree, ignoring the zoom.
    fn full_placement(&self, geo: Geometry) -> Placement {
        let mut out = Placement::default();
        self.root
            .place(geo.area, geo.divider, &mut Vec::new(), &mut out);
        out
    }
}

/// All tabs of the window, the active one, and the pane id allocator.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tabs {
    tabs: Vec<Tab>,
    active: usize,
    next_pane: u32,
}

/// Pane and divider rectangles of one tab.
#[derive(Debug, Default)]
struct Placement {
    panes: Vec<(PaneId, Rect)>,
    dividers: Vec<(DividerHandle, Rect)>,
}

impl Tabs {
    /// All tabs, in display order.
    pub fn tabs(&self) -> &[Tab] {
        &self.tabs
    }

    /// Number of tabs.
    pub fn len(&self) -> usize {
        self.tabs.len()
    }

    /// True when there are no tabs.
    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    /// Index of the active tab, or `None` when there are no tabs.
    pub fn active_index(&self) -> Option<usize> {
        (!self.tabs.is_empty()).then_some(self.active)
    }

    /// The active tab.
    pub fn active(&self) -> Option<&Tab> {
        self.tabs.get(self.active)
    }

    fn active_mut(&mut self) -> Option<&mut Tab> {
        self.tabs.get_mut(self.active)
    }

    /// A new pane id. Ids start at 1: mods use them as numbers, and 0 is never a pane.
    fn alloc(&mut self) -> PaneId {
        self.next_pane += 1;
        PaneId(self.next_pane)
    }

    /// Appends a tab holding one pane, makes it active and returns that pane.
    pub fn new_tab(&mut self, title: impl Into<String>) -> PaneId {
        let id = self.alloc();
        self.tabs.push(Tab {
            id: id.0,
            root: Node::Leaf(id),
            focused: id,
            title: title.into(),
            zoomed: false,
        });
        self.active = self.tabs.len() - 1;
        id
    }

    /// Removes tab `i` and returns its panes, so the caller can end their sessions.
    /// Returns nothing if `i` is out of range.
    pub fn close_tab(&mut self, i: usize) -> Vec<PaneId> {
        if i >= self.tabs.len() {
            return Vec::new();
        }
        self.remove_tab(i).pane_ids()
    }

    /// Moves tab `from` to position `to`. The active tab stays the active one.
    /// Returns false if either index is out of range.
    pub fn move_tab(&mut self, from: usize, to: usize) -> bool {
        let n = self.tabs.len();
        if from >= n || to >= n {
            return false;
        }
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        self.active = moved_index(self.active, from, to);
        true
    }

    /// Activates tab `i`. Returns false if it is out of range.
    pub fn select(&mut self, i: usize) -> bool {
        if i >= self.tabs.len() {
            return false;
        }
        self.active = i;
        true
    }

    /// Activates the next tab, wrapping around.
    pub fn next_tab(&mut self) {
        if !self.tabs.is_empty() {
            self.active = (self.active + 1) % self.tabs.len();
        }
    }

    /// Activates the previous tab, wrapping around.
    pub fn prev_tab(&mut self) {
        let n = self.tabs.len();
        if n > 0 {
            self.active = (self.active + n - 1) % n;
        }
    }

    /// Renames tab `i`. Returns false if it is out of range.
    pub fn set_title(&mut self, i: usize, title: impl Into<String>) -> bool {
        match self.tabs.get_mut(i) {
            Some(tab) => {
                tab.title = title.into();
                true
            }
            None => false,
        }
    }

    fn remove_tab(&mut self, i: usize) -> Tab {
        let tab = self.tabs.remove(i);
        if self.active > i {
            self.active -= 1;
        }
        self.active = self.active.min(self.tabs.len().saturating_sub(1));
        tab
    }

    /// Splits the focused pane of the active tab. The new pane becomes the second
    /// child (right or bottom) and gets the focus. Returns `None` without tabs.
    pub fn split_focused(&mut self, dir: Dir) -> Option<PaneId> {
        if self.tabs.is_empty() {
            return None;
        }
        let new = self.alloc();
        let tab = self.active_mut()?;
        if !tab.root.split_leaf(tab.focused, dir, new) {
            return None;
        }
        tab.focused = new;
        tab.zoomed = false;
        Some(new)
    }

    /// Closes the focused pane of the active tab.
    pub fn close_focused(&mut self) -> CloseOutcome {
        match self.active() {
            Some(tab) => {
                let id = tab.focused;
                self.close_pane(id)
            }
            None => CloseOutcome::NotFound,
        }
    }

    /// Closes pane `id`, in whichever tab holds it. Its sibling takes the parent's place.
    /// If the closed pane had the focus, the sibling's first pane gets it.
    pub fn close_pane(&mut self, id: PaneId) -> CloseOutcome {
        let Some(i) = self.tabs.iter().position(|t| t.root.contains(id)) else {
            return CloseOutcome::NotFound;
        };
        if self.tabs[i].root.is_leaf(id) {
            self.remove_tab(i);
            return CloseOutcome::TabEmpty;
        }
        let tab = &mut self.tabs[i];
        let root = std::mem::replace(&mut tab.root, Node::Leaf(id));
        match root.remove_below(id) {
            Ok((rest, heir)) => {
                tab.root = rest;
                tab.zoomed = false;
                if tab.focused == id {
                    tab.focused = heir;
                }
                CloseOutcome::Closed { focus: tab.focused }
            }
            Err(root) => {
                tab.root = root;
                CloseOutcome::NotFound
            }
        }
    }

    /// Moves focus to the nearest pane in `dir` that shares part of an edge line
    /// with the focused pane. Returns false if there is none.
    pub fn focus_dir(&mut self, dir: Direction, geo: Geometry) -> bool {
        let Some(tab) = self.active_mut() else {
            return false;
        };
        let panes = tab.full_placement(geo).panes;
        let Some(from) = rect_of(&panes, tab.focused) else {
            return false;
        };
        match nearest(from, tab.focused, dir, &panes) {
            Some(id) => {
                tab.focused = id;
                tab.zoomed = false;
                true
            }
            None => false,
        }
    }

    /// Focuses pane `id` if the active tab holds it. A zoomed tab shows all its panes again
    /// when another pane takes the focus. Returns false if there is no such pane.
    pub fn focus(&mut self, id: PaneId) -> bool {
        let Some(tab) = self.active_mut() else {
            return false;
        };
        if !tab.root.contains(id) {
            return false;
        }
        if tab.focused != id {
            tab.zoomed = false;
        }
        tab.focused = id;
        true
    }

    /// Zooms the focused pane of the active tab to fill it, or shows every pane again. Does
    /// nothing in a tab with one pane. Returns the new state.
    pub fn toggle_zoom(&mut self) -> bool {
        match self.active_mut() {
            Some(tab) if tab.pane_count() > 1 => {
                tab.zoomed = !tab.zoomed;
                tab.zoomed
            }
            _ => false,
        }
    }

    /// Index of the tab that holds pane `id`.
    pub fn tab_of(&self, id: PaneId) -> Option<usize> {
        self.tabs.iter().position(|t| t.root.contains(id))
    }

    /// Focuses the pane under the point `(x, y)`. Returns false on a divider or outside.
    pub fn focus_at(&mut self, x: u32, y: u32, geo: Geometry) -> bool {
        let Some(tab) = self.active_mut() else {
            return false;
        };
        let hit = tab
            .placement(geo)
            .panes
            .iter()
            .find(|(_, r)| r.contains(x, y))
            .map(|(id, _)| *id);
        match hit {
            Some(id) => {
                tab.focused = id;
                true
            }
            None => false,
        }
    }

    /// Moves the edge of the focused pane that faces `dir` by one step, on the nearest
    /// ancestor split that owns that edge. Returns false if no ancestor owns it.
    pub fn resize_focused(&mut self, dir: Direction, geo: Geometry) -> bool {
        let Some(tab) = self.active_mut() else {
            return false;
        };
        if tab.zoomed {
            return false;
        }
        let focused = tab.focused;
        tab.root.resize(geo.area, focused, dir, geo)
    }

    /// The divider of the active tab under the point `(x, y)`, if any.
    pub fn divider_at(&self, x: u32, y: u32, geo: Geometry) -> Option<DividerHandle> {
        let tab = self.active()?;
        tab.placement(geo)
            .dividers
            .into_iter()
            .find(|(_, r)| r.contains(x, y))
            .map(|(handle, _)| handle)
    }

    /// Moves divider `handle` so it sits under the point `(x, y)`, keeping panes at
    /// least `min_pane` long. Returns false if the handle is stale.
    pub fn drag_divider(&mut self, handle: &DividerHandle, x: u32, y: u32, geo: Geometry) -> bool {
        match self.active_mut() {
            Some(tab) if !tab.zoomed => tab.root.drag(geo.area, &handle.0, (x, y), geo),
            _ => false,
        }
    }

    /// Rectangles of the active tab's panes.
    pub fn layout(&self, geo: Geometry) -> Vec<(PaneId, Rect)> {
        self.layout_of(self.active, geo)
    }

    /// Rectangles of the panes of tab `index`, as if it were the active one.
    pub fn layout_of(&self, index: usize, geo: Geometry) -> Vec<(PaneId, Rect)> {
        self.tabs
            .get(index)
            .map(|tab| tab.placement(geo).panes)
            .unwrap_or_default()
    }

    /// Rectangles of the active tab's dividers.
    pub fn dividers(&self, geo: Geometry) -> Vec<(DividerHandle, Rect)> {
        self.active()
            .map(|tab| tab.placement(geo).dividers)
            .unwrap_or_default()
    }
}

impl Node {
    fn split(dir: Dir, ratio: u16, a: Node, b: Node) -> Node {
        Node::Split {
            dir,
            ratio,
            a: Box::new(a),
            b: Box::new(b),
        }
    }

    fn contains(&self, id: PaneId) -> bool {
        match self {
            Node::Leaf(p) => *p == id,
            Node::Split { a, b, .. } => a.contains(id) || b.contains(id),
        }
    }

    fn is_leaf(&self, id: PaneId) -> bool {
        matches!(self, Node::Leaf(p) if *p == id)
    }

    fn count(&self) -> usize {
        match self {
            Node::Leaf(_) => 1,
            Node::Split { a, b, .. } => a.count() + b.count(),
        }
    }

    fn first_leaf(&self) -> PaneId {
        match self {
            Node::Leaf(p) => *p,
            Node::Split { a, .. } => a.first_leaf(),
        }
    }

    fn leaves(&self, out: &mut Vec<PaneId>) {
        match self {
            Node::Leaf(p) => out.push(*p),
            Node::Split { a, b, .. } => {
                a.leaves(out);
                b.leaves(out);
            }
        }
    }

    /// Replaces leaf `target` with a split of `target` and `new`.
    fn split_leaf(&mut self, target: PaneId, dir: Dir, new: PaneId) -> bool {
        match self {
            Node::Leaf(p) if *p == target => {
                *self = Node::split(dir, HALF, Node::Leaf(target), Node::Leaf(new));
                true
            }
            Node::Leaf(_) => false,
            Node::Split { a, b, .. } => {
                a.split_leaf(target, dir, new) || b.split_leaf(target, dir, new)
            }
        }
    }

    /// Removes leaf `id`, which must lie below this split. Returns the rest of the
    /// subtree and the pane that inherits the focus (the sibling's first pane), or
    /// gives the subtree back unchanged if `id` is not below it.
    fn remove_below(self, id: PaneId) -> Result<(Node, PaneId), Node> {
        match self {
            Node::Leaf(_) => Err(self),
            Node::Split { dir, ratio, a, b } => {
                if a.is_leaf(id) {
                    let heir = b.first_leaf();
                    return Ok((*b, heir));
                }
                if b.is_leaf(id) {
                    let heir = a.first_leaf();
                    return Ok((*a, heir));
                }
                match (*a).remove_below(id) {
                    Ok((rest, heir)) => Ok((Node::split(dir, ratio, rest, *b), heir)),
                    Err(a) => match (*b).remove_below(id) {
                        Ok((rest, heir)) => Ok((Node::split(dir, ratio, a, rest), heir)),
                        Err(b) => Err(Node::split(dir, ratio, a, b)),
                    },
                }
            }
        }
    }

    /// Adds this subtree's panes and dividers to `out`. `path` is the route from the root.
    fn place(&self, rect: Rect, divider: u32, path: &mut Vec<bool>, out: &mut Placement) {
        match self {
            Node::Leaf(id) => out.panes.push((*id, rect)),
            Node::Split { dir, ratio, a, b } => {
                let (ra, rd, rb) = split_rect(rect, *dir, *ratio, divider);
                out.dividers.push((DividerHandle(path.clone()), rd));
                path.push(false);
                a.place(ra, divider, path, out);
                path.pop();
                path.push(true);
                b.place(rb, divider, path, out);
                path.pop();
            }
        }
    }

    /// Moves the edge of `target` that faces `dir` on the nearest owning ancestor.
    fn resize(&mut self, rect: Rect, target: PaneId, dir: Direction, geo: Geometry) -> bool {
        let Node::Split {
            dir: split_dir,
            ratio,
            a,
            b,
        } = self
        else {
            return false;
        };
        let (ra, _, rb) = split_rect(rect, *split_dir, *ratio, geo.divider);
        let in_a = if a.contains(target) {
            true
        } else if b.contains(target) {
            false
        } else {
            return false;
        };
        let (child, child_rect) = if in_a { (a, ra) } else { (b, rb) };
        if child.resize(child_rect, target, dir, geo) {
            return true;
        }
        // The edge is owned here when the pane sits in `a` and moves right/down, or sits
        // in `b` and moves left/up. Both cases mean `in_a == dir.forward()`.
        if *split_dir != dir.axis() || in_a != dir.forward() {
            return false;
        }
        let sign = if dir.forward() { 1 } else { -1 };
        let avail = available(extent_of(rect, *split_dir), geo.divider);
        let wanted = i64::from(*ratio) + sign * i64::from(RESIZE_STEP);
        if let Some(clamped) = clamp_ratio(wanted, avail, geo.min_pane) {
            *ratio = clamped;
        }
        true
    }

    /// Sets the ratio of the split at `path` so its divider sits under `point`.
    fn drag(&mut self, rect: Rect, path: &[bool], point: (u32, u32), geo: Geometry) -> bool {
        let Node::Split { dir, ratio, a, b } = self else {
            return false;
        };
        let (ra, _, rb) = split_rect(rect, *dir, *ratio, geo.divider);
        match path.split_first() {
            None => {
                let (start, extent) = axis_span(rect, *dir);
                let pos = match dir {
                    Dir::Vertical => point.0,
                    Dir::Horizontal => point.1,
                };
                let avail = available(extent, geo.divider);
                let half_divider = geo.divider.min(extent) / 2;
                let offset = pos.saturating_sub(start).saturating_sub(half_divider);
                let wanted = ratio_for_offset(offset, avail);
                if let Some(clamped) = clamp_ratio(wanted, avail, geo.min_pane) {
                    *ratio = clamped;
                }
                true
            }
            Some((&first, rest)) => {
                let (child, child_rect) = if first { (b, rb) } else { (a, ra) };
                child.drag(child_rect, rest, point, geo)
            }
        }
    }
}

/// Position of tab index `i` after the tab at `from` has moved to `to`.
fn moved_index(i: usize, from: usize, to: usize) -> usize {
    if i == from {
        return to;
    }
    let without = if i > from { i - 1 } else { i };
    if without >= to {
        without + 1
    } else {
        without
    }
}

/// `(start, length)` of `rect` along the axis of `dir`.
fn axis_span(rect: Rect, dir: Dir) -> (u32, u32) {
    match dir {
        Dir::Vertical => (rect.x, rect.w),
        Dir::Horizontal => (rect.y, rect.h),
    }
}

fn extent_of(rect: Rect, dir: Dir) -> u32 {
    axis_span(rect, dir).1
}

/// Space left for the two children once the divider is taken out.
fn available(extent: u32, divider: u32) -> u32 {
    extent - divider.min(extent)
}

/// Splits `rect` into the first child, the divider and the second child.
fn split_rect(rect: Rect, dir: Dir, ratio: u16, divider: u32) -> (Rect, Rect, Rect) {
    let (start, extent) = axis_span(rect, dir);
    let div = divider.min(extent);
    let avail = extent - div;
    let first = (u64::from(avail) * u64::from(ratio.min(RATIO_ONE)) / 1000) as u32;
    let second = avail - first;
    let piece = |at: u32, len: u32| match dir {
        Dir::Vertical => Rect {
            x: at,
            y: rect.y,
            w: len,
            h: rect.h,
        },
        Dir::Horizontal => Rect {
            x: rect.x,
            y: at,
            w: rect.w,
            h: len,
        },
    };
    (
        piece(start, first),
        piece(start + first, div),
        piece(start + first + div, second),
    )
}

/// Permille ratio that puts the first child at `offset` units of `avail` (rounded).
/// Returns 0 when `avail` is 0, which `clamp_ratio` then rejects.
fn ratio_for_offset(offset: u32, avail: u32) -> i64 {
    if avail == 0 {
        return 0;
    }
    let (offset, avail) = (u64::from(offset), u64::from(avail));
    ((offset * 1000 + avail / 2) / avail) as i64
}

/// Clamps `ratio` so both children keep at least `min` units out of `avail`.
/// Returns `None` if no ratio can do that, because the space is too small.
fn clamp_ratio(ratio: i64, avail: u32, min: u32) -> Option<u16> {
    if avail == 0 || 2 * u64::from(min) > u64::from(avail) {
        return None;
    }
    let (avail, min) = (i64::from(avail), i64::from(min));
    // Smallest ratio giving the first child >= min, and largest giving the second child >= min.
    let lo = (min * 1000 + avail - 1) / avail;
    let hi = (1000 * (avail - min + 1) + avail - 1) / avail - 1;
    u16::try_from(ratio.clamp(lo, hi.min(1000))).ok()
}

fn rect_of(panes: &[(PaneId, Rect)], id: PaneId) -> Option<Rect> {
    panes.iter().find(|(p, _)| *p == id).map(|(_, r)| *r)
}

/// The pane nearest to `from` in direction `dir`, ignoring `from_id` itself. Among equally
/// near panes, the one overlapping `from` the most wins, then the topmost, then the leftmost.
fn nearest(
    from: Rect,
    from_id: PaneId,
    dir: Direction,
    panes: &[(PaneId, Rect)],
) -> Option<PaneId> {
    panes
        .iter()
        .filter(|(id, _)| *id != from_id)
        .filter_map(|&(id, r)| {
            let (gap, overlap) = gap_and_overlap(from, r, dir)?;
            Some(((gap, Reverse(overlap), r.y, r.x), id))
        })
        .min_by_key(|(key, _)| *key)
        .map(|(_, id)| id)
}

/// Distance from `from` to `r` in direction `dir`, and how far their edges overlap.
/// `None` if `r` does not lie that way or shares no edge line with `from`.
fn gap_and_overlap(from: Rect, r: Rect, dir: Direction) -> Option<(u32, u32)> {
    let (gap, overlap) = match dir {
        Direction::Right => (
            r.x.checked_sub(from.right())?,
            span_overlap(from.y, from.bottom(), r.y, r.bottom()),
        ),
        Direction::Left => (
            from.x.checked_sub(r.right())?,
            span_overlap(from.y, from.bottom(), r.y, r.bottom()),
        ),
        Direction::Down => (
            r.y.checked_sub(from.bottom())?,
            span_overlap(from.x, from.right(), r.x, r.right()),
        ),
        Direction::Up => (
            from.y.checked_sub(r.bottom())?,
            span_overlap(from.x, from.right(), r.x, r.right()),
        ),
    };
    (overlap > 0).then_some((gap, overlap))
}

fn span_overlap(a0: u32, a1: u32, b0: u32, b1: u32) -> u32 {
    a1.min(b1).saturating_sub(a0.max(b0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leaf(n: u32) -> Node {
        Node::Leaf(PaneId(n))
    }

    fn geo(w: u32, h: u32, divider: u32, min_pane: u32) -> Geometry {
        Geometry {
            area: Rect { x: 0, y: 0, w, h },
            divider,
            min_pane,
        }
    }

    /// Tabs holding one tab with `root`, focused on pane `focused`.
    fn one_tab(root: Node, focused: u32) -> Tabs {
        Tabs {
            tabs: vec![Tab {
                id: 0,
                root,
                focused: PaneId(focused),
                title: "t".into(),
                zoomed: false,
            }],
            active: 0,
            next_pane: 100,
        }
    }

    /// 2x2 grid without dividers. Panes: 0 top-left, 1 top-right, 2 bottom-left, 3 bottom-right.
    fn grid_2x2() -> Tabs {
        let left = Node::split(Dir::Horizontal, HALF, leaf(0), leaf(2));
        let right = Node::split(Dir::Horizontal, HALF, leaf(1), leaf(3));
        one_tab(Node::split(Dir::Vertical, HALF, left, right), 0)
    }

    fn rect_in(tabs: &Tabs, id: u32, g: Geometry) -> Rect {
        rect_of(&tabs.layout(g), PaneId(id)).expect("pane is placed")
    }

    fn focused(tabs: &Tabs) -> u32 {
        tabs.active().expect("active tab").focused().0
    }

    fn set_focus(tabs: &mut Tabs, id: u32) {
        let i = tabs.active_index().expect("active tab");
        tabs.tabs[i].focused = PaneId(id);
    }

    fn root_of(tabs: &Tabs) -> &Node {
        tabs.active().expect("active tab").root()
    }

    fn all_leaves(tabs: &Tabs) -> Vec<PaneId> {
        tabs.tabs().iter().flat_map(Tab::pane_ids).collect()
    }

    /// Asserts that the active tab's panes and dividers cover every cell of the area exactly once.
    fn assert_tiles(tabs: &Tabs, g: Geometry) {
        let area = g.area;
        let mut hits = vec![0u32; (area.w * area.h) as usize];
        let rects: Vec<Rect> = tabs
            .layout(g)
            .into_iter()
            .map(|(_, r)| r)
            .chain(tabs.dividers(g).into_iter().map(|(_, r)| r))
            .collect();
        for r in rects {
            let inside = r.x >= area.x
                && r.y >= area.y
                && r.x + r.w <= area.x + area.w
                && r.y + r.h <= area.y + area.h;
            assert!(inside, "{r:?} leaves the area {area:?}");
            for y in r.y..r.y + r.h {
                for x in r.x..r.x + r.w {
                    hits[((y - area.y) * area.w + (x - area.x)) as usize] += 1;
                }
            }
        }
        assert!(
            hits.iter().all(|&n| n == 1),
            "cells not covered exactly once in {g:?}: {hits:?}"
        );
    }

    /// Checks the invariants that must hold after any sequence of operations.
    fn check_invariants(tabs: &Tabs, g: Geometry) {
        let mut ids = all_leaves(tabs);
        ids.sort_by_key(|p| p.0);
        let total = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), total, "pane ids must be unique");
        for tab in tabs.tabs() {
            assert!(
                tab.pane_ids().contains(&tab.focused()),
                "focused pane must exist"
            );
        }
        match tabs.active_index() {
            Some(i) => {
                assert!(i < tabs.len());
                let active = tabs.active().expect("active tab");
                assert_eq!(tabs.layout(g).len(), active.pane_ids().len());
                assert_tiles(tabs, g);
            }
            None => {
                assert!(tabs.is_empty());
                assert!(tabs.layout(g).is_empty());
            }
        }
    }

    /// Tiny xorshift generator, so the random-operation test needs no crates.
    struct Rng(u64);

    impl Rng {
        fn next_u64(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }

        /// Value in `0..n`. `n` must be non-zero.
        fn below(&mut self, n: u64) -> u64 {
            self.next_u64() % n
        }
    }

    fn random_op(tabs: &mut Tabs, rng: &mut Rng, g: Geometry) {
        let count = tabs.len().max(1) as u64;
        let index = rng.below(count) as usize;
        let dirs = [
            Direction::Left,
            Direction::Right,
            Direction::Up,
            Direction::Down,
        ];
        let dir = dirs[rng.below(4) as usize];
        let x = rng.below(u64::from(g.area.w)) as u32;
        let y = rng.below(u64::from(g.area.h)) as u32;
        let leaves = all_leaves(tabs);
        match rng.below(15) {
            0 if tabs.len() < 5 => {
                tabs.new_tab("x");
            }
            1 => {
                tabs.close_tab(index);
            }
            2 => {
                let to = rng.below(count) as usize;
                tabs.move_tab(index, to);
            }
            3 => tabs.next_tab(),
            4 => tabs.prev_tab(),
            5 => {
                tabs.select(index);
            }
            6 | 7 if leaves.len() < 10 => {
                let split = if rng.below(2) == 0 {
                    Dir::Horizontal
                } else {
                    Dir::Vertical
                };
                tabs.split_focused(split);
            }
            8 => {
                tabs.close_focused();
            }
            9 if !leaves.is_empty() => {
                let id = leaves[rng.below(leaves.len() as u64) as usize];
                tabs.close_pane(id);
            }
            10 => {
                tabs.focus_dir(dir, g);
            }
            11 => {
                tabs.focus_at(x, y, g);
            }
            12 => {
                tabs.resize_focused(dir, g);
            }
            _ => {
                let dividers = tabs.dividers(g);
                if !dividers.is_empty() {
                    let (handle, _) = &dividers[rng.below(dividers.len() as u64) as usize];
                    tabs.drag_divider(handle, x, y, g);
                }
            }
        }
    }

    #[test]
    fn new_tab_activates_and_holds_one_pane() {
        let mut t = Tabs::default();
        assert!(t.is_empty());
        assert_eq!(t.active_index(), None);
        let a = t.new_tab("a");
        let b = t.new_tab(String::from("b"));
        assert_eq!(t.len(), 2);
        assert_eq!(t.active_index(), Some(1));
        assert_eq!(t.active().unwrap().focused(), b);
        assert_eq!(t.active().unwrap().title(), "b");
        assert_ne!(a, b);
        let g = geo(100, 50, 0, 0);
        assert_eq!(
            t.layout(g),
            vec![(
                b,
                Rect {
                    x: 0,
                    y: 0,
                    w: 100,
                    h: 50
                }
            )]
        );
    }

    #[test]
    fn set_title_renames_only_existing_tabs() {
        let mut t = Tabs::default();
        t.new_tab("a");
        assert!(t.set_title(0, "renamed"));
        assert!(!t.set_title(3, "nope"));
        assert_eq!(t.tabs()[0].title(), "renamed");
    }

    #[test]
    fn select_and_cycle_tabs_with_wrap() {
        let mut t = Tabs::default();
        t.new_tab("a");
        t.new_tab("b");
        t.new_tab("c");
        assert!(t.select(0));
        assert!(!t.select(9));
        assert_eq!(t.active_index(), Some(0));
        t.prev_tab();
        assert_eq!(t.active_index(), Some(2));
        t.next_tab();
        assert_eq!(t.active_index(), Some(0));
        t.next_tab();
        assert_eq!(t.active().unwrap().title(), "b");
        Tabs::default().next_tab();
        Tabs::default().prev_tab();
    }

    #[test]
    fn move_tab_keeps_the_active_tab_active() {
        let names = ["a", "b", "c", "d"];
        for from in 0..4 {
            for to in 0..4 {
                for active in 0..4 {
                    let mut t = Tabs::default();
                    for name in names {
                        t.new_tab(name);
                    }
                    t.select(active);
                    assert!(t.move_tab(from, to));
                    let mut model = names.to_vec();
                    let moved = model.remove(from);
                    model.insert(to, moved);
                    let titles: Vec<&str> = t.tabs().iter().map(Tab::title).collect();
                    assert_eq!(titles, model, "move {from}->{to}");
                    assert_eq!(t.active().unwrap().title(), names[active]);
                }
            }
        }
    }

    #[test]
    fn move_tab_rejects_bad_indices() {
        let mut t = Tabs::default();
        t.new_tab("a");
        assert!(!t.move_tab(0, 1));
        assert!(!t.move_tab(1, 0));
        assert!(t.move_tab(0, 0));
    }

    #[test]
    fn close_tab_keeps_active_tab_sensible() {
        let make = || {
            let mut t = Tabs::default();
            for name in ["a", "b", "c"] {
                t.new_tab(name);
            }
            t
        };
        let mut t = make();
        t.select(1);
        assert_eq!(t.close_tab(0).len(), 1);
        assert_eq!(t.active().unwrap().title(), "b");

        let mut t = make();
        t.select(1);
        t.close_tab(1);
        assert_eq!(t.active().unwrap().title(), "c");

        let mut t = make();
        t.select(2);
        t.close_tab(2);
        assert_eq!(t.active().unwrap().title(), "b");

        let mut t = make();
        t.select(2);
        t.close_tab(0);
        assert_eq!(t.active().unwrap().title(), "c");

        assert!(t.close_tab(9).is_empty());
    }

    #[test]
    fn close_tab_returns_every_pane_of_that_tab() {
        let mut t = Tabs::default();
        let p0 = t.new_tab("a");
        let p1 = t.split_focused(Dir::Vertical).unwrap();
        let p2 = t.new_tab("b");
        let mut gone = t.close_tab(0);
        gone.sort_by_key(|p| p.0);
        assert_eq!(gone, vec![p0, p1]);
        assert_eq!(t.len(), 1);
        assert_eq!(t.active().unwrap().focused(), p2);
    }

    #[test]
    fn split_on_empty_or_missing_focus_returns_none() {
        let mut t = Tabs::default();
        assert_eq!(t.split_focused(Dir::Vertical), None);
        assert_eq!(t.close_focused(), CloseOutcome::NotFound);
    }

    #[test]
    fn nested_splits_place_panes_and_dividers_exactly() {
        let mut t = Tabs::default();
        let p0 = t.new_tab("a");
        let p1 = t.split_focused(Dir::Vertical).unwrap();
        let p2 = t.split_focused(Dir::Horizontal).unwrap();
        assert_eq!(focused(&t), p2.0);
        let g = geo(100, 50, 2, 0);
        assert_eq!(
            rect_in(&t, p0.0, g),
            Rect {
                x: 0,
                y: 0,
                w: 49,
                h: 50
            }
        );
        assert_eq!(
            rect_in(&t, p1.0, g),
            Rect {
                x: 51,
                y: 0,
                w: 49,
                h: 24
            }
        );
        assert_eq!(
            rect_in(&t, p2.0, g),
            Rect {
                x: 51,
                y: 26,
                w: 49,
                h: 24
            }
        );
        let dividers: Vec<Rect> = t.dividers(g).into_iter().map(|(_, r)| r).collect();
        assert_eq!(
            dividers,
            vec![
                Rect {
                    x: 49,
                    y: 0,
                    w: 2,
                    h: 50
                },
                Rect {
                    x: 51,
                    y: 24,
                    w: 49,
                    h: 2
                },
            ]
        );
        assert_tiles(&t, g);
    }

    #[test]
    fn closing_first_child_lets_the_sibling_take_its_place() {
        let mut t = one_tab(
            Node::split(
                Dir::Vertical,
                HALF,
                leaf(0),
                Node::split(Dir::Horizontal, 300, leaf(1), leaf(2)),
            ),
            0,
        );
        assert_eq!(
            t.close_pane(PaneId(0)),
            CloseOutcome::Closed { focus: PaneId(1) }
        );
        assert_eq!(
            root_of(&t),
            &Node::split(Dir::Horizontal, 300, leaf(1), leaf(2))
        );
    }

    #[test]
    fn closing_a_nested_pane_collapses_its_split() {
        let mut t = one_tab(
            Node::split(
                Dir::Vertical,
                700,
                leaf(0),
                Node::split(Dir::Horizontal, 300, leaf(1), leaf(2)),
            ),
            2,
        );
        assert_eq!(
            t.close_pane(PaneId(2)),
            CloseOutcome::Closed { focus: PaneId(1) }
        );
        assert_eq!(
            root_of(&t),
            &Node::split(Dir::Vertical, 700, leaf(0), leaf(1))
        );
    }

    #[test]
    fn closing_deep_panes_keeps_other_branches_intact() {
        // V(0, H(1, V(2, 3)))
        let root = || {
            Node::split(
                Dir::Vertical,
                HALF,
                leaf(0),
                Node::split(
                    Dir::Horizontal,
                    HALF,
                    leaf(1),
                    Node::split(Dir::Vertical, 400, leaf(2), leaf(3)),
                ),
            )
        };
        let mut t = one_tab(root(), 0);
        assert_eq!(
            t.close_pane(PaneId(1)),
            CloseOutcome::Closed { focus: PaneId(0) }
        );
        assert_eq!(
            root_of(&t),
            &Node::split(
                Dir::Vertical,
                HALF,
                leaf(0),
                Node::split(Dir::Vertical, 400, leaf(2), leaf(3))
            )
        );
        t.close_pane(PaneId(3));
        assert_eq!(
            root_of(&t),
            &Node::split(Dir::Vertical, HALF, leaf(0), leaf(2))
        );
    }

    #[test]
    fn closing_the_focused_pane_moves_focus_to_its_sibling() {
        let mut t = one_tab(
            Node::split(
                Dir::Vertical,
                HALF,
                leaf(0),
                Node::split(Dir::Horizontal, HALF, leaf(1), leaf(2)),
            ),
            1,
        );
        assert_eq!(t.close_focused(), CloseOutcome::Closed { focus: PaneId(2) });
        assert_eq!(focused(&t), 2);
    }

    #[test]
    fn closing_an_unfocused_pane_keeps_focus() {
        let mut t = one_tab(
            Node::split(
                Dir::Vertical,
                HALF,
                leaf(0),
                Node::split(Dir::Horizontal, HALF, leaf(1), leaf(2)),
            ),
            0,
        );
        assert_eq!(
            t.close_pane(PaneId(2)),
            CloseOutcome::Closed { focus: PaneId(0) }
        );
        assert_eq!(focused(&t), 0);
    }

    #[test]
    fn closing_the_last_pane_removes_its_tab() {
        let mut t = Tabs::default();
        t.new_tab("first");
        let second = t.new_tab("second");
        assert_eq!(t.close_pane(second), CloseOutcome::TabEmpty);
        assert_eq!(t.len(), 1);
        assert_eq!(t.active_index(), Some(0));
        assert_eq!(t.active().unwrap().title(), "first");

        assert_eq!(t.close_focused(), CloseOutcome::TabEmpty);
        assert!(t.is_empty());
        assert_eq!(t.active_index(), None);
        assert_eq!(t.close_focused(), CloseOutcome::NotFound);
    }

    #[test]
    fn closing_unknown_or_already_closed_pane_is_not_found() {
        let mut t = Tabs::default();
        let a = t.new_tab("a");
        let b = t.split_focused(Dir::Vertical).unwrap();
        assert_eq!(t.close_pane(PaneId(999)), CloseOutcome::NotFound);
        assert_eq!(t.close_pane(b), CloseOutcome::Closed { focus: a });
        assert_eq!(t.close_pane(b), CloseOutcome::NotFound);
    }

    #[test]
    fn closing_a_pane_in_a_background_tab_leaves_the_active_tab_alone() {
        let mut t = Tabs::default();
        let bg = t.new_tab("bg");
        let split = t.split_focused(Dir::Vertical).unwrap();
        let other = t.new_tab("fg");
        assert_eq!(t.close_pane(split), CloseOutcome::Closed { focus: bg });
        assert_eq!(t.active_index(), Some(1));
        assert_eq!(t.active().unwrap().focused(), other);
    }

    #[test]
    fn focus_dir_moves_between_2x2_grid_cells() {
        use Direction::{Down, Left, Right, Up};
        let g = geo(100, 50, 0, 0);
        let cases: [(u32, Direction, Option<u32>); 16] = [
            (0, Right, Some(1)),
            (0, Down, Some(2)),
            (0, Left, None),
            (0, Up, None),
            (1, Left, Some(0)),
            (1, Down, Some(3)),
            (1, Right, None),
            (1, Up, None),
            (2, Up, Some(0)),
            (2, Right, Some(3)),
            (2, Left, None),
            (2, Down, None),
            (3, Up, Some(1)),
            (3, Left, Some(2)),
            (3, Right, None),
            (3, Down, None),
        ];
        for (from, dir, expected) in cases {
            let mut t = grid_2x2();
            set_focus(&mut t, from);
            let moved = t.focus_dir(dir, g);
            match expected {
                Some(to) => {
                    assert!(moved, "{from} {dir:?}");
                    assert_eq!(focused(&t), to, "{from} {dir:?}");
                }
                None => {
                    assert!(!moved, "{from} {dir:?}");
                    assert_eq!(focused(&t), from, "{from} {dir:?}");
                }
            }
        }
    }

    #[test]
    fn focus_dir_picks_the_nearest_pane() {
        let g = geo(100, 50, 0, 0);
        // Pane 0 sees pane 1 (touching) before pane 2 (25 further right).
        let mut t = one_tab(
            Node::split(
                Dir::Vertical,
                HALF,
                leaf(0),
                Node::split(Dir::Vertical, HALF, leaf(1), leaf(2)),
            ),
            0,
        );
        assert!(t.focus_dir(Direction::Right, g));
        assert_eq!(focused(&t), 1);
        assert!(t.focus_dir(Direction::Right, g));
        assert_eq!(focused(&t), 2);
    }

    #[test]
    fn focus_dir_prefers_larger_overlap_then_topmost() {
        let g = geo(100, 50, 0, 0);
        // Right column: pane 1 is 20 tall (top), pane 2 is 30 tall. Pane 0 spans both.
        let mut t = one_tab(
            Node::split(
                Dir::Vertical,
                HALF,
                leaf(0),
                Node::split(Dir::Horizontal, 400, leaf(1), leaf(2)),
            ),
            0,
        );
        assert!(t.focus_dir(Direction::Right, g));
        assert_eq!(focused(&t), 2);
        // Equal overlap: the topmost wins.
        let mut t = one_tab(
            Node::split(
                Dir::Vertical,
                HALF,
                leaf(0),
                Node::split(Dir::Horizontal, HALF, leaf(1), leaf(2)),
            ),
            0,
        );
        assert!(t.focus_dir(Direction::Right, g));
        assert_eq!(focused(&t), 1);
    }

    #[test]
    fn focus_at_hits_panes_but_not_dividers() {
        let mut t = one_tab(Node::split(Dir::Vertical, HALF, leaf(0), leaf(1)), 1);
        let g = geo(100, 50, 2, 0);
        assert!(t.focus_at(10, 10, g));
        assert_eq!(focused(&t), 0);
        // Divider occupies x = 49 and 50.
        assert!(!t.focus_at(50, 10, g));
        assert_eq!(focused(&t), 0);
        assert!(t.focus_at(99, 49, g));
        assert_eq!(focused(&t), 1);
        assert!(!t.focus_at(100, 10, g));
        assert_eq!(focused(&t), 1);
    }

    #[test]
    fn divider_at_reports_only_divider_points() {
        let t = one_tab(
            Node::split(
                Dir::Vertical,
                HALF,
                leaf(0),
                Node::split(Dir::Horizontal, HALF, leaf(1), leaf(2)),
            ),
            0,
        );
        let g = geo(100, 50, 2, 0);
        let vertical = t.divider_at(49, 10, g).expect("vertical divider");
        assert!(t.divider_at(50, 10, g).is_some());
        assert!(t.divider_at(48, 10, g).is_none());
        assert!(t.divider_at(51, 10, g).is_none());
        // Horizontal divider inside the right column, at y = 24 and 25.
        let horizontal = t.divider_at(70, 24, g).expect("horizontal divider");
        assert_ne!(vertical, horizontal);
        assert!(t.divider_at(70, 23, g).is_none());
    }

    #[test]
    fn resize_moves_the_nearest_owning_edge() {
        let g = geo(100, 50, 0, 0);
        let base = || {
            one_tab(
                Node::split(
                    Dir::Vertical,
                    HALF,
                    leaf(0),
                    Node::split(Dir::Horizontal, HALF, leaf(1), leaf(2)),
                ),
                0,
            )
        };
        // Pane 0's right edge is the root divider.
        let mut t = base();
        assert!(t.resize_focused(Direction::Right, g));
        assert_eq!(rect_in(&t, 0, g).w, 55);

        // Pane 0 has no edge to its left inside the tree.
        let mut t = base();
        assert!(!t.resize_focused(Direction::Left, g));
        assert_eq!(rect_in(&t, 0, g).w, 50);

        // Pane 2 (bottom right) moves its top edge up: the horizontal split owns it.
        let mut t = base();
        set_focus(&mut t, 2);
        assert!(t.resize_focused(Direction::Up, g));
        assert_eq!(rect_in(&t, 1, g).h, 22);
        assert_eq!(rect_in(&t, 2, g).h, 28);

        // Pane 1 cannot move the root divider rightwards, but moves the horizontal one down.
        let mut t = base();
        set_focus(&mut t, 1);
        assert!(!t.resize_focused(Direction::Right, g));
        assert!(t.resize_focused(Direction::Down, g));
        assert_eq!(rect_in(&t, 1, g).h, 27);
        assert_eq!(rect_in(&t, 2, g).h, 23);
    }

    #[test]
    fn resize_stops_at_the_minimum_pane_size() {
        let g = geo(100, 50, 0, 10);
        let mut t = one_tab(Node::split(Dir::Vertical, HALF, leaf(0), leaf(1)), 0);
        for _ in 0..40 {
            t.resize_focused(Direction::Right, g);
        }
        assert_eq!(rect_in(&t, 1, g).w, 10);
        assert_eq!(rect_in(&t, 0, g).w, 90);

        set_focus(&mut t, 1);
        for _ in 0..40 {
            t.resize_focused(Direction::Left, g);
        }
        assert_eq!(rect_in(&t, 0, g).w, 10);
        assert_eq!(rect_in(&t, 1, g).w, 90);
    }

    #[test]
    fn clamp_ratio_gives_the_exact_feasible_interval() {
        fn sizes_ok(r: i64, avail: u32, min: u32) -> bool {
            let first = i64::from(avail) * r / 1000;
            let second = i64::from(avail) - first;
            first >= i64::from(min) && second >= i64::from(min)
        }
        for avail in 1..=80u32 {
            for min in 0..=25u32 {
                let feasible: Vec<i64> =
                    (0..=1000i64).filter(|&r| sizes_ok(r, avail, min)).collect();
                for r in -50..=1050i64 {
                    let got = clamp_ratio(r, avail, min);
                    match (feasible.first(), feasible.last()) {
                        (Some(&lo), Some(&hi)) => {
                            let want = u16::try_from(r.clamp(lo, hi)).ok();
                            assert_eq!(got, want, "avail {avail} min {min} ratio {r}");
                        }
                        _ => assert_eq!(got, None, "avail {avail} min {min}"),
                    }
                }
            }
        }
    }

    #[test]
    fn drag_moves_the_divider_under_the_pointer_and_clamps() {
        let g = geo(100, 50, 2, 10);
        let mut t = one_tab(Node::split(Dir::Vertical, HALF, leaf(0), leaf(1)), 0);
        let handle = t.divider_at(49, 10, g).expect("divider");
        assert!(t.drag_divider(&handle, 30, 10, g));
        assert_eq!(rect_in(&t, 0, g).w, 29);
        assert!(t.drag_divider(&handle, 0, 10, g));
        assert_eq!(rect_in(&t, 0, g).w, 10);
        assert!(t.drag_divider(&handle, 99, 10, g));
        assert_eq!(rect_in(&t, 1, g).w, 10);
    }

    #[test]
    fn drag_lands_within_one_cell_of_the_pointer() {
        let g = geo(100, 50, 2, 0);
        for x in 5..95 {
            let mut t = one_tab(Node::split(Dir::Vertical, HALF, leaf(0), leaf(1)), 0);
            let handle = t.divider_at(49, 10, g).expect("divider");
            assert!(t.drag_divider(&handle, x, 10, g));
            let w = rect_in(&t, 0, g).w;
            assert!(w.abs_diff(x - 1) <= 1, "pointer {x} gave left pane {w}");
        }
    }

    #[test]
    fn drag_works_on_nested_dividers() {
        let g = geo(100, 50, 2, 0);
        let mut t = one_tab(
            Node::split(
                Dir::Vertical,
                HALF,
                leaf(0),
                Node::split(Dir::Horizontal, HALF, leaf(1), leaf(2)),
            ),
            0,
        );
        let handle = t.divider_at(70, 24, g).expect("horizontal divider");
        assert!(t.drag_divider(&handle, 70, 10, g));
        assert_eq!(rect_in(&t, 1, g).h, 9);
        assert_eq!(rect_in(&t, 2, g).h, 39);
    }

    #[test]
    fn stale_or_empty_handles_do_nothing() {
        let mut t = Tabs::default();
        let stale = DividerHandle(vec![true, true, true]);
        assert!(!t.drag_divider(&stale, 1, 1, geo(10, 10, 1, 0)));
        t.new_tab("a");
        assert!(!t.drag_divider(&stale, 1, 1, geo(10, 10, 1, 0)));
    }

    #[test]
    fn rects_tile_the_area_for_many_shapes() {
        let tree = || {
            Node::split(
                Dir::Vertical,
                300,
                Node::split(Dir::Horizontal, 700, leaf(0), leaf(1)),
                Node::split(
                    Dir::Horizontal,
                    123,
                    leaf(2),
                    Node::split(Dir::Vertical, 999, leaf(3), leaf(4)),
                ),
            )
        };
        for (w, h) in [
            (0, 0),
            (1, 1),
            (0, 5),
            (5, 0),
            (7, 3),
            (13, 9),
            (100, 50),
            (81, 37),
        ] {
            for divider in [0, 1, 2, 5] {
                let t = one_tab(tree(), 0);
                let g = Geometry {
                    area: Rect { x: 3, y: 2, w, h },
                    divider,
                    min_pane: 0,
                };
                assert_tiles(&t, g);
                assert_eq!(t.layout(g).len(), 5);
                assert_eq!(t.dividers(g).len(), 4);
            }
        }
    }

    #[test]
    fn random_operations_keep_invariants() {
        let (mut most_tabs, mut most_panes) = (0, 0);
        for seed in 1..=12u64 {
            let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
            let g = geo(60, 30, 1, 2);
            let mut t = Tabs::default();
            t.new_tab("seed");
            for _ in 0..600 {
                random_op(&mut t, &mut rng, g);
                check_invariants(&t, g);
                most_tabs = most_tabs.max(t.len());
                most_panes = most_panes.max(all_leaves(&t).len());
            }
        }
        // The run must actually exercise several tabs and splits, not stay trivial.
        assert!(most_tabs >= 3, "only {most_tabs} tabs were reached");
        assert!(most_panes >= 6, "only {most_panes} panes were reached");
    }

    #[test]
    fn resize_and_drag_keep_ratio_when_space_cannot_fit_both_minimums() {
        // 10 wide with a 2-wide divider leaves 8 cells: two panes of 6 cannot fit.
        let g = geo(10, 10, 2, 6);
        let mut t = one_tab(Node::split(Dir::Vertical, 400, leaf(0), leaf(1)), 0);
        let before = rect_in(&t, 0, g);
        assert!(t.resize_focused(Direction::Right, g));
        assert_eq!(rect_in(&t, 0, g), before);
        let handle = t.divider_at(3, 5, g).expect("divider");
        assert!(t.drag_divider(&handle, 8, 5, g));
        assert_eq!(rect_in(&t, 0, g), before);
    }

    /// One big pane on the left, two stacked on the right, the upper one split again.
    fn uneven() -> Tabs {
        let right_top = Node::split(Dir::Vertical, 300, leaf(1), leaf(2));
        let right = Node::split(Dir::Horizontal, 700, right_top, leaf(3));
        one_tab(Node::split(Dir::Vertical, 600, leaf(0), right), 0)
    }

    #[test]
    fn focus_follows_edges_in_an_uneven_tree() {
        let g = geo(101, 41, 1, 2);
        let mut t = uneven();
        // Left pane: the neighbour on its right is the one that overlaps it most (the tall
        // upper one), not the short pane at the bottom.
        assert!(t.focus_dir(Direction::Right, g));
        assert_eq!(focused(&t), 1);
        assert!(t.focus_dir(Direction::Right, g));
        assert_eq!(focused(&t), 2);
        assert!(!t.focus_dir(Direction::Right, g));
        assert!(t.focus_dir(Direction::Down, g));
        assert_eq!(focused(&t), 3);
        // From the wide bottom pane, up reaches the pane that shares most of its top edge.
        assert!(t.focus_dir(Direction::Up, g));
        assert_eq!(focused(&t), 2);
        assert!(t.focus_dir(Direction::Left, g));
        assert_eq!(focused(&t), 1);
        assert!(t.focus_dir(Direction::Left, g));
        assert_eq!(focused(&t), 0);
        assert!(!t.focus_dir(Direction::Left, g));
        assert!(!t.focus_dir(Direction::Up, g));
    }

    #[test]
    fn focus_by_id_only_reaches_panes_of_the_active_tab() {
        let mut t = uneven();
        let other = t.new_tab("other");
        assert!(!t.focus(PaneId(2)));
        assert!(t.focus(other));
        t.select(0);
        assert!(t.focus(PaneId(2)));
        assert_eq!(focused(&t), 2);
        assert_eq!(t.tab_of(PaneId(3)), Some(0));
        assert_eq!(t.tab_of(other), Some(1));
        assert_eq!(t.tab_of(PaneId(77)), None);
    }

    #[test]
    fn a_tab_keeps_its_id_while_its_panes_come_and_go() {
        let mut t = Tabs::default();
        let first = t.new_tab("a");
        let second = t.new_tab("b");
        let ids = |t: &Tabs| t.tabs().iter().map(Tab::id).collect::<Vec<_>>();
        assert_eq!(ids(&t), [first.value(), second.value()]);
        t.split_focused(Dir::Vertical);
        t.close_pane(second);
        t.move_tab(1, 0);
        assert_eq!(ids(&t), [second.value(), first.value()]);
        assert_eq!(t.tabs()[0].pane_count(), 1);
        assert_ne!(t.tabs()[0].focused(), second, "the first pane left");
    }

    #[test]
    fn zoom_shows_only_the_focused_pane_and_ends_on_any_structure_change() {
        let g = geo(101, 41, 1, 2);
        let mut t = uneven();
        t.focus(PaneId(2));
        assert!(t.toggle_zoom());
        assert!(t.active().unwrap().zoomed());
        assert_eq!(t.layout(g), vec![(PaneId(2), g.area)]);
        assert!(t.dividers(g).is_empty());
        assert!(t.divider_at(60, 20, g).is_none());
        let before = root_of(&t).clone();
        assert!(!t.resize_focused(Direction::Left, g));
        assert_eq!(root_of(&t), &before);
        // Focusing a pane (here by direction) shows the whole tab again.
        assert!(t.focus_dir(Direction::Left, g));
        assert!(!t.active().unwrap().zoomed());
        assert_eq!(t.layout(g).len(), 4);
        for end in 0..3 {
            t.toggle_zoom();
            assert!(t.active().unwrap().zoomed());
            match end {
                0 => assert!(t.split_focused(Dir::Horizontal).is_some()),
                1 => assert!(matches!(t.close_focused(), CloseOutcome::Closed { .. })),
                _ => assert!(t.focus(PaneId(3))),
            }
            assert!(!t.active().unwrap().zoomed(), "step {end}");
        }
    }

    #[test]
    fn zoom_needs_a_split_and_is_per_tab() {
        let mut t = Tabs::default();
        assert!(!t.toggle_zoom());
        t.new_tab("a");
        assert!(!t.toggle_zoom(), "one pane has nothing to zoom into");
        t.split_focused(Dir::Vertical);
        assert!(t.toggle_zoom());
        t.new_tab("b");
        assert!(!t.active().unwrap().zoomed());
        let g = geo(60, 20, 1, 2);
        assert_eq!(t.layout_of(0, g).len(), 1, "tab a stays zoomed");
        assert_eq!(t.layout_of(1, g).len(), 1);
        assert!(t.layout_of(9, g).is_empty());
        assert!(!t.toggle_zoom());
        t.select(0);
        assert!(!t.toggle_zoom());
        assert_eq!(t.layout(g).len(), 2);
    }

    #[test]
    fn layout_of_places_background_tabs_like_the_active_one() {
        let g = geo(61, 20, 1, 2);
        let mut t = Tabs::default();
        t.new_tab("a");
        t.split_focused(Dir::Vertical);
        t.new_tab("b");
        let background = t.layout_of(0, g);
        t.select(0);
        assert_eq!(t.layout(g), background);
        assert_eq!(background.len(), 2);
    }

    #[test]
    fn closing_a_pane_hands_all_its_space_to_the_sibling() {
        let g = geo(101, 41, 1, 2);
        let mut t = uneven();
        let before = rect_in(&t, 3, g);
        t.close_pane(PaneId(1));
        // The right column now splits 2 over 3 with the old ratio, and pane 2 has the width
        // of the whole column.
        assert_eq!(rect_in(&t, 2, g).w, before.w);
        assert_tiles(&t, g);
        t.close_pane(PaneId(2));
        assert_eq!(rect_in(&t, 3, g).h, g.area.h);
        assert_tiles(&t, g);
    }

    #[test]
    fn keyboard_resize_never_leaves_a_pane_below_the_minimum() {
        let g = geo(101, 41, 1, 12);
        let mut t = uneven();
        t.focus(PaneId(1));
        for _ in 0..40 {
            t.resize_focused(Direction::Left, g);
            t.resize_focused(Direction::Right, g);
            t.resize_focused(Direction::Up, g);
            t.resize_focused(Direction::Down, g);
            for (_, r) in t.layout(g) {
                assert!(r.w >= 12 && r.h >= 12, "{r:?}");
            }
        }
        for _ in 0..40 {
            t.resize_focused(Direction::Right, g);
        }
        assert_eq!(rect_in(&t, 2, g).w, 12);
        assert_tiles(&t, g);
    }
}
