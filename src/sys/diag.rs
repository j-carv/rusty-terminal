//! Two small Win32 calls for the crash reporter (`platform::crash`): a message box and the
//! local clock. Kept apart from `user32` so the reporter does not pull the window bindings.

use std::ffi::c_void;

/// `MB_OK | MB_ICONERROR`.
const MB_OK_ERROR: u32 = 0x10;

/// Mirror of `SYSTEMTIME` (minwinbase.h).
#[repr(C)]
#[derive(Default)]
struct SystemTime {
    year: u16,
    month: u16,
    day_of_week: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    milliseconds: u16,
}

#[link(name = "user32")]
extern "system" {
    fn MessageBoxW(hwnd: *mut c_void, text: *const u16, caption: *const u16, kind: u32) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn GetLocalTime(time: *mut SystemTime);
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Shows a modal error box with an OK button and waits for it to be dismissed.
pub fn error_box(text: &str, caption: &str) {
    let (text, caption) = (wide(text), wide(caption));
    // SAFETY: both strings are NUL-terminated UTF-16 that outlive the call; a null owner window
    // makes the box top-level.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            caption.as_ptr(),
            MB_OK_ERROR,
        )
    };
}

/// Local date and time as `[year, month, day, hour, minute, second]`.
pub fn local_time() -> [u16; 6] {
    let mut t = SystemTime::default();
    // SAFETY: `t` is a valid, writable SYSTEMTIME.
    unsafe { GetLocalTime(&mut t) };
    [t.year, t.month, t.day, t.hour, t.minute, t.second]
}
