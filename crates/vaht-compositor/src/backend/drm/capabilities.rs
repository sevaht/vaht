//! What the primary GPU's renderer can do that clients ask about.
//!
//! Which dmabuf formats a client may send, the feedback that tells it so, and
//! what a capture may be drawn into are facts about the renderer that do not
//! change while vaht runs. They are read once, when the GPU is set up, so
//! answering a client later never asks the renderer, and so never waits on
//! the driver (see `docs/design/05-render-thread.md`).

use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::allocator::{Format, Fourcc, Modifier};
use smithay::backend::drm::DrmNode;
use smithay::backend::renderer::{Bind, ImportDma as _};
use smithay::wayland::dmabuf::{DmabufFeedback, DmabufFeedbackBuilder};
use smithay::wayland::image_copy_capture::DmabufConstraints;

use super::DrmRenderer;

/// The primary GPU's renderer's answers to what clients ask, read at start.
#[derive(Debug, Clone)]
pub(crate) struct RenderCapabilities {
    /// The GPU buffer formats the renderer can import.
    dmabuf_formats: Vec<Format>,
    /// The `linux-dmabuf` feedback every client starts from, if it could be
    /// made.
    dmabuf_default_feedback: Option<DmabufFeedback>,
    /// What GPU buffers a capture may be drawn into, if any.
    capture_constraints: Option<DmabufConstraints>,
}

impl RenderCapabilities {
    /// Reads what `renderer`, the one of the GPU rendering on `render_node`,
    /// can do.
    pub(crate) fn read(renderer: &DrmRenderer<'_>, render_node: DrmNode) -> Self {
        let formats = renderer.dmabuf_formats();
        let dmabuf_default_feedback =
            DmabufFeedbackBuilder::new(render_node.dev_id(), formats.clone())
                .build()
                .inspect_err(|error| tracing::warn!(%error, "no dmabuf feedback"))
                .ok();
        Self {
            dmabuf_formats: formats.into_iter().collect(),
            dmabuf_default_feedback,
            capture_constraints: Self::read_capture_constraints(renderer, render_node),
        }
    }

    /// Returns the GPU buffer formats the renderer can import.
    pub(crate) fn dmabuf_formats(&self) -> Vec<Format> {
        self.dmabuf_formats.clone()
    }

    /// Returns the `linux-dmabuf` feedback every client starts from.
    pub(crate) fn dmabuf_default_feedback(&self) -> Option<DmabufFeedback> {
        self.dmabuf_default_feedback.clone()
    }

    /// Returns what GPU buffers a capture may be drawn into.
    ///
    /// Allocated on the GPU's render node, in a format and modifier its
    /// renderer can draw into.
    pub(crate) fn capture_constraints(&self) -> Option<DmabufConstraints> {
        self.capture_constraints.clone()
    }

    /// Groups `formats` by format code, each code's modifiers together, the
    /// codes in the order they first appear.
    fn group_by_code(formats: impl IntoIterator<Item = Format>) -> Vec<(Fourcc, Vec<Modifier>)> {
        let mut grouped: Vec<(Fourcc, Vec<Modifier>)> = Vec::new();
        for format in formats {
            match grouped.iter_mut().find(|(code, _)| *code == format.code) {
                Some((_, modifiers)) => modifiers.push(format.modifier),
                None => grouped.push((format.code, vec![format.modifier])),
            }
        }
        grouped
    }

    /// Reads what `renderer` can draw into, for captures on `render_node`.
    fn read_capture_constraints(
        renderer: &DrmRenderer<'_>,
        render_node: DrmNode,
    ) -> Option<DmabufConstraints> {
        let formats = Bind::<Dmabuf>::supported_formats(renderer)?;
        let grouped = Self::group_by_code(formats.iter().copied());
        Some(DmabufConstraints {
            node: render_node,
            formats: grouped,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_are_grouped_by_code_in_the_order_the_codes_first_appear() {
        let format = |code, modifier| Format { code, modifier };
        let grouped = RenderCapabilities::group_by_code([
            format(Fourcc::Xrgb8888, Modifier::Linear),
            format(Fourcc::Argb8888, Modifier::Invalid),
            format(Fourcc::Xrgb8888, Modifier::Invalid),
        ]);
        assert_eq!(
            grouped,
            vec![
                (Fourcc::Xrgb8888, vec![Modifier::Linear, Modifier::Invalid]),
                (Fourcc::Argb8888, vec![Modifier::Invalid]),
            ]
        );
    }

    #[test]
    fn no_formats_group_into_nothing() {
        assert_eq!(RenderCapabilities::group_by_code([]), Vec::new());
    }
}
