//! Declarative widget trees for overlays and popups: a pure layout in cells, and hit-testing.
//!
//! A mod describes what it wants on screen as a [`Widget`] tree. The host lays it out inside an
//! area with [`layout`], draws each [`Node`] and routes mouse clicks with [`hit`]. Layout works
//! top-down. The root takes its natural size, clamped to the area. A row or column stretches its
//! children across the other axis, and spacers share the space left over on the main axis.
//! Nodes are numbered depth-first with parents before children, so node `i` is the widget that
//! [`Widget::node`]`(i)` returns.

use crate::core::width::char_width;

/// A widget in a popup or overlay.
#[derive(Clone, Debug, PartialEq)]
pub enum Widget {
    /// Text. Line breaks start new lines, and a line wider than its space is cut.
    Text(String),
    /// Children side by side.
    Row(Vec<Widget>),
    /// Children stacked.
    Column(Vec<Widget>),
    /// One item per line. `selected` is the highlighted item.
    List { items: Vec<String>, selected: usize },
    /// A one-line text field. It shows `placeholder` while `value` is empty.
    Input { value: String, placeholder: String },
    /// A bar filled to a fraction from 0 to 1. Out-of-range and NaN values are clamped.
    Progress(f32),
    /// Empty space that takes what a row or column has left over.
    Spacer,
}

/// A rectangle in cells.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
}

impl Rect {
    /// Whether the cell at `(x, y)` lies inside the rectangle.
    pub fn contains(self, x: u16, y: u16) -> bool {
        x >= self.x && y >= self.y && x - self.x < self.w && y - self.y < self.h
    }
}

/// What a node is, without its content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Text,
    Row,
    Column,
    /// `len` items, with `selected` highlighted.
    List {
        len: usize,
        selected: usize,
    },
    Input,
    Progress,
    Spacer,
}

/// A placed widget: where it is and what it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Node {
    pub rect: Rect,
    pub kind: Kind,
}

/// A mouse hit: the innermost node under the cell and, for a list, the item under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
    pub node: usize,
    pub item: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Axis {
    Row,
    Column,
}

/// Width of `text` in cells.
fn width_of(text: &str) -> u16 {
    text.chars()
        .fold(0u16, |w, c| w.saturating_add(u16::from(char_width(c))))
}

fn sat(n: usize) -> u16 {
    u16::try_from(n).unwrap_or(u16::MAX)
}

/// The size `widget` wants, given at most `max_w` by `max_h` cells.
pub fn natural_size(widget: &Widget, max_w: u16, max_h: u16) -> (u16, u16) {
    let (w, h) = match widget {
        Widget::Text(text) => (
            text.split('\n').map(width_of).max().unwrap_or(0),
            sat(text.split('\n').count()),
        ),
        Widget::Row(children) => stack(children, max_w, max_h, Axis::Row),
        Widget::Column(children) => stack(children, max_w, max_h, Axis::Column),
        Widget::List { items, .. } => (
            items.iter().map(|item| width_of(item)).max().unwrap_or(0),
            sat(items.len()),
        ),
        Widget::Input { value, placeholder } => (
            width_of(value).max(width_of(placeholder)).saturating_add(1),
            1,
        ),
        Widget::Progress(_) => (max_w, 1),
        Widget::Spacer => (0, 0),
    };
    (w.min(max_w), h.min(max_h))
}

/// Natural size of a row (side by side) or a column (stacked).
fn stack(children: &[Widget], max_w: u16, max_h: u16, axis: Axis) -> (u16, u16) {
    let (mut main, mut cross) = (0u16, 0u16);
    for child in children {
        let (w, h) = match axis {
            Axis::Row => natural_size(child, max_w.saturating_sub(main), max_h),
            Axis::Column => natural_size(child, max_w, max_h.saturating_sub(main)),
        };
        let (along, across) = match axis {
            Axis::Row => (w, h),
            Axis::Column => (h, w),
        };
        main = main.saturating_add(along);
        cross = cross.max(across);
    }
    match axis {
        Axis::Row => (main, cross),
        Axis::Column => (cross, main),
    }
}

/// Lays `root` out inside `area`. The root takes its natural size, clamped to `area`, at the
/// area's top left corner. Returns the nodes depth-first, root first.
pub fn layout(root: &Widget, area: Rect) -> Vec<Node> {
    let (w, h) = natural_size(root, area.w, area.h);
    let mut nodes = Vec::new();
    place(
        root,
        Rect {
            x: area.x,
            y: area.y,
            w,
            h,
        },
        &mut nodes,
    );
    nodes
}

fn place(widget: &Widget, rect: Rect, out: &mut Vec<Node>) {
    out.push(Node {
        rect,
        kind: kind_of(widget),
    });
    match widget {
        Widget::Row(children) => place_children(children, rect, Axis::Row, out),
        Widget::Column(children) => place_children(children, rect, Axis::Column, out),
        _ => {}
    }
}

fn kind_of(widget: &Widget) -> Kind {
    match widget {
        Widget::Text(_) => Kind::Text,
        Widget::Row(_) => Kind::Row,
        Widget::Column(_) => Kind::Column,
        Widget::List { items, selected } => Kind::List {
            len: items.len(),
            selected: *selected,
        },
        Widget::Input { .. } => Kind::Input,
        Widget::Progress(_) => Kind::Progress,
        Widget::Spacer => Kind::Spacer,
    }
}

/// Places the children of a row or column inside `rect`. A child keeps its natural size on the
/// main axis, spacers share what is left, and every child takes all of `rect` on the cross axis.
fn place_children(children: &[Widget], rect: Rect, axis: Axis, out: &mut Vec<Node>) {
    let total = match axis {
        Axis::Row => rect.w,
        Axis::Column => rect.h,
    };
    let mut used = 0u16;
    let mut spacers = 0u16;
    for child in children {
        if matches!(child, Widget::Spacer) {
            spacers += 1;
        } else {
            used = used.saturating_add(natural_along(child, rect, axis, used));
        }
    }
    let leftover = total.saturating_sub(used);
    let mut offset = 0u16;
    let mut spacers_seen = 0u16;
    for child in children {
        let len = if matches!(child, Widget::Spacer) {
            let share = leftover / spacers + u16::from(spacers_seen < leftover % spacers);
            spacers_seen += 1;
            share
        } else {
            natural_along(child, rect, axis, offset)
        };
        let child_rect = match axis {
            Axis::Row => Rect {
                x: rect.x.saturating_add(offset),
                y: rect.y,
                w: len,
                h: rect.h,
            },
            Axis::Column => Rect {
                x: rect.x,
                y: rect.y.saturating_add(offset),
                w: rect.w,
                h: len,
            },
        };
        place(child, child_rect, out);
        offset = offset.saturating_add(len);
    }
}

/// The main-axis length `child` wants when `offset` cells of the row or column are taken.
fn natural_along(child: &Widget, rect: Rect, axis: Axis, offset: u16) -> u16 {
    match axis {
        Axis::Row => natural_size(child, rect.w.saturating_sub(offset), rect.h).0,
        Axis::Column => natural_size(child, rect.w, rect.h.saturating_sub(offset)).1,
    }
}

/// The innermost node under cell `(x, y)`, and for a list the item under it. Nodes come
/// parents first, so the last node that contains the cell is the innermost one.
pub fn hit(nodes: &[Node], x: u16, y: u16) -> Option<Hit> {
    let node = nodes.iter().rposition(|n| n.rect.contains(x, y))?;
    let item = match nodes[node].kind {
        Kind::List { len, .. } => {
            let row = usize::from(y - nodes[node].rect.y);
            (row < len).then_some(row)
        }
        _ => None,
    };
    Some(Hit { node, item })
}

/// Cells filled by a progress bar `width` cells wide at `fraction` (0 to 1). NaN counts as 0.
pub fn filled_cells(fraction: f32, width: u16) -> u16 {
    let fraction = if fraction.is_nan() {
        0.0
    } else {
        crate::core::clamp_to(fraction, 0.0, 1.0)
    };
    (fraction * f32::from(width)).round() as u16
}

impl Widget {
    /// The widget of node `index` in a layout of this tree: depth-first, root first.
    pub fn node(&self, index: usize) -> Option<&Widget> {
        let mut next = 0;
        self.find(index, &mut next)
    }

    fn find(&self, index: usize, next: &mut usize) -> Option<&Widget> {
        if *next == index {
            return Some(self);
        }
        *next += 1;
        match self {
            Widget::Row(children) | Widget::Column(children) => {
                children.iter().find_map(|child| child.find(index, next))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &str) -> Widget {
        Widget::Text(s.to_string())
    }

    fn area(x: u16, y: u16, w: u16, h: u16) -> Rect {
        Rect { x, y, w, h }
    }

    fn rect_of(nodes: &[Node], index: usize) -> Rect {
        nodes[index].rect
    }

    #[test]
    fn text_is_as_wide_as_its_widest_line() {
        assert_eq!(natural_size(&text("ab"), 80, 10), (2, 1));
        assert_eq!(natural_size(&text("a\nbbb\nc"), 80, 10), (3, 3));
        assert_eq!(natural_size(&text(""), 80, 10), (0, 1));
        let wide = text("日本");
        assert_eq!(
            natural_size(&wide, 80, 10).0,
            2 * u16::from(char_width('日'))
        );
    }

    #[test]
    fn natural_size_is_clamped_to_the_space_given() {
        assert_eq!(natural_size(&text("abcdef"), 3, 1), (3, 1));
        assert_eq!(natural_size(&text("a\nb\nc"), 80, 2), (1, 2));
    }

    #[test]
    fn a_column_stacks_its_children_and_stretches_them() {
        let tree = Widget::Column(vec![text("ab"), text("c")]);
        let nodes = layout(&tree, area(0, 0, 10, 5));
        assert_eq!(rect_of(&nodes, 0), area(0, 0, 2, 2));
        assert_eq!(rect_of(&nodes, 1), area(0, 0, 2, 1));
        assert_eq!(rect_of(&nodes, 2), area(0, 1, 2, 1));
    }

    #[test]
    fn a_spacer_pushes_text_to_the_far_edge_of_a_stretched_row() {
        let row = Widget::Row(vec![text("a"), Widget::Spacer, text("b")]);
        let tree = Widget::Column(vec![row, text("0123456789")]);
        let nodes = layout(&tree, area(0, 0, 20, 5));
        assert_eq!(rect_of(&nodes, 1), area(0, 0, 10, 1));
        assert_eq!(rect_of(&nodes, 2), area(0, 0, 1, 1));
        assert_eq!(rect_of(&nodes, 3), area(1, 0, 8, 1));
        assert_eq!(rect_of(&nodes, 4), area(9, 0, 1, 1));
    }

    #[test]
    fn spacers_share_the_leftover_and_the_first_ones_get_the_remainder() {
        let row = Widget::Row(vec![Widget::Spacer, Widget::Spacer, Widget::Spacer]);
        let tree = Widget::Column(vec![row, text("0123456789")]);
        let nodes = layout(&tree, area(0, 0, 20, 5));
        // A row of spacers alone has no height, so only the columns of the three are compared.
        let spans: Vec<(u16, u16)> = (2..5)
            .map(|i| (rect_of(&nodes, i).x, rect_of(&nodes, i).w))
            .collect();
        assert_eq!(spans, [(0, 4), (4, 3), (7, 3)]);
        assert_eq!(rect_of(&nodes, 5), area(0, 0, 10, 1));
    }

    #[test]
    fn a_spacer_in_a_column_takes_the_height_its_row_gives_it() {
        // The middle column is five lines tall, so the row stretches the left column to five and
        // the spacer between "a" and "b" takes the three cells left over.
        let left = Widget::Column(vec![text("a"), Widget::Spacer, text("b")]);
        let right = Widget::Column((1..=5).map(|i| text(&i.to_string())).collect());
        let nodes = layout(&Widget::Row(vec![left, right]), area(0, 0, 80, 80));
        assert_eq!(rect_of(&nodes, 0), area(0, 0, 2, 5));
        assert_eq!(rect_of(&nodes, 1), area(0, 0, 1, 5));
        assert_eq!(rect_of(&nodes, 2), area(0, 0, 1, 1));
        assert_eq!(rect_of(&nodes, 3), area(0, 1, 1, 3));
        assert_eq!(rect_of(&nodes, 4), area(0, 4, 1, 1));
    }

    #[test]
    fn text_is_cut_to_the_area_and_the_area_offset_is_kept() {
        let nodes = layout(&text("abcdef"), area(0, 0, 3, 1));
        assert_eq!(rect_of(&nodes, 0), area(0, 0, 3, 1));
        let nodes = layout(&text("ab"), area(5, 7, 10, 3));
        assert_eq!(rect_of(&nodes, 0), area(5, 7, 2, 1));
    }

    #[test]
    fn the_root_is_clamped_to_a_smaller_area() {
        let tree = Widget::Column(vec![text("aaaaaaaaaa"), text("a"), text("a")]);
        let nodes = layout(&tree, area(0, 0, 4, 2));
        assert_eq!(rect_of(&nodes, 0), area(0, 0, 4, 2));
    }

    #[test]
    fn an_empty_area_gives_empty_rectangles_without_panicking() {
        let tree = Widget::Column(vec![text("a"), Widget::Spacer]);
        let nodes = layout(&tree, Rect::default());
        assert_eq!(nodes.len(), 3);
        assert!(nodes.iter().all(|n| n.rect.w == 0 && n.rect.h == 0));
    }

    #[test]
    fn huge_text_saturates_instead_of_overflowing() {
        let big = text(&"a".repeat(70_000));
        assert_eq!(natural_size(&big, u16::MAX, 3), (u16::MAX, 1));
        let nodes = layout(&big, area(0, 0, 100, 3));
        assert_eq!(rect_of(&nodes, 0).w, 100);
    }

    #[test]
    fn a_list_is_one_line_per_item_and_clipped_to_its_height() {
        let list = Widget::List {
            items: vec!["one".into(), "two".into(), "three".into()],
            selected: 1,
        };
        assert_eq!(natural_size(&list, 80, 80), (5, 3));
        let nodes = layout(&list, area(0, 0, 10, 2));
        assert_eq!(rect_of(&nodes, 0), area(0, 0, 5, 2));
        assert_eq!(
            nodes[0].kind,
            Kind::List {
                len: 3,
                selected: 1
            }
        );
    }

    #[test]
    fn a_click_on_a_list_says_which_item_it_hit() {
        let list = Widget::List {
            items: vec!["one".into(), "two".into(), "three".into()],
            selected: 0,
        };
        let nodes = layout(&list, area(4, 2, 10, 5));
        assert_eq!(
            hit(&nodes, 4, 2),
            Some(Hit {
                node: 0,
                item: Some(0)
            })
        );
        assert_eq!(
            hit(&nodes, 6, 4),
            Some(Hit {
                node: 0,
                item: Some(2)
            })
        );
        assert_eq!(hit(&nodes, 6, 5), None);
        assert_eq!(hit(&nodes, 3, 2), None);
    }

    #[test]
    fn an_empty_list_has_no_size_and_no_items() {
        let list = Widget::List {
            items: Vec::new(),
            selected: 0,
        };
        assert_eq!(natural_size(&list, 80, 80), (0, 0));
        let nodes = layout(&list, area(0, 0, 80, 80));
        assert_eq!(hit(&nodes, 0, 0), None);
    }

    #[test]
    fn a_hit_returns_the_innermost_node() {
        let tree = Widget::Column(vec![text("top"), Widget::Row(vec![text("ab"), text("cd")])]);
        let nodes = layout(&tree, area(0, 0, 80, 80));
        assert_eq!(rect_of(&nodes, 4), area(2, 1, 2, 1));
        assert_eq!(
            hit(&nodes, 3, 1),
            Some(Hit {
                node: 4,
                item: None
            })
        );
        assert_eq!(
            hit(&nodes, 0, 0),
            Some(Hit {
                node: 1,
                item: None
            })
        );
        assert_eq!(hit(&nodes, 0, 5), None);
    }

    #[test]
    fn rect_contains_is_half_open_and_safe_at_the_top_of_the_range() {
        let r = area(2, 3, 4, 1);
        assert!(r.contains(2, 3));
        assert!(r.contains(5, 3));
        assert!(!r.contains(6, 3));
        assert!(!r.contains(2, 4));
        assert!(!r.contains(1, 3));
        let edge = area(65_530, 0, 10, 1);
        assert!(edge.contains(65_535, 0));
        assert!(!Rect::default().contains(0, 0));
    }

    #[test]
    fn an_input_is_as_wide_as_its_text_plus_the_cursor() {
        let typed = Widget::Input {
            value: "abc".into(),
            placeholder: String::new(),
        };
        assert_eq!(natural_size(&typed, 80, 80), (4, 1));
        let empty = Widget::Input {
            value: String::new(),
            placeholder: "search".into(),
        };
        assert_eq!(natural_size(&empty, 80, 80), (7, 1));
        assert_eq!(natural_size(&empty, 3, 1), (3, 1));
    }

    #[test]
    fn a_progress_bar_fills_its_width() {
        assert_eq!(natural_size(&Widget::Progress(0.3), 12, 4), (12, 1));
        assert_eq!(filled_cells(0.5, 10), 5);
        assert_eq!(filled_cells(0.04, 10), 0);
        assert_eq!(filled_cells(0.06, 10), 1);
        assert_eq!(filled_cells(1.0, 7), 7);
        assert_eq!(filled_cells(2.0, 7), 7);
        assert_eq!(filled_cells(-1.0, 7), 0);
        assert_eq!(filled_cells(f32::NAN, 7), 0);
        assert_eq!(filled_cells(f32::INFINITY, 7), 7);
        assert_eq!(filled_cells(1.0, 0), 0);
    }

    #[test]
    fn node_numbers_match_the_layout_order() {
        let tree = Widget::Column(vec![
            text("a"),
            Widget::Row(vec![
                Widget::List {
                    items: vec!["x".into()],
                    selected: 0,
                },
                Widget::Progress(0.5),
                Widget::Spacer,
            ]),
            Widget::Input {
                value: "v".into(),
                placeholder: String::new(),
            },
        ]);
        let nodes = layout(&tree, area(0, 0, 20, 10));
        assert_eq!(nodes.len(), 7);
        for (index, node) in nodes.iter().enumerate() {
            let widget = tree.node(index).expect("every node has a widget");
            let kind = match widget {
                Widget::Text(_) => Kind::Text,
                Widget::Row(_) => Kind::Row,
                Widget::Column(_) => Kind::Column,
                Widget::List { items, selected } => Kind::List {
                    len: items.len(),
                    selected: *selected,
                },
                Widget::Input { .. } => Kind::Input,
                Widget::Progress(_) => Kind::Progress,
                Widget::Spacer => Kind::Spacer,
            };
            assert_eq!(node.kind, kind, "node {index}");
        }
        assert_eq!(tree.node(nodes.len()), None);
    }
}
