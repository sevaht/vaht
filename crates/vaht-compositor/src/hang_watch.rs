//! Which windows' programs have stopped answering: a ping that waited too long.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use crate::window_manager::WindowId;

/// The pings waiting for an answer, and the windows whose ping waited too long.
#[derive(Debug, Default)]
pub(crate) struct HangWatch {
    /// When each window's oldest unanswered ping was sent.
    waiting: HashMap<WindowId, Instant>,
    /// The windows that have waited longer than [`HangWatch::PATIENCE`].
    hung: HashSet<WindowId>,
}

impl HangWatch {
    /// How long a program has to answer a ping.
    ///
    /// Long enough that loading a large file does not trip it, short enough
    /// that someone trying to close a frozen window is not left wondering.
    pub(crate) const PATIENCE: Duration = Duration::from_secs(3);

    /// Notes a ping sent about `window` at `now`; an earlier unanswered one stands.
    pub(crate) fn pinged(&mut self, window: WindowId, now: Instant) {
        self.waiting.entry(window).or_insert(now);
    }

    /// Notes that `window`'s program answered; returns whether it had been hung.
    pub(crate) fn answered(&mut self, window: WindowId) -> bool {
        self.waiting.remove(&window);
        self.hung.remove(&window)
    }

    /// Returns the windows that have become hung as of `now`.
    pub(crate) fn expire(&mut self, now: Instant) -> Vec<WindowId> {
        let late: Vec<WindowId> = self
            .waiting
            .iter()
            .filter(|(_, sent)| now.duration_since(**sent) >= Self::PATIENCE)
            .map(|(window, _)| *window)
            .collect();
        late.into_iter()
            .filter(|window| self.hung.insert(*window))
            .collect()
    }

    /// Returns how long after `now` the next window could become hung.
    pub(crate) fn next_expiry(&self, now: Instant) -> Option<Duration> {
        self.waiting
            .iter()
            .filter(|(window, _)| !self.hung.contains(window))
            .map(|(_, sent)| (*sent + Self::PATIENCE).saturating_duration_since(now))
            .min()
    }

    /// Forgets the windows `exists` says are gone.
    pub(crate) fn retain(&mut self, exists: impl Fn(WindowId) -> bool) {
        self.waiting.retain(|window, _| exists(*window));
        self.hung.retain(|window| exists(*window));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_is_hung_once_a_ping_waits_too_long_and_until_it_is_answered() {
        let mut watch = HangWatch::default();
        let window = WindowId::new(1);
        let start = Instant::now();
        let patience = HangWatch::PATIENCE;
        watch.pinged(window, start);
        // A second ping does not restart the wait.
        watch.pinged(window, start + patience / 2);
        assert_eq!(watch.next_expiry(start), Some(patience));
        assert_eq!(watch.expire(start + patience / 2), []);
        assert_eq!(watch.expire(start + patience), [window]);
        assert_eq!(watch.expire(start + patience * 2), [], "told once");
        assert_eq!(watch.next_expiry(start + patience), None);
        assert!(watch.answered(window));
        assert!(!watch.answered(window));
    }

    #[test]
    fn an_answered_or_closed_window_is_never_hung() {
        let mut watch = HangWatch::default();
        let (answering, closed) = (WindowId::new(1), WindowId::new(2));
        let start = Instant::now();
        watch.pinged(answering, start);
        watch.pinged(closed, start);
        assert!(!watch.answered(answering));
        watch.retain(|window| window != closed);
        assert_eq!(watch.expire(start + HangWatch::PATIENCE), []);
    }
}
