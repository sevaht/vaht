//! What a log line records, written once.
//!
//! A duration is always recorded as a whole number of milliseconds, in a field
//! whose name ends in `_milliseconds`, through [`milliseconds`]; an error is
//! recorded with its causes, through [`error_chain`] (General E9).

use std::time::{Duration, Instant};

use nix::time::ClockId;

/// Returns `duration` as the whole milliseconds a log field records.
pub(crate) fn milliseconds(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

/// How long work takes, and how much of that its thread spent on a processor.
///
/// The rest it waited: for a processor other programs kept busy, or for an
/// answer. A log line that gives both says whether vaht was slow or held up.
#[derive(Debug, Clone, Copy)]
pub(crate) struct WorkClock {
    /// When the work began.
    began: Instant,
    /// The processor time the thread had used by then, where the system tells.
    used_before: Option<Duration>,
}

impl WorkClock {
    /// Starts timing work on the calling thread.
    pub(crate) fn start() -> Self {
        Self {
            began: Instant::now(),
            used_before: Self::used(),
        }
    }

    /// Returns how long ago the work began.
    pub(crate) fn elapsed(&self) -> Duration {
        self.began.elapsed()
    }

    /// Returns how much of it the thread, which is to be the one that started
    /// the clock, spent on a processor; none where the system does not tell.
    pub(crate) fn on_processor(&self) -> Option<Duration> {
        Self::used()?.checked_sub(self.used_before?)
    }

    /// Returns the processor time the calling thread has used so far.
    fn used() -> Option<Duration> {
        ClockId::CLOCK_THREAD_CPUTIME_ID
            .now()
            .ok()
            .map(Duration::from)
    }
}

/// Returns `error` and each cause under it, as `error: cause: cause`, as a
/// log field records an error.
pub(crate) fn error_chain(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut cause = error.source();
    while let Some(next) = cause {
        text.push_str(": ");
        text.push_str(&next.to_string());
        cause = next.source();
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, thiserror::Error)]
    #[error("the outer failure")]
    struct Outer(#[source] Inner);

    #[derive(Debug, thiserror::Error)]
    #[error("the inner cause")]
    struct Inner;

    #[test]
    fn waiting_is_not_time_on_a_processor() {
        /// How long the wait is.
        const WAIT: Duration = Duration::from_millis(50);
        let clock = WorkClock::start();
        // The wait being told apart from work, not one for something to happen.
        std::thread::sleep(WAIT);
        let on_processor = clock.on_processor().expect("Linux tells");
        assert!(clock.elapsed() >= WAIT);
        assert!(on_processor < WAIT / 2, "{on_processor:?} on a processor");
    }

    #[test]
    fn an_error_is_recorded_with_each_cause_under_it() {
        assert_eq!(
            error_chain(&Outer(Inner)),
            "the outer failure: the inner cause"
        );
        assert_eq!(error_chain(&Inner), "the inner cause");
    }

    #[test]
    fn a_duration_is_whole_milliseconds_rounded_down() {
        assert_eq!(milliseconds(Duration::from_micros(2_999)), 2);
        assert_eq!(milliseconds(Duration::from_secs(3)), 3_000);
    }

    #[test]
    fn a_duration_too_long_for_the_field_is_the_largest_it_holds() {
        assert_eq!(milliseconds(Duration::MAX), u64::MAX);
    }
}
