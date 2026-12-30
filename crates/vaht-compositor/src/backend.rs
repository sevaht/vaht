//! Where vaht's frames go and its input comes from.
//!
//! [`Backend`] is an enum of the ways vaht can run (rung 2 of R-M15):
//! directly on the hardware from a virtual terminal ([`DrmBackend`]),
//! nested in a window of another compositor ([`WinitBackend`]), or
//! without any screen for tests ([`HeadlessBackend`]). The rest of the
//! compositor never knows which one it has.

pub(crate) mod drm;
mod headless;
mod requested_outputs;
mod winit;

use std::collections::HashMap;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use nix::unistd::Pid;
use smithay::backend::allocator::Format;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::renderer::element::RenderElementStates;
use smithay::backend::renderer::gles::GlesTexture;
use smithay::backend::renderer::sync::SyncPoint;
use smithay::output::Output;
use smithay::reexports::calloop::LoopHandle;
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::utils::Transform;
use smithay::wayland::dmabuf::{DmabufFeedback, ImportNotifier};
use smithay::wayland::image_copy_capture::DmabufConstraints;
use vaht_ipc::InputDeviceDescription;

pub(crate) use self::drm::plan::{DisplayWants, TopWindow, virtual_terminal};
pub(crate) use self::drm::{DrmBackend, DrmRenderer};
pub(crate) use self::headless::HeadlessBackend;
pub use self::requested_outputs::{RequestedOutputs, RequestedOutputsError};
pub use self::winit::NESTED_SWAP_VARIABLES;
pub(crate) use self::winit::WinitBackend;
use crate::Compositor;
use crate::capture::{self, CaptureError, CaptureShape, CaptureView, CapturedImage};
use crate::config::{OutputSettings, WantedMode};
use crate::event_loop_handles::EventLoopHandles;
use crate::gamma::GammaRamps;
use crate::mailbox::Mailbox;
use crate::outputs::{OutputControl, Outputs};
use crate::presentation::{FrameShown, PresentationTicket};
use crate::release_thread::ReleaseThread;
use crate::render::{CaptureRequest, RenderRequest, RenderThread, RenderTicket};
use crate::render::{FrameDone, FrameId, OutputKey};
use crate::resources::ResourceLedger;
use crate::scene::{Picture, PictureSource, SurfaceDmabufFeedback};

/// The environment variables whose presence means a host compositor is
/// running, so vaht can open a window in it.
const HOST_DISPLAY_VARIABLES: [&str; 2] = ["WAYLAND_DISPLAY", "DISPLAY"];

/// Which backend vaht should run on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BackendChoice {
    /// Whichever the environment allows: nested when a host compositor runs.
    #[default]
    Automatic,
    /// No screen at all; frames are drawn in memory. For tests.
    Headless,
    /// Directly on the hardware, from a virtual terminal.
    Drm,
}

/// The backend to start, and what it is to have.
#[derive(Debug, Clone, Copy)]
pub(crate) struct BackendRequest<'options> {
    /// Which backend.
    pub(crate) choice: BackendChoice,
    /// The outputs one that makes its own is to have.
    pub(crate) requested: Option<&'options RequestedOutputs>,
}

/// What of the compositor's a backend uses as it starts.
#[derive(Debug, Clone, Copy)]
pub(crate) struct BackendServices<'compositor> {
    /// How the outputs are to be set up.
    pub(crate) outputs: &'compositor OutputSettings,
    /// Where the backend's threads post what they made.
    pub(crate) mailbox: &'compositor Mailbox,
    /// Lets go of files whose last close takes long.
    pub(crate) releases: &'compositor ReleaseThread,
}

/// A change in the outputs a backend has.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum OutputEvent {
    /// An output appeared: plugged in or turned on.
    Connected(Output),
    /// An output went away: unplugged or turned off.
    Disconnected(Output),
    /// An output's preferred mode changed while it stayed connected (its
    /// output told more about itself, or was swapped for another).
    Changed(Output),
}

/// What one pass of drawing did.
///
/// Programs are told they may draw their next frame (`wl_surface.frame`)
/// only for an output in `drawn`: one told on every pass, whether or not
/// its output was ready for a new frame, draws as fast as vaht passes,
/// which is every time any program commits.
#[derive(Debug)]
pub(crate) struct RenderPass {
    /// The outputs drawn, or found unchanged, in this pass.
    pub(crate) drawn: Vec<Output>,
    /// What each output that was drawn says of its frame.
    pub(crate) reports: Vec<FrameReport>,
    /// The frames that showed as soon as they were drawn, on outputs with no
    /// page flip to wait for.
    pub(crate) shown: Vec<FrameShown>,
    /// The first failure, if any output could not be drawn or shown.
    pub(crate) result: Result<(), RenderError>,
}

impl RenderPass {
    /// A pass that drew nothing.
    pub(crate) const fn none() -> Self {
        Self {
            drawn: Vec::new(),
            reports: Vec::new(),
            shown: Vec::new(),
            result: Ok(()),
        }
    }

    /// The pass the render thread's `done` says it made; `output_of` finds
    /// the output the render thread knows as a key.
    pub(crate) fn of(done: FrameDone, output_of: impl Fn(OutputKey) -> Option<Output>) -> Self {
        let mut pass = Self::none();
        for drawn in done.outputs {
            let Some(output) = output_of(drawn.key) else {
                continue;
            };
            pass.drawn.push(output.clone());
            pass.reports.push(FrameReport {
                output,
                states: drawn.states,
                ticket: drawn.ticket,
                dmabuf_feedback: drawn.dmabuf_feedback,
            });
            pass.shown.extend(drawn.shown);
        }
        pass.result = done
            .failure
            .map_or(Ok(()), |message| Err(RenderError::Hardware(message)));
        pass
    }
}

/// Tells a client whether its GPU buffer can be drawn.
pub(crate) fn answer_import(notifier: ImportNotifier, is_imported: bool) {
    if is_imported {
        // Dropping the token without failing reports success.
        let _ = notifier.successful::<Compositor>();
    } else {
        notifier.failed();
    }
}

/// What an output says of a frame it drew, for the scene's side to act on.
///
/// It says what clients are told of it, and when.
#[derive(Debug)]
pub(crate) struct FrameReport {
    /// The output the frame was drawn for.
    pub(crate) output: Output,
    /// How each element of the frame was drawn.
    pub(crate) states: RenderElementStates,
    /// What the clients' presentation feedback waits under, if the frame was
    /// sent to the output.
    ///
    /// A frame that changed nothing was not.
    pub(crate) ticket: Option<PresentationTicket>,
    /// The buffers that suit the output now, if it is to tell clients.
    pub(crate) dmabuf_feedback: Option<Arc<SurfaceDmabufFeedback>>,
}

/// How vaht shows frames and receives input.
///
/// The variants are boxed: backends are large and differ in size by a factor
/// of ten, and there is only ever one, so the indirection costs nothing.
#[derive(Debug)]
pub(crate) enum Backend {
    /// In a window of a host compositor.
    Winit(Box<WinitBackend>),
    /// In memory only.
    Headless(Box<HeadlessBackend>),
    /// On the hardware.
    Drm(Box<DrmBackend>),
}

/// Takes a capture's pixels from the backend that drew it.
type FinishCapture = Box<dyn FnOnce(&mut Backend) -> Result<CapturedImage, CaptureError>>;

/// A screenshot drawn, whose pixels the GPU is still delivering.
pub(crate) enum PendingCapture {
    /// Drawn here: the GPU is delivering it.
    Local {
        /// Takes the pixels from the backend that drew it.
        finish: FinishCapture,
        /// When the GPU has drawn it.
        drawn: SyncPoint,
    },
    /// Drawn by the render thread, which says when it is done.
    Remote(RenderTicket),
}

/// The captures a backend's render thread draws, each kept once drawn
/// until it is taken.
#[derive(Debug, Default)]
pub(crate) struct RemoteCaptures {
    /// The images drawn and not yet taken, by capture.
    finished: HashMap<RenderTicket, Result<CapturedImage, CaptureError>>,
}

impl RemoteCaptures {
    /// Has `thread` draw `view` as capture `ticket`, and tell the
    /// compositor when its image is ready.
    ///
    /// # Errors
    ///
    /// Returns an error if the view has no size, or the thread is gone.
    fn begin(
        thread: &RenderThread,
        ticket: RenderTicket,
        source: &dyn PictureSource,
        view: &CaptureView,
    ) -> Result<PendingCapture, CaptureError> {
        let (picture, shape) = Backend::captured(source, view)?;
        let request = CaptureRequest {
            ticket,
            picture,
            shape,
        };
        if !thread.send(RenderRequest::Capture(Box::new(request))) {
            return Err(CaptureError::RenderThreadGone);
        }
        Ok(PendingCapture::remote(ticket))
    }

    /// Keeps the image of capture `ticket`, drawn by the render thread.
    fn keep(&mut self, ticket: RenderTicket, result: Result<CapturedImage, CaptureError>) {
        self.finished.insert(ticket, result);
    }

    /// Returns the image of capture `ticket`, if it is done.
    fn take(&mut self, ticket: RenderTicket) -> Result<CapturedImage, CaptureError> {
        self.finished
            .remove(&ticket)
            .unwrap_or(Err(CaptureError::NotDrawn))
    }
}

impl PendingCapture {
    /// Returns a capture the GPU has drawn when `drawn` is reached, that
    /// `finish` completes.
    fn new(
        drawn: SyncPoint,
        finish: impl FnOnce(&mut Backend) -> Result<CapturedImage, CaptureError> + 'static,
    ) -> Self {
        Self::Local {
            finish: Box::new(finish),
            drawn,
        }
    }

    /// Returns capture `ticket`, which the render thread draws.
    pub(crate) const fn remote(ticket: RenderTicket) -> Self {
        Self::Remote(ticket)
    }

    /// Returns what is waited for before its pixels can be taken.
    pub(crate) fn readiness(&self) -> Readiness {
        match self {
            Self::Local { drawn, .. } => Readiness::Gpu(drawn.clone()),
            Self::Remote(ticket) => Readiness::Remote(*ticket),
        }
    }
}

/// What a capture is waited for with.
pub(crate) enum Readiness {
    /// The GPU reaching a point.
    Gpu(SyncPoint),
    /// The render thread saying the capture of this number is done.
    Remote(RenderTicket),
}

impl Backend {
    /// Starts the backend the request's `choice` asks for.
    ///
    /// The DRM one sets its outputs up in the modes `outputs` wants, and hands
    /// what its threads find to `mailbox`. The others have the outputs
    /// `requested`.
    ///
    /// # Errors
    ///
    /// Returns an error if no backend can run here, or the chosen one fails
    /// to start.
    pub(crate) fn start(
        BackendRequest { choice, requested }: BackendRequest<'_>,
        handle: &LoopHandle<'static, Compositor>,
        display: &DisplayHandle,
        ledger: &ResourceLedger,
        services: BackendServices<'_>,
    ) -> Result<Self, BackendError> {
        match choice {
            BackendChoice::Headless => Ok(Self::Headless(Box::new(HeadlessBackend::new(
                EventLoopHandles::new(handle, ledger),
                display,
                services.mailbox,
                requested,
            )?))),
            BackendChoice::Automatic
                if HOST_DISPLAY_VARIABLES
                    .iter()
                    .any(|variable| std::env::var_os(variable).is_some()) =>
            {
                Ok(Self::Winit(Box::new(WinitBackend::new(
                    handle, display, ledger, requested,
                )?)))
            }
            BackendChoice::Drm | BackendChoice::Automatic => {
                if let Some(requested) = requested {
                    tracing::warn!(%requested, "outputs are requested, but vaht runs on the hardware's");
                }
                Ok(Self::Drm(Box::new(DrmBackend::new(
                    handle, display, ledger, services,
                )?)))
            }
        }
    }

    /// Returns what the backend is called: `drm`, `winit` or `headless`.
    pub(crate) const fn name(&self) -> &'static str {
        match self {
            Self::Winit(_) => "winit",
            Self::Headless(_) => "headless",
            Self::Drm(_) => "drm",
        }
    }

    /// Returns the thread that draws a session on the hardware; none where
    /// vaht is one program among others, in memory or in a window.
    pub(crate) fn session_render_thread(&self) -> Option<Pid> {
        match self {
            Self::Winit(_) | Self::Headless(_) => None,
            Self::Drm(backend) => Some(backend.render_thread()),
        }
    }

    /// Describes the input devices for IPC; none where the host has them.
    pub(crate) fn input_devices(&self) -> Vec<InputDeviceDescription> {
        match self {
            Self::Winit(_) | Self::Headless(_) => Vec::new(),
            Self::Drm(backend) => backend.input_devices(),
        }
    }

    /// Returns the outputs frames are shown on, laid out side by side.
    pub(crate) fn outputs(&self) -> Outputs {
        match self {
            Self::Winit(backend) => backend.outputs(),
            Self::Headless(backend) => backend.outputs(),
            Self::Drm(backend) => backend.outputs(),
        }
    }

    /// Returns whether vaht draws the pointer on this backend's outputs.
    ///
    /// Headless, no one sees it. Nested, the host's pointer is hidden over the
    /// window: vaht's shows where a script moves it too.
    pub(crate) const fn draws_pointer(&self) -> bool {
        match self {
            Self::Headless(_) => false,
            Self::Winit(_) | Self::Drm(_) => true,
        }
    }

    /// Returns whether `output`'s last changed frame was a client's buffer
    /// shown with no copy; only the hardware can do that.
    pub(crate) fn is_scanned_out(&self, output: &Output) -> bool {
        match self {
            Self::Winit(_) | Self::Headless(_) => false,
            Self::Drm(_) => DrmBackend::scanout(output).is_some_and(|scanout| scanout.is_direct()),
        }
    }

    /// Returns how many values each of `output`'s gamma ramps has.
    ///
    /// It is none where its colors cannot change (nested, the host's are
    /// used).
    pub(crate) fn gamma_size(&self, output: &Output) -> Option<u32> {
        match self {
            Self::Winit(_) => None,
            Self::Headless(_) => Some(HeadlessBackend::GAMMA_SIZE),
            Self::Drm(_) => DrmBackend::gamma_size(output),
        }
    }

    /// Changes `output`'s colors by `ramps`, or back to normal without.
    pub(crate) fn set_gamma(&mut self, output: &Output, ramps: Option<&GammaRamps>) {
        match self {
            Self::Winit(_) => {}
            Self::Headless(_) => {
                tracing::info!(
                    output = output.name(),
                    is_normal = ramps.is_none(),
                    "gamma set"
                );
            }
            Self::Drm(backend) => backend.set_gamma(output, ramps),
        }
    }

    /// Puts `output` to sleep (`is_on` false) or wakes it.
    pub(crate) fn set_power(&mut self, output: &Output, is_on: bool) {
        match self {
            Self::Winit(_) => {}
            Self::Headless(backend) => backend.set_power(output, is_on),
            Self::Drm(backend) => backend.set_power(output, is_on),
        }
    }

    /// Asks for a frame to be drawn soon.
    pub(crate) fn schedule_render(&mut self) {
        match self {
            Self::Winit(backend) => backend.schedule_render(),
            Self::Headless(backend) => backend.schedule_render(),
            Self::Drm(backend) => backend.schedule_render(),
        }
    }

    /// Asks for a frame of each of `outputs` to be drawn soon.
    ///
    /// Nested, every output is in the one window, which is drawn whole.
    pub(crate) fn schedule_render_on(&mut self, outputs: &[Output]) {
        match self {
            Self::Winit(backend) => backend.schedule_render(),
            Self::Headless(backend) => backend.schedule_render_on(outputs),
            Self::Drm(backend) => backend.schedule_render_on(outputs),
        }
    }

    /// Frees textures cached for client buffers that no longer exist.
    pub(crate) fn release_unused_textures(&mut self) {
        match self {
            Self::Winit(backend) => backend.release_unused_textures(),
            Self::Headless(backend) => backend.release_unused_textures(),
            Self::Drm(backend) => backend.release_unused_textures(),
        }
    }

    /// Returns the GPU buffer formats the renderer can import, if it can
    /// import any.
    pub(crate) fn dmabuf_formats(&mut self) -> Option<Vec<Format>> {
        match self {
            Self::Winit(backend) => Some(backend.dmabuf_formats()),
            Self::Drm(backend) => Some(backend.dmabuf_formats()),
            Self::Headless(_) => None,
        }
    }

    /// Imports a client's GPU buffer, and tells `notifier` whether the
    /// renderer can use it.
    ///
    /// It tells at once, or when the render thread has tried.
    pub(crate) fn import_dmabuf(&mut self, dmabuf: Dmabuf, notifier: ImportNotifier) {
        match self {
            Self::Winit(backend) => answer_import(notifier, backend.import_dmabuf(&dmabuf)),
            Self::Drm(backend) => backend.import_dmabuf(dmabuf, notifier),
            Self::Headless(_) => notifier.failed(),
        }
    }

    /// Notes that the render thread wants the pictures of `frame`, for
    /// `outputs`.
    pub(crate) fn pictures_wanted(&mut self, frame: FrameId, outputs: Vec<OutputKey>) {
        match self {
            Self::Headless(backend) => backend.pictures_wanted(frame, outputs),
            Self::Drm(backend) => backend.pictures_wanted(frame, outputs),
            Self::Winit(_) => {}
        }
    }

    /// Returns the output the render thread knows as `key`.
    pub(crate) fn output_for(&self, key: OutputKey) -> Option<Output> {
        match self {
            Self::Headless(backend) => backend.output_for(key),
            Self::Drm(backend) => backend.output_for(key),
            Self::Winit(_) => None,
        }
    }

    /// Returns what the render thread's report of a frame says, as a pass.
    pub(crate) fn drawn(&self, done: FrameDone) -> RenderPass {
        match self {
            Self::Headless(backend) => backend.drawn(done),
            Self::Drm(backend) => backend.drawn(done),
            Self::Winit(_) => RenderPass::none(),
        }
    }

    /// Returns the result of the capture into a GPU buffer `ticket`.
    pub(crate) fn take_capture_into(&mut self, ticket: RenderTicket) -> Result<(), CaptureError> {
        match self {
            Self::Drm(backend) => backend.take_capture_into(ticket),
            Self::Winit(_) | Self::Headless(_) => Err(CaptureError::BackendChanged),
        }
    }

    /// Keeps the image of capture `ticket`, drawn by the render thread.
    pub(crate) fn capture_done(
        &mut self,
        ticket: RenderTicket,
        result: Result<CapturedImage, CaptureError>,
    ) {
        match self {
            Self::Headless(backend) => backend.captures.keep(ticket, result),
            Self::Drm(backend) => backend.captures.keep(ticket, result),
            Self::Winit(_) => {}
        }
    }

    /// Draws a frame of `scene` on each output that is due, and says which
    /// those were and whether any failed.
    pub(crate) fn render(&mut self, source: &dyn PictureSource) -> RenderPass {
        match self {
            Self::Winit(backend) => backend.render(source),
            Self::Headless(backend) => backend.render(source),
            Self::Drm(backend) => backend.render(source),
        }
    }

    /// Returns what `view` shows, and how its image is laid out.
    pub(super) fn captured(
        source: &dyn PictureSource,
        view: &CaptureView,
    ) -> Result<(Picture, CaptureShape), CaptureError> {
        let shape = view.shape().ok_or(CaptureError::EmptyOutput)?;
        Ok((view.picture(source), shape))
    }

    /// Draws `scene` as `view` shows it, for a screenshot, and asks for its
    /// pixels without waiting for them.
    ///
    /// [`Self::finish_capture`] takes them a frame later, when the GPU is done.
    ///
    /// # Errors
    ///
    /// Returns why the image could not be made.
    pub(crate) fn begin_capture(
        &mut self,
        source: &dyn PictureSource,
        view: &CaptureView,
    ) -> Result<PendingCapture, CaptureError> {
        match self {
            Self::Winit(backend) => {
                let (picture, shape) = Self::captured(source, view)?;
                let pending = capture::begin_capture::<_, GlesTexture>(
                    backend.capture_target(),
                    picture,
                    shape,
                )?;
                let drawn = pending.drawn();
                Ok(PendingCapture::new(drawn, move |backend| match backend {
                    Self::Winit(backend) => capture::finish_capture(backend.renderer(), pending),
                    Self::Headless(_) | Self::Drm(_) => Err(CaptureError::BackendChanged),
                }))
            }
            Self::Headless(backend) => backend.begin_capture(source, view),
            Self::Drm(backend) => backend.begin_capture(source, view),
        }
    }

    /// Returns the pixels of a capture begun with [`Self::begin_capture`].
    ///
    /// Waits for the GPU if it is not done, so call it a frame or so later.
    ///
    /// # Errors
    ///
    /// Returns why they could not be read.
    pub(crate) fn finish_capture(
        &mut self,
        pending: PendingCapture,
    ) -> Result<CapturedImage, CaptureError> {
        match pending {
            PendingCapture::Local { finish, .. } => finish(self),
            PendingCapture::Remote(ticket) => match self {
                Self::Headless(backend) => backend.captures.take(ticket),
                Self::Drm(backend) => backend.captures.take(ticket),
                Self::Winit(_) => Err(CaptureError::BackendChanged),
            },
        }
    }

    /// Returns whether frames are drawn by another thread, which tells when
    /// they are.
    ///
    /// Drawing one is asked for, not waited for.
    pub(crate) const fn draws_on_its_own(&self) -> bool {
        matches!(self, Self::Headless(_) | Self::Drm(_))
    }

    /// Has the render thread stall for `duration`, if there is one.
    pub(crate) fn stall_render(&mut self, duration: Duration) -> bool {
        match self {
            Self::Headless(backend) => {
                backend.stall_render(duration);
                true
            }
            Self::Drm(backend) => {
                backend.stall_render(duration);
                true
            }
            Self::Winit(_) => false,
        }
    }

    /// Gets ready to be let go of as vaht stops.
    pub(crate) fn prepare_to_let_go(&mut self) {
        if let Self::Drm(backend) = self {
            backend.prepare_to_let_go();
        }
    }

    /// Draws nothing more, waiting up to `wait` for frames on their way to
    /// be shown: vaht is stopping.
    pub(crate) fn stop_drawing(&mut self, wait: Duration) {
        if let Self::Drm(backend) = self {
            backend.stop_drawing(wait);
        }
    }

    /// Returns the names of the outputs whose last frame is still on its way
    /// to the output.
    ///
    /// Only the DRM backend has any.
    pub(crate) fn outputs_with_frame_on_its_way(&self) -> Vec<String> {
        match self {
            Self::Drm(backend) => backend.outputs_with_frame_on_its_way(),
            Self::Winit(_) | Self::Headless(_) => Vec::new(),
        }
    }

    /// Returns the `linux-dmabuf` feedback clients start from, which names the
    /// GPU to make buffers on.
    ///
    /// On the hardware, surfaces are then told which buffers suit them as they
    /// are scanned out or composited. Headless there is none.
    pub(crate) fn dmabuf_default_feedback(&mut self) -> Option<DmabufFeedback> {
        match self {
            Self::Drm(backend) => backend.dmabuf_default_feedback(),
            Self::Winit(backend) => backend.dmabuf_default_feedback(),
            Self::Headless(_) => None,
        }
    }

    /// Returns what GPU buffers captures may be drawn into.
    ///
    /// On the DRM backend it is the primary GPU's; none elsewhere, where
    /// captures go through shared memory.
    pub(crate) fn capture_dmabuf_constraints(&self) -> Option<DmabufConstraints> {
        match self {
            Self::Drm(backend) => backend.capture_dmabuf_constraints(),
            Self::Winit(_) | Self::Headless(_) => None,
        }
    }

    /// Draws what `scene` shows on `output` straight into `dmabuf`, a
    /// client's GPU buffer.
    ///
    /// # Errors
    ///
    /// Returns why it could not be drawn: only the DRM backend offers GPU
    /// buffers.
    pub(crate) fn capture_into(
        &mut self,
        source: &dyn PictureSource,
        view: &CaptureView,
        dmabuf: &Dmabuf,
    ) -> Result<RenderTicket, CaptureError> {
        match self {
            Self::Drm(backend) => backend.capture_into(source, view, dmabuf.clone()),
            Self::Winit(_) | Self::Headless(_) => Err(CaptureError::GpuBufferUnavailable),
        }
    }
}

impl OutputControl for Backend {
    fn set_enabled(&mut self, output: &Output, is_enabled: bool) {
        match self {
            Self::Winit(backend) => backend.set_enabled(output, is_enabled),
            Self::Headless(backend) => backend.set_enabled(output, is_enabled),
            Self::Drm(backend) => backend.set_enabled(output, is_enabled),
        }
    }

    fn set_transform(&mut self, output: &Output, transform: Transform) {
        match self {
            Self::Winit(backend) => backend.set_transform(output, transform),
            Self::Headless(backend) => backend.set_transform(output, transform),
            Self::Drm(backend) => backend.set_transform(output, transform),
        }
    }

    fn set_mode(&mut self, output: &Output, mode: Option<WantedMode>) {
        match self {
            Self::Winit(backend) => backend.set_mode(output, mode),
            Self::Headless(backend) => backend.set_mode(output, mode),
            Self::Drm(backend) => backend.set_mode(output, mode),
        }
    }
}

/// Why no backend could start.
#[derive(Debug, thiserror::Error)]
pub enum BackendError {
    /// vaht cannot have the seat: it was not started from a virtual
    /// terminal, or neither logind nor seatd runs.
    #[error(
        "could not take the seat; run vaht from a virtual terminal, with \
         logind or seatd running, or nested inside another compositor"
    )]
    Seat(#[source] Box<dyn std::error::Error + Send + Sync>),

    /// libinput cannot use the seat's devices.
    #[error("libinput cannot use seat {seat}")]
    InputUnusable {
        /// The seat's name.
        seat: String,
    },

    /// The seat has no GPU.
    #[error("seat {seat} has no GPU")]
    NoGpuOnSeat {
        /// The seat's name.
        seat: String,
    },

    /// No GPU could be opened.
    #[error("no GPU could be opened")]
    NoGpuOpened,

    /// The GPUs could not be brought under management.
    #[error("no GPU to draw with")]
    GpuSetup(#[source] Box<dyn std::error::Error + Send + Sync>),

    /// The render thread ended before it settled the GPUs.
    #[error("the render thread is gone")]
    RenderThreadGone,

    /// The GPUs were not set up in time.
    #[error("the GPUs were not set up")]
    GpusNotSetUp(#[source] mpsc::RecvTimeoutError),

    /// The primary GPU has no renderer.
    #[error("the primary GPU ({gpu}) has no renderer")]
    NoPrimaryRenderer {
        /// The GPU, as vaht names it.
        gpu: String,
    },

    /// The window in the host compositor could not be opened.
    #[error("could not open a window in the host compositor: {reason}")]
    OpenWindow {
        /// Smithay's error and its causes, joined. Kept as text because one
        /// of Smithay's causes cannot be sent between threads.
        reason: String,
    },

    /// The software renderer could not be created.
    #[error("could not create the software renderer")]
    SoftwareRenderer(#[source] smithay::backend::renderer::pixman::PixmanError),

    /// The in-memory image frames are drawn into could not be created.
    #[error("could not create the in-memory frame image")]
    FrameImage(#[source] smithay::reexports::pixman::CreateFailed),

    /// The render thread could not start.
    #[error("the render thread could not be spawned")]
    SpawnRenderThread(#[source] std::io::Error),

    /// The render thread's event loop could not be made.
    #[error("the render thread could not start")]
    RenderThreadLoop(#[source] Box<dyn std::error::Error + Send + Sync>),

    /// The render thread did not say it had started.
    #[error("the render thread did not start")]
    RenderThreadSilent(#[source] mpsc::RecvTimeoutError),

    /// The window's events could not be registered with the event loop.
    #[error("could not receive the window's events")]
    RegisterEvents(#[source] calloop::Error),
}

impl BackendError {
    /// Describes Smithay's failure to open the host window, causes included.
    pub(crate) fn open_window(error: &smithay::backend::winit::Error) -> Self {
        let causes: Vec<String> =
            std::iter::successors(Some(error as &dyn std::error::Error), |cause| {
                cause.source()
            })
            .map(ToString::to_string)
            .collect();
        Self::OpenWindow {
            reason: causes.join(": "),
        }
    }
}

/// Why a frame could not be drawn.
#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    /// The buffer to draw into could not be obtained.
    #[error("could not obtain a buffer to draw into")]
    Bind(#[source] smithay::backend::SwapBuffersError),

    /// Drawing failed.
    #[error("could not draw the frame")]
    Draw(
        #[source]
        smithay::backend::renderer::damage::Error<smithay::backend::renderer::gles::GlesError>,
    ),

    /// The image a nested output is drawn into could not be used.
    #[error("could not use a nested output's image")]
    NestedImage(#[source] smithay::backend::renderer::gles::GlesError),

    /// The nested outputs could not be drawn in the host window.
    #[error("could not draw the outputs in the host window")]
    DrawWindow(#[source] smithay::backend::renderer::gles::GlesError),

    /// The in-memory image could not be drawn into.
    #[error("could not draw into the in-memory frame image")]
    BindSoftware(#[source] smithay::backend::renderer::pixman::PixmanError),

    /// Drawing in software failed.
    #[error("could not draw the frame in software")]
    DrawSoftware(
        #[source]
        smithay::backend::renderer::damage::Error<smithay::backend::renderer::pixman::PixmanError>,
    ),

    /// The frame could not be shown.
    #[error("could not show the frame")]
    Submit(#[source] smithay::backend::SwapBuffersError),

    /// Drawing on a GPU for an output failed.
    #[error("could not draw on the output: {0}")]
    Hardware(String),
}

#[cfg(test)]
mod tests {
    use smithay::output::{PhysicalProperties, Subpixel};

    use super::*;
    use crate::render::DrawnOutput;

    fn output(name: &str) -> Output {
        Output::new(
            name.to_owned(),
            PhysicalProperties {
                size: (0, 0).into(),
                subpixel: Subpixel::Unknown,
                make: String::new(),
                model: String::new(),
                serial_number: String::new(),
            },
        )
    }

    fn drawn(key: u32, ticket: Option<PresentationTicket>) -> DrawnOutput {
        DrawnOutput {
            key: OutputKey::new(key),
            states: RenderElementStates::default(),
            ticket,
            shown: None,
            dmabuf_feedback: None,
        }
    }

    #[test]
    fn a_pass_has_the_outputs_the_render_thread_drew_that_still_exist() {
        let (first, second) = (output("DP-1"), output("DP-2"));
        let mut tickets = crate::presentation::PresentationTickets::default();
        let ticket = tickets.issue();
        let done = FrameDone {
            outputs: vec![drawn(1, Some(ticket)), drawn(7, None), drawn(2, None)],
            failure: None,
        };
        let pass = RenderPass::of(done, |key| {
            [(OutputKey::new(1), &first), (OutputKey::new(2), &second)]
                .into_iter()
                .find(|(known, _)| *known == key)
                .map(|(_, output)| output.clone())
        });
        assert_eq!(pass.drawn, [first.clone(), second.clone()]);
        assert_eq!(
            pass.reports
                .iter()
                .map(|report| report.ticket)
                .collect::<Vec<_>>(),
            [Some(ticket), None]
        );
        assert!(pass.result.is_ok());
    }

    #[test]
    fn a_failure_the_render_thread_reports_fails_the_pass() {
        let done = FrameDone {
            outputs: Vec::new(),
            failure: Some("the GPU reset".to_owned()),
        };
        let pass = RenderPass::of(done, |_| None);
        assert!(
            matches!(pass.result, Err(RenderError::Hardware(message)) if message == "the GPU reset")
        );
    }
}
