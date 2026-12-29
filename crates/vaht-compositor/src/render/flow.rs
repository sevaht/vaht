//! When the render thread asks for a frame: a model with no thread in it.
//!
//! The scene changes (the control thread says so), a frame is asked for when
//! the timer runs out (at once, unless an output waits to show what is newest),
//! and the next is not asked for until the one in
//! flight has been drawn.

use super::{ChangedOutputs, FrameId};

/// What the render thread is to do next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FlowAction {
    /// Nothing.
    Nothing,
    /// Wait until a frame is to begin, then say it is time.
    ArmTimer,
    /// Ask the control thread for the pictures of frame `FrameId`.
    AskForSnapshot(FrameId),
}

/// Where a frame is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// No frame is wanted.
    Idle,
    /// A frame is wanted, and the timer for it runs.
    Armed,
    /// The pictures of the frame were asked for, and are not here yet.
    Awaiting(FrameId),
    /// The pictures are here, and are being drawn.
    Drawing(FrameId),
}

/// The frame being asked for, and whether another is wanted after it.
#[derive(Debug)]
pub(crate) struct FrameFlow {
    /// Where the frame is.
    stage: Stage,
    /// The outputs that changed since the frame in flight was asked for.
    changed_since: ChangedOutputs,
    /// The number of the next frame.
    next: u64,
}

impl Default for FrameFlow {
    fn default() -> Self {
        Self {
            stage: Stage::Idle,
            changed_since: ChangedOutputs::default(),
            next: 1,
        }
    }
}

impl FrameFlow {
    /// What `outputs` show changed.
    pub(crate) fn scene_changed(&mut self, outputs: &ChangedOutputs) -> FlowAction {
        match self.stage {
            Stage::Idle => {
                self.stage = Stage::Armed;
                FlowAction::ArmTimer
            }
            Stage::Armed => FlowAction::Nothing,
            Stage::Awaiting(_) | Stage::Drawing(_) => {
                self.changed_since.add(outputs);
                FlowAction::Nothing
            }
        }
    }

    /// The timer ran out.
    pub(crate) fn timer_fired(&mut self) -> FlowAction {
        if self.stage != Stage::Armed {
            return FlowAction::Nothing;
        }
        let frame = FrameId::new(self.next);
        self.next = self.next.wrapping_add(1);
        self.stage = Stage::Awaiting(frame);
        FlowAction::AskForSnapshot(frame)
    }

    /// The pictures of `frame` arrived; returns whether they are the ones
    /// asked for (any others are stale, and are dropped).
    pub(crate) fn pictures_arrived(&mut self, frame: FrameId) -> bool {
        if self.stage == Stage::Awaiting(frame) {
            self.stage = Stage::Drawing(frame);
            true
        } else {
            false
        }
    }

    /// The frame in flight was drawn, or could not be.
    pub(crate) fn frame_finished(&mut self) -> FlowAction {
        self.stage = Stage::Idle;
        let changed = std::mem::take(&mut self.changed_since);
        if changed.is_empty() {
            FlowAction::Nothing
        } else {
            self.scene_changed(&changed)
        }
    }

    /// Returns the outputs that changed since the pictures in flight were
    /// asked for.
    ///
    /// The pictures do not show it, so those outputs must be drawn again.
    pub(crate) const fn changed_since(&self) -> &ChangedOutputs {
        &self.changed_since
    }

    /// Gives up waiting for the pictures of `frame`, which never came: the
    /// next change asks again.
    pub(crate) fn abandon(&mut self, frame: FrameId) -> Option<FlowAction> {
        (self.stage == Stage::Awaiting(frame)).then(|| self.frame_finished())
    }

    /// Returns whether a frame is wanted whose timer runs.
    pub(crate) fn is_armed(&self) -> bool {
        self.stage == Stage::Armed
    }

    #[cfg(test)]
    pub(crate) fn is_busy(&self) -> bool {
        self.stage != Stage::Idle
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::OutputKey;

    #[test]
    fn a_change_arms_the_timer_once() {
        let mut flow = FrameFlow::default();
        assert_eq!(
            flow.scene_changed(&ChangedOutputs::All),
            FlowAction::ArmTimer
        );
        assert_eq!(
            flow.scene_changed(&ChangedOutputs::All),
            FlowAction::Nothing
        );
        assert!(flow.is_busy());
    }

    #[test]
    fn the_timer_asks_for_the_next_numbered_frame() {
        let mut flow = FrameFlow::default();
        flow.scene_changed(&ChangedOutputs::All);
        assert_eq!(
            flow.timer_fired(),
            FlowAction::AskForSnapshot(FrameId::new(1))
        );
        assert!(flow.pictures_arrived(FrameId::new(1)));
        assert_eq!(flow.frame_finished(), FlowAction::Nothing);
        flow.scene_changed(&ChangedOutputs::All);
        assert_eq!(
            flow.timer_fired(),
            FlowAction::AskForSnapshot(FrameId::new(2))
        );
    }

    #[test]
    fn a_timer_nobody_wanted_asks_for_nothing() {
        let mut flow = FrameFlow::default();
        assert_eq!(flow.timer_fired(), FlowAction::Nothing);
    }

    #[test]
    fn pictures_that_were_not_asked_for_are_stale() {
        let mut flow = FrameFlow::default();
        flow.scene_changed(&ChangedOutputs::All);
        flow.timer_fired();
        assert!(!flow.pictures_arrived(FrameId::new(9)));
        assert!(flow.pictures_arrived(FrameId::new(1)));
        assert!(!flow.pictures_arrived(FrameId::new(1)), "and only once");
    }

    #[test]
    fn a_change_while_a_frame_is_in_flight_wants_another_after_it() {
        let mut flow = FrameFlow::default();
        flow.scene_changed(&ChangedOutputs::All);
        flow.timer_fired();
        assert_eq!(
            flow.scene_changed(&ChangedOutputs::All),
            FlowAction::Nothing,
            "asked for"
        );
        flow.pictures_arrived(FrameId::new(1));
        assert_eq!(
            flow.scene_changed(&ChangedOutputs::All),
            FlowAction::Nothing,
            "drawing"
        );
        assert_eq!(flow.frame_finished(), FlowAction::ArmTimer);
        assert!(flow.is_busy());
    }

    #[test]
    fn a_change_after_the_pictures_were_asked_for_is_known_until_the_frame_ends() {
        let mut flow = FrameFlow::default();
        flow.scene_changed(&ChangedOutputs::All);
        flow.timer_fired();
        assert!(flow.changed_since().is_empty());
        let (first, second) = (OutputKey::new(1), OutputKey::new(2));
        flow.scene_changed(&first.into());
        assert_eq!(*flow.changed_since(), first.into(), "and no other output");
        flow.pictures_arrived(FrameId::new(1));
        flow.scene_changed(&second.into());
        assert_eq!(
            *flow.changed_since(),
            ChangedOutputs::known_as([Some(first), Some(second)]),
            "neither is in the pictures"
        );
        flow.frame_finished();
        assert!(flow.changed_since().is_empty());
    }

    #[test]
    fn a_finished_frame_with_no_change_leaves_nothing_wanted() {
        let mut flow = FrameFlow::default();
        flow.scene_changed(&ChangedOutputs::All);
        flow.timer_fired();
        flow.pictures_arrived(FrameId::new(1));
        assert_eq!(flow.frame_finished(), FlowAction::Nothing);
        assert!(!flow.is_busy());
    }

    #[test]
    fn abandoning_the_frame_awaited_lets_the_next_change_ask_again() {
        let mut flow = FrameFlow::default();
        flow.scene_changed(&ChangedOutputs::All);
        flow.timer_fired();
        assert_eq!(flow.abandon(FrameId::new(1)), Some(FlowAction::Nothing));
        assert!(!flow.is_busy());
        assert_eq!(
            flow.scene_changed(&ChangedOutputs::All),
            FlowAction::ArmTimer
        );
    }

    #[test]
    fn abandoning_a_frame_already_drawn_changes_nothing() {
        let mut flow = FrameFlow::default();
        flow.scene_changed(&ChangedOutputs::All);
        flow.timer_fired();
        assert!(flow.pictures_arrived(FrameId::new(1)));
        assert_eq!(flow.abandon(FrameId::new(1)), None);
        assert!(flow.is_busy());
    }
}
