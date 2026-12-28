//! How a window's frames showed: how many, how late, and how evenly.

use std::time::Duration;

use serde::{Deserialize, Serialize};

/// A frame that showed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ShownFrame {
    /// When the client handed it over, by the clock the compositor reports by.
    pub(crate) committed: Duration,
    /// When it showed.
    pub(crate) shown: Duration,
    /// The time between the output's refreshes; zero if the compositor does
    /// not say.
    pub(crate) refresh: Duration,
}

/// The frames of one window.
#[derive(Debug, Clone, Default)]
pub(crate) struct FrameLog {
    /// Those that showed, in order.
    shown: Vec<ShownFrame>,
    /// How many never showed, as a later one replaced them.
    discarded: u64,
}

/// What a [`FrameLog`] amounts to.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(crate) struct FrameSummary {
    /// Frames shown each second by a window, on average.
    pub(crate) frames_per_second: f64,
    /// The share of refreshes that had no new frame, in percent, if the
    /// compositor says how often the output refreshes.
    pub(crate) missed_percent: Option<f64>,
    /// How many frames never showed.
    pub(crate) discarded: u64,
    /// The time from handing a frame over to its showing, in the middle case.
    pub(crate) median_latency_milliseconds: f64,
    /// That time in the worst case of a hundred.
    pub(crate) slowest_percent_latency_milliseconds: f64,
}

impl FrameLog {
    /// Notes a frame that showed.
    pub(crate) fn note_shown(&mut self, frame: ShownFrame) {
        self.shown.push(frame);
    }

    /// Returns how many refreshes went by without a new frame between the
    /// first and the last; none if the compositor does not say how often the
    /// output refreshes, or fewer than two frames showed.
    ///
    /// They are counted over the whole time: a rate a little below the
    /// output's shows in no single pair of frames.
    fn missed_refreshes(&self) -> Option<u64> {
        let [first, .., last] = self.shown.as_slice() else {
            return None;
        };
        let refresh = last.refresh.as_nanos();
        if refresh == 0 {
            return None;
        }
        let elapsed = last.shown.saturating_sub(first.shown).as_nanos();
        let refreshes = u64::try_from((elapsed + refresh / 2) / refresh).ok()?;
        Some(refreshes.saturating_sub(self.shown.len() as u64 - 1))
    }

    /// Notes a frame that never showed.
    pub(crate) const fn note_discarded(&mut self) {
        self.discarded += 1;
    }

    /// Returns what the frames of several windows, each in a log of its own,
    /// amount to over `measured`; none if none showed.
    pub(crate) fn summarize<'logs>(
        logs: impl IntoIterator<Item = &'logs Self>,
        measured: Duration,
    ) -> Option<FrameSummary> {
        let mut latencies: Vec<Duration> = Vec::new();
        let (mut windows, mut discarded) = (0_u32, 0_u64);
        let mut missed = Some(0_u64);
        for log in logs {
            windows += 1;
            missed = missed
                .zip(log.missed_refreshes())
                .map(|(all, one)| all + one);
            discarded += log.discarded;
            latencies.extend(
                log.shown
                    .iter()
                    .map(|frame| frame.shown.saturating_sub(frame.committed)),
            );
        }
        latencies.sort_unstable();
        let shown = as_number(latencies.len() as u64);
        Some(FrameSummary {
            frames_per_second: shown / measured.as_secs_f64() / f64::from(windows),
            missed_percent: missed
                .map(as_number)
                .map(|missed| 100.0 * missed / (shown + missed)),
            discarded,
            median_latency_milliseconds: percentile(&latencies, 50)?,
            slowest_percent_latency_milliseconds: percentile(&latencies, 99)?,
        })
    }
}

/// Returns the value `percent` of the `sorted` ones are at or below, in
/// milliseconds.
fn percentile(sorted: &[Duration], percent: usize) -> Option<f64> {
    let rank = (sorted.len() * percent).div_ceil(100).max(1);
    sorted
        .get(rank - 1)
        .map(|value| value.as_secs_f64() * 1000.0)
}

/// Returns `count` as a number to divide.
#[expect(
    clippy::cast_precision_loss,
    reason = "a count of frames is far below 2^52"
)]
const fn as_number(count: u64) -> f64 {
    count as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Returns a frame handed over and shown at these milliseconds, on an
    /// output that refreshes each 10.
    fn frame(committed: u64, shown: u64) -> ShownFrame {
        ShownFrame {
            committed: Duration::from_millis(committed),
            shown: Duration::from_millis(shown),
            refresh: Duration::from_millis(10),
        }
    }

    #[test]
    fn a_refresh_without_a_frame_is_missed() {
        let mut log = FrameLog::default();
        for shown in [10, 20, 31, 60] {
            log.note_shown(frame(shown - 5, shown));
        }
        let summary =
            FrameLog::summarize([&log], Duration::from_millis(100)).expect("frames showed");
        // Those at 40 and 50, of six.
        let missed = summary.missed_percent.expect("the refresh is known");
        assert!((missed - 100.0 / 3.0).abs() < 1e-9, "{summary:?}");
        assert!(
            (summary.frames_per_second - 40.0).abs() < 1e-9,
            "{summary:?}"
        );
        assert!((summary.median_latency_milliseconds - 5.0).abs() < 1e-9);
    }

    #[test]
    fn a_rate_a_little_below_the_outputs_misses_refreshes() {
        let mut log = FrameLog::default();
        for number in 0..=100 {
            log.note_shown(frame(number * 12, number * 12));
        }
        assert_eq!(log.missed_refreshes(), Some(20));
    }

    #[test]
    fn the_rate_is_that_of_one_window() {
        let mut log = FrameLog::default();
        log.note_shown(frame(0, 10));
        log.note_shown(frame(10, 20));
        let summary =
            FrameLog::summarize([&log, &log], Duration::from_secs(1)).expect("frames showed");
        assert!(
            (summary.frames_per_second - 2.0).abs() < 1e-9,
            "{summary:?}"
        );
    }

    #[test]
    fn the_slowest_show_in_the_slow_case_alone() {
        let latencies: Vec<Duration> = (1..=100).map(Duration::from_millis).collect();
        assert_eq!(percentile(&latencies, 50), Some(50.0));
        assert_eq!(percentile(&latencies, 99), Some(99.0));
        assert_eq!(percentile(&[], 50), None);
    }

    #[test]
    fn windows_that_showed_nothing_have_no_summary() {
        let log = FrameLog::default();
        assert_eq!(FrameLog::summarize([&log], Duration::from_secs(1)), None);
    }
}
