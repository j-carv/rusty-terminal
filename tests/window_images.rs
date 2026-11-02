//! Inline images in the real window (Windows only; under Wine it needs a display, which
//! `scripts/verify.sh` provides with Xvfb). The window paints into its own back buffer, a
//! different surface from the off-screen DIB of `--screenshot`: this checks that path.
#![cfg(windows)]

#[path = "support/png.rs"]
mod png;

use rterm::sys::{gdi32, to_wide, user32};
use std::ffi::c_void;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The tests find "the" window by class name, so they must not run at the same time.
static ONE_WINDOW_AT_A_TIME: Mutex<()> = Mutex::new(());

const EXE: &str = env!("CARGO_BIN_EXE_rterm");
const WM_COPYDATA: u32 = 0x004A;
const BI_RGB: u32 = 0;
const DIB_RGB_COLORS: u32 = 0;
const SRCCOPY: u32 = 0x00CC_0020;

fn find_window() -> Option<user32::Hwnd> {
    let class = to_wide("rtermWindow");
    // SAFETY: NUL-terminated UTF-16 class name; a null window name matches any title.
    let hwnd = unsafe { user32::FindWindowW(class.as_ptr(), std::ptr::null()) };
    (!hwnd.is_null()).then_some(hwnd)
}

#[repr(C)]
struct InfoHeader {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bit_count: u16,
    compression: u32,
    size_image: u32,
    x_ppm: i32,
    y_ppm: i32,
    clr_used: u32,
    clr_important: u32,
}

#[repr(C)]
struct Info {
    header: InfoHeader,
    colors: [u32; 1],
}

#[link(name = "gdi32")]
extern "system" {
    fn GetDIBits(
        dc: *mut c_void,
        bitmap: *mut c_void,
        first: u32,
        lines: u32,
        bits: *mut c_void,
        info: *mut Info,
        usage: u32,
    ) -> i32;
}

/// The client area of `hwnd` as top-down 32-bit pixels (B, G, R, unused), `w` x `h`.
fn client_pixels(hwnd: user32::Hwnd) -> (usize, usize, Vec<u8>) {
    let mut r = user32::Rect::default();
    // SAFETY: valid window handle and a live RECT.
    unsafe { user32::GetClientRect(hwnd, &mut r) };
    let (w, h) = (r.width().max(1) as usize, r.height().max(1) as usize);
    // SAFETY: the window DC is released below; every object made here is deleted.
    let (src, mem, bitmap, old) = unsafe {
        let src = user32::GetDC(hwnd);
        let mem = gdi32::CreateCompatibleDC(std::ptr::null_mut());
        let bitmap = gdi32::CreateCompatibleBitmap(src, w as i32, h as i32);
        let old = gdi32::SelectObject(mem, bitmap);
        gdi32::BitBlt(mem, 0, 0, w as i32, h as i32, src, 0, 0, SRCCOPY);
        (src, mem, bitmap, old)
    };
    let mut info = Info {
        header: InfoHeader {
            size: std::mem::size_of::<InfoHeader>() as u32,
            width: w as i32,
            height: -(h as i32),
            planes: 1,
            bit_count: 32,
            compression: BI_RGB,
            size_image: 0,
            x_ppm: 0,
            y_ppm: 0,
            clr_used: 0,
            clr_important: 0,
        },
        colors: [0],
    };
    let mut bits = vec![0u8; w * h * 4];
    // SAFETY: `bits` holds `w * h * 4` bytes, the size of a 32-bit top-down image of `w` x `h`,
    // and `info` describes exactly that.
    unsafe {
        GetDIBits(
            mem,
            bitmap,
            0,
            h as u32,
            bits.as_mut_ptr().cast(),
            &mut info,
            DIB_RGB_COLORS,
        );
        gdi32::SelectObject(mem, old);
        gdi32::DeleteObject(bitmap);
        gdi32::DeleteDC(mem);
        user32::ReleaseDC(hwnd, src);
    }
    (w, h, bits)
}

/// How many pixels of `bits` (see [`client_pixels`]) have colour `rgb`.
fn count(bits: &[u8], rgb: (u8, u8, u8)) -> usize {
    bits.chunks_exact(4)
        .filter(|p| (p[2], p[1], p[0]) == rgb)
        .count()
}

/// `WM_COPYDATA` with `bytes` as output of the active tab (`dwData` 0).
fn feed_active_tab(hwnd: user32::Hwnd, bytes: &[u8]) {
    #[repr(C)]
    struct CopyData {
        data: usize,
        len: u32,
        ptr: *const u8,
    }
    let cd = CopyData {
        data: 0,
        len: bytes.len() as u32,
        ptr: bytes.as_ptr(),
    };
    // SAFETY: valid window handle; the message is synchronous, so `cd` and `bytes` outlive it.
    unsafe { user32::SendMessageW(hwnd, WM_COPYDATA, 0, (&raw const cd) as isize) };
}

#[test]
fn images_fed_to_the_window_are_drawn_on_screen() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if rterm::sys::is_wine() && std::env::var_os("DISPLAY").is_none() {
        eprintln!("NOTE: no DISPLAY under Wine; run through scripts/verify.sh (Xvfb). Skipped.");
        return;
    }
    // RTERM_FEED lets the test write output into the pane (see shellint.rs); the child only
    // keeps the window alive.
    let child = Command::new(EXE)
        .env("RTERM_FEED", "1")
        .env_remove("RTERM_LATENCY_LOG")
        .args(["--measure-ram", "8000", "--cmd", "ping.exe -n 61 127.0.0.1"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn rterm");
    let deadline = Instant::now() + Duration::from_secs(15);
    let hwnd = loop {
        if let Some(h) = find_window() {
            break h;
        }
        assert!(Instant::now() < deadline, "the window never appeared");
        std::thread::sleep(Duration::from_millis(50));
    };
    std::thread::sleep(Duration::from_millis(700));
    feed_active_tab(hwnd, &png::image_feed());
    // The pane repaints on the next paint message; give the window time to show it.
    std::thread::sleep(Duration::from_millis(800));
    let (_, _, bits) = client_pixels(hwnd);
    let red = count(&bits, (255, 0, 0));
    let blue = count(&bits, (0, 0, 255));
    let green = count(&bits, (0, 255, 0));
    let out = child.wait_with_output().expect("wait for rterm");
    assert!(out.status.success(), "status: {:?}", out.status);

    // The kitty image covers 12 x 4 cells, the image under the text 8 x 3 cells (less the text)
    // and the sixel is 40 x 12 pixels: these floors are far below what a drawn image gives, and
    // a missing image is far below them.
    assert!(
        red >= 2000,
        "the kitty image is not on screen: {red} red pixels"
    );
    assert!(
        blue >= 1500,
        "the image under the text is not on screen: {blue} blue pixels"
    );
    assert!(
        green >= 300,
        "the sixel is not on screen: {green} green pixels"
    );
}
