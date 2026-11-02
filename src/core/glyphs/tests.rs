use super::*;

const SIZES: [(i32, i32, i32); 7] = [
    (6, 12, 1),
    (7, 15, 1),
    (8, 16, 1),
    (9, 18, 2),
    (12, 24, 2),
    (16, 32, 3),
    (24, 48, 4),
];

/// Pixel bitmap of a glyph, `bm[y][x]`.
fn bitmap(ch: char, w: i32, h: i32, t: i32) -> Vec<Vec<bool>> {
    let mut bm = vec![vec![false; w as usize]; h as usize];
    for r in shapes(ch, w, h, t).rasterize(w, h) {
        for y in r.y0..r.y1 {
            for x in r.x0..r.x1 {
                bm[y as usize][x as usize] = true;
            }
        }
    }
    bm
}

fn column(bm: &[Vec<bool>], x: usize) -> Vec<bool> {
    bm.iter().map(|row| row[x]).collect()
}

fn count(bm: &[Vec<bool>]) -> usize {
    bm.iter().flatten().filter(|&&p| p).count()
}

fn all_builtin() -> Vec<char> {
    let ranges = [
        0x2500..=0x259F,
        0xE0B0..=0xE0BF,
        0x2801..=0x28FF,
        0x1FB00..=0x1FB3B,
    ];
    ranges
        .into_iter()
        .flatten()
        .filter_map(char::from_u32)
        .collect()
}

#[test]
fn every_code_point_in_the_ranges_is_drawn_or_excluded() {
    for ch in all_builtin() {
        assert!(builtin(ch), "{ch:?}");
        for (w, h, t) in SIZES {
            assert!(count(&bitmap(ch, w, h, t)) > 0, "{ch:?} empty at {w}x{h}");
        }
    }
    for ch in [
        'a',
        ' ',
        '\u{2800}',
        '\u{24FF}',
        '\u{E0AF}',
        '\u{E0C0}',
        '\u{1FB3C}',
    ] {
        assert!(!builtin(ch), "{ch:?}");
        assert!(shapes(ch, 8, 16, 1).items.is_empty());
    }
    assert_eq!(all_builtin().len(), 0xA0 + 16 + 255 + 60);
}

#[test]
fn shapes_stay_inside_the_cell() {
    for ch in all_builtin() {
        for (w, h, t) in SIZES {
            let s = shapes(ch, w, h, t);
            for item in &s.items {
                if let Shape::Rect(r) = item {
                    assert!(
                        r.x0 >= 0 && r.y0 >= 0 && r.x1 <= w && r.y1 <= h,
                        "{ch:?} {r:?} at {w}x{h}"
                    );
                    assert!(r.x0 < r.x1 && r.y0 < r.y1);
                }
            }
            for r in s.rasterize(w, h) {
                assert!(r.x0 >= 0 && r.y0 >= 0 && r.x1 <= w && r.y1 <= h);
            }
        }
    }
}

/// Rows covered at the left edge by the straight horizontal line of `style`.
fn line_rows(style: u8, w: i32, h: i32, t: i32) -> Vec<bool> {
    let ch = ['\0', '─', '━', '═'][style as usize];
    column(&bitmap(ch, w, h, t), 0)
}

/// Columns covered at the top edge by the straight vertical line of `style`.
fn line_cols(style: u8, w: i32, h: i32, t: i32) -> Vec<bool> {
    let ch = ['\0', '│', '┃', '║'][style as usize];
    bitmap(ch, w, h, t)[0].clone()
}

#[test]
fn arms_reach_the_cell_edges_on_the_rows_of_the_straight_line() {
    for cp in 0x2500..=0x257Fu32 {
        let Some([l, r, u, d]) = box_arms(cp) else {
            continue;
        };
        let ch = char::from_u32(cp).unwrap();
        for (w, h, t) in SIZES {
            let bm = bitmap(ch, w, h, t);
            let (cw, chh) = (w as usize, h as usize);
            let want = |style: u8, rows: bool| -> Vec<bool> {
                if style == 0 {
                    vec![false; if rows { chh } else { cw }]
                } else if rows {
                    line_rows(style, w, h, t)
                } else {
                    line_cols(style, w, h, t)
                }
            };
            assert_eq!(column(&bm, 0), want(l, true), "{ch:?} left at {w}x{h}");
            assert_eq!(
                column(&bm, cw - 1),
                want(r, true),
                "{ch:?} right at {w}x{h}"
            );
            assert_eq!(bm[0], want(u, false), "{ch:?} up at {w}x{h}");
            assert_eq!(bm[chh - 1], want(d, false), "{ch:?} down at {w}x{h}");
        }
    }
}

#[test]
fn heavy_is_twice_light_and_double_has_a_gap() {
    let (w, h, t) = (8, 16, 2);
    let light = count(&bitmap('─', w, h, t));
    assert_eq!(count(&bitmap('━', w, h, t)), 2 * light);
    assert_eq!(count(&bitmap('═', w, h, t)), 2 * light);
    let col = column(&bitmap('═', w, h, t), 0);
    let runs = rising_edges(&col);
    assert_eq!(runs, 2);
}

#[test]
fn rounded_corners_join_the_straight_lines() {
    for (w, h, t) in SIZES {
        let horiz = line_rows(1, w, h, t);
        let vert = line_cols(1, w, h, t);
        let (cw, chh) = (w as usize, h as usize);
        for (ch, right, down) in [
            ('╭', true, true),
            ('╮', false, true),
            ('╯', false, false),
            ('╰', true, false),
        ] {
            let bm = bitmap(ch, w, h, t);
            let hcol = column(&bm, if right { cw - 1 } else { 0 });
            let vrow = &bm[if down { chh - 1 } else { 0 }];
            assert_eq!(hcol, horiz, "{ch} horizontal end at {w}x{h}");
            assert_eq!(vrow, &vert, "{ch} vertical end at {w}x{h}");
            // The other two edges stay empty.
            assert!(column(&bm, if right { 0 } else { cw - 1 })
                .iter()
                .all(|p| !p));
            assert!(bm[if down { 0 } else { chh - 1 }].iter().all(|p| !p));
        }
    }
}

#[test]
fn rounded_corners_are_curved() {
    let bm = bitmap('╭', 16, 32, 1);
    // A true arc leaves the cell's outer corner (bottom right) empty.
    assert!(!bm[31][15]);
    // A square elbow would have a pixel at the middle of the cell; the arc cuts the corner.
    assert!(!bm[15][7] && bm[21][8..13].iter().any(|&p| p));
}

#[test]
fn dashes_have_the_requested_count() {
    let runs = |ch: char, vertical: bool| {
        let bm = bitmap(ch, 24, 48, 2);
        let line: Vec<bool> = if vertical {
            column(&bm, 11)
        } else {
            bm[23].clone()
        };
        rising_edges(&line)
    };
    assert_eq!(runs('╌', false), 2);
    assert_eq!(runs('┄', false), 3);
    assert_eq!(runs('┈', false), 4);
    assert_eq!(runs('╎', true), 2);
    assert_eq!(runs('┆', true), 3);
    assert_eq!(runs('┊', true), 4);
    assert_eq!(runs('┉', false), 4);
}

#[test]
fn diagonals_cross_the_whole_cell() {
    for (w, h, t) in SIZES {
        let (w1, h1) = ((w - 1) as usize, (h - 1) as usize);
        let fwd = bitmap('╱', w, h, t);
        assert!(fwd[0][w1] && fwd[h1][0]);
        let back = bitmap('╲', w, h, t);
        assert!(back[0][0] && back[h1][w1]);
        let x = bitmap('╳', w, h, t);
        assert!(x[0][0] && x[0][w1] && x[h1][0] && x[h1][w1]);
    }
}

#[test]
fn block_elements_cover_the_expected_area() {
    for (w, h, t) in SIZES {
        let area = (w * h) as usize;
        assert_eq!(count(&bitmap('█', w, h, t)), area);
        assert_eq!(
            count(&bitmap('▀', w, h, t)) + count(&bitmap('▄', w, h, t)),
            area
        );
        assert_eq!(
            count(&bitmap('▌', w, h, t)) + count(&bitmap('▐', w, h, t)),
            area
        );
        let quads: usize = ['▘', '▝', '▖', '▗']
            .iter()
            .map(|&c| count(&bitmap(c, w, h, t)))
            .sum();
        assert_eq!(quads, area);
        assert_eq!(
            count(&bitmap('▛', w, h, t)) + count(&bitmap('▗', w, h, t)),
            area
        );
        for k in 1..8 {
            let lower = count(&bitmap(char::from_u32(0x2580 + k).unwrap(), w, h, t));
            assert!(lower > 0 && lower < area);
            assert_eq!(lower % w as usize, 0);
        }
    }
}

#[test]
fn shades_are_full_cells_with_growing_alpha() {
    let a: Vec<u8> = ['░', '▒', '▓', '█']
        .iter()
        .map(|&c| shapes(c, 8, 16, 1).alpha)
        .collect();
    assert_eq!(a[3], 255);
    assert!(a[0] < a[1] && a[1] < a[2] && a[2] < 255);
    assert_eq!(count(&bitmap('▒', 8, 16, 1)), 8 * 16);
}

#[test]
fn powerline_arrows_cover_the_cell_height_and_are_symmetric() {
    for (w, h, t) in SIZES {
        for ch in ['\u{E0B0}', '\u{E0B2}', '\u{E0B4}', '\u{E0B6}'] {
            let bm = bitmap(ch, w, h, t);
            assert!(bm[0].iter().any(|&p| p), "{ch:?} top row at {w}x{h}");
            assert!(bm[(h - 1) as usize].iter().any(|&p| p), "{ch:?} bottom row");
            let flipped: Vec<Vec<bool>> = bm.iter().rev().cloned().collect();
            assert_eq!(bm, flipped, "{ch:?} vertical symmetry at {w}x{h}");
            // The flat side fills its whole edge.
            let edge = if ch == '\u{E0B0}' || ch == '\u{E0B4}' {
                0
            } else {
                (w - 1) as usize
            };
            assert!(
                column(&bm, edge).iter().all(|&p| p),
                "{ch:?} flat edge at {w}x{h}"
            );
        }
        let right = bitmap('\u{E0B0}', w, h, t);
        let left = bitmap('\u{E0B2}', w, h, t);
        let mirrored: Vec<Vec<bool>> = right
            .iter()
            .map(|r| r.iter().rev().cloned().collect())
            .collect();
        assert_eq!(left, mirrored);
        for ch in ['\u{E0B1}', '\u{E0B3}', '\u{E0B5}', '\u{E0B7}'] {
            let bm = bitmap(ch, w, h, t);
            assert!(
                bm[0].iter().any(|&p| p) && bm[(h - 1) as usize].iter().any(|&p| p),
                "{ch:?}"
            );
        }
    }
}

#[test]
fn powerline_triangles_fill_their_corner() {
    for (w, h, t) in SIZES {
        let (w1, h1) = ((w - 1) as usize, (h - 1) as usize);
        let ll = bitmap('\u{E0B8}', w, h, t);
        assert!(ll[0][0] && ll[h1][0] && ll[h1][w1] && !ll[0][w1]);
        let lr = bitmap('\u{E0BA}', w, h, t);
        assert!(lr[0][w1] && lr[h1][0] && lr[h1][w1] && !lr[0][0]);
        let ul = bitmap('\u{E0BC}', w, h, t);
        assert!(ul[0][0] && ul[0][w1] && ul[h1][0] && !ul[h1][w1]);
        let ur = bitmap('\u{E0BE}', w, h, t);
        assert!(ur[0][0] && ur[0][w1] && ur[h1][w1] && !ur[h1][0]);
        let area = (w * h) as usize;
        let sum = count(&ll) + count(&ur);
        assert!(sum.abs_diff(area) <= (w + h) as usize, "{sum} vs {area}");
    }
}

#[test]
fn braille_draws_one_dot_per_bit() {
    for bits in [0x01u32, 0x03, 0x0F, 0x55, 0xAA, 0xFF, 0x80, 0x40] {
        let ch = char::from_u32(0x2800 + bits).unwrap();
        for (w, h, t) in SIZES {
            let s = shapes(ch, w, h, t);
            assert_eq!(s.items.len(), bits.count_ones() as usize, "{ch:?}");
            assert!(count(&bitmap(ch, w, h, t)) >= bits.count_ones() as usize);
        }
    }
}

#[test]
fn sextants_are_distinct_and_exclude_the_block_halves() {
    let mut seen = std::collections::HashSet::new();
    for cp in 0x1FB00..=0x1FB3Bu32 {
        let bm = bitmap(char::from_u32(cp).unwrap(), 8, 18, 1);
        let n = count(&bm);
        assert!(n > 0 && n < 8 * 18);
        assert_ne!(bm, bitmap('▌', 8, 18, 1), "no half blocks among sextants");
        assert_ne!(bm, bitmap('▐', 8, 18, 1));
        assert!(seen.insert(bm));
    }
}

/// Number of separate filled runs in a line of pixels.
fn rising_edges(line: &[bool]) -> usize {
    let mut prev = false;
    let mut n = 0;
    for &b in line {
        n += usize::from(b && !prev);
        prev = b;
    }
    n
}
