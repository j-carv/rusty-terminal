//! Windows back end: hand-written kernel32 bindings.

use std::ffi::c_void;
use std::io;
use std::sync::atomic::{AtomicU64, Ordering};

type Handle = *mut c_void;

const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
const ENABLE_VIRTUAL_TERMINAL_PROCESSING: u32 = 0x0004;
const INVALID_HANDLE_VALUE: Handle = -1isize as Handle;
const EPOCH_DIFF_SECS: i64 = 11_644_473_600;

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct SystemTime {
    year: u16,
    month: u16,
    day_of_week: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    millis: u16,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct FileTime {
    low: u32,
    high: u32,
}

#[repr(C)]
#[derive(Default)]
struct ConsoleScreenBufferInfo {
    size: [i16; 2],
    cursor: [i16; 2],
    attributes: u16,
    window: [i16; 4], // left, top, right, bottom
    max_size: [i16; 2],
}

#[repr(C)]
#[derive(Default)]
struct ByHandleFileInformation {
    attributes: u32,
    creation: FileTime,
    access: FileTime,
    write: FileTime,
    volume_serial: u32,
    size_high: u32,
    size_low: u32,
    links: u32,
    index_high: u32,
    index_low: u32,
}

#[link(name = "kernel32")]
extern "system" {
    fn GetCommandLineW() -> *const u16;
    fn GetStdHandle(which: u32) -> Handle;
    fn GetConsoleMode(h: Handle, mode: *mut u32) -> i32;
    fn SetConsoleMode(h: Handle, mode: u32) -> i32;
    fn GetConsoleScreenBufferInfo(h: Handle, info: *mut ConsoleScreenBufferInfo) -> i32;
    fn GetDiskFreeSpaceExW(
        dir: *const u16,
        avail: *mut u64,
        total: *mut u64,
        free: *mut u64,
    ) -> i32;
    fn GetLogicalDrives() -> u32;
    fn GetDriveTypeW(root: *const u16) -> u32;
    fn FileTimeToSystemTime(ft: *const FileTime, st: *mut SystemTime) -> i32;
    fn SystemTimeToFileTime(st: *const SystemTime, ft: *mut FileTime) -> i32;
    fn SystemTimeToTzSpecificLocalTime(
        tz: *const c_void,
        utc: *const SystemTime,
        local: *mut SystemTime,
    ) -> i32;
    fn GetFileInformationByHandle(h: Handle, info: *mut ByHandleFileInformation) -> i32;
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Saved console mode of stdout before `enable_vt` (to restore it on exit).
static SAVED_MODE: AtomicU64 = AtomicU64::new(u64::MAX);

/// One-time process setup. Nothing to do on Windows: Ctrl+C keeps the default behaviour.
pub fn init() {}

/// Handle of stdout if it is a console, with its current mode.
fn console_out() -> Option<(Handle, u32)> {
    // SAFETY: GetStdHandle takes a constant; the result is only passed to console APIs below.
    let h = unsafe { GetStdHandle(STD_OUTPUT_HANDLE) };
    if h.is_null() || h == INVALID_HANDLE_VALUE {
        return None;
    }
    let mut mode = 0u32;
    // SAFETY: `h` is a handle owned by the process; `mode` is a live local.
    if unsafe { GetConsoleMode(h, &mut mode) } == 0 {
        return None;
    }
    Some((h, mode))
}

/// Turns on `ENABLE_VIRTUAL_TERMINAL_PROCESSING` for the stdout console; true if ANSI works.
pub fn enable_vt() -> bool {
    let Some((h, mode)) = console_out() else {
        return false;
    };
    if mode & ENABLE_VIRTUAL_TERMINAL_PROCESSING != 0 {
        return true;
    }
    // SAFETY: `h` is a valid console output handle (checked by GetConsoleMode above).
    let ok = unsafe { SetConsoleMode(h, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING) } != 0;
    if ok {
        SAVED_MODE.store(mode as u64, Ordering::Relaxed);
    }
    ok
}

/// Puts the console mode back after `enable_vt`.
pub fn restore_console() {
    let saved = SAVED_MODE.swap(u64::MAX, Ordering::Relaxed);
    if saved == u64::MAX {
        return;
    }
    if let Some((h, _)) = console_out() {
        // SAFETY: valid console output handle; restores the mode read earlier.
        unsafe {
            SetConsoleMode(h, saved as u32);
        }
    }
}

/// Width in columns of the console window attached to stdout, if any.
pub fn term_width() -> Option<usize> {
    term_size().map(|s| s.0)
}

/// The raw process command line (UTF-16 decoded; unpaired surrogates become U+FFFD).
pub fn command_line() -> String {
    // SAFETY: GetCommandLineW returns a NUL-terminated string that lives as long as the process.
    unsafe {
        let p = GetCommandLineW();
        let mut len = 0;
        while *p.add(len) != 0 {
            len += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(p, len))
    }
}

/// Offset of local time from UTC, in seconds, at the given instant.
pub fn local_offset(utc_secs: i64) -> i64 {
    let ticks = (utc_secs + EPOCH_DIFF_SECS).max(0) as u64 * 10_000_000;
    let ft = FileTime {
        low: ticks as u32,
        high: (ticks >> 32) as u32,
    };
    let (mut utc, mut local, mut back) = (
        SystemTime::default(),
        SystemTime::default(),
        FileTime::default(),
    );
    // SAFETY: all pointers refer to live locals of the exact structure types the APIs expect;
    // a null time zone means "the current time zone".
    let ok = unsafe {
        FileTimeToSystemTime(&ft, &mut utc) != 0
            && SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) != 0
            && SystemTimeToFileTime(&local, &mut back) != 0
    };
    if !ok {
        return 0;
    }
    let back_ticks = ((back.high as u64) << 32) | back.low as u64;
    (back_ticks as i64 - ticks as i64) / 10_000_000
}

/// `(total, free, available)` bytes of the volume holding `path`.
pub fn disk_space(path: &str) -> io::Result<(u64, u64, u64)> {
    let w = wide(path);
    let (mut avail, mut total, mut free) = (0u64, 0u64, 0u64);
    // SAFETY: `w` is NUL terminated; the three out pointers are live locals.
    let ok = unsafe { GetDiskFreeSpaceExW(w.as_ptr(), &mut avail, &mut total, &mut free) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((total, free, avail))
}

/// Root paths (`C:\`) of the fixed, removable, remote and RAM drives that are present.
pub fn drive_roots() -> Vec<String> {
    // SAFETY: no arguments; returns a bit mask of drive letters.
    let mask = unsafe { GetLogicalDrives() };
    let mut roots = Vec::new();
    for i in 0..26u32 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let root = format!("{}:\\", (b'A' + i as u8) as char);
        let w = wide(&root);
        // SAFETY: `w` is a NUL terminated root path.
        let kind = unsafe { GetDriveTypeW(w.as_ptr()) };
        // 2 removable, 3 fixed, 4 remote, 6 RAM disk
        if matches!(kind, 2 | 3 | 4 | 6) {
            roots.push(root);
        }
    }
    roots
}

/// Hard-link count and 64-bit file index of an open file.
pub fn file_ids(file: &std::fs::File) -> Option<(u32, u64)> {
    use std::os::windows::io::AsRawHandle;
    let mut info = ByHandleFileInformation::default();
    // SAFETY: the handle belongs to the live `file`; `info` matches BY_HANDLE_FILE_INFORMATION.
    let ok = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) };
    (ok != 0).then_some((
        info.links,
        ((info.index_high as u64) << 32) | info.index_low as u64,
    ))
}

/// Size `(columns, rows)` of the console window attached to stdout, if any.
pub fn term_size() -> Option<(usize, usize)> {
    let (h, _) = console_out()?;
    let mut info = ConsoleScreenBufferInfo::default();
    // SAFETY: `h` is a console handle and `info` matches CONSOLE_SCREEN_BUFFER_INFO.
    if unsafe { GetConsoleScreenBufferInfo(h, &mut info) } == 0 {
        return None;
    }
    let w = info.window[2] - info.window[0] + 1;
    let rows = info.window[3] - info.window[1] + 1;
    (w > 0 && rows > 0).then_some((w as usize, rows as usize))
}

/// The console input in raw mode with virtual terminal sequences for the special keys; the
/// original mode comes back when it is dropped.
pub struct Keys {
    file: std::fs::File,
    saved: u32,
}

/// Opens `CONIN$` for reading keys (works even when stdin is a pipe).
pub fn open_keys() -> Option<Keys> {
    use std::os::windows::io::AsRawHandle;
    const PROCESSED_INPUT: u32 = 0x1;
    const LINE_INPUT: u32 = 0x2;
    const ECHO_INPUT: u32 = 0x4;
    const VT_INPUT: u32 = 0x200;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("CONIN$")
        .ok()?;
    let h = file.as_raw_handle();
    let mut mode = 0u32;
    // SAFETY: `h` belongs to `file`; `mode` is a live local.
    if unsafe { GetConsoleMode(h, &mut mode) } == 0 {
        return None;
    }
    let raw = (mode & !(LINE_INPUT | ECHO_INPUT | PROCESSED_INPUT)) | VT_INPUT;
    // SAFETY: `h` is a console input handle (GetConsoleMode succeeded).
    if unsafe { SetConsoleMode(h, raw) } == 0 {
        return None;
    }
    Some(Keys { file, saved: mode })
}

impl Keys {
    /// Blocks until at least one byte is available.
    pub fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        io::Read::read(&mut self.file, buf)
    }
}

impl Drop for Keys {
    fn drop(&mut self) {
        use std::os::windows::io::AsRawHandle;
        // SAFETY: restores the mode read in `open_keys` on the same handle.
        unsafe {
            SetConsoleMode(self.file.as_raw_handle(), self.saved);
        }
    }
}
