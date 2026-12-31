//! Noticing the frames vaht is to blame for showing late.
//!
//! A frame is *due* from the moment something asked for it (a client's
//! commit, the last frame's page flip). If it is sent to the output more
//! than one refresh interval after that, the output showed the earlier
//! frame again: a stutter vaht caused, not the program's. The time is split
//! into what vaht did meanwhile, so the log says which part to look at.

use std::time::{Duration, Instant};

use crate::rate_limit::RateLimit;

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

    /// Returns whether it is more than the output's `interval`: a refresh
    /// was missed.
    pub(super) fn is_late(&self, interval: Duration) -> bool {
        self.total() > interval
    }
}

/// What an output showed before the frame just sent to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ShownBefore {
    /// Nothing of vaht's: the frame is its first since it came on, and
    /// repeats none.
    Nothing,
    /// An earlier frame, shown again if this one is late.
    Frame,
}

/// One output's watch for late frames.
#[derive(Debug)]
pub(super) struct LateWatch {
    /// What the next frame sent follows.
    shown: ShownBefore,
    /// Since when a frame has been due, if one is.
    due_since: Option<Instant>,
    /// Keeps late frames from filling the log: one a second.
    pub(super) log: RateLimit,
    /// Keeps frames that took long to compose from filling the log: one a
    /// second.
    pub(super) slow_frame_log: RateLimit,
}

impl Default for LateWatch {
    fn default() -> Self {
        Self {
            shown: ShownBefore::Nothing,
            due_since: None,
            log: RateLimit::new(Duration::from_secs(1)),
            slow_frame_log: RateLimit::new(Duration::from_secs(1)),
        }
    }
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

    /// Forgets the frame that is due, and the one shown: the output goes dark,
    /// or another terminal's picture takes it.
    pub(super) const fn forget(&mut self) {
        self.due_since = None;
        self.shown = ShownBefore::Nothing;
    }

    /// Notes that a frame was sent to the output, and returns what it
    /// follows.
    pub(super) const fn note_sent(&mut self) -> ShownBefore {
        std::mem::replace(&mut self.shown, ShownBefore::Frame)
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
    fn only_the_first_frame_sent_follows_none() {
        let mut watch = LateWatch::default();
        assert_eq!(watch.note_sent(), ShownBefore::Nothing);
        assert_eq!(watch.note_sent(), ShownBefore::Frame);
        assert_eq!(watch.note_sent(), ShownBefore::Frame);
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
    fn a_frame_after_the_output_slept_is_due_anew_and_repeats_none() {
        let start = Instant::now();
        let woken = start + Duration::from_secs(36_000);
        let mut watch = LateWatch::default();
        watch.note_sent();
        watch.note_due(start);
        watch.forget();
        watch.note_due(woken);
        assert_eq!(watch.take_due(), Some(woken));
        assert_eq!(watch.note_sent(), ShownBefore::Nothing);
    }
}
