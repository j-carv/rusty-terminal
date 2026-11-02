//! Hand-written Win32 bindings (`extern "system"`, `#[repr(C)]`).
//! Only what the terminal actually calls is declared here.

pub mod alloc;
pub mod console;
pub mod diag;
pub mod dwmapi;
pub mod gdi32;
pub mod imm32;
pub mod kernel32;
pub mod msimg32;
pub mod shell32;
pub mod user32;

use kernel32::{GetCurrentProcess, Handle};
use std::io;
use std::mem::size_of;

/// Mirror of `PROCESS_MEMORY_COUNTERS` (psapi.h).
#[repr(C)]
struct ProcessMemoryCounters {
    cb: u32,
    page_fault_count: u32,
    peak_working_set_size: usize,
    working_set_size: usize,
    quota_peak_paged_pool_usage: usize,
    quota_paged_pool_usage: usize,
    quota_peak_non_paged_pool_usage: usize,
    quota_non_paged_pool_usage: usize,
    pagefile_usage: usize,
    peak_pagefile_usage: usize,
}

#[link(name = "kernel32")]
extern "system" {
    fn K32GetProcessMemoryInfo(
        process: Handle,
        counters: *mut ProcessMemoryCounters,
        cb: u32,
    ) -> i32;
}

/// Memory usage of the current process, in bytes.
#[derive(Debug, Clone, Copy)]
pub struct MemoryUsage {
    /// `WorkingSetSize`: resident pages, including shared DLL pages.
    pub working_set: usize,
    /// `PeakWorkingSetSize`: the largest working set so far.
    pub peak_working_set: usize,
    /// `PagefileUsage`: committed private bytes (what Task Manager calls commit size).
    pub private: usize,
}

/// Queries the memory counters of the current process.
pub fn memory_usage() -> Option<MemoryUsage> {
    let mut c = ProcessMemoryCounters {
        cb: size_of::<ProcessMemoryCounters>() as u32,
        page_fault_count: 0,
        peak_working_set_size: 0,
        working_set_size: 0,
        quota_peak_paged_pool_usage: 0,
        quota_paged_pool_usage: 0,
        quota_peak_non_paged_pool_usage: 0,
        quota_non_paged_pool_usage: 0,
        pagefile_usage: 0,
        peak_pagefile_usage: 0,
    };
    // SAFETY: GetCurrentProcess returns a pseudo-handle that is always valid and
    // needs no closing. `c` is a live, correctly laid out PROCESS_MEMORY_COUNTERS
    // whose `cb` field holds its size, as K32GetProcessMemoryInfo requires.
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
    (ok != 0).then_some(MemoryUsage {
        working_set: c.working_set_size,
        peak_working_set: c.peak_working_set_size,
        private: c.pagefile_usage,
    })
}

/// Owns a kernel handle and closes it on drop. Null and `INVALID_HANDLE_VALUE` are never closed.
pub struct OwnedHandle(Handle);

// SAFETY: a kernel handle is just an index into the process handle table; the kernel
// objects used here (pipes, processes, jobs) may be used from any thread.
unsafe impl Send for OwnedHandle {}
// SAFETY: see above; all operations on the handle are thread-safe kernel calls.
unsafe impl Sync for OwnedHandle {}

impl OwnedHandle {
    /// Takes ownership of `handle`.
    ///
    /// # Safety
    /// `handle` must be a valid handle that nothing else will close.
    pub unsafe fn from_raw(handle: Handle) -> Self {
        OwnedHandle(handle)
    }

    pub fn as_raw(&self) -> Handle {
        self.0
    }

    /// Gives up ownership without closing (used to deliberately leak a handle another
    /// thread may still be using).
    pub fn into_raw(self) -> Handle {
        let h = self.0;
        std::mem::forget(self);
        h
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != kernel32::INVALID_HANDLE_VALUE {
            // SAFETY: we own the handle (from_raw contract) and close it exactly once.
            unsafe { kernel32::CloseHandle(self.0) };
        }
    }
}

/// The calling thread's last Win32 error as an `io::Error`.
pub fn last_error() -> io::Error {
    // SAFETY: GetLastError has no preconditions.
    io::Error::from_raw_os_error(unsafe { kernel32::GetLastError() } as i32)
}

/// UTF-16, NUL-terminated copy of `s` for the `W` APIs.
pub fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// True when running under Wine (detected through the `wine_get_version` export of ntdll).
/// Only tests use this to tolerate known Wine gaps; production code never branches on it.
pub fn is_wine() -> bool {
    let ntdll = to_wide("ntdll.dll");
    // SAFETY: `ntdll` is a NUL-terminated UTF-16 string; ntdll is always loaded.
    let module = unsafe { kernel32::GetModuleHandleW(ntdll.as_ptr()) };
    if module.is_null() {
        return false;
    }
    // SAFETY: `module` is a valid module handle and the name is NUL-terminated ASCII.
    !unsafe { kernel32::GetProcAddress(module, c"wine_get_version".as_ptr().cast()) }.is_null()
}

/// Number of kernel handles open in the current process (leak checks).
pub fn process_handle_count() -> Option<u32> {
    let mut count = 0u32;
    // SAFETY: the pseudo-handle from GetCurrentProcess is always valid; `count` is a live u32.
    let ok = unsafe { kernel32::GetProcessHandleCount(GetCurrentProcess(), &mut count) };
    (ok != 0).then_some(count)
}

/// Waits up to `timeout_ms` for process `pid` to exit. A pid that no longer exists counts as
/// exited. Used by tests to check that a child died with its terminal.
pub fn wait_for_pid_exit(pid: u32, timeout_ms: u32) -> io::Result<bool> {
    // SAFETY: plain call; the result is checked before use.
    let raw = unsafe { kernel32::OpenProcess(kernel32::SYNCHRONIZE, 0, pid) };
    if raw.is_null() {
        let err = last_error();
        return if err.raw_os_error() == Some(kernel32::ERROR_INVALID_PARAMETER) {
            Ok(true)
        } else {
            Err(err)
        };
    }
    // SAFETY: OpenProcess returned a fresh handle that only we own.
    let process = unsafe { OwnedHandle::from_raw(raw) };
    // SAFETY: `process` is a valid handle with SYNCHRONIZE access.
    let r = unsafe { kernel32::WaitForSingleObject(process.as_raw(), timeout_ms) };
    Ok(r == kernel32::WAIT_OBJECT_0)
}

/// Attaches to the parent's console so stdout/stderr work from a GUI-subsystem exe started in
/// a terminal. Handles that were already redirected (pipe/file) are kept as they are.
pub fn attach_parent_console() {
    // SAFETY: no preconditions; failure (no parent console) is fine and ignored.
    unsafe { kernel32::AttachConsole(kernel32::ATTACH_PARENT_PROCESS) };
    for which in [kernel32::STD_OUTPUT_HANDLE, kernel32::STD_ERROR_HANDLE] {
        // SAFETY: GetStdHandle has no preconditions.
        let h = unsafe { kernel32::GetStdHandle(which) };
        if h.is_null() || h == kernel32::INVALID_HANDLE_VALUE {
            reopen_console_output(which);
        }
    }
}

/// Points the std handle `which` at the console screen buffer (`CONOUT$`).
fn reopen_console_output(which: u32) {
    let name = to_wide("CONOUT$");
    // SAFETY: `name` is NUL-terminated UTF-16; other arguments are plain values.
    let h = unsafe {
        kernel32::CreateFileW(
            name.as_ptr(),
            kernel32::GENERIC_READ | kernel32::GENERIC_WRITE,
            kernel32::FILE_SHARE_READ | kernel32::FILE_SHARE_WRITE,
            std::ptr::null(),
            kernel32::OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        )
    };
    if h != kernel32::INVALID_HANDLE_VALUE {
        // SAFETY: `h` is a valid handle; it is intentionally kept open for the process lifetime.
        unsafe { kernel32::SetStdHandle(which, h) };
    }
}
