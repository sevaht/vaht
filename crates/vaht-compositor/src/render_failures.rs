//! What to do when frames fail to draw or show.
//!
//! Try again soon, and if they keep failing, take the GPU back as after a
//! terminal switch.
//!
//! A frame can fail while the GPU resets (a driver fault, or waking from
//! suspend), and what failed stays undrawn until something asks again.
//! [`RenderFailures`] counts a run of failures and says what to do about
//! each; it knows nothing of the hardware, so tests give it any run.

use std::time::Duration;

/// How long to wait before each retry of a run of failures; the last
/// delay repeats.
const RETRY_DELAYS: [Duration; 4] = [
    Duration::from_millis(16),
    Duration::from_millis(50),
    Duration::from_millis(100),
    Duration::from_millis(250),
];

/// How many failures in a row make vaht take the GPU back.
///
/// It is about two seconds of trying, past a reset's usual length.
const FAILURES_BEFORE_RECOVERY: u32 = 12;

/// What to do about a failed frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FailureResponse {
    /// Draw again after this long.
    Retry {
        /// How long to wait.
        after: Duration,
        /// Whether this is the first failure of its run, which is worth a
        /// warning where the others are not.
        is_first: bool,
    },
    /// Take the GPU back (as after a terminal switch), then draw again.
    Recover,
}

/// A run of failed frames.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct RenderFailures {
    /// How many frames in a row have failed.
    run: u32,
}

impl RenderFailures {
    /// Notes that a frame failed, and returns what to do.
    pub(crate) fn failed(&mut self) -> FailureResponse {
        self.run += 1;
        if self.run >= FAILURES_BEFORE_RECOVERY {
            self.run = 0;
            return FailureResponse::Recover;
        }
        let index = usize::try_from(self.run - 1).unwrap_or(usize::MAX);
        let after = RETRY_DELAYS
            .get(index)
            .or_else(|| RETRY_DELAYS.last())
            .copied()
            .unwrap_or_default();
        FailureResponse::Retry {
            after,
            is_first: self.run == 1,
        }
    }

    /// Notes that frames are drawn again; returns whether a run of failures
    /// just ended.
    pub(crate) const fn succeeded(&mut self) -> bool {
        let was_failing = self.run > 0;
        self.run = 0;
        was_failing
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_is_retried_soon_and_only_the_first_is_worth_a_warning() {
        let mut failures = RenderFailures::default();
        assert_eq!(
            failures.failed(),
            FailureResponse::Retry {
                after: Duration::from_millis(16),
                is_first: true
            }
        );
        assert_eq!(
            failures.failed(),
            FailureResponse::Retry {
                after: Duration::from_millis(50),
                is_first: false
            }
        );
    }

    #[test]
    fn retries_slow_down_to_a_quarter_of_a_second() {
        let mut failures = RenderFailures::default();
        let delays: Vec<Duration> = (0..FAILURES_BEFORE_RECOVERY - 1)
            .map(|_| match failures.failed() {
                FailureResponse::Retry { after, .. } => after,
                FailureResponse::Recover => panic!("too early"),
            })
            .collect();
        assert_eq!(delays[3], Duration::from_millis(250));
        assert_eq!(delays.last(), Some(&Duration::from_millis(250)));
    }

    #[test]
    fn a_long_run_of_failures_takes_the_gpu_back_and_starts_over() {
        let mut failures = RenderFailures::default();
        for _ in 0..FAILURES_BEFORE_RECOVERY - 1 {
            assert!(matches!(failures.failed(), FailureResponse::Retry { .. }));
        }
        assert_eq!(failures.failed(), FailureResponse::Recover);
        assert!(matches!(
            failures.failed(),
            FailureResponse::Retry { is_first: true, .. }
        ));
    }

    #[test]
    fn a_success_ends_the_run_and_says_whether_there_was_one() {
        let mut failures = RenderFailures::default();
        assert!(!failures.succeeded());
        failures.failed();
        assert!(failures.succeeded());
        assert!(matches!(
            failures.failed(),
            FailureResponse::Retry { is_first: true, .. }
        ));
    }
}
