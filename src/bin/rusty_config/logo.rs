//! The RUSTY wordmark of the header: original pixel-art lettering in forged, rusted iron.
//!
//! Each letter is a bitmap on a grid of *sub-pixels*, two per cell in both directions (a cell is
//! 2x2 sub-pixels). A procedural shader paints every lit sub-pixel (a vertical iron-to-ember
//! gradient, a bevel lit from the top left, a glowing lower lip, a few deterministic rust pits and
//! scratches) and an encoder folds each 2x2 block back into one terminal cell: a blank cell with
//! a background, a half block (`▀`, `▌`) or a quadrant block, always with the best two colours of
//! the block. Spaces, half blocks and quadrants are plain Unicode block elements: a terminal that
//! draws them natively gets crisp edges, and a font fallback only loses a little sharpness.
//!
//! Two sizes share the shader: [`Size::Large`] (7 rows) and [`Size::Compact`] (3 rows). Below
//! that the header falls back to plain text (see `view.rs`).

use super::palette::Forge;
use super::screen::{Buffer, Style};
use rterm::core::config::Rgb;

/// Which wordmark to draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    /// 39 x 7 cells: the full-detail lettering (12 sub-pixel rows, a blank one above and an ember
    /// glow row below).
    Large,
    /// 24 x 3 cells: the same lettering at half the height, for short or narrow windows.
    Compact,
}

impl Size {
    /// Height in cells.
    pub fn rows(self) -> usize {
        match self {
            Size::Large => 7,
            Size::Compact => 3,
        }
    }

    /// Blank sub-pixel rows kept above and below the letters.
    fn pad(self) -> usize {
        match self {
            Size::Large => 1,
            Size::Compact => 0,
        }
    }

    /// Width in cells.
    pub fn cols(self) -> usize {
        match self {
            Size::Large => 39,
            Size::Compact => 24,
        }
    }
}

/// Sub-pixels between two letters.
const GAP: usize = 2;

/// R, U, S, T, Y: 14 x 12 sub-pixels each. Stems are 4 wide and bars 2 tall (16 screen pixels
/// either way). Outer corners are chamfered, the T and Y stand on forged feet, the T has drop
/// serifs and the leg of the R kicks out. `o` is a lit sub-pixel with a rivet.
const LARGE: [[&str; 12]; 5] = [
    [
        ".###########..",
        "##o###########",
        "####......####",
        "####......####",
        "####......####",
        "##############",
        "############..",
        "####....####..",
        "####....####..",
        "####.....####.",
        "####.....####.",
        "####......####",
    ],
    [
        "#####....#####",
        "#o##......##o#",
        "####......####",
        "####......####",
        "####......####",
        "####......####",
        "####......####",
        "####......####",
        "####......####",
        "#####....#####",
        ".############.",
        "..##########..",
    ],
    [
        ".############.",
        "##o###########",
        "####..........",
        "####..........",
        "####..........",
        ".############.",
        "..############",
        "..........####",
        "..........####",
        "..........####",
        "##############",
        ".############.",
    ],
    [
        ".############.",
        "#o##########o#",
        "###..####..###",
        "##...####...##",
        ".....####.....",
        ".....####.....",
        ".....####.....",
        ".....####.....",
        ".....####.....",
        ".....####.....",
        "....######....",
        "...########...",
    ],
    [
        "####......####",
        "#o##......##o#",
        ".####....####.",
        "..####..####..",
        "...########...",
        "....######....",
        ".....####.....",
        ".....####.....",
        ".....####.....",
        ".....####.....",
        "....######....",
        "...########...",
    ],
];

/// The same letters at 8 x 6 sub-pixels: stems 2 wide, bars 1 tall.
const COMPACT: [[&str; 6]; 5] = [
    [
        "#######.", "##....##", "##....##", "#######.", "##..##..", "##...###",
    ],
    [
        "##....##", "##....##", "##....##", "##....##", "###..###", ".######.",
    ],
    [
        ".#######", "##......", ".######.", "......##", "......##", "#######.",
    ],
    [
        "########", "...##...", "...##...", "...##...", "...##...", "...##...",
    ],
    [
        "##....##", "##....##", ".##..##.", "..####..", "...##...", "...##...",
    ],
];

/// The lit sub-pixels of the whole word, row by row: 0 = page, 1 = metal, 2 = a rivet.
fn mask(size: Size) -> Vec<Vec<u8>> {
    let letters: Vec<Vec<&str>> = match size {
        Size::Large => LARGE.iter().map(|l| l.to_vec()).collect(),
        Size::Compact => COMPACT.iter().map(|l| l.to_vec()).collect(),
    };
    let rows = letters[0].len();
    (0..rows)
        .map(|y| {
            let mut row = Vec::new();
            for (i, letter) in letters.iter().enumerate() {
                if i > 0 {
                    row.extend(std::iter::repeat_n(0, GAP));
                }
                row.extend(letter[y].bytes().map(|b| match b {
                    b'#' => 1,
                    b'o' => 2,
                    _ => 0,
                }));
            }
            row
        })
        .collect()
}

/// Deterministic noise for a sub-pixel (no random state anywhere).
fn hash(x: usize, y: usize) -> u32 {
    let mut h = (x as u32)
        .wrapping_mul(374_761_393)
        .wrapping_add((y as u32).wrapping_mul(668_265_263));
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    h ^ (h >> 16)
}

/// `a` towards `b` by `pct` percent.
fn mix(a: Rgb, b: Rgb, pct: i32) -> Rgb {
    let m = |a: u8, b: u8| ((i32::from(a) * (100 - pct) + i32::from(b) * pct + 50) / 100) as u8;
    Rgb::new(m(a.r, b.r), m(a.g, b.g), m(a.b, b.b))
}

/// The body colour of the metal at `t` percent of the height (0 = top, 100 = bottom).
fn ramp(stops: &[(i32, Rgb)], t: i32) -> Rgb {
    for pair in stops.windows(2) {
        let ((t0, c0), (t1, c1)) = (pair[0], pair[1]);
        if t <= t1 {
            return mix(c0, c1, (t - t0) * 100 / (t1 - t0).max(1));
        }
    }
    stops[stops.len() - 1].1
}

/// The colour of every sub-pixel: `None` where the background shows through.
fn shade(mask: &[Vec<u8>], forge: &Forge) -> Vec<Vec<Option<Rgb>>> {
    let (h, w) = (mask.len(), mask[0].len());
    let lit = |x: isize, y: isize| {
        x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h && mask[y as usize][x as usize] > 0
    };
    let mut out = vec![vec![None; w]; h];
    for (y, row) in out.iter_mut().enumerate() {
        for (x, px) in row.iter_mut().enumerate() {
            if mask[y][x] == 0 {
                continue;
            }
            let (xi, yi) = (x as isize, y as isize);
            let noise = hash(x, y);
            let t = (y * 100 / (h - 1)) as i32;
            let jitter = (noise >> 4) as i32 % 9 - 4;
            let mut body = ramp(&forge.stops, (t + jitter).clamp(0, 100));
            let (up, down) = (lit(xi, yi - 1), lit(xi, yi + 1));
            let (left, right) = (lit(xi - 1, yi), lit(xi + 1, yi));
            if up && down && left && right {
                // The molten core: the middle of a stroke runs hotter than its edges.
                let depth = (1..=3).take_while(|&k| lit(xi - k, yi)).count();
                let depth = depth.min((1..=3).take_while(|&k| lit(xi + k, yi)).count()) as i32;
                let core = 10 + 5 * depth.min(2);
                body = mix(body, forge.hot, core * (30 + 70 * t / 100) / 100);
            }
            // Cold steel catches a bluish light, the hot part a warm one.
            let cold = (100 - t * 24 / 10).max(0);
            let light = mix(forge.hi, forge.cool_hi, cold);
            let mut c = body;
            // The glare is stronger on the cold steel than on the glowing part.
            if !up {
                c = mix(body, light, 40 + cold * 15 / 100);
            } else if !left {
                c = mix(body, light, 24 + cold * 10 / 100);
            }
            if !up && !down && y != h - 1 {
                // A one-row bar has no room for both edges: keep the lit one, a little calmer.
                c = mix(body, light, 28);
            } else if !down && y == h - 1 {
                c = mix(body, forge.lip, 55);
            } else if !down {
                c = mix(body, forge.lo, 52);
            } else if !right {
                c = mix(body, forge.lo, 36);
            } else if mask[y][x] == 2 {
                c = mix(c, forge.lo, 55); // a rivet
            } else if (x > 0 && mask[y][x - 1] == 2) || (y > 0 && mask[y - 1][x] == 2) {
                c = mix(c, light, 30); // the lit rim of the rivet before it
            } else if up && left && t < 70 && noise.is_multiple_of(13) {
                c = mix(c, forge.lo, 30); // a rust pit
            } else if up && left && noise % 29 == 1 {
                c = mix(c, forge.hi, 18); // a pale scratch
            }
            *px = Some(c);
        }
    }
    out
}

/// The block element that draws exactly the sub-pixels in `lit` (`TL`=8, `TR`=4, `BL`=2, `BR`=1).
fn element(lit: u8) -> char {
    match lit {
        0b1000 => '▘',
        0b0100 => '▝',
        0b0010 => '▖',
        0b0001 => '▗',
        0b1100 => '▀',
        0b0011 => '▄',
        0b1010 => '▌',
        0b0101 => '▐',
        0b1001 => '▚',
        0b0110 => '▞',
        0b1110 => '▛',
        0b1101 => '▜',
        0b1011 => '▙',
        0b0111 => '▟',
        _ => '█',
    }
}

/// The two-colour splits tried on a block that is lit all over, best looking first: a half
/// block, then the other halves and the single quadrants. Ties keep the earlier one.
const SPLITS: [u8; 8] = [
    0b1100, 0b1010, 0b1000, 0b0100, 0b0010, 0b0001, 0b1001, 0b0110,
];

fn mean(px: &[Rgb]) -> Rgb {
    let n = px.len() as i32;
    let avg = |f: fn(&Rgb) -> u8| (px.iter().map(|c| i32::from(f(c))).sum::<i32>() + n / 2) / n;
    Rgb::new(avg(|c| c.r) as u8, avg(|c| c.g) as u8, avg(|c| c.b) as u8)
}

fn error(px: &[Rgb], to: Rgb) -> i64 {
    px.iter()
        .map(|c| {
            let d = |a: u8, b: u8| i64::from(a) - i64::from(b);
            d(c.r, to.r).pow(2) + d(c.g, to.g).pow(2) + d(c.b, to.b).pow(2)
        })
        .sum()
}

/// One terminal cell: the character, its foreground and its background.
type Glyph = (char, Rgb, Rgb);

/// Folds the four sub-pixels of a cell (`None` = page background) into one glyph.
///
/// The silhouette comes first: a block that is only partly lit draws exactly its lit sub-pixels
/// in their mean colour over the page. A block lit all over shows the best two colours of it, so
/// the bevel and the gradient survive inside the letters.
fn encode_cell(block: [Option<Rgb>; 4], bg: Rgb) -> Option<Glyph> {
    let lit_bits = block
        .iter()
        .enumerate()
        .filter(|(_, c)| c.is_some())
        .fold(0u8, |bits, (i, _)| bits | 8 >> i);
    let colours: Vec<Rgb> = block.iter().flatten().copied().collect();
    match colours.len() {
        0 => None,
        1..=3 => Some((element(lit_bits), mean(&colours), bg)),
        _ if colours.iter().all(|&c| c == colours[0]) => Some((' ', bg, colours[0])),
        _ => {
            let mut best: Option<(i64, Glyph)> = None;
            for bits in SPLITS {
                let pick = |on: bool| -> Vec<Rgb> {
                    colours
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| (bits >> (3 - i) & 1 == 1) == on)
                        .map(|(_, &c)| c)
                        .collect()
                };
                let (on, off) = (pick(true), pick(false));
                let (fg, back) = (mean(&on), mean(&off));
                let err = error(&on, fg) + error(&off, back);
                if best.is_none_or(|(e, _)| err < e) {
                    best = Some((err, (element(bits), fg, back)));
                }
            }
            best.map(|(_, glyph)| glyph)
        }
    }
}

/// A dim ember halo in the last row, under every lit sub-pixel above it and a little to each side.
fn glow(px: &mut [Vec<Option<Rgb>>], forge: &Forge, bg: Rgb) {
    let (h, w) = (px.len(), px[0].len());
    let y = h - 1;
    let lit = |x: isize| x >= 0 && (x as usize) < w && px[y - 1][x as usize].is_some();
    let halo: Vec<(usize, Rgb)> = (0..w)
        .filter(|&x| px[y][x].is_none())
        .filter_map(|x| {
            let x = x as isize;
            let s =
                100 * i32::from(lit(x)) + 45 * i32::from(lit(x - 1)) + 45 * i32::from(lit(x + 1));
            (s > 0).then(|| (x as usize, mix(bg, forge.glow, (s * 15 / 100).min(22))))
        })
        .collect();
    for (x, c) in halo {
        px[y][x] = Some(c);
    }
}

/// The cells of the wordmark, row by row: `None` where nothing is drawn.
pub fn cells(size: Size, forge: &Forge, bg: Rgb) -> Vec<Vec<Option<Glyph>>> {
    let mut px = shade(&mask(size), forge);
    let width = px[0].len();
    // Half a cell of air above and below the lettering, so it never touches what is around it.
    for _ in 0..size.pad() {
        px.insert(0, vec![None; width]);
        px.push(vec![None; width]);
    }
    if size.pad() > 0 {
        glow(&mut px, forge, bg);
    }
    (0..px.len() / 2)
        .map(|cy| {
            (0..size.cols())
                .map(|cx| {
                    let at = |dx: usize, dy: usize| {
                        let x = cx * 2 + dx;
                        (x < width).then(|| px[cy * 2 + dy][x]).flatten()
                    };
                    encode_cell([at(0, 0), at(1, 0), at(0, 1), at(1, 1)], bg)
                })
                .collect()
        })
        .collect()
}

/// Draws the wordmark with its top-left cell at (`x`, `y`).
pub fn paint(buf: &mut Buffer, x: usize, y: usize, size: Size, forge: &Forge, bg: Rgb) {
    for (cy, row) in cells(size, forge, bg).iter().enumerate() {
        for (cx, glyph) in row.iter().enumerate() {
            if let Some((ch, fg, back)) = *glyph {
                buf.set(x + cx, y + cy, ch, Style::new(fg).on(back));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rusty_config::palette::Ui;
    use rterm::core::chrome::palette::{contrast, luminance};

    fn both() -> [Ui; 2] {
        [Ui::dark(), Ui::light()]
    }

    #[test]
    fn letters_are_rectangular_and_the_word_fits_its_size() {
        for letter in LARGE {
            assert_eq!(letter.len(), 12);
            assert!(letter.iter().all(|r| r.len() == 14), "{letter:?}");
        }
        for letter in COMPACT {
            assert!(letter.iter().all(|r| r.len() == 8), "{letter:?}");
        }
        for size in [Size::Large, Size::Compact] {
            let m = mask(size);
            assert_eq!(m.len() + 2 * size.pad(), size.rows() * 2);
            // Whole cells: the grid is exactly as wide as the cells say (no clipped half cell).
            assert_eq!(m[0].len(), size.cols() * 2);
            assert!(m.iter().all(|r| r.len() == m[0].len()));
        }
    }

    #[test]
    fn the_word_is_five_separated_letters() {
        for size in [Size::Large, Size::Compact] {
            let m = mask(size);
            let columns: Vec<bool> = (0..m[0].len())
                .map(|x| m.iter().any(|r| r[x] > 0))
                .collect();
            let runs =
                columns.windows(2).filter(|w| !w[0] && w[1]).count() + usize::from(columns[0]);
            assert_eq!(runs, 5, "{size:?}");
        }
    }

    #[test]
    fn only_plain_block_elements_are_used() {
        for ui in both() {
            for size in [Size::Large, Size::Compact] {
                for row in cells(size, &ui.forge, ui.bg) {
                    for (ch, ..) in row.into_iter().flatten() {
                        assert!(" ▀▄▌▐▘▝▖▗▚▞▛▜▙▟".contains(ch), "{ch:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn shading_is_deterministic() {
        let ui = Ui::dark();
        assert_eq!(
            cells(Size::Large, &ui.forge, ui.bg),
            cells(Size::Large, &ui.forge, ui.bg)
        );
    }

    #[test]
    fn the_metal_stands_out_from_the_page_in_both_themes() {
        for ui in both() {
            for size in [Size::Large, Size::Compact] {
                let px = shade(&mask(size), &ui.forge);
                let lit: Vec<Rgb> = px.iter().flatten().flatten().copied().collect();
                let count = |min: f64| lit.iter().filter(|&&c| contrast(c, ui.bg) >= min).count();
                // The shadowed edges may sink towards the page, but nothing vanishes into it.
                assert_eq!(count(1.3), lit.len(), "{size:?} on {:?}", ui.bg);
                assert!(count(2.0) * 10 >= lit.len() * 6, "{size:?} on {:?}", ui.bg);
            }
        }
    }

    #[test]
    fn the_bottom_lip_glows_hotter_than_the_cold_top() {
        for ui in both() {
            let px = shade(&mask(Size::Large), &ui.forge);
            let hot = luminance(px[11][1].unwrap());
            let cold = luminance(px[1][1].unwrap());
            // Dark: steel (cold) is darker than the glowing lip; light: the same, against paper.
            assert!(hot > cold, "{hot} {cold}");
        }
    }

    #[test]
    fn a_lit_block_picks_the_element_that_matches_its_colours() {
        let (a, b, bg) = (
            Rgb::new(200, 90, 40),
            Rgb::new(40, 40, 60),
            Rgb::new(0, 0, 0),
        );
        let (a, b) = (Some(a), Some(b));
        let (ca, cb) = (a.unwrap(), b.unwrap());
        assert_eq!(encode_cell([a, a, b, b], bg), Some(('▀', ca, cb)));
        assert_eq!(encode_cell([a, b, a, b], bg), Some(('▌', ca, cb)));
        assert_eq!(encode_cell([a, a, a, b], bg), Some(('▗', cb, ca)));
        assert_eq!(encode_cell([a, b, b, a], bg), Some(('▚', ca, cb)));
        assert_eq!(encode_cell([a, a, a, a], bg), Some((' ', bg, ca)));
        assert_eq!(encode_cell([None; 4], bg), None);
    }

    #[test]
    fn a_partly_lit_block_keeps_the_silhouette_over_the_page() {
        let (a, b, bg) = (
            Rgb::new(200, 90, 40),
            Rgb::new(40, 40, 60),
            Rgb::new(1, 2, 3),
        );
        let (a, b) = (Some(a), Some(b));
        let mid = mean(&[a.unwrap(), b.unwrap()]);
        assert_eq!(
            encode_cell([None, a, a, a], bg),
            Some(('▟', a.unwrap(), bg))
        );
        assert_eq!(encode_cell([None, a, b, a], bg).map(|g| g.0), Some('▟'));
        assert_eq!(encode_cell([a, b, None, None], bg), Some(('▀', mid, bg)));
        assert_eq!(
            encode_cell([None, None, None, b], bg),
            Some(('▗', b.unwrap(), bg))
        );
        assert_eq!(encode_cell([a, None, None, a], bg).map(|g| g.0), Some('▚'));
        assert_eq!(encode_cell([None, b, None, b], bg).map(|g| g.0), Some('▐'));
    }

    #[test]
    fn paint_draws_inside_the_given_origin_only() {
        let ui = Ui::dark();
        let mut buf = Buffer::new(60, 12, ui.bg);
        let blank = buf.clone();
        paint(&mut buf, 3, 2, Size::Compact, &ui.forge, ui.bg);
        assert_ne!(buf, blank);
        for y in 0..12 {
            for x in 0..60 {
                let inside = (3..3 + 24).contains(&x) && (2..2 + 3).contains(&y);
                assert!(inside || buf.cell(x, y) == blank.cell(x, y), "{x},{y}");
            }
        }
    }
}
