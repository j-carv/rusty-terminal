//! Operating-system queries. The only place with `unsafe` (Win32 FFI, written by hand: no crates).
//! On other systems the same functions return the closest safe answer so the code stays testable.

/// Wall-clock time of day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeOfDay {
    /// 0 to 23.
    pub hour: u8,
    /// 0 to 59.
    pub minute: u8,
    /// 0 to 59.
    pub second: u8,
}

#[cfg(windows)]
mod imp {
    use super::TimeOfDay;
    use std::ffi::c_void;
    use std::ptr::null_mut;

    type Handle = *mut c_void;
    const GENERIC_READ_WRITE: u32 = 0xC000_0000;
    const FILE_SHARE_READ_WRITE: u32 = 3;
    const OPEN_EXISTING: u32 = 3;
    const TOKEN_QUERY: u32 = 0x0008;
    const TOKEN_ELEVATION_CLASS: u32 = 20;
    const STD_OUTPUT_HANDLE: u32 = 0xFFFF_FFF5; // (DWORD)-11
    const ENABLE_VIRTUAL_TERMINAL_PROCESSING: u32 = 0x0004;
    const INVALID_HANDLE_VALUE: Handle = -1isize as Handle;

    #[repr(C)]
    struct Coord {
        x: i16,
        y: i16,
    }

    #[repr(C)]
    struct SmallRect {
        left: i16,
        top: i16,
        right: i16,
        bottom: i16,
    }

    #[repr(C)]
    struct ConsoleScreenBufferInfo {
        size: Coord,
        cursor: Coord,
        attributes: u16,
        window: SmallRect,
        max_window: Coord,
    }

    #[repr(C)]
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

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateFileW(
            name: *const u16,
            access: u32,
            share: u32,
            security: *const c_void,
            disposition: u32,
            flags: u32,
            template: Handle,
        ) -> Handle;
        fn CloseHandle(h: Handle) -> i32;
        fn GetConsoleScreenBufferInfo(h: Handle, info: *mut ConsoleScreenBufferInfo) -> i32;
        fn GetCurrentProcess() -> Handle;
        fn GetLocalTime(t: *mut SystemTime);
        fn GetStdHandle(which: u32) -> Handle;
        fn GetConsoleMode(h: Handle, mode: *mut u32) -> i32;
        fn SetConsoleMode(h: Handle, mode: u32) -> i32;
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn OpenProcessToken(process: Handle, access: u32, token: *mut Handle) -> i32;
        fn GetTokenInformation(
            token: Handle,
            class: u32,
            info: *mut c_void,
            len: u32,
            returned: *mut u32,
        ) -> i32;
    }

    pub fn is_elevated() -> bool {
        let mut token: Handle = null_mut();
        // SAFETY: the pseudo handle from GetCurrentProcess needs no closing; `token` is a valid out pointer.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
            return false;
        }
        let mut elevation = 0u32;
        let mut returned = 0u32;
        // SAFETY: `token` is a live token handle, the buffer is a u32 of the size we pass, and the handle is closed once.
        let ok = unsafe {
            let ok = GetTokenInformation(
                token,
                TOKEN_ELEVATION_CLASS,
                (&mut elevation as *mut u32).cast(),
                std::mem::size_of::<u32>() as u32,
                &mut returned,
            );
            CloseHandle(token);
            ok
        };
        ok != 0 && elevation != 0
    }

    pub fn console_width() -> Option<usize> {
        let name: Vec<u16> = "CONOUT$\0".encode_utf16().collect();
        // SAFETY: `name` is NUL-terminated; the handle is checked, queried through a correctly sized out struct, and closed.
        unsafe {
            let h = CreateFileW(
                name.as_ptr(),
                GENERIC_READ_WRITE,
                FILE_SHARE_READ_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                null_mut(),
            );
            if h == INVALID_HANDLE_VALUE || h.is_null() {
                return None;
            }
            let mut info: ConsoleScreenBufferInfo = std::mem::zeroed();
            let ok = GetConsoleScreenBufferInfo(h, &mut info);
            CloseHandle(h);
            if ok == 0 {
                return None;
            }
            let w = i32::from(info.window.right) - i32::from(info.window.left) + 1;
            usize::try_from(w).ok().filter(|&w| w > 0)
        }
    }

    pub fn local_time() -> Option<TimeOfDay> {
        // SAFETY: GetLocalTime fills the SYSTEMTIME we own; no other state is touched.
        let t = unsafe {
            let mut t: SystemTime = std::mem::zeroed();
            GetLocalTime(&mut t);
            t
        };
        Some(TimeOfDay {
            hour: t.hour as u8,
            minute: t.minute as u8,
            second: t.second as u8,
        })
    }

    /// Turns on ANSI escape processing when stdout is a console (a no-op for pipes and files).
    pub fn enable_ansi() {
        // SAFETY: the standard handle is only borrowed; the mode is read, then written back with one extra flag.
        unsafe {
            let h = GetStdHandle(STD_OUTPUT_HANDLE);
            let mut mode = 0u32;
            if !h.is_null() && h != INVALID_HANDLE_VALUE && GetConsoleMode(h, &mut mode) != 0 {
                SetConsoleMode(h, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING);
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::TimeOfDay;

    pub fn is_elevated() -> bool {
        false
    }

    pub fn console_width() -> Option<usize> {
        None
    }

    /// UTC on non-Windows systems (the std library has no local-time API; the prompt targets Windows).
    pub fn local_time() -> Option<TimeOfDay> {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_secs();
        let day = secs % 86_400;
        Some(TimeOfDay {
            hour: (day / 3600) as u8,
            minute: (day % 3600 / 60) as u8,
            second: (day % 60) as u8,
        })
    }

    pub fn enable_ansi() {}
}

/// True when the process runs elevated (Windows administrator token). Always false elsewhere.
pub fn is_elevated() -> bool {
    imp::is_elevated()
}

/// Width of the console window in columns, queried through `CONOUT$` so it works when stdout is a pipe.
pub fn console_width() -> Option<usize> {
    imp::console_width()
}

/// Local time of day (UTC on non-Windows systems).
pub fn local_time() -> Option<TimeOfDay> {
    imp::local_time()
}

/// Enables ANSI escape processing on a console stdout (Windows only).
pub fn enable_ansi() {
    imp::enable_ansi();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_time_is_a_valid_time_of_day() {
        let t = local_time().unwrap();
        assert!(t.hour < 24 && t.minute < 60 && t.second < 60);
    }

    #[test]
    fn queries_do_not_crash_without_a_console() {
        // Elevation depends on how the tests run; the width is None without a console.
        let _ = is_elevated();
        let _ = console_width();
        enable_ansi();
    }
}
