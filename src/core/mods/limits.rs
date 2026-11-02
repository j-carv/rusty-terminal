//! Limits a mod lives within, and the counters that enforce the ones the host keeps in memory:
//! rate limits (notifications, log lines) and the window of runtime errors that disables a mod
//! (`docs/MODS.md`, sections 6.4 and 10).
//!
//! Times are milliseconds from an origin the host picks, passed in by the caller, so the rules
//! stay pure and testable without a clock.

/// Longest Lua source of a mod: `init.luau`, or one file loaded with `require`.
pub const CODE_MAX: usize = 256 * 1024;
/// Requests a mod may have waiting for the host (`rusty.action`).
pub const ACTION_QUEUE_MAX: usize = 64;
/// Event subscriptions a mod may hold.
pub const HANDLERS_MAX: usize = 256;
/// A mod is disabled when this many runtime errors fall in one window.
pub const RUNTIME_ERRORS_MAX: usize = 5;
/// The window of runtime errors, in milliseconds.
pub const RUNTIME_ERROR_WINDOW_MS: u64 = 60_000;
/// Notifications a mod may show per second; the rest are dropped.
pub const NOTIFY_PER_SECOND: u32 = 1;
/// Log lines a mod may write per second; the rest are dropped.
pub const LOG_PER_SECOND: u32 = 100;

/// At most `max` events per second, counted in fixed one-second periods that restart when they end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RateLimit {
    max: u32,
    started: u64,
    used: u32,
}

impl RateLimit {
    /// A limit of `max` events in each one-second window.
    pub fn per_second(max: u32) -> RateLimit {
        RateLimit {
            max,
            started: 0,
            used: 0,
        }
    }

    /// Takes one event at `now_ms`. False when the window is already full.
    pub fn allow(&mut self, now_ms: u64) -> bool {
        // A clock that went back starts a new window too, so the limit never sticks.
        if now_ms < self.started || now_ms - self.started >= 1000 {
            self.started = now_ms;
            self.used = 0;
        }
        if self.used < self.max {
            self.used += 1;
            true
        } else {
            false
        }
    }
}

/// The times of a mod's latest runtime errors.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ErrorWindow {
    times: Vec<u64>,
}

impl ErrorWindow {
    /// Records an error at `now_ms`. True when the errors inside the window reach
    /// [`RUNTIME_ERRORS_MAX`], which means the mod must be disabled.
    pub fn record(&mut self, now_ms: u64) -> bool {
        self.times
            .retain(|&at| now_ms.saturating_sub(at) < RUNTIME_ERROR_WINDOW_MS);
        self.times.push(now_ms);
        self.times.len() >= RUNTIME_ERRORS_MAX
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rate_limit_allows_its_count_per_window_and_then_refuses() {
        let mut limit = RateLimit::per_second(2);
        assert!(limit.allow(5_000));
        assert!(limit.allow(5_400));
        assert!(!limit.allow(5_999));
        // The next window starts a second after the first one began.
        assert!(limit.allow(6_000));
        assert!(limit.allow(6_500));
        assert!(!limit.allow(6_900));
    }

    #[test]
    fn a_rate_limit_survives_a_clock_that_went_back() {
        let mut limit = RateLimit::per_second(1);
        assert!(limit.allow(10_000));
        assert!(!limit.allow(10_001));
        assert!(limit.allow(3));
        assert!(!limit.allow(4));
    }

    #[test]
    fn a_zero_rate_limit_refuses_everything() {
        let mut limit = RateLimit::per_second(0);
        assert!(!limit.allow(0));
        assert!(!limit.allow(5_000));
    }

    #[test]
    fn the_fifth_error_in_a_minute_disables_the_mod() {
        let mut errors = ErrorWindow::default();
        for at in [0, 10_000, 20_000, 30_000] {
            assert!(!errors.record(at));
        }
        assert!(errors.record(59_999));
    }

    #[test]
    fn errors_spread_over_more_than_a_minute_never_disable() {
        let mut errors = ErrorWindow::default();
        for step in 0..100u64 {
            assert!(!errors.record(step * 20_000), "step {step}");
        }
    }

    #[test]
    fn old_errors_leave_the_window_so_a_burst_counts_only_once() {
        let mut errors = ErrorWindow::default();
        for at in [0, 1, 2, 3] {
            assert!(!errors.record(at));
        }
        // Four errors are older than the window by now, so one more is not the fifth.
        assert!(!errors.record(RUNTIME_ERROR_WINDOW_MS + 4));
    }
}
