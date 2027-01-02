//! One GPU's display side: its connectors, the outputs on them, and their
//! frames.
//!
//! A [`GpuDevice`] scans its connectors and makes an [`Output`] for each
//! output plugged in, with a `DrmOutput` that composes the scene's
//! elements onto the output's planes (a window on a plane of its own
//! skips the GPU entirely). Its decisions (which mode, which planes, when
//! the next frame) are the planner's ([`super::plan`]); this only carries
//! them out.

mod connected_output;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::gbm::GbmAllocator;
use smithay::backend::drm::exporter::gbm::GbmFramebufferExporter;
use smithay::backend::drm::output::{DrmOutput, DrmOutputManager, DrmOutputRenderElements};
use smithay::backend::drm::{
    DrmDeviceFd, DrmEventMetadata, DrmNode, DrmSurface, NodeType, };
use smithay::backend::renderer::ImportDma as _;
use smithay::reexports::wayland_protocols::wp::linux_dmabuf::zv1::server::{
    zwp_linux_dmabuf_feedback_v1::TrancheFlags,
};
use smithay::wayland::dmabuf::DmabufFeedbackBuilder;
use smithay::output::{Mode as OutputModeInfo, Output};
use smithay::reexports::drm::control::{Device as _, connector, crtc};
use smithay::reexports::wayland_server::DisplayHandle;
use smithay_drm_extras::display_info;
use smithay_drm_extras::drm_scanner::{DrmScanEvent, DrmScanResult, DrmScanner};

pub(super) use self::connected_output::ConnectedOutput;
use super::DrmRenderer;
use super::draw_start::{DrawStart, Shown};
use super::facts::DrmOutputFacts;
use super::gpu::DrmGpu;
use super::hdr::{self, HdrCapability};
use super::lateness::{FrameTiming, LateWatch};
use super::lease::Headset;
use super::plan::{self, FrameState, GpuQuirks, Rescan};
use super::scanout::Scanout;
use crate::Compositor;
use crate::backend::{OutputEvent, RenderError};
use crate::color::ImageDescription;
use crate::config::OwnedIdentity;
use crate::config::{HdrRequest, OutputSettings, WantedMode};
use crate::event_source::EventSource;
use crate::gamma::GammaRamps;
use crate::log_fields;
use crate::outputs::Outputs;
use crate::presentation::{self, FrameShown, PresentationTicket, PresentationTickets};
use crate::render::{DrawnOutput, OutputKey};
use crate::scene::SurfaceDmabufFeedback;
use crate::scene::{OutputElement, Picture, RenderCaches};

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
    /// Each connected output, by the CRTC driving it.
    pub(super) connected: HashMap<crtc::Handle, ConnectedOutput>,
    /// The headsets plugged in, left dark for programs to lease.
    pub(super) headsets: Vec<Headset>,
    /// Its vertical blank events, registered while it lives.
    pub(super) _events: EventSource<DrmGpu>,
}

/// Whether an output is in HDR, and how.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum HdrMode {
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
        // An output left in HDR would show the console, or the next
        // compositor, washed out.
        self.leave_hdr();
    }
}

/// What one pass drew on a device's outputs.
#[derive(Debug, Default)]
pub(super) struct DeviceFrames {
    /// The CRTCs of the outputs whose frame changed nothing.
    pub(super) unchanged: Vec<crtc::Handle>,
    /// What each output drawn says of its frame.
    pub(super) drawn: Vec<DrawnOutput>,
    /// Whether an output keeps what it says ([`ConnectedOutput::kept`]).
    pub(super) is_any_kept: bool,
}

/// What a GPU device needs from the rest of the backend to change its outputs.
///
/// That is where globals go, and a renderer for the device.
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
    /// What `outputs.toml` says, while the first outputs are being set up.
    ///
    /// Each is put in the mode a profile wants at once, not in its preferred
    /// one first, so an output is not made to change modes (seconds, on a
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

    /// Scans the connectors again, setting up each output plugged in
    /// since and dropping each unplugged; returns what changed.
    pub(super) fn scan(&mut self, context: &mut DeviceContext<'_, '_>) -> Vec<OutputEvent> {
        let (scanner, device) = self.prober();
        let found = scanner
            .lock()
            .expect("no holder of the lock panics")
            .scan_connectors(&device);
        self.apply_scan(found, context)
    }

    /// Returns what probing the connectors takes: the scanner, which
    /// remembers what the last probe found, and the device to probe. A probe
    /// reads each output's identity over its cable, and may run on any
    /// thread.
    pub(super) fn prober(&self) -> (Arc<Mutex<DrmScanner>>, DrmDeviceFd) {
        (
            Arc::clone(&self.scanner),
            self.manager.device().device_fd().clone(),
        )
    }

    /// Sets up each output plugged in and drops each unplugged, as `found`,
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
                        connected_output.vrr_support = None;
                        connected_output.set_preferred_mode();
                        events.push(OutputEvent::Changed(connected_output.output.clone()));
                    }
                }
                DrmScanEvent::Connected {
                    crtc: None,
                    connector,
                } => tracing::warn!(
                    connector = ConnectedOutput::connector_name(&connector),
                    "no CRTC is free to drive an output plugged in"
                ),
                DrmScanEvent::Disconnected { crtc: None, .. } => {}
            }
        }
        events
    }

    /// Returns the mode `settings` want each output `scan` finds plugged in
    /// to be in, for those that have one.
    fn planned_modes(
        &self,
        scan: &[DrmScanEvent],
        settings: &OutputSettings,
    ) -> Vec<(String, WantedMode)> {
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

    /// Returns what identifies the output on `connector`: its name, and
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

    /// Sets up the output on `connector`, driven by `crtc`, in the mode nearest
    /// `wanted` (its preferred one without it).
    ///
    /// None if it is not a desktop output or cannot be driven.
    fn connect(
        &mut self,
        connector: connector::Info,
        crtc: crtc::Handle,
        wanted: Option<WantedMode>,
        context: &mut DeviceContext<'_, '_>,
    ) -> Option<Output> {
        let name = ConnectedOutput::connector_name(&connector);
        if self.is_non_desktop(connector.handle()) {
            self.add_headset(&connector, crtc, name);
            return None;
        }
        let modes = ConnectedOutput::modes_of(&connector);
        let Some((index, _)) = plan::choose_mode(&modes, wanted) else {
            tracing::warn!(connector = name, "the output offers no mode");
            return None;
        };
        let mode = connector.modes()[index];
        let display = display_info::for_connector(self.manager.device(), connector.handle());
        let hdr_capability = display.as_ref().and_then(HdrCapability::of_edid);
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
        // Every mode the output offers, so a program that arranges outputs
        // (wdisplays, wlr-randr) can offer them all.
        ConnectedOutput::advertise_modes(&output, &connector);
        // The output's own preferred mode, not the one wanted now: the
        // layout falls back on it when no mode is asked for.
        output.set_preferred(ConnectedOutput::preferred_mode_of(&connector).unwrap_or(output_mode));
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
                tracing::warn!(?error, connector = name, "could not drive the output");
                return None;
            }
        };
        let dmabuf_feedback = drm_output
            .with_compositor(|compositor| Self::dmabuf_feedback(context, compositor.surface()))
            .map(|feedback| {
                let others = self.connected.values();
                feedback.shared_with(others.filter_map(|other| other.dmabuf_feedback.as_ref()))
            });
        let key = context.take_key();
        let gamma_size = Self::read_gamma_size(&self.manager, crtc);
        let facts = Arc::new(DrmOutputFacts::new(key, gamma_size));
        output
            .user_data()
            .insert_if_missing_threadsafe(|| Arc::clone(&facts));
        let global = output.create_global::<Compositor>(context.display);
        tracing::info!(connector = name, mode = ?output_mode, "output set up");
        self.connected.insert(
            crtc,
            ConnectedOutput {
                key,
                late_watch: LateWatch::default(),
                facts,
                applied_mode: output_mode,
                draw_start: DrawStart::new(ConnectedOutput::refresh_of(&mode)),
                finishing: None,
                gpu_wait: None,
                output: output.clone(),
                connector,
                drm_output,
                quirks: self.quirks,
                global: Some(global),
                frames: FrameState::Due,
                throttle: None,
                kept: None,
                queued_at: None,
                is_powered: true,
                gamma_size,
                gamma: None,
                wants: None,
                vrr_support: None,
                hdr_capability,
                hdr: HdrMode::Sdr,
                hdr_refused: None,
                dmabuf_feedback,
                textures: RenderCaches::default(),
                scanout: Scanout::default(),
            },
        );
        Some(output)
    }

    /// Returns whether the DRM node `display` (a device number) is a node of
    /// the GPU `node` is one of.
    ///
    /// Its primary, control and render nodes are the one GPU.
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
    /// long as the output lasts: a client that sees its feedback change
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
        tracing::debug!(is_scanout_offered, "dmabuf feedback for an output");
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
                tracing::warn!(%error, "no dmabuf feedback for the output");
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
            "not a desktop output (a headset); left for leasing"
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

    /// Returns whether the connector `handle` says its output is not for the
    /// desktop.
    ///
    /// A VR headset is one, leased to the program that drives it.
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

    /// Puts the outputs that are meant to be dark out again.
    ///
    /// After another program had the GPU they may be lit, as the console left
    /// them.
    pub(super) fn keep_dark_screens(&mut self) {
        for connected_output in self.connected.values_mut() {
            if !connected_output.is_drawn()
                && let Err(error) = connected_output.turn_off()
            {
                tracing::warn!(
                    %error,
                    output = connected_output.output.name(),
                    "could not keep the output off"
                );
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

    /// Has each output of this device show its frames as was asked of it.
    ///
    /// Returns those that went into HDR or out of it.
    pub(super) fn follow_display_wants(&mut self) -> Vec<OutputKey> {
        let mut asked = Vec::with_capacity(self.connected.len());
        for connected_output in self.connected.values_mut() {
            if let Some(wants) = connected_output.wants {
                connected_output.set_vrr(wants.vrr, wants.top);
                asked.push((connected_output.key, wants.hdr));
            }
        }
        asked.retain(|&(key, request)| self.set_hdr(key, request));
        asked.into_iter().map(|(key, _)| key).collect()
    }

    /// Puts the output `key`, if it is this device's, into HDR as `request` says.
    ///
    /// With none, or when it cannot, it is taken out of HDR. Returns whether
    /// that changed what it shows.
    fn set_hdr(&mut self, key: OutputKey, request: Option<HdrRequest>) -> bool {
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

    /// Takes every output of this device out of HDR, as vaht leaves.
    pub(super) fn leave_hdr(&mut self) {
        let device = self.manager.device();
        for connected_output in self.connected.values_mut() {
            if std::mem::replace(&mut connected_output.hdr, HdrMode::Sdr) != HdrMode::Sdr
                && let Err(error) = hdr::signal(device, connected_output.connector.handle(), None)
            {
                tracing::warn!(
                    error = &error as &dyn std::error::Error,
                    output = connected_output.output.name(),
                    "could not take the output out of HDR"
                );
            }
        }
    }

    /// Gets ready to be let go of for good.
    ///
    /// An output in HDR is taken out of it, and where the driver refuses the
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
            tracing::debug!(
                node = %self.node,
                "not putting the display state back: the driver refuses it"
            );
            self.blank_outputs();
            self.manager.pause();
        }
    }

    /// Turns off every output that is on, one at a time, logging how long
    /// each took.
    ///
    /// Where the driver refuses the display state back, the kernel restores
    /// the console as the last holder of the device closes it, and there that
    /// has waited on flips the driver never finished (`upstream.md`, issue 4).
    /// Outputs already off leave it nothing to wait on.
    fn blank_outputs(&mut self) {
        let outputs_on = self
            .connected
            .values_mut()
            .filter(|connected_output| connected_output.is_powered);
        for connected_output in outputs_on {
            let started = Instant::now();
            connected_output.set_powered(false);
            tracing::info!(
                output = connected_output.output.name(),
                took_milliseconds = log_fields::milliseconds(started.elapsed()),
                "turned the output off before letting go of the GPU"
            );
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
            tracing::warn!(%error, "could not change the output's colors");
        }
    }

    /// Draws `scene` on each of this device's outputs that is due and on.
    ///
    /// Returns those outputs, and the CRTCs of those that changed nothing,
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
            if connected_output.frames.has_looked_again() {
                connected_output.kept = Some(drawn);
                frames.is_any_kept = true;
                continue;
            }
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
            .is_some_and(|connected_output| connected_output.frames.wait_over())
    }

    /// Notes that `crtc`'s frame was shown, as its page flip's `metadata` says.
    ///
    /// Returns when and how, if it was a frame that clients wait on, and
    /// whether another frame is due.
    pub(super) fn frame_shown(
        &mut self,
        crtc: crtc::Handle,
        metadata: Option<&DrmEventMetadata>,
    ) -> (Option<FrameShown>, bool) {
        let Some(connected_output) = self.connected.get_mut(&crtc) else {
            return (None, false);
        };
        let shown_at = presentation::shown_at(metadata, presentation::now());
        let shown = match connected_output.drm_output.frame_submitted() {
            Ok(Some(ticket)) => {
                let is_variable = connected_output
                    .drm_output
                    .with_compositor(|compositor| compositor.vrr_enabled());
                Some(FrameShown {
                    ticket,
                    time: shown_at,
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
        tracing::trace!(
            target: super::draw_start::TRACE_TARGET,
            output = connected_output.output.name(),
            sequence = metadata.map(|metadata| metadata.sequence),
            took = ?connected_output.draw_start.cost(),
            waited = connected_output.draw_start.has_waited(),
            longest = ?connected_output.draw_start.longest(),
            "frame ready and shown"
        );
        if let Shown::MissedByWaiting(took) = connected_output.draw_start.shown(shown_at) {
            tracing::warn!(
                output = connected_output.output.name(),
                took_milliseconds = log_fields::milliseconds(took),
                longest_milliseconds =
                    log_fields::milliseconds(connected_output.draw_start.longest()),
                "a frame begun late to show what is newest missed its refresh; \
                 frames are drawn at once until enough prove quick"
            );
        }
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

#[cfg(test)]
mod tests {
    use smithay::output::PhysicalProperties;

    use super::*;

    #[test]
    fn every_mode_an_output_offers_is_advertised_once() {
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
