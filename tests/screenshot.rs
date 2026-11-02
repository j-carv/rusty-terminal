//! End-to-end test of `rterm --screenshot` (Windows only; under Wine via the cargo runner).
//! No window and no display are needed: the screen is rendered into an off-screen bitmap.
#![cfg(windows)]

#[path = "support/png.rs"]
mod png;

use std::process::Command;

const EXE: &str = env!("CARGO_BIN_EXE_rterm");

fn u32_at(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(b[i..i + 4].try_into().unwrap())
}

#[test]
fn screenshot_writes_a_24_bit_bmp_with_text() {
    let path = std::env::temp_dir().join(format!("rterm-shot-{}.bmp", std::process::id()));
    // Wine 9 does not route child stdout through the PTY (see BLOCKED.md): write to CON there.
    let cmd = if rterm::sys::is_wine() {
        "cmd.exe /c echo marker123 >CON"
    } else {
        "cmd.exe /c echo marker123"
    };
    let out = Command::new(EXE)
        .args(["--screenshot"])
        .arg(&path)
        .args(["--cmd", cmd, "--timeout-ms", "20000"])
        .output()
        .expect("run rterm --screenshot");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let bmp = std::fs::read(&path).expect("bmp written");
    let _ = std::fs::remove_file(&path);

    assert_eq!(&bmp[..2], b"BM");
    assert_eq!(u32_at(&bmp, 14), 40, "BITMAPINFOHEADER");
    let (w, h) = (u32_at(&bmp, 18) as usize, u32_at(&bmp, 22) as usize);
    assert_eq!(u16::from_le_bytes([bmp[28], bmp[29]]), 24);
    // Default config: 120 x 30 cells plus 2 x 8 px of padding at 96 dpi (scaled otherwise).
    assert!(w > 120 * 4 && h > 30 * 8, "unexpected size {w}x{h}");
    let row = (w * 3).div_ceil(4) * 4;
    assert_eq!(bmp.len(), 54 + row * h);
    assert_eq!((w - 2 * 8) % 120, 0, "width {w} is not 120 cells + padding");
    assert_eq!((h - 2 * 8) % 30, 0, "height {h} is not 30 cells + padding");

    // Not a uniform image: the first text row (the cursor sits on the next one) has glyph
    // pixels that differ from the background.
    let pixels = &bmp[54..];
    let first = &pixels[..3];
    let cell_h = (h - 2 * 8) / 30;
    // BMP rows are stored bottom-up: image row `y` is stored at `h - 1 - y`.
    let differing = (8..8 + cell_h)
        .flat_map(|y| (0..w).map(move |x| (h - 1 - y) * row + x * 3))
        .filter(|&i| &pixels[i..i + 3] != first)
        .count();
    assert!(
        differing > 30,
        "first row looks empty: {differing} pixels differ"
    );
    // The theme's background is #16181D (stored as BGR).
    assert_eq!(first, &[0x1D, 0x18, 0x16]);
}

// ----- inline images -----

/// A decoded 24-bit BMP written by `--screenshot`.
struct Bmp {
    w: usize,
    h: usize,
    row: usize,
    pixels: Vec<u8>,
}

impl Bmp {
    fn parse(bmp: &[u8]) -> Bmp {
        let (w, h) = (u32_at(bmp, 18) as usize, u32_at(bmp, 22) as usize);
        assert_eq!(u16::from_le_bytes([bmp[28], bmp[29]]), 24);
        Bmp {
            w,
            h,
            row: (w * 3).div_ceil(4) * 4,
            pixels: bmp[54..].to_vec(),
        }
    }

    /// The colour at (`x`, `y`), top-left origin, as `(r, g, b)`.
    fn at(&self, x: usize, y: usize) -> (u8, u8, u8) {
        // BMP rows are stored bottom-up and pixels as B, G, R.
        let i = (self.h - 1 - y) * self.row + x * 3;
        (self.pixels[i + 2], self.pixels[i + 1], self.pixels[i])
    }

    /// How many pixels of `(x0, y0, x1, y1)` have colour `c`, and how many pixels there are.
    fn count(
        &self,
        (x0, y0, x1, y1): (usize, usize, usize, usize),
        c: (u8, u8, u8),
    ) -> (usize, usize) {
        let mut hits = 0;
        for y in y0..y1 {
            for x in x0..x1 {
                hits += usize::from(self.at(x, y) == c);
            }
        }
        (hits, (x1 - x0) * (y1 - y0))
    }
}

/// Runs `--screenshot` with `feed` as the terminal's first output (`RTERM_SCREENSHOT_FEED`).
fn screenshot_of(feed: &[u8], tag: &str) -> Bmp {
    let dir = std::env::temp_dir();
    let feed_path = dir.join(format!("rterm-feed-{tag}-{}.bin", std::process::id()));
    let path = dir.join(format!("rterm-shot-{tag}-{}.bmp", std::process::id()));
    std::fs::write(&feed_path, feed).expect("write the feed");
    let out = Command::new(EXE)
        .args(["--screenshot"])
        .arg(&path)
        .args(["--cmd", "cmd.exe /c rem", "--timeout-ms", "20000"])
        .env("RTERM_SCREENSHOT_FEED", &feed_path)
        .output()
        .expect("run rterm --screenshot");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let bmp = std::fs::read(&path).expect("bmp written");
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&feed_path);
    Bmp::parse(&bmp)
}

#[test]
fn screenshot_draws_kitty_images_under_and_over_text_and_sixel() {
    const BG: (u8, u8, u8) = (0x16, 0x18, 0x1D);
    const RED: (u8, u8, u8) = (255, 0, 0);
    const BLUE: (u8, u8, u8) = (0, 0, 255);
    const GREEN: (u8, u8, u8) = (0, 255, 0);
    let shot = screenshot_of(&png::image_feed(), "images");

    // Cells of the default 120 x 30 grid, with 8 px of padding around them.
    let cw = (shot.w - 2 * 8) / 120;
    let ch = (shot.h - 2 * 8) / 30;
    assert!(cw >= 4 && ch >= 8, "cell {cw}x{ch}");
    let cell = |col: usize, row: usize| (8 + col * cw, 8 + row * ch);
    let area = |col: usize, row: usize, cols: usize, rows: usize| {
        let (x, y) = cell(col, row);
        (x, y, x + cols * cw, y + rows * ch)
    };
    let centre = |col: usize, row: usize| {
        let (x, y) = cell(col, row);
        (x + cw / 2, y + ch / 2)
    };

    // The background, far from every image.
    let (x, y) = centre(0, 0);
    assert_eq!(shot.at(x, y), BG);

    // The kitty PNG covers its 12 x 4 cells, and nothing beyond them.
    let (hits, total) = shot.count(area(2, 2, 12, 4), RED);
    assert!(
        hits * 100 >= total * 95,
        "kitty image: {hits} of {total} pixels are red"
    );
    let (x, y) = centre(8, 4);
    assert_eq!(shot.at(x, y), RED);
    let (x, y) = centre(14, 4);
    assert_eq!(shot.at(x, y), BG);

    // The z = -1 image is under the text: its empty cells show it, and the text is drawn over it.
    let (x, y) = centre(35, 3);
    assert_eq!(
        shot.at(x, y),
        BLUE,
        "the image under the text shows through empty cells"
    );
    let (hits, total) = shot.count(area(30, 3, 1, 1), BLUE);
    assert!(hits < total, "the text is drawn over the image");
    let (hits, total) = shot.count(area(29, 2, 8, 3), BLUE);
    assert!(
        hits * 100 >= total * 80,
        "the image under the text is drawn: {hits} of {total}"
    );

    // The sixel: 40 x 12 pixels from the top of row 11.
    let (x0, y0) = cell(2, 11);
    let (hits, total) = shot.count((x0, y0, x0 + 40, y0 + 12), GREEN);
    assert!(
        hits * 100 >= total * 95,
        "sixel: {hits} of {total} pixels are green"
    );
}
