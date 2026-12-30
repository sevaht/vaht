//! When to begin drawing an output's frame, so it shows what is newest.
//!
//! A frame drawn right after a refresh waits for the next one, and what
//! happened meanwhile (input, a program's new picture) is not in it. So under
//! a fullscreen window, a game or a video, vaht begins later: before the next
//! refresh by twice the longest a frame took of late ([`WaitingTrust`]), and by
//! three fifths of the time between refreshes at least.
//!
//! A frame that is not ready in time is a stutter, which is worse than any
//! delay. So a frame is drawn at once whenever anything is in doubt: the
//! output rested (the GPU takes 10 ms and more to wake), or too few in a row
//! would have been in time had they waited. It is drawn at once on the desktop
//! too, where opening a window alone may take the GPU 13 ms.
//!
//! An output whose refresh follows its frames (VRR) shows none sooner than its
//! shortest time between refreshes after the last, so there a frame that is due
//! before that waits in the same way. One that is due later, of a game slower
//! than the output, is drawn at once and shown at once.

use std::time::Duration;

use super::plan::TopWindow;
use crate::waiting_trust::WaitingTrust;

/// How long a window is fullscreen before its frames are watched: the first
/// ones, which make room for it, are slow.
const SETTLING: Duration = Duration::from_secs(1);

/// How many frames show in a row, a refresh apart, before one waits.
const IN_MOTION: u32 = 10;

/// The least left free, in fifths of the time between refreshes.
///
/// Under a fullscreen window on a 60 Hz output, frames took up to 8.4 ms while
/// windows opened on others; this leaves 10 ms.
const LEAST_RESERVE_FIFTHS: u32 = 3;

/// A wait shorter than this is not worth a timer.
const LEAST_WAIT: Duration = Duration::from_micros(500);

/// The log target of the trace of every frame: how long it took to be ready,
/// and whether it waited.
pub(super) const TRACE_TARGET: &str = "vaht_compositor::draw_start::trace";

/// How an output refreshes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct RefreshTiming {
    /// The time between its refreshes; the shortest, if that follows its frames.
    pub(super) interval: Duration,
    /// The part of it in which no line is sent.
    ///
    /// A new picture is taken up when it begins, and is reported as shown when
    /// it ends.
    pub(super) blanking: Duration,
}

impl RefreshTiming {
    /// Returns the least that is left free before a refresh.
    fn least_reserve(self) -> Duration {
        self.interval * LEAST_RESERVE_FIFTHS / 5
    }
}

/// When a frame that is due begins, by the monotonic clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Planned {
    /// When it came due.
    due: Duration,
    /// When it begins: then, or later so as to show what is newest.
    begin: Duration,
}

/// How a frame that was sent to the output did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Shown {
    /// As soon as it would have, begun at once.
    InTime,
    /// Later than it would have, begun at once; it took this long to be ready.
    MissedByWaiting(Duration),
}

/// Decides when an output's frames begin. Every time is by the monotonic
/// clock, which page flips are reported by.
#[derive(Debug)]
pub(super) struct DrawStart {
    /// How the output refreshes.
    refresh: RefreshTiming,
    /// The frame that is due, if one is.
    planned: Option<Planned>,
    /// The frame being drawn or on its way.
    begun: Option<Planned>,
    /// Since when a fullscreen window is on top, if one is.
    fullscreen_since: Option<Duration>,
    /// Whether frames in motion under that window may wait.
    trust: WaitingTrust,
    /// When the output last showed a new frame.
    shown_at: Option<Duration>,
    /// How many frames showed in a row, each a refresh after the last.
    in_a_row: u32,
    /// How long that frame took, once it is ready.
    cost: Option<Duration>,
    /// The refresh a frame that waited is meant for.
    meant_for: Option<Duration>,
}

impl DrawStart {
    /// Returns one for an output that refreshes as `refresh` says.
    pub(super) fn new(refresh: RefreshTiming) -> Self {
        Self {
            refresh,
            planned: None,
            begun: None,
            fullscreen_since: None,
            trust: WaitingTrust::default(),
            shown_at: None,
            in_a_row: 0,
            cost: None,
            meant_for: None,
        }
    }

    /// Decides at `now` when the frame that is due begins, unless that is
    /// decided.
    pub(super) fn plan(&mut self, now: Duration) {
        if self.planned.is_none() {
            let begin = self.begin_at(now);
            self.planned = Some(Planned { due: now, begin });
        }
    }

    /// Returns when the frame that is due begins, if that is decided.
    pub(super) fn planned(&self) -> Option<Duration> {
        self.planned.map(|planned| planned.begin)
    }

    /// Forgets the frame that was due.
    pub(super) const fn forget(&mut self) {
        self.planned = None;
    }

    /// Tries the frame that is due again a refresh after `now`: it could not
    /// be drawn.
    pub(super) fn postpone(&mut self, now: Duration) {
        let begin = now + self.refresh.interval;
        self.planned = Some(Planned { due: begin, begin });
    }

    /// Notes at `now` that `top` is on top on the output.
    ///
    /// How long the frames of another window took says nothing of this one's.
    pub(super) fn follow_top(&mut self, now: Duration, top: TopWindow) {
        match top {
            TopWindow::Fullscreen if self.fullscreen_since.is_none() => {
                self.fullscreen_since = Some(now);
                self.trust.start_anew();
            }
            TopWindow::Fullscreen => {}
            TopWindow::Other => self.fullscreen_since = None,
        }
    }

    /// Returns whether it is worth knowing when the GPU finishes a frame.
    pub(super) const fn is_watching(&self) -> bool {
        self.fullscreen_since.is_some()
    }

    /// Returns when a frame that is due at `now` is to begin: `now` to draw
    /// it at once.
    fn begin_at(&self, now: Duration) -> Duration {
        let may_wait = self.is_watching() && self.trust.is_earned() && self.in_a_row >= IN_MOTION;
        if !may_wait {
            return now;
        }
        let Some(next) = self.next_refresh(now) else {
            return now;
        };
        let begin = next
            .saturating_sub(self.refresh.blanking)
            .saturating_sub(self.trust.reserve(self.refresh.least_reserve()));
        if begin < now + LEAST_WAIT { now } else { begin }
    }

    /// Returns the refresh after the one that showed the last frame, if it is
    /// still to come.
    ///
    /// Later ones are not told: the output rested, and the processor and the
    /// GPU have slowed down.
    fn next_refresh(&self, now: Duration) -> Option<Duration> {
        self.shown_at
            .map(|shown_at| shown_at + self.refresh.interval)
            .filter(|next| *next > now)
    }

    /// Notes that the frame that was due is being drawn.
    pub(super) fn begin(&mut self) {
        self.begun = self.planned.take();
        self.cost = None;
        self.meant_for = None;
        let Some(Planned { due, begin }) = self.begun else {
            return;
        };
        let next = self.next_refresh(begin);
        if next.is_none() {
            self.in_a_row = 0;
        }
        self.meant_for = next.filter(|_| begin > due);
    }

    /// Notes at `now` that the frame drawn was sent to the output, or that the
    /// GPU finished it: the later of the two is when it was ready.
    pub(super) fn ready(&mut self, now: Duration) {
        let Some(begun) = self.begun else {
            return;
        };
        let cost = now.saturating_sub(begun.begin);
        self.cost = Some(cost);
        let has_settled = self
            .fullscreen_since
            .is_some_and(|since| now.saturating_sub(since) >= SETTLING);
        if has_settled && self.in_a_row > 0 {
            self.trust.note(cost, self.refresh.least_reserve());
        }
    }

    /// Notes that the output showed the frame at `shown_at`; returns how it
    /// did.
    pub(super) fn shown(&mut self, shown_at: Duration) -> Shown {
        let RefreshTiming { interval, blanking } = self.refresh;
        let is_next = self
            .shown_at
            .is_some_and(|last| shown_at.saturating_sub(last) < interval * 3 / 2);
        self.in_a_row = if is_next {
            self.in_a_row.saturating_add(1)
        } else {
            0
        };
        self.shown_at = Some(shown_at);
        let (Some(begun), Some(meant_for), Some(cost)) =
            (self.begun.take(), self.meant_for.take(), self.cost)
        else {
            return Shown::InTime;
        };
        // One that took so long would have been late begun at once, too.
        let is_late = shown_at > meant_for + interval / 2;
        if !is_late || begun.due + cost + blanking > meant_for {
            return Shown::InTime;
        }
        self.trust.missed();
        Shown::MissedByWaiting(cost)
    }

    /// Returns how long the frame on its way took, once it is ready.
    pub(super) const fn cost(&self) -> Option<Duration> {
        self.cost
    }

    /// Returns whether the frame on its way waited to begin.
    pub(super) const fn has_waited(&self) -> bool {
        self.meant_for.is_some()
    }

    /// Returns the longest a frame took lately.
    pub(super) fn longest(&self) -> Duration {
        self.trust.longest()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An output that refreshes each 10 ms, 1 ms of which is blank.
    const REFRESH: RefreshTiming = RefreshTiming {
        interval: Duration::from_millis(10),
        blanking: Duration::from_millis(1),
    };

    /// How long quick frames are watched before one waits, and a little more.
    const STEADY: Duration = Duration::from_secs(12);

    const fn ms(milliseconds: u64) -> Duration {
        Duration::from_millis(milliseconds)
    }

    /// Draws a frame due at `due` that takes `cost`, shown at the first
    /// refresh after it is ready; returns when that is, and how it did.
    fn draw(start: &mut DrawStart, due: Duration, cost: Duration) -> (Duration, Shown) {
        start.plan(due);
        let begin = start.planned().expect("it was just decided");
        start.begin();
        start.ready(begin + cost);
        let ready = (begin + cost + REFRESH.blanking).as_nanos();
        let refreshes = ready.div_ceil(REFRESH.interval.as_nanos());
        let shown_at = REFRESH.interval * u32::try_from(refreshes).expect("a short test");
        (shown_at, start.shown(shown_at))
    }

    /// Returns one that watched a fullscreen window's frames, each of `cost`,
    /// from the start for `time`, and when the last of them showed.
    fn after(time: Duration, cost: Duration) -> (DrawStart, Duration) {
        let mut start = DrawStart::new(REFRESH);
        start.follow_top(Duration::ZERO, TopWindow::Fullscreen);
        let mut now = Duration::ZERO;
        while now < time {
            now = draw(&mut start, now, cost).0;
        }
        (start, now)
    }

    #[test]
    fn a_frame_waits_until_three_fifths_of_a_refresh_before_the_next() {
        let (start, now) = after(STEADY, ms(2));
        assert_eq!(start.begin_at(now), now + ms(3));
    }

    #[test]
    fn frames_that_take_longer_begin_sooner() {
        let (start, now) = after(STEADY, ms(4));
        assert_eq!(start.begin_at(now), now + ms(1));
        let (start, now) = after(STEADY, ms(5));
        assert_eq!(start.begin_at(now), now, "no time is left to wait");
    }

    #[test]
    fn a_slow_frame_and_a_slower_one_after_it_do_not_miss_by_waiting() {
        let (mut start, mut now) = after(STEADY, ms(2));
        for cost in [ms(5), ms(8)] {
            let (shown_at, shown) = draw(&mut start, now, cost);
            assert_eq!(shown, Shown::InTime, "one of {cost:?}");
            now = shown_at;
        }
    }

    #[test]
    fn a_frame_is_drawn_at_once_until_enough_is_known() {
        let (start, now) = after(ms(9000), ms(2));
        assert_eq!(start.begin_at(now), now);
    }

    #[test]
    fn a_frame_is_drawn_at_once_on_the_desktop() {
        let (mut start, now) = after(STEADY, ms(2));
        start.follow_top(now, TopWindow::Other);
        assert_eq!(start.begin_at(now), now);
        start.follow_top(now, TopWindow::Fullscreen);
        assert_eq!(start.begin_at(now), now, "it is learned anew");
    }

    #[test]
    fn a_game_slower_than_an_output_that_follows_it_is_never_waited_for() {
        let mut start = DrawStart::new(REFRESH);
        start.follow_top(Duration::ZERO, TopWindow::Fullscreen);
        let mut shown_at = Duration::ZERO;
        while shown_at < STEADY {
            // Its picture comes 11 ms after the last showed, not 10.
            let due = shown_at + ms(11);
            start.plan(due);
            assert_eq!(start.planned(), Some(due));
            start.begin();
            start.ready(due + ms(1));
            shown_at = due + ms(1) + REFRESH.blanking;
            assert_eq!(start.shown(shown_at), Shown::InTime);
        }
        assert_eq!(
            start.begin_at(shown_at),
            shown_at,
            "the output rested between its frames"
        );
    }

    #[test]
    fn a_frame_after_a_pause_is_drawn_at_once() {
        let (mut start, now) = after(STEADY, ms(2));
        let later = now + ms(500);
        assert_eq!(start.begin_at(later), later);
        let (shown_at, _) = draw(&mut start, later, ms(2));
        assert_eq!(
            start.begin_at(shown_at),
            shown_at,
            "and so are the first that follow it"
        );
    }

    #[test]
    fn the_first_frame_after_a_pause_does_not_count_as_a_slow_one() {
        let (mut start, now) = after(STEADY, ms(2));
        let (mut now, _) = draw(&mut start, now + ms(500), ms(30));
        for _ in 0..=IN_MOTION {
            now = draw(&mut start, now, ms(2)).0;
        }
        assert_eq!(start.begin_at(now), now + ms(3));
    }

    /// Draws quick frames from `now` until one waits; returns how many did
    /// not, and when that one is due.
    fn until_one_waits(start: &mut DrawStart, mut now: Duration) -> (u32, Duration) {
        let mut at_once = 0;
        while start.begin_at(now) == now {
            now = draw(start, now, ms(2)).0;
            at_once += 1;
        }
        (at_once, now)
    }

    #[test]
    fn a_slow_frame_has_those_after_it_drawn_at_once_until_enough_are_quick() {
        let (mut start, now) = after(STEADY, ms(2));
        let (now, shown) = draw(&mut start, now, ms(5));
        assert_eq!(shown, Shown::InTime);
        // 1000 are to be quick, and the slow one forgotten.
        let (at_once, _) = until_one_waits(&mut start, now);
        assert!((1000..=1100).contains(&at_once), "{at_once} frames");
    }

    #[test]
    fn a_game_slow_every_so_often_falls_into_no_rhythm_of_misses() {
        const FRAMES: u32 = 300_000;
        for beat in [60, 500, 1001, 3000, 10_000, 30_000] {
            let (mut start, mut now) = after(STEADY, ms(2));
            let mut missed = Vec::new();
            for number in 1..=FRAMES {
                // Late only if it waited.
                let cost = if number % beat == 0 { ms(7) } else { ms(2) };
                let (shown_at, shown) = draw(&mut start, now, cost);
                now = shown_at;
                if shown != Shown::InTime {
                    missed.push(number);
                }
            }
            assert!(missed.len() <= 6, "every {beat} frames: missed {missed:?}");
        }
    }

    #[test]
    fn a_miss_by_waiting_is_told_and_asks_for_more_quick_frames_each_time() {
        let (mut start, mut now) = after(STEADY, ms(2));
        for needed in [2000, 4000] {
            let (missed_at, shown) = draw(&mut start, now, ms(7));
            assert_eq!(shown, Shown::MissedByWaiting(ms(7)));
            let at_once;
            (at_once, now) = until_one_waits(&mut start, missed_at);
            // The first after a miss does not count: the output rested.
            assert!((needed..=needed + 1).contains(&at_once), "{at_once} frames");
        }
    }

    #[test]
    fn the_slow_frames_of_becoming_fullscreen_do_not_count() {
        let mut start = DrawStart::new(REFRESH);
        start.follow_top(Duration::ZERO, TopWindow::Fullscreen);
        let mut now = Duration::ZERO;
        while now < STEADY {
            let cost = if now < ms(500) { ms(8) } else { ms(2) };
            now = draw(&mut start, now, cost).0;
        }
        assert_eq!(start.begin_at(now), now + ms(3));
    }

    #[test]
    fn a_frame_late_whenever_it_began_is_not_missed_by_waiting() {
        let (mut start, now) = after(STEADY, ms(2));
        assert_eq!(draw(&mut start, now, ms(100)).1, Shown::InTime);
    }

    #[test]
    fn a_frame_that_could_not_be_drawn_is_tried_a_refresh_later() {
        let (mut start, now) = after(STEADY, ms(2));
        start.postpone(now);
        start.plan(now);
        assert_eq!(start.planned(), Some(now + REFRESH.interval));
        start.forget();
        assert_eq!(start.planned(), None);
    }

    #[test]
    fn a_slow_frame_that_did_not_wait_is_no_miss() {
        let (mut start, now) = after(ms(1000), ms(2));
        assert_eq!(draw(&mut start, now, ms(15)).1, Shown::InTime);
    }
}
