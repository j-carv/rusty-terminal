//! End-to-end test of `rterm --screenshot` (Windows only; under Wine via the cargo runner).
//! No window and no display are needed: the screen is rendered into an off-screen bitmap.
#![cfg(windows)]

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
    // Default config: 120 x 30 cells plus 2 x 4 px of padding at 96 dpi (scaled otherwise).
    assert!(w > 120 * 4 && h > 30 * 8, "unexpected size {w}x{h}");
    let row = (w * 3).div_ceil(4) * 4;
    assert_eq!(bmp.len(), 54 + row * h);
    assert_eq!((w - 2 * 4) % 120, 0, "width {w} is not 120 cells + padding");
    assert_eq!((h - 2 * 4) % 30, 0, "height {h} is not 30 cells + padding");

    // Not a uniform image: the first text row (the cursor sits on the next one) has glyph
    // pixels that differ from the background.
    let pixels = &bmp[54..];
    let first = &pixels[..3];
    let cell_h = (h - 2 * 4) / 30;
    // BMP rows are stored bottom-up: image row `y` is stored at `h - 1 - y`.
    let differing = (4..4 + cell_h)
        .flat_map(|y| (0..w).map(move |x| (h - 1 - y) * row + x * 3))
        .filter(|&i| &pixels[i..i + 3] != first)
        .count();
    assert!(
        differing > 30,
        "first row looks empty: {differing} pixels differ"
    );
    // The theme's background is #0C0C0C (stored as BGR).
    assert_eq!(first, &[0x0C, 0x0C, 0x0C]);
}
