//! Whether frames may be begun late, judged by how long they take.
//!
//! What is begun later shows what is newer, but a frame begun too late misses
//! its refresh: the last one shows once more, a stutter. So nothing waits until
//! enough frames in a row would have been in time had they waited, and after
//! one that was not it takes twice as many. Every frame counts, whether it
//! waited or not, so the frames themselves say when a rough patch is over; a
//! program that rests proves nothing, however long it does.

use std::time::Duration;

/// How many frames one entry of the remembered times stands for.
const SPAN: u32 = 128;

/// How many entries are remembered: together the last thousand frames or so.
const SPANS: usize = 8;

/// How many frames in a row are to prove themselves before the first waits.
///
/// As many as are remembered, so that the reserve is worked out from them all.
/// It is twice as many after each that waited and was late.
const FIRST_PROOF: u32 = 1000;

/// The most frames that are ever to prove themselves.
const LONGEST_PROOF: u32 = 256_000;

/// How many times the frames that had to prove themselves are to go well
/// before half as many will do.
///
/// It is slow on purpose: a program that is slow every so often would else be
/// trusted again in time to be late again, each time. At 4, one slow every
/// 10,000 frames, a minute at 165 Hz, was late at every one.
const FORGIVEN_AFTER: u32 = 100;

/// How many times the longest a frame took lately is left free.
///
/// Times that grow keep growing: under a game, as a menu opened on another
/// output, frames took under 5 ms, then 7.7, then 10.8.
const RESERVE_TIMES: u32 = 2;

/// Judges whether frames may wait before they are begun.
#[derive(Debug)]
pub(crate) struct WaitingTrust {
    /// The longest a frame took in each of the last [`SPANS`] spans of
    /// [`SPAN`] frames.
    longest: [Duration; SPANS],
    /// Which of them the next frame counts in.
    span: usize,
    /// How many frames that one has counted.
    counted: u32,
    /// How many frames in a row would have been in time had they waited.
    proven: u32,
    /// How many are to be before one waits.
    needed: u32,
    /// How many frames went well since they were enough, toward asking for
    /// fewer.
    went_well: u32,
}

impl Default for WaitingTrust {
    fn default() -> Self {
        Self {
            longest: [Duration::ZERO; SPANS],
            span: 0,
            counted: 0,
            proven: 0,
            needed: FIRST_PROOF,
            went_well: 0,
        }
    }
}

impl WaitingTrust {
    /// Notes that a frame took `cost`, where at least `least` is left free.
    pub(crate) fn note(&mut self, cost: Duration, least: Duration) {
        // Judged by what was known before it, as its own wait would have been;
        // one that nearly used up what is left free proves nothing either.
        if cost <= self.reserve(least) * 3 / 4 {
            self.proven = self.proven.saturating_add(1);
            self.forgive();
        } else {
            self.proven = 0;
            self.went_well = 0;
        }
        if self.counted == SPAN {
            self.span = (self.span + 1) % SPANS;
            self.longest[self.span] = Duration::ZERO;
            self.counted = 0;
        }
        self.counted += 1;
        self.longest[self.span] = self.longest[self.span].max(cost);
    }

    /// Asks for fewer frames to prove themselves once enough went well.
    fn forgive(&mut self) {
        if !self.is_earned() || self.needed <= FIRST_PROOF {
            return;
        }
        self.went_well += 1;
        if self.went_well >= self.needed.saturating_mul(FORGIVEN_AFTER) {
            self.needed = (self.needed / 2).max(FIRST_PROOF);
            self.went_well = 0;
        }
    }

    /// Forgets how long frames took: those to come are of another program.
    ///
    /// How many are to prove themselves stays, or a program would be trusted
    /// anew each time it is left and come back to.
    pub(crate) fn start_anew(&mut self) {
        *self = Self {
            needed: self.needed,
            ..Self::default()
        };
    }

    /// Notes that a frame was late because it had waited.
    pub(crate) fn missed(&mut self) {
        self.proven = 0;
        self.went_well = 0;
        self.needed = self.needed.saturating_mul(2).min(LONGEST_PROOF);
    }

    /// Returns whether frames may wait.
    pub(crate) const fn is_earned(&self) -> bool {
        self.proven >= self.needed
    }

    /// Returns how long before a frame is to be ready it is to be begun: twice
    /// the longest one took lately, and `least` at least.
    pub(crate) fn reserve(&self, least: Duration) -> Duration {
        (self.longest() * RESERVE_TIMES).max(least)
    }

    /// Returns the longest a frame took lately.
    pub(crate) fn longest(&self) -> Duration {
        self.longest.iter().copied().max().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is left free at least, in these tests.
    const LEAST: Duration = Duration::from_millis(4);

    /// A cost well within it.
    const QUICK: Duration = Duration::from_millis(1);

    /// A cost that is not.
    const SLOW: Duration = Duration::from_millis(5);

    /// Notes `count` frames of `cost`.
    fn note(trust: &mut WaitingTrust, count: u32, cost: Duration) {
        for _ in 0..count {
            trust.note(cost, LEAST);
        }
    }

    #[test]
    fn it_is_earned_by_frames_that_would_have_been_in_time() {
        let mut trust = WaitingTrust::default();
        note(&mut trust, FIRST_PROOF - 1, QUICK);
        assert!(!trust.is_earned());
        note(&mut trust, 1, QUICK);
        assert!(trust.is_earned());
    }

    #[test]
    fn a_slow_frame_has_it_earned_anew() {
        let mut trust = WaitingTrust::default();
        note(&mut trust, FIRST_PROOF, QUICK);
        note(&mut trust, 1, SLOW);
        assert!(!trust.is_earned());
        note(&mut trust, FIRST_PROOF - 1, QUICK);
        assert!(!trust.is_earned());
    }

    #[test]
    fn each_miss_asks_for_twice_as_many_frames() {
        let mut trust = WaitingTrust::default();
        note(&mut trust, FIRST_PROOF, QUICK);
        for needed in [2 * FIRST_PROOF, 4 * FIRST_PROOF] {
            trust.missed();
            note(&mut trust, needed - 1, QUICK);
            assert!(!trust.is_earned());
            note(&mut trust, 1, QUICK);
            assert!(trust.is_earned());
        }
    }

    #[test]
    fn a_long_good_run_is_forgiven_by_half() {
        let mut trust = WaitingTrust::default();
        trust.missed();
        assert_eq!(trust.needed, 2 * FIRST_PROOF);
        note(&mut trust, 2 * FIRST_PROOF * (1 + FORGIVEN_AFTER), QUICK);
        assert_eq!(trust.needed, FIRST_PROOF);
    }

    #[test]
    fn another_program_proves_itself_as_long_as_the_last_would_have_to() {
        let mut trust = WaitingTrust::default();
        trust.missed();
        note(&mut trust, 2 * FIRST_PROOF, SLOW / 2);
        trust.start_anew();
        assert_eq!(trust.longest(), Duration::ZERO);
        note(&mut trust, 2 * FIRST_PROOF - 1, QUICK);
        assert!(!trust.is_earned());
        note(&mut trust, 1, QUICK);
        assert!(trust.is_earned());
    }

    #[test]
    fn twice_the_longest_is_left_free_until_it_is_long_past() {
        let mut trust = WaitingTrust::default();
        assert_eq!(trust.reserve(LEAST), LEAST);
        note(&mut trust, 1, SLOW);
        note(&mut trust, SPAN * 7, QUICK);
        assert_eq!(trust.reserve(LEAST), SLOW * 2);
        note(&mut trust, SPAN, QUICK);
        assert_eq!(trust.reserve(LEAST), LEAST);
    }
}
