//! Running directly on the hardware, from a virtual terminal.
//!
//! It uses DRM for the outputs, libinput for input, and libseat for the right
//! to both.
//!
//! This is the control thread's half. The seat (logind or seatd) hands vaht
//! the GPUs and input devices and takes them back when the user switches to
//! another terminal ([`DrmBackend::pause`], [`DrmBackend::resume`]); udev
//! says when a GPU comes or goes. The control thread opens each GPU through
//! the seat and gives it to the render thread, which owns everything that
//! can wait on the GPU's driver: the renderers, the outputs and their
//! frames ([`gpu::DrmGpu`]). The decisions are in [`plan`], tested without
//! hardware. See `docs/design/05-render-thread.md`.

mod capabilities;
mod device;
mod facts;
mod gpu;
mod hdr;
mod input_device;
mod lateness;
mod lease;
pub(crate) mod plan;
mod quick_close;
mod scanout;

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::drm::{DrmDeviceFd, DrmNode, NodeType};
use smithay::backend::input::InputEvent;
use smithay::backend::libinput::{LibinputInputBackend, LibinputSessionInterface};
use smithay::backend::session::libseat::LibSeatSession;
use smithay::backend::session::{Event as SessionEvent, Session as _};
use smithay::backend::udev::{self, UdevBackend, UdevEvent};
use smithay::output::Output;
use smithay::reexports::calloop::LoopHandle;
use smithay::reexports::input::DeviceCapability;
use smithay::reexports::input::Libinput;
use smithay::reexports::rustix::fs::OFlags;
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::utils::{DeviceFd, Transform};
use smithay::wayland::dmabuf::{DmabufFeedback, ImportNotifier};
use smithay::wayland::drm_syncobj::{DrmSyncobjState, supports_syncobj_eventfd};
use smithay::wayland::image_copy_capture::DmabufConstraints;

pub(crate) use self::capabilities::RenderCapabilities;
use self::facts::DrmOutputFacts;
pub(crate) use self::gpu::DrmRenderer;
use self::gpu::{DrmGpu, DrmStart};
pub(crate) use self::lease::Headset;
use self::lease::{Leases, Leasing};
pub(crate) use self::plan::TopWindow;
use self::quick_close::QuickClose;
use self::scanout::Scanout;
use super::{BackendError, OutputEvent, PendingCapture, RenderPass};
use crate::Compositor;
use crate::capture::{CaptureError, CaptureView, CapturedImage};
use crate::config::{HdrRequest, InputSettings, OutputMode, OutputSettings, Vrr};
use crate::event_source::EventSource;
use crate::gamma::GammaRamps;
use crate::mailbox::Mailbox;
use crate::outputs::{OutputControl, Outputs};
use crate::pointing_devices;
use crate::render::RenderTicket;
use crate::render::{
    CaptureRequest, FrameDone, FrameId, OutputKey, RenderRequest, RenderThread, Settled,
};
use crate::resources::ResourceLedger;
use crate::scene::PictureSource;

/// How long the outputs found at start are waited for.
///
/// Setting up three screens on NVIDIA's driver took ten seconds once.
const SETTLE_WAIT: Duration = Duration::from_secs(120);

/// The outputs, GPUs and input devices of the seat vaht runs on.
pub(crate) struct DrmBackend {
    /// The thread that draws, first so it is stopped before the seat goes.
    thread: RenderThread,
    /// The right to the devices, from logind or seatd.
    session: LibSeatSession,
    /// The GPU that composes, by its primary node.
    primary_gpu: DrmNode,
    /// The GPUs handed to the render thread.
    gpus: HashSet<DrmNode>,
    /// The outputs, as the render thread last told.
    outputs: Vec<Output>,
    /// What the primary GPU's renderer can do that clients ask about.
    capabilities: Option<RenderCapabilities>,
    /// Every GPU's headsets offered for lease, kept while vaht runs.
    leases: Leases,
    /// The input devices.
    libinput: Libinput,
    /// Where outputs' globals are advertised.
    display: DisplayHandle,
    /// The keyboards, whose lights follow the lock keys.
    keyboards: Vec<smithay::reexports::input::Device>,
    /// The pointing devices, set up as `[input]` says.
    pointers: Vec<smithay::reexports::input::Device>,
    /// How pointing devices are set up.
    input_settings: InputSettings,
    /// The lights the keyboards show.
    leds: smithay::reexports::input::Led,
    /// Explicit sync (`wp_linux_drm_syncobj_manager_v1`), when the
    /// primary GPU can wait on its timelines.
    syncobj: Option<DrmSyncobjState>,
    /// The frame the render thread asked pictures for, and the outputs it
    /// asked them of.
    wanted: Option<(FrameId, Vec<OutputKey>)>,
    /// Whether the render thread was told the scene changed since it last
    /// asked for pictures.
    is_change_sent: bool,
    /// The number of the next capture or buffer import.
    next_ticket: RenderTicket,
    /// The captures the render thread drew, until they are taken.
    finished_captures: HashMap<RenderTicket, Result<CapturedImage, CaptureError>>,
    /// The captures into GPU buffers the render thread drew, until they are
    /// taken.
    finished_into: HashMap<RenderTicket, Result<(), CaptureError>>,
    /// Clients waiting to hear whether their GPU buffer can be drawn.
    pending_imports: HashMap<RenderTicket, ImportNotifier>,
    /// udev, libinput and the session's events, registered while the
    /// backend lives.
    _sources: Vec<EventSource<Compositor>>,
}

impl DrmBackend {
    /// Opens the seat, its GPUs and input devices.
    ///
    /// # Errors
    ///
    /// Returns an error if vaht cannot have the seat (it is not run from a
    /// virtual terminal, or neither logind nor seatd is there), or there is
    /// no GPU.
    pub(crate) fn new(
        handle: &LoopHandle<'static, Compositor>,
        display: &DisplayHandle,
        ledger: &ResourceLedger,
        outputs: &OutputSettings,
        mailbox: &Mailbox,
    ) -> Result<Self, BackendError> {
        let (session, notifier) =
            LibSeatSession::new().map_err(|error| BackendError::Seat(Box::new(error)))?;
        let seat = session.seat();
        let primary_gpu = Self::find_primary_gpu(&seat)?;
        tracing::info!(
            seat,
            gpu = %primary_gpu,
            render_node = %DrmGpu::render_node_of(primary_gpu),
            "running on the seat"
        );
        let mut libinput =
            Libinput::new_with_udev(QuickClose::new(
                LibinputSessionInterface::<LibSeatSession>::from(session.clone()),
            ));
        libinput
            .udev_assign_seat(&seat)
            .map_err(|()| BackendError::InputUnusable { seat: seat.clone() })?;
        let udev = UdevBackend::new(&seat).map_err(|error| BackendError::Seat(Box::new(error)))?;
        let initial_devices: Vec<_> = udev
            .device_list()
            .map(|(id, path)| (id, path.to_owned()))
            .collect();
        let sources = Self::register(handle, ledger, (udev, notifier), &libinput)?;
        let start = DrmStart {
            primary_gpu,
            display: display.clone(),
            first_outputs: outputs.clone(),
        };
        let thread =
            RenderThread::spawn(ledger, mailbox, move |handle, ledger, mailbox, requests| {
                DrmGpu::new(handle, ledger, mailbox, requests, start)
            })?;
        let mut backend = Self {
            thread,
            session,
            primary_gpu,
            gpus: HashSet::new(),
            outputs: Vec::new(),
            capabilities: None,
            leases: Leases::new(),
            libinput,
            display: display.clone(),
            keyboards: Vec::new(),
            pointers: Vec::new(),
            input_settings: InputSettings::default(),
            leds: smithay::reexports::input::Led::empty(),
            syncobj: None,
            wanted: None,
            is_change_sent: false,
            next_ticket: RenderTicket::default(),
            finished_captures: HashMap::new(),
            finished_into: HashMap::new(),
            pending_imports: HashMap::new(),
            _sources: sources,
        };
        // The primary GPU first, so a display-only one can borrow its
        // renderer.
        let mut ordered = initial_devices;
        ordered.sort_by_key(|(id, _)| DrmNode::from_dev_id(*id).ok() != Some(primary_gpu));
        for (id, path) in ordered {
            backend.add_device(id, &path);
        }
        if backend.gpus.is_empty() {
            return Err(BackendError::NoGpuOpened);
        }
        // Without the primary GPU's renderer no frame is ever drawn: fail
        // plainly rather than show a black screen.
        let (reply, settled) = mpsc::channel();
        if !backend.thread.send(RenderRequest::Settle(reply)) {
            return Err(BackendError::RenderThreadGone);
        }
        let Settled {
            outputs,
            capabilities,
        } = settled
            .recv_timeout(SETTLE_WAIT)
            .map_err(BackendError::GpusNotSetUp)?;
        backend.capabilities =
            Some(capabilities.ok_or_else(|| BackendError::NoPrimaryRenderer {
                gpu: primary_gpu.to_string(),
            })?);
        backend.note_outputs(&outputs);
        Ok(backend)
    }

    /// Returns explicit sync's state for clients on `display`, if the GPU can
    /// wait on timelines.
    ///
    /// The GPU is the one `fd` opens. NVIDIA's driver needs explicit sync;
    /// others gain from it.
    fn explicit_sync(display: &DisplayHandle, fd: &DrmDeviceFd) -> Option<DrmSyncobjState> {
        let is_supported = supports_syncobj_eventfd(fd);
        tracing::info!(is_supported, "explicit sync");
        is_supported.then(|| DrmSyncobjState::new::<Compositor>(display, fd.clone()))
    }

    /// Returns explicit sync's state, if the primary GPU offers it.
    pub(crate) const fn syncobj(&mut self) -> Option<&mut DrmSyncobjState> {
        self.syncobj.as_mut()
    }

    /// Returns the GPU that composes: the one udev calls primary (the one
    /// the firmware booted on), else the first.
    fn find_primary_gpu(seat: &str) -> Result<DrmNode, BackendError> {
        let primary = udev::primary_gpu(seat)
            .ok()
            .flatten()
            .and_then(|path| DrmNode::from_path(path).ok())
            .or_else(|| {
                udev::all_gpus(seat)
                    .ok()?
                    .into_iter()
                    .find_map(|path| DrmNode::from_path(path).ok())
            })
            .ok_or_else(|| BackendError::NoGpuOnSeat {
                seat: seat.to_string(),
            })?;
        Ok(primary
            .node_with_type(NodeType::Primary)
            .and_then(Result::ok)
            .unwrap_or(primary))
    }

    /// Registers udev's, the session's and libinput's events.
    fn register(
        handle: &LoopHandle<'static, Compositor>,
        ledger: &ResourceLedger,
        (udev, notifier): (
            UdevBackend,
            smithay::backend::session::libseat::LibSeatSessionNotifier,
        ),
        libinput: &Libinput,
    ) -> Result<Vec<EventSource<Compositor>>, BackendError> {
        let register = |error: calloop::Error| BackendError::RegisterEvents(error);
        let udev = EventSource::insert(handle, ledger, udev, |event, _, compositor| {
            compositor.drm_device_event(event);
        })
        .map_err(|error| register(error.error))?;
        let session =
            EventSource::insert(
                handle,
                ledger,
                notifier,
                |event, (), compositor| match event {
                    SessionEvent::PauseSession => compositor.drm_session(false),
                    SessionEvent::ActivateSession => compositor.drm_session(true),
                },
            )
            .map_err(|error| register(error.error))?;
        let input = EventSource::insert(
            handle,
            ledger,
            LibinputInputBackend::new(libinput.clone()),
            |event, (), compositor| {
                if let super::Backend::Drm(backend) = &mut compositor.backend {
                    backend.input_device_event(&event);
                }
                compositor.handle_input(event);
            },
        )
        .map_err(|error| register(error.error))?;
        Ok(vec![udev, session, input])
    }

    /// Opens the GPU `id` at `path` through the seat.
    ///
    /// It hands it to the render thread, which sets up its outputs.
    fn add_device(&mut self, id: DeviceNumber, path: &Path) {
        let node = match DrmNode::from_dev_id(id) {
            Ok(node) => node,
            Err(error) => {
                tracing::warn!(%error, path = %path.display(), "a GPU is not used");
                return;
            }
        };
        let fd = match self.session.open(
            path,
            OFlags::RDWR | OFlags::CLOEXEC | OFlags::NOCTTY | OFlags::NONBLOCK,
        ) {
            Ok(fd) => DrmDeviceFd::new(DeviceFd::from(fd)),
            Err(error) => {
                tracing::warn!(%error, path = %path.display(), "the seat would not open a GPU");
                return;
            }
        };
        if node == self.primary_gpu && self.syncobj.is_none() {
            self.syncobj = Self::explicit_sync(&self.display, &fd);
        }
        // A GPU seen before gets a new global; its old one was hidden.
        if let Some(leasing) = Leasing::new(&self.display, node) {
            self.leases.insert(node, leasing);
        }
        if self.thread.send(RenderRequest::AddGpu {
            node,
            fd,
            path: path.to_owned(),
        }) {
            self.gpus.insert(node);
        }
    }

    /// Follows udev: a GPU added, changed (an output plugged or unplugged)
    /// or removed.
    pub(crate) fn device_event(&mut self, event: UdevEvent) {
        match event {
            UdevEvent::Added { device_id, path } => self.add_device(device_id, &path),
            UdevEvent::Changed { device_id } => {
                if let Ok(node) = DrmNode::from_dev_id(device_id)
                    && self.gpus.contains(&node)
                {
                    self.thread.send(RenderRequest::RescanGpu(node));
                }
            }
            UdevEvent::Removed { device_id } => {
                let Ok(node) = DrmNode::from_dev_id(device_id) else {
                    return;
                };
                if self.gpus.remove(&node) {
                    if let Some(leasing) = self.leases.get_mut(&node) {
                        leasing.retire();
                    }
                    self.thread.send(RenderRequest::RemoveGpu(node));
                }
            }
        }
    }

    /// Follows the render thread's news of the outputs: keeps the list.
    pub(crate) fn note_outputs(&mut self, events: &[OutputEvent]) {
        for event in events {
            match event {
                OutputEvent::Connected(output) => {
                    if !self.outputs.contains(output) {
                        self.outputs.push(output.clone());
                    }
                }
                OutputEvent::Disconnected(output) => {
                    self.outputs.retain(|kept| kept != output);
                }
                OutputEvent::Changed(_) => {}
            }
        }
    }

    /// Returns the outputs, laid out side by side; with none plugged in,
    /// a placeholder no client sees, until one is.
    pub(crate) fn outputs(&self) -> Outputs {
        let mut outputs = self.outputs.clone();
        outputs.sort_by_key(Output::name);
        if outputs.is_empty() {
            return Outputs::waiting();
        }
        let first = outputs.remove(0);
        Outputs::in_a_row(first, outputs)
    }

    /// Returns what the render thread keeps with `output`.
    fn facts(output: &Output) -> Option<std::sync::Arc<DrmOutputFacts>> {
        output
            .user_data()
            .get::<std::sync::Arc<DrmOutputFacts>>()
            .cloned()
    }

    /// Returns what the render thread knows `output` by.
    fn key_of(output: &Output) -> Option<OutputKey> {
        Self::facts(output).map(|facts| facts.key())
    }

    /// Returns the output the render thread knows as `key`.
    pub(crate) fn output_for(&self, key: OutputKey) -> Option<Output> {
        self.outputs
            .iter()
            .find(|output| Self::key_of(output) == Some(key))
            .cloned()
    }

    /// Returns the mode `output` offers that is nearest `wanted` (its preferred one without it).
    ///
    /// It is the one its output will be put in, chosen as the render thread
    /// chooses it, from the modes the output advertises.
    fn nearest_advertised(
        output: &Output,
        wanted: Option<OutputMode>,
    ) -> Option<smithay::output::Mode> {
        let advertised = output.modes();
        let preferred = output.preferred_mode();
        let modes: Vec<plan::ConnectorMode> = advertised
            .iter()
            .map(|offered| plan::ConnectorMode {
                width: offered.size.w,
                height: offered.size.h,
                refresh_millihertz: offered.refresh,
                is_preferred: Some(*offered) == preferred,
            })
            .collect();
        let (index, _) = plan::choose_mode(&modes, wanted)?;
        advertised.get(index).copied()
    }

    /// Lets go of the devices: the user switched to another terminal.
    pub(crate) fn pause(&mut self) {
        tracing::info!("another terminal is shown; pausing");
        self.libinput.suspend();
        for leasing in self.leases.values_mut() {
            leasing.suspend();
        }
        self.thread.send(RenderRequest::Pause);
    }

    /// Takes the devices back: vaht's terminal is shown again. Every output
    /// is drawn anew, and outputs changed meanwhile are found.
    pub(crate) fn resume(&mut self) {
        tracing::info!("vaht's terminal is shown again; resuming");
        if self.libinput.resume().is_err() {
            tracing::warn!("input devices could not be resumed");
        }
        let nodes: Vec<DrmNode> = self.leases.keys().copied().collect();
        for leasing in self.leases.values_mut() {
            leasing.resume();
        }
        self.thread.send(RenderRequest::Resume);
        for node in nodes {
            self.ask_for_claims(node);
        }
    }

    /// Switches to virtual terminal `terminal`.
    pub(crate) fn switch_terminal(&mut self, terminal: i32) {
        if let Err(error) = self.session.change_vt(terminal) {
            tracing::warn!(%error, terminal, "could not switch terminals");
        }
    }

    /// Has the render thread draw nothing more.
    ///
    /// It waits up to `wait` for the frames already on their way to be shown.
    ///
    /// Whether some never were is for the caller to ask
    /// ([`Self::outputs_with_frame_on_its_way`]).
    pub(crate) fn stop_drawing(&mut self, wait: Duration) {
        let (reply, answer) = mpsc::channel();
        if self.thread.send(RenderRequest::StopDrawing(reply)) {
            // A frame still on its way when the wait is over is reported by
            // the caller, by output.
            let _ = answer.recv_timeout(wait);
        }
    }

    /// Gets the devices ready to be let go of at exit.
    pub(crate) fn prepare_to_let_go(&mut self) {
        self.thread.send(RenderRequest::PrepareToLetGo);
    }

    /// Returns the names of the outputs whose last frame was sent to the output
    /// and not yet shown.
    ///
    /// A flip the driver still has to finish.
    pub(crate) fn outputs_with_frame_on_its_way(&self) -> Vec<String> {
        self.outputs
            .iter()
            .filter(|output| Self::facts(output).is_some_and(|facts| facts.has_frame_on_its_way()))
            .map(Output::name)
            .collect()
    }

    /// Tells the render thread the scene changed, unless it was told and
    /// has not asked for pictures since.
    pub(crate) fn schedule_render(&mut self) {
        if !self.is_change_sent {
            self.is_change_sent = self.thread.send(RenderRequest::SceneChanged);
        }
    }

    /// Notes that the render thread wants the pictures of `frame`, for the
    /// outputs `outputs`.
    pub(crate) fn pictures_wanted(&mut self, frame: FrameId, outputs: Vec<OutputKey>) {
        self.is_change_sent = false;
        self.wanted = Some((frame, outputs));
    }

    /// Sends the render thread the pictures it asked for. Nothing is drawn
    /// yet: [`Self::drawn`] follows when it is.
    pub(crate) fn render(&mut self, source: &dyn PictureSource) -> RenderPass {
        if let Some((frame, keys)) = self.wanted.take() {
            let outputs = keys
                .into_iter()
                .filter_map(|key| {
                    let output = self.output_for(key)?;
                    crate::render::frame_input(source, &output, key)
                })
                .collect();
            self.thread.send(RenderRequest::Frame { frame, outputs });
        }
        RenderPass::none()
    }

    /// Returns what a drawn frame says, as a pass.
    pub(crate) fn drawn(&self, done: FrameDone) -> RenderPass {
        RenderPass::of(done, |key| self.output_for(key))
    }

    /// Sets every pointing device up as `settings` say, and each one
    /// plugged in later.
    pub(crate) fn set_input_settings(&mut self, settings: &InputSettings) {
        self.input_settings.clone_from(settings);
        for device in &mut self.pointers {
            pointing_devices::configure(device, &self.input_settings);
        }
    }

    /// Follows libinput's news of an input device.
    ///
    /// Keyboards are kept, so their lights can show Caps Lock and Num Lock, and
    /// pointing devices are set up as `[input]` says.
    pub(crate) fn input_device_event(&mut self, event: &InputEvent<LibinputInputBackend>) {
        #[expect(
            clippy::wildcard_enum_match_arm,
            reason = "only devices coming and going matter here; handle_input takes the rest"
        )]
        match event {
            InputEvent::DeviceAdded { device }
                if device.has_capability(DeviceCapability::Keyboard) =>
            {
                let mut device = device.clone();
                device.led_update(self.leds);
                self.keyboards.push(device);
            }
            InputEvent::DeviceAdded { device }
                if device.has_capability(DeviceCapability::Pointer) =>
            {
                let mut device = device.clone();
                pointing_devices::configure(&mut device, &self.input_settings);
                self.pointers.push(device);
            }
            InputEvent::DeviceRemoved { device } => {
                self.keyboards.retain(|keyboard| keyboard != device);
                self.pointers.retain(|pointer| pointer != device);
            }
            _ => {}
        }
    }

    /// Lights each keyboard's Caps Lock, Num Lock and Scroll Lock as `leds`
    /// says.
    pub(crate) fn set_keyboard_leds(&mut self, leds: smithay::input::keyboard::LedState) {
        self.leds = leds.into();
        for keyboard in &mut self.keyboards {
            keyboard.led_update(self.leds);
        }
    }

    /// Returns how `output`'s last changed frame reached the screen.
    pub(crate) fn scanout(output: &Output) -> Option<Scanout> {
        Self::facts(output).map(|facts| facts.scanout())
    }

    /// Returns how many values each of `output`'s gamma ramps has.
    pub(crate) fn gamma_size(output: &Output) -> Option<u32> {
        Self::facts(output)?.gamma_size()
    }

    /// Changes `output`'s colors by `ramps`, or back to normal without;
    /// they are applied again whenever vaht's terminal is shown again.
    pub(crate) fn set_gamma(&mut self, output: &Output, ramps: Option<&GammaRamps>) {
        if let Some(key) = Self::key_of(output) {
            self.thread.send(RenderRequest::SetGamma {
                key,
                ramps: ramps.cloned(),
            });
        }
    }

    /// Wakes `output`, or puts it to sleep (`is_on` false),
    /// keeping its place in the layout.
    pub(crate) fn set_power(&mut self, output: &Output, is_on: bool) {
        if let Some(key) = Self::key_of(output) {
            self.thread.send(RenderRequest::SetPower { key, is_on });
        }
    }

    /// Turns variable refresh on `output` on or off as `vrr` says, with
    /// `top` the window on top there.
    pub(crate) fn set_vrr(&mut self, output: &Output, vrr: Vrr, top: TopWindow) {
        if let Some(key) = Self::key_of(output) {
            self.thread.send(RenderRequest::SetVrr { key, vrr, top });
        }
    }

    /// Puts `output` into HDR as `request` says, or out of it with none.
    ///
    /// The render thread says if that changed anything.
    pub(crate) fn set_hdr(&mut self, output: &Output, request: Option<HdrRequest>) {
        if let Some(key) = Self::key_of(output) {
            self.thread.send(RenderRequest::SetHdr { key, request });
        }
    }

    /// Asks the render thread to stall for `duration`.
    pub(crate) fn stall_render(&mut self, duration: Duration) {
        self.thread.send(RenderRequest::Stall(duration));
    }

    /// Frees textures cached for client buffers that no longer exist.
    pub(crate) fn release_unused_textures(&mut self) {
        self.thread.send(RenderRequest::ReleaseUnusedTextures);
    }

    /// Returns the `linux-dmabuf` feedback every client starts from: the
    /// primary GPU, and the formats its renderer reads.
    pub(crate) fn dmabuf_default_feedback(&self) -> Option<DmabufFeedback> {
        self.capabilities
            .as_ref()
            .and_then(RenderCapabilities::dmabuf_default_feedback)
    }

    /// Returns the GPU buffer formats the primary GPU can import.
    pub(crate) fn dmabuf_formats(&self) -> Vec<smithay::backend::allocator::Format> {
        self.capabilities
            .as_ref()
            .map(RenderCapabilities::dmabuf_formats)
            .unwrap_or_default()
    }

    /// Returns what GPU buffers a capture may be drawn into.
    ///
    /// Allocated on the primary GPU's render node, in a format and modifier its
    /// renderer can draw into.
    pub(crate) fn capture_dmabuf_constraints(&self) -> Option<DmabufConstraints> {
        self.capabilities
            .as_ref()
            .and_then(RenderCapabilities::capture_constraints)
    }

    /// Returns the number of a new capture or import.
    const fn ticket(&mut self) -> RenderTicket {
        self.next_ticket.next()
    }

    /// Has the render thread try a client's GPU buffer, and answers
    /// `notifier` when it has.
    pub(crate) fn import_dmabuf(&mut self, dmabuf: Dmabuf, notifier: ImportNotifier) {
        let ticket = self.ticket();
        if self
            .thread
            .send(RenderRequest::ImportDmabuf { ticket, dmabuf })
        {
            self.pending_imports.insert(ticket, notifier);
        } else {
            notifier.failed();
        }
    }

    /// Follows the render thread's answer about a client's GPU buffer.
    pub(crate) fn dmabuf_imported(&mut self, ticket: RenderTicket, is_imported: bool) {
        if let Some(notifier) = self.pending_imports.remove(&ticket) {
            super::answer_import(notifier, is_imported);
        }
    }

    /// Has the render thread draw what `view` shows into `dmabuf`, a
    /// client's GPU buffer; returns the capture's number.
    ///
    /// # Errors
    ///
    /// Returns an error if the view has no size, or the thread is gone.
    pub(crate) fn capture_into(
        &mut self,
        source: &dyn PictureSource,
        view: &CaptureView,
        dmabuf: Dmabuf,
    ) -> Result<RenderTicket, CaptureError> {
        let (picture, shape) = super::Backend::captured(source, view)?;
        let ticket = self.ticket();
        let request = Box::new(CaptureRequest {
            ticket,
            picture,
            shape,
        });
        if self.thread.send(RenderRequest::CaptureInto {
            ticket,
            request,
            dmabuf,
        }) {
            Ok(ticket)
        } else {
            Err(CaptureError::RenderThreadGone)
        }
    }

    /// Keeps the result of a capture into a GPU buffer.
    pub(crate) fn capture_into_done(
        &mut self,
        ticket: RenderTicket,
        result: Result<(), CaptureError>,
    ) {
        self.finished_into.insert(ticket, result);
    }

    /// Returns the result of the capture into a GPU buffer `ticket`.
    pub(crate) fn take_capture_into(&mut self, ticket: RenderTicket) -> Result<(), CaptureError> {
        self.finished_into
            .remove(&ticket)
            .unwrap_or_else(|| Err(CaptureError::NotDrawn))
    }

    /// Has the render thread draw `view` for a screenshot, and tell the
    /// compositor when its image is ready.
    ///
    /// # Errors
    ///
    /// Returns an error if the view has no size, or the thread is gone.
    pub(crate) fn begin_capture(
        &mut self,
        source: &dyn PictureSource,
        view: &CaptureView,
    ) -> Result<PendingCapture, CaptureError> {
        let (picture, shape) = super::Backend::captured(source, view)?;
        let ticket = self.ticket();
        let request = CaptureRequest {
            ticket,
            picture,
            shape,
        };
        if !self.thread.send(RenderRequest::Capture(Box::new(request))) {
            return Err(CaptureError::RenderThreadGone);
        }
        Ok(PendingCapture::remote(ticket))
    }

    /// Keeps the image of capture `ticket`, drawn by the render thread.
    pub(crate) fn capture_done(
        &mut self,
        ticket: RenderTicket,
        result: Result<CapturedImage, CaptureError>,
    ) {
        self.finished_captures.insert(ticket, result);
    }

    /// Returns the image of capture `ticket`, if it is done.
    pub(crate) fn take_capture(
        &mut self,
        ticket: RenderTicket,
    ) -> Result<CapturedImage, CaptureError> {
        self.finished_captures
            .remove(&ticket)
            .unwrap_or_else(|| Err(CaptureError::NotDrawn))
    }

    /// Follows the render thread's news of GPU `node`'s headsets.
    pub(crate) fn headsets(&mut self, node: DrmNode, headsets: &[Headset]) {
        self.follow_headsets(node, headsets);
    }
}

impl Drop for DrmBackend {
    fn drop(&mut self) {
        // A buffer's token dropped unanswered would report success.
        for (_, notifier) in self.pending_imports.drain() {
            notifier.failed();
        }
    }
}

impl OutputControl for DrmBackend {
    fn set_enabled(&mut self, output: &Output, is_enabled: bool) {
        if let Some(key) = Self::key_of(output) {
            self.thread
                .send(RenderRequest::SetEnabled { key, is_enabled });
        }
    }

    fn set_mode(&mut self, output: &Output, mode: Option<OutputMode>) {
        let Some(key) = Self::key_of(output) else {
            return;
        };
        // The output has the mode at once, so the layout is made with it;
        // the render thread changes the output and says if it cannot.
        if let Some(chosen) = Self::nearest_advertised(output, mode) {
            output.change_current_state(Some(chosen), None, None, None);
        }
        self.thread
            .send(RenderRequest::SetMode { key, wanted: mode });
    }

    fn set_transform(&mut self, output: &Output, transform: Transform) {
        // The output's compositor follows the output's own state.
        output.change_current_state(None, Some(transform), None, None);
    }
}

impl std::fmt::Debug for DrmBackend {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("DrmBackend")
            .field("primary_gpu", &self.primary_gpu)
            .field("gpus", &self.gpus.len())
            .field("outputs", &self.outputs.len())
            .finish_non_exhaustive()
    }
}

/// A device number, as udev gives one.
type DeviceNumber = smithay::reexports::rustix::fs::Dev;

#[cfg(test)]
mod tests {
    use smithay::output::{Mode, PhysicalProperties, Subpixel};

    use super::*;

    /// An output offering `modes`, the first of them preferred.
    fn output_offering(modes: &[(i32, i32, i32)]) -> Output {
        let output = Output::new(
            "DP-1".to_owned(),
            PhysicalProperties {
                size: (0, 0).into(),
                subpixel: Subpixel::Unknown,
                make: String::new(),
                model: String::new(),
                serial_number: String::new(),
            },
        );
        let modes: Vec<Mode> = modes
            .iter()
            .map(|&(width, height, refresh)| Mode {
                size: (width, height).into(),
                refresh,
            })
            .collect();
        for mode in &modes {
            output.add_mode(*mode);
        }
        output.set_preferred(modes[0]);
        output
    }

    #[test]
    fn without_a_wish_the_preferred_mode_is_chosen() {
        let output = output_offering(&[(2560, 1440, 144_000), (1920, 1080, 60_000)]);
        let chosen = DrmBackend::nearest_advertised(&output, None);
        assert_eq!(
            chosen.map(|mode| (mode.size.w, mode.size.h, mode.refresh)),
            Some((2560, 1440, 144_000))
        );
    }

    #[test]
    fn a_wished_size_is_chosen_at_its_highest_refresh_rate() {
        let output = output_offering(&[
            (2560, 1440, 144_000),
            (1920, 1080, 60_000),
            (1920, 1080, 120_000),
        ]);
        let wanted = OutputMode {
            width: 1920,
            height: 1080,
            refresh_millihertz: None,
        };
        let chosen = DrmBackend::nearest_advertised(&output, Some(wanted));
        assert_eq!(
            chosen.map(|mode| (mode.size.w, mode.size.h, mode.refresh)),
            Some((1920, 1080, 120_000))
        );
    }
}
