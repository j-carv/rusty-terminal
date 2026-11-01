//! Hand-written Win32 bindings (`extern "system"`, `#[repr(C)]`).
//! Only what the terminal actually calls is declared here.

use std::ffi::c_void;
use std::mem::size_of;

type Handle = *mut c_void;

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
    fn GetCurrentProcess() -> Handle;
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
        private: c.pagefile_usage,
    })
}
