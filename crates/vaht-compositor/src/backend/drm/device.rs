//! One GPU's display side: its connectors, the outputs on them, and their
//! frames.
//!
//! A [`GpuDevice`] scans its connectors and makes an [`Output`] for each
//! monitor plugged in, with a `DrmOutput` that composes the scene's
//! elements onto the monitor's planes (a window on a plane of its own
//! skips the GPU entirely). Its decisions (which mode, which planes, when
//! the next frame) are the planner's ([`super::plan`]); this only carries
//! them out.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::gbm::GbmAllocator;
use smithay::backend::drm::compositor::{DrmCompositor, FrameFlags};
use smithay::backend::drm::exporter::gbm::GbmFramebufferExporter;
use smithay::backend::drm::output::{DrmOutput, DrmOutputManager, DrmOutputRenderElements};
use smithay::backend::drm::{
    DrmDeviceFd, DrmEventMetadata, DrmNode, DrmSurface, NodeType, VrrSupport,
};
use smithay::backend::renderer::ImportDma as _;
use smithay::backend::renderer::multigpu::MultiTexture;
use smithay::reexports::wayland_protocols::wp::linux_dmabuf::zv1::server::zwp_linux_dmabuf_feedback_v1::TrancheFlags;
use smithay::wayland::dmabuf::DmabufFeedbackBuilder;
use smithay::output::{Mode as OutputModeInfo, Output, PhysicalProperties};
use smithay::reexports::drm::control::{Device as _, Mode, ModeTypeFlags, connector, crtc};
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::reexports::wayland_server::backend::GlobalId;
use smithay_drm_extras::display_info;
use smithay_drm_extras::drm_scanner::{DrmScanEvent, DrmScanResult, DrmScanner};

use super::DrmRenderer;
use super::facts::DrmOutputFacts;
use super::gpu::DrmGpu;
use super::hdr::{self, HdrCapability};
use super::lateness::{FrameTiming, LateWatch, Lateness};
use super::lease::Headset;
use super::plan::{self, ConnectorMode, FrameState, GpuQuirks, ModeFit, Rescan, TopWindow};
use super::scanout::Scanout;
use crate::Compositor;
use crate::backend::{OutputEvent, RenderError};
use crate::color::ImageDescription;
use crate::config::{HdrRequest, OutputMode, OutputSettings, Vrr};
use crate::event_source::{EventSource, Timer};
use crate::gamma::GammaRamps;
use crate::log_fields;
use crate::outputs::{Outputs, OwnedIdentity};
use crate::presentation::{self, FrameShown, PresentationTicket, PresentationTickets};
use crate::render::{DrawnOutput, OutputKey};
use crate::scene::SurfaceDmabufFeedback;
use crate::scene::{self, OutputElement, Picture, Realizer, RenderCaches};

/// How a GPU's outputs are driven.
pub(super) type GpuOutputManager = DrmOutputManager<
    GbmAllocator<DrmDeviceFd>,
    GbmFramebufferExporter<DrmDeviceFd>,
    PresentationTicket,
    DrmDeviceFd,
>;

/// One output's driver.
type GpuOutput = DrmOutput<
    GbmAllocator<DrmDeviceFd>,
    GbmFramebufferExporter<DrmDeviceFd>,
    PresentationTicket,
    DrmDeviceFd,
>;

/// One GPU's display side.
pub(super) struct GpuDevice {
    /// The GPU's display node.
    pub(super) node: DrmNode,
    /// The node that renders for it: its own, or none for a display-only
    /// device another GPU renders for.
    pub(super) render_node: Option<DrmNode>,
    /// Drives its outputs.
    pub(super) manager: GpuOutputManager,
    /// Notices connectors plugged and unplugged.
    scanner: Arc<Mutex<DrmScanner>>,
    /// Where the connector rescan that a change reported starts.
    pub(super) rescan: Rescan,
    /// What its driver needs done differently.
    quirks: GpuQuirks,
    /// Each monitor's output, by the CRTC driving it.
    pub(super) connected: HashMap<crtc::Handle, ConnectedOutput>,
    /// The headsets plugged in, left dark for programs to lease.
    pub(super) headsets: Vec<Headset>,
    /// Its vertical blank events, registered while it lives.
    pub(super) _events: EventSource<DrmGpu>,
}

/// Whether a monitor is in HDR, and how.
#[derive(Debug, Clone, Copy, PartialEq)]
enum HdrMode {
    /// In SDR.
    Sdr,
    /// In HDR10.
    Hdr {
        /// Its peak, in cd/m².
        peak: f64,
        /// SDR white, in cd/m².
        sdr_white: f64,
    },
}

impl Drop for GpuDevice {
    fn drop(&mut self) {
        tracing::info!(node = %self.node, "letting go of the GPU's outputs");
        // A monitor left in HDR would show the console, or the next
        // compositor, washed out.
        self.leave_hdr();
    }
}

/// One monitor's output.
pub(super) struct ConnectedOutput {
    /// What the control thread knows the output by.
    pub(super) key: OutputKey,
    /// Notices frames sent to the monitor late.
    late_watch: LateWatch,
    /// What the control thread may read of it.
    facts: Arc<DrmOutputFacts>,
    /// The mode its monitor is in, which the output's state may be ahead of
    /// while a change is on its way.
    applied_mode: OutputModeInfo,
    /// The output clients see.
    pub(super) output: Output,
    /// The connector it is on.
    connector: connector::Info,
    /// Composes its frames.
    drm_output: GpuOutput,
    /// Its global while it is on.
    global: Option<GlobalId>,
    /// Where its frames are.
    pub(super) frames: FrameState,
    /// The wait after a frame that changed nothing.
    pub(super) throttle: Option<Timer<DrmGpu>>,
    /// When the frame on its way went to the monitor, for the trace of
    /// how long the monitor took to show it.
    queued_at: Option<Instant>,
    /// Whether its monitor is awake (`zwlr_output_power_v1`).
    is_powered: bool,
    /// How many values each of its gamma ramps has, if it has any: a fact
    /// of the CRTC, read once so asking never reaches the kernel.
    gamma_size: Option<u32>,
    /// The colors a night-light tool set, if one did.
    gamma: Option<GammaRamps>,
    /// What its monitor can show in HDR, if it can.
    hdr_capability: Option<HdrCapability>,
    /// Whether it is in HDR, and how.
    hdr: HdrMode,
    /// What the kernel last refused, so the refusal is logged once.
    hdr_refused: Option<HdrMode>,
    /// What clients on it are told of buffers, as their surfaces are
    /// scanned out or composited.
    dmabuf_feedback: Option<Arc<SurfaceDmabufFeedback>>,
    /// The textures of the surfaces it shows.
    textures: RenderCaches<MultiTexture>,
    /// How the last frame that changed anything reached the monitor.
    scanout: Scanout,
}

/// What one pass drew on a device's outputs.
#[derive(Debug, Default)]
pub(super) struct DeviceFrames {
    /// The CRTCs of the outputs whose frame changed nothing.
    pub(super) unchanged: Vec<crtc::Handle>,
    /// What each output drawn says of its frame.
    pub(super) drawn: Vec<DrawnOutput>,
}

/// What a GPU device needs from the rest of the backend to change its
/// outputs: where globals go, and a renderer for the device.
pub(super) struct DeviceContext<'context, 'renderer> {
    /// Where the outputs' globals are advertised.
    pub(super) display: &'context DisplayHandle,
    /// A renderer for this device.
    pub(super) renderer: &'context mut DrmRenderer<'renderer>,
    /// The render nodes of the primary GPU and of the one rendering for
    /// this device.
    pub(super) nodes: (DrmNode, DrmNode),
    /// The formats the primary GPU's renderer reads.
    pub(super) primary_formats: &'context FormatSet,
    /// What `outputs.toml` says, while the first monitors are being set up.
    ///
    /// Each is put in the mode a profile wants at once, not in its preferred
    /// one first, so a monitor is not made to change modes (seconds, on a
    /// television) before its first frame. None afterwards.
    pub(super) first_outputs: Option<&'context OutputSettings>,
    /// The number the next output is known by.
    pub(super) next_key: &'context mut u32,
}

impl DeviceContext<'_, '_> {
    /// Returns the name for the next output, never used before.
    fn take_key(&mut self) -> OutputKey {
        let key = OutputKey::new(*self.next_key);
        *self.next_key += 1;
        key
    }
}

impl GpuDevice {
    /// A GPU's display side, before its connectors are scanned.
    pub(super) fn new(
        node: DrmNode,
        render_node: Option<DrmNode>,
        manager: GpuOutputManager,
        quirks: GpuQuirks,
        events: EventSource<DrmGpu>,
    ) -> Self {
        Self {
            node,
            render_node,
            manager,
            scanner: Arc::new(Mutex::new(DrmScanner::new())),
            rescan: Rescan::default(),
            quirks,
            connected: HashMap::new(),
            headsets: Vec::new(),
            _events: events,
        }
    }

    /// Scans the connectors again, setting up each monitor plugged in
    /// since and dropping each unplugged; returns what changed.
    pub(super) fn scan(&mut self, context: &mut DeviceContext<'_, '_>) -> Vec<OutputEvent> {
        let (scanner, device) = self.prober();
        let found = scanner
            .lock()
            .expect("not poisoned")
            .scan_connectors(&device);
        self.apply_scan(found, context)
    }

    /// Returns what probing the connectors takes: the scanner, which
    /// remembers what the last probe found, and the device to probe. A probe
    /// reads each monitor's identity over its cable, and may run on any
    /// thread.
    pub(super) fn prober(&self) -> (Arc<Mutex<DrmScanner>>, DrmDeviceFd) {
        (
            Arc::clone(&self.scanner),
            self.manager.device().device_fd().clone(),
        )
    }

    /// Sets up each monitor plugged in and drops each unplugged, as `found`,
    /// what a probe found, says; returns what changed.
    pub(super) fn apply_scan(
        &mut self,
        found: std::io::Result<DrmScanResult>,
        context: &mut DeviceContext<'_, '_>,
    ) -> Vec<OutputEvent> {
        let scan = match found {
            Ok(scan) => scan,
            Err(error) => {
                tracing::warn!(%error, node = %self.node, "could not scan the connectors");
                return Vec::new();
            }
        };
        let scan: Vec<DrmScanEvent> = scan.into_iter().collect();
        let wanted = context
            .first_outputs
            .map(|settings| self.planned_modes(&scan, settings))
            .unwrap_or_default();
        let mut events = Vec::new();
        for event in scan {
            match event {
                DrmScanEvent::Connected {
                    connector,
                    crtc: Some(crtc),
                } => {
                    let mode = wanted
                        .iter()
                        .find(|(name, _)| *name == ConnectedOutput::connector_name(&connector))
                        .map(|(_, mode)| *mode);
                    if let Some(output) = self.connect(connector, crtc, mode, context) {
                        events.push(OutputEvent::Connected(output));
                    }
                }
                DrmScanEvent::Disconnected {
                    crtc: Some(crtc), ..
                } => {
                    self.headsets.retain(|headset| headset.crtc != crtc);
                    if let Some(mut connected_output) = self.connected.remove(&crtc) {
                        if let Some(global) = connected_output.global.take() {
                            context.display.remove_global::<Compositor>(global);
                        }
                        events.push(OutputEvent::Disconnected(connected_output.output));
                    }
                }
                DrmScanEvent::Changed { connector, .. } => {
                    if let Some(connected_output) =
                        self.connected.values_mut().find(|connected_output| {
                            connected_output.connector.handle() == connector.handle()
                        })
                    {
                        connected_output.connector = connector;
                        connected_output.set_preferred_mode();
                        events.push(OutputEvent::Changed(connected_output.output.clone()));
                    }
                }
                DrmScanEvent::Connected {
                    crtc: None,
                    connector,
                } => tracing::warn!(
                    connector = ConnectedOutput::connector_name(&connector),
                    "no CRTC is free to drive a monitor plugged in"
                ),
                DrmScanEvent::Disconnected { crtc: None, .. } => {}
            }
        }
        events
    }

    /// Returns the mode `settings` want each monitor `scan` finds plugged in
    /// to be in, for those that have one.
    fn planned_modes(
        &self,
        scan: &[DrmScanEvent],
        settings: &OutputSettings,
    ) -> Vec<(String, OutputMode)> {
        let identities: Vec<OwnedIdentity> = scan
            .iter()
            .filter_map(|event| match event {
                DrmScanEvent::Connected {
                    connector,
                    crtc: Some(_),
                } if !self.is_non_desktop(connector.handle()) => Some(self.identity_of(connector)),
                DrmScanEvent::Connected { .. }
                | DrmScanEvent::Disconnected { .. }
                | DrmScanEvent::Changed { .. } => None,
            })
            .collect();
        Outputs::planned_modes(settings, &identities)
    }

    /// Returns what identifies the monitor on `connector`: its name, and
    /// what its EDID says of the display.
    fn identity_of(&self, connector: &connector::Info) -> OwnedIdentity {
        let display = display_info::for_connector(self.manager.device(), connector.handle());
        let (make, model, serial) = display.map_or_else(Default::default, |edid| {
            (
                edid.make().unwrap_or_default(),
                edid.model().unwrap_or_default(),
                edid.serial().unwrap_or_default(),
            )
        });
        OwnedIdentity {
            connector: ConnectedOutput::connector_name(connector),
            make,
            model,
            serial,
        }
    }

    /// Returns every output, for when the device goes away.
    pub(super) fn drain(&mut self, display: &DisplayHandle) -> Vec<OutputEvent> {
        self.connected
            .drain()
            .map(|(_, mut connected_output)| {
                if let Some(global) = connected_output.global.take() {
                    display.remove_global::<Compositor>(global);
                }
                OutputEvent::Disconnected(connected_output.output)
            })
            .collect()
    }

    /// Sets up the monitor on `connector`, driven by `crtc`, in the mode
    /// nearest `wanted` (its preferred one without it); none if it is not a
    /// desktop monitor or cannot be driven.
    fn connect(
        &mut self,
        connector: connector::Info,
        crtc: crtc::Handle,
        wanted: Option<OutputMode>,
        context: &mut DeviceContext<'_, '_>,
    ) -> Option<Output> {
        let name = ConnectedOutput::connector_name(&connector);
        if self.is_non_desktop(connector.handle()) {
            self.add_headset(&connector, crtc, name);
            return None;
        }
        let modes = ConnectedOutput::modes_of(&connector);
        let Some((index, _)) = plan::choose_mode(&modes, wanted) else {
            tracing::warn!(connector = name, "the monitor offers no mode");
            return None;
        };
        let mode = connector.modes()[index];
        let display = display_info::for_connector(self.manager.device(), connector.handle());
        let hdr_capability = display.as_ref().and_then(|edid| {
            let metadata = edid.hdr_static_metadata();
            let takes_hdr10 = metadata.pq && edid.supported_signal_colorimetry().bt2020_rgb;
            HdrCapability::of(
                takes_hdr10,
                [
                    metadata.desired_content_max_luminance,
                    metadata.desired_content_max_frame_avg_luminance,
                    metadata.desired_content_min_luminance,
                ],
            )
        });
        let (make, display_model, serial_number) = display.map_or_else(Default::default, |edid| {
            (
                edid.make().unwrap_or_default(),
                edid.model().unwrap_or_default(),
                edid.serial().unwrap_or_default(),
            )
        });
        let output = ConnectedOutput::new_output(
            name.clone(),
            &connector,
            (make, display_model, serial_number),
        );
        let output_mode = OutputModeInfo::from(mode);
        // Every mode the monitor offers, so a program that arranges outputs
        // (wdisplays, wlr-randr) can offer them all.
        ConnectedOutput::advertise_modes(&output, &connector);
        output.set_preferred(output_mode);
        output.change_current_state(Some(output_mode), None, None, None);
        let planes = self.manager.device().planes(&crtc).ok().map(|mut planes| {
            if !self.quirks.allows_overlay_planes {
                planes.overlay.clear();
            }
            planes
        });
        let drm_output = match self
            .manager
            .lock()
            .initialize_output::<_, OutputElement<DrmRenderer<'_>>>(
                crtc,
                mode,
                &[connector.handle()],
                &output,
                planes,
                context.renderer,
                &DrmOutputRenderElements::default(),
            ) {
            Ok(drm_output) => drm_output,
            Err(error) => {
                tracing::warn!(?error, connector = name, "could not drive the monitor");
                return None;
            }
        };
        let dmabuf_feedback = drm_output
            .with_compositor(|compositor| Self::dmabuf_feedback(context, compositor.surface()));
        let key = context.take_key();
        let gamma_size = Self::read_gamma_size(&self.manager, crtc);
        let facts = Arc::new(DrmOutputFacts::new(key, gamma_size));
        output
            .user_data()
            .insert_if_missing_threadsafe(|| Arc::clone(&facts));
        let global = output.create_global::<Compositor>(context.display);
        tracing::info!(connector = name, mode = ?output_mode, "monitor set up");
        self.connected.insert(
            crtc,
            ConnectedOutput {
                key,
                late_watch: LateWatch::default(),
                facts,
                applied_mode: output_mode,
                output: output.clone(),
                connector,
                drm_output,
                global: Some(global),
                frames: FrameState::Due,
                throttle: None,
                queued_at: None,
                is_powered: true,
                gamma_size,
                gamma: None,
                hdr_capability,
                hdr: HdrMode::Sdr,
                hdr_refused: None,
                dmabuf_feedback: dmabuf_feedback.map(Arc::new),
                textures: RenderCaches::default(),
                scanout: Scanout::default(),
            },
        );
        Some(output)
    }

    /// Returns whether the DRM node `display` (a device number) is a node of
    /// the GPU `node` is one of: its primary, control and render nodes are
    /// the one GPU.
    fn is_same_gpu(display: u64, node: DrmNode) -> bool {
        let primary_of = |node: DrmNode| {
            node.node_with_type(NodeType::Primary)
                .and_then(Result::ok)
                .map_or(node.dev_id(), |primary| primary.dev_id())
        };
        DrmNode::from_dev_id(display).is_ok_and(|display| primary_of(display) == primary_of(node))
    }

    /// The `linux-dmabuf` versions the scan-out tranches are sent to.
    const SCANOUT_VERSIONS: std::ops::RangeInclusive<u32> = 4..=6;

    /// Returns the `linux-dmabuf` feedback for client surfaces on the display `surface` drives.
    ///
    /// It is as `context`'s GPUs read and its planes scan out: the scanout
    /// tranche lists only formats the renderer reads too, so a buffer that
    /// cannot go on a plane can always be drawn.
    ///
    /// It is the same whether a surface is on a plane now or not, and for as
    /// long as the monitor lasts: a client that sees its feedback change
    /// rebuilds its swapchain, and NVIDIA's Vulkan stack made a fullscreen
    /// game do so every frame when the feedback followed each frame's
    /// scan-out decision. The scanout tranche is offered only where the
    /// display is on the GPU that renders: from a display on another GPU it
    /// would send every client's buffers to that GPU, including the many
    /// that are only composited.
    fn dmabuf_feedback(
        context: &DeviceContext<'_, '_>,
        surface: &DrmSurface,
    ) -> Option<SurfaceDmabufFeedback> {
        let (primary, render_node) = context.nodes;
        let render_formats = context.renderer.dmabuf_formats();
        let readable: FormatSet = context
            .primary_formats
            .iter()
            .chain(render_formats.iter())
            .copied()
            .collect();
        let planes = surface.planes();
        let plane_formats: FormatSet = surface
            .plane_info()
            .formats
            .iter()
            .copied()
            .chain(
                planes
                    .overlay
                    .iter()
                    .flat_map(|plane| plane.formats.iter().copied()),
            )
            .collect::<FormatSet>()
            .intersection(&readable)
            .copied()
            .collect();
        let display = surface.device_fd().dev_id().ok()?;
        let mut builder =
            DmabufFeedbackBuilder::new(primary.dev_id(), context.primary_formats.clone());
        let is_scanout_offered =
            Self::is_same_gpu(display, primary) && plane_formats.iter().next().is_some();
        tracing::debug!(is_scanout_offered, "dmabuf feedback for a monitor");
        if is_scanout_offered {
            builder = builder.add_preference_tranche(
                display,
                TrancheFlags::Scanout,
                plane_formats,
                Self::SCANOUT_VERSIONS,
            );
        }
        let feedback = builder
            .add_preference_tranche(
                render_node.dev_id(),
                TrancheFlags::Sampling,
                render_formats,
                Self::SCANOUT_VERSIONS,
            )
            .build()
            .map_err(|error| {
                tracing::warn!(%error, "no dmabuf feedback for the monitor");
                error
            })
            .ok()?;
        Some(SurfaceDmabufFeedback { feedback })
    }

    /// Leaves the headset on `connector` dark, driven by `crtc` once a
    /// program leases it.
    fn add_headset(&mut self, connector: &connector::Info, crtc: crtc::Handle, name: String) {
        tracing::info!(
            connector = name,
            "not a desktop monitor (a headset); left for leasing"
        );
        let description = display_info::for_connector(self.manager.device(), connector.handle())
            .map(|info| {
                format!(
                    "{} {}",
                    info.make().unwrap_or_default(),
                    info.model().unwrap_or_default()
                )
                .trim()
                .to_owned()
            })
            .unwrap_or_default();
        self.headsets
            .retain(|headset| headset.connector != connector.handle());
        self.headsets.push(Headset {
            connector: connector.handle(),
            crtc,
            name,
            description,
        });
    }

    /// Returns whether the connector `handle` says its monitor is not for
    /// the desktop (a VR headset, leased to the program that drives it).
    fn is_non_desktop(&self, handle: connector::Handle) -> bool {
        let device = self.manager.device();
        let Ok(properties) = device.get_properties(handle) else {
            return false;
        };
        properties.into_iter().any(|(property, value)| {
            device.get_property(property).is_ok_and(|info| {
                info.name().to_str() == Ok("non-desktop")
                    && info.value_type().convert_value(value).as_boolean() == Some(true)
            })
        })
    }

    /// Returns the connected output known as `key`.
    pub(super) fn connected_mut(&mut self, key: OutputKey) -> Option<&mut ConnectedOutput> {
        self.connected
            .values_mut()
            .find(|connected_output| connected_output.key == key)
    }

    /// Drops the textures of surfaces that are gone from every connected output's.
    pub(super) fn drop_dead_textures(&mut self) {
        for connected_output in self.connected.values_mut() {
            connected_output.textures.drop_dead();
        }
    }

    /// Changes the colors of the output `key` by `ramps`, or back to normal
    /// without, if it is on this device.
    pub(super) fn set_gamma(&mut self, key: OutputKey, ramps: Option<&GammaRamps>) {
        let Some((crtc, connected_output)) = self
            .connected
            .iter_mut()
            .find(|(_, connected_output)| connected_output.key == key)
        else {
            return;
        };
        let Some(size) = connected_output.gamma_size else {
            return;
        };
        connected_output.gamma = ramps.cloned();
        let ramps = ramps.cloned().unwrap_or_else(|| GammaRamps::identity(size));
        Self::apply_gamma(&self.manager, *crtc, &ramps);
    }

    /// Puts the monitors that are meant to be dark out again: after another
    /// program had the GPU they may be lit, as the console left them.
    pub(super) fn keep_dark_screens(&mut self) {
        for connected_output in self.connected.values_mut() {
            if !connected_output.is_drawn()
                && let Err(error) = connected_output
                    .drm_output
                    .with_compositor(DrmCompositor::clear)
            {
                tracing::warn!(%error, output = connected_output.output.name(), "could not keep the monitor off");
            }
        }
    }

    /// Applies the colors night-light tools set again, as after another
    /// program had the GPU.
    pub(super) fn reapply_gamma(&self) {
        for (crtc, connected_output) in &self.connected {
            if let Some(ramps) = &connected_output.gamma {
                Self::apply_gamma(&self.manager, *crtc, ramps);
            }
        }
    }

    /// Puts the monitor of the output `key`, if it is this device's, into
    /// HDR as `request` says, or out of it with none or when it cannot;
    /// returns whether that changed what it shows.
    pub(super) fn set_hdr(&mut self, key: OutputKey, request: Option<HdrRequest>) -> bool {
        let device = self.manager.device();
        let Some(connected_output) = self
            .connected
            .values_mut()
            .find(|connected_output| connected_output.key == key)
        else {
            return false;
        };
        let wanted = request.zip(connected_output.hdr_capability).map_or(
            HdrMode::Sdr,
            |(request, capability)| HdrMode::Hdr {
                peak: request.peak.unwrap_or(capability.peak),
                sdr_white: request.sdr_white,
            },
        );
        if wanted == connected_output.hdr {
            return false;
        }
        let signal = match (wanted, connected_output.hdr_capability.as_ref()) {
            (HdrMode::Hdr { peak, .. }, Some(capability)) => Some((capability, peak)),
            (HdrMode::Sdr | HdrMode::Hdr { .. }, _) => None,
        };
        let signaled = hdr::signal(device, connected_output.connector.handle(), signal);
        if let Err(error) = signaled {
            if connected_output.hdr_refused != Some(wanted) {
                tracing::warn!(
                    error = &error as &dyn std::error::Error,
                    output = connected_output.output.name(),
                    ?wanted,
                    "could not change HDR; trying again each frame"
                );
                connected_output.hdr_refused = Some(wanted);
            }
            return false;
        }
        tracing::info!(
            output = connected_output.output.name(),
            ?wanted,
            "HDR changed"
        );
        connected_output.hdr = wanted;
        connected_output.hdr_refused = None;
        let description = match wanted {
            HdrMode::Sdr => ImageDescription::SRGB,
            HdrMode::Hdr { peak, sdr_white } => ImageDescription::hdr10(peak, sdr_white),
        };
        description.set_for_output(&connected_output.output);
        // Every pixel's encoding changed: draw everything anew.
        connected_output.drm_output.reset_buffers();
        true
    }

    /// Takes every monitor of this device out of HDR, as vaht leaves.
    pub(super) fn leave_hdr(&mut self) {
        let device = self.manager.device();
        for connected_output in self.connected.values_mut() {
            if std::mem::replace(&mut connected_output.hdr, HdrMode::Sdr) != HdrMode::Sdr
                && let Err(error) = hdr::signal(device, connected_output.connector.handle(), None)
            {
                tracing::warn!(
                    error = &error as &dyn std::error::Error,
                    output = connected_output.output.name(),
                    "could not take the monitor out of HDR"
                );
            }
        }
    }

    /// Gets ready to be let go of for good.
    ///
    /// A monitor in HDR is taken out of it, and where the driver refuses the
    /// display state put back (see [`GpuQuirks::restores_state_at_exit`]) the
    /// device is paused, so letting go of it makes no commit that fails, after
    /// waiting for a flip it cannot finish. The kernel restores the console as
    /// the last holder of the device closes it, as it does after a failed
    /// commit.
    pub(super) fn prepare_to_let_go(&mut self) {
        self.leave_hdr();
        // `tools/upstream-watch --drm` sets this to see whether the driver
        // still refuses the restore (upstream.md, issue 3).
        let is_probing = std::env::var_os("VAHT_PROBE_RESTORE_STATE").is_some();
        if !self.quirks.restores_state_at_exit && !is_probing {
            tracing::debug!(node = %self.node, "not putting the display state back: the driver refuses it");
            self.manager.pause();
        }
    }

    /// Reads how many values each of `crtc`'s gamma ramps has, if it has any.
    fn read_gamma_size(manager: &GpuOutputManager, crtc: crtc::Handle) -> Option<u32> {
        let size = manager.device().get_crtc(crtc).ok()?.gamma_length();
        (size > 0).then_some(size)
    }

    /// Sets `crtc`'s gamma ramps to `ramps`.
    fn apply_gamma(manager: &GpuOutputManager, crtc: crtc::Handle, ramps: &GammaRamps) {
        if let Err(error) = manager
            .device()
            .set_gamma(crtc, &ramps.red, &ramps.green, &ramps.blue)
        {
            tracing::warn!(%error, "could not change the monitor's colors");
        }
    }

    /// Draws `scene` on each of this device's outputs that is due and on;
    /// returns those outputs, and the CRTCs of those that changed nothing,
    /// which wait a refresh before the next frame.
    pub(super) fn render(
        &mut self,
        renderer: &mut DrmRenderer<'_>,
        pictures: &mut HashMap<OutputKey, Picture>,
        (tickets, timing): (&mut PresentationTickets, FrameTiming),
    ) -> Result<DeviceFrames, RenderError> {
        let mut frames = DeviceFrames::default();
        for (crtc, connected_output) in &mut self.connected {
            if connected_output.global.is_none()
                || !connected_output.is_powered
                || !connected_output.frames.is_due()
            {
                continue;
            }
            let Some(picture) = pictures.remove(&connected_output.key) else {
                continue;
            };
            let drawn = connected_output.render(renderer, picture, (tickets, timing))?;
            if drawn.ticket.is_none() {
                frames.unchanged.push(*crtc);
            }
            frames.drawn.push(drawn);
        }
        Ok(frames)
    }

    /// Notes that `crtc`'s wait after an unchanged frame is over; returns
    /// whether a frame is due. The wait's timer, which calls this, stays
    /// until replaced: a timer is never dropped in its own callback.
    pub(super) fn wait_over(&mut self, crtc: crtc::Handle) -> bool {
        self.connected
            .get_mut(&crtc)
            .is_some_and(|connected_output| connected_output.frames.finished())
    }

    /// Notes that `crtc`'s frame was shown, as its page flip's `metadata`
    /// says; returns when and how, if it was a frame that clients wait on,
    /// and whether another frame is due.
    pub(super) fn frame_shown(
        &mut self,
        crtc: crtc::Handle,
        metadata: Option<&DrmEventMetadata>,
    ) -> (Option<FrameShown>, bool) {
        let Some(connected_output) = self.connected.get_mut(&crtc) else {
            return (None, false);
        };
        let shown = match connected_output.drm_output.frame_submitted() {
            Ok(Some(ticket)) => {
                let is_variable = connected_output
                    .drm_output
                    .with_compositor(|compositor| compositor.vrr_enabled());
                Some(FrameShown {
                    ticket,
                    time: presentation::shown_at(metadata, presentation::now()),
                    sequence: metadata.map_or(0, |metadata| u64::from(metadata.sequence)),
                    interval: connected_output.frame_interval(),
                    is_variable,
                    kind: presentation::PAGE_FLIP,
                })
            }
            Ok(None) => None,
            Err(error) => {
                tracing::debug!(?error, "a frame was not shown");
                None
            }
        };
        connected_output.facts.set_frame_on_its_way(false);
        if let Some(queued_at) = connected_output.queued_at.take() {
            tracing::trace!(
                output = connected_output.output.name(),
                after = ?queued_at.elapsed(),
                "frame shown"
            );
        }
        (shown, connected_output.frames.finished())
    }
}

impl ConnectedOutput {
    /// Notes at `now` that a frame is due, if one is and it was not known.
    pub(super) fn note_due(&mut self, now: Instant) {
        if self.is_drawn() && self.frames.is_due() {
            self.late_watch.note_due(now);
        }
    }

    /// Returns whether frames are drawn for it: clients see it, and its
    /// monitor is awake.
    pub(super) const fn is_drawn(&self) -> bool {
        self.global.is_some() && self.is_powered
    }

    /// Returns the name clients and `outputs.toml` know the connector by,
    /// such as `HDMI-A-1`.
    fn connector_name(connector: &connector::Info) -> String {
        format!(
            "{}-{}",
            connector.interface().as_str(),
            connector.interface_id()
        )
    }

    /// Makes the output for the monitor on `connector`, which `identity`
    /// (make, model, serial) says what it is.
    fn new_output(
        name: String,
        connector: &connector::Info,
        (make, model, serial_number): (String, String, String),
    ) -> Output {
        let (width, height) = connector.size().unwrap_or((0, 0));
        Output::new(
            name,
            PhysicalProperties {
                size: (
                    i32::try_from(width).unwrap_or_default(),
                    i32::try_from(height).unwrap_or_default(),
                )
                    .into(),
                subpixel: connector.subpixel().into(),
                make,
                model,
                serial_number,
            },
        )
    }

    /// Returns the connector's modes as the planner reads them.
    fn modes_of(connector: &connector::Info) -> Vec<ConnectorMode> {
        connector
            .modes()
            .iter()
            .map(|mode| {
                let (width, height) = mode.size();
                ConnectorMode {
                    width: i32::from(width),
                    height: i32::from(height),
                    refresh_millihertz: OutputModeInfo::from(*mode).refresh,
                    is_preferred: mode.mode_type().contains(ModeTypeFlags::PREFERRED),
                }
            })
            .collect()
    }

    /// Tells `output` of every mode `connector` offers: each is one clients
    /// may ask for, and the preferred and current ones are not the only ones.
    fn advertise_modes(output: &Output, connector: &connector::Info) {
        Self::advertise(
            output,
            connector.modes().iter().copied().map(OutputModeInfo::from),
        );
    }

    /// Tells `output` of each of `modes`, once.
    fn advertise(output: &Output, modes: impl IntoIterator<Item = OutputModeInfo>) {
        for mode in modes {
            output.add_mode(mode);
        }
    }

    /// Notes the monitor's preferred mode anew (its EDID arrived late).
    fn set_preferred_mode(&self) {
        let modes = Self::modes_of(&self.connector);
        Self::advertise_modes(&self.output, &self.connector);
        if let Some((index, _)) = plan::choose_mode(&modes, None) {
            self.output
                .set_preferred(OutputModeInfo::from(self.connector.modes()[index]));
        }
    }

    /// Returns the frame interval at the output's refresh rate.
    pub(super) fn frame_interval(&self) -> Duration {
        presentation::frame_interval(&self.output)
    }

    /// Turns the output on or off: off, its monitor sleeps and clients no
    /// longer see it.
    pub(super) fn set_enabled(&mut self, is_enabled: bool, display: &DisplayHandle) {
        match (is_enabled, self.global.take()) {
            (true, None) => {
                self.global = Some(self.output.create_global::<Compositor>(display));
                self.frames.reset();
                // Whether a frame was due already does not matter: one is wanted either way.
                let _ = self.frames.request();
            }
            (false, Some(global)) => {
                display.remove_global::<Compositor>(global);
                if let Err(error) = self.drm_output.with_compositor(DrmCompositor::clear) {
                    tracing::warn!(%error, "could not turn the monitor off");
                }
                self.frames.reset();
            }
            (true, Some(global)) => self.global = Some(global),
            (false, None) => {}
        }
    }

    /// Wakes the monitor, or puts it to sleep (`is_on` false); the output
    /// stays on for clients either way.
    pub(super) fn set_powered(&mut self, is_on: bool) {
        if self.is_powered == is_on {
            return;
        }
        self.is_powered = is_on;
        self.frames.reset();
        if is_on {
            // The whole frame is drawn anew, so the monitor wakes to it.
            self.drm_output
                .with_compositor(DrmCompositor::reset_buffers);
            // Whether a frame was due already does not matter: one is wanted either way.
            let _ = self.frames.request();
        } else if let Err(error) = self.drm_output.with_compositor(DrmCompositor::clear) {
            tracing::warn!(%error, "could not put the monitor to sleep");
        }
    }

    /// Sets the mode nearest `wanted` (the preferred one without it).
    ///
    /// # Errors
    ///
    /// Returns the mode the monitor stays in if it could not be changed.
    pub(super) fn set_mode(
        &mut self,
        wanted: Option<OutputMode>,
        renderer: &mut DrmRenderer<'_>,
    ) -> Result<(), OutputModeInfo> {
        let modes = Self::modes_of(&self.connector);
        let Some((index, fit)) = plan::choose_mode(&modes, wanted) else {
            return Ok(());
        };
        let name = self.output.name();
        match fit {
            ModeFit::Unavailable => tracing::warn!(
                output = name,
                wanted = ?wanted,
                "the monitor has no mode of that size; its preferred one is used"
            ),
            ModeFit::NearestRefresh => tracing::info!(
                output = name,
                wanted = ?wanted,
                "the monitor lacks that refresh rate; the nearest is used"
            ),
            ModeFit::Preferred | ModeFit::Exact => {}
        }
        let mode: Mode = self.connector.modes()[index];
        let output_mode = OutputModeInfo::from(mode);
        if self.applied_mode == output_mode {
            return Ok(());
        }
        match self
            .drm_output
            .use_mode::<_, OutputElement<DrmRenderer<'_>>>(
                mode,
                renderer,
                &DrmOutputRenderElements::default(),
            ) {
            Ok(()) => {
                self.applied_mode = output_mode;
                tracing::info!(output = name, mode = ?output_mode, "mode set");
                Ok(())
            }
            Err(error) => {
                tracing::warn!(?error, output = name, "could not set the mode");
                Err(self.applied_mode)
            }
        }
    }

    /// Turns variable refresh on or off as `vrr` says, with `top` the
    /// window on top on it.
    pub(super) fn set_vrr(&mut self, vrr: Vrr, top: TopWindow) {
        let handle = self.connector.handle();
        let support = self
            .drm_output
            .with_compositor(|compositor| compositor.vrr_supported(handle))
            .unwrap_or(VrrSupport::NotSupported);
        // Turning it on and off without a modeset is what following the
        // fullscreen window needs; with a modeset, only "always" does.
        let is_supported = match support {
            VrrSupport::Supported => true,
            VrrSupport::RequiresModeset => vrr == Vrr::On,
            VrrSupport::NotSupported => false,
        };
        let wanted = plan::wants_vrr(vrr, is_supported, top);
        let is_enabled = self
            .drm_output
            .with_compositor(|compositor| compositor.vrr_enabled());
        if wanted != is_enabled
            && let Err(error) = self
                .drm_output
                .with_compositor(|compositor| compositor.use_vrr(wanted))
        {
            tracing::warn!(
                ?error,
                output = self.output.name(),
                "could not change variable refresh"
            );
        }
    }

    /// Logs a frame that was queued after the monitor's next refresh would
    /// have shown it, saying where the time went; `started` is when its
    /// drawing began.
    fn note_lateness(&mut self, lateness: Lateness, started: Instant) {
        let interval = self.frame_interval();
        if !lateness.is_late(interval) {
            return;
        }
        let Some(skipped) = self.late_watch.log.note(Instant::now()) else {
            return;
        };
        tracing::warn!(
            output = self.output.name(),
            late_milliseconds = log_fields::milliseconds(lateness.total()),
            interval_milliseconds = log_fields::milliseconds(interval),
            before_asking_milliseconds = log_fields::milliseconds(lateness.before_asking),
            waiting_for_pictures_milliseconds = log_fields::milliseconds(lateness.waiting_for_pictures),
            drawing_and_queueing_milliseconds = log_fields::milliseconds(lateness.drawing_and_queueing),
            drawing_began_milliseconds_ago = log_fields::milliseconds(started.elapsed()),
            scanout = ?self.scanout,
            skipped,
            "a frame was sent to the monitor late: a refresh showed the earlier frame again"
        );
    }

    /// What a frame may put on planes. A game's buffers are rarely in the
    /// swapchain's format, and without `ALLOW_PRIMARY_PLANE_SCANOUT_ANY`
    /// Smithay refuses ("format doesn't match") to scan out a fullscreen
    /// one; with it, Smithay still tests each plane assignment with the
    /// kernel and draws the element instead if the hardware says no.
    const FRAME_FLAGS: FrameFlags =
        FrameFlags::DEFAULT.union(FrameFlags::ALLOW_PRIMARY_PLANE_SCANOUT_ANY);

    /// Draws `scene` and sends the frame to the monitor if it changed
    /// anything; returns what it says of the frame, with a ticket if it
    /// was sent.
    fn render(
        &mut self,
        renderer: &mut DrmRenderer<'_>,
        picture: Picture,
        (tickets, timing): (&mut PresentationTickets, FrameTiming),
    ) -> Result<DrawnOutput, RenderError> {
        let started = Instant::now();
        let due_since = self.late_watch.take_due();
        let elements = picture.realize(&mut Realizer::new(renderer, &mut self.textures));
        let gathered = started.elapsed();
        let result = self
            .drm_output
            .render_frame(
                renderer,
                &elements,
                scene::BACKGROUND_COLOR,
                Self::FRAME_FLAGS,
            )
            .map_err(|error| RenderError::Hardware(error.to_string()))?;
        let is_changed = !result.is_empty;
        let drawn = started.elapsed();
        let mut queued = Duration::ZERO;
        let scanout_before = self.scanout;
        if is_changed {
            self.scanout = Scanout::of(&result);
            self.facts.set_scanout(self.scanout);
        }
        let ticket = is_changed.then(|| tickets.issue());
        if let Some(ticket) = ticket {
            let before_queue = Instant::now();
            self.drm_output
                .queue_frame(ticket)
                .map_err(|error| RenderError::Hardware(error.to_string()))?;
            queued = before_queue.elapsed();
            self.queued_at = Some(Instant::now());
            self.facts.set_frame_on_its_way(true);
            if let Some(due_since) = due_since {
                self.note_lateness(Lateness::of(due_since, timing, Instant::now()), started);
            }
        }
        if started.elapsed() >= crate::event_source::hold::LIMIT
            && let Some(skipped) = self.late_watch.slow_frame_log.note(Instant::now())
        {
            tracing::warn!(
                output = self.output.name(),
                skipped,
                gathering_milliseconds = log_fields::milliseconds(gathered),
                drawing_milliseconds = log_fields::milliseconds(drawn.saturating_sub(gathered)),
                queueing_milliseconds = log_fields::milliseconds(queued),
                is_changed,
                elements = elements.len(),
                ?scanout_before,
                scanout_after = ?self.scanout,
                "a frame took long to compose and send to the monitor"
            );
        }
        tracing::trace!(
            output = self.output.name(),
            elements = elements.len(),
            ?gathered,
            ?drawn,
            total = ?started.elapsed(),
            is_changed,
            scanout = ?self.scanout,
            "frame composed"
        );
        self.frames.drawn(is_changed);
        Ok(DrawnOutput {
            key: self.key,
            states: result.states,
            ticket,
            shown: None,
            dmabuf_feedback: self.dmabuf_feedback.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_mode_a_monitor_offers_is_advertised_once() {
        let output = Output::new(
            "DP-2".to_owned(),
            PhysicalProperties {
                size: (0, 0).into(),
                subpixel: smithay::output::Subpixel::Unknown,
                make: String::new(),
                model: String::new(),
                serial_number: String::new(),
            },
        );
        let mode = |width, height, refresh| OutputModeInfo {
            size: (width, height).into(),
            refresh,
        };
        ConnectedOutput::advertise(
            &output,
            [
                mode(1920, 1080, 60_000),
                mode(1600, 900, 60_000),
                mode(1920, 1080, 60_000),
                mode(1920, 1080, 50_000),
            ],
        );
        assert_eq!(
            output.modes(),
            [
                mode(1920, 1080, 60_000),
                mode(1600, 900, 60_000),
                mode(1920, 1080, 50_000)
            ]
        );
    }
}
