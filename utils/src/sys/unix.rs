//! Unix back end: the few libc calls `std` has no wrapper for.

use std::ffi::{c_char, c_int, c_long, CString};
use std::io;

#[repr(C)]
struct Tm {
    tm_sec: c_int,
    tm_min: c_int,
    tm_hour: c_int,
    tm_mday: c_int,
    tm_mon: c_int,
    tm_year: c_int,
    tm_wday: c_int,
    tm_yday: c_int,
    tm_isdst: c_int,
    tm_gmtoff: c_long,
    tm_zone: *const c_char,
}

extern "C" {
    fn signal(signum: c_int, handler: usize) -> usize;
    fn localtime_r(t: *const i64, out: *mut Tm) -> *mut Tm;
    fn statvfs(path: *const c_char, buf: *mut u64) -> c_int;
}
#[cfg(target_os = "linux")]
extern "C" {
    fn ioctl(fd: c_int, request: std::ffi::c_ulong, ...) -> c_int;
}

/// One-time process setup: die quietly on a closed pipe, like the GNU tools do.
pub fn init() {
    const SIGPIPE: c_int = 13;
    const SIG_DFL: usize = 0;
    // SAFETY: restoring the default disposition of SIGPIPE; no handler code is installed.
    unsafe {
        signal(SIGPIPE, SIG_DFL);
    }
}

/// Makes a console understand ANSI escapes; returns whether it does. Always true on Unix.
pub fn enable_vt() -> bool {
    true
}

/// Puts the console mode back after `enable_vt` (no-op on Unix).
pub fn restore_console() {}

/// Width in columns of the terminal attached to stdout, if there is one.
pub fn term_width() -> Option<usize> {
    term_size().map(|s| s.0)
}

/// Offset of local time from UTC, in seconds, at the given instant.
pub fn local_offset(utc_secs: i64) -> i64 {
    let mut tm = Tm {
        tm_sec: 0,
        tm_min: 0,
        tm_hour: 0,
        tm_mday: 0,
        tm_mon: 0,
        tm_year: 0,
        tm_wday: 0,
        tm_yday: 0,
        tm_isdst: 0,
        tm_gmtoff: 0,
        tm_zone: std::ptr::null(),
    };
    // SAFETY: both pointers refer to live locals; localtime_r only writes into `tm`.
    let r = unsafe { localtime_r(&utc_secs, &mut tm) };
    if r.is_null() {
        0
    } else {
        tm.tm_gmtoff as i64
    }
}

/// `(total, free, available)` bytes of the file system holding `path`.
pub fn disk_space(path: &str) -> io::Result<(u64, u64, u64)> {
    let c = CString::new(path).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
    let mut buf = [0u64; 32];
    // SAFETY: `c` is NUL terminated and `buf` is larger than any struct statvfs on 64-bit
    // Linux/BSD; the first fields are f_bsize, f_frsize, f_blocks, f_bfree, f_bavail (u64).
    let rc = unsafe { statvfs(c.as_ptr(), buf.as_mut_ptr()) };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    let frsize = if buf[1] != 0 { buf[1] } else { buf[0] };
    Ok((buf[2] * frsize, buf[3] * frsize, buf[4] * frsize))
}

/// Size `(columns, rows)` of the terminal attached to stdout, if there is one.
pub fn term_size() -> Option<(usize, usize)> {
    #[cfg(target_os = "linux")]
    {
        let mut ws = [0u16; 4]; // struct winsize: rows, cols, xpixel, ypixel
                                // SAFETY: TIOCGWINSZ (0x5413) writes a 8-byte struct winsize into the buffer we own.
        let rc = unsafe { ioctl(1, 0x5413, ws.as_mut_ptr()) };
        if rc == 0 && ws[1] > 0 && ws[0] > 0 {
            return Some((ws[1] as usize, ws[0] as usize));
        }
    }
    None
}

extern "C" {
    fn tcgetattr(fd: c_int, t: *mut u32) -> c_int;
    fn tcsetattr(fd: c_int, action: c_int, t: *const u32) -> c_int;
    fn cfmakeraw(t: *mut u32);
}

/// The controlling terminal in raw mode (keys without echo or line editing); the original mode
/// comes back when it is dropped.
pub struct Keys {
    file: std::fs::File,
    saved: [u32; 32],
}

/// Opens `/dev/tty` for reading keys.
pub fn open_keys() -> Option<Keys> {
    use std::os::unix::io::AsRawFd;
    let file = std::fs::File::open("/dev/tty").ok()?;
    let fd = file.as_raw_fd();
    let mut saved = [0u32; 32]; // larger than any struct termios, 4-byte aligned
                                // SAFETY: `saved` is writable memory bigger than struct termios; fd belongs to `file`.
    if unsafe { tcgetattr(fd, saved.as_mut_ptr()) } != 0 {
        return None;
    }
    let mut raw = saved;
    // SAFETY: `raw` holds a termios filled by tcgetattr; cfmakeraw edits it in place.
    unsafe {
        cfmakeraw(raw.as_mut_ptr());
        if tcsetattr(fd, 0, raw.as_ptr()) != 0 {
            return None;
        }
    }
    Some(Keys { file, saved })
}

impl Keys {
    /// Blocks until at least one byte is available.
    pub fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        io::Read::read(&mut self.file, buf)
    }
}

impl Drop for Keys {
    fn drop(&mut self) {
        use std::os::unix::io::AsRawFd;
        // SAFETY: restores the attributes read by tcgetattr on the same descriptor.
        unsafe {
            tcsetattr(self.file.as_raw_fd(), 0, self.saved.as_ptr());
        }
    }
}
