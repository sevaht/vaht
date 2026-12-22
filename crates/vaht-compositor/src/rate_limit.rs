//! Keeping a condition that can repeat from filling the log.
//!
//! A [`RateLimit`] lets one occurrence through per gap and counts those it
//! held back, so the line that is logged says how many were left out since the
//! last. Every repeated warning goes through one, so the limit and the count
//! are written once (General E9).

use std::cell::Cell;
use std::thread::LocalKey;
use std::time::{Duration, Instant};

/// Lets one occurrence through per gap, and counts the others.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RateLimit {
    /// The shortest time between two occurrences let through.
    gap: Duration,
    /// When one was last let through.
    last: Option<Instant>,
    /// How many were held back since.
    skipped: u32,
}

impl RateLimit {
    /// Returns a limit that lets one occurrence through per `gap`.
    pub(crate) const fn new(gap: Duration) -> Self {
        Self {
            gap,
            last: None,
            skipped: 0,
        }
    }

    /// Notes an occurrence at `now`, and returns how many were held back if
    /// this one is to be logged.
    ///
    /// That is since the last one let through.
    pub(crate) fn note(&mut self, now: Instant) -> Option<u32> {
        if self
            .last
            .is_some_and(|last| now.saturating_duration_since(last) < self.gap)
        {
            self.skipped += 1;
            return None;
        }
        self.last = Some(now);
        Some(std::mem::take(&mut self.skipped))
    }

    /// Notes an occurrence at `now` on a limit kept in a thread-local, as
    /// [`Self::note`] does.
    pub(crate) fn note_in(limit: &'static LocalKey<Cell<Self>>, now: Instant) -> Option<u32> {
        limit.with(|cell| {
            let mut value = cell.get();
            let outcome = value.note(now);
            cell.set(value);
            outcome
        })
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    const fn milliseconds(count: u64) -> Duration {
        Duration::from_millis(count)
    }

    #[test]
    fn one_occurrence_a_gap_is_let_through_with_the_count_held_back() {
        let start = Instant::now();
        let mut limit = RateLimit::new(milliseconds(1000));
        assert_eq!(limit.note(start), Some(0));
        assert_eq!(limit.note(start + milliseconds(100)), None);
        assert_eq!(limit.note(start + milliseconds(900)), None);
        assert_eq!(limit.note(start + milliseconds(1000)), Some(2));
        assert_eq!(limit.note(start + milliseconds(2500)), Some(0));
    }

    #[rstest]
    #[case::inside_the_gap(500, None)]
    #[case::at_the_gap(1000, Some(0))]
    #[case::after_the_gap(1500, Some(0))]
    fn an_occurrence_is_let_through_once_the_gap_has_passed(
        #[case] later_milliseconds: u64,
        #[case] expected: Option<u32>,
    ) {
        let start = Instant::now();
        thread_local! {
            /// The limit under test.
            static LIMIT: Cell<RateLimit> =
                const { Cell::new(RateLimit::new(Duration::from_millis(1000))) };
        }
        // Each case runs in its own test thread, so each starts fresh.
        assert_eq!(RateLimit::note_in(&LIMIT, start), Some(0));
        assert_eq!(
            RateLimit::note_in(&LIMIT, start + milliseconds(later_milliseconds)),
            expected
        );
    }

    proptest::proptest! {
        #[test]
        fn every_occurrence_is_logged_or_counted_in_the_next_one_logged(
            gap in 1u64..1_000,
            steps in proptest::collection::vec(0u64..2_000, 1..60),
        ) {
            let start = Instant::now();
            let mut limit = RateLimit::new(milliseconds(gap));
            let mut at = start;
            let (mut logged, mut counted) = (0u32, 0u32);
            for step in &steps {
                at += milliseconds(*step);
                if let Some(skipped) = limit.note(at) {
                    logged += 1;
                    counted += skipped;
                }
            }
            // The occurrences still held back were not yet reported.
            let held_back = limit.skipped;
            let total = u32::try_from(steps.len()).expect("a short list");
            proptest::prop_assert_eq!(logged + counted + held_back, total);
            proptest::prop_assert!(logged >= 1, "the first always goes through");
        }
    }
}
