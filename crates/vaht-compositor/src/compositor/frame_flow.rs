//! Drawing frames, showing them, and telling clients and captures when they
//! were shown.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use smithay::backend::renderer::sync::SyncPoint;
use smithay::desktop::utils::{OutputPresentationFeedback, send_frames_surface_tree};
use smithay::output::Output;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;

use super::Compositor;
use super::prompt_flow::DuePrompt;
use crate::backend::{Backend, FrameReport, Readiness, RenderError, RenderPass};
use crate::config_banner::BannerOutput;
use crate::event_loop_handles::EventLoopHandles;
use crate::event_source::{GpuWait, Timer};
use crate::frame_pacing::FramePacing;
use crate::layers::LayerMaps;
use crate::outputs::Outputs;
use crate::presentation::PresentationTicket;
use crate::rate_limit::RateLimit;
use crate::render::{RenderEvent, RenderTicket};
use crate::render_failures::FailureResponse;
use crate::scene::{Drawn, Scene};
use crate::window_manager::{Area, WindowId};
use crate::xwayland::XwaylandServer;
use crate::{event_source, log_fields};

thread_local! {
    /// Lets a frame that took long to prepare be warned of once a second,
    /// counting those left out.
    static SLOW_FRAMES: Cell<RateLimit> =
        const { Cell::new(RateLimit::new(Duration::from_secs(1))) };
}

/// Where a window shows.
#[derive(Debug, Clone, Copy)]
pub(super) struct ShownWindow {
    /// What its content covers.
    content: Area,
    /// Where it may draw: its frame, surfaces and popups.
    pub(super) reach: Area,
}

impl Compositor {
    /// Lets the frames due by the next refresh go on, and wakes for the
    /// earliest of the rest.
    ///
    /// Applying them asks for a frame to be drawn, so it is not for while one
    /// is: that one would show them, and the one asked for would change
    /// nothing. The output then rests for a refresh, which the client's next
    /// frame misses.
    pub(crate) fn follow_timed_frames(&mut self) {
        let interval = crate::presentation::frame_interval(self.outputs.primary());
        let roots = self.client_roots();
        let refreshed = crate::presentation::now() + interval;
        let mut deadline = FramePacing::next_deadline(&roots);
        if deadline.is_some_and(|deadline| deadline <= refreshed) {
            let released = FramePacing::release_due(&roots, refreshed);
            self.let_frames_go_on(released);
            deadline = FramePacing::next_deadline(&roots);
        }
        self.frame_pacing.wake_for(
            deadline,
            interval,
            EventLoopHandles::new(&self.loop_handle, &self.ledger),
        );
    }

    /// The moment of a timed frame has come.
    pub(crate) fn timed_frame_due(&mut self) {
        self.frame_pacing
            .check_soon(&self.loop_handle, &self.ledger);
    }

    /// Lets the frames `clients` held back go on: their commits waiting on
    /// a barrier lifted are applied.
    pub(super) fn let_frames_go_on(
        &mut self,
        clients: Vec<smithay::reexports::wayland_server::Client>,
    ) {
        let display = self.display_handle.clone();
        for client in clients {
            smithay::wayland::compositor::CompositorHandler::client_compositor_state(self, &client)
                .blocker_cleared(self, &display);
        }
    }

    /// Asks for a frame to be drawn soon, because what shows changed.
    ///
    /// What vaht paints is brought up to date for it, which it is not for one
    /// that [`Self::schedule_window_render`] alone asked for.
    pub(crate) fn schedule_render(&mut self) {
        self.scene_changes.note_change();
        self.backend.schedule_render();
    }

    /// Asks for a frame to be drawn soon of the outputs that show `window`,
    /// whose root surface is `root`, as its client drew in it.
    ///
    /// `reached_before` is where it drew until then. All outputs are drawn if
    /// it shows on none.
    pub(super) fn schedule_window_render(
        &mut self,
        window: Option<WindowId>,
        root: &WlSurface,
        reached_before: Option<Area>,
    ) {
        let Some(shown) = window.and_then(|window| self.shown_window(window)) else {
            self.schedule_render();
            return;
        };
        let reached = [Some(shown.reach), reached_before];
        let pacing = self.outputs.pacing(shown.content);
        let releasing = FramePacing::outputs_releasing(root);
        let outputs: Vec<Output> = self
            .outputs
            .iter()
            .filter(|&output| {
                let area = Outputs::geometry(output);
                output == pacing
                    || releasing.contains(output)
                    || reached.iter().flatten().any(|reach| reach.overlaps(area))
            })
            .cloned()
            .collect();
        self.scene_changes.note_drawing();
        self.backend.schedule_render_on(&outputs);
    }

    /// Returns where the window `id` shows, if it does.
    pub(super) fn shown_window(&self, id: WindowId) -> Option<ShownWindow> {
        let window = self.window_manager.shown_window(id)?;
        Some(ShownWindow {
            content: window.content_area(),
            reach: Scene::reach(window, self.toplevels.get(id)?),
        })
    }

    /// Asks for a frame to be drawn soon with nothing changed: a screen
    /// copy waits for one.
    pub(crate) fn schedule_capture_render(&mut self) {
        self.backend.schedule_render();
    }

    /// Follows each output's report of the frame it drew.
    ///
    /// It tells clients which buffers suit the output now, and keeps the
    /// feedback of the frame sent to it until the frame shows.
    pub(super) fn follow_frames_drawn(
        scene: &Scene<'_>,
        reports: Vec<FrameReport>,
    ) -> Vec<(PresentationTicket, OutputPresentationFeedback)> {
        let mut waiting = Vec::new();
        for report in reports {
            let surfaces = scene.surfaces_on(&report.output);
            if let Some(dmabuf_feedback) = &report.dmabuf_feedback {
                surfaces.send_dmabuf_feedback(dmabuf_feedback);
            }
            if let Some(ticket) = report.ticket {
                let feedback = surfaces.presentation_feedback(&report.states);
                waiting.push((ticket, feedback));
            }
        }
        waiting
    }

    /// A frame showing nothing of the session went out.
    ///
    /// The locker hears the session is locked, and its surfaces on the outputs
    /// `drawn` get their frame callbacks.
    pub(super) fn confirm_session_lock(&mut self, drawn: &[Output], time: Duration) {
        if !self.session_lock.is_locked() {
            return;
        }
        self.session_lock.confirm();
        for (output, surface) in self.session_lock.surfaces() {
            if drawn.contains(output) {
                send_frames_surface_tree(surface, output, time, Some(Duration::ZERO), |_, _| {
                    Some(output.clone())
                });
            }
        }
    }

    /// Draws a frame, then tells the windows and layer surfaces in it that they
    /// were shown.
    ///
    /// Hidden windows get no frame callbacks, so they stop drawing.
    pub(crate) fn render(&mut self) {
        let started = Instant::now();
        self.prepare_frames();
        self.update_display_wants();
        let prepared = started.elapsed();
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
        let draws_pointer = self.backend.draws_pointer();
        let scene = if draws_pointer {
            scene.with_pointer(&self.cursor, self.pointer_location())
        } else {
            scene
        };
        let before_backend = Instant::now();
        let pass = self.backend.render(&scene);
        let backend_took = before_backend.elapsed();
        if self.backend.draws_on_its_own() {
            return;
        }
        self.debug_hooks.stall_if_asked();
        self.complete_frame(pass, (started, prepared, backend_took));
    }

    /// Follows a frame the backend drew.
    ///
    /// It tells clients, the outputs' and the session lock's followers, and
    /// does what is due after a frame.
    pub(crate) fn complete_frame(
        &mut self,
        pass: RenderPass,
        (started, prepared, backend_took): (Instant, Duration, Duration),
    ) {
        let draws_pointer = self.backend.draws_pointer();
        let time = self.start_time.elapsed();
        let waiting = Self::follow_frames_drawn(&self.scene(), pass.reports);
        for (ticket, feedback) in waiting {
            self.presentation.wait(ticket, feedback);
        }
        for shown in pass.shown {
            self.presentation.report(shown);
        }
        // A frame under way when its output was turned off is drawn, but
        // what shows there is not told to draw again until it wakes.
        let awake: Vec<Output> = pass
            .drawn
            .iter()
            .filter(|output| self.output_controls.power.is_on(output))
            .cloned()
            .collect();
        let due = self.tell_frames_drawn(&self.scene(), &awake, time);
        self.prompt_windows(due, time);
        self.follow_render_result(pass.result);
        self.note_cleanup_frame();
        // What shows changed, and with it whether idle is inhibited.
        self.refresh_idle_inhibition();
        self.confirm_session_lock(&pass.drawn, time);
        // An animated pointer moves on by itself.
        if draws_pointer && self.cursor.is_animated() {
            self.schedule_render();
        }
        // An output refreshes when its page flips; other outputs refresh as
        // soon as they are drawn.
        if !matches!(self.backend, Backend::Drm(_)) {
            for output in self.outputs.iter().cloned().collect::<Vec<_>>() {
                self.output_refreshed(&output);
            }
        }
        self.follow_timed_frames();
        // Screen copies waiting for vaht to draw.
        let before_copies = Instant::now();
        self.copy_waiting_screens();
        let copying = before_copies.elapsed();
        // Windows opened, changed or closed are told of as they show.
        if self.windows_told.catch_up(&self.scene_changes) {
            let facts = self.window_facts();
            self.toplevel_management.follow(facts, &self.display_handle);
        }
        tracing::trace!(
            outputs = ?pass.drawn.iter().map(Output::name).collect::<Vec<_>>(),
            "frame drawn"
        );
        let total = started.elapsed();
        if total >= event_source::hold::LIMIT
            && let Some(skipped) = RateLimit::note_in(&SLOW_FRAMES, Instant::now())
        {
            tracing::warn!(
                skipped,
                preparing_milliseconds = log_fields::milliseconds(prepared),
                backend_milliseconds = log_fields::milliseconds(backend_took),
                copying_milliseconds = log_fields::milliseconds(copying),
                other_milliseconds = log_fields::milliseconds(
                    total
                        .saturating_sub(prepared)
                        .saturating_sub(backend_took)
                        .saturating_sub(copying)
                ),
                "a frame took long to prepare, draw and follow up"
            );
        }
        // The first frame is out: now text is laid out once in each typeface.
        if std::mem::take(&mut self.due_later.fonts_warm) {
            self.warm_fonts();
        }
    }

    /// Follows what the render thread says.
    pub(crate) fn follow_render_event(&mut self, event: RenderEvent) {
        match event {
            RenderEvent::SnapshotWanted { frame, mut outputs } => {
                // The render thread asked before hearing of an output turned
                // off since: it stays dark, and its windows are not told to
                // draw.
                outputs.retain(|&key| {
                    self.backend
                        .output_for(key)
                        .is_none_or(|output| self.output_controls.power.is_on(&output))
                });
                self.backend.pictures_wanted(frame, outputs);
                self.render();
            }
            RenderEvent::FrameDrawn(done) => {
                let started = Instant::now();
                let pass = self.backend.drawn(*done);
                self.complete_frame(pass, (started, Duration::ZERO, Duration::ZERO));
            }
            RenderEvent::CaptureDone { ticket, result } => {
                self.backend.capture_done(ticket, result);
                self.run_capture_waiter(ticket);
            }
            RenderEvent::CaptureIntoDone { ticket, result } => {
                if let Backend::Drm(backend) = &mut self.backend {
                    backend.capture_into_done(ticket, result);
                }
                self.run_capture_waiter(ticket);
            }
            RenderEvent::Outputs(events) => {
                if let Backend::Drm(backend) = &mut self.backend {
                    backend.note_outputs(&events);
                }
                self.handle_output_events(events);
            }
            RenderEvent::FrameShown { key, shown } => {
                if let Some(shown) = shown {
                    if let Some(output) = self.drm_output_known_as(key) {
                        crate::presentation::keep_refresh(&output, shown.refresh());
                    }
                    self.presentation.report(shown);
                }
                self.refresh_output_known_as(key);
            }
            RenderEvent::FrameForgotten(key) => {
                if let Some(output) = self.drm_output_known_as(key) {
                    self.presentation.forget(&output);
                }
            }
            RenderEvent::WaitOver(key) => self.refresh_output_known_as(key),
            RenderEvent::ModeRefused { key, mode } => self.follow_mode_refused(key, mode),
            RenderEvent::HdrChanged(key) => {
                if let Some(output) = self.drm_output_known_as(key) {
                    self.protocols.color_management.output_changed(&output);
                }
            }
            RenderEvent::DmabufImported {
                ticket,
                is_imported,
            } => {
                if let Backend::Drm(backend) = &mut self.backend {
                    backend.dmabuf_imported(ticket, is_imported);
                }
            }
            RenderEvent::Headsets { node, headsets } => {
                if let Backend::Drm(backend) = &mut self.backend {
                    backend.headsets(node, &headsets);
                }
            }
            RenderEvent::LeaseReady {
                node,
                connector,
                builder,
            } => {
                if let Backend::Drm(backend) = &mut self.backend {
                    backend.lease_ready(node, connector, builder);
                }
            }
            RenderEvent::Stopped => {
                if self.is_running {
                    tracing::error!("the render thread stopped");
                    self.is_running = false;
                }
            }
        }
    }

    /// Runs what waits for capture `ticket`, if anything does.
    pub(super) fn run_capture_waiter(&mut self, ticket: RenderTicket) {
        if let Some(then) = self.capture_waiters.remove(&ticket) {
            then(self);
        }
    }

    /// Runs `then` once capture `pending` is ready to be taken.
    ///
    /// That is once the GPU has drawn it, or the render thread says it is.
    pub(crate) fn when_capture_done(
        &mut self,
        name: &'static str,
        readiness: Readiness,
        then: impl FnOnce(&mut Self) + 'static,
    ) {
        match readiness {
            Readiness::Remote(ticket) => {
                self.capture_waiters.insert(ticket, Box::new(then));
            }
            Readiness::Gpu(point) => self.when_gpu_done(name, &point, then),
        }
    }

    /// Brings what vaht paints up to date with what it shows.
    ///
    /// Drawing a frame and taking a screenshot both start here, so a
    /// screenshot shows the same as the screen would. Frames, taskbars and the
    /// like are gone through only if more changed than what programs drew.
    pub(crate) fn prepare_frames(&mut self) {
        if self.painted.catch_up(&self.scene_changes) {
            self.paint_scene();
        }
        self.cursor.prepare(self.start_time.elapsed());
        // What is painted between frames (a menu opening, a tooltip) is
        // painted where the pointer is.
        let pointer = self.pointer_output_bounds();
        self.typesetter.set_scale(self.outputs.scale_over(pointer));
    }

    /// Paints anew what changed of the frames, taskbars, menus and all else
    /// vaht draws itself but the pointer.
    fn paint_scene(&mut self) {
        tracing::trace!("went through all vaht paints");
        self.follow_shown_workspace();
        // Each panel is painted at the scale of the screen it is shown on.
        let outputs = &self.outputs;
        self.window_manager.paint_frames(
            &self.config.looks,
            (&mut self.typesetter, &mut self.icons),
            |area| outputs.scale_over(area),
        );
        self.frame_textures
            .update(&self.window_manager, &self.config.looks, &self.ledger);
        self.refresh_output_area();
        let outputs = &self.outputs;
        let has_resized = self.taskbars.prepare(
            |name| {
                let whole = outputs.geometry_named(name);
                (whole, outputs.scale_over(whole))
            },
            &self.window_manager,
            (&self.config.looks, self.config_state.source.directory()),
            (&mut self.typesetter, &mut self.icons),
        );
        if has_resized {
            // A taskbar took or gave up a row: maximized windows follow.
            self.refresh_output_area();
        }
        let outputs = &self.outputs;
        self.menus
            .prepare(&self.config.looks, &mut self.typesetter, |name| {
                outputs.scale_over(outputs.geometry_named(name))
            });
        let banner_outputs: Vec<_> = self
            .outputs
            .iter()
            .map(|output| BannerOutput {
                area: Outputs::geometry(output),
                scale: output.current_scale().fractional_scale(),
            })
            .collect();
        self.config_state
            .banner
            .prepare(&banner_outputs, &mut self.typesetter);
        let wallpapered: Vec<_> = self
            .outputs
            .iter()
            .map(|output| {
                let scale = output.current_scale().fractional_scale();
                (output.name(), Outputs::geometry(output), scale)
            })
            .collect();
        self.backdrop.prepare(&wallpapered, &self.window_manager);
        let outline = self.window_manager.outline();
        let outline_look = outline.map(|area| self.look_at(area.loc.to_f64()));
        self.outline.update(
            outline,
            self.config.looks.style(outline_look.unwrap_or_default()),
            outline.map_or(1.0, |area| self.outputs.scale_over(area)),
        );
        self.snap_overlay.update(&self.window_manager);
    }

    /// Tells what `scene` shows on the outputs in `drawn` that they may draw
    /// their next frame; returns the windows, which may be told later.
    ///
    /// `drawn` are those drawn in this pass.
    ///
    /// Every shown window is due for the outputs it is on. A program told on
    /// every pass, whatever its output, would draw as fast as vaht passes
    /// (every commit of any program), not as fast as its output shows frames.
    pub(super) fn tell_frames_drawn(
        &self,
        scene: &Scene<'_>,
        drawn: &[Output],
        time: Duration,
    ) -> Vec<DuePrompt> {
        let mut due = Vec::new();
        for (window, toplevel) in scene.windows() {
            let area = window.content_area();
            toplevel.enter_outputs(&self.outputs, area, window.surface_origin());
            let shown_on = self.outputs.pacing(area);
            toplevel.tell_output_scale(shown_on);
            if drawn.contains(shown_on) {
                due.push(DuePrompt {
                    window: window.id(),
                    output: shown_on.clone(),
                });
            }
        }
        for (layer, output) in self.layers.iter() {
            if drawn.contains(output) {
                layer.send_frame(output, time, Some(Duration::ZERO), |_, _| {
                    Some(output.clone())
                });
            }
            crate::protocols::tell_output_scale(layer.wl_surface(), output);
        }
        // An X program's menus and tooltips too: Xwayland sends a window's
        // next picture only once its last one showed.
        for window in self.xwayland.iter().flat_map(XwaylandServer::unmanaged) {
            let Some(surface) = window.wl_surface() else {
                continue;
            };
            let shown_on = self.outputs.pacing(window.last_configure());
            if drawn.contains(shown_on) {
                send_frames_surface_tree(&surface, shown_on, time, Some(Duration::ZERO), |_, _| {
                    Some(shown_on.clone())
                });
            }
        }
        due
    }

    /// Follows how drawing the frame went.
    ///
    /// A failure is tried again soon, and enough in a row take the GPU back;
    /// frames drawn again end a run.
    pub(super) fn follow_render_result(&mut self, drawn: Result<(), RenderError>) {
        let Err(error) = drawn else {
            if self.render_failures.succeeded() {
                tracing::info!("frames are drawn again");
                self.render_retry = None;
            }
            return;
        };
        match self.render_failures.failed() {
            FailureResponse::Retry { after, is_first } => {
                if is_first {
                    tracing::warn!(
                        error = &error as &dyn std::error::Error,
                        "a frame failed; trying again"
                    );
                } else {
                    tracing::debug!(
                        error = &error as &dyn std::error::Error,
                        "a frame failed again"
                    );
                }
                match Timer::once(
                    &self.loop_handle,
                    &self.ledger,
                    after,
                    Self::schedule_render,
                ) {
                    Ok(timer) => self.render_retry = Some(timer),
                    Err(error) => tracing::warn!(
                        error = &error as &dyn std::error::Error,
                        "a failed frame cannot be tried again"
                    ),
                }
            }
            FailureResponse::Recover => {
                tracing::warn!(
                    error = &error as &dyn std::error::Error,
                    "frames keep failing; taking the GPU back"
                );
                self.drm_session(false);
                self.drm_session(true);
                self.schedule_render();
            }
        }
    }

    /// Calls `then` once the GPU has reached `point`, without holding up the
    /// compositor meanwhile.
    ///
    /// A capture drawn is not read, nor its buffer given to a client, before.
    /// If the wait cannot be set up, waits here instead: late is better than
    /// never.
    pub(crate) fn when_gpu_done(
        &mut self,
        name: &'static str,
        point: &SyncPoint,
        then: impl FnOnce(&mut Self) + 'static,
    ) {
        self.gpu_waits.retain(|wait| !wait.is_done());
        let work = Rc::new(Cell::new(Some(then)));
        let waiting = Rc::clone(&work);
        match GpuWait::until(
            &self.loop_handle,
            &self.ledger,
            name,
            point.clone(),
            move |state| {
                if let Some(then) = waiting.take() {
                    then(state);
                }
            },
        ) {
            Ok(wait) => self.gpu_waits.push(wait),
            Err(error) => {
                tracing::warn!(
                    error = &error as &dyn std::error::Error,
                    "could not wait for the GPU on the event loop; waiting here"
                );
                if point.wait().is_err() {
                    tracing::warn!("the GPU did not finish");
                }
                if let Some(then) = work.take() {
                    then(self);
                }
            }
        }
    }
}
