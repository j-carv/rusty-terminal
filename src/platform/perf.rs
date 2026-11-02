//! Opt-in performance logs, read once at start-up. With the variables unset every hook below
//! is one relaxed atomic load.
//!
//! * `RTERM_STARTUP_LOG=1`: the time from the entry of `main` to the first `WM_PAINT` that
//!   blits the window, with a mark for each phase of the start-up, on stderr:
//!   `rterm: startup mark <name> <us>`, `rterm: startup first-frame <us> process-age <us>`
//!   (the second number also counts the time since the process was created: loader, runtime
//!   start) and, after the first PTY output has been painted,
//!   `rterm: startup first-output-frame <us>`.
//! * `RTERM_PERF_LOG=1`: counters of the run, printed once when the window closes (`rterm:
//!   perf ...`): bytes fed to the terminal and the longest time spent in one `WM_PTY`, paints
//!   and the longest gap between two paints while output was arriving, the messages the loop
//!   dispatched per second (so a test can see that an idle window gets none) and the CPU time
//!   and working set of the process.
//!
//! Only the UI thread calls these functions (the counters sit in a thread-local).

use crate::sys::kernel32;
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering::Relaxed};

static STARTUP: AtomicBool = AtomicBool::new(false);
static STATS: AtomicBool = AtomicBool::new(false);
/// Tick of the entry of `main`, and the ticks per second.
static T0: AtomicI64 = AtomicI64::new(0);
static FREQ: AtomicI64 = AtomicI64::new(1);
/// Microseconds between the creation of the process and `init`.
static AGE_US: AtomicI64 = AtomicI64::new(0);

/// `RTERM_FEED_SLICE_US` (a test knob read with the other variables): the time limit of one
/// `WM_PTY`, so that a slow flood can be made to exercise the "yield to input" path. 0 = unset.
static SLICE_US: AtomicI64 = AtomicI64::new(0);

/// The undocumented message of the timers the system keeps for a window (caret blink, menus).
const WM_SYSTIMER: u32 = 0x0118;

/// Seconds of per-second message counts kept.
const SECONDS: usize = 16;

#[derive(Default)]
struct Run {
    marks: Vec<(&'static str, i64)>,
    first_paint_done: bool,
    output_seen: bool,
    first_output_done: bool,
    bytes: u64,
    first_feed: i64,
    last_feed: i64,
    pty_msgs: u32,
    pty_max: i64,
    pty_total: i64,
    paints: u32,
    paint_max: i64,
    paint_total: i64,
    last_paint: i64,
    fed_since_paint: bool,
    gap_max: i64,
    msgs: [u32; SECONDS],
    timers: u32,
    /// `WM_SYSTIMER` messages (the system's own timer: caret, menus; Wine sends some to every
    /// window), counted apart: they are not ours.
    system_timers: u32,
    /// Which messages came from the fourth second on (`(message, count)`), for the idle check.
    late_msgs: Vec<(u32, u32)>,
    /// The longest a key or mouse message waited in the queue, in milliseconds.
    input_wait_max: u32,
}

thread_local! {
    static RUN: RefCell<Run> = RefCell::new(Run::default());
}

fn ticks() -> i64 {
    let mut t = 0i64;
    // SAFETY: `t` is a live i64; the call cannot fail on Windows XP and later.
    unsafe { kernel32::QueryPerformanceCounter(&mut t) };
    t
}

/// Time of `t` ticks, in microseconds.
fn us(t: i64) -> i64 {
    (t as i128 * 1_000_000 / FREQ.load(Relaxed).max(1) as i128) as i64
}

/// Reads the variables. Called first thing in `main`.
pub fn init() {
    if let Some(us) = std::env::var("RTERM_FEED_SLICE_US")
        .ok()
        .and_then(|v| v.parse::<i64>().ok())
    {
        SLICE_US.store(us.max(1), Relaxed);
    }
    let on = |name: &str| std::env::var_os(name).is_some_and(|v| v == "1");
    let (startup, stats) = (on("RTERM_STARTUP_LOG"), on("RTERM_PERF_LOG"));
    if !startup && !stats {
        return;
    }
    let mut hz = 0i64;
    // SAFETY: `hz` is a live i64; the call cannot fail on Windows XP and later.
    unsafe { kernel32::QueryPerformanceFrequency(&mut hz) };
    FREQ.store(hz.max(1), Relaxed);
    T0.store(ticks(), Relaxed);
    AGE_US.store(process_age_us(), Relaxed);
    STARTUP.store(startup, Relaxed);
    STATS.store(stats, Relaxed);
}

/// Microseconds since the process was created (loader and runtime start-up included).
fn process_age_us() -> i64 {
    let (mut created, mut ignored, mut now) = (0u64, 0u64, 0u64);
    // SAFETY: live u64 out-values (a FILETIME has the same layout) and the current process
    // pseudo-handle.
    let ok = unsafe {
        let ok = kernel32::GetProcessTimes(
            kernel32::GetCurrentProcess(),
            &mut created,
            &mut ignored,
            &mut ignored,
            &mut ignored,
        );
        kernel32::GetSystemTimeAsFileTime(&mut now);
        ok
    };
    if ok == 0 || now < created {
        return 0;
    }
    ((now - created) / 10) as i64
}

/// CPU time (user + kernel) of the process, in milliseconds.
fn cpu_ms() -> u64 {
    let (mut created, mut exited, mut kernel, mut user) = (0u64, 0u64, 0u64, 0u64);
    // SAFETY: live u64 out-values and the current process pseudo-handle.
    unsafe {
        kernel32::GetProcessTimes(
            kernel32::GetCurrentProcess(),
            &mut created,
            &mut exited,
            &mut kernel,
            &mut user,
        )
    };
    (kernel + user) / 10_000
}

/// The time limit of one `WM_PTY` when `RTERM_FEED_SLICE_US` sets one.
pub fn feed_slice() -> Option<std::time::Duration> {
    let us = SLICE_US.load(Relaxed);
    (us > 0).then(|| std::time::Duration::from_micros(us as u64))
}

/// Records that a phase of the start-up is done.
pub fn mark(name: &'static str) {
    if !STARTUP.load(Relaxed) {
        return;
    }
    let now = ticks();
    RUN.with(|r| {
        let mut r = r.borrow_mut();
        if !r.first_paint_done {
            r.marks.push((name, now));
        }
    });
}

/// Logs the window messages the window procedure gets until the first frame (to see what
/// `ShowWindow` and the like make the window do).
pub fn trace_message(msg: u32) {
    if !STARTUP.load(Relaxed) {
        return;
    }
    let now = ticks();
    RUN.with(|r| {
        if !r.borrow().first_paint_done {
            eprintln!(
                "rterm: startup msg {msg:#06x} {} us",
                us(now - T0.load(Relaxed))
            );
        }
    });
}

/// Like [`mark`], for work after the first frame: logged at once.
pub fn mark_late(name: &'static str) {
    if STARTUP.load(Relaxed) {
        eprintln!(
            "rterm: startup late {name} {} us",
            us(ticks() - T0.load(Relaxed))
        );
    }
}

/// Whether the per-run counters are on.
pub fn stats_on() -> bool {
    STATS.load(Relaxed)
}

/// The start tick for [`pty_fed`] (0 when the counters are off).
pub fn pty_begin() -> i64 {
    if STATS.load(Relaxed) {
        ticks()
    } else {
        0
    }
}

/// A `WM_PTY` fed `bytes` of output to the terminal; `begin` comes from [`pty_begin`].
pub fn pty_fed(begin: i64, bytes: usize) {
    let (startup, stats) = (STARTUP.load(Relaxed), STATS.load(Relaxed));
    if !startup && !stats {
        return;
    }
    let now = ticks();
    RUN.with(|r| {
        let mut r = r.borrow_mut();
        if bytes > 0 {
            r.output_seen = true;
        }
        if stats && bytes > 0 {
            if r.bytes == 0 {
                r.first_feed = begin;
            }
            r.bytes += bytes as u64;
            r.last_feed = now;
            r.fed_since_paint = true;
        }
        if !stats {
            return;
        }
        r.pty_msgs += 1;
        let took = now - begin;
        r.pty_max = r.pty_max.max(took);
        r.pty_total += took;
    });
}

/// A paint finished (`begin` is when it started: [`pty_begin`]); the first one ends the
/// start-up measurement.
pub fn painted(begin: i64) {
    let startup = STARTUP.load(Relaxed);
    if !startup && !STATS.load(Relaxed) {
        return;
    }
    let now = ticks();
    RUN.with(|r| {
        let mut r = r.borrow_mut();
        if startup && !r.first_paint_done {
            r.first_paint_done = true;
            print_startup(&r, now, "first-frame");
        }
        // The first paint after the shell's first output (the same paint, when the output
        // came first).
        if startup && r.output_seen && !r.first_output_done {
            r.first_output_done = true;
            print_startup(&r, now, "first-output-frame");
        }
        if STATS.load(Relaxed) {
            r.paints += 1;
            if begin > 0 {
                let took = now - begin;
                r.paint_max = r.paint_max.max(took);
                r.paint_total += took;
            }
            if r.last_paint > 0 && r.fed_since_paint {
                r.gap_max = r.gap_max.max(now - r.last_paint);
            }
            r.last_paint = now;
            r.fed_since_paint = false;
        }
    });
}

fn print_startup(r: &Run, now: i64, what: &str) {
    let t0 = T0.load(Relaxed);
    if what == "first-frame" {
        let mut prev = t0;
        for &(name, t) in &r.marks {
            eprintln!(
                "rterm: startup mark {name} {} us (+{})",
                us(t - t0),
                us(t - prev)
            );
            prev = t;
        }
    }
    let age = AGE_US.load(Relaxed);
    eprintln!(
        "rterm: startup {what} {} us process-age {} us",
        us(now - t0),
        age + us(now - t0)
    );
}

/// The message loop dispatched a message (`time` is its `MSG.time`, in `GetTickCount` units).
pub fn message(msg: u32, time: u32) {
    if !STATS.load(Relaxed) {
        return;
    }
    let waited = if (crate::sys::user32::WM_KEYDOWN..=crate::sys::user32::WM_CHAR).contains(&msg)
        || (crate::sys::user32::WM_MOUSEMOVE..=crate::sys::user32::WM_MOUSEWHEEL).contains(&msg)
    {
        // SAFETY: plain call without arguments.
        unsafe { kernel32::GetTickCount() }.wrapping_sub(time)
    } else {
        0
    };
    let sec = (us(ticks() - T0.load(Relaxed)) / 1_000_000).clamp(0, SECONDS as i64 - 1) as usize;
    RUN.with(|r| {
        let mut r = r.borrow_mut();
        if msg == WM_SYSTIMER {
            r.system_timers += 1;
            return;
        }
        r.msgs[sec] += 1;
        if sec >= 4 {
            if let Some((_, n)) = r.late_msgs.iter_mut().find(|(m, _)| *m == msg) {
                *n += 1;
            } else if r.late_msgs.len() < 12 {
                r.late_msgs.push((msg, 1));
            }
        }
        r.input_wait_max = r.input_wait_max.max(waited);
        if msg == crate::sys::user32::WM_TIMER {
            r.timers += 1;
        }
    });
}

/// Prints the counters of the run (the window is closing).
pub fn summary() {
    if !STATS.load(Relaxed) {
        return;
    }
    let now = ticks();
    let mem = crate::sys::memory_usage();
    RUN.with(|r| {
        let r = r.borrow();
        let span = us(r.last_feed - r.first_feed).max(1);
        // MB/s with one decimal, in integers (no float formatting in the binary).
        let mb_s10 = r.bytes as u128 * 10_000_000 / (1 << 20) / span as u128;
        let msgs: Vec<String> = r.msgs.iter().map(|n| n.to_string()).collect();
        let late: Vec<String> = r
            .late_msgs
            .iter()
            .map(|(m, n)| format!("{m:#06x}x{n}"))
            .collect();
        eprintln!(
            "rterm: perf bytes={} feed_ms={} mb_per_s={}.{} pty_msgs={} pty_max_us={} pty_total_ms={} paints={} paint_max_us={} paint_total_ms={} gap_max_us={}",
            r.bytes,
            span / 1000,
            mb_s10 / 10,
            mb_s10 % 10,
            r.pty_msgs,
            us(r.pty_max),
            us(r.pty_total) / 1000,
            r.paints,
            us(r.paint_max),
            us(r.paint_total) / 1000,
            us(r.gap_max),
        );
        eprintln!(
            "rterm: perf run_ms={} cpu_ms={} timers={} wm_systimer={} input_wait_max_ms={} msgs_per_s={}",
            us(now - T0.load(Relaxed)) / 1000,
            cpu_ms(),
            r.timers,
            r.system_timers,
            r.input_wait_max,
            msgs.join(",")
        );
        if !late.is_empty() {
            eprintln!("rterm: perf late_msgs={}", late.join(","));
        }
    });
    if let Some(m) = mem {
        eprintln!(
            "rterm: perf working_set_kb={} peak_working_set_kb={} private_kb={}",
            m.working_set / 1024,
            m.peak_working_set / 1024,
            m.private / 1024
        );
    }
}
