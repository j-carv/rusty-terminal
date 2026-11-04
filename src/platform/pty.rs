//! ConPTY pseudo console, child process and continuous reader thread.
//!
//! # Shutdown order (the ClosePseudoConsole deadlock)
//!
//! On Windows versions before 11 24H2, `ClosePseudoConsole` blocks until conhost has flushed
//! its final output into the output pipe, which only completes if somebody is reading that
//! pipe. Calling it from the only thread that reads (or from a thread that is waiting for the
//! reader) therefore hangs. `Drop` avoids this: the reader thread keeps draining the pipe the
//! whole time, and the order is
//!
//! 0. discard the output queue (`Receiver::discard`): the reader may be waiting for room in the
//!    bounded queue, and from here on it only drains the pipe and throws the data away;
//! 1. close the Job Object: `KILL_ON_JOB_CLOSE` kills the child and its descendants;
//! 2. `ClosePseudoConsole` while the reader is still draining (and discarding) output;
//! 3. wait for the reader to see EOF (conhost closed its pipe end) and join it, bounded by
//!    [`READER_JOIN_TIMEOUT`]; on timeout the thread and its pipe handle are leaked instead
//!    of hanging the UI;
//! 4. close the remaining handles (input pipe, output read end, process).
//!
//! # Input
//!
//! Writes to the child that may take a while (a large paste into a child that is not reading
//! would block the caller, the UI thread, in `WriteFile`) go through a queue to a writer thread,
//! started by the first such write; short writes go straight to the pipe until then. One queue
//! and one thread keep keystrokes, pastes and terminal replies in the order they were sent. A write error (the child is gone) ends the thread and makes later
//! [`Pty::write_input`] calls fail. Closing the pseudo console in `Drop` breaks the pipe, which
//! frees a writer stuck on a child that never read; the wait for it is bounded
//! ([`WRITER_JOIN_TIMEOUT`]) and a writer that does not come back is left behind with its handle.
//!
//! # Standard handles
//!
//! The child is created with `bInheritHandles = FALSE` and `STARTF_USESTDHANDLES` with NULL
//! `hStd*`. Without that flag the child takes this process's standard handles, and then its
//! output never reaches the pseudo console whenever we are started with redirected stdio (the
//! test harness, CI, `rterm --headless` under a pipe): the text goes to the redirected stdout
//! instead. The NULL handles are what a GUI-subsystem `rterm.exe` (no standard handles) already
//! passes, and that case is the one that works, so the child is always set up that way.
//! The pipe ends handed to `CreatePseudoConsole` are non-inheritable (`CreatePipe` with no
//! attributes), and each one is closed here right after the child is created.

use crate::core::chan::{self as mpsc, Receiver, RecvTimeoutError};
use crate::sys::kernel32::{self as k32, Coord, Handle, Hpcon};
use crate::sys::{last_error, to_wide, OwnedHandle};
use std::ffi::{c_void, OsString};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// Called by the reader thread after each chunk is queued (and once more at end of output),
/// and by a second thread when the child process exits (on Windows the output pipe does not
/// reach EOF at that moment, so output alone cannot tell). A GUI uses it to wake its message
/// loop (e.g. `PostMessage`).
pub type Notifier = Box<dyn Fn() + Send>;

type SharedNotifier = Arc<Mutex<Notifier>>;

fn call_notifier(n: &Option<SharedNotifier>) {
    if let Some(f) = n.as_ref().and_then(|n| n.lock().ok()) {
        f();
    }
}

/// Upper bound on waiting for the reader thread at shutdown.
const READER_JOIN_TIMEOUT: Duration = Duration::from_secs(5);
/// Upper bound on waiting for the writer thread at shutdown (it is freed by the pipe breaking).
const WRITER_JOIN_TIMEOUT: Duration = Duration::from_secs(1);
const READ_CHUNK: usize = 16 * 1024;
/// Chunks the reader may have queued before it waits for the UI thread (backpressure): the
/// pipe then fills, conhost blocks and so does the child. 64 chunks hold at most 1 MiB.
const OUTPUT_QUEUE_CHUNKS: usize = 64;

/// What to start in a pseudo console.
#[derive(Debug, Clone, Copy)]
pub struct SpawnSpec<'a> {
    /// Command line of the child.
    pub cmdline: &'a str,
    /// Directory the child starts in (this process's directory when `None`).
    pub cwd: Option<&'a Path>,
    /// Folder put in front of the child's `PATH` (the rest of the environment is inherited).
    pub path_prefix: Option<&'a Path>,
}

/// `PATH` with `prefix` in front; an entry that already is `prefix` (compared without regard
/// to case or a trailing backslash) moves to the front instead of appearing twice.
pub fn path_with_prefix(old: &str, prefix: &str) -> String {
    let same = |entry: &str| {
        entry
            .trim_end_matches('\\')
            .eq_ignore_ascii_case(prefix.trim_end_matches('\\'))
    };
    let rest = old
        .split(';')
        .filter(|entry| !entry.is_empty() && !same(entry));
    std::iter::once(prefix)
        .chain(rest)
        .collect::<Vec<_>>()
        .join(";")
}

/// Whether the sessions started from now on are told that inline images work (the
/// `RUSTY_GRAPHICS` variable, which `rusty-config` reads before it asks the terminal anything).
/// Follows `[graphics] enabled`; set with [`set_graphics_env`].
static GRAPHICS_ENV: AtomicBool = AtomicBool::new(true);

/// Sets what `RUSTY_GRAPHICS` says in the sessions started after this call.
pub fn set_graphics_env(on: bool) {
    GRAPHICS_ENV.store(on, Ordering::Relaxed);
}

/// The environment block of this process (UTF-16, `name=value` strings each ended by a NUL, the
/// whole block ended by one more). With `prefix`, that folder goes in front of `Path` (`Path` is
/// added when the process has none). `RUSTY_GRAPHICS` is always set to `1` or `0`.
fn env_block(
    vars: impl Iterator<Item = (OsString, OsString)>,
    prefix: Option<&Path>,
    graphics: bool,
) -> Vec<u16> {
    let prefix = prefix.map(|p| p.display().to_string());
    let mut block = Vec::new();
    let mut seen_path = false;
    for (name, value) in vars {
        if name
            .to_string_lossy()
            .eq_ignore_ascii_case("rusty_graphics")
        {
            continue;
        }
        block.extend(name.encode_wide());
        block.push(u16::from(b'='));
        match &prefix {
            Some(prefix) if name.to_string_lossy().eq_ignore_ascii_case("path") => {
                seen_path = true;
                let joined = path_with_prefix(&value.to_string_lossy(), prefix);
                block.extend(joined.encode_utf16());
            }
            _ => block.extend(value.encode_wide()),
        }
        block.push(0);
    }
    if let Some(prefix) = prefix.filter(|_| !seen_path) {
        block.extend("Path=".encode_utf16());
        block.extend(prefix.encode_utf16());
        block.push(0);
    }
    block.extend(format!("RUSTY_GRAPHICS={}", u8::from(graphics)).encode_utf16());
    block.push(0);
    block.push(0);
    block
}

/// A running ConPTY session: pseudo console, child process and reader thread.
pub struct Pty {
    console: Option<Hpcon>,
    input: Option<OwnedHandle>,
    /// The writer thread, started by the first write that may not be done on the spot.
    writer: Mutex<Option<Writer>>,
    /// A write failed: the child is gone.
    input_broken: Arc<AtomicBool>,
    output_read: Option<OwnedHandle>,
    process: OwnedHandle,
    job: Option<OwnedHandle>,
    pid: u32,
    rx: Receiver<Vec<u8>>,
    reader: Option<JoinHandle<()>>,
    /// Waits for the child to exit and calls the notifier (only when there is one).
    exit_waiter: Option<JoinHandle<()>>,
}

// SAFETY: `Hpcon` is an opaque kernel-side token, only touched by methods that take
// `&self`/`&mut self`; every other field is Send.
unsafe impl Send for Pty {}

fn coord(cols: u16, rows: u16) -> Coord {
    Coord {
        x: cols.min(i16::MAX as u16) as i16,
        y: rows.min(i16::MAX as u16) as i16,
    }
}

fn gone() -> io::Error {
    io::Error::from(io::ErrorKind::BrokenPipe)
}

fn check_hresult(hr: k32::Hresult) -> io::Result<()> {
    if hr < 0 {
        Err(io::Error::from_raw_os_error(hr))
    } else {
        Ok(())
    }
}

fn pipe() -> io::Result<(OwnedHandle, OwnedHandle)> {
    let (mut r, mut w): (Handle, Handle) = (null_mut(), null_mut());
    // SAFETY: `r` and `w` are live out-pointers; null attributes means a non-inheritable pipe.
    if unsafe { k32::CreatePipe(&mut r, &mut w, null(), 0) } == 0 {
        return Err(last_error());
    }
    // SAFETY: CreatePipe succeeded, so both are fresh handles that only we own.
    Ok(unsafe { (OwnedHandle::from_raw(r), OwnedHandle::from_raw(w)) })
}

/// Owns a pseudo console until it is handed to the `Pty` (closes it on early error returns).
struct ConsoleGuard(Option<Hpcon>);

impl ConsoleGuard {
    fn release(mut self) -> Hpcon {
        self.0.take().expect("console already released")
    }
}

impl Drop for ConsoleGuard {
    fn drop(&mut self) {
        if let Some(c) = self.0.take() {
            close_console(c);
        }
    }
}

fn close_console(console: Hpcon) {
    // SAFETY: `console` came from a successful CreatePseudoConsole and is closed once.
    unsafe { k32::ClosePseudoConsole(console) };
}

/// Job Object that kills every process in it when its last handle closes.
fn kill_on_close_job() -> io::Result<OwnedHandle> {
    // SAFETY: null attributes/name request an unnamed job with default security.
    let raw = unsafe { k32::CreateJobObjectW(null(), null()) };
    if raw.is_null() {
        return Err(last_error());
    }
    // SAFETY: CreateJobObjectW returned a fresh handle that only we own.
    let job = unsafe { OwnedHandle::from_raw(raw) };
    // SAFETY: all-zero is a valid bit pattern for this plain-integer struct.
    let mut info: k32::JobObjectExtendedLimitInformation = unsafe { std::mem::zeroed() };
    info.basic.limit_flags = k32::JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: `info` is a live, correctly laid out JOBOBJECT_EXTENDED_LIMIT_INFORMATION
    // and the length passed is its size.
    let ok = unsafe {
        k32::SetInformationJobObject(
            job.as_raw(),
            k32::JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS,
            (&raw const info).cast(),
            size_of_val(&info) as u32,
        )
    };
    if ok == 0 {
        return Err(last_error());
    }
    Ok(job)
}

/// Creates the child attached to `console`, suspended. Returns (process, main thread, pid).
fn create_child(
    cmdline: &str,
    cwd: Option<&Path>,
    env: Option<&[u16]>,
    console: Hpcon,
) -> io::Result<(OwnedHandle, OwnedHandle, u32)> {
    let mut size = 0usize;
    // SAFETY: a null list asks for the required size, which is written to `size` (the call is
    // documented to fail with ERROR_INSUFFICIENT_BUFFER in that case).
    unsafe { k32::InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut size) };
    // u64 elements give the 8-byte alignment the list requires.
    let mut storage = vec![0u64; size.div_ceil(8).max(1)];
    let list: *mut c_void = storage.as_mut_ptr().cast();
    // SAFETY: `list` points to at least `size` writable, 8-aligned bytes.
    if unsafe { k32::InitializeProcThreadAttributeList(list, 1, 0, &mut size) } == 0 {
        return Err(last_error());
    }
    let result = spawn_in_list(cmdline, (cwd, env), console, list);
    // SAFETY: `list` was initialized above and is not used after this call.
    unsafe { k32::DeleteProcThreadAttributeList(list) };
    result
}

fn spawn_in_list(
    cmdline: &str,
    (cwd, env): (Option<&Path>, Option<&[u16]>),
    console: Hpcon,
    list: *mut c_void,
) -> io::Result<(OwnedHandle, OwnedHandle, u32)> {
    // SAFETY: `list` is an initialized attribute list with room for one attribute; for
    // PSEUDOCONSOLE the value is the HPCON itself and the size is that of an HPCON.
    let ok = unsafe {
        k32::UpdateProcThreadAttribute(
            list,
            0,
            k32::PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE,
            console,
            size_of::<Hpcon>(),
            null_mut(),
            null_mut(),
        )
    };
    if ok == 0 {
        return Err(last_error());
    }
    // CreateProcessW may modify the command line buffer, so it must be mutable.
    let mut cmd = to_wide(cmdline);
    // The child's working directory: ours when none is given.
    let cwd = cwd.map(|dir| to_wide(&dir.display().to_string()));
    // SAFETY: all-zero is valid for these plain structs (null pointers, zero integers).
    let mut si: k32::StartupInfoExW = unsafe { std::mem::zeroed() };
    si.startup_info.cb = size_of::<k32::StartupInfoExW>() as u32;
    // STARTF_USESTDHANDLES with all three handles NULL: the child gets NO standard handles from
    // us, and conhost fills them with the pseudo console. Without this flag the child takes the
    // standard handles of THIS process (we are a redirected child in tests and CI), so its
    // output bypasses the pseudo console (see the module docs, "Standard handles").
    si.startup_info.flags = k32::STARTF_USESTDHANDLES;
    si.attribute_list = list;
    // SAFETY: as above.
    let mut pi: k32::ProcessInformation = unsafe { std::mem::zeroed() };
    // SAFETY: `cmd` is a mutable NUL-terminated UTF-16 buffer; `si` is a valid
    // STARTUPINFOEXW (its `cb` says so, and EXTENDED_STARTUPINFO_PRESENT is set) whose
    // attribute list outlives the call; `pi` is a live out-structure; `cwd`, when given,
    // is a NUL-terminated UTF-16 path that outlives the call; `env`, when given, is a UTF-16
    // environment block (name=value strings, each NUL-terminated, the block ended by one more
    // NUL) that outlives the call, flagged by CREATE_UNICODE_ENVIRONMENT. No handle is
    // inherited (bInheritHandles FALSE) and the std handles are NULL (STARTF_USESTDHANDLES,
    // see the module docs). Suspended so the job assignment happens before the child runs.
    let ok = unsafe {
        k32::CreateProcessW(
            null(),
            cmd.as_mut_ptr(),
            null(),
            null(),
            0,
            k32::EXTENDED_STARTUPINFO_PRESENT
                | k32::CREATE_SUSPENDED
                | if env.is_some() {
                    k32::CREATE_UNICODE_ENVIRONMENT
                } else {
                    0
                },
            env.map_or(null(), |block| block.as_ptr().cast()),
            cwd.as_ref().map_or(null(), |dir| dir.as_ptr()),
            &mut si.startup_info,
            &mut pi,
        )
    };
    if ok == 0 {
        return Err(last_error());
    }
    // SAFETY: CreateProcessW succeeded; both handles are fresh and only we own them.
    unsafe {
        Ok((
            OwnedHandle::from_raw(pi.process),
            OwnedHandle::from_raw(pi.thread),
            pi.process_id,
        ))
    }
}

/// Blocking read loop: drains the output pipe until EOF/error, queueing chunks.
fn read_loop(pipe: Handle, tx: mpsc::Sender<Vec<u8>>, notifier: Option<SharedNotifier>) {
    let mut buf = vec![0u8; READ_CHUNK];
    loop {
        let mut n = 0u32;
        // SAFETY: `buf` is a live writable buffer of READ_CHUNK bytes, `n` a live u32; the
        // pipe handle stays open until this thread is joined or deliberately leaked.
        let ok = unsafe {
            k32::ReadFile(
                pipe,
                buf.as_mut_ptr().cast(),
                buf.len() as u32,
                &mut n,
                null_mut(),
            )
        };
        if ok == 0 || n == 0 {
            break;
        }
        // A closed receiver is not an error: keep draining so ClosePseudoConsole can finish.
        if tx.send(buf[..n as usize].to_vec()).is_ok() {
            call_notifier(&notifier);
        }
    }
    drop(tx);
    call_notifier(&notifier);
}

/// The writer thread of a session: the queue it reads, the thread, and a channel that
/// disconnects when the thread ends.
struct Writer {
    tx: mpsc::Sender<Input>,
    thread: JoinHandle<()>,
    done: Receiver<()>,
}

/// While no writer thread exists, writes up to this many bytes go straight to the pipe (a few
/// keys or a terminal reply fit in the empty pipe, so the write cannot wait). A bigger one starts
/// the thread, and every write after it goes through it, to keep the order. Idle sessions, and
/// most sessions for ever, never pay for a thread (about 1 MB of private memory under Wine).
const DIRECT_WRITE_MAX: usize = 1024;

/// One entry of the input queue.
enum Input {
    /// Bytes to send now.
    Bytes(Vec<u8>),
    /// Bytes that another thread is still producing (a paste whose clipboard is being read): the
    /// writer waits for them, so what is typed after them stays behind them.
    Later(Receiver<Vec<u8>>),
}

/// Longest the writer waits for the bytes of an [`Input::Later`] (a clipboard owner that never
/// answers must not hold the keyboard back for ever).
const LATER_LIMIT: Duration = Duration::from_secs(10);

/// Writes all of `data` to the pipe `handle`. False when the pipe is broken.
fn write_all(handle: Handle, data: &[u8]) -> bool {
    let mut rest = data;
    while !rest.is_empty() {
        let mut n = 0u32;
        let len = rest.len().min(u32::MAX as usize) as u32;
        // SAFETY: `rest` is a live buffer of at least `len` bytes; `n` a live u32; the input
        // handle stays open until this thread is joined or deliberately leaked.
        let ok = unsafe { k32::WriteFile(handle, rest.as_ptr().cast(), len, &mut n, null_mut()) };
        if ok == 0 || n == 0 {
            return false;
        }
        rest = &rest[n as usize..];
    }
    true
}

/// The writer thread: sends what the queue holds to the child, in order, until the queue is
/// closed or a write fails. `_done` disconnects when the thread ends. `broken` is also set by
/// `Drop`, which stops the wait for a [`Input::Later`].
fn write_loop(pipe: Handle, rx: Receiver<Input>, broken: Arc<AtomicBool>, _done: mpsc::Sender<()>) {
    while let Ok(item) = rx.recv() {
        let data = match item {
            Input::Bytes(data) => data,
            Input::Later(later) => wait_for(&later, &broken),
        };
        if !data.is_empty() && !write_all(pipe, &data) {
            broken.store(true, Ordering::Release);
            break;
        }
    }
}

/// The bytes of `later`, or nothing when they do not come in [`LATER_LIMIT`] or the session
/// closes first.
fn wait_for(later: &Receiver<Vec<u8>>, closing: &AtomicBool) -> Vec<u8> {
    let slice = Duration::from_millis(100);
    let mut waited = Duration::ZERO;
    while waited < LATER_LIMIT && !closing.load(Ordering::Acquire) {
        match later.recv_timeout(slice) {
            Ok(data) => return data,
            Err(RecvTimeoutError::Timeout) => waited += slice,
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    Vec::new()
}

impl Pty {
    /// Starts `cmdline` (e.g. `cmd.exe`) in a new `cols` x `rows` pseudo console.
    pub fn spawn(cmdline: &str, cols: u16, rows: u16) -> io::Result<Pty> {
        Self::spawn_with_notifier(cmdline, cols, rows, None)
    }

    /// Like [`Pty::spawn`], with a callback invoked on the reader thread after each chunk is
    /// queued and once when the output ends.
    pub fn spawn_with_notifier(
        cmdline: &str,
        cols: u16,
        rows: u16,
        notify: Option<Notifier>,
    ) -> io::Result<Pty> {
        Self::spawn_in(cmdline, None, cols, rows, notify)
    }

    /// Like [`Pty::spawn_with_notifier`], with the child starting in directory `cwd` (this
    /// process's directory when `None`).
    pub fn spawn_in(
        cmdline: &str,
        cwd: Option<&Path>,
        cols: u16,
        rows: u16,
        notify: Option<Notifier>,
    ) -> io::Result<Pty> {
        let spec = SpawnSpec {
            cmdline,
            cwd,
            path_prefix: None,
        };
        Self::spawn_with(&spec, cols, rows, notify)
    }

    /// Starts `spec` in a new `cols` x `rows` pseudo console (see [`Pty::spawn_with_notifier`]
    /// for `notify`).
    pub fn spawn_with(
        spec: &SpawnSpec,
        cols: u16,
        rows: u16,
        notify: Option<Notifier>,
    ) -> io::Result<Pty> {
        let env = env_block(
            std::env::vars_os(),
            spec.path_prefix,
            GRAPHICS_ENV.load(Ordering::Relaxed),
        );
        let (in_read, in_write) = pipe()?;
        let (out_read, out_write) = pipe()?;
        let mut raw: Hpcon = null_mut();
        // SAFETY: both pipe ends are valid for the duration of the call (conhost duplicates
        // them); `raw` is a live out-pointer.
        let hr = unsafe {
            k32::CreatePseudoConsole(
                coord(cols, rows),
                in_read.as_raw(),
                out_write.as_raw(),
                0,
                &mut raw,
            )
        };
        check_hresult(hr)?;
        let console = ConsoleGuard(Some(raw));
        let job = kill_on_close_job()?;
        let (process, thread, pid) =
            create_child(spec.cmdline, spec.cwd, Some(env.as_slice()), raw)?;
        // SAFETY: valid job and (still suspended) process handles.
        if unsafe { k32::AssignProcessToJobObject(job.as_raw(), process.as_raw()) } == 0 {
            let err = last_error();
            // SAFETY: valid process handle. Not in the job, so it must be killed by hand.
            unsafe { k32::TerminateProcess(process.as_raw(), 1) };
            return Err(err);
        }
        // SAFETY: valid handle to the child's suspended main thread.
        unsafe { k32::ResumeThread(thread.as_raw()) };
        drop(thread);
        // The PTY-side pipe ends belong to conhost now; closing ours is what lets the output
        // pipe report EOF once the pseudo console is closed.
        drop(in_read);
        drop(out_write);

        let notifier: Option<SharedNotifier> = notify.map(|n| Arc::new(Mutex::new(n)));
        let (tx, rx) = mpsc::bounded(OUTPUT_QUEUE_CHUNKS);
        let pipe_handle = out_read.as_raw() as usize;
        let reader_notifier = notifier.clone();
        let reader = std::thread::Builder::new()
            .name("pty-reader".into())
            .spawn(move || read_loop(pipe_handle as Handle, tx, reader_notifier))?;
        let input_broken = Arc::new(AtomicBool::new(false));
        let exit_waiter = match notifier {
            Some(n) => {
                let process_handle = process.as_raw() as usize;
                Some(
                    std::thread::Builder::new()
                        .name("pty-exit".into())
                        .spawn(move || {
                            // SAFETY: `Drop for Pty` joins this thread (bounded) before the
                            // process handle is closed.
                            unsafe {
                                k32::WaitForSingleObject(process_handle as Handle, k32::INFINITE)
                            };
                            call_notifier(&Some(n));
                        })?,
                )
            }
            None => None,
        };
        Ok(Pty {
            console: Some(console.release()),
            input: Some(in_write),
            writer: Mutex::new(None),
            input_broken,
            output_read: Some(out_read),
            process,
            job: Some(job),
            pid,
            rx,
            reader: Some(reader),
            exit_waiter,
        })
    }

    /// Chunks of raw terminal output, in order. `Disconnected` means the output ended.
    pub fn output(&self) -> &Receiver<Vec<u8>> {
        &self.rx
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// Sends `data` to the child's input, after everything sent before. Short data goes straight
    /// to the pipe unless a writer thread exists; the rest is queued for the thread (see
    /// [`DIRECT_WRITE_MAX`]). Fails once the child is gone (a write failed, or the session is
    /// closing).
    pub fn write_input(&self, data: &[u8]) -> io::Result<()> {
        if data.is_empty() {
            return Ok(());
        }
        let mut slot = self.writer.lock().unwrap_or_else(|e| e.into_inner());
        if slot.is_none() && data.len() <= DIRECT_WRITE_MAX {
            let pipe = self.input_pipe()?;
            return if write_all(pipe, data) {
                Ok(())
            } else {
                self.input_broken.store(true, Ordering::Release);
                Err(gone())
            };
        }
        self.writer_in(&mut slot)?
            .tx
            .send(Input::Bytes(data.to_vec()))
            .map_err(|_| gone())
    }

    /// Queues the bytes that will arrive on `later` (a paste being read from the clipboard on
    /// another thread): the writer sends them when they come, before anything queued after.
    pub fn write_input_later(&self, later: Receiver<Vec<u8>>) -> io::Result<()> {
        let mut slot = self.writer.lock().unwrap_or_else(|e| e.into_inner());
        self.writer_in(&mut slot)?
            .tx
            .send(Input::Later(later))
            .map_err(|_| gone())
    }

    /// The input pipe, while the child is there to read it.
    fn input_pipe(&self) -> io::Result<Handle> {
        match &self.input {
            Some(h) if !self.input_broken.load(Ordering::Acquire) => Ok(h.as_raw()),
            _ => Err(gone()),
        }
    }

    /// The writer thread in `slot`, started now if this is the first need of it.
    fn writer_in<'a>(&self, slot: &'a mut Option<Writer>) -> io::Result<&'a Writer> {
        if slot.is_none() {
            let pipe = self.input_pipe()? as usize;
            let (tx, rx) = mpsc::channel();
            let (done_tx, done) = mpsc::channel();
            let broken = self.input_broken.clone();
            let thread = std::thread::Builder::new()
                .name("pty-writer".into())
                .spawn(move || write_loop(pipe as Handle, rx, broken, done_tx))?;
            *slot = Some(Writer { tx, thread, done });
        }
        slot.as_ref().ok_or_else(gone)
    }

    /// Resizes the pseudo console (call on every layout change).
    pub fn resize(&self, cols: u16, rows: u16) -> io::Result<()> {
        let console = self.console.expect("console closed only in Drop");
        // SAFETY: `console` is a live HPCON owned by `self`.
        check_hresult(unsafe { k32::ResizePseudoConsole(console, coord(cols, rows)) })
    }

    /// Waits up to `timeout` for the child to exit; true if it has exited.
    pub fn wait_exit(&self, timeout: Duration) -> bool {
        let ms = timeout.as_millis().min((k32::INFINITE - 1) as u128) as u32;
        // SAFETY: valid process handle owned by `self`.
        unsafe { k32::WaitForSingleObject(self.process.as_raw(), ms) == k32::WAIT_OBJECT_0 }
    }

    /// Exit code of the child, or `None` while it is still running.
    pub fn exit_code(&self) -> Option<u32> {
        let mut code = 0u32;
        // SAFETY: valid process handle; `code` is a live u32.
        let ok = unsafe { k32::GetExitCodeProcess(self.process.as_raw(), &mut code) };
        // 259 = STILL_ACTIVE.
        (ok != 0 && code != 259).then_some(code)
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        // 0. Output is thrown away from here on: the reader may be waiting for room in the queue
        // (backpressure), and the pseudo console cannot close until the reader has drained the
        // pipe (see the module docs).
        self.rx.discard();
        // 1. Kills the child tree (and nothing else is needed to stop it).
        drop(self.job.take());
        // The exit waiter wakes up as soon as the child is dead; if it somehow does not, it
        // is left behind rather than hanging the UI.
        if let Some(h) = self.exit_waiter.take() {
            if self.wait_exit(READER_JOIN_TIMEOUT) {
                let _ = h.join();
            }
        }
        // 2. Reader is still draining while conhost shuts down.
        if let Some(console) = self.console.take() {
            close_console(console);
        }
        // 2b. No more input: the writer ends with its queue, or when conhost's exit broke the
        // pipe under a write. If it does not come back it is left behind with the handle.
        self.input_broken.store(true, Ordering::Release);
        let writer = self
            .writer
            .get_mut()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some(Writer { tx, thread, done }) = writer {
            drop(tx);
            match done.recv_timeout(WRITER_JOIN_TIMEOUT) {
                Err(RecvTimeoutError::Timeout) => {
                    self.input.take().map(OwnedHandle::into_raw);
                }
                _ => {
                    let _ = thread.join();
                }
            }
        }
        // 3. Wait for EOF (sender dropped), discarding unread output meanwhile.
        let mut joined = false;
        loop {
            match self.rx.recv_timeout(READER_JOIN_TIMEOUT) {
                Ok(_) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    joined = true;
                    break;
                }
                Err(RecvTimeoutError::Timeout) => break,
            }
        }
        match self.reader.take() {
            Some(h) if joined => {
                let _ = h.join();
            }
            // Reader still blocked: leak it and its pipe handle rather than hang or close
            // a handle another thread is inside ReadFile on.
            _ => {
                if let Some(h) = self.output_read.take() {
                    h.into_raw();
                }
            }
        }
        // 4. Remaining handles (input, output_read, process) close via their own Drop.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block_strings(block: &[u16]) -> Vec<String> {
        block
            .split(|&u| u == 0)
            .filter(|s| !s.is_empty())
            .map(String::from_utf16_lossy)
            .collect()
    }

    fn var(name: &str, value: &str) -> (OsString, OsString) {
        (OsString::from(name), OsString::from(value))
    }

    #[test]
    fn the_prefix_goes_first_and_never_twice() {
        assert_eq!(
            path_with_prefix(r"C:\a;C:\b", r"C:\Rusty\bin"),
            r"C:\Rusty\bin;C:\a;C:\b"
        );
        assert_eq!(
            path_with_prefix(r"C:\a;c:\rusty\BIN\;C:\b;;", r"C:\Rusty\bin"),
            r"C:\Rusty\bin;C:\a;C:\b"
        );
        assert_eq!(path_with_prefix("", r"C:\Rusty\bin"), r"C:\Rusty\bin");
    }

    #[test]
    fn the_environment_block_is_inherited_with_a_new_path() {
        let vars = vec![var("A", "1"), var("PATH", r"C:\x"), var("=C:", r"C:\dir")];
        let block = env_block(vars.into_iter(), Some(Path::new(r"C:\Rusty\bin")), true);
        assert_eq!(block.last(), Some(&0));
        assert_eq!(block[block.len() - 2], 0, "ends with a double NUL");
        assert_eq!(
            block_strings(&block),
            [
                "A=1",
                r"PATH=C:\Rusty\bin;C:\x",
                r"=C:=C:\dir",
                "RUSTY_GRAPHICS=1"
            ]
        );
        // No Path at all: one is made.
        let block = env_block(
            vec![var("A", "1")].into_iter(),
            Some(Path::new(r"C:\Rusty\bin")),
            true,
        );
        assert_eq!(
            block_strings(&block),
            ["A=1", r"Path=C:\Rusty\bin", "RUSTY_GRAPHICS=1"]
        );
        // Any spelling of the name counts as Path.
        let block = env_block(
            vec![var("Path", "z")].into_iter(),
            Some(Path::new("p")),
            true,
        );
        assert_eq!(block_strings(&block), ["Path=p;z", "RUSTY_GRAPHICS=1"]);
    }

    #[test]
    fn without_a_prefix_the_path_is_left_alone_and_graphics_says_off() {
        let vars = vec![var("Path", r"C:\x"), var("rusty_graphics", "1")];
        let block = env_block(vars.into_iter(), None, false);
        assert_eq!(block_strings(&block), [r"Path=C:\x", "RUSTY_GRAPHICS=0"]);
        let block = env_block(vec![var("A", "1")].into_iter(), None, true);
        assert_eq!(block_strings(&block), ["A=1", "RUSTY_GRAPHICS=1"]);
    }

    /// Reads exactly `n` bytes from the pipe end `handle`.
    fn read_exact(handle: Handle, n: usize) -> Vec<u8> {
        let mut got = Vec::new();
        while got.len() < n {
            let mut buf = [0u8; 64];
            let mut read = 0u32;
            // SAFETY: `buf` is a live buffer of 64 bytes and `read` a live u32.
            let ok = unsafe {
                k32::ReadFile(handle, buf.as_mut_ptr().cast(), 64, &mut read, null_mut())
            };
            assert!(ok != 0 && read > 0, "the pipe ended after {got:?}");
            got.extend_from_slice(&buf[..read as usize]);
        }
        got
    }

    #[test]
    fn the_writer_keeps_the_order_and_holds_input_behind_a_pending_paste() {
        let (read, write) = pipe().unwrap();
        let (tx, rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel::<()>();
        let broken = Arc::new(AtomicBool::new(false));
        let handle = write.as_raw() as usize;
        let writer = std::thread::spawn(move || write_loop(handle as Handle, rx, broken, done_tx));
        let (later_tx, later_rx) = mpsc::channel();
        tx.send(Input::Bytes(b"a".to_vec())).unwrap();
        tx.send(Input::Later(later_rx)).unwrap();
        tx.send(Input::Bytes(b"c".to_vec())).unwrap();
        // The paste is still being read: "c" must wait for it.
        std::thread::sleep(Duration::from_millis(100));
        later_tx.send(b"b".to_vec()).unwrap();
        assert_eq!(read_exact(read.as_raw(), 3), b"abc");
        drop(tx);
        writer.join().unwrap();
        assert_eq!(
            done_rx.recv_timeout(Duration::from_secs(1)),
            Err(RecvTimeoutError::Disconnected)
        );
    }

    #[test]
    fn a_paste_that_never_comes_is_given_up_when_the_session_closes() {
        let (read, write) = pipe().unwrap();
        let (tx, rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel::<()>();
        let broken = Arc::new(AtomicBool::new(false));
        let handle = write.as_raw() as usize;
        let flag = broken.clone();
        let writer = std::thread::spawn(move || write_loop(handle as Handle, rx, flag, done_tx));
        let (_later_tx, later_rx) = mpsc::channel::<Vec<u8>>();
        tx.send(Input::Later(later_rx)).unwrap();
        tx.send(Input::Bytes(b"z".to_vec())).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        // What `Drop` does: flag and close the queue.
        broken.store(true, Ordering::Release);
        drop(tx);
        assert_eq!(
            done_rx.recv_timeout(Duration::from_secs(2)),
            Err(RecvTimeoutError::Disconnected)
        );
        writer.join().unwrap();
        drop((read, write));
    }
}
