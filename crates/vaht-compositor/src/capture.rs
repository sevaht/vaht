//! Screenshots and screen recording: `ext-image-copy-capture-v1`.
//!
//! A client (grim, the screen-sharing portal, OBS, vaht's own tests) asks
//! for an output's image and hands vaht a shared-memory buffer. The
//! backend draws the scene again with its own renderer into an image of
//! its own ([`begin_capture`]), reads the pixels back ([`finish_capture`]), and vaht copies them
//! into the client's buffer ([`crate::shared_memory`]). Drawing with the
//! backend's renderer is what lets windows drawn on the GPU show; every
//! backend runs the same function, so the software one tests it. A capture
//! never disturbs what the outputs show. A turned output is drawn as its
//! output shows it, at its mode's size, and the frame says the transform,
//! which grim and the portal undo.

use std::time::{Duration, Instant};

use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::RenderElement;
use smithay::backend::renderer::sync::SyncPoint;
use smithay::backend::renderer::{Bind, ExportMem, Frame as _, Offscreen, Renderer};
use smithay::output::{Output, WeakOutput};
use smithay::reexports::wayland_server::protocol::wl_shm::Format;
use smithay::utils::{Physical, Rectangle, Size, Transform};
use smithay::wayland::foreign_toplevel_list::ForeignToplevelHandle;
use smithay::wayland::image_capture_source::{
    ImageCaptureSource, ImageCaptureSourceHandler, OutputCaptureSourceHandler,
    OutputCaptureSourceState, ToplevelCaptureSourceHandler, ToplevelCaptureSourceState,
};
use smithay::wayland::image_copy_capture::{
    BufferConstraints, CaptureFailureReason, Frame, ImageCopyCaptureHandler, ImageCopyCaptureState,
    Session, SessionRef,
};

use crate::Compositor;
use crate::backend::Readiness;
use crate::color::ImageDescription;
use crate::layers::LayerMaps;
use crate::log_fields;
use crate::readback::{GlAccess, GlTarget, PixelBuffer, ReadbackError};
use crate::resources::{ResourceKind, Tracked};
use crate::scene::{
    self, Drawn, Picture, PictureSource, Realizer, RenderCaches, Scene, SceneRenderer, WindowPart,
};
use crate::shared_memory::{self, SharedMemoryError};
use crate::window_manager::WindowId;

/// The open capture sessions.
#[derive(Default)]
pub(crate) struct ScreenCapture {
    /// Open capture sessions. Smithay stops a session when its `Session`
    /// is dropped, so each is kept until its client destroys it.
    sessions: Vec<(Session, Tracked)>,
}

/// What a capture source is for: an output, or one window.
#[derive(Debug, Clone)]
pub(crate) enum CaptureTarget {
    /// An output, while it lasts.
    Output(WeakOutput),
    /// A window's content.
    Window(WindowId),
}

/// What one capture draws: an output as it shows, or a window's content
/// alone, `size` pixels at `scale`.
#[derive(Debug, Clone)]
pub(crate) enum CaptureView {
    /// An output, at its mode's size, turned as it is.
    Output(Output),
    /// A window's content, or the window with its frame.
    Window {
        /// Which window to draw.
        window: WindowId,
        /// How much of it.
        part: WindowPart,
        /// How large the image is.
        size: Size<i32, Physical>,
        /// How much larger than its logical size it is drawn.
        scale: f64,
    },
}

impl CaptureView {
    /// Returns the formats a shared-memory buffer for it may have.
    ///
    /// An output's has no alpha: a screen ignores it, and what is drawn may
    /// hold what a window left see-through where it said it was opaque. A
    /// window alone may be see-through.
    fn shared_memory_formats(&self) -> Vec<Format> {
        match self {
            Self::Output(_) => vec![Format::Xrgb8888],
            Self::Window { .. } => vec![Format::Argb8888, Format::Xrgb8888],
        }
    }

    /// Returns how large the image is; none for an output with no mode.
    pub(crate) fn size(&self) -> Option<Size<i32, Physical>> {
        match self {
            Self::Output(output) => output.current_mode().map(|mode| mode.size),
            Self::Window { size, .. } => Some(*size),
        }
    }

    /// Returns how the image is turned from upright: as the output is,
    /// or not at all for a window.
    pub(crate) fn transform(&self) -> Transform {
        match self {
            Self::Output(output) => output.current_transform(),
            Self::Window { .. } => Transform::Normal,
        }
    }

    /// Returns how much larger than logical sizes it is drawn.
    fn scale(&self) -> smithay::utils::Scale<f64> {
        match self {
            Self::Output(output) => output.current_scale().fractional_scale().into(),
            Self::Window { scale, .. } => (*scale).into(),
        }
    }

    /// Returns how large, how scaled and how turned the image is; none for
    /// an output with no mode.
    pub(crate) fn shape(&self) -> Option<CaptureShape> {
        Some(CaptureShape {
            size: self.size()?,
            scale: self.scale(),
            transform: self.transform(),
        })
    }

    /// Returns what `source` shows of this.
    pub(crate) fn picture(&self, source: &dyn PictureSource) -> Picture {
        match self {
            // Captures are sRGB, as screenshots and streams are viewed,
            // whether or not the output is in HDR.
            Self::Output(output) => source.output_picture(output, ImageDescription::SRGB),
            Self::Window { window, part, .. } => {
                source.window_picture(*window, *part, self.scale())
            }
        }
    }
}

/// How a capture's image is laid out: owned, so it can go where the drawing
/// is done.
#[derive(Debug, Clone, Copy)]
pub(crate) struct CaptureShape {
    /// Its size, in pixels.
    pub(crate) size: Size<i32, Physical>,
    /// How much larger than logical sizes it is drawn.
    pub(crate) scale: smithay::utils::Scale<f64>,
    /// How it is turned from upright.
    pub(crate) transform: Transform,
}

/// What a capture drew, of an image `width` by `height` pixels.
///
/// It is packed 32-bit rows, ARGB8888 in memory (blue, green, red, alpha).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CapturedImage {
    /// The pixels, rows packed, in the image's format.
    pub(crate) pixels: Vec<u8>,
    /// Its width, in pixels.
    pub(crate) width: usize,
    /// Its height, in pixels.
    pub(crate) height: usize,
}

/// A capture drawn, whose pixels the GPU is still delivering.
///
/// Reading them before it is done would make the caller wait for it.
pub(crate) struct PendingImage<Mapping> {
    /// Where the pixels arrive.
    read: Read<Mapping>,
    /// Its width, in pixels.
    width: usize,
    /// Its height, in pixels.
    height: usize,
    /// When the GPU has drawn it and copied its pixels.
    drawn: SyncPoint,
}

/// How a capture's pixels are on their way.
enum Read<Mapping> {
    /// In a buffer of ours, which the GPU reads into in order with its
    /// other work (see [`crate::readback`]).
    Buffer(PixelBuffer),
    /// In smithay's mapping, for a renderer that does not draw with OpenGL
    /// ES.
    Mapping(Mapping),
}

impl<Mapping> PendingImage<Mapping> {
    /// Returns when the GPU has drawn the image and copied its pixels:
    /// reading them then waits for nothing.
    pub(crate) fn drawn(&self) -> SyncPoint {
        self.drawn.clone()
    }
}

/// Draws what `scene` shows on `output` with `renderer` into an image of the renderer's own.
///
/// It asks the GPU for the pixels without waiting for them: [`finish_capture`]
/// takes them once they are there.
///
/// # Errors
///
/// Returns an error if the output has no mode, or the scene could not be
/// drawn or read back.
pub(crate) fn begin_capture<R, Target>(
    (renderer, textures): (&mut R, &mut RenderCaches<R::TextureId>),
    picture: Picture,
    shape: CaptureShape,
) -> Result<PendingImage<R::TextureMapping>, CaptureError>
where
    R: SceneRenderer + Offscreen<Target> + Bind<Target> + ExportMem + GlAccess,
    Target: GlTarget,
    R::TextureId: Send + Clone + 'static,
    R::Error: Send + Sync + 'static,
{
    let size = shape.size;
    let width = usize::try_from(size.w).map_err(|_negative| CaptureError::EmptyOutput)?;
    let height = usize::try_from(size.h).map_err(|_negative| CaptureError::EmptyOutput)?;
    let buffer_size: Size<i32, smithay::utils::Buffer> = (size.w, size.h).into();
    let mut target = renderer
        .create_buffer(Fourcc::Argb8888, buffer_size)
        .map_err(CaptureError::renderer)?;
    let texture = target.gl_name();
    let elements = picture.realize(&mut Realizer::new(renderer, textures));
    let mut framebuffer = renderer.bind(&mut target).map_err(CaptureError::renderer)?;
    let _drawn = render_view(renderer, &mut framebuffer, &elements, shape)?;
    let buffer = texture.and_then(|texture| {
        renderer
            .with_gl(|gl| PixelBuffer::start(gl, texture, (size.w, size.h)))?
            .inspect_err(|error| {
                tracing::debug!(
                    error = log_fields::error_chain(error),
                    "reading a capture back the usual way"
                );
            })
            .ok()
    });
    let read = if let Some(buffer) = buffer {
        Read::Buffer(buffer)
    } else {
        let region = Rectangle::from_size((size.w, size.h).into());
        Read::Mapping(
            renderer
                .copy_framebuffer(&framebuffer, region, Fourcc::Argb8888)
                .map_err(CaptureError::renderer)?,
        )
    };
    // The point the drawing ends at is not the one wanted: the copy to the
    // pixels' buffer comes after it. An empty frame, finished, ends after
    // the copy.
    let drawn = renderer
        .render(&mut framebuffer, size, Transform::Normal)
        .map_err(CaptureError::renderer)?
        .finish()
        .map_err(CaptureError::renderer)?;
    Ok(PendingImage {
        read,
        width,
        height,
        drawn,
    })
}

/// Returns the image [`begin_capture`] asked for. Waits for the GPU if it
/// is not done with it, so call this once [`PendingImage::drawn`] is
/// reached.
///
/// # Errors
///
/// Returns an error if the pixels could not be read.
pub(crate) fn finish_capture<R: ExportMem + GlAccess>(
    renderer: &mut R,
    pending: PendingImage<R::TextureMapping>,
) -> Result<CapturedImage, CaptureError>
where
    R::Error: Send + Sync + 'static,
{
    let started = Instant::now();
    let (width, height) = (pending.width, pending.height);
    let pixels = match pending.read {
        Read::Buffer(buffer) => renderer
            .with_gl(|gl| buffer.take(gl))
            .ok_or(CaptureError::LostOpenGl)?
            .map_err(CaptureError::Readback)?,
        Read::Mapping(mapping) => renderer
            .map_texture(&mapping)
            .map_err(CaptureError::renderer)?
            .to_vec(),
    };
    let took = started.elapsed();
    if took >= crate::event_source::hold::LIMIT {
        tracing::warn!(
            width,
            height,
            took_milliseconds = log_fields::milliseconds(took),
            "reading a capture's pixels was slow"
        );
    }
    Ok(CapturedImage {
        pixels,
        width,
        height,
    })
}

/// Draws what `scene` shows on `output` with `renderer` straight into `target`,
/// a client's GPU buffer.
///
/// It returns when the GPU will be done: the client must not read the buffer
/// before, or it reads half a frame. Nothing is copied through the CPU: screen
/// sharing and recording at full rate cost the GPU alone.
///
/// # Errors
///
/// Returns an error if the output has no mode, or the scene could not be
/// drawn into the buffer.
pub(crate) fn draw_capture_into<R, Target>(
    (renderer, textures): (&mut R, &mut RenderCaches<R::TextureId>),
    picture: Picture,
    shape: CaptureShape,
    target: &mut Target,
) -> Result<SyncPoint, CaptureError>
where
    R: SceneRenderer + Bind<Target>,
    R::TextureId: Send + Clone + 'static,
    R::Error: Send + Sync + 'static,
{
    let elements = picture.realize(&mut Realizer::new(renderer, textures));
    let mut framebuffer = renderer.bind(target).map_err(CaptureError::renderer)?;
    render_view(renderer, &mut framebuffer, &elements, shape)
}

/// Draws `elements` of `view` into `framebuffer`, turned as it is;
/// returns when the GPU will be done.
fn render_view<R, Element>(
    renderer: &mut R,
    framebuffer: &mut R::Framebuffer<'_>,
    elements: &[Element],
    shape: CaptureShape,
) -> Result<SyncPoint, CaptureError>
where
    R: Renderer,
    R::Error: Send + Sync + 'static,
    Element: RenderElement<R>,
{
    let mut tracker = OutputDamageTracker::new(shape.size, shape.scale, shape.transform);
    let result = tracker
        .render_output(renderer, framebuffer, 0, elements, scene::BACKGROUND_COLOR)
        .map_err(|error| CaptureError::Draw(Box::new(error)))?;
    Ok(result.sync)
}

impl ScreenCapture {
    /// Fills the shared-memory `frame` with `image`, or fails it.
    ///
    /// The image is of an output turned as `transform`, made `time` after vaht
    /// started; a failure says why it could not be made.
    fn fill(
        frame: Frame,
        image: Result<CapturedImage, CaptureError>,
        transform: Transform,
        time: Duration,
    ) {
        let written = image.and_then(|image| {
            shared_memory::write_frame(&frame.buffer(), &image.pixels, image.width, image.height)
                .map_err(CaptureError::Write)
        });
        Self::finish(frame, written, transform, time);
    }

    /// Tells `frame`'s client its image is ready (`drawn`), or why not.
    ///
    /// The image is of an output turned as `transform`, made `time` after vaht
    /// started.
    fn finish(frame: Frame, drawn: Result<(), CaptureError>, transform: Transform, time: Duration) {
        match drawn {
            Ok(()) => frame.success(transform, None, time),
            Err(error) => {
                tracing::warn!(error = &error as &dyn std::error::Error, "capture failed");
                let reason = match error {
                    CaptureError::Write(_) => CaptureFailureReason::BufferConstraints,
                    CaptureError::EmptyOutput
                    | CaptureError::Renderer(_)
                    | CaptureError::Draw(_)
                    | CaptureError::RenderThreadGone
                    | CaptureError::NotDrawn
                    | CaptureError::GpuInterrupted
                    | CaptureError::GpuBufferUnavailable
                    | CaptureError::RegionNeedsSharedMemory
                    | CaptureError::RegionOutsideImage
                    | CaptureError::Readback(_)
                    | CaptureError::LostOpenGl
                    | CaptureError::BackendChanged => CaptureFailureReason::Unknown,
                };
                frame.fail(reason);
            }
        }
    }
}

impl std::fmt::Debug for ScreenCapture {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ScreenCapture")
            .field("sessions", &self.sessions.len())
            .finish_non_exhaustive()
    }
}

impl ImageCaptureSourceHandler for Compositor {}

impl OutputCaptureSourceHandler for Compositor {
    fn output_capture_source_state(&mut self) -> &mut OutputCaptureSourceState {
        &mut self.protocols.output_capture_source
    }

    fn output_source_created(&mut self, source: ImageCaptureSource, output: &Output) {
        source
            .user_data()
            .insert_if_missing(|| CaptureTarget::Output(output.downgrade()));
    }
}

impl ToplevelCaptureSourceHandler for Compositor {
    fn toplevel_capture_source_state(&mut self) -> &mut ToplevelCaptureSourceState {
        &mut self.protocols.toplevel_capture_source
    }

    fn toplevel_source_created(
        &mut self,
        source: ImageCaptureSource,
        toplevel: ForeignToplevelHandle,
    ) {
        if let Some(window) = self
            .toplevel_list
            .window_where(|handle| handle.matches(&toplevel))
        {
            source
                .user_data()
                .insert_if_missing(|| CaptureTarget::Window(window));
        }
    }
}

impl Compositor {
    /// Tells each capture session whose picture changed size what it now takes.
    ///
    /// An output changes mode, scale or turn, and a window is resized, by
    /// many paths, so sizes are compared once a pass.
    pub(crate) fn follow_capture_constraints(&mut self) {
        let told: Vec<_> = self
            .capture
            .sessions
            .iter()
            .map(|(session, _)| {
                let size = session.current_constraints().map(|told| told.size);
                (session.source(), size)
            })
            .collect();
        for (index, (source, told_size)) in told.into_iter().enumerate() {
            let Some(constraints) = self.capture_constraints(&source) else {
                continue;
            };
            if told_size != Some(constraints.size)
                && let Some((session, _)) = self.capture.sessions.get(index)
            {
                session.update_constraints(constraints);
            }
        }
    }
}

impl ImageCopyCaptureHandler for Compositor {
    fn image_copy_capture_state(&mut self) -> &mut ImageCopyCaptureState {
        &mut self.protocols.image_copy_capture
    }

    fn capture_constraints(&mut self, source: &ImageCaptureSource) -> Option<BufferConstraints> {
        let view = self.capture_view(source)?;
        let size = view.size()?;
        Some(BufferConstraints {
            size: (size.w, size.h).into(),
            shm: view.shared_memory_formats(),
            // On the hardware, captures are drawn straight into GPU buffers
            // too, as screen sharing and OBS ask for.
            dma: self.backend.capture_dmabuf_constraints(),
        })
    }

    fn new_session(&mut self, session: Session) {
        let tracked = self.ledger.track(ResourceKind::CaptureSession);
        self.capture.sessions.push((session, tracked));
    }

    fn session_destroyed(&mut self, session: SessionRef) {
        self.capture.sessions.retain(|(kept, _)| *kept != session);
        self.client_cleanup.note_released();
    }

    fn frame(&mut self, session: &SessionRef, frame: Frame) {
        let Some(view) = self.capture_view(&session.source()) else {
            frame.fail(CaptureFailureReason::Stopped);
            return;
        };
        let (transform, time) = (view.transform(), self.start_time.elapsed());
        if let Ok(dmabuf) = smithay::wayland::dmabuf::get_dmabuf(&frame.buffer()) {
            let dmabuf = dmabuf.clone();
            let drawn = self.with_capture_scene(
                CapturedPointer::from_drawn(session.draw_cursor()),
                |backend, scene| backend.capture_into(scene, &view, &dmabuf),
            );
            match drawn {
                // The client reads the buffer once the GPU is done with it.
                Ok(ticket) => self.when_capture_done(
                    "a screen sharing frame (GPU buffer)",
                    Readiness::Remote(ticket),
                    move |state| {
                        let result = state.backend.take_capture_into(ticket);
                        ScreenCapture::finish(frame, result, transform, time);
                    },
                ),
                Err(error) => ScreenCapture::finish(frame, Err(error), transform, time),
            }
        } else {
            let begun = self.with_capture_scene(
                CapturedPointer::from_drawn(session.draw_cursor()),
                |backend, scene| backend.begin_capture(scene, &view),
            );
            match begun {
                Ok(pending) => {
                    let readiness = pending.readiness();
                    self.when_capture_done(
                        "a screen sharing frame (shared memory)",
                        readiness,
                        move |state| {
                            let image = state.backend.finish_capture(pending);
                            ScreenCapture::fill(frame, image, transform, time);
                        },
                    );
                }
                Err(error) => ScreenCapture::fill(frame, Err(error), transform, time),
            }
        }
    }
}

/// Whether a capture shows the pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CapturedPointer {
    /// Without the pointer.
    Hidden,
    /// With the pointer drawn where it is.
    Drawn,
}

impl CapturedPointer {
    /// Returns what a client's request for the pointer to be drawn (`is_drawn`)
    /// asks for.
    pub(crate) const fn from_drawn(is_drawn: bool) -> Self {
        if is_drawn { Self::Drawn } else { Self::Hidden }
    }
}

impl Compositor {
    /// Runs `draw` with the backend and the scene as it is now.
    ///
    /// The pointer is drawn in it if `pointer` says so; that is what a capture
    /// shows.
    pub(crate) fn with_capture_scene<T>(
        &mut self,
        pointer_in_capture: CapturedPointer,
        draw: impl FnOnce(&mut crate::backend::Backend, &dyn PictureSource) -> T,
    ) -> T {
        self.prepare_frames();
        let scene = Scene::new(
            &self.window_manager,
            &self.toplevels,
            Drawn {
                frames: &self.frame_textures,
                taskbars: &self.taskbars,
                menus: &self.menus,
                backdrop: &self.backdrop,
                outline: &self.outline,
                tooltip: &self.tooltip,
                level_indicator: self.level_indicator.panel(),
                key_mode_popup: &self.key_mode_popup,
                config_banner: &self.config_state.banner,
                snap: &self.snap_overlay,
                xwayland: self.xwayland.as_ref(),
                lock: &self.session_lock,
                blur: self.config.settings.blur,
            },
            LayerMaps::new(&self.outputs),
        );
        let pointer = self.pointer_location();
        let scene = if pointer_in_capture == CapturedPointer::Drawn {
            scene.with_pointer(&self.cursor, pointer)
        } else {
            scene
        };
        draw(&mut self.backend, &scene)
    }

    /// Returns what a capture of `source` draws now.
    ///
    /// That is its output, or its window's content at the scale of the output
    /// showing most of it; none once the output or window is gone, or a window
    /// is not placed.
    fn capture_view(&self, source: &ImageCaptureSource) -> Option<CaptureView> {
        match source.user_data().get::<CaptureTarget>()? {
            CaptureTarget::Output(output) => output.upgrade().map(CaptureView::Output),
            CaptureTarget::Window(id) => self.window_capture_view(*id, WindowPart::Content),
        }
    }

    /// Returns what a capture of `part` of the window `id` draws.
    ///
    /// It is at the scale of the output showing most of it.
    ///
    /// None once it is gone or is not placed.
    pub(crate) fn window_capture_view(
        &self,
        id: WindowId,
        part: WindowPart,
    ) -> Option<CaptureView> {
        let window = self.window_manager.window(id)?;
        let area = match part {
            WindowPart::Content => window.content_area(),
            WindowPart::Framed => window.outer_area(),
        };
        let scale = self
            .outputs
            .most_overlapping(area)
            .map_or(1.0, |output| output.current_scale().fractional_scale());
        let size: Size<i32, Physical> = area.size.to_f64().to_physical(scale).to_i32_round();
        (size.w > 0 && size.h > 0).then_some(CaptureView::Window {
            window: id,
            part,
            size,
            scale,
        })
    }
}

/// Why a capture failed.
#[derive(Debug, thiserror::Error)]
pub(crate) enum CaptureError {
    /// The output has no size.
    #[error("the output has no size")]
    EmptyOutput,

    /// The renderer could not make, bind or read back the capture image.
    #[error("the renderer failed")]
    Renderer(#[source] Box<dyn std::error::Error + Send + Sync>),

    /// Drawing the scene failed.
    #[error("could not draw the capture")]
    Draw(#[source] Box<dyn std::error::Error + Send + Sync>),

    /// The render thread ended before it drew the capture.
    #[error("the render thread is gone")]
    RenderThreadGone,

    /// The render thread answered without drawing the capture.
    #[error("the capture was not drawn")]
    NotDrawn,

    /// The GPU's work on the capture was interrupted before it finished.
    #[error("the GPU's work was interrupted")]
    GpuInterrupted,

    /// A GPU buffer was asked for of a backend that has no GPU.
    #[error("GPU buffers are offered on the DRM backend alone")]
    GpuBufferUnavailable,

    /// A region was asked for into a GPU buffer, which takes the whole
    /// output.
    #[error("a region is copied to shared memory only")]
    RegionNeedsSharedMemory,

    /// The region asked for reaches past the image.
    #[error("the region is outside the image")]
    RegionOutsideImage,

    /// The pixels could not be copied out of the drawn image.
    #[error("could not read the capture's pixels")]
    Readback(#[source] ReadbackError),

    /// The renderer no longer has an OpenGL ES to read the pixels with.
    #[error("the renderer lost its OpenGL ES")]
    LostOpenGl,

    /// The client's buffer could not be written.
    #[error("could not write the client's buffer")]
    Write(#[source] SharedMemoryError),

    /// The backend that drew the capture is not the one asked for it.
    #[error("the backend changed before the capture was read")]
    BackendChanged,
}

impl CaptureError {
    /// A renderer's `error`.
    fn renderer(error: impl std::error::Error + Send + Sync + 'static) -> Self {
        Self::Renderer(Box::new(error))
    }
}
