//! Knowing when what a client held is let go.
//!
//! A client that releases a surface or a capture session, or leaves, leaves
//! references behind: renderers and Smithay still hold its memory until they
//! are asked to let go, and a frame holds what it draws until it ends. This
//! counts what is owed, so [`crate::Compositor`] only asks for the cleanup
//! and the frames that complete it.

/// What a cleanup of clients' leftovers still owes.
#[derive(Debug, Default)]
pub(crate) struct ClientCleanup {
    /// Whether a client released a surface or a capture session since the
    /// last cleanup.
    is_pending: bool,
    /// How many clients were connected at the last cleanup.
    ///
    /// Fewer now means some left, and what they held must be let go.
    connected: usize,
    /// How many more frames are to be drawn before what a client that left
    /// held counts as let go.
    frames_due: u8,
}

/// What a drawn frame did to the frames a cleanup is owed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FrameCounted {
    /// No cleanup was waiting on frames.
    NotWaiting,
    /// More frames are still owed: draw another.
    MoreDue,
    /// That was the last frame owed: what clients held is let go.
    Complete,
}

impl ClientCleanup {
    /// How many frames are drawn after a client leaves before what it held counts as let go.
    ///
    /// Its last buffers go when the frame that still had them ends, and what
    /// the renderer kept of that frame when the next replaces it, so a few
    /// frames, not the first, are the promise.
    const FRAMES: u8 = 3;

    /// Notes that a client released a surface or a capture session.
    pub(crate) const fn note_released(&mut self) {
        self.is_pending = true;
    }

    /// Returns whether a cleanup is due now that `connected` clients are
    /// connected.
    ///
    /// One is due when something was released or a client left; if so, this
    /// starts the frames it owes.
    pub(crate) const fn begin_if_due(&mut self, connected: usize) -> bool {
        let has_client_left = connected < self.connected;
        self.connected = connected;
        let is_due = self.is_pending || has_client_left;
        self.is_pending = false;
        if is_due {
            self.frames_due = Self::FRAMES;
        }
        is_due
    }

    /// Returns whether nothing is owed, with `connected` connected.
    ///
    /// That is no cleanup waiting, no frame due, and every client that left
    /// counted as gone.
    pub(crate) const fn is_settled(&self, connected: usize) -> bool {
        !self.is_pending && self.frames_due == 0 && connected == self.connected
    }

    /// Counts a frame drawn toward the frames owed.
    pub(crate) const fn count_frame(&mut self) -> FrameCounted {
        if self.frames_due == 0 {
            return FrameCounted::NotWaiting;
        }
        self.frames_due -= 1;
        if self.frames_due == 0 {
            FrameCounted::Complete
        } else {
            FrameCounted::MoreDue
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_owed_until_something_is_released_or_a_client_leaves() {
        let mut cleanup = ClientCleanup::default();
        assert!(!cleanup.begin_if_due(0));
        assert!(cleanup.is_settled(0));
        cleanup.note_released();
        assert!(!cleanup.is_settled(0));
        assert!(cleanup.begin_if_due(0));
    }

    #[test]
    fn a_client_leaving_owes_a_cleanup_and_the_frames_after_it() {
        let mut cleanup = ClientCleanup::default();
        assert!(!cleanup.begin_if_due(2));
        assert!(cleanup.begin_if_due(1));
        assert_eq!(cleanup.count_frame(), FrameCounted::MoreDue);
        assert_eq!(cleanup.count_frame(), FrameCounted::MoreDue);
        assert_eq!(cleanup.count_frame(), FrameCounted::Complete);
        assert_eq!(cleanup.count_frame(), FrameCounted::NotWaiting);
        assert!(cleanup.is_settled(1));
    }

    #[test]
    fn a_connection_count_that_changed_is_not_settled() {
        let mut cleanup = ClientCleanup::default();
        assert!(!cleanup.begin_if_due(1));
        assert!(!cleanup.is_settled(0));
    }
}
