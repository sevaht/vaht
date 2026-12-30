//! When to begin drawing an output's frame, so it shows what is newest.
//!
//! A frame drawn right after a refresh waits for the next one, and what
//! happened meanwhile (input, a program's new picture) is not in it. So under
//! a fullscreen window, a game or a video, vaht begins later: before the next
//! refresh by twice the longest a frame took of late, and by three fifths of the
//! time between refreshes at least.
//!
//! A frame that is not ready in time is a stutter, which is worse than any
//! delay. So a frame is drawn at once whenever anything is in doubt: the
//! output rested (the GPU takes 10 ms and more to wake), one took long in the
//! last minute, or waiting made one miss its refresh. It is drawn at once on
//! the desktop too, where opening a window alone may take the GPU 13 ms.
//!
//! An output whose refresh follows its frames (VRR) shows none sooner than its
//! shortest time between refreshes after the last, so there a frame that is due
//! before that waits in the same way. One that is due later, of a game slower
//! than the output, is drawn at once and shown at once.

use std::time::Duration;

use super::plan::TopWindow;

/// How long the time a frame took is remembered, in [`SPAN`]s.
const SPANS: usize = 12;

/// The time one entry of the remembered times stands for.
const SPAN: Duration = Duration::from_secs(5);

/// How long a window is fullscreen before its frames are watched: the first
/// ones, which make room for it, are slow.
const SETTLING: Duration = Duration::from_secs(1);

/// How long a window is fullscreen before any of its frames waits.
const LEARNING: Duration = Duration::from_secs(3);

/// How many frames show in a row, a refresh apart, before one waits.
const IN_MOTION: u32 = 10;

/// How many times the longest a frame took of late is left free.
///
/// Times that grow keep growing: as a menu opened on another output, frames
/// took under 5 ms, then 7.7, then 10.8.
const RESERVE_TIMES: u32 = 2;

/// The least left free, in fifths of the time between refreshes.
///
/// Under a fullscreen window on a 60 Hz output, frames took up to 8.4 ms while
/// windows opened on others; this leaves 10 ms.
const LEAST_RESERVE_FIFTHS: u32 = 3;

/// A wait shorter than this is not worth a timer.
const LEAST_WAIT: Duration = Duration::from_micros(500);

/// How long frames are drawn at once after waiting made one miss its
/// refresh; it doubles each time, up to [`LONGEST_DISTRUST`].
const FIRST_DISTRUST: Duration = Duration::from_secs(60);

/// The longest frames are drawn at once after one missed its refresh.
const LONGEST_DISTRUST: Duration = Duration::from_secs(3600);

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

/// The longest a frame took in each of the last [`SPANS`] spans of time.
#[derive(Debug, Default)]
struct RecentCosts {
    /// The longest of each span, that of span `n` at `n % SPANS`.
    longest: [Duration; SPANS],
    /// The number of the newest span.
    newest: u128,
}

impl RecentCosts {
    /// Notes at `now` that a frame took `cost`.
    fn note(&mut self, now: Duration, cost: Duration) {
        let span = now.as_nanos() / SPAN.as_nanos();
        let passed = usize::try_from(span.saturating_sub(self.newest)).unwrap_or(SPANS);
        for step in 1..=passed.min(SPANS) {
            self.longest[Self::place(self.newest + step as u128)] = Duration::ZERO;
        }
        if passed >= SPANS {
            self.longest = [Duration::ZERO; SPANS];
        }
        self.newest = self.newest.max(span);
        let entry = &mut self.longest[Self::place(self.newest)];
        *entry = (*entry).max(cost);
    }

    /// Returns where span `span` is kept.
    fn place(span: u128) -> usize {
        usize::try_from(span % SPANS as u128).unwrap_or_default()
    }

    /// Returns the longest a frame took lately.
    fn longest(&self) -> Duration {
        self.longest.iter().copied().max().unwrap_or_default()
    }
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
    /// How long frames in motion took lately under that window.
    costs: RecentCosts,
    /// When the output last showed a new frame.
    shown_at: Option<Duration>,
    /// How many frames showed in a row, each a refresh after the last.
    in_a_row: u32,
    /// How long that frame took, once it is ready.
    cost: Option<Duration>,
    /// The refresh a frame that waited is meant for.
    meant_for: Option<Duration>,
    /// Until when frames are drawn at once, as one missed its refresh.
    distrusted_until: Duration,
    /// How long the next miss has frames drawn at once.
    distrust: Option<Duration>,
}

impl DrawStart {
    /// Returns one for an output that refreshes as `refresh` says.
    pub(super) fn new(refresh: RefreshTiming) -> Self {
        Self {
            refresh,
            planned: None,
            begun: None,
            fullscreen_since: None,
            costs: RecentCosts::default(),
            shown_at: None,
            in_a_row: 0,
            cost: None,
            meant_for: None,
            distrusted_until: Duration::ZERO,
            distrust: None,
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
                self.costs = RecentCosts::default();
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
        let is_learned = self
            .fullscreen_since
            .is_some_and(|since| now.saturating_sub(since) >= LEARNING);
        if !is_learned || self.in_a_row < IN_MOTION || now < self.distrusted_until {
            return now;
        }
        let Some(next) = self.next_refresh(now) else {
            return now;
        };
        let reserve = (self.costs.longest() * RESERVE_TIMES)
            .max(self.refresh.interval * LEAST_RESERVE_FIFTHS / 5);
        let begin = next
            .saturating_sub(self.refresh.blanking)
            .saturating_sub(reserve);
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
            self.costs.note(now, cost);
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
        let distrust = self.distrust.unwrap_or(FIRST_DISTRUST);
        self.distrusted_until = shown_at + distrust;
        self.distrust = Some((distrust * 2).min(LONGEST_DISTRUST));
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
        self.costs.longest()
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
        let (start, now) = after(ms(4000), ms(2));
        assert_eq!(start.begin_at(now), now + ms(3));
    }

    #[test]
    fn frames_that_take_longer_begin_sooner() {
        let (start, now) = after(ms(4000), ms(4));
        assert_eq!(start.begin_at(now), now + ms(1));
        let (start, now) = after(ms(4000), ms(5));
        assert_eq!(start.begin_at(now), now, "no time is left to wait");
    }

    #[test]
    fn a_slow_frame_and_a_slower_one_after_it_do_not_miss_by_waiting() {
        let (mut start, mut now) = after(ms(4000), ms(2));
        for cost in [ms(5), ms(8)] {
            let (shown_at, shown) = draw(&mut start, now, cost);
            assert_eq!(shown, Shown::InTime, "one of {cost:?}");
            now = shown_at;
        }
    }

    #[test]
    fn a_frame_is_drawn_at_once_until_enough_is_known() {
        let (start, now) = after(ms(2000), ms(2));
        assert_eq!(start.begin_at(now), now);
    }

    #[test]
    fn a_frame_is_drawn_at_once_on_the_desktop() {
        let (mut start, now) = after(ms(4000), ms(2));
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
        while shown_at < ms(4000) {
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
        let (mut start, now) = after(ms(4000), ms(2));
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
        let (mut start, now) = after(ms(4000), ms(2));
        let (mut now, _) = draw(&mut start, now + ms(500), ms(30));
        for _ in 0..=IN_MOTION {
            now = draw(&mut start, now, ms(2)).0;
        }
        assert_eq!(start.begin_at(now), now + ms(3));
    }

    #[test]
    fn a_slow_frame_has_the_next_drawn_at_once_for_a_minute() {
        let (mut start, now) = after(ms(4000), ms(2));
        let (slow, _) = draw(&mut start, now, ms(9));
        let mut now = slow;
        while now < slow + ms(50_000) {
            assert_eq!(start.begin_at(now), now);
            now = draw(&mut start, now, ms(2)).0;
        }
        while now < slow + ms(70_000) {
            now = draw(&mut start, now, ms(2)).0;
        }
        assert!(start.begin_at(now) > now);
    }

    #[test]
    fn a_miss_by_waiting_is_told_and_distrusted_longer_each_time() {
        let (mut start, now) = after(ms(4000), ms(2));
        let (missed_at, shown) = draw(&mut start, now, ms(7));
        assert_eq!(shown, Shown::MissedByWaiting(ms(7)));
        assert_eq!(start.distrusted_until, missed_at + FIRST_DISTRUST);
        let mut now = missed_at;
        while start.begin_at(now) == now {
            now = draw(&mut start, now, ms(2)).0;
        }
        assert!(now >= missed_at + FIRST_DISTRUST);
        let (missed_at, shown) = draw(&mut start, now, ms(7));
        assert_eq!(shown, Shown::MissedByWaiting(ms(7)));
        assert_eq!(start.distrusted_until, missed_at + FIRST_DISTRUST * 2);
    }

    #[test]
    fn the_slow_frames_of_becoming_fullscreen_do_not_count() {
        let mut start = DrawStart::new(REFRESH);
        start.follow_top(Duration::ZERO, TopWindow::Fullscreen);
        let mut now = Duration::ZERO;
        while now < ms(4000) {
            let cost = if now < ms(500) { ms(8) } else { ms(2) };
            now = draw(&mut start, now, cost).0;
        }
        assert_eq!(start.begin_at(now), now + ms(3));
    }

    #[test]
    fn a_frame_late_whenever_it_began_is_not_missed_by_waiting() {
        let (mut start, now) = after(ms(4000), ms(2));
        assert_eq!(draw(&mut start, now, ms(100)).1, Shown::InTime);
    }

    #[test]
    fn a_frame_that_could_not_be_drawn_is_tried_a_refresh_later() {
        let (mut start, now) = after(ms(4000), ms(2));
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
