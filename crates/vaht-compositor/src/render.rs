//! Drawing on a thread of its own.
//!
//! Everything that can wait on the GPU driver (importing a texture, drawing,
//! sending a frame to an output, reading pixels back) happens on the render
//! thread; vaht's control thread, which reads input and talks to clients,
//! never calls the driver. The two talk by messages: the control thread
//! sends [`RenderRequest`]s, and the render thread has the control thread
//! run what it posts for each [`RenderEvent`]. See
//! `docs/design/05-render-thread.md`.
//!
//! A frame is *pulled* by the render thread: it asks for a snapshot of the
//! scene when an output that changed is due
//! ([`RenderEvent::SnapshotWanted`]), the control thread answers with the
//! pictures of those outputs ([`RenderRequest::Frame`]), and the render thread
//! draws them and reports ([`RenderEvent::FrameDrawn`]). At most one snapshot is in flight, so
//! nothing piles up while the driver stalls.

mod changed_outputs;
mod flow;
mod headless;
mod protocol;
pub(crate) mod thread;

pub(crate) use self::changed_outputs::ChangedOutputs;
pub(crate) use self::flow::{FlowAction, FrameFlow};
pub(crate) use self::headless::HeadlessRenderer;
pub(crate) use self::protocol::{
    CaptureRequest, DrawnOutput, FrameDone, FrameId, FrameInput, OutputKey, OutputView, Probed,
    RenderEvent, RenderRequest, RenderTicket, Settled,
};
pub(crate) use self::thread::RenderThread;

use smithay::output::Output;

use crate::color::ImageDescription;
use crate::scene::PictureSource;

/// Returns what the render thread draws for `output`, as `source` shows it
/// now; none for an output with no mode.
pub(crate) fn frame_input(
    source: &dyn PictureSource,
    output: &Output,
    key: OutputKey,
) -> Option<FrameInput> {
    let size = output.current_mode()?.size;
    Some(FrameInput {
        key,
        view: OutputView {
            size,
            scale: output.current_scale().fractional_scale(),
            transform: output.current_transform(),
        },
        picture: source.output_picture(output, ImageDescription::of_output(output)),
    })
}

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

#[cfg(test)]
mod boundary {
    //! The control thread's code makes no call that can wait on the GPU driver.
    //!
    //! The types that do are named only where the render thread (or the
    //! documented exceptions) use them.

    use std::path::{Path, PathBuf};

    /// What only the render thread may name.
    const GPU_TYPES: [&str; 5] = [
        "GlesRenderer",
        "MultiRenderer",
        "GpuManager",
        "DrmCompositor",
        "cleanup_texture_cache",
    ];

    /// Where the GPU's types may be named.
    ///
    /// They are the render thread's code, the windowed backend (inline, for
    /// development only), and the code that is generic over renderers or only
    /// describes what they draw.
    const ALLOWED: [&str; 13] = [
        "render.rs",
        "render/",
        "backend/drm/gpu.rs",
        "backend/drm/device.rs",
        "backend/drm/device/",
        "backend/drm/capabilities.rs",
        "backend/drm/hdr.rs",
        "backend/winit.rs",
        "backend/winit/",
        "readback.rs",
        "scene/color_element.rs",
        "scene/blur.rs",
        "icon_reader.rs",
    ];

    /// What the render thread's own code never touches: a client's surface
    /// state, which the control thread's commits hold locks of.
    const SURFACE_STATE: [&str; 2] = ["with_states", "with_renderer_surface_state"];

    fn sources_in(directory: &Path, found: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(directory).expect("the source directory reads") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                sources_in(&path, found);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                found.push(path);
            }
        }
    }

    fn sources() -> Vec<(String, String)> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut paths = Vec::new();
        sources_in(&root, &mut paths);
        paths
            .into_iter()
            .map(|path| {
                let name = path
                    .strip_prefix(&root)
                    .expect("under the root")
                    .to_string_lossy()
                    .replace('\\', "/");
                let text = std::fs::read_to_string(&path).expect("a source reads");
                (name, text)
            })
            .collect()
    }

    /// The code of `text` before its tests.
    fn code(text: &str) -> &str {
        text.split("#[cfg(test)]").next().unwrap_or(text)
    }

    #[test]
    fn the_gpu_types_are_named_only_where_the_render_thread_or_an_exception_is() {
        let offenders: Vec<String> = sources()
            .into_iter()
            .filter(|(name, _)| !ALLOWED.iter().any(|allowed| name.starts_with(allowed)))
            .filter(|(_, text)| {
                let code = code(text);
                GPU_TYPES.iter().any(|name| code.contains(name))
            })
            .map(|(name, _)| name)
            .collect();
        assert_eq!(offenders, Vec::<String>::new());
    }

    #[test]
    fn the_render_thread_never_reads_a_clients_surface_state() {
        let offenders: Vec<String> = sources()
            .into_iter()
            .filter(|(name, _)| {
                name.starts_with("render/")
                    || name == "backend/drm/gpu.rs"
                    || name == "backend/drm/device.rs"
            })
            .filter(|(_, text)| {
                let code = code(text);
                SURFACE_STATE.iter().any(|name| code.contains(name))
            })
            .map(|(name, _)| name)
            .collect();
        assert_eq!(offenders, Vec::<String>::new());
    }
}
