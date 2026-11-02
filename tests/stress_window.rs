//! M12 robustness: stress tests of the real window (Windows only; under Wine they need a
//! display, which `scripts/verify.sh` provides with Xvfb).
//!
//! Each test starts `rterm` (the debug build, so its stderr log tells what happened), hits it
//! with a storm of messages, floods and dying children, and checks that it stays alive, keeps
//! answering messages within a bound, logs no panic and gives its resources back.
//!
//! * Sizes: the tests in the gate use small numbers (each runs in well under 20 s). Setting
//!   `RTERM_STRESS_FULL=1` (what `scripts/stress.sh` does) multiplies them: 50 tabs, 20
//!   splits, 200 MiB floods, thousands of messages.
//! * Children: the window's children are copies of this very test executable that run the
//!   test `__stress_child` (it does nothing in a normal run); the command line picks the
//!   behaviour (`idle`, `flood`). A copy per tab gives every tab a child with its own image
//!   name, so the test can kill the child of one tab through Toolhelp.
//! * Resources: `GetGuiResources` and `GetProcessHandleCount` are not implemented by Wine 9
//!   (they answer 0, see BLOCKED.md); the tests check them when the system gives numbers and,
//!   under Wine, look at the Linux side of the window process through `Z:\proc` (threads and
//!   file descriptors) plus the private bytes of the process.
//! * The numbers measured are printed with `eprintln!` (run with `--nocapture`) and summarised
//!   in PROGRESS.md.
//!
//! This file declares the few Win32 functions it needs itself, so it does not depend on
//! `rterm::sys`.
#![cfg(windows)]

use std::io::{BufRead, BufReader};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The tests find "the" window by class name, so they must not run at the same time.
static ONE_WINDOW_AT_A_TIME: Mutex<()> = Mutex::new(());

const EXE: &str = env!("CARGO_BIN_EXE_rterm");

/// The window to run: the debug build of this checkout, or the file `RTERM_STRESS_EXE` names
/// (`scripts/stress.sh release` points it at the release build to measure what a user feels;
/// a release build logs no tab or pane events, so only the flood tests suit it).
fn exe() -> String {
    std::env::var("RTERM_STRESS_EXE").unwrap_or_else(|_| EXE.to_string())
}

// ---------------------------------------------------------------------------------------
// Win32
// ---------------------------------------------------------------------------------------

mod ffi {
    use std::ffi::c_void;

    pub type Hwnd = *mut c_void;

    #[repr(C)]
    pub struct CopyData {
        pub data: usize,
        pub len: u32,
        pub ptr: *const c_void,
    }

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    pub struct Rect {
        pub left: i32,
        pub top: i32,
        pub right: i32,
        pub bottom: i32,
    }

    #[repr(C)]
    pub struct ProcessEntry {
        pub size: u32,
        pub usage: u32,
        pub pid: u32,
        pub heap: usize,
        pub module: u32,
        pub threads: u32,
        pub parent: u32,
        pub priority: i32,
        pub flags: u32,
        pub exe: [u16; 260],
    }

    #[repr(C)]
    pub struct MemoryCounters {
        pub cb: u32,
        pub page_faults: u32,
        pub peak_working_set: usize,
        pub working_set: usize,
        pub peak_paged_pool: usize,
        pub paged_pool: usize,
        pub peak_nonpaged_pool: usize,
        pub nonpaged_pool: usize,
        pub pagefile: usize,
        pub peak_pagefile: usize,
    }

    #[link(name = "user32")]
    extern "system" {
        pub fn FindWindowW(class: *const u16, title: *const u16) -> Hwnd;
        pub fn PostMessageW(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> i32;
        pub fn SendMessageW(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> isize;
        pub fn SendMessageTimeoutW(
            hwnd: Hwnd,
            msg: u32,
            wparam: usize,
            lparam: isize,
            flags: u32,
            timeout: u32,
            result: *mut usize,
        ) -> isize;
        pub fn GetClientRect(hwnd: Hwnd, rect: *mut Rect) -> i32;
        pub fn GetWindowRect(hwnd: Hwnd, rect: *mut Rect) -> i32;
        pub fn SetWindowPos(
            hwnd: Hwnd,
            after: Hwnd,
            x: i32,
            y: i32,
            w: i32,
            h: i32,
            flags: u32,
        ) -> i32;
        pub fn ShowWindow(hwnd: Hwnd, cmd: i32) -> i32;
        pub fn GetGuiResources(process: *mut c_void, flags: u32) -> u32;
        pub fn OpenClipboard(owner: Hwnd) -> i32;
        pub fn CloseClipboard() -> i32;
        pub fn EmptyClipboard() -> i32;
        pub fn SetClipboardData(format: u32, mem: *mut c_void) -> *mut c_void;
        pub fn CreateWindowExW(
            ex: u32,
            class: *const u16,
            title: *const u16,
            style: u32,
            x: i32,
            y: i32,
            w: i32,
            h: i32,
            parent: Hwnd,
            menu: *mut c_void,
            instance: *mut c_void,
            param: *mut c_void,
        ) -> Hwnd;
        pub fn DestroyWindow(hwnd: Hwnd) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        pub fn GlobalAlloc(flags: u32, bytes: usize) -> *mut c_void;
        pub fn GlobalLock(mem: *mut c_void) -> *mut c_void;
        pub fn GlobalUnlock(mem: *mut c_void) -> i32;
        pub fn GlobalFree(mem: *mut c_void) -> *mut c_void;
        pub fn GetProcessHandleCount(process: *mut c_void, count: *mut u32) -> i32;
        pub fn K32GetProcessMemoryInfo(
            process: *mut c_void,
            counters: *mut MemoryCounters,
            cb: u32,
        ) -> i32;
        pub fn VirtualAllocEx(
            process: *mut c_void,
            address: *mut c_void,
            size: usize,
            kind: u32,
            protect: u32,
        ) -> *mut c_void;
        pub fn WriteProcessMemory(
            process: *mut c_void,
            address: *mut c_void,
            buffer: *const c_void,
            size: usize,
            written: *mut usize,
        ) -> i32;
        pub fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> *mut c_void;
        pub fn Process32FirstW(snapshot: *mut c_void, entry: *mut ProcessEntry) -> i32;
        pub fn Process32NextW(snapshot: *mut c_void, entry: *mut ProcessEntry) -> i32;
        pub fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
        pub fn TerminateProcess(process: *mut c_void, code: u32) -> i32;
        pub fn CloseHandle(handle: *mut c_void) -> i32;
        pub fn SetConsoleCtrlHandler(handler: *const c_void, add: i32) -> i32;
        pub fn GetModuleHandleA(name: *const u8) -> *mut c_void;
        pub fn GetProcAddress(module: *mut c_void, name: *const u8) -> *const c_void;
        pub fn CreateFileW(
            name: *const u16,
            access: u32,
            share: u32,
            security: *const c_void,
            disposition: u32,
            flags: u32,
            template: *mut c_void,
        ) -> *mut c_void;
        pub fn WriteFile(
            handle: *mut c_void,
            buffer: *const u8,
            len: u32,
            written: *mut u32,
            overlapped: *mut c_void,
        ) -> i32;
    }
}

const WM_NULL: u32 = 0x0000;
const WM_SIZE: u32 = 0x0005;
const WM_SETFOCUS: u32 = 0x0007;
const WM_KILLFOCUS: u32 = 0x0008;
const WM_CLOSE: u32 = 0x0010;
const WM_COPYDATA: u32 = 0x004A;
const WM_KEYDOWN: u32 = 0x0100;
const WM_KEYUP: u32 = 0x0101;
const WM_CHAR: u32 = 0x0102;
const WM_DPICHANGED: u32 = 0x02E0;
const SMTO_ABORTIFHUNG: u32 = 0x0002;
const SWP_NOZORDER: u32 = 0x0004;
const SWP_NOACTIVATE: u32 = 0x0010;
const SWP_NOMOVE: u32 = 0x0002;
const SW_MAXIMIZE: i32 = 3;
const SW_MINIMIZE: i32 = 6;
const SW_RESTORE: i32 = 9;
const SIZE_RESTORED: usize = 0;

// F13 to F24 are free on every layout and need no modifier state.
const F13: usize = 0x7C;
const F14: usize = 0x7D;
const F15: usize = 0x7E;
const F16: usize = 0x7F;
const F17: usize = 0x80;
const F18: usize = 0x81;
const F19: usize = 0x82;
const F20: usize = 0x83;
const ESCAPE: usize = 0x1B;

const KEYS: &str = "[keys]\nf13 = new_tab\nf14 = close_tab\nf15 = split_vertical\n\
    f16 = split_horizontal\nf17 = close_pane\nf18 = search\nf19 = paste\nf20 = next_tab\n";

/// A child that lives long enough for any test and needs no input.
const LONG: &str = "ping.exe -n 121 127.0.0.1";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn is_wine() -> bool {
    // SAFETY: NUL-terminated names; GetProcAddress only looks a symbol up.
    unsafe {
        let ntdll = ffi::GetModuleHandleA(c"ntdll.dll".as_ptr().cast());
        !ntdll.is_null()
            && !ffi::GetProcAddress(ntdll, c"wine_get_version".as_ptr().cast()).is_null()
    }
}

fn have_display() -> bool {
    if is_wine() && std::env::var_os("DISPLAY").is_none() {
        eprintln!("NOTE: no DISPLAY under Wine; run through scripts/verify.sh (Xvfb). Skipped.");
        return false;
    }
    true
}

/// Sizes for the gate (`small`) or for `scripts/stress.sh` (`full`).
fn scale(small: usize, full: usize) -> usize {
    if std::env::var_os("RTERM_STRESS_FULL").is_some_and(|v| v == "1") {
        full
    } else {
        small
    }
}

fn lparam_xy(x: i32, y: i32) -> isize {
    ((x as u16 as u32) | (y as u16 as u32) << 16) as i32 as isize
}

// ---------------------------------------------------------------------------------------
// The child program (see the module docs)
// ---------------------------------------------------------------------------------------

/// What the window's children run: `<copy of this exe> __stress_child stress:<mode>[:<arg>]`.
/// A normal run of the test suite finds no `stress:` argument and returns at once.
#[test]
fn __stress_child() {
    let args: Vec<String> = std::env::args().collect();
    let Some(mode) = args.iter().find_map(|a| a.strip_prefix("stress:")) else {
        return;
    };
    // Ctrl+C reaches the child as an interrupt (Wine kills it); this one ignores it, so that
    // the Ctrl+C storm test keeps a child to interrupt.
    // SAFETY: a null handler with `add` set makes the process ignore Ctrl+C.
    unsafe { ffi::SetConsoleCtrlHandler(std::ptr::null(), 1) };
    let mut parts = mode.split(':');
    match parts.next() {
        Some("flood") => {
            let mib: usize = parts.next().and_then(|s| s.parse().ok()).unwrap_or(8);
            flood_console(mib, &args[0]);
        }
        _ => std::thread::sleep(Duration::from_secs(300)),
    }
    std::thread::sleep(Duration::from_secs(300));
}

/// Writes `mib` MiB of text to the console as fast as it takes it, then drops a `.done` file
/// next to the executable with the number of bytes written.
fn flood_console(mib: usize, exe: &str) {
    let name = wide("CONOUT$");
    let deadline = Instant::now() + Duration::from_secs(30);
    let console = loop {
        // SAFETY: plain call with a NUL-terminated name and valid constants.
        let h = unsafe {
            ffi::CreateFileW(
                name.as_ptr(),
                0xC000_0000,
                3,
                std::ptr::null(),
                3,
                0,
                std::ptr::null_mut(),
            )
        };
        if h as isize != -1 && !h.is_null() {
            break h;
        }
        assert!(Instant::now() < deadline, "no console for the flood");
        std::thread::sleep(Duration::from_millis(100));
    };
    let mut chunk = Vec::with_capacity(70_000);
    let (mut n, mut sent) = (0u64, 0usize);
    while sent < mib << 20 {
        chunk.clear();
        while chunk.len() < 64 * 1024 {
            let colour = 31 + n % 7;
            chunk.extend_from_slice(
                format!(
                    "\x1b[{colour}mflood line {n:09}\x1b[0m the quick brown fox jumps over the lazy dog 0123456789 \u{e9}\u{4e2d}\r\n"
                )
                .as_bytes(),
            );
            n += 1;
        }
        let mut data = &chunk[..];
        while !data.is_empty() {
            let mut written = 0u32;
            // SAFETY: `data` is a live buffer of `data.len()` bytes; `written` a live u32.
            let ok = unsafe {
                ffi::WriteFile(
                    console,
                    data.as_ptr(),
                    data.len() as u32,
                    &mut written,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 || written == 0 {
                return;
            }
            data = &data[written as usize..];
        }
        sent += chunk.len();
    }
    let _ = std::fs::write(format!("{exe}.done"), sent.to_string());
}

// ---------------------------------------------------------------------------------------
// The rig: a running window, its log, and ways to hit it
// ---------------------------------------------------------------------------------------

/// What a test asks of `Rig::start`.
struct Spec {
    /// Command of the first tab (`--cmd`).
    cmd: String,
    /// Extra command line arguments (`--tab ...`, `--split ...`).
    args: Vec<String>,
    /// Text added to the config after the common part.
    config: String,
    /// `RTERM_FEED=1` and `RTERM_INPUT_LOG=1` (what `feed` and `typing_latency` need).
    feed: bool,
    input_log: bool,
    /// The cursor blinks (arms the blink timer while the window has focus).
    blink: bool,
}

impl Spec {
    fn new(cmd: &str) -> Spec {
        Spec {
            cmd: cmd.to_string(),
            args: Vec::new(),
            config: String::new(),
            feed: false,
            input_log: false,
            blink: false,
        }
    }
}

struct Rig {
    child: Child,
    hwnd: isize,
    log: Receiver<String>,
    seen: Vec<String>,
    /// Lines of `seen` before this index were already returned by `expect`.
    cursor: usize,
    dir: PathBuf,
    config: PathBuf,
}

/// Lines of the log are kept, but a flood can make millions: keep the interesting ones.
fn keep(line: &str) -> bool {
    !line.starts_with("rterm: input ")
}

impl Rig {
    fn start(spec: Spec) -> Rig {
        Rig::start_in(scratch_dir(), spec)
    }

    /// Like `start`, in a directory made by `scratch_dir` (so that `child_cmd` could put
    /// children there before the window exists).
    fn start_in(dir: PathBuf, spec: Spec) -> Rig {
        let config = dir.join("rterm.conf");
        std::fs::write(
            &config,
            format!(
                "[window]\ncols = 80\nrows = 24\n[cursor]\nblink = {}\n[shell]\nprogram = \"{LONG}\"\n{KEYS}{}",
                spec.blink, spec.config
            ),
        )
        .expect("write the config");
        let mut cmd = Command::new(exe());
        cmd.env_remove("RTERM_LATENCY_LOG")
            .env("RTERM_FEED", if spec.feed { "1" } else { "0" })
            .env("RTERM_INPUT_LOG", if spec.input_log { "1" } else { "0" })
            .arg("--config")
            .arg(&config)
            .args(["--cmd", &spec.cmd])
            .args(&spec.args)
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        let mut child = cmd.spawn().expect("spawn rterm");
        let stderr = child.stderr.take().expect("piped stderr");
        let (tx, log) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let deadline = Instant::now() + Duration::from_secs(30);
        let hwnd = loop {
            if let Some(h) = find_window() {
                break h;
            }
            assert!(Instant::now() < deadline, "the window never appeared");
            std::thread::sleep(Duration::from_millis(50));
        };
        let mut rig = Rig {
            child,
            hwnd,
            log,
            seen: Vec::new(),
            cursor: 0,
            dir,
            config,
        };
        std::thread::sleep(Duration::from_millis(700));
        rig.pump();
        rig
    }

    fn h(&self) -> ffi::Hwnd {
        self.hwnd as ffi::Hwnd
    }

    /// Moves what the log has so far into `seen`.
    fn pump(&mut self) {
        while let Ok(line) = self.log.try_recv() {
            if keep(&line) {
                self.seen.push(line);
            }
        }
    }

    fn fail(&mut self, what: &str) -> ! {
        self.pump();
        let tail: Vec<&String> = self.seen.iter().rev().take(40).collect();
        let _ = self.child.kill();
        let _ = self.child.wait();
        panic!("{what}; last log lines (newest first): {tail:#?}");
    }

    /// Waits for a log line containing `needle`; earlier lines are kept in `seen`.
    fn expect(&mut self, needle: &str) -> String {
        self.expect_within(needle, Duration::from_secs(25))
    }

    fn expect_within(&mut self, needle: &str, limit: Duration) -> String {
        let deadline = Instant::now() + limit;
        // What the log already delivered (and nobody asked for yet) counts first.
        if let Some(at) = self.seen[self.cursor..]
            .iter()
            .position(|l| l.contains(needle))
        {
            self.cursor += at + 1;
            return self.seen[self.cursor - 1].clone();
        }
        self.cursor = self.seen.len();
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.log.recv_timeout(left) {
                Ok(line) => {
                    let found = line.contains(needle);
                    if keep(&line) || found {
                        self.seen.push(line.clone());
                    }
                    if found {
                        self.cursor = self.seen.len();
                        return line;
                    }
                    self.cursor = self.seen.len();
                }
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {
                    self.fail(&format!("no log line with {needle:?}"))
                }
            }
        }
    }

    fn count(&self, needle: &str) -> usize {
        self.seen.iter().filter(|l| l.contains(needle)).count()
    }

    fn post(&self, msg: u32, wparam: usize, lparam: isize) {
        // SAFETY: valid window handle; posting plain messages.
        unsafe { ffi::PostMessageW(self.h(), msg, wparam, lparam) };
    }

    fn key(&self, vk: usize) {
        self.post(WM_KEYDOWN, vk, 1);
        self.post(WM_KEYUP, vk, 1 | 3 << 30);
    }

    /// Sends bytes to pane `tab` (from 1; 0 = the active one) as if its program had printed
    /// them (`WM_COPYDATA`, synchronous; needs `Spec::feed`).
    fn feed(&self, tab: usize, bytes: &[u8]) {
        feed_to(self.hwnd, tab, bytes);
    }

    /// Round trip of a sent message: it comes back once the window's message loop has run.
    fn ping(&self) -> Option<Duration> {
        ping_hwnd(self.hwnd, 20_000)
    }

    fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    fn client(&self) -> (i32, i32) {
        let mut r = ffi::Rect::default();
        // SAFETY: valid window handle and a live RECT.
        unsafe { ffi::GetClientRect(self.h(), &mut r) };
        (r.right - r.left, r.bottom - r.top)
    }

    /// Closes the window the way the system's Close would and waits for the process to end.
    fn close_and_wait(&mut self) -> std::process::ExitStatus {
        self.post(WM_CLOSE, 0, 0);
        self.wait()
    }

    fn wait(&mut self) -> std::process::ExitStatus {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(status) = self.child.try_wait().expect("wait for rterm") {
                self.pump();
                return status;
            }
            if Instant::now() > deadline {
                self.fail("rterm did not exit");
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// The window process is still there, and its log has no panic.
    fn assert_healthy(&mut self, what: &str) {
        self.pump();
        if !self.alive() {
            let status = self.child.try_wait();
            self.fail(&format!("{what}: the window process died ({status:?})"));
        }
        if let Some(p) = self
            .seen
            .iter()
            .find(|l| l.contains("panicked") || l.contains("RUST_BACKTRACE"))
        {
            let p = p.clone();
            self.fail(&format!("{what}: a panic was logged: {p}"));
        }
        if self.ping().is_none() {
            self.fail(&format!("{what}: the window does not answer messages"));
        }
    }

    /// Kills the processes running `<name>.exe`; returns how many.
    fn kill_child(&self, name: &str) -> usize {
        kill_by_name(&format!("{name}.exe"))
    }

    fn resources(&self) -> Resources {
        Resources::of(&self.child, &format!("{}", self.config.display()))
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        // A failing test must not leave its window behind for the next one.
        let _ = self.child.kill();
        let _ = self.child.wait();
        kill_matching(|exe| exe.starts_with("stress-"), true);
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A fresh directory for one test (config, copies of the test executable).
fn scratch_dir() -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let dir = std::env::temp_dir().join(format!(
        "rterm-stress-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).expect("create the test directory");
    dir
}

/// The command line of a child that is a copy of this test executable called `<name>.exe` in
/// `dir` (so its image name is its own) running `mode`: `idle` or `flood:<MiB>`.
fn child_cmd(dir: &Path, name: &str, mode: &str) -> String {
    let exe = dir.join(format!("{name}.exe"));
    if !exe.exists() {
        std::fs::copy(std::env::current_exe().expect("own path"), &exe)
            .expect("copy the test executable");
    }
    format!("\"{}\" __stress_child stress:{mode}", exe.display())
}

fn find_window() -> Option<isize> {
    let class = wide("rtermWindow");
    // SAFETY: NUL-terminated UTF-16 class name; a null window name matches any title.
    let hwnd = unsafe { ffi::FindWindowW(class.as_ptr(), std::ptr::null()) };
    (!hwnd.is_null()).then_some(hwnd as isize)
}

fn feed_to(hwnd: isize, tab: usize, bytes: &[u8]) {
    let data = ffi::CopyData {
        data: tab,
        len: bytes.len() as u32,
        ptr: bytes.as_ptr().cast(),
    };
    // SAFETY: valid window handle; the message is synchronous, so `data` and `bytes` outlive
    // the call.
    unsafe {
        ffi::SendMessageW(
            hwnd as ffi::Hwnd,
            WM_COPYDATA,
            0,
            &data as *const _ as isize,
        )
    };
}

fn ping_hwnd(hwnd: isize, timeout_ms: u32) -> Option<Duration> {
    let started = Instant::now();
    let mut result = 0usize;
    // SAFETY: valid window handle and a live result slot; WM_NULL does nothing.
    let ok = unsafe {
        ffi::SendMessageTimeoutW(
            hwnd as ffi::Hwnd,
            WM_NULL,
            0,
            0,
            SMTO_ABORTIFHUNG,
            timeout_ms,
            &mut result,
        )
    };
    (ok != 0).then(|| started.elapsed())
}

/// Terminates every process whose image name is `name`; returns how many.
fn kill_by_name(name: &str) -> usize {
    kill_matching(|exe| exe.eq_ignore_ascii_case(name), true)
}

/// How many processes have the image name `name`.
fn count_by_name(name: &str) -> usize {
    kill_matching(|exe| exe.eq_ignore_ascii_case(name), false)
}

/// Walks the processes, calling `kill` semantics only when `terminate` is set; returns how many
/// matched (and, with `terminate`, were terminated).
fn kill_matching(matches: impl Fn(&str) -> bool, terminate: bool) -> usize {
    let mut killed = 0;
    // SAFETY: Toolhelp snapshot of the processes (flag 2), walked with a correctly sized
    // entry; the handles opened here are closed.
    unsafe {
        let snap = ffi::CreateToolhelp32Snapshot(2, 0);
        if snap as isize == -1 || snap.is_null() {
            return 0;
        }
        let mut entry: ffi::ProcessEntry = std::mem::zeroed();
        entry.size = std::mem::size_of::<ffi::ProcessEntry>() as u32;
        let mut more = ffi::Process32FirstW(snap, &mut entry);
        while more != 0 {
            let len = entry.exe.iter().position(|&c| c == 0).unwrap_or(260);
            let exe = String::from_utf16_lossy(&entry.exe[..len]);
            if matches(&exe) && !terminate {
                killed += 1;
            } else if matches(&exe) {
                let process = ffi::OpenProcess(0x0001, 0, entry.pid);
                if !process.is_null() {
                    if ffi::TerminateProcess(process, 1) != 0 {
                        killed += 1;
                    }
                    ffi::CloseHandle(process);
                }
            }
            more = ffi::Process32NextW(snap, &mut entry);
        }
        ffi::CloseHandle(snap);
    }
    killed
}

/// What the window process holds, as far as the system tells.
#[derive(Clone, Copy, Debug, Default)]
struct Resources {
    gdi: u32,
    user: u32,
    handles: u32,
    private_kb: usize,
    /// Linux threads and file descriptors of the process (Wine only, through `Z:\proc`).
    threads: usize,
    fds: usize,
}

impl Resources {
    fn of(child: &Child, marker: &str) -> Resources {
        let process = child.as_raw_handle();
        let mut handles = 0u32;
        let mut mem = ffi::MemoryCounters {
            cb: std::mem::size_of::<ffi::MemoryCounters>() as u32,
            page_faults: 0,
            peak_working_set: 0,
            working_set: 0,
            peak_paged_pool: 0,
            paged_pool: 0,
            peak_nonpaged_pool: 0,
            nonpaged_pool: 0,
            pagefile: 0,
            peak_pagefile: 0,
        };
        // SAFETY: the child's process handle is valid while `child` lives; the out parameters
        // are live and correctly sized.
        let (gdi, user) = unsafe {
            ffi::GetProcessHandleCount(process, &mut handles);
            ffi::K32GetProcessMemoryInfo(process, &mut mem, mem.cb);
            (
                ffi::GetGuiResources(process, 0),
                ffi::GetGuiResources(process, 1),
            )
        };
        let (threads, fds) = linux_side(marker).unwrap_or((0, 0));
        Resources {
            gdi,
            user,
            handles,
            private_kb: mem.pagefile / 1024,
            threads,
            fds,
        }
    }
}

/// Threads and descriptors of the Linux process whose command line mentions `marker` (under
/// Wine `Z:\proc` is the Linux `/proc`, and a Wine process shows its Windows command line).
fn linux_side(marker: &str) -> Option<(usize, usize)> {
    if !is_wine() {
        return None;
    }
    for entry in std::fs::read_dir("Z:\\proc").ok()?.flatten() {
        let pid = entry.file_name().to_string_lossy().to_string();
        if pid.is_empty() || !pid.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let Ok(cmd) = std::fs::read(format!("Z:\\proc\\{pid}\\cmdline")) else {
            continue;
        };
        let cmd = String::from_utf8_lossy(&cmd);
        if cmd.contains("rterm.exe") && cmd.contains(marker) {
            let count = |what: &str| {
                std::fs::read_dir(format!("Z:\\proc\\{pid}\\{what}")).map_or(0, Iterator::count)
            };
            return Some((count("task"), count("fd")));
        }
    }
    None
}

/// Percentile of sorted samples.
fn pct(sorted: &[Duration], p: usize) -> Duration {
    if sorted.is_empty() {
        return Duration::ZERO;
    }
    sorted[(sorted.len() * p / 100).min(sorted.len() - 1)]
}

/// A clipboard owner of our own: the clipboard needs a window that opens it.
fn set_clipboard_text(text: &str) {
    let class = wide("STATIC");
    let title = wide("stress clipboard owner");
    let null = std::ptr::null_mut();
    // SAFETY: NUL-terminated strings; STATIC is a system class.
    let owner = unsafe {
        ffi::CreateWindowExW(
            0,
            class.as_ptr(),
            title.as_ptr(),
            0,
            0,
            0,
            10,
            10,
            null,
            null,
            null,
            null,
        )
    };
    assert!(!owner.is_null(), "no clipboard owner window");
    let units: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    // SAFETY: the memory block is allocated, filled and handed to the clipboard as the API
    // wants (GMEM_MOVEABLE, locked while written); the clipboard owns it after SetClipboardData.
    unsafe {
        let mut opened = false;
        for _ in 0..50 {
            if ffi::OpenClipboard(owner) != 0 {
                opened = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(opened, "could not open the clipboard");
        ffi::EmptyClipboard();
        let mem = ffi::GlobalAlloc(0x0002, units.len() * 2);
        assert!(!mem.is_null(), "GlobalAlloc failed");
        let p = ffi::GlobalLock(mem).cast::<u16>();
        std::ptr::copy_nonoverlapping(units.as_ptr(), p, units.len());
        ffi::GlobalUnlock(mem);
        if ffi::SetClipboardData(13, mem).is_null() {
            ffi::GlobalFree(mem);
        }
        ffi::CloseClipboard();
        // The owner stays alive until the process ends (destroying it would empty the
        // clipboard under some implementations); it is a hidden 10x10 STATIC.
        let _ = ffi::DestroyWindow;
    }
}

/// Posts a `WM_DPICHANGED` the way the system sends it: `wParam` carries the DPI, `lParam`
/// points to the suggested RECT, here a block written into the window's own address space.
fn post_dpi_changed(rig: &Rig, dpi: u32, rect: ffi::Rect) {
    let process = rig.child.as_raw_handle();
    // SAFETY: allocates and writes 16 bytes in the window process (we own its handle), which
    // then only reads them; the block is leaked on purpose (it must outlive the message).
    unsafe {
        let remote = ffi::VirtualAllocEx(
            process,
            std::ptr::null_mut(),
            std::mem::size_of::<ffi::Rect>(),
            0x3000,
            0x04,
        );
        assert!(!remote.is_null(), "VirtualAllocEx failed");
        let mut written = 0usize;
        ffi::WriteProcessMemory(
            process,
            remote,
            (&rect as *const ffi::Rect).cast(),
            std::mem::size_of::<ffi::Rect>(),
            &mut written,
        );
        // Sent (not posted), so the window has handled it when this returns.
        ffi::SendMessageW(
            rig.h(),
            WM_DPICHANGED,
            (dpi as usize) | (dpi as usize) << 16,
            remote as isize,
        );
    }
}

// ---------------------------------------------------------------------------------------
// 1. A flood while typing
// ---------------------------------------------------------------------------------------

/// Text that looks like program output: long and short lines, colours, wide characters.
fn flood_block(seed: u64, bytes: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes + 400);
    let mut n = seed * 1_000_003;
    while out.len() < bytes {
        n += 1;
        match n % 5 {
            0 => out.extend_from_slice(
                format!("\x1b[1;3{}mfeed {n} bold colour\x1b[0m\r\n", n % 8).as_bytes(),
            ),
            1 => out.extend_from_slice(
                "wide \u{4e2d}\u{6587}\u{1F600} and e\u{301} marks\r\n".as_bytes(),
            ),
            2 => out.extend_from_slice(
                format!("{n} {}\r\n", "x".repeat((n % 300) as usize)).as_bytes(),
            ),
            _ => out.extend_from_slice(format!("plain output line {n}\r\n").as_bytes()),
        }
    }
    out
}

/// Feeds the active pane with 512 KiB blocks, as fast as the window takes them, until `stop`.
/// Returns the thread; joining it gives the bytes sent.
fn start_feeder(hwnd: isize, stop: Arc<AtomicBool>) -> std::thread::JoinHandle<usize> {
    std::thread::spawn(move || {
        let blocks: Vec<Vec<u8>> = (0..4).map(|i| flood_block(i, 512 * 1024)).collect();
        let (mut sent, mut i) = (0usize, 0usize);
        while !stop.load(Ordering::Relaxed) {
            let block = &blocks[i % blocks.len()];
            feed_to(hwnd, 0, block);
            sent += block.len();
            i += 1;
        }
        sent
    })
}

struct Responsiveness {
    pings: Vec<Duration>,
    typing: Vec<Duration>,
    missed_pings: usize,
}

/// Pings every 20 ms and types a character every 150 ms until `until` says stop, while whatever
/// the caller started keeps the window busy. Needs `Spec::input_log` for the typing part.
fn measure_responsiveness(rig: &mut Rig, mut until: impl FnMut() -> bool) -> Responsiveness {
    let mut r = Responsiveness {
        pings: Vec::new(),
        typing: Vec::new(),
        missed_pings: 0,
    };
    let mut last_type = Instant::now();
    let mut typed = 0usize;
    while !until() {
        match rig.ping() {
            Some(d) => r.pings.push(d),
            None => r.missed_pings += 1,
        }
        if last_type.elapsed() > Duration::from_millis(150) {
            last_type = Instant::now();
            // A posted character: the time until the window writes it to the child is what
            // typing feels like. 'a'..'z' cycled; the input log says when it was handled.
            let ch = b'a' + (typed % 26) as u8;
            typed += 1;
            let posted = Instant::now();
            rig.post(WM_CHAR, ch as usize, 1);
            if let Some(d) = wait_input(rig, ch, posted) {
                r.typing.push(d);
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    r
}

/// Waits (up to 10 s) for the input log to show character `ch`; the delay since `posted`.
fn wait_input(rig: &mut Rig, ch: u8, posted: Instant) -> Option<Duration> {
    wait_input_for(rig, ch, posted, Duration::from_secs(10))
}

/// Waits (up to `limit`) for the input log to show character `ch`; the delay since `posted`.
/// The other lines the log shows meanwhile are kept in `seen`.
fn wait_input_for(rig: &mut Rig, ch: u8, posted: Instant, limit: Duration) -> Option<Duration> {
    let want = format!("rterm: input {ch:02X}");
    let deadline = Instant::now() + limit;
    while Instant::now() < deadline {
        match rig.log.recv_timeout(Duration::from_millis(50)) {
            Ok(line) => {
                if line == want {
                    return Some(posted.elapsed());
                }
                if keep(&line) {
                    rig.seen.push(line);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return None,
        }
    }
    None
}

fn report(what: &str, r: &mut Responsiveness) {
    r.pings.sort();
    r.typing.sort();
    eprintln!(
        "{what}: {} pings (p50 {:?}, p95 {:?}, max {:?}, {} lost), {} chars typed (p50 {:?}, max {:?})",
        r.pings.len(),
        pct(&r.pings, 50),
        pct(&r.pings, 95),
        r.pings.last().copied().unwrap_or_default(),
        r.missed_pings,
        r.typing.len(),
        pct(&r.typing, 50),
        r.typing.last().copied().unwrap_or_default()
    );
}

/// A message that has to wait this long is a freeze a user would notice. The debug build under
/// Wine in a loaded container is several times slower than the release build on Windows, so
/// the bound is generous: the point is that nothing takes unbounded time.
const FREEZE: Duration = Duration::from_secs(5);

fn assert_responsive(what: &str, r: &Responsiveness) {
    assert_eq!(
        r.missed_pings, 0,
        "{what}: a ping got no answer within 20 s"
    );
    let worst = r.pings.last().copied().unwrap_or_default();
    assert!(worst < FREEZE, "{what}: a message waited {worst:?}");
    let slowest = r.typing.last().copied().unwrap_or_default();
    assert!(
        slowest < FREEZE,
        "{what}: a typed character waited {slowest:?}"
    );
}

#[test]
fn a_copydata_flood_while_typing_leaves_the_window_responsive() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !have_display() {
        return;
    }
    let mut spec = Spec::new(LONG);
    spec.feed = true;
    spec.input_log = true;
    let mut rig = Rig::start(spec);
    let stop = Arc::new(AtomicBool::new(false));
    let feeder = start_feeder(rig.hwnd, stop.clone());
    // Two stretches, with a look at the memory in between: the history is full after the
    // first (the limit is 10 000 lines), so the second must not grow the process.
    let warm = Instant::now() + Duration::from_secs(2);
    let mut r = measure_responsiveness(&mut rig, || Instant::now() > warm);
    let private_warm = rig.resources().private_kb;
    let end = Instant::now() + Duration::from_secs(scale(4, 28) as u64);
    let rest = measure_responsiveness(&mut rig, || Instant::now() > end);
    r.pings.extend(rest.pings);
    r.typing.extend(rest.typing);
    r.missed_pings += rest.missed_pings;
    let private_end = rig.resources().private_kb;
    stop.store(true, Ordering::Relaxed);
    let sent = feeder.join().expect("feeder thread");
    report("COPYDATA flood", &mut r);
    eprintln!(
        "COPYDATA flood: {} MiB fed in the window; private memory {private_warm} KB after 2 s, {private_end} KB at the end",
        sent >> 20
    );
    assert!(
        private_end < private_warm + 48 * 1024,
        "the window keeps growing under a steady flood: {private_warm} -> {private_end} KB"
    );
    rig.assert_healthy("after the COPYDATA flood");
    assert!(sent > 4 << 20, "the flood did not run ({sent} bytes)");
    assert!(
        r.typing.len() >= 5,
        "typed characters did not reach the child ({} did)",
        r.typing.len()
    );
    assert_responsive("COPYDATA flood", &r);
    let status = rig.close_and_wait();
    assert!(status.success(), "status: {status:?}");
}

#[test]
fn children_that_flood_the_console_while_typing_leave_the_window_responsive() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !have_display() {
        return;
    }
    // Two flooding children: the one of the active tab, and the one of a background tab (whose
    // "tab activity" line proves that its output reaches the window). What a child writes to the
    // console reaches the window only as fast as the console host passes it on (Wine's is
    // slow, a real ConPTY coalesces too), so this is the PTY path under whatever flow there is;
    // the COPYDATA test above is the one that pushes the parser as hard as it goes.
    let dir = scratch_dir();
    let mib = scale(16, 200);
    let mut spec = Spec::new(&child_cmd(&dir, "stress-flood-a", &format!("flood:{mib}")));
    spec.args = vec![
        "--tab".into(),
        child_cmd(&dir, "stress-flood-b", &format!("flood:{mib}")),
    ];
    spec.input_log = true;
    let mut rig = Rig::start_in(dir, spec);
    rig.expect_within("tab activity", Duration::from_secs(20));
    let end = Instant::now() + Duration::from_secs(scale(6, 40) as u64);
    let mut r = measure_responsiveness(&mut rig, || Instant::now() > end);
    report("PTY flood", &mut r);
    rig.assert_healthy("after the PTY flood");
    assert!(
        r.typing.len() >= 5,
        "typed characters never reached the child"
    );
    assert_responsive("PTY flood", &r);
    // Switch to the flooding tab and back while it floods.
    for _ in 0..scale(10, 100) {
        rig.key(F20);
        if rig.ping().is_none() {
            rig.fail("no answer after next_tab");
        }
    }
    rig.assert_healthy("after switching tabs during the flood");
    let status = rig.close_and_wait();
    assert!(status.success(), "status: {status:?}");
}

// ---------------------------------------------------------------------------------------
// 2. WM_SIZE storms
// ---------------------------------------------------------------------------------------

fn set_size(rig: &Rig, w: i32, h: i32) -> Duration {
    let started = Instant::now();
    // SAFETY: valid window handle; the call only sizes the window (synchronous).
    unsafe {
        ffi::SetWindowPos(
            rig.h(),
            std::ptr::null_mut(),
            0,
            0,
            w,
            h,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOMOVE,
        )
    };
    started.elapsed()
}

#[test]
fn a_storm_of_resizes_with_output_arriving_leaves_the_window_sane() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !have_display() {
        return;
    }
    let mut spec = Spec::new(LONG);
    spec.feed = true;
    let mut rig = Rig::start(spec);
    // Some history to reflow, then output that keeps coming during the whole storm.
    for i in 0..4 {
        rig.feed(0, &flood_block(i, 256 * 1024));
    }
    let stop = Arc::new(AtomicBool::new(false));
    let feeder = start_feeder(rig.hwnd, stop.clone());
    let mut rect = ffi::Rect::default();
    // SAFETY: valid window handle and a live RECT.
    unsafe { ffi::GetWindowRect(rig.h(), &mut rect) };
    let (w0, h0) = (rect.right - rect.left, rect.bottom - rect.top);
    let n = scale(60, 400);
    let mut rng = 0x2545_F491_4F6C_DD1Du64;
    let mut next = move |lo: i32, hi: i32| {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        lo + (rng >> 11) as i32 % (hi - lo + 1)
    };
    let mut times = Vec::new();
    for i in 0..n {
        // Mostly sizes like dragging a corner; now and then very small and very large.
        let (w, h) = match i % 10 {
            3 => (next(100, 260), next(80, 200)),
            7 => (next(1000, 1270), next(600, 790)),
            _ => (next(w0 / 2, w0 * 3 / 2), next(h0 / 2, h0 * 3 / 2)),
        };
        times.push(set_size(&rig, w, h));
        if i % 25 == 0 {
            rig.assert_healthy(&format!("resize {i} to {w}x{h}"));
        }
    }
    // Raw WM_SIZE messages the system would not send for the real size of the window: empty,
    // one pixel, and as wide as several monitors.
    for (w, h) in [
        (0, 0),
        (1, 1),
        (0, 300),
        (300, 0),
        (4000, 1200),
        (8000, 2000),
        (400, 300),
    ] {
        rig.post(WM_SIZE, SIZE_RESTORED, lparam_xy(w, h));
        if rig.ping().is_none() {
            rig.fail(&format!("no answer after WM_SIZE {w}x{h}"));
        }
        rig.assert_healthy(&format!("WM_SIZE {w}x{h}"));
    }
    // Minimize, maximize, restore.
    for _ in 0..scale(5, 25) {
        for cmd in [SW_MINIMIZE, SW_RESTORE, SW_MAXIMIZE, SW_RESTORE] {
            // SAFETY: valid window handle; only changes the show state.
            unsafe { ffi::ShowWindow(rig.h(), cmd) };
            if rig.ping().is_none() {
                rig.fail(&format!("no answer after ShowWindow {cmd}"));
            }
        }
    }
    stop.store(true, Ordering::Relaxed);
    let sent = feeder.join().expect("feeder thread");
    // Back to a normal size: the layout follows the real client area again.
    set_size(&rig, w0, h0);
    std::thread::sleep(Duration::from_millis(300));
    rig.assert_healthy("after the storm");
    times.sort();
    eprintln!(
        "{n} resizes while {} MiB were fed: p50 {:?}, p95 {:?}, max {:?}",
        sent >> 20,
        pct(&times, 50),
        pct(&times, 95),
        times.last().copied().unwrap_or_default()
    );
    assert!(
        times.last().copied().unwrap_or_default() < FREEZE,
        "a resize took {:?}",
        times.last()
    );
    let (cw, ch) = rig.client();
    assert!(cw > 100 && ch > 60, "the window ended at {cw}x{ch}");
    // The reflow timer is armed and killed in pairs, and nothing else is left over.
    assert_timers_settled(&mut rig);
    let status = rig.close_and_wait();
    assert!(status.success(), "status: {status:?}");
}

/// Every timer id the log shows armed was killed in the end (one-shot timers kill themselves
/// when they fire); waits a moment for the last ones.
fn assert_timers_settled(rig: &mut Rig) {
    std::thread::sleep(Duration::from_millis(800));
    rig.pump();
    let mut armed: std::collections::BTreeMap<String, bool> = Default::default();
    for line in &rig.seen {
        if let Some(rest) = line.strip_prefix("rterm: SetTimer id=") {
            armed.insert(rest.split(' ').next().unwrap_or("").to_string(), true);
        } else if let Some(id) = line.strip_prefix("rterm: KillTimer id=") {
            armed.insert(id.trim().to_string(), false);
        }
    }
    let live: Vec<&String> = armed.iter().filter(|(_, v)| **v).map(|(k, _)| k).collect();
    assert!(live.is_empty(), "timers still armed at rest: {live:?}");
}

// ---------------------------------------------------------------------------------------
// 3. Tabs and splits in a loop
// ---------------------------------------------------------------------------------------

fn field(line: &str, key: &str) -> usize {
    let rest = line
        .split(&format!("{key}="))
        .nth(1)
        .unwrap_or_else(|| panic!("no {key}= in {line:?}"));
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    rest[..end].parse().expect("a number")
}

#[test]
fn opening_and_closing_tabs_and_splits_in_a_loop_releases_everything() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !have_display() {
        return;
    }
    let mut rig = Rig::start(Spec::new(LONG));
    let tabs = scale(20, 50);
    let rounds = scale(2, 3);
    // A tab fits only a few panes (the window refuses a split that leaves one too small), so
    // the splits are spread over several tabs: this many tabs, each split as far as it goes.
    let split_tabs = scale(2, 6);
    let splits = 8;
    // Warm-up: the first tabs load libraries and start threads that stay.
    rig.key(F13);
    rig.expect("tab opened: count=2");
    rig.key(F14);
    rig.expect("tab closed: count=1");
    std::thread::sleep(Duration::from_millis(1000));
    let base = rig.resources();
    let base_children = count_by_name("ping.exe");
    eprintln!("baseline: {base:?}, {base_children} children");
    // A reference for the drop counter (splitting and closing logs it).
    rig.key(F15);
    let line = rig.expect("pane split:");
    let dropped_before = field(&line, "dropped");
    let mut created = 0usize; // sessions created from here on (the split pane is the first)
    let mut max_children = 0;
    let started = Instant::now();
    for round in 0..rounds {
        // Many tabs...
        for k in 0..tabs {
            rig.key(F13);
            let line = rig.expect("tab opened:");
            assert_eq!(field(&line, "count"), 2 + k, "round {round}");
            created += 1;
        }
        max_children = max_children.max(count_by_name("ping.exe"));
        rig.assert_healthy(&format!("round {round}, {tabs} tabs open"));
        for k in (0..tabs).rev() {
            rig.key(F14);
            let line = rig.expect("tab closed:");
            assert_eq!(field(&line, "count"), 1 + k, "round {round}");
        }
        // ...and tabs split as far as they go (alternating the direction).
        let mut panes_total = 0;
        for _ in 0..split_tabs {
            rig.key(F13);
            rig.expect("tab opened:");
            created += 1;
            // The window refuses a split that leaves a pane too small, and says so only by not
            // logging it, so the number of panes is not known up front. The window handles the
            // keys in order, so every split line comes before the first close line: close panes
            // until the tab closes, then count what the log says was split (a split can be
            // logged long after its key under load, so no timing is trusted here).
            let mark = rig.seen.len();
            for k in 0..splits {
                rig.key(if k % 2 == 0 { F15 } else { F16 });
                std::thread::sleep(Duration::from_millis(80));
            }
            let mut pane_closes = 0;
            loop {
                rig.key(F17);
                let line = rig.expect("closed:");
                if line.starts_with("rterm: tab closed:") {
                    assert_eq!(field(&line, "count"), 1, "round {round}");
                    break;
                }
                pane_closes += 1;
            }
            let splits_done = rig.seen[mark..]
                .iter()
                .filter(|l| l.starts_with("rterm: pane split:"))
                .count();
            assert!(
                splits_done >= 2,
                "only {} panes fit: the splits did nothing",
                splits_done + 1
            );
            // Every split pane is closed once; the last pane closes the tab.
            assert_eq!(pane_closes, splits_done, "round {round}");
            created += splits_done;
            panes_total += splits_done + 1;
        }
        eprintln!(
            "round {round}: {tabs} tabs, then {split_tabs} tabs with {panes_total} panes in all; {:?} so far",
            started.elapsed()
        );
    }
    // Back on the first tab and its split pane: closing that pane logs the drop counter.
    rig.key(F17);
    let line = rig.expect("pane closed:");
    let dropped_after = field(&line, "dropped");
    eprintln!(
        "sessions created {} (+1 split), dropped {}",
        created,
        dropped_after - dropped_before
    );
    // Every session created since the reference, and the pane just closed, was dropped.
    assert_eq!(
        dropped_after - dropped_before,
        created + 1,
        "sessions created and sessions dropped differ"
    );
    // Children: gone with their sessions (a moment for the last kills).
    let mut children = count_by_name("ping.exe");
    for _ in 0..50 {
        if children <= base_children {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
        children = count_by_name("ping.exe");
    }
    std::thread::sleep(Duration::from_millis(500));
    let after = rig.resources();
    eprintln!(
        "{} tabs at once peaked at {max_children} child processes; after: {after:?} (was {base:?}), children {children}",
        tabs + 1
    );
    assert!(
        children <= base_children,
        "{children} child processes left, {base_children} before"
    );
    assert!(
        max_children > base_children + tabs / 2,
        "the tabs never ran their children"
    );
    // The numbers the system gives, when it gives numbers (Wine 9 answers 0 for these).
    if base.gdi > 0 {
        assert!(
            after.gdi <= base.gdi + 5,
            "GDI objects: {} -> {}",
            base.gdi,
            after.gdi
        );
    }
    if base.user > 0 {
        assert!(
            after.user <= base.user + 5,
            "USER objects: {} -> {}",
            base.user,
            after.user
        );
    }
    if base.handles > 0 {
        assert!(
            after.handles <= base.handles + 10,
            "handles: {} -> {}",
            base.handles,
            after.handles
        );
    }
    // The Linux side of the process under Wine: threads and descriptors.
    if base.threads > 0 {
        assert!(
            after.threads <= base.threads + 3,
            "threads: {} -> {}",
            base.threads,
            after.threads
        );
        assert!(
            after.fds <= base.fds + 8,
            "descriptors: {} -> {}",
            base.fds,
            after.fds
        );
    }
    assert!(
        after.private_kb <= base.private_kb + 24 * 1024,
        "memory kept: {} KB -> {} KB",
        base.private_kb,
        after.private_kb
    );
    rig.assert_healthy("after the loop");
    let status = rig.close_and_wait();
    assert!(status.success(), "status: {status:?}");
}

// ---------------------------------------------------------------------------------------
// 3b. Inline images in tabs that come and go
// ---------------------------------------------------------------------------------------

#[path = "support/png.rs"]
mod png;

/// Every tab gets the inline images of `png::image_feed` (cached copies of them are made on
/// screen), the tabs are closed again and the copies must be given back: the GDI objects, the
/// handles and the memory of the window go back to their level before the loop.
#[test]
fn images_in_tabs_that_open_and_close_in_a_loop_give_their_copies_back() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !have_display() {
        return;
    }
    let mut spec = Spec::new(LONG);
    spec.feed = true;
    let mut rig = Rig::start(spec);
    let tabs = scale(8, 30);
    let rounds = scale(2, 3);
    let image = png::image_feed();
    // Warm-up: libraries, the first tab and the first copies of the images.
    rig.key(F13);
    rig.expect("tab opened: count=2");
    rig.feed(0, &image);
    rig.key(F14);
    rig.expect("tab closed: count=1");
    std::thread::sleep(Duration::from_millis(1000));
    let base = rig.resources();
    eprintln!("baseline: {base:?}");
    for round in 0..rounds {
        for k in 0..tabs {
            rig.key(F13);
            let line = rig.expect("tab opened:");
            assert_eq!(field(&line, "count"), 2 + k, "round {round}");
            rig.feed(0, &image);
        }
        rig.assert_healthy(&format!("round {round}, {tabs} tabs with images"));
        for k in (0..tabs).rev() {
            rig.key(F14);
            let line = rig.expect("tab closed:");
            assert_eq!(field(&line, "count"), 1 + k, "round {round}");
        }
    }
    std::thread::sleep(Duration::from_millis(500));
    let after = rig.resources();
    eprintln!("after {rounds} rounds of {tabs} tabs with images: {after:?}");
    if base.gdi > 0 {
        assert!(
            after.gdi <= base.gdi + 5,
            "GDI objects: {} -> {}",
            base.gdi,
            after.gdi
        );
    }
    if base.user > 0 {
        assert!(
            after.user <= base.user + 5,
            "USER objects: {} -> {}",
            base.user,
            after.user
        );
    }
    if base.handles > 0 {
        assert!(
            after.handles <= base.handles + 10,
            "handles: {} -> {}",
            base.handles,
            after.handles
        );
    }
    assert!(
        after.private_kb <= base.private_kb + 24 * 1024,
        "memory kept: {} KB -> {} KB",
        base.private_kb,
        after.private_kb
    );
    rig.assert_healthy("after the loop");
    let status = rig.close_and_wait();
    assert!(status.success(), "status: {status:?}");
}

// ---------------------------------------------------------------------------------------
// 4. Children that die
// ---------------------------------------------------------------------------------------

#[test]
fn children_killed_abruptly_in_every_kind_of_tab_and_pane_close_cleanly() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !have_display() {
        return;
    }
    // Tab 1 (active): child `stress-a`. Tab 2: `stress-b` with a second pane `stress-c`.
    // Tab 3: `stress-d`. Tab 4: `stress-e`, which floods.
    let dir = scratch_dir();
    let (a, b, c, d) = (
        child_cmd(&dir, "stress-a", "idle"),
        child_cmd(&dir, "stress-b", "idle"),
        child_cmd(&dir, "stress-c", "idle"),
        child_cmd(&dir, "stress-d", "idle"),
    );
    let e = child_cmd(&dir, "stress-e", "flood:64");
    let mut spec = Spec::new(&a);
    spec.args = [
        "--tab",
        &b,
        "--split",
        &format!("right={c}"),
        "--tab",
        &d,
        "--tab",
        &e,
    ]
    .map(String::from)
    .to_vec();
    let mut rig = Rig::start_in(dir, spec);
    rig.expect("tab opened: count=4");
    std::thread::sleep(Duration::from_millis(1500));
    let named = |n: &str| count_by_name(&format!("{n}.exe"));
    for n in ["stress-a", "stress-b", "stress-c", "stress-d", "stress-e"] {
        assert!(named(n) >= 1, "the child {n} never started");
    }
    // A background tab with one pane: its tab closes, the others stay.
    assert!(rig.kill_child("stress-d") >= 1);
    rig.expect("tab closed: count=3");
    rig.assert_healthy("after the child of tab 3 died");
    // A background tab's flooding child, killed in the middle of the flood.
    assert!(rig.kill_child("stress-e") >= 1);
    rig.expect("tab closed: count=2");
    rig.assert_healthy("after the flooding child died");
    // One pane of a background tab: the pane closes, the tab stays with the other one.
    assert!(rig.kill_child("stress-c") >= 1);
    let line = rig.expect("pane closed:");
    assert_eq!(field(&line, "count"), 1, "{line}");
    rig.assert_healthy("after a pane's child died");
    // The active tab: the tab closes and the one left takes over.
    assert!(rig.kill_child("stress-a") >= 1);
    rig.expect("tab closed: count=1");
    rig.assert_healthy("after the active tab's child died");
    // Killing the last child ends the window by itself (no hang, no crash), with success.
    assert!(rig.kill_child("stress-b") >= 1);
    let status = rig.wait();
    assert!(status.success(), "status: {status:?}, log: {:#?}", rig.seen);
    assert!(
        !rig.seen.iter().any(|l| l.contains("panicked")),
        "a panic was logged: {:#?}",
        rig.seen
    );
}

#[test]
fn a_child_that_dies_while_the_window_is_busy_with_other_things_is_handled() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !have_display() {
        return;
    }
    // The active tab's child dies in the middle of a COPYDATA flood and a resize storm.
    let dir = scratch_dir();
    let doomed = child_cmd(&dir, "stress-doomed", "idle");
    let mut spec = Spec::new(&doomed);
    spec.args = vec!["--tab".into(), LONG.into()];
    spec.feed = true;
    let mut rig = Rig::start_in(dir, spec);
    rig.expect("tab opened: count=2");
    std::thread::sleep(Duration::from_millis(1200));
    let stop = Arc::new(AtomicBool::new(false));
    let feeder = start_feeder(rig.hwnd, stop.clone());
    for i in 0..scale(10, 40) {
        set_size(
            &rig,
            500 + (i as i32 * 37) % 500,
            350 + (i as i32 * 23) % 300,
        );
        if i == 3 {
            assert!(rig.kill_child("stress-doomed") >= 1);
        }
    }
    rig.expect("tab closed: count=1");
    stop.store(true, Ordering::Relaxed);
    feeder.join().expect("feeder thread");
    rig.assert_healthy("after the child died in the middle of a flood");
    let status = rig.close_and_wait();
    assert!(status.success(), "status: {status:?}");
}

// ---------------------------------------------------------------------------------------
// 5. Ctrl+C, focus and DPI storms
// ---------------------------------------------------------------------------------------

#[test]
fn a_storm_of_ctrl_c_with_output_arriving_ends_cleanly_whatever_the_children_do() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !have_display() {
        return;
    }
    // Four tabs whose children ignore the interrupt. On Windows they survive it; under Wine
    // the console host kills the child of the active tab anyway (BLOCKED.md), its tab closes
    // and the next one takes the rest of the storm, until the last one ends the window. Both
    // are fine: no panic, no hang, and a window that is either gone with success or alive.
    let dir = scratch_dir();
    let idle = child_cmd(&dir, "stress-ctrlc", "idle");
    let mut spec = Spec::new(&idle);
    for _ in 0..3 {
        spec.args.extend(["--tab".to_string(), idle.clone()]);
    }
    spec.feed = true;
    spec.input_log = true;
    let mut rig = Rig::start_in(dir, spec);
    rig.expect("tab opened: count=4");
    let stop = Arc::new(AtomicBool::new(false));
    let feeder = start_feeder(rig.hwnd, stop.clone());
    let n = scale(500, 5000);
    let started = Instant::now();
    for i in 0..n {
        // ^C as TranslateMessage makes it (a WM_CHAR of 0x03), with a real key down/up of `C`
        // (VK 0x43; a post cannot set the Ctrl state) now and then.
        rig.post(WM_CHAR, 0x03, 1);
        if i % 7 == 0 {
            rig.key(0x43);
        }
        if i % 50 == 0 {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    stop.store(true, Ordering::Relaxed);
    feeder.join().expect("feeder thread");
    std::thread::sleep(Duration::from_millis(1500));
    rig.pump();
    let exited = rig.count("tab child exited");
    eprintln!(
        "Ctrl+C storm: {n} posted in {:?}; {exited} children ended; window {}",
        started.elapsed(),
        if rig.alive() { "alive" } else { "gone" }
    );
    assert!(
        !rig.seen.iter().any(|l| l.contains("panicked")),
        "a panic was logged: {:#?}",
        rig.seen
    );
    if rig.alive() {
        rig.assert_healthy("after the Ctrl+C storm");
        let status = rig.close_and_wait();
        assert!(status.success(), "status: {status:?}");
    } else {
        let status = rig.child.try_wait().expect("status").expect("exited");
        assert!(
            status.success(),
            "the window died with {status:?}: {:#?}",
            rig.seen
        );
    }
}

#[test]
fn a_storm_of_focus_changes_with_focus_reporting_arms_and_kills_the_blink_in_pairs() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !have_display() {
        return;
    }
    let mut spec = Spec::new(LONG);
    spec.feed = true;
    spec.blink = true;
    spec.input_log = true;
    let mut rig = Rig::start(spec);
    // The program asks for focus reports (CSI ?1004h) and for the mouse; output keeps coming.
    rig.feed(0, b"\x1b[?1004h\x1b[?1000h\x1b[?1006h");
    let stop = Arc::new(AtomicBool::new(false));
    let feeder = start_feeder(rig.hwnd, stop.clone());
    let n = scale(400, 5000);
    for i in 0..n {
        rig.post(WM_SETFOCUS, 0, 0);
        rig.post(WM_KILLFOCUS, 0, 0);
        if i % 3 == 0 {
            // Focus again without losing it first, and losing it twice.
            rig.post(WM_SETFOCUS, 0, 0);
            rig.post(WM_SETFOCUS, 0, 0);
            rig.post(WM_KILLFOCUS, 0, 0);
            rig.post(WM_KILLFOCUS, 0, 0);
        }
        if i % 100 == 0 {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    stop.store(true, Ordering::Relaxed);
    feeder.join().expect("feeder thread");
    rig.assert_healthy("after the focus storm");
    // The posted focus messages are handled one by one, slower than they were posted, so most
    // of them are still waiting (a ping is answered ahead of them). The window system may also
    // deliver a real focus message of its own while the window is new (Wine's X11 driver
    // does). One last loss of focus, then a typed character: when the character shows in the
    // input log everything posted before it has been handled, and "focus lost" is the state.
    std::thread::sleep(Duration::from_millis(300));
    rig.post(WM_KILLFOCUS, 0, 0);
    let posted = Instant::now();
    rig.post(WM_CHAR, b'z' as usize, 1);
    if wait_input_for(&mut rig, b'z', posted, Duration::from_secs(60)).is_none() {
        rig.fail("the window never got through the focus messages");
    }
    eprintln!(
        "focus storm: the backlog took {:?} to drain",
        posted.elapsed()
    );
    rig.pump();
    // Focus ended lost: the blink timer is not running, whatever happened in between.
    let blink: Vec<&String> = rig
        .seen
        .iter()
        .filter(|l| l.contains("Timer id=1"))
        .collect();
    assert!(!blink.is_empty(), "the blink timer never ran");
    assert_eq!(
        blink.last().map(|s| s.as_str()),
        Some("rterm: KillTimer id=1"),
        "the blink timer is still armed with the focus lost; the last timer events were {:?} ({} in all)",
        blink.iter().rev().take(8).collect::<Vec<_>>(),
        blink.len()
    );
    // Nothing else armed a timer.
    let others: Vec<&&String> = blink.iter().filter(|l| !l.contains("id=1")).collect();
    assert!(others.is_empty());
    assert_timers_settled(&mut rig);
    let status = rig.close_and_wait();
    assert!(status.success(), "status: {status:?}");
}

#[test]
fn dpi_changes_in_a_row_rebuild_the_fonts_and_keep_the_window_alive() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !have_display() {
        return;
    }
    let mut spec = Spec::new(LONG);
    spec.feed = true;
    let mut rig = Rig::start(spec);
    for i in 0..3 {
        rig.feed(0, &flood_block(i, 64 * 1024));
    }
    let mut rect = ffi::Rect::default();
    // SAFETY: valid window handle and a live RECT.
    unsafe { ffi::GetWindowRect(rig.h(), &mut rect) };
    let (w0, h0) = (rect.right - rect.left, rect.bottom - rect.top);
    let dpis = [96u32, 120, 144, 168, 192, 240, 288, 384, 144, 96];
    let mut times = Vec::new();
    for round in 0..scale(2, 10) {
        for &dpi in &dpis {
            // The suggested rectangle scales the window like Windows does.
            let (w, h) = (w0 * dpi as i32 / 96, h0 * dpi as i32 / 96);
            let suggested = ffi::Rect {
                left: 20,
                top: 20,
                right: 20 + w.min(1270),
                bottom: 20 + h.min(790),
            };
            let started = Instant::now();
            post_dpi_changed(&rig, dpi, suggested);
            times.push(started.elapsed());
            rig.feed(0, b"output after the change\r\n");
        }
        rig.assert_healthy(&format!("DPI round {round}"));
    }
    times.sort();
    eprintln!(
        "{} WM_DPICHANGED: p50 {:?}, max {:?}",
        times.len(),
        pct(&times, 50),
        times.last().copied().unwrap_or_default()
    );
    assert!(times.last().copied().unwrap_or_default() < FREEZE);
    // Back to 96 DPI and the first size: still a usable window.
    set_size(&rig, w0, h0);
    let (cw, ch) = rig.client();
    assert!(cw > 100 && ch > 60, "{cw}x{ch}");
    assert_timers_settled(&mut rig);
    let status = rig.close_and_wait();
    assert!(status.success(), "status: {status:?}");
}

#[test]
fn a_dpi_change_message_without_its_rectangle_does_not_crash_the_window() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !have_display() {
        return;
    }
    let mut rig = Rig::start(Spec::new(LONG));
    // Any process may post this message; the window must not trust lParam to be a pointer.
    rig.post(WM_DPICHANGED, 120 | 120 << 16, 0);
    std::thread::sleep(Duration::from_millis(800));
    rig.assert_healthy("after WM_DPICHANGED with lParam = 0");
    let status = rig.close_and_wait();
    assert!(status.success(), "status: {status:?}");
}

#[test]
fn absurd_dpi_values_do_not_crash_the_window() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !have_display() {
        return;
    }
    let mut spec = Spec::new(LONG);
    spec.feed = true;
    let mut rig = Rig::start(spec);
    rig.feed(0, &flood_block(1, 64 * 1024));
    let normal = ffi::Rect {
        left: 20,
        top: 20,
        right: 700,
        bottom: 500,
    };
    // The system only sends DPIs from 96 to a few hundred, but the window must not divide by
    // zero or build a font of absurd size for any other number.
    for dpi in [0u32, 1, 2, 7, 24, 48, 95, 97, 600, 1000, 4000, 65535] {
        post_dpi_changed(&rig, dpi, normal);
        rig.assert_healthy(&format!("DPI {dpi}"));
        rig.feed(0, b"still printing\r\n");
    }
    // An empty or inverted suggested rectangle, too.
    let empty = ffi::Rect::default();
    let inverted = ffi::Rect {
        left: 500,
        top: 500,
        right: 100,
        bottom: 100,
    };
    for rect in [empty, inverted] {
        post_dpi_changed(&rig, 144, rect);
        rig.assert_healthy("a degenerate suggested rectangle");
    }
    post_dpi_changed(&rig, 96, normal);
    rig.assert_healthy("back to 96");
    let status = rig.close_and_wait();
    assert!(status.success(), "status: {status:?}");
}

// ---------------------------------------------------------------------------------------
// 6. Paste, search, config reload
// ---------------------------------------------------------------------------------------

/// Pastes a ~5 MiB clipboard `rounds` times (bracketed paste on every second round) and returns
/// how long the window stayed deaf each time, plus the private memory before and after.
fn paste_big(rounds: usize) -> (Vec<Duration>, usize, usize) {
    let mut spec = Spec::new(LONG);
    spec.feed = true;
    spec.input_log = true;
    let mut rig = Rig::start(spec);
    // 5 MiB of lines, as copied from a log file.
    let line = "pasted line with some text, numbers 0123456789 and \u{e9}\u{4e2d}\r\n";
    let text: String = line.repeat(5 * 1024 * 1024 / line.len() + 1);
    set_clipboard_text(&text);
    let before = rig.resources().private_kb;
    let mut deaf = Vec::new();
    for round in 0..rounds {
        if round % 2 == 1 {
            rig.feed(0, b"\x1b[?2004h");
        }
        // The paste key, and right behind it a character: a posted message is handled in order,
        // so the character reaches the child only after the paste has been handed over. The
        // wait is what the user feels (a ping would be answered first, sent messages go ahead
        // of posted ones).
        rig.key(F19);
        let posted = Instant::now();
        let ch = b'a' + (round % 26) as u8;
        rig.post(WM_CHAR, ch as usize, 1);
        let Some(took) = wait_input_for(&mut rig, ch, posted, Duration::from_secs(120)) else {
            rig.fail("the character typed after the paste never reached the child")
        };
        eprintln!(
            "paste of {} MiB, round {round}: typing waited {took:?} behind it",
            text.len() >> 20
        );
        deaf.push(took);
        rig.assert_healthy(&format!("after paste {round}"));
    }
    std::thread::sleep(Duration::from_millis(500));
    let after = rig.resources().private_kb;
    eprintln!("paste: private memory {before} KB -> {after} KB");
    let status = rig.close_and_wait();
    assert!(status.success(), "status: {status:?}");
    (deaf, before, after)
}

#[test]
fn pasting_five_megabytes_ends_and_gives_the_memory_back() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !have_display() {
        return;
    }
    let (deaf, before, after) = paste_big(scale(2, 6));
    let worst = deaf.iter().max().copied().unwrap_or_default();
    // Typing waits behind the paste for as long as the console takes to accept 5 MiB (several
    // seconds under Wine, see the BUG test below); the point here is that it ends.
    assert!(
        worst < Duration::from_secs(60),
        "the paste froze the window for {worst:?}"
    );
    assert!(
        after < before + 64 * 1024,
        "memory kept after pasting: {before} -> {after} KB"
    );
}

#[test]
fn pasting_five_megabytes_leaves_the_window_deaf_for_less_than_a_second() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !have_display() {
        return;
    }
    let (deaf, _, _) = paste_big(2);
    let worst = deaf.iter().max().copied().unwrap_or_default();
    assert!(
        worst < Duration::from_secs(1),
        "the window was deaf for {worst:?} while 5 MiB were written to the child"
    );
}

#[test]
fn the_search_box_open_during_a_flood_keeps_the_window_responsive_and_its_timers_tidy() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !have_display() {
        return;
    }
    let mut spec = Spec::new(LONG);
    spec.feed = true;
    let mut rig = Rig::start(spec);
    // History that has many matches, then the box, then the flood.
    for i in 0..6 {
        rig.feed(0, &flood_block(i, 512 * 1024));
    }
    rig.key(F18);
    rig.expect("search open:");
    for ch in "plain output".chars() {
        rig.post(WM_CHAR, ch as usize, 1);
    }
    rig.expect("query=\"plain output\"");
    let stop = Arc::new(AtomicBool::new(false));
    let feeder = start_feeder(rig.hwnd, stop.clone());
    let end = Instant::now() + Duration::from_secs(scale(6, 30) as u64);
    let mut pings = Vec::new();
    let mut steps = 0usize;
    while Instant::now() < end {
        match rig.ping() {
            Some(d) => pings.push(d),
            None => rig.fail("no answer while the search box was open"),
        }
        // Enter steps to the next match, Shift is not held so never backwards; now and then
        // a character typed into the box and one erased.
        rig.key(0x0D);
        steps += 1;
        if steps.is_multiple_of(10) {
            rig.post(WM_CHAR, b'x' as usize, 1);
            rig.post(WM_CHAR, 0x08, 1);
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    stop.store(true, Ordering::Relaxed);
    let sent = feeder.join().expect("feeder thread");
    pings.sort();
    eprintln!(
        "search during a {} MiB flood: {} pings, p50 {:?}, p95 {:?}, max {:?}; {steps} steps",
        sent >> 20,
        pings.len(),
        pct(&pings, 50),
        pct(&pings, 95),
        pings.last().copied().unwrap_or_default()
    );
    assert!(pings.last().copied().unwrap_or_default() < FREEZE);
    rig.assert_healthy("search open in a flood");
    // Close with Esc: the box is gone and the counting timer is not left armed.
    rig.key(ESCAPE);
    rig.expect("search close:");
    assert_timers_settled(&mut rig);
    let status = rig.close_and_wait();
    assert!(status.success(), "status: {status:?}");
}

#[test]
fn rewriting_the_config_again_and_again_with_invalid_and_valid_files_keeps_the_window_going() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !have_display() {
        return;
    }
    let mut spec = Spec::new(LONG);
    spec.feed = true;
    let mut rig = Rig::start(spec);
    let base = "[window]\ncols = 80\nrows = 24\n[cursor]\nblink = false\n";
    let good = |size: usize, theme: &str, padding: usize| {
        format!("{base}[font]\nsize = {size}\n[colors]\ntheme = \"{theme}\"\n[window]\npadding = {padding}\n")
    };
    let bad: [&str; 6] = [
        "[font]\nsize = banana\n",
        "[font\nsize = 12\n",
        "[colors]\ntheme = \"no-such-theme\"\n",
        "= = =\n\u{0}\u{1}\u{2}",
        "[keys]\nf13 = no_such_action\n",
        "[font]\nsize = -5\n[window]\npadding = 99999\ncols = 0\nrows = 0\n",
    ];
    let n = scale(14, 120);
    let mut written = 0;
    for i in 0..n {
        let text = if i % 3 == 2 {
            bad[(i / 3) % bad.len()].to_string()
        } else {
            let themes = ["rusty", "rusty-light", "campbell"];
            good(9 + i % 10, themes[i % 3], 4 + i % 12)
        };
        std::fs::write(&rig.config, text).expect("write the config");
        written += 1;
        // Every fourth write comes at once after the previous one (the watcher reports a burst of
        // writes once, after 150 ms of quiet), the others after the watcher had time to report.
        std::thread::sleep(Duration::from_millis(if i % 4 == 0 { 0 } else { 400 }));
        rig.feed(0, b"output between reloads\r\n");
    }
    // The last file is a good one: the window ends up on it.
    std::fs::write(&rig.config, good(14, "rusty", 10)).expect("write the config");
    std::thread::sleep(Duration::from_millis(1200));
    rig.assert_healthy("after the reload storm");
    let reloaded = rig.count("config reloaded");
    let rejected = rig.count("config not applied");
    eprintln!("{written} writes: {reloaded} reloads, {rejected} rejected");
    assert!(reloaded >= 3, "only {reloaded} reloads");
    assert!(rejected >= 1, "the invalid files were never reported");
    // The latest verdict is a reload (the last file was good).
    let last_ok = rig.seen.iter().rposition(|l| l.contains("config reloaded"));
    let last_bad = rig
        .seen
        .iter()
        .rposition(|l| l.contains("config not applied"));
    assert!(
        last_ok > last_bad,
        "the window did not end on the last good config"
    );
    // Reloading needs no timer.
    assert_timers_settled(&mut rig);
    let status = rig.close_and_wait();
    assert!(status.success(), "status: {status:?}");
}

// ---------------------------------------------------------------------------------------
// 7. A monkey: random messages and random output
// ---------------------------------------------------------------------------------------

struct Monkey(u64);

impl Monkey {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() >> 11) as usize % n
    }

    fn coord(&mut self) -> i32 {
        // Mostly inside a window of a few hundred pixels, sometimes far outside.
        match self.below(10) {
            0 => self.below(65536) as i32 - 32768,
            1 => -(self.below(300) as i32),
            _ => self.below(1000) as i32,
        }
    }

    /// Escape-heavy random output, like the core fuzzer's (`tests/fuzz.rs`).
    fn output(&mut self, tokens: usize) -> Vec<u8> {
        const TEXTS: &[&str] = &[
            "plain text ",
            "\u{4e2d}\u{6587}",
            "\u{1F600}",
            "e\u{301}",
            "\u{1F468}\u{200D}\u{1F469}",
            "\u{85}",
            "\u{9b}",
            "WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW",
            "\u{2500}\u{2502}\u{2588}\u{E0B0}\u{2800}\u{1FB00}",
        ];
        let mut out = Vec::new();
        for _ in 0..tokens {
            match self.below(12) {
                0..=2 => out.extend_from_slice(TEXTS[self.below(TEXTS.len())].as_bytes()),
                3 | 4 => {
                    out.extend_from_slice(b"\x1b[");
                    for i in 0..self.below(6) {
                        if i > 0 {
                            out.push(b';');
                        }
                        out.extend_from_slice(self.below(300).to_string().as_bytes());
                    }
                    const FINALS: &[u8] = b"@ABCDEFGHJKLMPSTXZ`abcdefghlmnpqrstu";
                    out.push(FINALS[self.below(FINALS.len())]);
                }
                5 => out.extend_from_slice(
                    format!(
                        "\x1b[{};{};{}m",
                        [0, 1, 3, 4, 7, 9, 38, 48][self.below(8)],
                        2 + self.below(2) * 3,
                        self.below(256)
                    )
                    .as_bytes(),
                ),
                6 => out.extend_from_slice(
                    [
                        "\x1b[?1049h",
                        "\x1b[?1049l",
                        "\x1b[2J",
                        "\x1b[3J",
                        "\x1b[?25l",
                        "\x1b[?25h",
                        "\x1bc",
                        "\x1b[?1000h",
                        "\x1b[?1006h",
                        "\x1b[?1016h",
                        "\x1b[?2004h",
                        "\x1b[?1004h",
                        "\x1b[?2026h",
                        "\x1b[?2026l",
                    ][self.below(14)]
                    .as_bytes(),
                ),
                7 => out.extend_from_slice(
                    format!(
                        "\x1b]{};{}\x07",
                        [0, 2, 8, 9, 52, 133, 7][self.below(7)],
                        "ab;cd"
                    )
                    .as_bytes(),
                ),
                8 => out.extend_from_slice(
                    b"\x1b]133;A\x07$ \x1b]133;B\x07cmd\r\n\x1b]133;C\x07out\r\n\x1b]133;D;0\x07",
                ),
                9 => out.push(self.next() as u8),
                _ => out.extend_from_slice(b"line of text\r\n"),
            }
        }
        out
    }
}

#[test]
fn a_monkey_throwing_random_messages_and_random_output_does_not_hurt_the_window() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !have_display() {
        return;
    }
    let mut spec = Spec::new(LONG);
    spec.feed = true;
    spec.blink = true;
    spec.args = ["--tab", LONG, "--split", &format!("right={LONG}")]
        .map(String::from)
        .to_vec();
    let mut rig = Rig::start(spec);
    // A small clipboard: right clicks and paste keys do something with it.
    set_clipboard_text("clipboard text for the monkey\r\nsecond line");
    // Messages that carry client coordinates in lParam, and messages with flags in wParam.
    const MOUSE: &[u32] = &[
        0x0200, 0x0201, 0x0202, 0x0203, 0x0204, 0x0205, 0x0207, 0x0208, 0x020A, 0x020E,
    ];
    let before = rig.resources();
    let started = Instant::now();
    let total = scale(4000, 100_000);
    let mut sent = 0usize;
    let mut ended_by_itself = false;
    'storm: for seed in 1..=scale(2, 8) as u64 {
        let mut m = Monkey(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        for i in 0..total / scale(2, 8) {
            match m.below(100) {
                // Mouse: buttons, motion, wheels, with wild coordinates and flags.
                0..=39 => {
                    let msg = MOUSE[m.below(MOUSE.len())];
                    let wparam = if msg == 0x020A || msg == 0x020E {
                        ((m.below(65536) << 16) | (m.below(4) * 0x0008)) & 0xFFFF_FFFF
                    } else {
                        m.below(0x40)
                    };
                    rig.post(msg, wparam, lparam_xy(m.coord(), m.coord()));
                }
                // Keys: any virtual key (the bound ones open and close tabs and splits), the
                // message pairs as the keyboard sends them, with random scan codes and flags.
                40..=64 => {
                    let vk = m.below(256);
                    let flags = (m.next() as u32 & 0x00FF_0000 | 1) as isize;
                    rig.post(WM_KEYDOWN, vk, flags);
                    rig.post(WM_KEYUP, vk, flags | 3 << 30);
                }
                // Characters: any UTF-16 unit, halves of surrogate pairs included.
                65..=74 => {
                    let unit = match m.below(4) {
                        0 => 0xD800 + m.below(0x800),
                        1 => m.below(0x20),
                        _ => m.below(0x10000),
                    };
                    rig.post(WM_CHAR, unit, 1);
                }
                // Focus, capture and mouse-leave notifications, timers that nobody armed, sizes,
                // IME messages with arbitrary flags.
                75..=84 => {
                    let msg =
                        [WM_SETFOCUS, WM_KILLFOCUS, 0x0215, 0x001F, 0x02A3, 0x0113][m.below(6)];
                    rig.post(msg, m.below(8), 0);
                }
                85..=87 => {
                    rig.post(
                        WM_SIZE,
                        m.below(5),
                        lparam_xy(m.below(3000) as i32, m.below(2000) as i32),
                    );
                }
                88..=89 => {
                    let msg = [0x010D, 0x010E, 0x010F][m.below(3)];
                    rig.post(msg, m.below(0x10000), m.below(0x10000) as isize);
                }
                // Output to a random pane (some do not exist), random bytes and escape soup.
                _ => {
                    let n = 1 + m.below(200);
                    let bytes = m.output(n);
                    rig.feed(m.below(5), &bytes);
                }
            }
            sent += 1;
            if i % 200 == 0 {
                // Let the queue drain now and then, and check that the window is alive. (The
                // monkey presses the keys that close panes and tabs: it may close the last
                // one, and then the window ends by itself, with success.)
                rig.pump();
                if !rig.alive() {
                    ended_by_itself = true;
                    break 'storm;
                }
                if rig.ping().is_none() && rig.alive() {
                    rig.fail(&format!("seed {seed}: no answer after {i} messages"));
                }
            }
        }
        rig.assert_healthy(&format!("seed {seed}"));
    }
    eprintln!("monkey: {sent} messages in {:?}", started.elapsed());
    if ended_by_itself {
        eprintln!("monkey: closed the last pane, the window ended by itself");
        let status = rig.wait();
        assert!(
            status.success(),
            "the window ended with {status:?}: {:#?}",
            rig.seen
        );
        assert!(
            !rig.seen.iter().any(|l| l.contains("panicked")),
            "a panic was logged: {:#?}",
            rig.seen
        );
        return;
    }
    // Whatever tabs and panes the monkey left, closing the window ends it.
    let after = rig.resources();
    eprintln!(
        "monkey: private memory {} KB -> {} KB, threads {} -> {}",
        before.private_kb, after.private_kb, before.threads, after.threads
    );
    assert!(
        after.private_kb < before.private_kb + 400 * 1024,
        "memory ran away: {} KB -> {} KB",
        before.private_kb,
        after.private_kb
    );
    assert!(!rig.seen.iter().any(|l| l.contains("panicked")));
    let status = rig.close_and_wait();
    assert!(status.success(), "status: {status:?}");
}
