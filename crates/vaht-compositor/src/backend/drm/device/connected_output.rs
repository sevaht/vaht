//! One output connected to a GPU device: its frames and how they reach it.

use std::sync::Arc;
use std::time::{Duration, Instant};

use smithay::backend::drm::compositor::{DrmCompositor, FrameFlags, PrimaryPlaneElement};
use smithay::backend::drm::output::DrmOutputRenderElements;
use smithay::backend::drm::{DrmError, VrrSupport};
use smithay::backend::renderer::multigpu::MultiTexture;
use smithay::backend::renderer::sync::SyncPoint;
use smithay::output::{Mode as OutputModeInfo, Output, PhysicalProperties};
use smithay::reexports::drm::control::{Mode, ModeTypeFlags, connector};
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::reexports::wayland_server::backend::GlobalId;

use super::DrmRenderer;
use crate::Compositor;
use crate::backend::RenderError;
use crate::backend::drm::draw_start::{DrawStart, RefreshTiming};
use crate::backend::drm::facts::DrmOutputFacts;
use crate::backend::drm::gpu::DrmGpu;
use crate::backend::drm::hdr::HdrCapability;
use crate::backend::drm::lateness::{FrameTiming, LateWatch, Lateness, ShownBefore};
use crate::backend::drm::plan::{
    self, ConnectorMode, DisplayWants, FrameState, GpuQuirks, ModeFit, TopWindow,
};
use crate::backend::drm::scanout::Scanout;
use crate::config::{Vrr, WantedMode};
use crate::event_source::{GpuWait, Timer};
use crate::gamma::GammaRamps;
use crate::log_fields;
use crate::presentation::{self, PresentationTickets};
use crate::render::{DrawnOutput, OutputKey};
use crate::scene::SurfaceDmabufFeedback;
use crate::scene::{self, OutputElement, Picture, Realizer, RenderCaches};

use super::{GpuOutput, HdrMode};

/// One connected output.
pub(in crate::backend::drm) struct ConnectedOutput {
    /// What the control thread knows the output by.
    pub(in crate::backend::drm) key: OutputKey,
    /// Notices frames sent to the output late.
    pub(in crate::backend::drm) late_watch: LateWatch,
    /// What the control thread may read of it.
    pub(in crate::backend::drm) facts: Arc<DrmOutputFacts>,
    /// The mode the connector is in.
    ///
    /// The output's state may be ahead of it while a change is on its way.
    pub(in crate::backend::drm) applied_mode: OutputModeInfo,
    /// Decides when its frames begin.
    pub(in crate::backend::drm) draw_start: DrawStart,
    /// What the GPU still works on of the frame just sent.
    pub(in crate::backend::drm) finishing: Option<SyncPoint>,
    /// Tells when the GPU is done with it.
    pub(in crate::backend::drm) gpu_wait: Option<GpuWait<DrmGpu>>,
    /// The output clients see.
    pub(in crate::backend::drm) output: Output,
    /// The connector it is on.
    pub(in crate::backend::drm) connector: connector::Info,
    /// Composes its frames.
    pub(in crate::backend::drm) drm_output: GpuOutput,
    /// What its GPU's driver needs done differently.
    pub(in crate::backend::drm) quirks: GpuQuirks,
    /// Its global while it is on.
    pub(in crate::backend::drm) global: Option<GlobalId>,
    /// Where its frames are.
    pub(in crate::backend::drm) frames: FrameState,
    /// The wait after a frame that changed nothing.
    pub(in crate::backend::drm) throttle: Option<Timer<DrmGpu>>,
    /// What to say of a later look that found nothing, once that wait is
    /// over.
    ///
    /// Programs told at once would draw twice in each refresh.
    pub(in crate::backend::drm) kept: Option<DrawnOutput>,
    /// When the frame on its way went to the output.
    ///
    /// It serves the trace of how long the output took to show it.
    pub(in crate::backend::drm) queued_at: Option<Instant>,
    /// Whether it is awake (`zwlr_output_power_v1`).
    pub(in crate::backend::drm) is_powered: bool,
    /// How many values each of its gamma ramps has, if it has any.
    ///
    /// A fact of the CRTC, read once so asking never reaches the kernel.
    pub(in crate::backend::drm) gamma_size: Option<u32>,
    /// The colors a night-light tool set, if one did.
    pub(in crate::backend::drm) gamma: Option<GammaRamps>,
    /// How it is to show its frames, once that was asked.
    pub(in crate::backend::drm) wants: Option<DisplayWants>,
    /// Whether its refresh rate can follow what is shown, once the kernel was
    /// asked.
    ///
    /// Asked anew when the connector changes, as an output's own menu may turn
    /// it off.
    pub(in crate::backend::drm) vrr_support: Option<VrrSupport>,
    /// What it can show in HDR, if it can.
    pub(in crate::backend::drm) hdr_capability: Option<HdrCapability>,
    /// Whether it is in HDR, and how.
    pub(in crate::backend::drm) hdr: HdrMode,
    /// What the kernel last refused, so the refusal is logged once.
    pub(in crate::backend::drm) hdr_refused: Option<HdrMode>,
    /// What clients on it are told of buffers, as their surfaces are
    /// scanned out or composited.
    pub(in crate::backend::drm) dmabuf_feedback: Option<Arc<SurfaceDmabufFeedback>>,
    /// The textures of the surfaces it shows.
    pub(in crate::backend::drm) textures: RenderCaches<MultiTexture>,
    /// How the last frame that changed anything reached the output.
    pub(in crate::backend::drm) scanout: Scanout,
}

impl ConnectedOutput {
    /// Notes at `now` that a frame is due, if one is and it was not known, and
    /// decides when it begins.
    pub(in crate::backend::drm) fn note_due(&mut self, now: Instant) {
        if !self.is_drawn() || !self.frames.is_due() {
            return;
        }
        self.late_watch.note_due(now);
        if self.draw_start.planned().is_some() {
            return;
        }
        // An output whose refresh follows its frames shows each at once.
        let is_variable = self
            .drm_output
            .with_compositor(|compositor| compositor.vrr_enabled());
        let top = self.wants.map_or(TopWindow::Other, |wants| wants.top);
        let now = presentation::now();
        self.draw_start.follow_top(now, top);
        self.draw_start.plan(now, is_variable);
    }

    /// Returns when the frame that is due begins; none if none is due.
    pub(in crate::backend::drm) fn begins(&self) -> Option<Duration> {
        (self.is_drawn() && self.frames.is_due())
            .then(|| self.draw_start.planned().unwrap_or_default())
    }

    /// Tries the frame that is due again a refresh from now: it could not be
    /// drawn.
    pub(in crate::backend::drm) fn begin_later(&mut self) {
        if self.frames.is_due() {
            self.draw_start.postpone(presentation::now());
        }
    }

    /// Forgets the frame that is due or on its way.
    pub(in crate::backend::drm) fn reset_frames(&mut self) {
        self.frames.reset();
        self.draw_start.forget();
        self.kept = None;
    }

    /// Returns how an output in `mode` refreshes.
    pub(in crate::backend::drm) fn refresh_of(mode: &Mode) -> RefreshTiming {
        let millihertz = u64::try_from(OutputModeInfo::from(*mode).refresh).unwrap_or_default();
        let interval = presentation::interval_at(millihertz);
        let (_, _, lines) = mode.vsync();
        let blank = lines.saturating_sub(mode.size().1);
        RefreshTiming {
            interval,
            blanking: interval * u32::from(blank) / u32::from(lines).max(1),
        }
    }

    /// Returns whether frames are drawn for it: clients see it, and it is
    /// awake.
    pub(in crate::backend::drm) const fn is_drawn(&self) -> bool {
        self.global.is_some() && self.is_powered
    }

    /// Returns the name clients and `outputs.toml` know the connector by,
    /// such as `HDMI-A-1`.
    pub(in crate::backend::drm) fn connector_name(connector: &connector::Info) -> String {
        format!(
            "{}-{}",
            connector.interface().as_str(),
            connector.interface_id()
        )
    }

    /// Makes the output on `connector`, which `identity`
    /// (make, model, serial) says what it is.
    pub(in crate::backend::drm) fn new_output(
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
    pub(in crate::backend::drm) fn modes_of(connector: &connector::Info) -> Vec<ConnectorMode> {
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

    /// Tells `output` of every mode `connector` offers.
    ///
    /// Each is one clients may ask for; the preferred and current ones are not
    /// the only ones.
    pub(in crate::backend::drm) fn advertise_modes(output: &Output, connector: &connector::Info) {
        Self::advertise(
            output,
            connector.modes().iter().copied().map(OutputModeInfo::from),
        );
    }

    /// Tells `output` of each of `modes`, once.
    pub(in crate::backend::drm) fn advertise(
        output: &Output,
        modes: impl IntoIterator<Item = OutputModeInfo>,
    ) {
        for mode in modes {
            output.add_mode(mode);
        }
    }

    /// Returns the mode the output itself prefers, whatever mode is wanted.
    ///
    /// The output advertises it as its preferred mode, and the render thread
    /// chooses it when no mode is asked for, so the layout is made with the
    /// size the output will really be in.
    pub(in crate::backend::drm) fn preferred_mode_of(
        connector: &connector::Info,
    ) -> Option<OutputModeInfo> {
        let (index, _) = plan::choose_mode(&Self::modes_of(connector), None)?;
        Some(OutputModeInfo::from(connector.modes()[index]))
    }

    /// Notes the output's preferred mode anew (its EDID arrived late).
    pub(in crate::backend::drm) fn set_preferred_mode(&self) {
        Self::advertise_modes(&self.output, &self.connector);
        if let Some(preferred) = Self::preferred_mode_of(&self.connector) {
            self.output.set_preferred(preferred);
        }
    }

    /// Returns the frame interval at the output's refresh rate.
    pub(in crate::backend::drm) fn frame_interval(&self) -> Duration {
        presentation::frame_interval(&self.output)
    }

    /// Turns the output on or off: off, it sleeps and clients no
    /// longer see it.
    pub(in crate::backend::drm) fn set_enabled(
        &mut self,
        is_enabled: bool,
        display: &DisplayHandle,
    ) {
        match (is_enabled, self.global.take()) {
            (true, None) => {
                self.global = Some(self.output.create_global::<Compositor>(display));
                self.reset_frames();
                // Whether a frame was due already does not matter: one is wanted either way.
                let _ = self.frames.request();
            }
            (false, Some(global)) => {
                display.remove_global::<Compositor>(global);
                if let Err(error) = self.turn_off() {
                    tracing::warn!(%error, "could not turn the output off");
                }
                self.reset_frames();
            }
            (true, Some(global)) => self.global = Some(global),
            (false, None) => {}
        }
    }

    /// Wakes the output, or puts it to sleep (`is_on` false); the output
    /// stays on for clients either way.
    pub(in crate::backend::drm) fn set_powered(&mut self, is_on: bool) {
        if self.is_powered == is_on {
            return;
        }
        self.is_powered = is_on;
        self.reset_frames();
        if is_on {
            // The whole frame is drawn anew, so the output wakes to it.
            self.drm_output
                .with_compositor(DrmCompositor::reset_buffers);
            // Whether a frame was due already does not matter: one is wanted either way.
            let _ = self.frames.request();
        } else if let Err(error) = self.turn_off() {
            tracing::warn!(%error, "could not put the output to sleep");
        }
    }

    /// Turns the output off in the hardware, until its next frame.
    ///
    /// # Errors
    ///
    /// Returns why the output is still on: the kernel refused, or the session
    /// is paused.
    pub(in crate::backend::drm) fn turn_off(&self) -> Result<(), DrmError> {
        self.drm_output.with_compositor(|compositor| {
            if self.quirks.clears_plane_before_turning_off
                && let Err(error) = compositor.surface().clear_plane(compositor.plane())
            {
                tracing::warn!(
                    error = &error as &dyn std::error::Error,
                    output = self.output.name(),
                    "could not take the output's picture away; turning it off may stall"
                );
            }
            compositor.clear()
        })
    }

    /// Sets the mode nearest `wanted` (the preferred one without it).
    ///
    /// # Errors
    ///
    /// Returns the mode the output stays in if it could not be changed.
    pub(in crate::backend::drm) fn set_mode(
        &mut self,
        wanted: Option<WantedMode>,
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
                "the output has no mode of that size; its preferred one is used"
            ),
            ModeFit::NearestRefresh => tracing::info!(
                output = name,
                wanted = ?wanted,
                "the output lacks that refresh rate; the nearest is used"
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
                self.draw_start = DrawStart::new(Self::refresh_of(&mode));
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
    pub(in crate::backend::drm) fn set_vrr(&mut self, vrr: Vrr, top: TopWindow) {
        if self.vrr_support.is_none() {
            let handle = self.connector.handle();
            self.vrr_support = self
                .drm_output
                .with_compositor(|compositor| compositor.vrr_supported(handle))
                .ok();
        }
        let support = self.vrr_support.unwrap_or(VrrSupport::NotSupported);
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

    /// Logs a frame that was queued after the output's next refresh would have
    /// shown it, saying where the time went.
    ///
    /// `started` is when its drawing began.
    pub(in crate::backend::drm) fn note_lateness(&mut self, lateness: Lateness, started: Instant) {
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
            waiting_for_pictures_milliseconds =
                log_fields::milliseconds(lateness.waiting_for_pictures),
            drawing_and_queueing_milliseconds =
                log_fields::milliseconds(lateness.drawing_and_queueing),
            drawing_began_milliseconds_ago = log_fields::milliseconds(started.elapsed()),
            scanout = ?self.scanout,
            skipped,
            "a frame was sent to the output late: a refresh showed the earlier frame again"
        );
    }

    /// What a frame may put on planes. A game's buffers are rarely in the
    /// swapchain's format, and without `ALLOW_PRIMARY_PLANE_SCANOUT_ANY`
    /// Smithay refuses ("format doesn't match") to scan out a fullscreen
    /// one; with it, Smithay still tests each plane assignment with the
    /// kernel and draws the element instead if the hardware says no.
    const FRAME_FLAGS: FrameFlags =
        FrameFlags::DEFAULT.union(FrameFlags::ALLOW_PRIMARY_PLANE_SCANOUT_ANY);

    /// Draws `scene` and sends the frame to the output if it changed anything.
    ///
    /// Returns what it says of the frame, with a ticket if it was sent.
    pub(in crate::backend::drm) fn render(
        &mut self,
        renderer: &mut DrmRenderer<'_>,
        picture: Picture,
        (tickets, timing): (&mut PresentationTickets, FrameTiming),
    ) -> Result<DrawnOutput, RenderError> {
        let started = Instant::now();
        let due_since = self.late_watch.take_due();
        self.draw_start.begin();
        let clipped = picture.clipped_surfaces();
        let elements = picture.realize(&mut Realizer::new(renderer, &mut self.textures));
        let gathered = started.elapsed();
        let mut result = self
            .drm_output
            .render_frame(
                renderer,
                &elements,
                scene::BACKGROUND_COLOR,
                Self::FRAME_FLAGS,
            )
            .map_err(|error| RenderError::Hardware(error.to_string()))?;
        clipped.add_to(&mut result.states);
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
            self.draw_start.ready(presentation::now());
            self.finishing = match &result.primary_element {
                PrimaryPlaneElement::Swapchain(element) if self.draw_start.is_watching() => {
                    Some(element.sync.clone())
                }
                PrimaryPlaneElement::Swapchain(_) | PrimaryPlaneElement::Element(_) => None,
            };
            self.facts.set_frame_on_its_way(true);
            let shown_before = self.late_watch.note_sent();
            if let Some(due_since) = due_since {
                let lateness = Lateness::of(due_since, timing, Instant::now());
                match shown_before {
                    ShownBefore::Nothing => tracing::info!(
                        output = self.output.name(),
                        waited_milliseconds = log_fields::milliseconds(lateness.total()),
                        "the output's first frame is on its way"
                    ),
                    ShownBefore::Frame => self.note_lateness(lateness, started),
                }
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
                "a frame took long to compose and send to the output"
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
        if is_changed {
            // The page flip says when the next may be drawn, not the wait.
            self.throttle = None;
            // This frame tells the same programs.
            self.kept = None;
        }
        Ok(DrawnOutput {
            key: self.key,
            states: result.states,
            ticket,
            shown: None,
            dmabuf_feedback: self.dmabuf_feedback.clone(),
        })
    }
}
