//! Key-to-pixel latency log for debugging (`RTERM_LATENCY_LOG=1`).
//!
//! What is measured: the time from a key press reaching the message loop (`WM_KEYDOWN`, before
//! anything is decided) to the end of the `BitBlt` in the `WM_PAINT` that follows the next
//! PTY output, i.e. the echo of that key on screen. Three events drive a tiny state machine:
//! a key press ([`Latency::key`]), PTY output being fed to the terminal
//! ([`Latency::output`]) and a finished paint ([`Latency::painted`]). A paint that happens
//! before the output arrived (the cursor blink reset after typing, say) does not count.
//!
//! The variable is read once, when the window starts; with it unset the state is `None` and
//! the cost per event is one branch. Lines go to stderr:
//! `rterm: latency key-to-pixel 1234 us`. When several keys are typed before the echo of the
//! first arrives, the most recent key counts.

use crate::sys::kernel32;

/// Environment variable that turns the log on (value `1`).
const ENV: &str = "RTERM_LATENCY_LOG";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// Nothing is being measured.
    Idle,
    /// A key went down at this tick; waiting for output.
    Keyed(i64),
    /// Output arrived; waiting for the paint that shows it.
    Fed(i64),
}

#[derive(Debug)]
pub struct Latency {
    ticks_per_second: i64,
    stage: Stage,
}

impl Latency {
    /// Reads `RTERM_LATENCY_LOG`; `Some` only when it is `1`.
    pub fn from_env() -> Option<Latency> {
        let value = std::env::var_os(ENV)?;
        (value == "1").then(|| Latency::with_frequency(frequency()))
    }

    pub fn with_frequency(ticks_per_second: i64) -> Latency {
        Latency {
            ticks_per_second: ticks_per_second.max(1),
            stage: Stage::Idle,
        }
    }

    /// A key press at tick `now`.
    pub fn key(&mut self, now: i64) {
        self.stage = Stage::Keyed(now);
    }

    /// The terminal was fed PTY output.
    pub fn output(&mut self) {
        if let Stage::Keyed(t0) = self.stage {
            self.stage = Stage::Fed(t0);
        }
    }

    /// A paint finished at tick `now`: the microseconds since the key, if this paint shows
    /// the echo of one.
    pub fn painted(&mut self, now: i64) -> Option<u64> {
        let Stage::Fed(t0) = self.stage else {
            return None;
        };
        self.stage = Stage::Idle;
        let ticks = (now - t0).max(0) as i128;
        Some((ticks * 1_000_000 / self.ticks_per_second as i128) as u64)
    }
}

/// The log line for a measurement.
pub fn line(micros: u64) -> String {
    format!("rterm: latency key-to-pixel {micros} us")
}

/// `QueryPerformanceCounter`.
pub fn now() -> i64 {
    let mut ticks = 0i64;
    // SAFETY: `ticks` is a live i64; the call cannot fail on Windows XP and later.
    unsafe { kernel32::QueryPerformanceCounter(&mut ticks) };
    ticks
}

fn frequency() -> i64 {
    let mut hz = 0i64;
    // SAFETY: `hz` is a live i64; the call cannot fail on Windows XP and later.
    unsafe { kernel32::QueryPerformanceFrequency(&mut hz) };
    hz
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measures_from_the_key_to_the_paint_that_follows_the_output() {
        let mut l = Latency::with_frequency(10_000_000); // 100 ns ticks
        l.key(1_000);
        l.output();
        // 25_000 ticks = 2.5 ms.
        assert_eq!(l.painted(26_000), Some(2_500));
        // Measured once.
        assert_eq!(l.painted(30_000), None);
    }

    #[test]
    fn a_paint_before_the_output_does_not_count() {
        let mut l = Latency::with_frequency(1_000_000);
        l.key(0);
        assert_eq!(l.painted(100), None);
        l.output();
        assert_eq!(l.painted(500), Some(500));
    }

    #[test]
    fn output_without_a_key_is_ignored_and_the_latest_key_wins() {
        let mut l = Latency::with_frequency(1_000_000);
        l.output();
        assert_eq!(l.painted(10), None);
        l.key(100);
        l.key(400);
        l.output();
        assert_eq!(l.painted(1_000), Some(600));
        // A new key after the measurement starts over.
        l.key(2_000);
        assert_eq!(l.painted(3_000), None);
    }

    #[test]
    fn clock_going_backwards_does_not_underflow() {
        let mut l = Latency::with_frequency(1_000_000);
        l.key(500);
        l.output();
        assert_eq!(l.painted(100), Some(0));
    }

    #[test]
    fn counter_runs_and_the_line_reads_well() {
        let a = now();
        let b = now();
        assert!(b >= a && frequency() > 0);
        assert_eq!(line(1234), "rterm: latency key-to-pixel 1234 us");
    }
}
