//! Console bindings for the settings TUI (`rusty-config`): opens `CONIN$`/`CONOUT$` (so it works
//! even when stdin or stdout are redirected, and inside a pseudo console), switches the console
//! into raw VT mode, reads input *records* (keys, mouse, resize) and writes UTF-8 output.
//!
//! Input records are used instead of VT bytes because they are what every console host
//! delivers reliably (conhost, Windows Terminal, ConPTY, Wine).

use super::kernel32::{
    CloseHandle, CreateFileW, GetLastError, Handle, WaitForSingleObject, WriteFile,
    FILE_SHARE_READ, FILE_SHARE_WRITE, GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE,
    OPEN_EXISTING, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use super::{last_error, to_wide};
use std::ffi::c_void;
use std::io;
use std::sync::Mutex;

const ENABLE_PROCESSED_INPUT: u32 = 0x0001;
const ENABLE_WINDOW_INPUT: u32 = 0x0008;
const ENABLE_MOUSE_INPUT: u32 = 0x0010;
const ENABLE_EXTENDED_FLAGS: u32 = 0x0080;
const ENABLE_VIRTUAL_TERMINAL_PROCESSING: u32 = 0x0004;
const CP_UTF8: u32 = 65001;

const KEY_EVENT: u16 = 0x0001;
const MOUSE_EVENT: u16 = 0x0002;
const WINDOW_BUFFER_SIZE_EVENT: u16 = 0x0004;
const FOCUS_EVENT: u16 = 0x0010;

/// `INPUT_RECORD`: a 2-byte type, 2 bytes of padding and a 16-byte union, kept as four words.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct InputRecord {
    event_type: u16,
    _padding: u16,
    data: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SmallRect {
    left: i16,
    top: i16,
    right: i16,
    bottom: i16,
}

/// `CONSOLE_SCREEN_BUFFER_INFO`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ScreenBufferInfo {
    size: [i16; 2],
    cursor: [i16; 2],
    attributes: u16,
    window: SmallRect,
    maximum_window_size: [i16; 2],
}

type CtrlHandler = unsafe extern "system" fn(u32) -> i32;

#[link(name = "kernel32")]
extern "system" {
    fn GetConsoleMode(console: Handle, mode: *mut u32) -> i32;
    fn SetConsoleMode(console: Handle, mode: u32) -> i32;
    fn ReadConsoleInputW(
        console: Handle,
        buffer: *mut InputRecord,
        length: u32,
        read: *mut u32,
    ) -> i32;
    fn GetConsoleScreenBufferInfo(console: Handle, info: *mut ScreenBufferInfo) -> i32;
    fn GetConsoleOutputCP() -> u32;
    fn SetConsoleOutputCP(code_page: u32) -> i32;
    fn SetConsoleCtrlHandler(handler: Option<CtrlHandler>, add: i32) -> i32;
}

/// One console input record, decoded into plain fields. The mapping to keys lives in the
/// application, where it can be tested on any host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsoleEvent {
    /// `KEY_EVENT_RECORD`.
    Key {
        down: bool,
        repeat: u16,
        vk: u16,
        ch: u16,
        state: u32,
    },
    /// `MOUSE_EVENT_RECORD`: position in cells, button bits, control-key state, event flags.
    Mouse {
        x: i16,
        y: i16,
        buttons: u32,
        state: u32,
        flags: u32,
    },
    /// The window changed size; ask [`Console::size`].
    Resize,
    /// Focus gained or lost.
    Focus(bool),
}

fn decode(record: &InputRecord) -> Option<ConsoleEvent> {
    let [a, b, c, d] = record.data;
    match record.event_type {
        KEY_EVENT => Some(ConsoleEvent::Key {
            down: a != 0,
            repeat: (b & 0xFFFF) as u16,
            vk: (b >> 16) as u16,
            ch: (c >> 16) as u16,
            state: d,
        }),
        MOUSE_EVENT => Some(ConsoleEvent::Mouse {
            x: (a & 0xFFFF) as u16 as i16,
            y: (a >> 16) as u16 as i16,
            buttons: b,
            state: c,
            flags: d,
        }),
        WINDOW_BUFFER_SIZE_EVENT => Some(ConsoleEvent::Resize),
        FOCUS_EVENT => Some(ConsoleEvent::Focus(a != 0)),
        _ => None,
    }
}

/// What must be put back when the process leaves raw mode, kept globally so a panic hook and the
/// Ctrl+Break handler can do it too.
#[derive(Clone, Copy)]
struct Saved {
    input: usize,
    output: usize,
    input_mode: u32,
    output_mode: u32,
    code_page: u32,
    leave: &'static [u8],
}

static SAVED: Mutex<Option<Saved>> = Mutex::new(None);

fn put_back(saved: &Saved, write_leave: bool) {
    if write_leave {
        let _ = write_all(saved.output as Handle, saved.leave);
    }
    // SAFETY: the handles were valid when saved and stay open until the process exits; the
    // calls only read the handle values and plain integers.
    unsafe {
        SetConsoleMode(saved.input as Handle, saved.input_mode);
        SetConsoleMode(saved.output as Handle, saved.output_mode);
        SetConsoleOutputCP(saved.code_page);
    }
}

/// Restores the console from any thread (panic hook). Writes the `leave` bytes first. Does
/// nothing when the console is not in raw mode.
pub fn emergency_restore() {
    let saved = match SAVED.try_lock() {
        Ok(mut guard) => guard.take(),
        Err(_) => None,
    };
    if let Some(saved) = saved {
        put_back(&saved, true);
    }
}

unsafe extern "system" fn on_ctrl_event(_event: u32) -> i32 {
    emergency_restore();
    0
}

fn write_all(handle: Handle, mut bytes: &[u8]) -> io::Result<()> {
    while !bytes.is_empty() {
        let chunk = bytes.len().min(1 << 16);
        let mut written = 0u32;
        // SAFETY: `bytes` is valid for `chunk` bytes and `written` is a live u32; the handle is
        // an open console output handle (or a stale one, in which case the call just fails).
        let ok = unsafe {
            WriteFile(
                handle,
                bytes.as_ptr().cast::<c_void>(),
                chunk as u32,
                &mut written,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(last_error());
        }
        bytes = &bytes[written as usize..];
    }
    Ok(())
}

fn open_device(name: &str) -> io::Result<Handle> {
    let wide = to_wide(name);
    // SAFETY: `wide` is a NUL-terminated UTF-16 string; the other arguments are plain values.
    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        Err(last_error())
    } else {
        Ok(handle)
    }
}

fn get_mode(handle: Handle) -> io::Result<u32> {
    let mut mode = 0u32;
    // SAFETY: `mode` is a live u32 and `handle` is an open console handle.
    if unsafe { GetConsoleMode(handle, &mut mode) } == 0 {
        return Err(last_error());
    }
    Ok(mode)
}

fn set_mode(handle: Handle, mode: u32) -> io::Result<()> {
    // SAFETY: plain integer arguments and an open console handle.
    if unsafe { SetConsoleMode(handle, mode) } == 0 {
        return Err(last_error());
    }
    Ok(())
}

/// The process console, opened through `CONIN$` and `CONOUT$`, in raw VT mode until dropped.
pub struct Console {
    input: Handle,
    output: Handle,
    saved: Saved,
}

// SAFETY: the handles are kernel handles usable from any thread; the type is only moved, never
// shared, and the application drives it from one thread.
unsafe impl Send for Console {}

impl Console {
    /// Opens the console and enters raw mode: no line editing or echo, no Ctrl+C processing
    /// (Ctrl+C arrives as a key), mouse and window-size records on, VT output on, UTF-8 output.
    /// `leave` is written to the console when the mode is put back (also after a panic).
    pub fn enter(leave: &'static [u8]) -> io::Result<Console> {
        let input = open_device("CONIN$")?;
        let output = open_device("CONOUT$")?;
        let console = Console::raw(input, output, leave);
        if console.is_err() {
            // SAFETY: both handles were just opened here and are not used again.
            unsafe {
                CloseHandle(input);
                CloseHandle(output);
            }
        }
        console
    }

    fn raw(input: Handle, output: Handle, leave: &'static [u8]) -> io::Result<Console> {
        let input_mode = get_mode(input)?;
        let output_mode = get_mode(output)?;
        // SAFETY: no arguments.
        let code_page = unsafe { GetConsoleOutputCP() };
        let saved = Saved {
            input: input as usize,
            output: output as usize,
            input_mode,
            output_mode,
            code_page,
            leave,
        };
        let raw_input = (ENABLE_WINDOW_INPUT | ENABLE_MOUSE_INPUT | ENABLE_EXTENDED_FLAGS)
            & !ENABLE_PROCESSED_INPUT;
        set_mode(input, raw_input)?;
        if let Err(e) = set_mode(output, output_mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING) {
            let _ = set_mode(input, input_mode);
            return Err(e);
        }
        // SAFETY: plain integer argument; the handler is a function with the right signature
        // that lives for the whole process.
        unsafe {
            SetConsoleOutputCP(CP_UTF8);
            SetConsoleCtrlHandler(Some(on_ctrl_event), 1);
        }
        if let Ok(mut guard) = SAVED.lock() {
            *guard = Some(saved);
        }
        Ok(Console {
            input,
            output,
            saved,
        })
    }

    /// Visible size of the console window, in cells.
    pub fn size(&self) -> io::Result<(u16, u16)> {
        let mut info = ScreenBufferInfo::default();
        // SAFETY: `info` is a live, correctly laid out CONSOLE_SCREEN_BUFFER_INFO.
        if unsafe { GetConsoleScreenBufferInfo(self.output, &mut info) } == 0 {
            return Err(last_error());
        }
        let w = i32::from(info.window.right) - i32::from(info.window.left) + 1;
        let h = i32::from(info.window.bottom) - i32::from(info.window.top) + 1;
        Ok((w.max(1) as u16, h.max(1) as u16))
    }

    /// Writes UTF-8 (VT sequences included) to the console.
    pub fn write(&self, bytes: &[u8]) -> io::Result<()> {
        write_all(self.output, bytes)
    }

    /// Waits until input is available. `None` waits forever. Returns false on timeout.
    pub fn wait(&self, timeout_ms: Option<u32>) -> io::Result<bool> {
        // SAFETY: `self.input` is an open handle owned by this value.
        let r = unsafe { WaitForSingleObject(self.input, timeout_ms.unwrap_or(0xFFFF_FFFF)) };
        match r {
            WAIT_OBJECT_0 => Ok(true),
            WAIT_TIMEOUT => Ok(false),
            _ => Err(io::Error::from_raw_os_error(
                // SAFETY: no arguments.
                unsafe { GetLastError() } as i32,
            )),
        }
    }

    /// Reads the pending input records (blocks until there is at least one) into `out`.
    pub fn read(&self, out: &mut Vec<ConsoleEvent>) -> io::Result<()> {
        let mut records = [InputRecord::default(); 64];
        let mut count = 0u32;
        // SAFETY: `records` has room for 64 records and `count` is a live u32.
        let ok = unsafe {
            ReadConsoleInputW(
                self.input,
                records.as_mut_ptr(),
                records.len() as u32,
                &mut count,
            )
        };
        if ok == 0 {
            return Err(last_error());
        }
        out.extend(records[..count as usize].iter().filter_map(decode));
        Ok(())
    }
}

impl Drop for Console {
    fn drop(&mut self) {
        let owned = SAVED.lock().ok().and_then(|mut g| g.take());
        // After an emergency restore the globals are already empty: do not write twice.
        if owned.is_some() {
            put_back(&self.saved, true);
        }
        // SAFETY: both handles were opened by `enter` and are closed exactly once, here.
        unsafe {
            SetConsoleCtrlHandler(Some(on_ctrl_event), 0);
            CloseHandle(self.input);
            CloseHandle(self.output);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::{offset_of, size_of};

    #[test]
    fn record_layouts_match_the_abi() {
        assert_eq!(size_of::<InputRecord>(), 20);
        assert_eq!(offset_of!(InputRecord, data), 4);
        assert_eq!(size_of::<ScreenBufferInfo>(), 22);
        assert_eq!(offset_of!(ScreenBufferInfo, window), 10);
    }

    #[test]
    fn records_decode_into_plain_events() {
        let key = InputRecord {
            event_type: KEY_EVENT,
            _padding: 0,
            data: [1, 1 | (0x41 << 16), 0x1E | (0x61 << 16), 0x10],
        };
        assert_eq!(
            decode(&key),
            Some(ConsoleEvent::Key {
                down: true,
                repeat: 1,
                vk: 0x41,
                ch: 0x61,
                state: 0x10
            })
        );
        let mouse = InputRecord {
            event_type: MOUSE_EVENT,
            _padding: 0,
            data: [5 | (7 << 16), 1, 8, 4],
        };
        assert_eq!(
            decode(&mouse),
            Some(ConsoleEvent::Mouse {
                x: 5,
                y: 7,
                buttons: 1,
                state: 8,
                flags: 4
            })
        );
        let resize = InputRecord {
            event_type: WINDOW_BUFFER_SIZE_EVENT,
            ..InputRecord::default()
        };
        assert_eq!(decode(&resize), Some(ConsoleEvent::Resize));
        let menu = InputRecord {
            event_type: 8,
            ..InputRecord::default()
        };
        assert_eq!(decode(&menu), None);
    }
}
