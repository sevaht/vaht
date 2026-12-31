//! Telling clients when their frames showed (`wp_presentation`), which
//! video players and games pace themselves by.
//!
//! After an output's frame is drawn, the scene hands over the presentation
//! feedback of the surfaces in it
//! ([`crate::scene::OutputSurfaces::presentation_feedback`]). An output reports the
//! moment it showed the frame (the page flip), with its own count of
//! refreshes; outputs with no such moment (headless, and a window in a
//! host compositor) report at once, counting their own frames
//! ([`FrameCounter`]).

use std::cell::Cell;
use std::collections::HashMap;
use std::time::Duration;

use smithay::backend::drm::DrmEventMetadata;
use smithay::backend::drm::DrmEventTime;
use smithay::desktop::utils::OutputPresentationFeedback;
use smithay::output::Output;
use smithay::reexports::wayland_protocols::wp::presentation_time::server::{
    wp_presentation_feedback::Kind,
};
use smithay::utils::{Clock, Monotonic};
use smithay::wayland::presentation::Refresh;

use crate::draw_prompt::LastRefresh;

/// The refresh rate assumed of an output that names none, in millihertz.
const DEFAULT_REFRESH_MILLIHERTZ: u64 = 60_000;

/// Returns the time between `output`'s refreshes, at its mode's rate.
pub(crate) fn frame_interval(output: &Output) -> Duration {
    let millihertz = output
        .current_mode()
        .and_then(|mode| u64::try_from(mode.refresh).ok())
        .filter(|millihertz| *millihertz > 0)
        .unwrap_or(DEFAULT_REFRESH_MILLIHERTZ);
    interval_at(millihertz)
}

/// Returns the time between refreshes at `millihertz`.
pub(crate) fn interval_at(millihertz: u64) -> Duration {
    Duration::from_nanos(1_000_000_000_000 / millihertz.max(1))
}

/// The last refresh of an output, kept with it.
#[derive(Debug, Default)]
struct KeptRefresh(Cell<Option<LastRefresh>>);

/// Keeps `refresh` as the last of `output`.
pub(crate) fn keep_refresh(output: &Output, refresh: LastRefresh) {
    output
        .user_data()
        .get_or_insert(KeptRefresh::default)
        .0
        .set(Some(refresh));
}

/// Returns the last refresh of `output` that showed a new frame, if it reports
/// when it shows them.
pub(crate) fn last_refresh(output: &Output) -> Option<LastRefresh> {
    output.user_data().get::<KeptRefresh>()?.0.get()
}

/// Returns when an output showed a frame, by the monotonic clock.
///
/// It is as its page flip reports, or `now` if it did not (or reported the
/// wall-clock time, which clients asked for monotonic time cannot use).
pub(crate) fn shown_at(metadata: Option<&DrmEventMetadata>, now: Duration) -> Duration {
    match metadata.map(|metadata| metadata.time) {
        Some(DrmEventTime::Monotonic(time)) => time,
        Some(DrmEventTime::Realtime(_)) | None => now,
    }
}

/// Returns the monotonic clock's time now.
pub(crate) fn now() -> Duration {
    Clock::<Monotonic>::new().now().into()
}

/// What a frame's presentation feedback waits under until the frame shows.
///
/// A frame is told apart from the others of its output, and the feedback stays
/// where the scene's surfaces are, with no part of the renderer's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct PresentationTicket(u64);

/// Hands out [`PresentationTicket`]s, each different from the last.
#[derive(Debug, Default)]
pub(crate) struct PresentationTickets {
    /// How many it has handed out.
    issued: u64,
}

impl PresentationTickets {
    /// Returns a ticket no other has been.
    pub(crate) const fn issue(&mut self) -> PresentationTicket {
        self.issued = self.issued.wrapping_add(1);
        PresentationTicket(self.issued)
    }
}

/// When and how a frame showed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FrameShown {
    /// The frame.
    pub(crate) ticket: PresentationTicket,
    /// When it showed, by the monotonic clock.
    pub(crate) time: Duration,
    /// Which refresh of the output it was.
    pub(crate) sequence: u64,
    /// The time between the output's refreshes (at most, when its rate
    /// varies).
    pub(crate) interval: Duration,
    /// Whether the output's refresh rate varies.
    pub(crate) is_variable: bool,
    /// How the frame showed.
    pub(crate) kind: Kind,
}

impl FrameShown {
    /// Returns the refresh that showed it.
    pub(crate) const fn refresh(&self) -> LastRefresh {
        LastRefresh {
            time: self.time,
            interval: self.interval,
            is_variable: self.is_variable,
        }
    }
}

/// The presentation feedback of the frames sent to outputs and not shown
/// yet: one of each output at most.
///
/// Clients are told that a frame let go of here was never shown.
#[derive(Debug, Default)]
pub(crate) struct PresentationQueue {
    /// What each waiting frame's clients are to be told.
    waiting: HashMap<PresentationTicket, OutputPresentationFeedback>,
}

impl PresentationQueue {
    /// Keeps `feedback` until the frame of `ticket` shows.
    ///
    /// An earlier frame of its output still waiting never showed.
    pub(crate) fn wait(
        &mut self,
        ticket: PresentationTicket,
        feedback: OutputPresentationFeedback,
    ) {
        if let Some(output) = feedback.output() {
            self.forget(&output);
        }
        self.waiting.insert(ticket, feedback);
    }

    /// Lets go of what waits on a frame of `output`, which will not show it,
    /// and of any output that is gone.
    pub(crate) fn forget(&mut self, output: &Output) {
        self.waiting
            .retain(|_, feedback| feedback.output().is_some_and(|kept| kept != *output));
    }

    /// Tells the clients waiting on `shown`'s frame it showed; a frame
    /// nobody waits on is ignored.
    pub(crate) fn report(&mut self, shown: FrameShown) {
        let Some(mut feedback) = self.waiting.remove(&shown.ticket) else {
            return;
        };
        let refresh = if shown.is_variable {
            Refresh::variable(shown.interval)
        } else {
            Refresh::fixed(shown.interval)
        };
        feedback.presented::<_, Monotonic>(shown.time, refresh, shown.sequence, shown.kind);
    }

    /// Returns how many frames wait to show.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.waiting.len()
    }
}

/// How an output's page flip shows a frame.
pub(crate) const PAGE_FLIP: Kind = Kind::Vsync.union(Kind::HwClock).union(Kind::HwCompletion);

/// The frames an output with no page flip has shown, which number its
/// presentations.
#[derive(Debug, Default)]
pub(crate) struct FrameCounter {
    /// How many frames it has shown.
    shown: u64,
}

impl FrameCounter {
    /// Returns that the frame of `ticket` showed now on an output refreshing
    /// every `interval`.
    pub(crate) fn shown_now(
        &mut self,
        interval: Duration,
        ticket: PresentationTicket,
    ) -> FrameShown {
        self.shown = self.shown.wrapping_add(1);
        FrameShown {
            ticket,
            time: now(),
            sequence: self.shown,
            interval,
            is_variable: false,
            kind: Kind::empty(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_interval_follows_the_refresh_rate() {
        assert_eq!(interval_at(60_000), Duration::from_nanos(16_666_666));
        assert_eq!(interval_at(144_000), Duration::from_nanos(6_944_444));
        assert_eq!(
            interval_at(0),
            Duration::from_secs(1000),
            "never divides by zero"
        );
    }

    #[test]
    fn an_output_without_a_mode_refreshes_at_60_hz() {
        assert_eq!(frame_interval(&output("NONE")), interval_at(60_000));
    }

    #[test]
    fn a_frame_shows_when_the_output_says() {
        let now = Duration::from_secs(9);
        let flip = |time| DrmEventMetadata { time, sequence: 1 };
        let at = Duration::from_secs(5);
        assert_eq!(shown_at(Some(&flip(DrmEventTime::Monotonic(at))), now), at);
        assert_eq!(
            shown_at(
                Some(&flip(DrmEventTime::Realtime(std::time::SystemTime::now()))),
                now
            ),
            now,
            "wall-clock time is not the clients' clock"
        );
        assert_eq!(shown_at(None, now), now);
    }

    #[test]
    fn tickets_are_all_different() {
        let mut tickets = PresentationTickets::default();
        let first = tickets.issue();
        let second = tickets.issue();
        assert_ne!(first, second);
    }

    #[test]
    fn a_frame_nobody_waits_on_is_ignored() {
        let mut tickets = PresentationTickets::default();
        let mut queue = PresentationQueue::default();
        queue.report(FrameShown {
            ticket: tickets.issue(),
            time: Duration::from_secs(1),
            sequence: 1,
            interval: Duration::from_millis(16),
            is_variable: false,
            kind: PAGE_FLIP,
        });
        assert_eq!(queue.len(), 0);
    }

    /// Returns an output called `name`.
    fn output(name: &str) -> Output {
        Output::new(
            name.to_owned(),
            smithay::output::PhysicalProperties {
                size: (0, 0).into(),
                subpixel: smithay::output::Subpixel::Unknown,
                make: String::new(),
                model: String::new(),
                serial_number: String::new(),
            },
        )
    }

    #[test]
    fn a_frame_shown_is_told_once() {
        let (output, beside) = (output("TEST"), output("BESIDE"));
        let mut tickets = PresentationTickets::default();
        let (waiting, other) = (tickets.issue(), tickets.issue());
        let mut queue = PresentationQueue::default();
        queue.wait(waiting, OutputPresentationFeedback::new(&output));
        queue.wait(other, OutputPresentationFeedback::new(&beside));
        let shown = FrameShown {
            ticket: waiting,
            time: Duration::from_secs(1),
            sequence: 1,
            interval: Duration::from_millis(16),
            is_variable: false,
            kind: PAGE_FLIP,
        };
        queue.report(shown);
        assert_eq!(queue.len(), 1, "only the frame that showed is let go");
        queue.report(shown);
        assert_eq!(queue.len(), 1, "and it is let go once");
    }

    #[test]
    fn a_frame_that_never_shows_is_let_go_of() {
        let (output, beside) = (output("TEST"), output("BESIDE"));
        let mut tickets = PresentationTickets::default();
        let mut queue = PresentationQueue::default();
        queue.wait(tickets.issue(), OutputPresentationFeedback::new(&beside));
        queue.wait(tickets.issue(), OutputPresentationFeedback::new(&output));
        queue.wait(tickets.issue(), OutputPresentationFeedback::new(&output));
        assert_eq!(queue.len(), 2, "a later frame of an output takes its place");
        queue.forget(&output);
        assert_eq!(queue.len(), 1, "as does the output going dark");
        drop(beside);
        queue.forget(&output);
        assert_eq!(queue.len(), 0, "and one unplugged");
    }
}
