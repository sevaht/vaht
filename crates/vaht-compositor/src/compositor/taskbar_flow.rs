//! Keeping the taskbars in step with the outputs and windows, and carrying out
//! what is done on them.

use std::time::Instant;

use jiff::ZonedDateTime;
use smithay::output::Output;
use smithay::utils::{Logical, Point};
use vaht_ipc::WorkspaceNumber;

use super::Compositor;
use crate::config::{
    Action, ButtonName, ClickCommand, Command, Config, CycleOrder, MouseButton, SettingChange,
    TaskbarAction, TaskbarOutput, WindowCycle, WindowManagerAction,
};
use crate::event_loop_handles::EventLoopHandles;
use crate::execution::ExecutionContext;
use crate::layers::OutputLayers;
use crate::not_done::NotDone;
use crate::outputs::Outputs;
use crate::scene::PointerTarget;
use crate::taskbar::{Taskbar, TaskbarHit, UserButton};
use crate::tray::TrayAction;
use crate::window_manager::{
    Area, FrameLook, OutputArea, OutputAreas, Workspace, WorkspaceAreas, WorkspaceTarget,
};

impl Compositor {
    /// Returns the parts of each output windows can be placed in on the
    /// workspace shown.
    ///
    /// All of it, and what panels, the taskbar among them, leave free.
    pub(crate) fn output_areas(&self) -> OutputAreas {
        let shown = WorkspaceNumber::new(self.window_manager.current_workspace().number());
        self.output_areas_on(Some(shown))
    }

    /// Returns those parts on each workspace: one a style is chosen for may
    /// give its taskbar and frames other sizes.
    pub(crate) fn workspace_areas(&self) -> WorkspaceAreas {
        let mut named = self.config.looks.workspaces_named();
        named.extend(self.config.settings.interface_workspaces());
        let others = named.into_iter().map(|number| {
            let workspace = Workspace::numbered(number.get());
            (workspace, self.output_areas_on(Some(number)))
        });
        WorkspaceAreas::new(self.output_areas_on(None), others)
    }

    /// Returns those parts on `workspace`; none is one without styles of its
    /// own.
    fn output_areas_on(&self, workspace: Option<WorkspaceNumber>) -> OutputAreas {
        let area_of = |output: &Output| {
            let whole = Outputs::geometry(output);
            let usable = OutputLayers::new(output, whole).usable_area();
            let look = Self::frame_look_on(&self.config, output, workspace);
            let bare = OutputArea {
                whole,
                usable,
                look,
            };
            OutputArea {
                usable: self.taskbar_reserve(output, workspace, bare),
                ..bare
            }
        };
        OutputAreas::new(
            area_of(self.outputs.primary()),
            self.outputs.others().map(area_of).collect(),
        )
        .named(
            std::iter::once(self.outputs.primary())
                .chain(self.outputs.others())
                .map(Output::name)
                .collect(),
        )
    }

    /// Returns what of `area`'s usable part, `output`'s before the taskbar
    /// takes any, the taskbar on `output` leaves on `workspace`.
    ///
    /// The one shown, if it has the same settings there, else one as it would
    /// be.
    fn taskbar_reserve(
        &self,
        output: &Output,
        workspace: Option<WorkspaceNumber>,
        area: OutputArea,
    ) -> Area {
        let OutputArea {
            whole,
            usable,
            look,
        } = area;
        let name = output.name();
        let Some(taskbar) = self.taskbars.on_output(&name) else {
            return usable;
        };
        let height = look.metrics.taskbar_height;
        let settings = self.config.settings.taskbar_on(&name, workspace);
        if **taskbar.settings() == *settings {
            return taskbar.reserve(usable, whole, height);
        }
        Taskbar::new(&settings, &name, false)
            .map_or(usable, |other| other.reserve(usable, whole, height))
    }

    /// Returns how frames look on `output` on `workspace`.
    fn frame_look_on(
        config: &Config,
        output: &Output,
        workspace: Option<WorkspaceNumber>,
    ) -> FrameLook {
        let id = config.looks.id_for(&output.name(), workspace);
        FrameLook {
            id,
            metrics: config.looks.style(id).metrics(),
            interface: config.settings.interface_id(&output.name(), workspace),
        }
    }

    /// Puts a taskbar on each output that has one by the settings.
    ///
    /// It is done for the output areas about to be worked out.
    ///
    /// The areas then take the taskbars' room. Returns whether any came or
    /// went.
    pub(crate) fn sync_taskbars_quietly(&mut self) -> bool {
        let main = self.taskbar_output().name();
        let others: Vec<String> = self.outputs.iter().map(Output::name).collect();
        let shown = WorkspaceNumber::new(self.window_manager.current_workspace().number());
        let settings = &self.config.settings;
        let has_changed =
            self.taskbars
                .follow_outputs(&main, others.iter().map(String::as_str), |name| {
                    settings.taskbar_on(name, Some(shown)).into_owned()
                });
        if has_changed {
            self.start_taskbar_services();
        }
        has_changed
    }

    /// Puts a taskbar on each output that has one by the settings, the
    /// windows kept off those that came.
    pub(crate) fn sync_taskbars(&mut self) {
        if self.sync_taskbars_quietly() {
            self.refresh_output_area();
        }
    }

    /// Returns the output the main taskbar shows on: the one the settings
    /// name, or the primary one.
    pub(crate) fn taskbar_output(&self) -> &Output {
        self.config
            .settings
            .taskbar
            .output
            .as_deref()
            .and_then(|name| self.outputs.named(name))
            .unwrap_or_else(|| self.outputs.primary())
    }

    /// Returns the connector of the output `target` names, from the one the
    /// taskbar shows on.
    ///
    /// It is none if there is no such head.
    pub(crate) fn taskbar_output_named(&self, target: &TaskbarOutput) -> Option<String> {
        let head = match target {
            TaskbarOutput::Connector(connector) => return Some(connector.clone()),
            TaskbarOutput::Target(head) => *head,
        };
        let areas = Self::bare_output_areas(&self.outputs, &self.config);
        let from = areas.at(Outputs::geometry(self.taskbar_output()).loc);
        let to = areas.target(from, head)?;
        std::iter::once(self.outputs.primary())
            .chain(self.outputs.others())
            .find(|output| Outputs::geometry(output) == to.whole)
            .map(Output::name)
    }

    /// Returns each of `outputs` whole, before panels take any of it.
    pub(crate) fn bare_output_areas(outputs: &Outputs, config: &Config) -> OutputAreas {
        let area_of = |output: &Output| {
            let whole = Outputs::geometry(output);
            OutputArea {
                whole,
                usable: whole,
                look: Self::frame_look_on(config, output, None),
            }
        };
        OutputAreas::new(
            area_of(outputs.primary()),
            outputs.others().map(area_of).collect(),
        )
    }

    /// Draws the time anew, and wakes vaht when it next changes.
    ///
    /// It runs when the taskbar's clock's moment came, or the time of day
    /// jumped.
    pub(crate) fn show_time_change(&mut self) {
        self.schedule_render();
        self.schedule_clock();
    }

    /// Starts what the taskbar keeps running: its clock's alarm and its
    /// tray, as it shows them.
    pub(crate) fn start_taskbar_services(&mut self) {
        self.schedule_clock();
        self.taskbars
            .start_tray(EventLoopHandles::new(&self.loop_handle, &self.ledger));
    }

    /// Wakes vaht when a taskbar's clock next changes, if one shows.
    pub(crate) fn schedule_clock(&mut self) {
        self.taskbars.schedule_clock(
            &ZonedDateTime::now(),
            EventLoopHandles::new(&self.loop_handle, &self.ledger),
        );
    }

    /// Hands a wheel turn to the tray item or taskbar button under the pointer.
    ///
    /// `steps` is in 120ths of a notch, positive down. A button of the user's
    /// own takes it only if the wheel does something on it. Returns whether one
    /// was there.
    pub(crate) fn scroll_taskbar_item(&mut self, steps: Option<f64>, notches: i32) -> bool {
        let location = self.pointer_location();
        match self.scene().target_at(location) {
            Some(PointerTarget::Taskbar(Some(TaskbarHit::TrayItem(item)))) => {
                if steps.is_some() && notches != 0 {
                    self.taskbars
                        .act_on_tray(item, TrayAction::Scroll(notches), location);
                }
                true
            }
            Some(PointerTarget::Taskbar(Some(TaskbarHit::Button(index)))) => {
                let Some(button) = self
                    .taskbars
                    .at_mut(location)
                    .and_then(|taskbar| taskbar.user_button_at(index))
                else {
                    return false;
                };
                let wheel = if steps.is_some_and(|steps| steps < 0.0) {
                    MouseButton::ScrollUp
                } else {
                    MouseButton::ScrollDown
                };
                if self.click_command(&button.name, wheel).is_none() {
                    return false;
                }
                for _ in 0..notches.unsigned_abs() {
                    self.click_user_button(&button, wheel);
                }
                true
            }
            _ => false,
        }
    }

    /// Lets go of a held taskbar button with the pointer at `location`.
    ///
    /// It does what clicking it means if the pointer is still on it.
    ///
    /// A button of the user's own is returned instead, to be
    /// [clicked](Self::click_user_button) once the menus have had this
    /// release.
    pub(crate) fn release_taskbar_button(
        &mut self,
        location: Point<f64, Logical>,
    ) -> Option<UserButton> {
        let (clicked, button) = self.taskbars.iter_mut().find_map(|taskbar| {
            let clicked = taskbar.release(location)?;
            let button = match clicked {
                TaskbarHit::Button(index) => taskbar.user_button_at(index),
                TaskbarHit::WorkspacePrevious
                | TaskbarHit::WorkspaceNext
                | TaskbarHit::WorkspaceName
                | TaskbarHit::WindowPrevious
                | TaskbarHit::WindowNext
                | TaskbarHit::Entry(_)
                | TaskbarHit::Clock
                | TaskbarHit::TrayItem(_) => None,
            };
            Some((clicked, button))
        })?;
        tracing::debug!(?clicked, "taskbar button clicked");
        match clicked {
            TaskbarHit::WorkspacePrevious => {
                self.window_manager.run_or_log(
                    &WindowManagerAction::Workspace(WorkspaceTarget::Previous),
                    None,
                );
            }
            TaskbarHit::WorkspaceNext => {
                self.window_manager
                    .run_or_log(&WindowManagerAction::Workspace(WorkspaceTarget::Next), None);
            }
            TaskbarHit::WindowPrevious | TaskbarHit::WindowNext => {
                // Through the windows the window list shows, in its order.
                let cycle = WindowCycle {
                    windows: self.config.settings.taskbar.window_list.show.clone(),
                    order: CycleOrder::Opening,
                };
                let action = if clicked == TaskbarHit::WindowNext {
                    WindowManagerAction::NextWindow(cycle)
                } else {
                    WindowManagerAction::PreviousWindow(cycle)
                };
                self.window_manager.run_or_log(&action, None);
            }
            TaskbarHit::Entry(window) => self.window_manager.activate_or_minimize(window),
            // Never held down: neither is a button, and tray items act as
            // they are pressed. A button of the user's own is the caller's.
            TaskbarHit::WorkspaceName
            | TaskbarHit::Clock
            | TaskbarHit::TrayItem(_)
            | TaskbarHit::Button(_) => {}
        }
        self.schedule_render();
        button
    }

    /// Returns what `mouse` runs on the button of the user's own called
    /// `name`.
    fn click_command(&self, name: &ButtonName, mouse: MouseButton) -> Option<&Command> {
        let button = self.config.settings.taskbar.buttons.get(name.as_str())?;
        button.clicks.get(&mouse).map(ClickCommand::command)
    }

    /// Runs what `mouse` does on `button`; a menu it opens starts at the
    /// button. Menus it does not open are closed, as a press elsewhere
    /// closes them.
    pub(crate) fn click_user_button(&mut self, button: &UserButton, mouse: MouseButton) {
        self.click_button_named(&button.name, Some(button), mouse);
    }

    /// Clicks the button called `name` with `mouse` as `click_user_button`
    /// does, `at` being where a taskbar shows it, if one does.
    ///
    /// With none, a menu it opens starts at the pointer.
    fn click_button_named(
        &mut self,
        name: &ButtonName,
        at: Option<&UserButton>,
        mouse: MouseButton,
    ) {
        let Some(command) = self.click_command(name, mouse).cloned() else {
            self.menus.close();
            self.schedule_render();
            return;
        };
        let opens_a_menu = command
            .actions()
            .iter()
            .any(|action| matches!(action, Action::OpenMenu(_)));
        if !opens_a_menu {
            self.menus.close();
        }
        self.clicked_button = at.cloned();
        let window = self.window_manager.focused();
        self.execute(&command, &mut ExecutionContext::for_window(window));
        self.clicked_button = None;
        self.schedule_render();
    }

    /// Runs one action on the taskbar.
    ///
    /// # Errors
    ///
    /// Returns why it did nothing: what it names is not there.
    pub(crate) fn run_taskbar_action(&mut self, action: &TaskbarAction) -> Result<(), NotDone> {
        match action {
            TaskbarAction::Toggle => {
                if !self.taskbars.is_enabled() {
                    return Err(NotDone::TaskbarOff);
                }
                self.taskbars.toggle();
                // Their room is given back or taken, and their clocks
                // rest while they are off.
                self.refresh_output_area();
                self.schedule_clock();
                self.schedule_render();
            }
            TaskbarAction::ActivateEntry(number) => {
                // The taskbar on the output the pointer is on lists the
                // entries counted; the main one otherwise.
                let pointer_output = self.outputs.at(self.pointer_location()).map(Output::name);
                let taskbar = pointer_output
                    .and_then(|name| self.taskbars.on_output(&name))
                    .or_else(|| self.taskbars.main());
                let window = taskbar
                    .and_then(|taskbar| {
                        let whole = self.outputs.geometry_named(taskbar.output());
                        taskbar.entry(&self.window_manager, (*number, whole))
                    })
                    .ok_or(NotDone::NoEntry(*number))?;
                self.window_manager.activate_or_minimize(window);
                self.schedule_render();
            }
            TaskbarAction::TrayItem { number, request } => {
                let (item, location) = self
                    .taskbars
                    .tray_item(*number)
                    .ok_or(NotDone::NoTrayItem(*number))?;
                self.taskbars.act_on_tray(item, request.action(), location);
                self.tray_grant = self
                    .taskbars
                    .tray_item_pid(item)
                    .map(|pid| (pid, Instant::now()));
            }
            TaskbarAction::ClickButton { name, mouse } => {
                let name = ButtonName::named(name)
                    .filter(|name| self.click_command(name, *mouse).is_some())
                    .ok_or_else(|| NotDone::NoButton(name.clone()))?;
                // On the taskbar of the output the pointer is on, if it shows
                // the button, else on any that does.
                let pointer_output = self.outputs.at(self.pointer_location()).map(Output::name);
                let own = pointer_output
                    .and_then(|output| self.taskbars.on_output(&output))
                    .and_then(|taskbar| taskbar.user_button_named(&name));
                let shown = own.or_else(|| {
                    self.taskbars
                        .iter()
                        .find_map(|taskbar| taskbar.user_button_named(&name))
                });
                self.click_button_named(&name, shown.as_ref(), *mouse);
            }
            TaskbarAction::ToOutput(target) => {
                let connector = self
                    .taskbar_output_named(target)
                    .ok_or(NotDone::NoOtherOutput)?;
                self.change_settings(vec![SettingChange::new(
                    &["taskbar", "output"],
                    &toml::Value::String(connector),
                )])
                .map_err(NotDone::Failed)?;
            }
        }
        Ok(())
    }
}
