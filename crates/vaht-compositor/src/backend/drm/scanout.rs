//! How a frame reached an output.
//!
//! Composed by the GPU into one buffer, or a client's own buffer put on a plane
//! with no copy ("direct scanout").
//!
//! Direct scanout is what spares a fullscreen game one full-screen draw
//! and its latency each frame, so vaht reports which it got ([`Scanout`])
//! in the frame trace and over IPC, and the reasons it did not.

use smithay::backend::allocator::Buffer;
use smithay::backend::drm::Framebuffer;
use smithay::backend::drm::compositor::{PrimaryPlaneElement, RenderFrameResult};
use smithay::backend::renderer::element::{
    RenderElementPresentationState, RenderElementStates, RenderingReason,
};

/// How one frame was put on the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Scanout {
    /// What is on the primary plane.
    pub(crate) primary: PrimaryPlane,
    /// How many elements went on overlay planes.
    pub(crate) overlay_count: usize,
    /// How many elements were meant for a plane but had to be drawn into the
    /// composed frame after all.
    ///
    /// The plane refused them.
    pub(crate) refused_count: usize,
    /// How many elements could not go on a plane for their buffer's
    /// format or modifier.
    pub(crate) unsuitable_count: usize,
}

/// What the primary plane shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum PrimaryPlane {
    /// The GPU's composition of every element.
    #[default]
    Composed,
    /// One element's own buffer, with no copy.
    Direct,
}

impl Scanout {
    /// Returns how the frame `result` reached the screen.
    pub(crate) fn of<B, F, E>(result: &RenderFrameResult<'_, B, F, E>) -> Self
    where
        B: Buffer,
        F: Framebuffer,
    {
        let primary = match result.primary_element {
            PrimaryPlaneElement::Swapchain(_) => PrimaryPlane::Composed,
            PrimaryPlaneElement::Element(_) => PrimaryPlane::Direct,
        };
        Self {
            primary,
            overlay_count: result.overlay_elements.len(),
            ..Self::refusals(&result.states)
        }
    }

    /// Returns how many elements `states` shows were refused a plane, by
    /// the reason; the other counts are zero.
    fn refusals(states: &RenderElementStates) -> Self {
        let mut counted = Self::default();
        for state in states.states.values() {
            match state.presentation_state {
                RenderElementPresentationState::Rendering {
                    reason: Some(RenderingReason::ScanoutFailed),
                } => counted.refused_count += 1,
                RenderElementPresentationState::Rendering {
                    reason: Some(RenderingReason::FormatUnsupported),
                } => counted.unsuitable_count += 1,
                RenderElementPresentationState::Rendering { reason: None }
                | RenderElementPresentationState::ZeroCopy
                | RenderElementPresentationState::Skipped => {}
            }
        }
        counted
    }

    /// Returns whether a client's buffer is on the primary plane as it is.
    pub(crate) const fn is_direct(&self) -> bool {
        matches!(self.primary, PrimaryPlane::Direct)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use smithay::backend::renderer::element::{Id, RenderElementState};

    use super::*;

    fn states(presentations: &[RenderElementPresentationState]) -> RenderElementStates {
        RenderElementStates {
            states: presentations
                .iter()
                .map(|presentation| {
                    (
                        Id::new(),
                        RenderElementState {
                            visible_area: 1,
                            presentation_state: *presentation,
                            needs_capture: false,
                        },
                    )
                })
                .collect::<HashMap<_, _>>(),
        }
    }

    #[test]
    fn elements_refused_a_plane_are_counted_by_reason() {
        let counted = Scanout::refusals(&states(&[
            RenderElementPresentationState::ZeroCopy,
            RenderElementPresentationState::Rendering {
                reason: Some(RenderingReason::ScanoutFailed),
            },
            RenderElementPresentationState::Rendering {
                reason: Some(RenderingReason::FormatUnsupported),
            },
            RenderElementPresentationState::Rendering {
                reason: Some(RenderingReason::FormatUnsupported),
            },
            RenderElementPresentationState::Rendering { reason: None },
            RenderElementPresentationState::Skipped,
        ]));
        assert_eq!((counted.refused_count, counted.unsuitable_count), (1, 2));
    }

    #[test]
    fn a_frame_is_composed_until_an_element_takes_the_primary_plane() {
        assert!(!Scanout::default().is_direct());
        assert!(
            Scanout {
                primary: PrimaryPlane::Direct,
                ..Scanout::default()
            }
            .is_direct()
        );
    }
}
