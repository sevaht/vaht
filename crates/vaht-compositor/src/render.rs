//! Drawing on a thread of its own.
//!
//! Everything that can wait on the GPU driver (importing a texture, drawing,
//! sending a frame to a monitor, reading pixels back) happens on the render
//! thread; vaht's control thread, which reads input and talks to clients,
//! never calls the driver. The two talk by messages: the control thread
//! sends [`RenderRequest`]s, and the render thread has the control thread
//! run what it posts for each [`RenderEvent`]. See
//! `docs/design/05-render-thread.md`.
//!
//! A frame is *pulled* by the render thread: it asks for a snapshot of the
//! scene when an output is due ([`RenderEvent::SnapshotWanted`]), the
//! control thread answers with the pictures of those outputs
//! ([`RenderRequest::Frame`]), and the render thread draws them and reports
//! ([`RenderEvent::FrameDrawn`]). At most one snapshot is in flight, so
//! nothing piles up while the driver stalls.

mod flow;
mod headless;
mod protocol;
mod thread;

pub(crate) use self::flow::{FlowAction, FrameFlow};
pub(crate) use self::headless::HeadlessRenderer;
pub(crate) use self::protocol::{
    CaptureRequest, DrawnOutput, FrameDone, FrameId, FrameInput, OutputKey, OutputView,
    RenderEvent, RenderRequest,
};
pub(crate) use self::thread::RenderThread;

#[cfg(test)]
mod send_checks {
    //! What the render thread may hold of the control thread's world.

    const fn is_send<T: Send>() {}

    #[test]
    fn outputs_and_the_display_handle_can_be_sent_to_the_render_thread() {
        is_send::<smithay::output::Output>();
        is_send::<smithay::reexports::wayland_server::DisplayHandle>();
        is_send::<smithay::backend::drm::DrmDeviceFd>();
    }
}
