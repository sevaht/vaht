//! The GPU side of the hardware backend, which runs on the render thread.
//!
//! Every GPU's renderer, its outputs, their frames, and what clients ask the
//! renderer to try.
//!
//! The seat, input and Wayland's side stay with the control thread
//! ([`super::DrmBackend`]), which hands over the GPUs the seat opened and
//! the pictures to draw, and is told, through the mailbox, what outputs
//! came and went, what showed, and what the GPU said of a client's buffer.
//! Nothing here waits on anything the control thread holds.

use std::collections::HashMap;
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use calloop::LoopHandle;
use calloop::channel::Sender;
use smithay::backend::allocator::Fourcc;
use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::gbm::{GbmAllocator, GbmBufferFlags, GbmDevice};
use smithay::backend::drm::exporter::gbm::GbmFramebufferExporter;
use smithay::backend::drm::{
    DrmDevice, DrmDeviceFd, DrmEvent, DrmEventMetadata, DrmNode, NodeType,
};
use smithay::backend::egl::context::ContextPriority;
use smithay::backend::renderer::gles::{GlesRenderer, GlesTexture};
use smithay::backend::renderer::multigpu::gbm::GbmGlesBackend;
use smithay::backend::renderer::multigpu::{GpuManager, MultiRenderer, MultiTexture};
use smithay::backend::renderer::{ImportDma as _, Renderer as _};
use smithay::reexports::drm::Device as _;
use smithay::reexports::drm::control::crtc;
use smithay::reexports::wayland_server::DisplayHandle;
use smithay_drm_extras::drm_scanner::DrmScanResult;

use super::capabilities::RenderCapabilities;
use super::device::{ConnectedOutput, DeviceContext, GpuDevice, GpuOutputManager};
use super::lateness::FrameTiming;
use super::lease;
use super::plan::{GpuQuirks, Rescan};
use crate::backend::{BackendError, OutputEvent, RenderError};
use crate::capture::{self, CaptureError};
use crate::config::OutputSettings;
use crate::debug_hooks::DebugHooks;
use crate::event_source::{EventSource, GpuWait, Timer};
use crate::log_fields;
use crate::mailbox::Mailbox;
use crate::presentation::{self, PresentationTickets};
use crate::render::RenderTicket;
use crate::render::thread::RenderWork;
use crate::render::{
    CaptureRequest, ChangedOutputs, DrawnOutput, FlowAction, FrameDone, FrameFlow, FrameId,
    FrameInput, OutputKey, Probed, RenderEvent, RenderRequest, Settled,
};
use crate::resources::ResourceLedger;
use crate::scene::{Picture, RenderCaches};

/// The renderers of every GPU.
type GpuRenderers = GpuManager<GbmGlesBackend<GlesRenderer, DrmDeviceFd>>;

/// A renderer drawing on one GPU, perhaps for another's output.
pub(crate) type DrmRenderer<'gpus> = MultiRenderer<
    'gpus,
    'gpus,
    GbmGlesBackend<GlesRenderer, DrmDeviceFd>,
    GbmGlesBackend<GlesRenderer, DrmDeviceFd>,
>;

/// The color formats outputs are driven in, best first.
///
/// It is 10 bits per channel where the GPU and output can, else 8.
const COLOR_FORMATS: [Fourcc; 4] = [
    Fourcc::Abgr2101010,
    Fourcc::Argb2101010,
    Fourcc::Abgr8888,
    Fourcc::Argb8888,
];

/// Why a GPU could not be opened.
#[derive(Debug, thiserror::Error)]
enum OpenDeviceError {
    /// The device is not a DRM device.
    #[error("not a DRM device")]
    NotDrm(#[source] smithay::backend::drm::DrmError),

    /// The device has no GBM.
    #[error("no GBM")]
    NoGbm(#[source] std::io::Error),

    /// The device cannot render, and no other GPU is there to render for it.
    #[error("it cannot render, and there is no primary GPU to render for it")]
    NothingToRenderWith,

    /// The device's renderer could not be made.
    #[error("no renderer")]
    NoRenderer(#[source] Box<dyn std::error::Error + Send + Sync>),

    /// The device's events could not be registered with the event loop.
    #[error("its events cannot be registered")]
    Register(#[source] calloop::Error),
}

/// What the render thread is started with.
pub(crate) struct DrmStart {
    /// The GPU that composes, by its primary node.
    pub(crate) primary_gpu: DrmNode,
    /// Where outputs' globals are advertised.
    pub(crate) display: DisplayHandle,
    /// What `outputs.toml` says, for the outputs found at start.
    pub(crate) first_outputs: OutputSettings,
}

/// Every GPU, as the render thread has them.
pub(crate) struct DrmGpu {
    /// The GPU that composes, by its primary node: the key of its display
    /// side in `devices`.
    primary_gpu: DrmNode,
    /// The same GPU by its render node.
    ///
    /// It is the key of its renderer in `gpus`, which knows GPUs only by the
    /// nodes they render with.
    primary_render_node: DrmNode,
    /// Every GPU's renderer.
    gpus: GpuRenderers,
    /// Every GPU's display side.
    devices: HashMap<DrmNode, GpuDevice>,
    /// What the primary GPU's renderer can do that clients ask about.
    capabilities: Option<RenderCapabilities>,
    /// The textures of the surfaces captures draw, for the primary GPU.
    capture_textures: RenderCaches<MultiTexture>,
    /// Tells the frames drawn apart.
    tickets: PresentationTickets,
    /// Where outputs' globals are advertised.
    display: DisplayHandle,
    /// Registers frames and devices' events.
    handle: LoopHandle<'static, Self>,
    /// Counts what is registered.
    ledger: ResourceLedger,
    /// How the control thread is told things.
    mailbox: Mailbox,
    /// Where requests to this thread go, for what threads of its own find.
    requests: Sender<RenderRequest>,
    /// What `outputs.toml` says, until the outputs found at start are set
    /// up (see [`DeviceContext::first_outputs`]).
    first_outputs: Option<OutputSettings>,
    /// The outputs found while starting, handed over when asked to settle.
    found_at_start: Option<Vec<OutputEvent>>,
    /// The number the next output is known by.
    next_key: u32,
    /// Whether vaht holds the devices (its terminal is the one shown).
    is_active: bool,
    /// When a frame is asked for.
    flow: FrameFlow,
    /// The wait before a frame is asked for.
    timer: Option<Timer<Self>>,
    /// When that wait ends, by the monotonic clock.
    arranged_for: Duration,
    /// When the pictures of the frame in flight were asked for.
    asked_at: Option<Instant>,
    /// The outputs they were asked for.
    asked_for: Vec<OutputKey>,
    /// Gives up on pictures that never come.
    watchdog: Option<Timer<Self>>,
    /// How long the next frame is to stall, when asked.
    stall: Option<Duration>,
    /// Who is told once no frame is on its way to an output.
    ///
    /// It follows vaht's asking that nothing more be drawn.
    landing: Option<mpsc::Sender<()>>,
}

impl DrmGpu {
    /// Outputs that begin their frames within this of each other are drawn
    /// together.
    const TOGETHER: Duration = Duration::from_micros(200);

    /// How long the pictures of a frame are waited for.
    const PICTURES_WAIT: Duration = Duration::from_secs(2);

    /// Makes the renderers, on the render thread, where they must live.
    ///
    /// # Errors
    ///
    /// Returns an error if no renderer can be made.
    pub(crate) fn new(
        handle: &LoopHandle<'static, Self>,
        ledger: &ResourceLedger,
        mailbox: Mailbox,
        requests: Sender<RenderRequest>,
        start: DrmStart,
    ) -> Result<Self, BackendError> {
        let primary_render_node = Self::render_node_of(start.primary_gpu);
        // Smithay makes each GPU's EGL display and renderer itself, so vaht
        // needs no unsafe code for them (R-X3).
        let gpus = GpuManager::new(GbmGlesBackend::with_context_priority(ContextPriority::High))
            .map_err(|error| BackendError::GpuSetup(Box::new(error)))?;
        Ok(Self {
            primary_gpu: start.primary_gpu,
            primary_render_node,
            gpus,
            devices: HashMap::new(),
            capabilities: None,
            capture_textures: RenderCaches::default(),
            tickets: PresentationTickets::default(),
            display: start.display,
            handle: handle.clone(),
            ledger: ledger.clone(),
            mailbox,
            requests,
            first_outputs: Some(start.first_outputs),
            found_at_start: Some(Vec::new()),
            next_key: 0,
            is_active: true,
            flow: FrameFlow::default(),
            timer: None,
            arranged_for: Duration::ZERO,
            asked_at: None,
            asked_for: Vec::new(),
            watchdog: None,
            landing: None,
            stall: None,
        })
    }

    /// Returns `node`'s render node, which its renderer is kept under.
    ///
    /// A GPU without one (display only) is kept under `node` itself.
    pub(crate) fn render_node_of(node: DrmNode) -> DrmNode {
        node.node_with_type(NodeType::Render)
            .and_then(Result::ok)
            .unwrap_or(node)
    }

    /// Tells the control thread `event`.
    fn tell(&self, event: RenderEvent) {
        self.mailbox.post(event.describe(), move |compositor| {
            compositor.follow_render_event(event);
        });
    }

    /// Tells the control thread what outputs came, went or changed.
    ///
    /// While starting, it is told all at once when it asks.
    fn announce(&mut self, events: Vec<OutputEvent>) {
        if events.is_empty() {
            return;
        }
        match &mut self.found_at_start {
            Some(found) => found.extend(events),
            None => self.tell(RenderEvent::Outputs(events)),
        }
    }

    /// Opens the GPU `node`, which the seat opened as `fd` from `path`, and
    /// sets up its outputs.
    fn add_device(&mut self, node: DrmNode, fd: DrmDeviceFd, path: &Path) {
        match self.open_device(node, fd) {
            Ok(()) => {
                let events = self.scan(node);
                self.announce(events);
            }
            Err(error) => {
                tracing::warn!(
                    error = log_fields::error_chain(&error),
                    path = %path.display(),
                    "a GPU is not used"
                );
            }
        }
    }

    /// Opens the GPU `node`: its display side, and its renderer if it can
    /// render.
    fn open_device(&mut self, node: DrmNode, fd: DrmDeviceFd) -> Result<(), OpenDeviceError> {
        // Smithay can blank every connector, plane and CRTC with one atomic
        // commit as it opens the device. On NVIDIA's driver that commit took
        // ten seconds with three outputs lit (the console's), and none of
        // them showed vaht until it was done. Each output is modeset by its
        // own first commit anyway, so the blanking is left out; an output
        // vaht does not light may go on showing what it showed before.
        // `VAHT_RESET_DISPLAYS` brings it back, for a GPU left in a state
        // the first commits do not clear.
        let reset = std::env::var_os("VAHT_RESET_DISPLAYS").is_some();
        let started = Instant::now();
        let (drm, notifier) = DrmDevice::new(fd.clone(), reset).map_err(OpenDeviceError::NotDrm)?;
        tracing::info!(
            elapsed_milliseconds = log_fields::milliseconds(started.elapsed()),
            reset,
            "the display device is open"
        );
        let gbm = GbmDevice::new(fd).map_err(OpenDeviceError::NoGbm)?;
        let render_node = self.add_renderer(node, &gbm);
        let allocator = match render_node {
            Some(_) => GbmAllocator::new(
                gbm.clone(),
                GbmBufferFlags::RENDERING | GbmBufferFlags::SCANOUT,
            ),
            None => self
                .devices
                .get(&self.primary_gpu)
                .map(|primary| primary.manager.allocator().clone())
                .ok_or(OpenDeviceError::NothingToRenderWith)?,
        };
        let exporter = GbmFramebufferExporter::new(gbm.clone(), render_node.into());
        let render_formats: FormatSet = self
            .gpus
            .single_renderer(&render_node.unwrap_or(self.primary_render_node))
            .map_err(|error| OpenDeviceError::NoRenderer(Box::new(error)))?
            .as_mut()
            .egl_context()
            .dmabuf_render_formats()
            .iter()
            .copied()
            .collect();
        let quirks = drm.get_driver().map_or(
            GpuQuirks {
                allows_overlay_planes: true,
                restores_state_at_exit: true,
                clears_plane_before_turning_off: false,
            },
            |driver| {
                GpuQuirks::for_driver(
                    &driver.name().to_string_lossy(),
                    &driver.description().to_string_lossy(),
                )
            },
        );
        let manager: GpuOutputManager = GpuOutputManager::new(
            drm,
            allocator,
            exporter,
            Some(gbm),
            COLOR_FORMATS,
            render_formats,
        );
        let events = EventSource::insert(
            &self.handle,
            &self.ledger,
            notifier,
            move |event, metadata, gpu: &mut Self| match event {
                DrmEvent::VBlank(crtc) => gpu.frame_shown(node, crtc, metadata.as_ref()),
                DrmEvent::Error(error) => tracing::warn!(%error, gpu = %node, "GPU error"),
            },
        )
        .map_err(|error| OpenDeviceError::Register(error.error))?;
        tracing::info!(gpu = %node, ?quirks, "GPU opened");
        self.devices.insert(
            node,
            GpuDevice::new(node, render_node, manager, quirks, events),
        );
        Ok(())
    }

    /// Adds `node`'s renderer, if it is a GPU that renders.
    ///
    /// It has a render node; a display-only device such as `simpledrm` has
    /// none.
    ///
    /// Returns its render node.
    fn add_renderer(&mut self, node: DrmNode, gbm: &GbmDevice<DrmDeviceFd>) -> Option<DrmNode> {
        let Some(render_node) = node.node_with_type(NodeType::Render).and_then(Result::ok) else {
            tracing::info!(gpu = %node, "display only: another GPU renders for it");
            return None;
        };
        self.gpus
            .as_mut()
            .add_node(render_node, gbm.clone())
            .inspect_err(|error| tracing::warn!(%error, gpu = %node, "cannot render with it"))
            .ok()?;
        Some(render_node)
    }

    /// Reads what the primary GPU's renderer can do, once it exists.
    fn read_capabilities(&mut self) {
        let render_node = self.primary_render_node;
        match self.gpus.single_renderer(&render_node) {
            Ok(renderer) => {
                self.capabilities = Some(RenderCapabilities::read(&renderer, render_node));
            }
            Err(error) => tracing::error!(
                %error,
                gpu = %self.primary_gpu,
                "the primary GPU has no renderer"
            ),
        }
    }

    /// Scans the GPU `node`'s connectors; returns what changed.
    fn scan(&mut self, node: DrmNode) -> Vec<OutputEvent> {
        let primary = self.primary_render_node;
        let Some(device) = self.devices.get_mut(&node) else {
            return Vec::new();
        };
        let render_node = device.render_node.unwrap_or(primary);
        let primary_formats = self
            .gpus
            .single_renderer(&primary)
            .map(|renderer| renderer.dmabuf_formats())
            .unwrap_or_default();
        let Ok(mut renderer) = self.gpus.single_renderer(&render_node) else {
            return Vec::new();
        };
        let mut context = DeviceContext {
            display: &self.display,
            renderer: &mut renderer,
            nodes: (primary, render_node),
            primary_formats: &primary_formats,
            first_outputs: self.first_outputs.as_ref(),
            next_key: &mut self.next_key,
        };
        let events = device.scan(&mut context);
        self.tell_headsets(node);
        self.want_frame();
        events
    }

    /// Tells the control thread which headsets GPU `node` has.
    fn tell_headsets(&self, node: DrmNode) {
        if let Some(device) = self.devices.get(&node) {
            self.tell(RenderEvent::Headsets {
                node,
                headsets: device.headsets.clone(),
            });
        }
    }

    /// Follows what a rescan found on GPU `node`.
    ///
    /// The outputs plugged in or unplugged since are set up or dropped, and
    /// another rescan starts if a change was reported while this one ran.
    fn finish_rescan(&mut self, node: DrmNode, found: std::io::Result<DrmScanResult>) {
        let primary = self.primary_render_node;
        let Some(device) = self.devices.get_mut(&node) else {
            return;
        };
        let render_node = device.render_node.unwrap_or(primary);
        let primary_formats = self
            .gpus
            .single_renderer(&primary)
            .map(|renderer| renderer.dmabuf_formats())
            .unwrap_or_default();
        let events = match self.gpus.single_renderer(&render_node) {
            Ok(mut renderer) => {
                let mut context = DeviceContext {
                    display: &self.display,
                    renderer: &mut renderer,
                    nodes: (primary, render_node),
                    primary_formats: &primary_formats,
                    first_outputs: None,
                    next_key: &mut self.next_key,
                };
                device.apply_scan(found, &mut context)
            }
            Err(_) => Vec::new(),
        };
        let again = device.rescan.finish();
        self.announce(events);
        self.tell_headsets(node);
        self.want_frame();
        if again {
            self.start_rescan(node);
        }
    }

    /// Has a thread probe GPU `node`'s connectors, and hand what it finds back
    /// as a request.
    ///
    /// Probing takes a tenth of a second or more.
    fn start_rescan(&mut self, node: DrmNode) {
        let Some(device) = self.devices.get_mut(&node) else {
            return;
        };
        let (scanner, fd) = device.prober();
        let requests = self.requests.clone();
        let spawned = std::thread::Builder::new()
            .name("connectors".to_owned())
            .spawn(move || {
                let found = scanner
                    .lock()
                    .expect("no holder of the lock panics")
                    .scan_connectors(&fd);
                // The control thread is gone only while vaht stops, when no result is wanted.
                let _ = requests.send(RenderRequest::Rescanned {
                    node,
                    found: Box::new(Probed(found)),
                });
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, gpu = %node, "could not probe the connectors on a thread");
            device.rescan = Rescan::Idle;
        }
    }

    /// Follows udev's news that GPU `node` changed (an output plugged or
    /// unplugged).
    fn rescan_gpu(&mut self, node: DrmNode) {
        if let Some(device) = self.devices.get_mut(&node)
            && device.rescan.ask()
        {
            self.start_rescan(node);
        }
    }

    /// Lets go of GPU `node`, which is gone.
    fn remove_gpu(&mut self, node: DrmNode) {
        let Some(mut device) = self.devices.remove(&node) else {
            return;
        };
        if let Some(render_node) = device.render_node {
            self.gpus.as_mut().remove_node(&render_node);
        }
        tracing::info!(gpu = %node, "GPU removed");
        let events = device.drain(&self.display);
        self.announce(events);
        self.tell(RenderEvent::Headsets {
            node,
            headsets: Vec::new(),
        });
    }

    /// Lets go of the devices: the user switched to another terminal.
    fn pause(&mut self) {
        tracing::info!("another terminal is shown; pausing");
        self.is_active = false;
        let mut forgotten = Vec::new();
        for device in self.devices.values_mut() {
            device.manager.pause();
            for connected_output in device.connected.values_mut() {
                connected_output.reset_frames();
                connected_output.throttle = None;
                forgotten.push(connected_output.key);
            }
        }
        for key in forgotten {
            self.tell(RenderEvent::FrameForgotten(key));
        }
    }

    /// Takes the devices back: vaht's terminal is shown again. Every output
    /// is drawn anew, and outputs changed meanwhile are found.
    fn resume(&mut self) {
        tracing::info!("vaht's terminal is shown again; resuming");
        self.is_active = true;
        let nodes: Vec<DrmNode> = self.devices.keys().copied().collect();
        let mut events = Vec::new();
        for node in nodes {
            if let Some(device) = self.devices.get_mut(&node)
                && let Err(error) = device.manager.lock().activate(false)
            {
                tracing::warn!(%error, gpu = %node, "could not take the GPU back");
            }
            events.extend(self.scan(node));
            if let Some(device) = self.devices.get_mut(&node) {
                device.reapply_gamma();
                device.keep_dark_screens();
            }
        }
        self.announce(events);
        self.want_frame();
    }

    /// Claims what a lease of each of `connectors` takes.
    ///
    /// They are headsets of GPU `node`, and each claim is handed to the
    /// control thread.
    fn prepare_leases(
        &self,
        node: DrmNode,
        connectors: &[smithay::reexports::drm::control::connector::Handle],
    ) {
        let Some(device) = self.devices.get(&node) else {
            return;
        };
        for connector in connectors {
            let builder = device
                .headsets
                .iter()
                .find(|headset| headset.connector == *connector)
                .and_then(|headset| {
                    lease::prepare(device.manager.device(), headset)
                        .inspect_err(|_| {
                            tracing::warn!(
                                connector = headset.name,
                                "what a lease of the headset takes could not be claimed"
                            );
                        })
                        .ok()
                });
            self.tell(RenderEvent::LeaseReady {
                node,
                connector: *connector,
                builder,
            });
        }
    }

    /// Gets the devices ready to be let go of at exit.
    fn prepare_to_let_go(&mut self) {
        for device in self.devices.values_mut() {
            device.prepare_to_let_go();
        }
    }

    /// Says what there is, once everything asked before has been done.
    fn settle(&mut self, reply: &mpsc::Sender<Settled>) {
        if self.capabilities.is_none() {
            self.read_capabilities();
        }
        self.first_outputs = None;
        let outputs = self.found_at_start.take().unwrap_or_default();
        // The asker is gone only while vaht stops, when no answer is wanted.
        let _ = reply.send(Settled {
            outputs,
            capabilities: self.capabilities.clone(),
        });
    }

    /// Does what `action` says about when a frame is asked for.
    fn act(&mut self, action: FlowAction) {
        match action {
            FlowAction::Nothing => {}
            FlowAction::ArmTimer => self.arrange_frame(),
            FlowAction::AskForSnapshot(frame) => self.ask_for_snapshot(frame),
        }
    }

    /// Has the next frame asked for when the first output due begins its own.
    fn arrange_frame(&mut self) {
        let begins = self.begins().min().unwrap_or_default();
        let delay = begins.saturating_sub(presentation::now());
        match Timer::once(&self.handle, &self.ledger, delay, Self::timer_fired) {
            Ok(timer) => {
                tracing::trace!(?delay, "frame arranged");
                self.timer = Some(timer);
                self.arranged_for = begins;
            }
            Err(error) => tracing::warn!(%error, "could not arrange a frame"),
        }
    }

    /// Returns when each output that is due begins its frame.
    fn begins(&self) -> impl Iterator<Item = Duration> {
        self.devices
            .values()
            .flat_map(|device| device.connected.values())
            .filter_map(ConnectedOutput::begins)
    }

    /// Asks for a frame of every output to be drawn, unless one is on its way.
    fn want_frame(&mut self) {
        self.want_frame_on(&ChangedOutputs::All);
    }

    /// Asks for a frame of `outputs` to be drawn, unless one is on its way.
    ///
    /// Another then follows it for them.
    fn want_frame_on(&mut self, outputs: &ChangedOutputs) {
        let now = Instant::now();
        for device in self.devices.values_mut() {
            for connected_output in device.connected.values_mut() {
                connected_output.note_due(now);
            }
        }
        if !self.is_active {
            return;
        }
        let action = self.flow.scene_changed(outputs);
        self.act(action);
        // An output may begin sooner than the one the frame was arranged for.
        if self.flow.is_armed()
            && self
                .begins()
                .min()
                .is_some_and(|begins| begins < self.arranged_for)
        {
            self.arrange_frame();
        }
    }

    /// The wait for a frame is over.
    fn timer_fired(&mut self) {
        let action = self.flow.timer_fired();
        self.act(action);
    }

    /// Returns the outputs that are due a frame and begin it by `time`.
    fn due_outputs(&self, time: Duration) -> Vec<OutputKey> {
        let mut due: Vec<OutputKey> = self
            .devices
            .values()
            .flat_map(|device| device.connected.values())
            .filter(|connected_output| {
                connected_output
                    .begins()
                    .is_some_and(|begins| begins <= time)
            })
            .map(|connected_output| connected_output.key)
            .collect();
        due.sort();
        due
    }

    /// Asks the control thread for the pictures of the outputs that are due.
    fn ask_for_snapshot(&mut self, frame: FrameId) {
        let outputs = if self.is_active {
            self.due_outputs(presentation::now() + Self::TOGETHER)
        } else {
            Vec::new()
        };
        if outputs.is_empty() {
            self.flow.pictures_arrived(frame);
            let action = self.flow.frame_finished();
            self.act(action);
            if self.is_active && self.begins().min().is_some() {
                self.want_frame();
            }
            return;
        }
        self.asked_at = Some(Instant::now());
        self.asked_for.clone_from(&outputs);
        self.tell(RenderEvent::SnapshotWanted { frame, outputs });
        // Drawing must never stop for good because an answer was lost.
        self.watchdog = Timer::once(
            &self.handle,
            &self.ledger,
            Self::PICTURES_WAIT,
            move |gpu: &mut Self| {
                if let Some(action) = gpu.flow.abandon(frame) {
                    tracing::warn!("the pictures of a frame never came; asking again later");
                    gpu.act(action);
                }
            },
        )
        .inspect_err(|error| {
            tracing::warn!(
                %error,
                "could not set the wait for a frame's pictures; a lost answer would stop drawing"
            );
        })
        .ok();
    }

    /// Asks for a frame on each of `outputs`; those not waiting for one are
    /// drawn soon.
    fn scene_changed(&mut self, outputs: &ChangedOutputs) {
        let mut is_any_due = false;
        for device in self.devices.values_mut() {
            for connected_output in device.connected.values_mut() {
                if outputs.contains(connected_output.key) {
                    connected_output.frames.request();
                }
                is_any_due |= connected_output.frames.is_due();
            }
        }
        if is_any_due {
            self.want_frame_on(outputs);
        }
    }

    /// Draws the pictures asked for as frame `frame`.
    fn draw_frame(&mut self, frame: FrameId, inputs: Vec<FrameInput>) {
        if !self.flow.pictures_arrived(frame) {
            return;
        }
        self.watchdog = None;
        let pictures_at = Instant::now();
        let timing = FrameTiming {
            asked_at: self.asked_at.take().unwrap_or(pictures_at),
            pictures_at,
        };
        let mut pictures: HashMap<OutputKey, Picture> = if self.is_active {
            inputs
                .into_iter()
                .map(|input| (input.key, input.picture))
                .collect()
        } else {
            HashMap::new()
        };
        if let Some(stall) = self.stall.take() {
            DebugHooks::stall_for(stall);
        }
        self.follow_display_wants();
        let primary = self.primary_render_node;
        let mut failure = None;
        let mut drawn: Vec<DrawnOutput> = Vec::new();
        let mut is_any_kept = false;
        let nodes: Vec<DrawnNode> = {
            let mut nodes: Vec<DrawnNode> = Vec::new();
            for node in self.devices.keys().copied() {
                nodes.push(DrawnNode(node));
            }
            nodes
        };
        for DrawnNode(node) in nodes {
            let Some(device) = self.devices.get_mut(&node) else {
                continue;
            };
            let render_node = device.render_node.unwrap_or(primary);
            let renderer = if render_node == primary {
                self.gpus.single_renderer(&primary)
            } else {
                self.gpus.renderer(&primary, &render_node, Fourcc::Argb8888)
            };
            let mut renderer = match renderer {
                Ok(renderer) => renderer,
                Err(error) => {
                    failure.get_or_insert(RenderError::Hardware(error.to_string()).to_string());
                    continue;
                }
            };
            match device.render(&mut renderer, &mut pictures, (&mut self.tickets, timing)) {
                Ok(frames) => {
                    drawn.extend(frames.drawn);
                    is_any_kept |= frames.is_any_kept;
                    Self::follow_gpu(device, (&self.handle, &self.ledger));
                    for crtc in frames.unchanged {
                        Self::throttle(device, crtc, (&self.handle, &self.ledger));
                    }
                }
                Err(error) => {
                    failure.get_or_insert(error.to_string());
                }
            }
        }
        let made_progress = is_any_kept || !drawn.is_empty();
        // One that waits for its time is asked for whatever became of these.
        let is_any_waiting = {
            let now = presentation::now();
            self.begins().any(|begins| begins > now)
        };
        // One that could not be drawn must not hold up, or spin, the others.
        for key in std::mem::take(&mut self.asked_for) {
            if !drawn.iter().any(|output| output.key == key) {
                for device in self.devices.values_mut() {
                    if let Some(connected_output) = device.connected_mut(key) {
                        connected_output.begin_later();
                    }
                }
            }
        }
        // The pictures drawn were asked for before these outputs last changed.
        // Drawing them settled each output as having none due, so the change
        // is asked for again: else the control thread, which has told us of
        // it, would not say so again and the picture would stop for good.
        let changed_since = self.flow.changed_since();
        for device in self.devices.values_mut() {
            for connected_output in device.connected.values_mut() {
                if changed_since.contains(connected_output.key) {
                    connected_output.frames.request();
                }
            }
        }
        self.tell(RenderEvent::FrameDrawn(Box::new(FrameDone {
            outputs: drawn,
            failure,
        })));
        let action = self.flow.frame_finished();
        self.act(action);
        // What is still due (an output that came due since the frame was
        // asked for) is asked for again, but only after a frame that drew:
        // an output the control thread cannot draw must not make this spin.
        if is_any_waiting || made_progress && self.begins().min().is_some() {
            self.want_frame();
        }
    }

    /// Has each output show its frames as was asked of it.
    ///
    /// It is looked at before each frame, not only when it is asked: leaving
    /// the terminal takes an output out of HDR, and what the kernel refused is
    /// tried again.
    fn follow_display_wants(&mut self) {
        if !self.is_active {
            return;
        }
        let mut changed = Vec::new();
        for device in self.devices.values_mut() {
            changed.extend(device.follow_display_wants());
        }
        for key in changed {
            self.tell(RenderEvent::HdrChanged(key));
            self.want_frame();
        }
    }

    /// Notes when the GPU is done with each frame `device` was just sent.
    ///
    /// It tells how long frames take, and so how late the next may begin.
    fn follow_gpu(
        device: &mut GpuDevice,
        (handle, ledger): (&LoopHandle<'static, Self>, &ResourceLedger),
    ) {
        let node = device.node;
        for (&crtc, connected_output) in &mut device.connected {
            let Some(point) = connected_output.finishing.take() else {
                continue;
            };
            let wait = GpuWait::until(
                handle,
                ledger,
                "a frame's GPU work",
                point,
                move |gpu: &mut Self| {
                    if let Some(connected_output) = gpu
                        .devices
                        .get_mut(&node)
                        .and_then(|device| device.connected.get_mut(&crtc))
                    {
                        connected_output.draw_start.ready(presentation::now());
                    }
                },
            );
            match wait {
                Ok(wait) => connected_output.gpu_wait = Some(wait),
                Err(error) => tracing::warn!(%error, "could not follow a frame's GPU work"),
            }
        }
    }

    /// Waits one refresh interval after `crtc`'s unchanged frame before
    /// letting it draw again.
    fn throttle(
        device: &mut GpuDevice,
        crtc: crtc::Handle,
        (handle, ledger): (&LoopHandle<'static, Self>, &ResourceLedger),
    ) {
        let node = device.node;
        let Some(connected_output) = device.connected.get_mut(&crtc) else {
            return;
        };
        match Timer::once(
            handle,
            ledger,
            connected_output.frame_interval(),
            move |gpu: &mut Self| {
                gpu.wait_over(node, crtc);
            },
        ) {
            Ok(timer) => connected_output.throttle = Some(timer),
            Err(error) => tracing::warn!(%error, "could not wait for the next frame"),
        }
    }

    /// Notes that GPU `node`'s output on `crtc` showed its frame, as its page
    /// flip's `metadata` says.
    ///
    /// Tells the control thread, and draws again if one is due.
    fn frame_shown(
        &mut self,
        node: DrmNode,
        crtc: crtc::Handle,
        metadata: Option<&DrmEventMetadata>,
    ) {
        let Some(device) = self.devices.get_mut(&node) else {
            return;
        };
        let Some(key) = device
            .connected
            .get(&crtc)
            .map(|connected_output| connected_output.key)
        else {
            return;
        };
        let (shown, is_due) = device.frame_shown(crtc, metadata);
        self.tell(RenderEvent::FrameShown { key, shown });
        self.answer_once_landed();
        if is_due {
            self.want_frame_on(&key.into());
        }
    }

    /// Tells whoever asked that nothing more be drawn, once no frame is on
    /// its way to an output.
    fn answer_once_landed(&mut self) {
        if self.landing.is_none() {
            return;
        }
        let is_any_on_its_way = self
            .devices
            .values()
            .flat_map(|device| device.connected.values())
            .any(|connected_output| connected_output.facts.has_frame_on_its_way());
        if is_any_on_its_way {
            return;
        }
        if let Some(reply) = self.landing.take() {
            // vaht waits on this only while it stops, and stops anyway.
            let _ = reply.send(());
        }
    }

    /// Notes that GPU `node`'s output on `crtc` waited out a refresh after an
    /// unchanged frame.
    ///
    /// It draws again if one is due.
    fn wait_over(&mut self, node: DrmNode, crtc: crtc::Handle) {
        let Some(device) = self.devices.get_mut(&node) else {
            return;
        };
        let Some(key) = device
            .connected
            .get(&crtc)
            .map(|connected_output| connected_output.key)
        else {
            return;
        };
        let is_due = device.wait_over(crtc);
        let kept = device
            .connected
            .get_mut(&crtc)
            .and_then(|connected_output| connected_output.kept.take());
        if let Some(kept) = kept {
            self.tell(RenderEvent::FrameDrawn(Box::new(FrameDone {
                outputs: vec![kept],
                failure: None,
            })));
        }
        self.tell(RenderEvent::WaitOver(key));
        if is_due {
            self.want_frame_on(&key.into());
        }
    }

    /// Returns the primary GPU's renderer.
    fn renderer(&mut self) -> Result<DrmRenderer<'_>, RenderError> {
        self.gpus
            .single_renderer(&self.primary_render_node)
            .map_err(|error| RenderError::Hardware(error.to_string()))
    }

    /// Draws a capture and tells the control thread its pixels.
    fn capture(&mut self, request: CaptureRequest) {
        let CaptureRequest {
            ticket,
            picture,
            shape,
        } = request;
        let result = self.read_capture(picture, shape);
        self.tell(RenderEvent::CaptureDone { ticket, result });
    }

    /// Draws a capture and reads its pixels.
    fn read_capture(
        &mut self,
        picture: Picture,
        shape: capture::CaptureShape,
    ) -> Result<capture::CapturedImage, CaptureError> {
        let pending = {
            let renderer = self
                .gpus
                .single_renderer(&self.primary_render_node)
                .map_err(|error| CaptureError::Draw(Box::new(error)))?;
            let mut renderer = renderer;
            capture::begin_capture::<_, GlesTexture>(
                (&mut renderer, &mut self.capture_textures),
                picture,
                shape,
            )?
        };
        let mut renderer = self
            .renderer()
            .map_err(|error| CaptureError::Draw(Box::new(error)))?;
        capture::finish_capture(&mut renderer, pending)
    }

    /// Draws a capture into a client's GPU buffer, and tells the control
    /// thread once the GPU is done with it.
    fn capture_into(
        &mut self,
        ticket: RenderTicket,
        request: CaptureRequest,
        mut dmabuf: smithay::backend::allocator::dmabuf::Dmabuf,
    ) {
        let CaptureRequest { picture, shape, .. } = request;
        let result = self
            .gpus
            .single_renderer(&self.primary_render_node)
            .map_err(|error| CaptureError::Draw(Box::new(error)))
            .and_then(|mut renderer| {
                capture::draw_capture_into(
                    (&mut renderer, &mut self.capture_textures),
                    picture,
                    shape,
                    &mut dmabuf,
                )
            })
            .and_then(|point| {
                point
                    .wait()
                    .map_err(|_interrupted| CaptureError::GpuInterrupted)
            });
        self.tell(RenderEvent::CaptureIntoDone { ticket, result });
    }

    /// Tries a client's GPU buffer, and tells the control thread whether it
    /// can be drawn.
    fn import_dmabuf(
        &mut self,
        ticket: RenderTicket,
        dmabuf: &smithay::backend::allocator::dmabuf::Dmabuf,
    ) {
        let is_imported = self
            .renderer()
            .is_ok_and(|mut renderer| renderer.import_dmabuf(dmabuf, None).is_ok());
        self.tell(RenderEvent::DmabufImported {
            ticket,
            is_imported,
        });
    }

    /// Frees textures cached for client buffers that no longer exist.
    fn release_unused_textures(&mut self) {
        self.capture_textures.drop_dead();
        for device in self.devices.values_mut() {
            device.drop_dead_textures();
        }
        if let Ok(mut renderer) = self.renderer()
            && let Err(error) = renderer.cleanup_texture_cache()
        {
            tracing::warn!(%error, "could not free unused textures");
        }
    }

    /// Returns the device and connected output of the output `key`.
    fn screen_of(&mut self, key: OutputKey) -> Option<(&mut GpuDevice, crtc::Handle)> {
        self.devices.values_mut().find_map(|device| {
            let crtc = device
                .connected
                .iter()
                .find(|(_, connected_output)| connected_output.key == key)
                .map(|(crtc, _)| *crtc)?;
            Some((device, crtc))
        })
    }

    /// Puts the output `key` in the mode nearest `wanted`.
    fn set_mode(&mut self, key: OutputKey, wanted: Option<crate::config::WantedMode>) {
        let primary = self.primary_render_node;
        let mut refused = None;
        for device in self.devices.values_mut() {
            let render_node = device.render_node.unwrap_or(primary);
            if let Some(connected_output) = device.connected_mut(key)
                && let Ok(mut renderer) = self.gpus.single_renderer(&render_node)
                && let Err(mode) = connected_output.set_mode(wanted, &mut renderer)
            {
                refused = Some(mode);
            }
        }
        if let Some(mode) = refused {
            self.tell(RenderEvent::ModeRefused { key, mode });
        }
        self.want_frame();
    }
}

/// A GPU whose outputs are being drawn, by its node.
struct DrawnNode(DrmNode);

impl RenderWork for DrmGpu {
    fn handle(&mut self, request: RenderRequest) -> bool {
        match request {
            RenderRequest::SceneChanged(outputs) => self.scene_changed(&outputs),
            RenderRequest::Frame { frame, outputs } => self.draw_frame(frame, outputs),
            RenderRequest::AddGpu { node, fd, path } => self.add_device(node, fd, &path),
            RenderRequest::RescanGpu(node) => self.rescan_gpu(node),
            RenderRequest::Rescanned { node, found } => self.finish_rescan(node, found.0),
            RenderRequest::RemoveGpu(node) => self.remove_gpu(node),
            RenderRequest::Settle(reply) => self.settle(&reply),
            RenderRequest::Pause => self.pause(),
            RenderRequest::Resume => self.resume(),
            RenderRequest::SetEnabled { key, is_enabled } => {
                let display = self.display.clone();
                if let Some((device, crtc)) = self.screen_of(key)
                    && let Some(connected_output) = device.connected.get_mut(&crtc)
                {
                    connected_output.set_enabled(is_enabled, &display);
                }
                if is_enabled {
                    self.want_frame();
                } else {
                    self.tell(RenderEvent::FrameForgotten(key));
                }
            }
            RenderRequest::SetPower { key, is_on } => {
                if let Some((device, crtc)) = self.screen_of(key)
                    && let Some(connected_output) = device.connected.get_mut(&crtc)
                {
                    connected_output.set_powered(is_on);
                }
                if !is_on {
                    self.tell(RenderEvent::FrameForgotten(key));
                }
                self.want_frame();
            }
            RenderRequest::SetMode { key, wanted } => self.set_mode(key, wanted),
            RenderRequest::SetGamma { key, ramps } => {
                if let Some((device, _)) = self.screen_of(key) {
                    device.set_gamma(key, ramps.as_ref());
                }
            }
            RenderRequest::SetDisplayWants { key, wants } => {
                if let Some((device, crtc)) = self.screen_of(key)
                    && let Some(connected_output) = device.connected.get_mut(&crtc)
                {
                    connected_output.wants = Some(wants);
                }
            }
            RenderRequest::ImportDmabuf { ticket, dmabuf } => self.import_dmabuf(ticket, &dmabuf),
            RenderRequest::Capture(request) => self.capture(*request),
            RenderRequest::CaptureInto {
                ticket,
                request,
                dmabuf,
            } => self.capture_into(ticket, *request, dmabuf),
            RenderRequest::ReleaseUnusedTextures => self.release_unused_textures(),
            RenderRequest::PrepareLeases { node, connectors } => {
                self.prepare_leases(node, &connectors);
            }
            RenderRequest::PrepareToLetGo => self.prepare_to_let_go(),
            RenderRequest::StopDrawing(reply) => {
                self.is_active = false;
                self.landing = Some(reply);
                self.answer_once_landed();
            }
            RenderRequest::Stall(duration) => self.stall = Some(duration),
            RenderRequest::AddOutput { .. }
            | RenderRequest::RemoveOutput(_)
            | RenderRequest::Resize { .. } => {}
            RenderRequest::Shutdown => return false,
        }
        true
    }
}
