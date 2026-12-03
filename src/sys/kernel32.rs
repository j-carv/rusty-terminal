//! Raw kernel32 declarations used by the ConPTY layer: types, constants and
//! `extern "system"` functions, exactly as in the Windows SDK headers.

use std::ffi::c_void;

pub type Handle = *mut c_void;
pub type Bool = i32;
/// `HPCON`: pseudo console handle.
pub type Hpcon = *mut c_void;
/// `HRESULT`: negative values are failures.
pub type Hresult = i32;

pub const INVALID_HANDLE_VALUE: Handle = -1isize as Handle;
/// `GlobalAlloc` flag: movable memory, which is what the clipboard wants.
pub const GMEM_MOVEABLE: u32 = 0x0002;

pub const WAIT_OBJECT_0: u32 = 0;
pub const WAIT_TIMEOUT: u32 = 0x102;
pub const WAIT_FAILED: u32 = 0xFFFF_FFFF;
pub const INFINITE: u32 = 0xFFFF_FFFF;

pub const SYNCHRONIZE: u32 = 0x0010_0000;
pub const ERROR_INVALID_PARAMETER: i32 = 87;
pub const CREATE_SUSPENDED: u32 = 0x0000_0004;
pub const CREATE_UNICODE_ENVIRONMENT: u32 = 0x0000_0400;
pub const EXTENDED_STARTUPINFO_PRESENT: u32 = 0x0008_0000;
pub const PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE: usize = 0x0002_0016;
/// `STARTUPINFO.dwFlags`: use the `hStd*` fields (NULL means none; the console fills them in).
pub const STARTF_USESTDHANDLES: u32 = 0x0000_0100;

pub const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;
/// `JobObjectExtendedLimitInformation` information class.
pub const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS: i32 = 9;

/// `FindFirstChangeNotificationW` filters: a file was created, renamed, resized or written.
pub const FILE_NOTIFY_CHANGE_FILE_NAME: u32 = 0x1;
pub const FILE_NOTIFY_CHANGE_SIZE: u32 = 0x8;
pub const FILE_NOTIFY_CHANGE_LAST_WRITE: u32 = 0x10;

pub const ATTACH_PARENT_PROCESS: u32 = 0xFFFF_FFFF;
pub const STD_OUTPUT_HANDLE: u32 = 0xFFFF_FFF5; // (DWORD)-11
pub const STD_ERROR_HANDLE: u32 = 0xFFFF_FFF4; // (DWORD)-12
pub const GENERIC_READ: u32 = 0x8000_0000;
pub const GENERIC_WRITE: u32 = 0x4000_0000;
pub const FILE_SHARE_READ: u32 = 1;
pub const FILE_SHARE_WRITE: u32 = 2;
pub const OPEN_EXISTING: u32 = 3;

/// `COORD`: character cell position/size, passed by value (packed into one 32-bit register).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Coord {
    pub x: i16,
    pub y: i16,
}

#[repr(C)]
pub struct StartupInfoW {
    pub cb: u32,
    pub reserved: *mut u16,
    pub desktop: *mut u16,
    pub title: *mut u16,
    pub x: u32,
    pub y: u32,
    pub x_size: u32,
    pub y_size: u32,
    pub x_count_chars: u32,
    pub y_count_chars: u32,
    pub fill_attribute: u32,
    pub flags: u32,
    pub show_window: u16,
    pub cb_reserved2: u16,
    pub reserved2: *mut u8,
    pub std_input: Handle,
    pub std_output: Handle,
    pub std_error: Handle,
}

#[repr(C)]
pub struct StartupInfoExW {
    pub startup_info: StartupInfoW,
    pub attribute_list: *mut c_void,
}

#[repr(C)]
pub struct ProcessInformation {
    pub process: Handle,
    pub thread: Handle,
    pub process_id: u32,
    pub thread_id: u32,
}

#[repr(C)]
pub struct JobObjectBasicLimitInformation {
    pub per_process_user_time_limit: i64,
    pub per_job_user_time_limit: i64,
    pub limit_flags: u32,
    pub minimum_working_set_size: usize,
    pub maximum_working_set_size: usize,
    pub active_process_limit: u32,
    pub affinity: usize,
    pub priority_class: u32,
    pub scheduling_class: u32,
}

#[repr(C)]
pub struct IoCounters {
    pub counts: [u64; 6],
}

#[repr(C)]
pub struct JobObjectExtendedLimitInformation {
    pub basic: JobObjectBasicLimitInformation,
    pub io_info: IoCounters,
    pub process_memory_limit: usize,
    pub job_memory_limit: usize,
    pub peak_process_memory_used: usize,
    pub peak_job_memory_used: usize,
}

#[link(name = "kernel32")]
extern "system" {
    /// The language of the user's interface (a `LANGID`).
    pub fn GetUserDefaultUILanguage() -> u16;
    pub fn GetLastError() -> u32;
    pub fn GlobalAlloc(flags: u32, bytes: usize) -> Handle;
    pub fn GlobalLock(mem: Handle) -> *mut c_void;
    pub fn GlobalUnlock(mem: Handle) -> Bool;
    pub fn GlobalSize(mem: Handle) -> usize;
    pub fn GlobalFree(mem: Handle) -> Handle;
    pub fn QueryPerformanceCounter(count: *mut i64) -> Bool;
    pub fn QueryPerformanceFrequency(freq: *mut i64) -> Bool;
    pub fn GetProcessTimes(
        process: Handle,
        creation: *mut u64,
        exit: *mut u64,
        kernel: *mut u64,
        user: *mut u64,
    ) -> Bool;
    pub fn GetSystemTimeAsFileTime(time: *mut u64);
    pub fn GetTickCount() -> u32;
    pub fn LoadLibraryW(name: *const u16) -> Handle;
    pub fn FreeLibrary(module: Handle) -> Bool;
    pub fn CloseHandle(object: Handle) -> Bool;
    pub fn CreatePipe(
        read: *mut Handle,
        write: *mut Handle,
        attributes: *const c_void,
        size: u32,
    ) -> Bool;
    pub fn ReadFile(
        file: Handle,
        buffer: *mut c_void,
        to_read: u32,
        read: *mut u32,
        overlapped: *mut c_void,
    ) -> Bool;
    pub fn WriteFile(
        file: Handle,
        buffer: *const c_void,
        to_write: u32,
        written: *mut u32,
        overlapped: *mut c_void,
    ) -> Bool;
    pub fn CreatePseudoConsole(
        size: Coord,
        input: Handle,
        output: Handle,
        flags: u32,
        console: *mut Hpcon,
    ) -> Hresult;
    pub fn ResizePseudoConsole(console: Hpcon, size: Coord) -> Hresult;
    pub fn ClosePseudoConsole(console: Hpcon);
    pub fn InitializeProcThreadAttributeList(
        list: *mut c_void,
        attribute_count: u32,
        flags: u32,
        size: *mut usize,
    ) -> Bool;
    pub fn UpdateProcThreadAttribute(
        list: *mut c_void,
        flags: u32,
        attribute: usize,
        value: *mut c_void,
        size: usize,
        previous: *mut c_void,
        return_size: *mut usize,
    ) -> Bool;
    pub fn DeleteProcThreadAttributeList(list: *mut c_void);
    pub fn CreateProcessW(
        application: *const u16,
        command_line: *mut u16,
        process_attributes: *const c_void,
        thread_attributes: *const c_void,
        inherit_handles: Bool,
        creation_flags: u32,
        environment: *const c_void,
        current_directory: *const u16,
        startup_info: *mut StartupInfoW,
        process_information: *mut ProcessInformation,
    ) -> Bool;
    pub fn ResumeThread(thread: Handle) -> u32;
    pub fn WaitForSingleObject(object: Handle, milliseconds: u32) -> u32;
    pub fn TerminateProcess(process: Handle, exit_code: u32) -> Bool;
    pub fn GetExitCodeProcess(process: Handle, exit_code: *mut u32) -> Bool;
    pub fn OpenProcess(access: u32, inherit: Bool, process_id: u32) -> Handle;
    pub fn GetCurrentProcess() -> Handle;
    pub fn GetProcessHandleCount(process: Handle, count: *mut u32) -> Bool;
    pub fn CreateJobObjectW(attributes: *const c_void, name: *const u16) -> Handle;
    pub fn SetInformationJobObject(
        job: Handle,
        class: i32,
        info: *const c_void,
        length: u32,
    ) -> Bool;
    pub fn AssignProcessToJobObject(job: Handle, process: Handle) -> Bool;
    pub fn GetModuleHandleW(name: *const u16) -> Handle;
    pub fn GetProcAddress(module: Handle, name: *const u8) -> *const c_void;
    pub fn AttachConsole(process_id: u32) -> Bool;
    pub fn FindFirstChangeNotificationW(
        path: *const u16,
        watch_subtree: Bool,
        filter: u32,
    ) -> Handle;
    pub fn FindNextChangeNotification(handle: Handle) -> Bool;
    pub fn FindCloseChangeNotification(handle: Handle) -> Bool;
    pub fn CreateEventW(
        attributes: *const c_void,
        manual_reset: Bool,
        initial_state: Bool,
        name: *const u16,
    ) -> Handle;
    pub fn SetEvent(event: Handle) -> Bool;
    pub fn WaitForMultipleObjects(
        count: u32,
        handles: *const Handle,
        wait_all: Bool,
        milliseconds: u32,
    ) -> u32;
    pub fn GetStdHandle(which: u32) -> Handle;
    pub fn SetStdHandle(which: u32, handle: Handle) -> Bool;
    pub fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: *const c_void,
        disposition: u32,
        flags: u32,
        template: Handle,
    ) -> Handle;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::{align_of, offset_of, size_of};

    #[test]
    fn struct_layouts_match_win64_abi() {
        assert_eq!(size_of::<Coord>(), 4);
        assert_eq!(size_of::<StartupInfoW>(), 104);
        assert_eq!(offset_of!(StartupInfoW, flags), 60);
        assert_eq!(offset_of!(StartupInfoW, std_input), 80);
        assert_eq!(size_of::<StartupInfoExW>(), 112);
        assert_eq!(offset_of!(StartupInfoExW, attribute_list), 104);
        assert_eq!(size_of::<ProcessInformation>(), 24);
        assert_eq!(size_of::<JobObjectBasicLimitInformation>(), 64);
        assert_eq!(size_of::<IoCounters>(), 48);
        assert_eq!(size_of::<JobObjectExtendedLimitInformation>(), 144);
        assert_eq!(align_of::<JobObjectExtendedLimitInformation>(), 8);
        assert_eq!(offset_of!(JobObjectBasicLimitInformation, limit_flags), 16);
    }
}
