//! Outputs coming and going, their modes and power, and what that means for the
//! windows on them.

use std::path::Path;

use smithay::output::Output;

use super::Compositor;
use crate::backend::{Backend, OutputEvent, TopWindow};
use crate::config::{
    Config, OutputEntry, OutputMode, OutputProfile, OutputScale, OutputTransform, SmithayTransform,
};
use crate::frame_pacing::FramePacing;
use crate::lid::Lid;
use crate::output_management::{HeadRequest, HeadState};
use crate::outputs::{OutputChanges, Outputs};
use crate::render::OutputKey;

impl Compositor {
    /// Follows the backend's outputs changing, as `events` say.
    pub(crate) fn handle_output_events(&mut self, events: Vec<OutputEvent>) {
        for event in events {
            // The configuration applies afresh to a monitor come or gone.
            if matches!(
                event,
                OutputEvent::Connected(_) | OutputEvent::Disconnected(_)
            ) {
                self.pending_revert = None;
            }
            let settings = &self.config.outputs;
            let changes = match event {
                OutputEvent::Connected(output) if self.is_layout_held() => {
                    self.hold_connected(output);
                    continue;
                }
                OutputEvent::Disconnected(output) if self.is_layout_held() => {
                    self.output_controls.power.output_gone(&output);
                    self.output_controls.gamma.output_gone(&output);
                    self.remember_windows_on(&output);
                    self.hold_disconnected(&output);
                    let metrics = self.window_manager.metrics();
                    let window_manager = &self.window_manager;
                    self.output_memory.note_brought(|window| {
                        window_manager
                            .window(window)
                            .map(|window| window.outer_area(metrics))
                    });
                    continue;
                }
                OutputEvent::Changed(output) if self.is_layout_held() => {
                    tracing::info!(output = output.name(), "output changed; held while locked");
                    self.hold_changed();
                    continue;
                }
                OutputEvent::Connected(output) => {
                    let changes = self
                        .outputs
                        .connect(output.clone(), settings, &mut self.backend);
                    self.follow_output_changes(&changes);
                    self.bring_windows_back_to(&output);
                    continue;
                }
                OutputEvent::Disconnected(output) => {
                    self.output_controls.power.output_gone(&output);
                    self.output_controls.gamma.output_gone(&output);
                    self.remember_windows_on(&output);
                    let changes =
                        self.outputs
                            .disconnect(&output, &self.config.outputs, &mut self.backend);
                    self.follow_output_changes(&changes);
                    let metrics = self.window_manager.metrics();
                    let window_manager = &self.window_manager;
                    self.output_memory.note_brought(|window| {
                        window_manager
                            .window(window)
                            .map(|window| window.outer_area(metrics))
                    });
                    continue;
                }
                OutputEvent::Changed(output) => {
                    tracing::info!(output = output.name(), "output changed");
                    self.outputs.configure(settings, &mut self.backend)
                }
            };
            self.follow_output_changes(&changes);
        }
    }

    /// Remembers where the windows on `output`, which is leaving, are.
    pub(crate) fn remember_windows_on(&mut self, output: &Output) {
        let metrics = self.window_manager.metrics();
        let windows: Vec<_> = self
            .window_manager
            .windows_top_down()
            .filter(|window| window.is_placed())
            .map(|window| (window.id(), window.outer_area(metrics)))
            .filter(|(_, area)| self.outputs.most_overlapping(*area) == Some(output))
            .collect();
        self.output_memory
            .output_leaving(&output.name(), Outputs::geometry(output).loc, windows);
    }

    /// Puts back on `output`, plugged in again, the windows that were on it
    /// and have not been moved since.
    pub(crate) fn bring_windows_back_to(&mut self, output: &Output) {
        let geometry = Outputs::geometry(output);
        let metrics = self.window_manager.metrics();
        let window_manager = &self.window_manager;
        let back = self
            .output_memory
            .output_back(&output.name(), geometry.loc, |window| {
                window_manager
                    .window(window)
                    .map(|window| window.outer_area(metrics))
            });
        if back.is_empty() {
            return;
        }
        let Some(area) = self
            .output_areas()
            .iter()
            .copied()
            .find(|area| area.whole.loc == geometry.loc)
        else {
            return;
        };
        for (window, corner) in back {
            tracing::debug!(%window, output = output.name(), "window back on its output");
            self.window_manager.return_to(window, area, corner);
        }
        self.settle();
        self.schedule_render();
    }

    /// Follows the outputs being set up again.
    ///
    /// Layer surfaces on outputs gone are closed, windows are placed again,
    /// the taskbar is laid out anew, and the hooks are told of `changes`.
    pub(crate) fn follow_output_changes(&mut self, changes: &OutputChanges) {
        self.layers.follow_outputs(&self.outputs);
        for taskbar in self.taskbars.iter_mut() {
            taskbar.invalidate();
        }
        let hooks = &self.config.outputs.hooks;
        if let Some(profile) = &changes.applied_profile {
            tracing::info!(profile, "output profile applied");
            if self
                .config
                .outputs
                .profile(profile)
                .is_some_and(OutputProfile::has_audio)
            {
                tracing::info!(profile, "setting the profile's audio");
                self.launcher
                    .set_profile_audio(profile, self.config_state.source.directory());
            }
            if let Some(hook) = &hooks.profile_applied {
                self.launcher.run_hook(hook, profile);
            }
        }
        if let Some(output) = &changes.primary
            && let Some(hook) = &hooks.primary_output_changed
        {
            self.launcher.run_hook(hook, output);
        }
        self.refresh_layer_keyboard();
        self.settle();
        self.schedule_render();
    }

    /// Tells programs arranging outputs of the outputs, if anything about
    /// them changed.
    pub(crate) fn announce_outputs(&mut self) {
        let connected = self
            .outputs
            .connected()
            .map(|output| {
                let is_enabled = self.outputs.iter().any(|on| on == output);
                (output.clone(), HeadState::of(output, is_enabled))
            })
            .collect();
        self.output_controls
            .management
            .follow(connected, &self.display_handle);
    }

    /// Arranges the outputs as a program asked: each of `wanted` on, as
    /// asked, or off; or only checks that it could (`is_test`). Returns
    /// whether it could: at least one output stays on, each mode asked
    /// for is one the output has, and each scale is from 0.25 to 8.
    pub(crate) fn apply_output_configuration(
        &mut self,
        wanted: &[(Output, Option<HeadRequest>)],
        is_test: bool,
    ) -> bool {
        let Ok(entries) = self.output_entries(wanted) else {
            return false;
        };
        if is_test {
            return true;
        }
        let settings = self.config.outputs.exactly(entries);
        let changes = self.outputs.arrange_exactly(&settings, &mut self.backend);
        self.follow_output_changes(&changes);
        tracing::info!("outputs arranged as a program asked");
        true
    }

    /// Returns the entries that set up each of `wanted` as asked, or off.
    ///
    /// # Errors
    ///
    /// Returns why it cannot be done, for a person: every output would be
    /// off, a mode is not one the output has, or a scale is out of range.
    pub(crate) fn output_entries(
        &self,
        wanted: &[(Output, Option<HeadRequest>)],
    ) -> Result<Vec<OutputEntry>, String> {
        if wanted.iter().all(|(_, asked)| asked.is_none()) {
            return Err("at least one output has to stay on".to_owned());
        }
        let mut entries = Vec::new();
        for (output, asked) in wanted {
            let mut entry = OutputEntry::for_connector(&output.name());
            entry.primary = output == self.outputs.primary();
            let identity = Outputs::identity(output);
            if let Some(followed) = self
                .outputs
                .followed(output)
                .or_else(|| self.config.outputs.entry_for(identity.as_identity()))
            {
                entry.keep_monitor_settings(followed);
            }
            let Some(asked) = asked else {
                entry.enabled = false;
                entries.push(entry);
                continue;
            };
            let scale = asked
                .scale
                .unwrap_or_else(|| output.current_scale().fractional_scale());
            let Some(scale) = OutputScale::new(scale) else {
                return Err(format!("{}: a scale is from 0.25 to 8", output.name()));
            };
            entry.scale = Some(scale);
            let mode = asked.mode.or_else(|| {
                output
                    .current_mode()
                    .map(|mode| (mode.size.w, mode.size.h, Some(mode.refresh)))
            });
            if let Some((width, height, refresh)) = mode {
                let is_offered = output.modes().iter().any(|offered| {
                    offered.size.w == width
                        && offered.size.h == height
                        && refresh.is_none_or(|refresh| offered.refresh == refresh)
                });
                if !is_offered {
                    return Err(format!(
                        "{} has no {width}x{height} mode at that rate",
                        output.name()
                    ));
                }
                entry.mode = Some(OutputMode {
                    width,
                    height,
                    refresh_millihertz: refresh,
                });
            }
            let position = asked.position.unwrap_or_else(|| output.current_location());
            entry.position = Some([position.x, position.y]);
            entry.transform = OutputTransform::from_smithay(
                asked
                    .transform
                    .unwrap_or_else(|| output.current_transform()),
            );
            entries.push(entry);
        }
        Ok(entries)
    }

    /// Turns `output` on or off (`is_on`), as a program asked.
    pub(crate) fn set_output_power(&mut self, output: &Output, is_on: bool) {
        if self.output_controls.power.set(output, is_on) {
            tracing::info!(output = output.name(), is_on, "output power changed");
            self.power_backend(output, is_on);
        }
    }

    /// Wakes or sleeps `output`'s monitor (`is_on`), where there is one.
    pub(crate) fn power_backend(&mut self, output: &Output, is_on: bool) {
        self.backend.set_power(output, is_on);
        self.schedule_render();
    }

    /// Returns the output the DRM backend's render thread knows as `key`.
    pub(crate) fn drm_output_known_as(&self, key: OutputKey) -> Option<Output> {
        match &self.backend {
            Backend::Drm(backend) => backend.output_for(key),
            Backend::Winit(_) | Backend::Headless(_) => None,
        }
    }

    /// Follows the output known as `key` refreshing.
    pub(crate) fn refresh_output_known_as(&mut self, key: OutputKey) {
        if let Some(output) = self.drm_output_known_as(key) {
            self.output_refreshed(&output);
        }
    }

    /// Follows a monitor that would not take the mode the output was given:
    /// the output goes back to the mode it is in, and the layout follows.
    pub(crate) fn follow_mode_refused(&mut self, key: OutputKey, mode: smithay::output::Mode) {
        let Some(output) = self.drm_output_known_as(key) else {
            return;
        };
        tracing::warn!(output = output.name(), ?mode, "the monitor kept its mode");
        output.change_current_state(Some(mode), None, None, None);
        // The layout is made again with the mode the monitor has; asking
        // for the refused one again would only be refused again.
        let changes = self
            .outputs
            .configure(&self.config.outputs, &mut crate::outputs::LayoutOnly);
        self.follow_output_changes(&changes);
    }

    /// Puts each monitor into HDR or out of it as its `hdr` setting says,
    /// telling programs watching it when it changed.
    pub(crate) fn update_hdr(&mut self) {
        let Backend::Drm(backend) = &mut self.backend else {
            return;
        };
        for output in self.outputs.iter() {
            let request = self.outputs.hdr_of(output);
            backend.set_hdr(output, request);
        }
    }

    /// Turns each monitor's variable refresh on or off as its `vrr` setting
    /// says, with a fullscreen window on top there or not.
    pub(crate) fn update_vrr(&mut self) {
        let Backend::Drm(backend) = &mut self.backend else {
            return;
        };
        for output in self.outputs.iter() {
            let area = Outputs::geometry(output);
            let is_fullscreen = self
                .window_manager
                .shown_top_down()
                .find(|window| {
                    self.outputs
                        .most_overlapping(window.content_area())
                        .is_some_and(|on| on == output)
                        && area.intersection(window.content_area()).is_some()
                })
                .is_some_and(|window| window.placement().is_fullscreen());
            let top = if is_fullscreen {
                TopWindow::Fullscreen
            } else {
                TopWindow::Other
            };
            let vrr = self.outputs.vrr_of(output);
            backend.set_vrr(output, vrr, top);
        }
    }

    /// Arranges the outputs `backend` has as `config` says, and returns
    /// them with what that changed: at start, the primary output is news to
    /// the hooks whatever it is.
    pub(crate) fn first_outputs(
        backend: &mut Backend,
        config: &Config,
    ) -> (Outputs, OutputChanges) {
        let mut outputs = backend.outputs();
        if matches!(backend, Backend::Drm(_))
            && let Some(lid) = Lid::read()
        {
            outputs.note_lid_closed(lid.is_closed());
        }
        let mut changes = outputs.configure(&config.outputs, backend);
        changes.primary = Some(outputs.primary().name());
        (outputs, changes)
    }

    /// Follows the headless backend's outputs file (at `path`) changing:
    /// simulated monitors plugged in, unplugged or changed.
    pub(crate) fn reread_headless_outputs(&mut self, path: &Path) {
        let events = match &mut self.backend {
            Backend::Headless(backend) => backend.reread_output_file(path),
            Backend::Winit(_) | Backend::Drm(_) => Vec::new(),
        };
        self.handle_output_events(events);
    }

    /// Follows udev's news of a GPU on the DRM backend: added, changed (a
    /// monitor plugged or unplugged) or removed. The render thread says what
    /// that did to the outputs.
    pub(crate) fn drm_device_event(&mut self, event: smithay::backend::udev::UdevEvent) {
        if let Backend::Drm(backend) = &mut self.backend {
            backend.device_event(event);
        }
    }

    /// Follows the seat taking the devices away (`is_active` false: another
    /// terminal is shown) or giving them back.
    pub(crate) fn drm_session(&mut self, is_active: bool) {
        if let Backend::Drm(backend) = &mut self.backend {
            if is_active {
                backend.resume();
            } else {
                backend.pause();
            }
        }
    }

    /// Follows `output` refreshing: the frames of clients using fifo that
    /// waited for it go on.
    pub(crate) fn output_refreshed(&mut self, output: &Output) {
        let roots = self.client_roots();
        let released = FramePacing::output_refreshed(&roots, output);
        self.let_frames_go_on(released);
    }
}
