use super::*;

const DPIS: [u32; 4] = [96, 120, 144, 192];

fn m96() -> ChromeMetrics {
    ChromeMetrics::default()
}

fn views(n: usize) -> Vec<TabView<'static>> {
    (0..n)
        .map(|i| TabView {
            title: "tab",
            active: i == 0,
            activity: false,
            bell: false,
        })
        .collect()
}

fn strip(width: u32, n: usize) -> StripLayout {
    layout_strip(width, &m96(), &views(n), false, 0)
}

fn rects(l: &StripLayout) -> Vec<(&'static str, Rect)> {
    let mut v = Vec::new();
    for t in &l.tabs {
        v.push(("tab", t.rect));
    }
    for (name, r) in [
        ("left", l.scroll_left),
        ("right", l.scroll_right),
        ("new", l.new_tab),
    ] {
        if let Some(r) = r {
            v.push((name, r));
        }
    }
    v.push(("drag", l.drag));
    v.push(("min", l.minimize));
    v.push(("max", l.maximize));
    v.push(("close", l.close));
    v
}

fn overlaps(a: Rect, b: Rect) -> bool {
    a.w > 0 && b.w > 0 && a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

/// Controls (everything but the drag area) never overlap, stay inside the strip and the
/// caption buttons are flush right.
fn assert_sane(l: &StripLayout, width: u32, m: &ChromeMetrics) {
    let all = rects(l);
    for (i, (na, a)) in all.iter().enumerate() {
        assert!(a.x + a.w <= width, "{na} {a:?} exceeds width {width}");
        assert!(a.y + a.h <= m.strip_h, "{na} {a:?} exceeds strip");
        for (nb, b) in &all[i + 1..] {
            if *na != "drag" && *nb != "drag" {
                assert!(
                    !overlaps(*a, *b),
                    "{na} {a:?} overlaps {nb} {b:?} at {width}"
                );
            }
        }
    }
    assert_eq!(l.close.x + l.close.w, width);
    assert_eq!(l.maximize.x + l.maximize.w, l.close.x);
    assert_eq!(l.minimize.x + l.minimize.w, l.maximize.x);
}

#[test]
fn metrics_default_is_the_96_dpi_reference() {
    let m = m96();
    assert_eq!((m.strip_h, m.caption_w), (32, 46));
    assert_eq!(m.scaled(96), m);
    assert_eq!(m.scaled(0), m);
}

#[test]
fn metrics_scale_with_dpi() {
    let m = m96();
    assert_eq!(m.scaled(192).strip_h, 64);
    assert_eq!(m.scaled(192).caption_w, 92);
    assert_eq!(m.scaled(144).strip_h, 48);
    assert_eq!(m.scaled(144).caption_w, 69);
    assert_eq!(m.scaled(120).strip_h, 40);
    assert_eq!(m.scaled(120).caption_w, 58);
    assert_eq!(m.scaled(120).padding, 10);
}

#[test]
fn thin_lines_never_vanish_when_scaled() {
    let s = m96().scaled(48);
    assert_eq!((s.divider_w, s.focus_border), (1, 1));
}

#[test]
fn padding_can_be_overridden_before_scaling() {
    let m = m96().with_padding(12).scaled(192);
    assert_eq!(m.padding, 24);
}

#[test]
fn caption_buttons_sit_flush_right_at_full_strip_height() {
    let l = strip(1000, 1);
    assert_eq!(l.close, rect(954, 0, 46, 32));
    assert_eq!(l.maximize, rect(908, 0, 46, 32));
    assert_eq!(l.minimize, rect(862, 0, 46, 32));
}

#[test]
fn no_tabs_leaves_only_the_new_tab_button() {
    let l = strip(800, 0);
    assert!(l.tabs.is_empty());
    assert_eq!(l.new_tab, Some(rect(8, 4, 32, 28)));
    assert!(!l.overflow);
    assert_sane(&l, 800, &m96());
}

#[test]
fn one_tab_is_capped_at_the_maximum_width() {
    let l = strip(1200, 1);
    assert_eq!(l.tabs[0].rect, rect(8, 4, 240, 28));
    // The new-tab button follows after one gap.
    assert_eq!(l.new_tab, Some(rect(8 + 240 + 2, 4, 32, 28)));
    assert_sane(&l, 1200, &m96());
}

#[test]
fn many_tabs_share_the_space_evenly() {
    let l = strip(1000, 5);
    let widths: Vec<u32> = l.tabs.iter().map(|t| t.rect.w).collect();
    let (lo, hi) = (*widths.iter().min().unwrap(), *widths.iter().max().unwrap());
    assert!(hi - lo <= 1, "{widths:?}");
    assert!(lo >= 96 && hi <= 240);
    // Tabs, gaps and the new-tab button fill the region up to the drag reserve.
    let new = l.new_tab.unwrap();
    assert_eq!(new.x + new.w, 862 - 40);
    assert_sane(&l, 1000, &m96());
}

#[test]
fn tabs_shrink_to_the_minimum_before_overflowing() {
    // Region 862 - 40 - 8 = 814 px, minus the new-tab button (34) = 780 for the tabs:
    // 8 tabs of 96 need 8 * 96 + 7 * 2 = 782, 7 tabs need 686.
    assert!(strip(1000, 8).overflow);
    let l = strip(1000, 7);
    assert!(!l.overflow);
    assert!(l.tabs.iter().all(|t| t.rect.w >= 96));
}

#[test]
fn overflow_shows_arrows_and_scrolls() {
    let v = views(20);
    let l = layout_strip(1000, &m96(), &v, false, 0);
    assert!(l.overflow);
    assert_eq!(l.first, 0);
    assert!(!l.can_scroll_left && l.can_scroll_right);
    assert!(l.scroll_left.is_some() && l.scroll_right.is_some());
    assert!(l.tabs.len() < 20 && !l.tabs.is_empty());
    assert!(l.tabs.iter().all(|t| t.rect.w >= 96));
    assert_sane(&l, 1000, &m96());

    let l2 = layout_strip(1000, &m96(), &v, false, 5);
    assert_eq!(l2.first, 5);
    assert_eq!(l2.tabs[0].index, 5);
    assert!(l2.can_scroll_left && l2.can_scroll_right);

    // Scrolling past the end is clamped so the last page stays full.
    let l3 = layout_strip(1000, &m96(), &v, false, 1000);
    assert_eq!(l3.first + l3.tabs.len(), 20);
    assert!(!l3.can_scroll_right && l3.can_scroll_left);
    assert_eq!(l3.tabs.len(), l.tabs.len());
}

#[test]
fn overflow_tabs_fill_the_region_exactly() {
    let l = strip(1000, 20);
    let last = l.tabs.last().unwrap().rect;
    assert_eq!(l.scroll_left.unwrap().x, last.x + last.w + 2);
    let widths: Vec<u32> = l.tabs.iter().map(|t| t.rect.w).collect();
    assert!(widths.iter().max().unwrap() - widths.iter().min().unwrap() <= 1);
}

#[test]
fn a_single_tab_is_squeezed_instead_of_overflowing() {
    let m = m96();
    let width = m.left_inset + 70 + m.tab_gap + m.new_tab_w + m.drag_reserve + 3 * m.caption_w;
    let l = layout_strip(width, &m, &views(1), false, 0);
    assert!(!l.overflow);
    assert_eq!(l.tabs[0].rect.w, 70);
    assert_sane(&l, width, &m);
}

#[test]
fn tabs_vanish_in_a_window_too_narrow_for_them() {
    let l = strip(300, 3);
    assert!(l.tabs.is_empty());
    assert_eq!(hit_test(&l, 299, 10), Hit::Close);
    assert_eq!(hit_test(&l, 300 - 46 - 10, 10), Hit::Maximize);
    assert_eq!(hit_test(&l, 300 - 92 - 10, 10), Hit::Minimize);
}

#[test]
fn caption_buttons_win_over_tabs_in_narrow_windows() {
    let m = m96();
    // Narrower than min_window_width: controls overlap, but the caption buttons win.
    let width = m.min_window_width() - 60;
    let l = layout_strip(width, &m, &views(2), false, 0);
    for x in l.minimize.x..width {
        let hit = hit_test(&l, x as i32, 10);
        assert!(
            matches!(hit, Hit::Minimize | Hit::Maximize | Hit::Close),
            "x={x}: {hit:?}"
        );
    }
}

#[test]
fn zero_width_and_huge_widths_do_not_panic() {
    for width in [0, 1, 10, 137, 138, 200] {
        let l = strip(width, 4);
        let _ = hit_test(&l, 0, 0);
    }
    let l = strip(1 << 24, 30);
    assert!(!l.overflow);
    assert_eq!(l.tabs.len(), 30);
    assert!(l.tabs.iter().all(|t| t.rect.w == 240));
}

#[test]
fn min_window_width_fits_one_tab_without_overlap() {
    for dpi in DPIS {
        let m = m96().scaled(dpi);
        let w = m.min_window_width();
        let l = layout_strip(w, &m, &views(1), false, 0);
        assert_eq!(l.tabs.len(), 1, "dpi {dpi}");
        assert!(l.new_tab.is_some(), "dpi {dpi}");
        assert!(l.drag.w >= m.drag_reserve, "dpi {dpi}");
        assert_sane(&l, w, &m);
    }
}

#[test]
fn layout_invariants_hold_for_every_width_count_and_dpi() {
    for dpi in DPIS {
        let m = m96().scaled(dpi);
        for n in [0, 1, 2, 3, 5, 8, 13, 40] {
            let v = views(n);
            for width in (m.min_window_width()..3000).step_by(37) {
                for maximized in [false, true] {
                    for scroll in [0, 3, 100] {
                        let l = layout_strip(width, &m, &v, maximized, scroll);
                        assert_sane(&l, width, &m);
                        assert_eq!(l.total, n);
                        let idx: Vec<usize> = l.tabs.iter().map(|t| t.index).collect();
                        let want: Vec<usize> = (l.first..l.first + l.tabs.len()).collect();
                        assert_eq!(idx, want);
                        assert!(n == 0 || !l.tabs.is_empty(), "dpi {dpi} n {n} w {width}");
                        assert_eq!(l.overflow, l.scroll_left.is_some());
                        for t in &l.tabs {
                            assert!(t.rect.w >= m.tab_min_w * 3 / 4);
                            assert!(t.rect.w <= m.tab_max_w);
                            assert!(t.text.x >= t.rect.x);
                            assert!(t.text.x + t.text.w <= t.rect.x + t.rect.w);
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn maximized_removes_the_top_margin() {
    let m = m96();
    let v = views(2);
    let r = layout_strip(1000, &m, &v, false, 0);
    let x = layout_strip(1000, &m, &v, true, 0);
    assert_eq!((r.tabs[0].rect.y, r.tabs[0].rect.h), (4, 28));
    assert_eq!((x.tabs[0].rect.y, x.tabs[0].rect.h), (0, 32));
    assert_eq!(x.new_tab.unwrap().y, 0);
    // Caption buttons are full height in both states.
    assert_eq!(r.close.h, 32);
    assert_eq!(x.close.h, 32);
}

#[test]
fn the_top_margin_is_a_drag_area_when_restored_but_not_when_maximized() {
    let v = views(2);
    let r = layout_strip(1000, &m96(), &v, false, 0);
    let x = layout_strip(1000, &m96(), &v, true, 0);
    assert_eq!(hit_test(&r, 50, 2), Hit::Caption);
    assert_eq!(hit_test(&r, 50, 5), Hit::Tab(0));
    assert_eq!(hit_test(&x, 50, 0), Hit::Tab(0));
}

#[test]
fn tab_rects_scale_with_dpi() {
    let m = m96().scaled(192);
    let l = layout_strip(2400, &m, &views(1), false, 0);
    assert_eq!(l.tabs[0].rect, rect(16, 8, 480, 56));
    assert_eq!(l.close, rect(2400 - 92, 0, 92, 64));
}

#[test]
fn close_button_is_vertically_centred_at_the_right_of_the_tab() {
    let l = strip(1000, 1);
    let t = l.tabs[0];
    let c = t.close.unwrap();
    assert_eq!(c.x + c.w + 6, t.rect.x + t.rect.w);
    assert_eq!(c.y - t.rect.y, t.rect.y + t.rect.h - (c.y + c.h));
    // The title never runs under the button.
    assert!(t.text.x + t.text.w < c.x);
    assert_eq!(t.text.x, t.rect.x + 12);
}

#[test]
fn indicator_only_on_background_tabs_and_bell_wins() {
    let mk = |active, activity, bell| TabView {
        title: "x",
        active,
        activity,
        bell,
    };
    let v = [
        mk(true, true, true),
        mk(false, true, false),
        mk(false, true, true),
        mk(false, false, false),
    ];
    let l = layout_strip(1000, &m96(), &v, false, 0);
    assert!(l.tabs[0].indicator.is_none());
    assert_eq!(l.tabs[1].indicator.unwrap().1, Indicator::Activity);
    assert_eq!(l.tabs[2].indicator.unwrap().1, Indicator::Bell);
    assert!(l.tabs[3].indicator.is_none());
    // The title moves right to make room for the indicator.
    let t = l.tabs[1];
    let (ind, _) = t.indicator.unwrap();
    assert_eq!(ind.x, t.rect.x + 12);
    assert_eq!(t.text.x, ind.x + ind.w + 6);
    assert!(t.text.w < l.tabs[3].text.w);
}

#[test]
fn compressed_tabs_drop_close_and_indicator() {
    let m = m96();
    let width = m.left_inset + 50 + m.tab_gap + m.new_tab_w + m.drag_reserve + 3 * m.caption_w;
    let v = [TabView {
        title: "x",
        active: false,
        activity: true,
        bell: false,
    }];
    let l = layout_strip(width, &m, &v, false, 0);
    assert_eq!(l.tabs[0].rect.w, 50);
    assert!(l.tabs[0].close.is_none() && l.tabs[0].indicator.is_none());
}

fn center(r: Rect) -> (i32, i32) {
    ((r.x + r.w / 2) as i32, (r.y + r.h / 2) as i32)
}

#[test]
fn hit_test_finds_every_control() {
    let l = strip(1000, 3);
    for (i, t) in l.tabs.iter().enumerate() {
        let (x, y) = (t.rect.x as i32 + 20, (t.rect.y + 2) as i32);
        assert_eq!(hit_test(&l, x, y), Hit::Tab(i));
        let (cx, cy) = center(t.close.unwrap());
        assert_eq!(hit_test(&l, cx, cy), Hit::TabClose(i));
    }
    let (x, y) = center(l.new_tab.unwrap());
    assert_eq!(hit_test(&l, x, y), Hit::NewTab);
    let (x, y) = center(l.minimize);
    assert_eq!(hit_test(&l, x, y), Hit::Minimize);
    let (x, y) = center(l.maximize);
    assert_eq!(hit_test(&l, x, y), Hit::Maximize);
    let (x, y) = center(l.close);
    assert_eq!(hit_test(&l, x, y), Hit::Close);
    let (x, y) = center(l.drag);
    assert_eq!(hit_test(&l, x, y), Hit::Caption);
}

#[test]
fn hit_test_finds_the_overflow_arrows() {
    let l = strip(1000, 20);
    let (a, b) = (l.scroll_left.unwrap(), l.scroll_right.unwrap());
    assert_eq!(hit_test(&l, a.x as i32 + 3, 10), Hit::ScrollLeft);
    assert_eq!(hit_test(&l, b.x as i32 + 3, 10), Hit::ScrollRight);
}

#[test]
fn hit_test_outside_the_strip_is_none() {
    let l = strip(1000, 2);
    assert_eq!(hit_test(&l, -1, 10), Hit::None);
    assert_eq!(hit_test(&l, 10, -1), Hit::None);
    assert_eq!(hit_test(&l, 1000, 10), Hit::None);
    assert_eq!(hit_test(&l, 10, 32), Hit::None);
    assert_eq!(hit_test(&l, 2, 31), Hit::Caption);
}

#[test]
fn gaps_between_tabs_drag_the_window() {
    let l = strip(1000, 2);
    let gap_x = (l.tabs[0].rect.x + l.tabs[0].rect.w) as i32;
    assert_eq!(hit_test(&l, gap_x, 10), Hit::Caption);
    assert_eq!(hit_test(&l, gap_x + 2, 10), Hit::Tab(1));
}

#[test]
fn border_hit_edges_and_corners() {
    let hit = |x, y| border_hit(x, y, 800, 600, 6, false);
    assert_eq!(hit(400, 0), Some(Edge::Top));
    assert_eq!(hit(400, 599), Some(Edge::Bottom));
    assert_eq!(hit(0, 300), Some(Edge::Left));
    assert_eq!(hit(799, 300), Some(Edge::Right));
    assert_eq!(hit(0, 0), Some(Edge::TopLeft));
    assert_eq!(hit(5, 5), Some(Edge::TopLeft));
    assert_eq!(hit(17, 0), Some(Edge::TopLeft));
    assert_eq!(hit(0, 17), Some(Edge::TopLeft));
    assert_eq!(hit(18, 0), Some(Edge::Top));
    assert_eq!(hit(0, 18), Some(Edge::Left));
    assert_eq!(hit(799, 0), Some(Edge::TopRight));
    assert_eq!(hit(0, 599), Some(Edge::BottomLeft));
    assert_eq!(hit(799, 599), Some(Edge::BottomRight));
    assert_eq!(hit(782, 599), Some(Edge::BottomRight));
    assert_eq!(hit(781, 599), Some(Edge::Bottom));
    assert_eq!(hit(6, 6), None);
    assert_eq!(hit(400, 300), None);
}

#[test]
fn border_hit_is_none_when_maximized_or_outside() {
    assert_eq!(border_hit(0, 0, 800, 600, 6, true), None);
    assert_eq!(border_hit(-1, 10, 800, 600, 6, false), None);
    assert_eq!(border_hit(800, 10, 800, 600, 6, false), None);
    assert_eq!(border_hit(10, 600, 800, 600, 6, false), None);
    assert_eq!(border_hit(0, 0, 800, 600, 0, false), None);
}

#[test]
fn border_hit_survives_tiny_windows() {
    for w in 0..20 {
        for h in 0..20 {
            for x in -1..21 {
                let _ = border_hit(x, 3, w, h, 6, false);
            }
        }
    }
}

#[test]
fn body_and_content_rects() {
    let m = m96();
    assert_eq!(body_rect(800, 600, &m), rect(0, 32, 800, 568));
    assert_eq!(content_rect(800, 600, &m), rect(8, 40, 784, 552));
    let m = m96().with_padding(0);
    assert_eq!(content_rect(800, 600, &m), body_rect(800, 600, &m));
}

#[test]
fn content_rect_degrades_gracefully_in_tiny_windows() {
    let m = m96();
    let r = content_rect(10, 20, &m);
    assert_eq!((r.w, r.h), (0, 0));
    let r = content_rect(0, 0, &m);
    assert_eq!((r.w, r.h), (0, 0));
    let r = content_rect(100, 40, &m);
    assert_eq!((r.w, r.h), (84, 0));
}

#[test]
fn inset_shrinks_symmetrically() {
    assert_eq!(inset(rect(10, 20, 100, 50), 4), rect(14, 24, 92, 42));
    assert_eq!(inset(rect(10, 20, 6, 50), 4), rect(13, 24, 0, 42));
}

#[test]
fn grid_fit_centres_the_leftover() {
    let g = grid_fit(rect(8, 40, 784, 552), 9, 18);
    assert_eq!((g.cols, g.rows), (87, 30));
    // 784 - 783 = 1 leftover pixel across, 552 - 540 = 12 down.
    assert_eq!((g.origin_x, g.origin_y), (8, 46));
    let g = grid_fit(rect(0, 0, 100, 100), 10, 10);
    assert_eq!((g.cols, g.rows, g.origin_x, g.origin_y), (10, 10, 0, 0));
}

#[test]
fn grid_fit_leftover_is_below_one_cell_and_balanced() {
    for w in 0..60 {
        let g = grid_fit(rect(5, 0, w, 7), 7, 3);
        let used = g.cols * 7;
        let left = g.origin_x - 5;
        let rest = w - used - left;
        assert!(w - used < 7);
        assert!(left == rest || left + 1 == rest, "w={w}");
    }
}

#[test]
fn grid_fit_handles_degenerate_cells_and_areas() {
    let g = grid_fit(rect(3, 4, 100, 100), 0, 10);
    assert_eq!((g.cols, g.rows, g.origin_x, g.origin_y), (0, 0, 3, 4));
    let g = grid_fit(rect(3, 4, 5, 100), 10, 10);
    assert_eq!((g.cols, g.rows), (0, 10));
}

fn mono(s: &str) -> i32 {
    s.chars().count() as i32 * 8
}

#[test]
fn ellipsize_keeps_text_that_fits() {
    assert_eq!(ellipsize("hello", 40, &mono), "hello");
    assert!(matches!(ellipsize("hello", 40, &mono), Cow::Borrowed(_)));
    assert_eq!(ellipsize("", 0, &mono), "");
}

#[test]
fn ellipsize_cuts_to_the_longest_prefix_that_fits() {
    assert_eq!(ellipsize("hello world", 40, &mono), "hell…");
    assert_eq!(ellipsize("hello world", 16, &mono), "h…");
    assert_eq!(ellipsize("hello world", 8, &mono), "…");
}

#[test]
fn ellipsize_gives_nothing_when_even_the_ellipsis_does_not_fit() {
    assert_eq!(ellipsize("hello", 7, &mono), "");
    assert_eq!(ellipsize("hello", -5, &mono), "");
}

#[test]
fn ellipsize_trims_whitespace_before_the_ellipsis() {
    assert_eq!(ellipsize("ab cdef", 32, &mono), "ab…");
}

#[test]
fn ellipsize_never_splits_a_character() {
    assert_eq!(ellipsize("ação_longa", 40, &mono), "ação…");
    assert_eq!(ellipsize("日本語のタイトル", 32, &mono), "日本語…");
}

#[test]
fn ellipsize_works_with_proportional_fonts() {
    let measure = |s: &str| {
        s.chars()
            .map(|c| if c == 'i' || c == '…' { 4 } else { 10 })
            .sum::<i32>()
    };
    let text = "iiiiiiiiiiWWWW";
    let out = ellipsize(text, 50, &measure);
    assert!(measure(&out) <= 50);
    assert!(out.ends_with('…'));
    // One more character would not fit.
    let next = format!("{}…", &text[..out.chars().count()]);
    assert!(measure(&next) > 50);
}

#[test]
fn drag_target_stays_while_the_pointer_is_in_its_own_tab() {
    let l = strip(1000, 4);
    for d in 0..4 {
        let r = l.tabs[d].rect;
        for x in r.x..r.x + r.w {
            assert_eq!(drag_target(&l, d, x as i32), d, "dragged {d} at x={x}");
        }
    }
}

#[test]
fn drag_target_moves_when_the_pointer_crosses_a_neighbour_centre() {
    let l = strip(1000, 4);
    let mid = |i: usize| (l.tabs[i].rect.x + l.tabs[i].rect.w / 2) as i32;
    // Dragging tab 0 to the right.
    assert_eq!(drag_target(&l, 0, mid(1)), 0);
    assert_eq!(drag_target(&l, 0, mid(1) + 1), 1);
    assert_eq!(drag_target(&l, 0, mid(2) + 1), 2);
    assert_eq!(drag_target(&l, 0, 5000), 3);
    // Dragging tab 3 to the left.
    assert_eq!(drag_target(&l, 3, mid(2) + 1), 3);
    assert_eq!(drag_target(&l, 3, mid(2)), 2);
    assert_eq!(drag_target(&l, 3, mid(0)), 0);
    assert_eq!(drag_target(&l, 3, -50), 0);
}

#[test]
fn drag_target_is_stable_after_applying_the_move() {
    // Tab 0 dragged right over tab 1. After the swap the equal-width layout is unchanged and
    // the dragged tab sits at index 1, so the target must not flip back.
    let l = strip(1000, 3);
    let x = (l.tabs[1].rect.x + l.tabs[1].rect.w - 4) as i32;
    assert_eq!(drag_target(&l, 0, x), 1);
    assert_eq!(drag_target(&l, 1, x), 1);
}

#[test]
fn drag_target_with_one_or_zero_tabs() {
    let l = strip(1000, 1);
    assert_eq!(drag_target(&l, 0, 500), 0);
    assert_eq!(drag_target(&l, 0, -500), 0);
    let l = strip(1000, 0);
    assert_eq!(drag_target(&l, 0, 10), 0);
}

#[test]
fn drag_target_counts_hidden_tabs_before_the_first_visible() {
    let l = layout_strip(1000, &m96(), &views(20), false, 6);
    assert_eq!(l.first, 6);
    // Dragging a visible tab far left stops at the first visible slot, after the hidden ones.
    assert_eq!(drag_target(&l, 8, -10), 6);
    // A tab that scrolled out on the left, dragged far right, lands on the last visible slot.
    assert_eq!(drag_target(&l, 2, 5000), 6 + l.tabs.len() - 1);
}

#[test]
fn scroll_to_reveal_changes_the_minimum() {
    let v = views(20);
    let l = layout_strip(1000, &m96(), &v, false, 5);
    let k = l.tabs.len();
    assert_eq!(scroll_to_reveal(&l, 5), 5);
    assert_eq!(scroll_to_reveal(&l, 5 + k - 1), 5);
    assert_eq!(scroll_to_reveal(&l, 4), 4);
    assert_eq!(scroll_to_reveal(&l, 0), 0);
    assert_eq!(scroll_to_reveal(&l, 5 + k), 6);
    let last = scroll_to_reveal(&l, 19);
    assert_eq!(last, 20 - k);
    let l = layout_strip(1000, &m96(), &v, false, last);
    assert!(l.tabs.iter().any(|t| t.index == 19));
}

#[test]
fn scroll_to_reveal_is_zero_without_overflow() {
    assert_eq!(scroll_to_reveal(&strip(1000, 3), 2), 0);
    assert_eq!(scroll_to_reveal(&strip(1000, 0), 0), 0);
}

fn sb(total: usize, top: usize, rows: usize, hover: bool) -> Option<ScrollbarLayout> {
    scrollbar(rect(0, 32, 800, 568), total, top, rows, hover, &m96())
}

#[test]
fn scrollbar_is_absent_without_scrollback() {
    assert!(sb(30, 0, 30, false).is_none());
    assert!(sb(10, 0, 30, false).is_none());
    assert!(sb(100, 0, 0, false).is_none());
    assert!(scrollbar(rect(0, 0, 100, 4), 100, 0, 10, false, &m96()).is_none());
}

#[test]
fn scrollbar_widths_and_position() {
    let idle = sb(100, 0, 30, false).unwrap();
    assert_eq!((idle.track.w, idle.track.x), (4, 800 - 2 - 4));
    assert_eq!((idle.track.y, idle.track.h), (34, 564));
    let hover = sb(100, 0, 30, true).unwrap();
    assert_eq!((hover.track.w, hover.track.x), (8, 800 - 2 - 8));
    assert_eq!(hover.hot, rect(786, 32, 14, 568));
    assert_eq!(idle.scrollable, 70);
}

#[test]
fn scrollbar_thumb_spans_the_rail_at_the_ends() {
    let top = sb(100, 0, 30, false).unwrap();
    assert_eq!(top.thumb.y, top.track.y);
    let bot = sb(100, 70, 30, false).unwrap();
    assert_eq!(bot.thumb.y + bot.thumb.h, bot.track.y + bot.track.h);
    // Beyond the end is clamped.
    assert_eq!(sb(100, 9999, 30, false).unwrap().thumb, bot.thumb);
    // Length is proportional: 30 of 100 lines.
    assert_eq!(top.thumb.h, 564 * 30 / 100);
}

#[test]
fn scrollbar_thumb_has_a_minimum_length() {
    let l = sb(100_000, 0, 30, false).unwrap();
    assert_eq!(l.thumb.h, 24);
    let l = sb(100_000, 99_970, 30, false).unwrap();
    assert_eq!(l.thumb.y + l.thumb.h, l.track.y + l.track.h);
}

#[test]
fn scrollbar_thumb_moves_monotonically_and_stays_inside() {
    let mut last = 0;
    for top in 0..=70 {
        let l = sb(100, top, 30, false).unwrap();
        assert!(l.thumb.y >= last);
        assert!(l.thumb.y >= l.track.y && l.thumb.y + l.thumb.h <= l.track.y + l.track.h);
        last = l.thumb.y;
    }
}

#[test]
fn scrollbar_in_a_short_pane_keeps_the_thumb_inside() {
    let l = scrollbar(rect(0, 0, 100, 20), 500, 100, 5, false, &m96()).unwrap();
    assert_eq!((l.thumb.y, l.thumb.h), (l.track.y, l.track.h));
}

#[test]
fn scrollbar_hit_classifies_thumb_and_rail() {
    let l = sb(100, 35, 30, false).unwrap();
    let x = 796;
    let thumb_bottom = (l.thumb.y + l.thumb.h) as i32;
    assert_eq!(
        scrollbar_hit(&l, x, l.thumb.y as i32 + 1),
        ScrollbarHit::Thumb
    );
    assert_eq!(
        scrollbar_hit(&l, x, l.track.y as i32),
        ScrollbarHit::TrackAbove
    );
    assert_eq!(scrollbar_hit(&l, x, thumb_bottom), ScrollbarHit::TrackBelow);
    assert_eq!(
        scrollbar_hit(&l, x, (l.track.y + l.track.h) as i32),
        ScrollbarHit::None
    );
    assert_eq!(scrollbar_hit(&l, x, 0), ScrollbarHit::None);
    // The hot zone is wider than the idle thumb, so the thin rail is easy to hit.
    assert_eq!(
        scrollbar_hit(&l, 790, l.thumb.y as i32 + 1),
        ScrollbarHit::Thumb
    );
    assert_eq!(
        scrollbar_hit(&l, 700, l.thumb.y as i32 + 1),
        ScrollbarHit::None
    );
    assert_eq!(scrollbar_hit(&l, -3, l.thumb.y as i32), ScrollbarHit::None);
}

#[test]
fn scrollbar_drag_maps_pointer_to_lines() {
    let l = sb(100, 0, 30, false).unwrap();
    let grab = 5;
    let y0 = l.thumb.y as i32 + grab;
    assert_eq!(scrollbar_drag(&l, grab, y0), 0);
    assert_eq!(scrollbar_drag(&l, grab, -100), 0);
    assert_eq!(scrollbar_drag(&l, grab, 100_000), 70);
    // Half way along the free travel is half of the scrollable lines.
    let travel = (l.track.h - l.thumb.h) as i32;
    assert_eq!(scrollbar_drag(&l, grab, y0 + travel / 2), 35);
}

#[test]
fn scrollbar_drag_round_trips_with_the_layout() {
    for top in [0usize, 1, 17, 34, 69, 70] {
        let l = sb(100, top, 30, false).unwrap();
        let back = scrollbar_drag(&l, 3, l.thumb.y as i32 + 3);
        assert!(back.abs_diff(top) <= 1, "top {top} came back as {back}");
    }
}

#[test]
fn scrollbar_visibility_policy() {
    assert!(scrollbar_visible(5, 99_999, false));
    assert!(scrollbar_visible(0, 99_999, true));
    assert!(scrollbar_visible(0, 0, false));
    assert!(scrollbar_visible(0, SCROLLBAR_LINGER_MS - 1, false));
    assert!(!scrollbar_visible(0, SCROLLBAR_LINGER_MS, false));
}

#[test]
fn scrollbar_scales_with_dpi() {
    for dpi in DPIS {
        let m = m96().scaled(dpi);
        let l = scrollbar(rect(0, m.strip_h, 1000, 600), 1000, 0, 40, false, &m).unwrap();
        assert_eq!(l.track.w, m.sb_idle_w);
        assert!(l.thumb.h >= m.sb_min_thumb);
        assert_eq!(l.track.x + l.track.w + m.sb_margin, 1000);
    }
}

#[test]
fn search_box_floats_at_the_top_right_of_the_pane() {
    for dpi in DPIS {
        let m = m96().scaled(dpi);
        let pane = rect(100, m.strip_h, 900, 600);
        let l = search_layout(pane, &m).unwrap();
        assert_eq!(l.bounds.w, m.search_w);
        assert_eq!(l.bounds.h, m.search_h);
        assert_eq!(l.bounds.y, pane.y + m.search_margin);
        assert_eq!(right(l.bounds) + m.search_margin, right(pane));
        // Left to right: field, counter, then the four buttons, all inside the box.
        let order = [l.input, l.counter, l.case, l.prev, l.next, l.close];
        for (a, b) in order.iter().zip(&order[1..]) {
            assert!(right(*a) <= b.x, "{a:?} {b:?}");
        }
        for r in order {
            assert!(r.x >= l.bounds.x && right(r) <= right(l.bounds), "{r:?}");
            assert!(r.y >= l.bounds.y && bottom(r) <= bottom(l.bounds), "{r:?}");
        }
        assert!(
            l.input.w >= 3 * l.case.w,
            "the field must have room: {}",
            l.input.w
        );
        for b in [l.case, l.prev, l.next, l.close] {
            assert_eq!((b.w, b.h), (l.case.w, l.case.h));
        }
    }
}

#[test]
fn search_box_shrinks_with_the_pane_and_vanishes_when_too_narrow() {
    let m = m96();
    let l = search_layout(rect(0, 32, 300, 400), &m).unwrap();
    assert_eq!(l.bounds.w, 300 - 2 * m.search_margin);
    assert!(search_layout(rect(0, 32, 200, 400), &m).is_none());
    assert!(search_layout(rect(0, 32, 900, 40), &m).is_none());
}

#[test]
fn search_hit_test_names_the_part_under_the_pointer() {
    let m = m96();
    let l = search_layout(rect(0, 32, 900, 400), &m).unwrap();
    let centre = |r: Rect| ((r.x + r.w / 2) as i32, (r.y + r.h / 2) as i32);
    for (r, hit) in [
        (l.case, SearchHit::Case),
        (l.prev, SearchHit::Prev),
        (l.next, SearchHit::Next),
        (l.close, SearchHit::Close),
        (l.input, SearchHit::Input),
        (l.counter, SearchHit::Input),
    ] {
        let (x, y) = centre(r);
        assert_eq!(search_hit(&l, x, y), hit);
    }
    let (x, y) = (l.bounds.x as i32 + 1, l.bounds.y as i32 + 1);
    assert_eq!(search_hit(&l, x, y), SearchHit::Input);
    assert_eq!(search_hit(&l, x - 2, y), SearchHit::Outside);
    assert_eq!(search_hit(&l, x, y - 2), SearchHit::Outside);
    let (x, y) = (right(l.bounds) as i32, bottom(l.bounds) as i32);
    assert_eq!(search_hit(&l, x, y), SearchHit::Outside);
    assert_eq!(search_hit(&l, x - 1, y - 1), SearchHit::Input);
}

#[test]
fn scroll_ticks_follow_the_track() {
    let track = rect(990, 34, 4, 500);
    assert_eq!(scroll_tick(track, 1000, 0), 34);
    assert_eq!(scroll_tick(track, 1000, 500), 34 + 250);
    assert_eq!(scroll_tick(track, 1000, 999), 34 + 499);
    // Past the end clamps; an empty buffer does not divide by zero.
    assert_eq!(scroll_tick(track, 1000, 5000), 34 + 499);
    assert_eq!(scroll_tick(track, 0, 0), 34);
}

#[test]
fn the_field_scrolls_to_keep_the_caret_in_view() {
    // Everything fits: no scroll.
    assert_eq!(field_scroll(0, 30, 30, 100), 0);
    // Typing past the right edge scrolls just enough.
    assert_eq!(field_scroll(0, 150, 150, 100), 51);
    // Moving the caret back left scrolls back.
    assert_eq!(field_scroll(51, 20, 150, 100), 20);
    // A shrinking text pulls the scroll back, never past the end.
    assert_eq!(field_scroll(51, 90, 90, 100), 0);
    assert_eq!(field_scroll(0, 0, 0, 100), 0);
}

#[test]
fn the_status_bar_takes_the_bottom_of_the_body() {
    let mut m = m96();
    let plain = body_rect(800, 600, &m);
    assert_eq!(footer_rect(800, 600, &m).h, 0);
    m.footer_h = 20;
    let body = body_rect(800, 600, &m);
    assert_eq!(body.y, plain.y);
    assert_eq!(body.h, plain.h - 20);
    let bar = footer_rect(800, 600, &m);
    assert_eq!((bar.x, bar.y, bar.w, bar.h), (0, body.y + body.h, 800, 20));
    assert_eq!(bar.y + bar.h, 600);
    // A window too short for both: the bar takes what is left and the body nothing.
    assert_eq!(body_rect(800, 40, &m).h, 0);
    assert_eq!(footer_rect(800, 40, &m).h, 8);
}
