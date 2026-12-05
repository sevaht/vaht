//! Noticing the frames vaht is to blame for showing late.
//!
//! A frame is *due* from the moment something asked for it (a client's
//! commit, the last frame's page flip). If it is sent to the monitor more
//! than one refresh interval after that, the monitor showed the earlier
//! frame again: a stutter vaht caused, not the program's. The time is split
//! into what vaht did meanwhile, so the log says which part to look at.

use std::time::{Duration, Instant};

/// When a frame was asked for and when its pictures arrived: the render
/// thread's part of the clock.
#[derive(Debug, Clone, Copy)]
pub(super) struct FrameTiming {
    /// When the render thread asked the control thread for the pictures.
    pub(super) asked_at: Instant,
    /// When the pictures arrived.
    pub(super) pictures_at: Instant,
}

/// How a late frame's time was spent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Lateness {
    /// From the frame being due to the render thread asking for pictures.
    pub(super) before_asking: Duration,
    /// From asking to the pictures arriving: the control thread's work.
    pub(super) waiting_for_pictures: Duration,
    /// From the pictures arriving to the frame being queued.
    pub(super) drawing_and_queueing: Duration,
}

impl Lateness {
    /// Splits the time from `due_since` to `queued_at` by `timing`.
    pub(super) fn of(due_since: Instant, timing: FrameTiming, queued_at: Instant) -> Self {
        Self {
            before_asking: timing.asked_at.saturating_duration_since(due_since),
            waiting_for_pictures: timing
                .pictures_at
                .saturating_duration_since(timing.asked_at),
            drawing_and_queueing: queued_at.saturating_duration_since(timing.pictures_at),
        }
    }

    /// Returns the whole time.
    pub(super) fn total(&self) -> Duration {
        self.before_asking + self.waiting_for_pictures + self.drawing_and_queueing
    }

    /// Returns whether it is more than the monitor's `interval`: a refresh
    /// was missed.
    pub(super) fn is_late(&self, interval: Duration) -> bool {
        self.total() > interval
    }
}

/// Keeps late frames from filling the log: one is logged at a time, with
/// how many were left out since.
#[derive(Debug, Default)]
pub(super) struct LateLog {
    /// When one was last logged.
    last: Option<Instant>,
    /// How many were left out since.
    skipped: u32,
}

impl LateLog {
    /// The shortest time between two lines.
    const GAP: Duration = Duration::from_secs(1);

    /// Notes a late frame at `now`; returns how many were left out since the
    /// last line if this one is to be logged.
    pub(super) fn note(&mut self, now: Instant) -> Option<u32> {
        if self
            .last
            .is_some_and(|last| now.saturating_duration_since(last) < Self::GAP)
        {
            self.skipped += 1;
            return None;
        }
        self.last = Some(now);
        Some(std::mem::take(&mut self.skipped))
    }
}

/// One output's watch for late frames.
#[derive(Debug, Default)]
pub(super) struct LateWatch {
    /// Since when a frame has been due, if one is.
    due_since: Option<Instant>,
    /// Keeps late frames from filling the log.
    pub(super) log: LateLog,
}

impl LateWatch {
    /// Notes that a frame is due at `now`; the first note stands.
    pub(super) fn note_due(&mut self, now: Instant) {
        self.due_since.get_or_insert(now);
    }

    /// Returns since when a frame has been due, and forgets it: the frame is
    /// being drawn.
    pub(super) fn take_due(&mut self) -> Option<Instant> {
        self.due_since.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn ms(milliseconds: u64) -> Duration {
        Duration::from_millis(milliseconds)
    }

    #[test]
    fn the_time_is_split_where_the_render_thread_marked_it() {
        let start = Instant::now();
        let timing = FrameTiming {
            asked_at: start + ms(2),
            pictures_at: start + ms(9),
        };
        let lateness = Lateness::of(start, timing, start + ms(21));
        assert_eq!(lateness.before_asking, ms(2));
        assert_eq!(lateness.waiting_for_pictures, ms(7));
        assert_eq!(lateness.drawing_and_queueing, ms(12));
        assert_eq!(lateness.total(), ms(21));
    }

    #[test]
    fn a_frame_queued_within_the_interval_is_not_late() {
        let start = Instant::now();
        let timing = FrameTiming {
            asked_at: start,
            pictures_at: start + ms(3),
        };
        let lateness = Lateness::of(start, timing, start + ms(16));
        assert!(!lateness.is_late(ms(16)));
        assert!(Lateness::of(start, timing, start + ms(17)).is_late(ms(16)));
    }

    #[test]
    fn the_first_time_a_frame_was_due_stands_until_it_is_taken() {
        let start = Instant::now();
        let mut watch = LateWatch::default();
        assert_eq!(watch.take_due(), None);
        watch.note_due(start);
        watch.note_due(start + ms(5));
        assert_eq!(watch.take_due(), Some(start));
        assert_eq!(watch.take_due(), None);
    }

    #[test]
    fn only_one_late_frame_a_second_is_logged_with_the_count_left_out() {
        let start = Instant::now();
        let mut log = LateLog::default();
        assert_eq!(log.note(start), Some(0));
        assert_eq!(log.note(start + ms(100)), None);
        assert_eq!(log.note(start + ms(900)), None);
        assert_eq!(log.note(start + ms(1000)), Some(2));
        assert_eq!(log.note(start + ms(2500)), Some(0));
    }
}
