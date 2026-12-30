//! When a window's program is told to draw its next frame.
//!
//! A program told right after a refresh hands its picture over early, and the
//! picture then waits for the next refresh: what happened meanwhile is not in
//! it. So a program that draws steadily is told later, as late as leaves it
//! twice the longest it took lately ([`WaitingTrust`]), and three fifths of the
//! time between refreshes at least.
//!
//! It is told at once whenever a picture could be late for it: until enough of
//! its frames proved quick, after a pause, and where no next refresh is known.
//! An output with variable refresh (VRR) shows a frame when it comes, so there
//! waiting would only make fewer of them; and under a fullscreen window vaht's
//! own drawing waits instead (`backend/drm/draw_start.rs`). A program that does
//! not wait to be told is not held up by any of this.
//!
//! The wait grows a little at a time and ends at once: were it to jump, so
//! would the age of what is seen.

use std::time::Duration;

use crate::waiting_trust::WaitingTrust;

/// The least left free, in fifths of the time between refreshes.
const LEAST_RESERVE_FIFTHS: u32 = 3;

/// How many frames in a row are to come a refresh apart before one waits.
///
/// After a pause, the processor and the GPU have slowed down.
const IN_MOTION: u32 = 10;

/// The part of the time between refreshes a wait grows by with each frame.
const GROWTH_PARTS: u32 = 64;

/// A wait shorter than this is not worth a timer.
pub(crate) const LEAST_WAIT: Duration = Duration::from_micros(500);

/// A picture that takes this many refreshes was not being drawn all along: the
/// program had nothing to draw.
const PAUSE_REFRESHES: u32 = 4;

/// The last refresh of an output. Every time is by the monotonic clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LastRefresh {
    /// When it was.
    pub(crate) time: Duration,
    /// The time between refreshes.
    pub(crate) interval: Duration,
    /// Whether the output's refresh follows its frames.
    pub(crate) is_variable: bool,
}

/// The refresh a picture is to be there for.
#[derive(Debug, Clone, Copy)]
struct NextRefresh {
    /// When it is.
    time: Duration,
    /// The time between refreshes.
    interval: Duration,
}

impl LastRefresh {
    /// Returns the refresh after it, if that is known and later than `now`.
    fn next(self, now: Duration) -> Option<NextRefresh> {
        let time = self.time + self.interval;
        (!self.is_variable && time > now).then_some(NextRefresh {
            time,
            interval: self.interval,
        })
    }
}

impl NextRefresh {
    /// Returns the least that is left free before it.
    fn least_reserve(self) -> Duration {
        self.interval * LEAST_RESERVE_FIFTHS / 5
    }
}

/// A frame a program was told to draw, or is about to be.
#[derive(Debug, Clone, Copy)]
struct Prompted {
    /// When it could have been told.
    due: Duration,
    /// When it was told; none while that waits.
    told: Option<Duration>,
    /// When it last drew since, if it did.
    drawn: Option<Duration>,
    /// The refresh its picture is to be there for, if that is known.
    meant_for: Option<NextRefresh>,
}

/// Decides when one window's program is told to draw.
#[derive(Debug, Default)]
pub(crate) struct DrawPrompt {
    /// The last frame it was told to draw.
    prompted: Option<Prompted>,
    /// Whether its frames may wait.
    trust: WaitingTrust,
    /// How many of its frames came in a row, each within a refresh.
    in_a_row: u32,
    /// How long the last frame could have waited.
    wait: Duration,
}

/// A picture that was late, and would not have been had its program been told
/// at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MissedByWaiting {
    /// How long the program took.
    pub(crate) cost: Duration,
    /// How long it was not told.
    pub(crate) waited: Duration,
}

impl DrawPrompt {
    /// Returns when to tell the program to draw, which it could be at `now`:
    /// then, or later.
    ///
    /// `refresh` is the last of the output that paces it. Returns none if
    /// it is about to be told already.
    pub(crate) fn plan(&mut self, now: Duration, refresh: Option<LastRefresh>) -> Option<Duration> {
        if let Some(prompted) = self.prompted {
            // Told, and still not done with drawing, it hears nothing of this.
            return prompted.told.map(|_| now);
        }
        let next = refresh.and_then(|refresh| refresh.next(now));
        self.wait = next.map_or(Duration::ZERO, |next| {
            let room = next
                .time
                .saturating_sub(self.trust.reserve(next.least_reserve()))
                .saturating_sub(now);
            let may_wait = self.trust.is_earned() && self.in_a_row >= IN_MOTION;
            if may_wait {
                room.min(self.wait + next.interval / GROWTH_PARTS)
            } else {
                Duration::ZERO
            }
        });
        self.prompted = Some(Prompted {
            due: now,
            told: None,
            drawn: None,
            meant_for: next,
        });
        Some(if self.wait < LEAST_WAIT {
            now
        } else {
            now + self.wait
        })
    }

    /// Notes that the program is told at `now`.
    pub(crate) fn told(&mut self, now: Duration) {
        if let Some(prompted) = &mut self.prompted
            && prompted.told.is_none()
        {
            prompted.told = Some(now);
        }
    }

    /// Notes that the program is not told after all: its window is hidden.
    pub(crate) fn forget(&mut self) {
        self.prompted = None;
        self.in_a_row = 0;
    }

    /// Notes that the program drew in its window at `now`.
    ///
    /// Drawing in several parts, it is done with the last.
    pub(crate) fn drawn(&mut self, now: Duration) {
        if let Some(prompted) = &mut self.prompted
            && prompted.told.is_some()
        {
            prompted.drawn = Some(now);
        }
    }

    /// Judges the last frame, if it was drawn; returns how it was late, if
    /// waiting made it so.
    ///
    /// It is for when the program can be told of the next, before
    /// [`Self::plan`].
    pub(crate) fn judge(&mut self) -> Option<MissedByWaiting> {
        let Prompted {
            due,
            told: Some(told),
            drawn: Some(drawn),
            meant_for,
        } = self.prompted?
        else {
            return None;
        };
        self.prompted = None;
        let Some(next) = meant_for else {
            self.in_a_row = 0;
            return None;
        };
        let cost = drawn.saturating_sub(told);
        if cost < next.interval * PAUSE_REFRESHES {
            self.trust.note(cost, next.least_reserve());
        }
        if drawn <= next.time {
            self.in_a_row = self.in_a_row.saturating_add(1);
            return None;
        }
        self.in_a_row = 0;
        let waited = told.saturating_sub(due);
        // Telling it at once takes a moment, too, which is no wait.
        if waited < LEAST_WAIT || due + cost > next.time {
            return None;
        }
        self.trust.missed();
        Some(MissedByWaiting { cost, waited })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The time between refreshes at 165 Hz.
    const FAST: Duration = Duration::from_micros(6060);

    /// The time between refreshes at 60 Hz.
    const SLOW: Duration = Duration::from_micros(16_667);

    /// How many frames have a quick program told as late as it can be.
    const STEADY: u32 = 1200;

    /// How long after a refresh vaht has drawn, and could tell programs.
    const VAHT_DRAWS: Duration = Duration::from_millis(1);

    /// An output showing one window, refresh after refresh.
    struct Run {
        /// Decides when its program is told.
        prompt: DrawPrompt,
        /// When the last refresh was.
        refreshed: Duration,
        /// The time between refreshes.
        interval: Duration,
        /// Whether that varies.
        is_variable: bool,
        /// How long the last frame waited.
        waited: Duration,
        /// Which frames, by number, waiting made late.
        missed: Vec<u32>,
        /// How many frames there were.
        frames: u32,
    }

    impl Run {
        fn at(interval: Duration) -> Self {
            Self {
                prompt: DrawPrompt::default(),
                refreshed: Duration::from_secs(1),
                interval,
                is_variable: false,
                waited: Duration::ZERO,
                missed: Vec::new(),
                frames: 0,
            }
        }

        /// Returns the last refresh.
        fn refresh(&self) -> LastRefresh {
            LastRefresh {
                time: self.refreshed,
                interval: self.interval,
                is_variable: self.is_variable,
            }
        }

        /// Has the program told, and draw for `cost`; the next refresh after
        /// that is the last then.
        fn frame(&mut self, cost: Duration) {
            let due = self.refreshed + VAHT_DRAWS;
            let refresh = self.refresh();
            let told = self
                .prompt
                .plan(due, Some(refresh))
                .expect("the last frame was drawn");
            self.prompt.told(told);
            self.waited = told.saturating_sub(due);
            let drawn = told + cost;
            self.prompt.drawn(drawn);
            if self.prompt.judge().is_some() {
                self.missed.push(self.frames);
            }
            self.frames += 1;
            while self.refreshed < drawn {
                self.refreshed += self.interval;
            }
        }

        fn frames(&mut self, count: u32, cost: Duration) {
            for _ in 0..count {
                self.frame(cost);
            }
        }
    }

    #[test]
    fn a_quick_steady_program_is_told_later_and_is_in_time() {
        for interval in [FAST, SLOW] {
            let mut run = Run::at(interval);
            run.frames(STEADY, Duration::from_micros(300));
            assert_eq!(run.waited + VAHT_DRAWS + interval * 3 / 5, interval);
            assert_eq!(run.missed, Vec::<u32>::new());
        }
    }

    #[test]
    fn a_program_that_needs_the_time_is_told_at_once() {
        let mut run = Run::at(FAST);
        run.frames(5000, Duration::from_millis(3));
        assert_eq!(run.waited, Duration::ZERO);
        assert_eq!(run.missed, Vec::<u32>::new());
    }

    #[test]
    fn with_variable_refresh_a_program_is_told_at_once() {
        let mut run = Run::at(FAST);
        run.frames(STEADY, Duration::from_micros(300));
        assert!(!run.waited.is_zero());
        run.is_variable = true;
        for _ in 0..STEADY {
            run.frame(Duration::from_micros(300));
            assert_eq!(run.waited, Duration::ZERO);
        }
    }

    #[test]
    fn without_a_refresh_to_come_a_program_is_told_at_once() {
        let mut run = Run::at(FAST);
        run.frames(STEADY, Duration::from_micros(300));
        let later = run.refreshed + FAST * 3;
        let refresh = run.refresh();
        assert_eq!(run.prompt.plan(later, Some(refresh)), Some(later));
        run.prompt.told(later);
        run.prompt.drawn(later);
        run.prompt.judge();
        assert_eq!(run.prompt.plan(later, None), Some(later));
    }

    #[test]
    fn after_a_pause_a_program_is_told_at_once_until_it_is_in_motion() {
        let mut run = Run::at(SLOW);
        run.frames(STEADY, Duration::from_micros(300));
        run.frame(Duration::from_secs(5));
        for _ in 0..IN_MOTION {
            run.frame(Duration::from_micros(300));
            assert_eq!(run.waited, Duration::ZERO);
        }
        run.frames(100, Duration::from_micros(300));
        assert!(!run.waited.is_zero(), "the pause said nothing against it");
        assert_eq!(run.missed, Vec::<u32>::new());
    }

    #[test]
    fn the_wait_grows_a_little_at_a_time_and_ends_at_once() {
        let mut run = Run::at(SLOW);
        let mut before = Duration::ZERO;
        for _ in 0..STEADY {
            run.frame(Duration::from_micros(300));
            assert!(run.waited <= before.max(LEAST_WAIT) + SLOW / GROWTH_PARTS);
            before = run.waited;
        }
        run.frame(Duration::from_millis(9));
        run.frame(Duration::from_micros(300));
        assert_eq!(run.waited, Duration::ZERO);
        assert_eq!(run.missed, Vec::<u32>::new());
    }

    #[test]
    fn a_picture_late_by_waiting_is_told_of_once_in_a_long_while() {
        let mut run = Run::at(FAST);
        run.frames(STEADY, Duration::from_micros(300));
        run.frame(Duration::from_millis(4));
        assert_eq!(run.missed, [STEADY]);
        for _ in 0..1999 {
            run.frame(Duration::from_micros(300));
            assert_eq!(run.waited, Duration::ZERO);
        }
        run.frames(200, Duration::from_micros(300));
        assert!(!run.waited.is_zero());
    }

    #[test]
    fn a_picture_that_would_have_been_late_anyway_is_not_held_against_waiting() {
        let mut run = Run::at(FAST);
        run.frames(STEADY, Duration::from_micros(300));
        run.frame(Duration::from_millis(8));
        assert_eq!(run.missed, Vec::<u32>::new());
    }

    #[test]
    fn a_program_slow_every_so_often_falls_into_no_rhythm_of_misses() {
        const FRAMES: u32 = 300_000;
        // Slow by just enough to be late only when it waited, at any beat.
        for beat in [7, 60, 121, 500, 1001, 1500, 3000, 10_000, 30_000] {
            let mut run = Run::at(FAST);
            for number in 1..=FRAMES {
                let is_slow = number % beat == 0;
                run.frame(Duration::from_micros(if is_slow { 4500 } else { 300 }));
            }
            assert!(
                run.missed.len() <= 5,
                "every {beat} frames: missed {:?}",
                run.missed
            );
        }
    }

    #[test]
    fn the_moment_it_takes_to_tell_a_program_is_no_wait() {
        let mut run = Run::at(FAST);
        let due = run.refreshed + VAHT_DRAWS;
        let refresh = run.refresh();
        assert_eq!(run.prompt.plan(due, Some(refresh)), Some(due));
        run.prompt.told(due + Duration::from_micros(5));
        run.prompt
            .drawn(run.refreshed + FAST + Duration::from_micros(3));
        assert_eq!(run.prompt.judge(), None);
    }

    #[test]
    fn a_picture_drawn_in_parts_is_judged_by_the_last() {
        let mut run = Run::at(FAST);
        run.frames(STEADY, Duration::from_micros(300));
        let due = run.refreshed + VAHT_DRAWS;
        let refresh = run.refresh();
        let told = run
            .prompt
            .plan(due, Some(refresh))
            .expect("the last frame was drawn");
        run.prompt.told(told);
        run.prompt.drawn(told + Duration::from_micros(100));
        let cost = Duration::from_millis(4);
        run.prompt.drawn(told + cost);
        let waited = told.saturating_sub(due);
        assert_eq!(run.prompt.judge(), Some(MissedByWaiting { cost, waited }));
    }

    #[test]
    fn a_program_about_to_be_told_is_not_told_again() {
        let mut run = Run::at(SLOW);
        run.frames(STEADY, Duration::from_micros(300));
        let refresh = run.refresh();
        let due = run.refreshed + VAHT_DRAWS;
        assert!(run.prompt.plan(due, Some(refresh)) > Some(due));
        assert_eq!(run.prompt.plan(due + VAHT_DRAWS, Some(refresh)), None);
        run.prompt.forget();
        assert_eq!(run.prompt.plan(due, Some(refresh)), Some(due));
    }

    #[test]
    fn a_picture_long_in_coming_is_measured_from_when_it_was_first_asked_for() {
        let mut run = Run::at(SLOW);
        run.frames(STEADY, Duration::from_micros(300));
        run.frame(Duration::from_micros(300));
        let due = run.refreshed + VAHT_DRAWS;
        let told = run
            .prompt
            .plan(due, Some(run.refresh()))
            .expect("the last frame was drawn");
        run.prompt.told(told);
        // Another window had the output drawn meanwhile.
        let again = due + SLOW;
        run.refreshed += SLOW;
        let refresh = run.refresh();
        assert_eq!(run.prompt.plan(again, Some(refresh)), Some(again));
        run.prompt.told(again);
        run.prompt.drawn(again + Duration::from_micros(300));
        run.prompt.judge();
        assert_eq!(run.prompt.in_a_row, 0);
    }
}
