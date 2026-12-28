//! The path a scripted pointer takes.
//!
//! A script moves the pointer over a time, as a hand does, so that a person
//! watching sees where it goes: it starts slowly, is fastest halfway, and slows
//! down as it arrives ([`PointerPath`]).

use std::time::Duration;

use smithay::utils::{Logical, Point};

/// A straight way from one place to another, taken in a time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PointerPath {
    /// Where it starts.
    pub(crate) from: Point<f64, Logical>,
    /// Where it ends.
    pub(crate) to: Point<f64, Logical>,
    /// How long it takes.
    pub(crate) over: Duration,
}

impl PointerPath {
    /// Returns whether it has ended `elapsed` after it began.
    pub(crate) fn is_over(&self, elapsed: Duration) -> bool {
        elapsed >= self.over
    }

    /// Returns where the pointer is `elapsed` after it began.
    pub(crate) fn position_at(&self, elapsed: Duration) -> Point<f64, Logical> {
        if self.is_over(elapsed) {
            return self.to;
        }
        let share = elapsed.div_duration_f64(self.over);
        // The smoothest way between two resting places, which is close to how
        // a hand moves: 10s³ − 15s⁴ + 6s⁵.
        let eased = share.powi(3) * share.mul_add(share.mul_add(6.0, -15.0), 10.0);
        let way = self.to - self.from;
        self.from + Point::from((way.x * eased, way.y * eased))
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    /// From (100, 50) to (300, 150) in a second.
    fn path() -> PointerPath {
        PointerPath {
            from: (100.0, 50.0).into(),
            to: (300.0, 150.0).into(),
            over: Duration::from_secs(1),
        }
    }

    #[rstest]
    #[case::start(0, (100.0, 50.0))]
    #[case::middle(500, (200.0, 100.0))]
    #[case::end(1000, (300.0, 150.0))]
    #[case::after(1500, (300.0, 150.0))]
    fn it_goes_from_one_place_to_the_other(
        #[case] elapsed_milliseconds: u64,
        #[case] expected: (f64, f64),
    ) {
        let position = path().position_at(Duration::from_millis(elapsed_milliseconds));
        assert!((position.x - expected.0).abs() < 1e-9, "{position:?}");
        assert!((position.y - expected.1).abs() < 1e-9, "{position:?}");
    }

    #[test]
    fn it_starts_and_ends_slowly() {
        let x_at = |milliseconds| path().position_at(Duration::from_millis(milliseconds)).x;
        let first_tenth = x_at(100) - x_at(0);
        let middle_tenth = x_at(550) - x_at(450);
        let last_tenth = x_at(1000) - x_at(900);
        assert!(first_tenth * 10.0 < middle_tenth, "{first_tenth}");
        assert!((first_tenth - last_tenth).abs() < 1e-9, "{last_tenth}");
    }

    #[test]
    fn one_that_takes_no_time_is_over_at_once() {
        let path = PointerPath {
            over: Duration::ZERO,
            ..path()
        };
        assert!(path.is_over(Duration::ZERO));
        assert_eq!(path.position_at(Duration::ZERO), path.to);
    }
}
