//! Drawing the headless outputs: the software renderer, on the render
//! thread, into an image for each output.

use std::collections::HashMap;
use std::time::Duration;

use calloop::LoopHandle;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::pixman::{PixmanRenderer, PixmanTexture};
use smithay::backend::renderer::{Bind as _, Renderer as _};
use smithay::reexports::pixman::{FormatCode, Image};
use smithay::utils::{Physical, Size};

use super::thread::RenderWork;
use super::{
    CaptureRequest, ChangedOutputs, DrawnOutput, FlowAction, FrameDone, FrameFlow, FrameId,
    FrameInput, OutputKey, OutputView, RenderEvent, RenderRequest,
};
use crate::backend::{BackendError, RenderError};
use crate::capture::{self, CaptureError};
use crate::debug_hooks::DebugHooks;
use crate::event_source::Timer;
use crate::mailbox::Mailbox;
use crate::presentation::{self, FrameCounter, PresentationTickets};
use crate::resources::ResourceLedger;
use crate::scene::{self, Realizer, RenderCaches};

/// The software renderer and the images it draws the headless outputs into.
pub(crate) struct HeadlessRenderer {
    /// The software renderer.
    renderer: PixmanRenderer,
    /// The textures of the surfaces captures draw.
    capture_caches: RenderCaches<PixmanTexture>,
    /// The outputs, by key.
    outputs: HashMap<OutputKey, Output>,
    /// The order outputs were added in, which frames are asked for in.
    order: Vec<OutputKey>,
    /// Tells the frames drawn apart.
    tickets: PresentationTickets,
    /// When a frame is asked for.
    flow: FrameFlow,
    /// The outputs to draw in the next frame asked for.
    changed: ChangedOutputs,
    /// The wait before a frame is asked for.
    timer: Option<Timer<Self>>,
    /// Where timers are registered.
    handle: LoopHandle<'static, Self>,
    /// Counts the timers.
    ledger: ResourceLedger,
    /// How the control thread is told things.
    mailbox: Mailbox,
    /// How long the next frame is to stall, when asked.
    stall: Option<Duration>,
}

/// One output, as the render thread has it.
struct Output {
    /// The image its frames are drawn into.
    target: Image<'static, 'static>,
    /// Knows what changed since its earlier frames, to redraw only that,
    /// and how it was laid out.
    tracker: Option<(OutputDamageTracker, OutputView)>,
    /// The textures of the surfaces it shows.
    caches: RenderCaches<PixmanTexture>,
    /// The frames it has shown, which number their presentations.
    shown: FrameCounter,
    /// How often it refreshes, in millihertz.
    refresh: i32,
    /// Whether it is on.
    is_enabled: bool,
    /// Whether its output is awake.
    is_powered: bool,
}

impl HeadlessRenderer {
    /// The time between frames: a 60 Hz display's.
    const FRAME_INTERVAL: Duration = Duration::from_micros(16_667);

    /// Creates the renderer.
    ///
    /// # Errors
    ///
    /// Returns an error if the software renderer cannot be created.
    pub(crate) fn new(
        handle: &LoopHandle<'static, Self>,
        ledger: &ResourceLedger,
        mailbox: Mailbox,
    ) -> Result<Self, BackendError> {
        Ok(Self {
            renderer: PixmanRenderer::new().map_err(BackendError::SoftwareRenderer)?,
            capture_caches: RenderCaches::default(),
            outputs: HashMap::new(),
            order: Vec::new(),
            tickets: PresentationTickets::default(),
            flow: FrameFlow::default(),
            changed: ChangedOutputs::default(),
            timer: None,
            handle: handle.clone(),
            ledger: ledger.clone(),
            mailbox,
            stall: None,
        })
    }

    /// Tells the control thread `event`.
    fn tell(&self, event: RenderEvent) {
        self.mailbox.post(event.describe(), move |compositor| {
            compositor.follow_render_event(event);
        });
    }

    /// Does what `action` says.
    fn act(&mut self, action: FlowAction) {
        match action {
            FlowAction::Nothing => {}
            FlowAction::ArmTimer => {
                match Timer::once(
                    &self.handle,
                    &self.ledger,
                    Self::FRAME_INTERVAL,
                    Self::timer_fired,
                ) {
                    Ok(timer) => self.timer = Some(timer),
                    Err(error) => tracing::warn!(
                        error = &error as &dyn std::error::Error,
                        "could not arrange a frame"
                    ),
                }
            }
            FlowAction::AskForSnapshot(frame) => {
                let changed = std::mem::take(&mut self.changed);
                let outputs = self
                    .order
                    .iter()
                    .copied()
                    .filter(|key| changed.contains(*key))
                    .filter(|key| {
                        self.outputs
                            .get(key)
                            .is_some_and(|output| output.is_enabled && output.is_powered)
                    })
                    .collect();
                self.tell(RenderEvent::SnapshotWanted { frame, outputs });
            }
        }
    }

    /// The wait for a frame is over.
    fn timer_fired(&mut self) {
        let action = self.flow.timer_fired();
        self.act(action);
    }

    /// Draws the pictures asked for as frame `frame`.
    fn draw_frame(&mut self, frame: FrameId, inputs: Vec<FrameInput>) {
        if !self.flow.pictures_arrived(frame) {
            return;
        }
        let mut drawn = Vec::with_capacity(inputs.len());
        let mut failure = None;
        for input in inputs {
            match self.draw_output(input) {
                Ok(Some(output)) => drawn.push(output),
                Ok(None) => {}
                Err(error) => {
                    failure.get_or_insert_with(|| {
                        std::iter::successors(Some(&error as &dyn std::error::Error), |cause| {
                            cause.source()
                        })
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(": ")
                    });
                }
            }
        }
        self.tell(RenderEvent::FrameDrawn(Box::new(FrameDone {
            outputs: drawn,
            failure,
        })));
        let action = self.flow.frame_finished();
        self.act(action);
    }

    /// Draws one output's picture into its image; none for an output that
    /// is gone.
    ///
    /// # Errors
    ///
    /// Returns an error if the frame could not be drawn.
    fn draw_output(&mut self, input: FrameInput) -> Result<Option<DrawnOutput>, RenderError> {
        let Some(output) = self.outputs.get_mut(&input.key) else {
            return Ok(None);
        };
        let renderer = &mut self.renderer;
        let mut framebuffer = renderer
            .bind(&mut output.target)
            .map_err(RenderError::BindSoftware)?;
        let clipped = input.picture.clipped_surfaces();
        let elements = input
            .picture
            .realize(&mut Realizer::new(renderer, &mut output.caches));
        if let Some(stall) = self.stall.take() {
            DebugHooks::stall_for(stall);
        }
        let view = input.view;
        let tracker = match &mut output.tracker {
            Some((tracker, laid_out)) if *laid_out == view => tracker,
            slot => {
                let fresh = OutputDamageTracker::new(view.size, view.scale, view.transform);
                &mut slot.insert((fresh, view)).0
            }
        };
        let mut drawn = tracker
            .render_output(
                renderer,
                &mut framebuffer,
                0,
                &elements,
                scene::BACKGROUND_COLOR,
            )
            .map_err(RenderError::DrawSoftware)?;
        clipped.add_to(&mut drawn.states);
        // The image is the screen: the frame shows as soon as it is drawn.
        let ticket = self.tickets.issue();
        let interval = presentation::interval_at(u64::try_from(output.refresh).unwrap_or(60_000));
        let shown = output.shown.shown_now(interval, ticket);
        Ok(Some(DrawnOutput {
            key: input.key,
            states: drawn.states,
            ticket: Some(ticket),
            shown: Some(shown),
            dmabuf_feedback: None,
        }))
    }

    /// Draws a capture and tells the control thread its image.
    fn capture(&mut self, request: CaptureRequest) {
        let CaptureRequest {
            ticket,
            picture,
            shape,
        } = request;
        let result = capture::begin_capture::<_, Image<'static, 'static>>(
            (&mut self.renderer, &mut self.capture_caches),
            picture,
            shape,
        )
        .and_then(|pending| capture::finish_capture(&mut self.renderer, pending));
        self.tell(RenderEvent::CaptureDone { ticket, result });
    }

    /// Returns an image of `size` to draw into.
    fn image(size: Size<i32, Physical>) -> Result<Image<'static, 'static>, CaptureError> {
        let dimension = |value: i32| usize::try_from(value).unwrap_or_default();
        Image::new(
            FormatCode::A8R8G8B8,
            dimension(size.w),
            dimension(size.h),
            false,
        )
        .map_err(|error| CaptureError::Draw(Box::new(error)))
    }

    /// Makes the output `key` exist, or have another size.
    fn put_output(&mut self, key: OutputKey, size: Size<i32, Physical>, refresh: i32) {
        let target = match Self::image(size) {
            Ok(target) => target,
            Err(error) => {
                tracing::warn!(
                    error = &error as &dyn std::error::Error,
                    "the output keeps its image"
                );
                return;
            }
        };
        if let Some(output) = self.outputs.get_mut(&key) {
            output.target = target;
            output.refresh = refresh;
            output.tracker = None;
            return;
        }
        self.order.push(key);
        self.outputs.insert(
            key,
            Output {
                target,
                tracker: None,
                caches: RenderCaches::default(),
                shown: FrameCounter::default(),
                refresh,
                is_enabled: true,
                is_powered: true,
            },
        );
    }
}

impl RenderWork for HeadlessRenderer {
    fn handle(&mut self, request: RenderRequest) -> bool {
        match request {
            RenderRequest::SceneChanged(outputs) => {
                self.changed.add(&outputs);
                let action = self.flow.scene_changed(&outputs);
                self.act(action);
            }
            RenderRequest::Frame { frame, outputs } => self.draw_frame(frame, outputs),
            RenderRequest::AddOutput { key, size, refresh }
            | RenderRequest::Resize { key, size, refresh } => self.put_output(key, size, refresh),
            RenderRequest::RemoveOutput(key) => {
                self.outputs.remove(&key);
                self.order.retain(|kept| *kept != key);
            }
            RenderRequest::SetEnabled { key, is_enabled } => {
                if let Some(output) = self.outputs.get_mut(&key) {
                    output.is_enabled = is_enabled;
                }
            }
            RenderRequest::SetPower { key, is_on } => {
                if let Some(output) = self.outputs.get_mut(&key) {
                    output.is_powered = is_on;
                }
            }
            RenderRequest::ReleaseUnusedTextures => {
                self.capture_caches.drop_dead();
                for output in self.outputs.values_mut() {
                    output.caches.drop_dead();
                }
                if let Err(error) = self.renderer.cleanup_texture_cache() {
                    tracing::warn!(
                        error = &error as &dyn std::error::Error,
                        "could not free unused textures"
                    );
                }
            }
            RenderRequest::Capture(request) => self.capture(*request),
            RenderRequest::Stall(duration) => self.stall = Some(duration),
            RenderRequest::AddGpu { .. }
            | RenderRequest::RescanGpu(_)
            | RenderRequest::Rescanned { .. }
            | RenderRequest::RemoveGpu(_)
            | RenderRequest::Settle(_)
            | RenderRequest::Pause
            | RenderRequest::Resume
            | RenderRequest::SetMode { .. }
            | RenderRequest::SetGamma { .. }
            | RenderRequest::SetDisplayWants { .. }
            | RenderRequest::ImportDmabuf { .. }
            | RenderRequest::CaptureInto { .. }
            | RenderRequest::PrepareLeases { .. }
            | RenderRequest::PrepareToLetGo => {}
            RenderRequest::StopDrawing(reply) => {
                // Nothing reaches an output here, so nothing is on its way.
                let _ = reply.send(());
            }
            RenderRequest::Shutdown => return false,
        }
        true
    }
}
