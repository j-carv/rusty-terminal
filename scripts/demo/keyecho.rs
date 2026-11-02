// Demo/test helper (not part of rterm): a console program that shows, byte by byte, what the
// terminal sends it when keys are pressed.
//
// It opens CONIN$ / CONOUT$ itself (under Wine 9 a pseudo-console child inherits the parent's
// std handles, see BLOCKED.md), switches the input to raw VT mode (ENABLE_VIRTUAL_TERMINAL_INPUT:
// no line editing, no echo, no processed input) and the output to VT processing, and for every
// byte read prints one line such as `1B  ESC` or `5B  '['` and appends `1B` to the report file.
//
// Control characters keyecho itself acts on (it also shows them on screen):
//   0x1D (Ctrl+])   "sync": writes a `SYNC` line to the report, so a test knows everything typed
//                   before it has been read. (Not shown as a byte.)
//   0x1C (Ctrl+\)   toggles application cursor keys (DECCKM, ESC [ ? 1 h / l)
//   0x1E (Ctrl+^)   toggles application keypad mode (DECKPAM / DECKPNM, ESC = / ESC >)
//   0x1F (Ctrl+_)   toggles the kitty keyboard protocol, flags 1 (disambiguate): ESC [ > 1 u / ESC [ < u
// `q` typed three times in a row ends the program; so does the timeout.
// With RTERM_KEYECHO_WIN32=1 it also writes ESC [ ? 9001 h before it is READY, so the terminal
// reports keys as key events (win32-input-mode). The console host of Wine does not understand
// that input, so the run reads nothing useful here: the check is the bytes the terminal
// wrote (RTERM_INPUT_LOG), see check-keys.sh.
//
// Usage: keyecho.exe <report-file> [timeout_s]    (built by the demo scripts with rustc)
//   Report file: one hex byte per line (`1B`), appended and flushed as the bytes arrive.
//   With RTERM_KEYECHO_EVENTS=<hex mode> (e.g. 0 or 200) it sets that input mode and reads
//   console input *records* instead; only key-down records are reported, as
//   `vk=41 ch=61 ctl=00` (virtual key, character, control-key state; hex).
//
// Wine 9 notes (BLOCKED.md): a Ctrl+C (0x03) written to the pseudo console ends this program (and
// so the rterm window) even with processed input off, so a test must press it last.
// Its console host decodes the VT input of the pseudo console into
// key records, and with ENABLE_VIRTUAL_TERMINAL_INPUT it hands ReadFile only the characters of
// those records. ESC itself (and every key without a character: arrows, F-keys, ...) is lost in
// byte mode; the record mode is what shows those keys under Wine.
use std::ffi::c_void;
use std::fs::OpenOptions;
use std::io::Write;
use std::ptr::null_mut;
use std::time::{Duration, Instant};

#[link(name = "kernel32")]
extern "system" {
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: *const c_void,
        disposition: u32,
        flags: u32,
        template: *mut c_void,
    ) -> *mut c_void;
    fn GetConsoleMode(h: *mut c_void, mode: *mut u32) -> i32;
    fn SetConsoleMode(h: *mut c_void, mode: u32) -> i32;
    fn SetConsoleCP(cp: u32) -> i32;
    fn SetConsoleOutputCP(cp: u32) -> i32;
    fn ReadFile(h: *mut c_void, b: *mut u8, n: u32, r: *mut u32, o: *mut c_void) -> i32;
    fn WriteFile(h: *mut c_void, b: *const u8, n: u32, w: *mut u32, o: *mut c_void) -> i32;
    fn ReadConsoleInputW(h: *mut c_void, rec: *mut InputRecord, n: u32, read: *mut u32) -> i32;
    fn WaitForSingleObject(h: *mut c_void, ms: u32) -> u32;
    fn GetLastError() -> u32;
}

/// INPUT_RECORD holding a KEY_EVENT_RECORD (20 bytes).
#[repr(C)]
#[derive(Clone, Copy)]
struct InputRecord {
    event_type: u16,
    _pad: u16,
    key_down: i32,
    repeat: u16,
    vk: u16,
    scan: u16,
    ch: u16,
    control: u32,
}

const GENERIC_READ_WRITE: u32 = 0xC000_0000;
const SHARE_READ_WRITE: u32 = 3;
const OPEN_EXISTING: u32 = 3;
const ENABLE_PROCESSED_OUTPUT: u32 = 0x1;
const ENABLE_VIRTUAL_TERMINAL_PROCESSING: u32 = 0x4;
const ENABLE_VIRTUAL_TERMINAL_INPUT: u32 = 0x200;
const WAIT_TIMEOUT: u32 = 258;
const KEY_EVENT: u16 = 1;

fn open(name: &str) -> *mut c_void {
    let wide: Vec<u16> = format!("{name}\0").encode_utf16().collect();
    // SAFETY: NUL-terminated UTF-16 name, no security attributes or template.
    unsafe {
        CreateFileW(
            wide.as_ptr(),
            GENERIC_READ_WRITE,
            SHARE_READ_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            null_mut(),
        )
    }
}

fn console_write(out: *mut c_void, bytes: &[u8]) {
    let mut written = 0u32;
    // SAFETY: `bytes` is a live buffer of the length given; `written` is a live u32.
    unsafe { WriteFile(out, bytes.as_ptr(), bytes.len() as u32, &mut written, null_mut()) };
}

fn name_of(b: u8) -> String {
    match b {
        0x1B => "ESC".into(),
        0x7F => "DEL".into(),
        0x00..=0x1F => format!("^{}", (b + 64) as char),
        0x20..=0x7E => format!("'{}'", b as char),
        _ => "high".into(),
    }
}

/// Readable name of a virtual key, for the screen only.
fn vk_name(vk: u16) -> String {
    match vk {
        0x08 => "Backspace".into(),
        0x09 => "Tab".into(),
        0x0D => "Enter".into(),
        0x10 => "Shift".into(),
        0x11 => "Ctrl".into(),
        0x12 => "Alt".into(),
        0x1B => "Esc".into(),
        0x20 => "Space".into(),
        0x21 => "PageUp".into(),
        0x22 => "PageDown".into(),
        0x23 => "End".into(),
        0x24 => "Home".into(),
        0x25 => "Left".into(),
        0x26 => "Up".into(),
        0x27 => "Right".into(),
        0x28 => "Down".into(),
        0x2D => "Insert".into(),
        0x2E => "Delete".into(),
        0x30..=0x39 | 0x41..=0x5A => format!("{}", vk as u8 as char),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        _ => "?".into(),
    }
}

/// Modifier names of a console control-key state, for the screen only.
fn ctl_names(ctl: u32) -> String {
    let mut out = String::new();
    for (bit, name) in [(0x0C, " Ctrl"), (0x03, " Alt"), (0x10, " Shift")] {
        if ctl & bit != 0 {
            out.push_str(name);
        }
    }
    out
}

/// What keyecho does itself for its control characters.
struct Toggles {
    decckm: bool,
    keypad: bool,
    kitty: bool,
}

impl Toggles {
    /// Reacts to a character; true when it is the sync character.
    fn react(&mut self, c: u32, output: *mut c_void) -> bool {
        match c {
            0x1D => return true,
            0x1C => {
                self.decckm = !self.decckm;
                console_write(output, if self.decckm { b"\x1b[?1h" } else { b"\x1b[?1l" });
            }
            0x1E => {
                self.keypad = !self.keypad;
                console_write(output, if self.keypad { b"\x1b=" } else { b"\x1b>" });
            }
            0x1F => {
                self.kitty = !self.kitty;
                console_write(output, if self.kitty { b"\x1b[>1u" } else { b"\x1b[<u" });
            }
            _ => {}
        }
        false
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let report_path = args.get(1).expect("usage: keyecho <report-file> [timeout_s]");
    let timeout = Duration::from_secs(args.get(2).and_then(|s| s.parse().ok()).unwrap_or(60));
    // RTERM_KEYECHO_EVENTS=<hex console input mode>: read INPUT_RECORDs instead of bytes.
    let events_mode = std::env::var("RTERM_KEYECHO_EVENTS")
        .ok()
        .map(|v| u32::from_str_radix(v.trim_start_matches("0x"), 16).unwrap_or(0));
    let events = events_mode.is_some();
    let mut report = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(report_path)
        .expect("open the report file");
    // One write call per line, so a reader never sees half a line.
    let mut line = |text: String| {
        let _ = report.write_all(format!("{text}\n").as_bytes());
    };

    let input = open("CONIN$");
    let output = open("CONOUT$");
    let mut mode = 0u32;
    // SAFETY: handles from CreateFileW above; `mode` is a live u32.
    let (in_ok, out_ok) = unsafe {
        SetConsoleCP(65001);
        SetConsoleOutputCP(65001);
        let in_ok = SetConsoleMode(input, events_mode.unwrap_or(ENABLE_VIRTUAL_TERMINAL_INPUT));
        let out_ok = SetConsoleMode(
            output,
            ENABLE_PROCESSED_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING,
        );
        GetConsoleMode(input, &mut mode);
        (in_ok, out_ok)
    };
    console_write(
        output,
        format!(
            "keyecho: input mode {mode:#x} (set ok={in_ok}), output set ok={out_ok}, events={events}\r\n"
        )
        .as_bytes(),
    );
    if std::env::var_os("RTERM_KEYECHO_WIN32").is_some_and(|v| v == "1") {
        console_write(output, b"\x1b[?9001h");
        // Let the terminal read it before the injector starts.
        std::thread::sleep(Duration::from_millis(300));
    }
    line(format!("READY mode={mode:#x}"));

    let started = Instant::now();
    let mut qs = 0;
    let mut toggles = Toggles { decckm: false, keypad: false, kitty: false };
    while started.elapsed() < timeout && qs < 3 {
        // Wake up regularly to check the timeout.
        // SAFETY: waiting on the console input handle.
        if unsafe { WaitForSingleObject(input, 500) } == WAIT_TIMEOUT {
            continue;
        }
        if events {
            let mut rec = InputRecord {
                event_type: 0,
                _pad: 0,
                key_down: 0,
                repeat: 0,
                vk: 0,
                scan: 0,
                ch: 0,
                control: 0,
            };
            let mut n = 0u32;
            // SAFETY: one INPUT_RECORD buffer, `n` a live u32.
            if unsafe { ReadConsoleInputW(input, &mut rec, 1, &mut n) } == 0 || n == 0 {
                continue;
            }
            // Only presses: a release carries no news.
            if rec.event_type != KEY_EVENT || rec.key_down == 0 {
                continue;
            }
            qs = if rec.ch == u16::from(b'q') { qs + 1 } else { 0 };
            let text = format!("vk={:02X} ch={:02X} ctl={:02X}", rec.vk, rec.ch, rec.control);
            let sync = rec.ch == 0x1D;
            if !sync {
                let glyph = char::from_u32(rec.ch.into())
                    .filter(|c| !c.is_control())
                    .map_or(String::new(), |c| format!(" '{c}'"));
                let shown = format!("{:<10} {text}{glyph}{}", vk_name(rec.vk), ctl_names(rec.control));
                console_write(output, format!("{shown}\r\n").as_bytes());
            }
            // The toggles' escape sequences are written before the report line, so a reader
            // that sees the line knows the terminal has been sent what the key asked for.
            let sync = toggles.react(rec.ch.into(), output) && sync;
            line(if sync { "SYNC".into() } else { text });
            continue;
        }
        let mut buf = [0u8; 64];
        let mut n = 0u32;
        // SAFETY: `buf` has room for 64 bytes, `n` is a live u32.
        let ok = unsafe { ReadFile(input, buf.as_mut_ptr(), buf.len() as u32, &mut n, null_mut()) };
        if ok == 0 || n == 0 {
            // SAFETY: no preconditions.
            let err = unsafe { GetLastError() };
            line(format!("READ-FAILED err={err}"));
            std::thread::sleep(Duration::from_millis(100));
            continue;
        }
        for &b in &buf[..n as usize] {
            if b != 0x1D {
                console_write(output, format!("{b:02X}  {}\r\n", name_of(b)).as_bytes());
            }
            qs = if b == b'q' { qs + 1 } else { 0 };
            let sync = toggles.react(b.into(), output);
            line(if sync { "SYNC".into() } else { format!("{b:02X}") });
        }
    }
    console_write(output, b"keyecho: done\r\n");
    line("DONE".into());
}
