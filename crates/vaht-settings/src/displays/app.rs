//! The window itself: the profiles beside the picture of the monitors, what
//! can be set of the monitor and profile selected, and along the bottom the
//! buttons that try, keep and save.

use std::time::{Duration, Instant};

use eframe::egui::{self, Ui};
use vaht_audio::Sink;
use vaht_ipc::ProfileEdit;
use vaht_settings_model::displays::Displays;

use super::canvas::Canvas;
use super::link::{Command, Link, Update, VahtLink};

mod monitor_panel;
mod profile_panel;
mod sidebar;
mod spinner;

/// The size the window opens at, in points.
const WINDOW_SIZE: [f32; 2] = [920.0, 720.0];

/// A name being typed in the sidebar.
#[derive(Debug, Clone)]
enum Naming {
    /// For a new profile.
    New(String),
    /// For the selected one.
    Rename(String),
}

/// The Displays window.
#[derive(Debug)]
pub struct DisplaysApp<L: Link> {
    /// The line to vaht.
    link: L,
    /// What is shown and what is changed.
    displays: Displays,
    /// The picture of the monitors.
    canvas: Canvas,
    /// The monitor whose settings show, by connector.
    monitor: Option<String>,
    /// The audio sinks there are.
    sinks: Vec<Sink>,
    /// The name being typed, if one is.
    naming: Option<Naming>,
    /// Whether Delete was pressed and waits to be meant.
    is_deleting: bool,
    /// What went wrong last, if anything did.
    problem: Option<String>,
}

impl DisplaysApp<VahtLink> {
    /// Opens the window on the vaht this runs under, and runs until it is
    /// closed.
    ///
    /// # Errors
    ///
    /// Returns why vaht cannot be reached, or the window cannot open.
    pub fn run() -> anyhow::Result<()> {
        let options = eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_title("Displays")
                .with_app_id("vaht-displays")
                .with_inner_size(WINDOW_SIZE),
            ..eframe::NativeOptions::default()
        };
        eframe::run_native(
            "Displays",
            options,
            Box::new(|creation| {
                crate::fonts::install(&creation.egui_ctx);
                let context = creation.egui_ctx.clone();
                let link = VahtLink::connect(move || context.request_repaint())
                    .map_err(|error| format!("vaht cannot be reached: {error}"))?;
                link.send(Command::Reload);
                Ok(Box::new(Self::new(link)))
            }),
        )
        .map_err(|error| anyhow::anyhow!("the displays window failed: {error}"))
    }
}

impl<L: Link> DisplaysApp<L> {
    /// Returns a window on `link`, which has not told it anything yet.
    pub fn new(link: L) -> Self {
        Self {
            link,
            displays: Displays::default(),
            canvas: Canvas::default(),
            monitor: None,
            sinks: Vec::new(),
            naming: None,
            is_deleting: false,
            problem: None,
        }
    }

    /// Takes what vaht has sent.
    fn take_updates(&mut self) {
        while let Some(update) = self.link.receive() {
            match update {
                Update::Reading {
                    outputs,
                    profiles,
                    sinks,
                } => {
                    self.displays.read_outputs(&outputs);
                    self.displays.read_profiles(profiles);
                    match sinks {
                        Ok(sinks) => self.sinks = sinks,
                        Err(why) => self.problem = Some(why),
                    }
                    let arrangement = self.displays.arrangement();
                    if self
                        .monitor
                        .as_deref()
                        .is_none_or(|connector| arrangement.monitor(connector).is_none())
                    {
                        self.monitor = arrangement
                            .monitors()
                            .iter()
                            .find(|monitor| monitor.setup.is_primary)
                            .map(|monitor| monitor.connector().to_owned());
                    }
                }
                Update::Tried => self.displays.tried(Instant::now()),
                Update::Refused(why) | Update::Disconnected(why) => self.problem = Some(why),
            }
        }
    }

    /// Sends `command`, forgetting the last problem.
    fn send(&mut self, command: Command) {
        self.problem = None;
        self.link.send(command);
    }

    /// Sends the edit `edit`, if there is one.
    fn edit(&mut self, edit: Option<ProfileEdit>) {
        if let Some(edit) = edit {
            self.send(Command::Edit(edit));
        }
    }

    /// Draws the window in `ui`, after taking what vaht has sent.
    pub fn show(&mut self, ui: &mut Ui) {
        self.take_updates();
        egui::Panel::bottom("actions").show(ui, |ui| self.actions(ui));
        egui::Panel::left("profiles")
            .default_size(220.0)
            .show(ui, |ui| self.profiles(ui));
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    self.monitors(ui);
                    ui.separator();
                    self.profile(ui);
                });
        });
    }

    /// Returns whether something tried waits to be kept.
    fn is_waiting(&self) -> bool {
        self.displays.seconds_to_keep(Instant::now()).is_some()
    }

    /// Draws the buttons along the bottom.
    fn actions(&mut self, ui: &mut Ui) {
        if let Some(problem) = &self.problem {
            ui.colored_label(ui.visuals().error_fg_color, problem);
        }
        if let Some(seconds) = self.displays.seconds_to_keep(Instant::now()) {
            // The count shows though nothing else happens.
            ui.ctx().request_repaint_after(Duration::from_millis(250));
            ui.horizontal(|ui| {
                ui.strong(format!("Keep this arrangement? Going back in {seconds} s"));
                if ui.button("Keep").clicked() {
                    self.displays.settled();
                    self.send(Command::Keep);
                }
                if ui.button("Go back").clicked() {
                    self.displays.settled();
                    self.send(Command::Revert);
                }
            });
            return;
        }
        ui.horizontal(|ui| {
            let is_arranged = self.displays.is_arranged();
            if ui
                .add_enabled(is_arranged, egui::Button::new("Reset"))
                .on_hover_text("Show the monitors as they are")
                .clicked()
            {
                self.displays.reset_arrangement();
            }
            if ui
                .add_enabled(is_arranged, egui::Button::new("Apply"))
                .clicked()
            {
                let arrangement = self.displays.arrangement().request();
                self.send(Command::Arrange(arrangement));
            }
            let save = self.displays.save();
            let label = self.displays.selected_profile().map_or_else(
                || "Save".to_owned(),
                |profile| format!("Save to \"{}\"", profile.name),
            );
            if ui
                .add_enabled(save.is_some() && !is_arranged, egui::Button::new(label))
                .on_disabled_hover_text("Apply the arrangement first, or select a profile")
                .clicked()
            {
                self.edit(save);
            }
            if self.displays.has_unsaved_fields() {
                ui.weak("The profile has changes not saved.");
            }
        });
    }
}

impl<L: Link> eframe::App for DisplaysApp<L> {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.show(ui);
    }
}

#[cfg(test)]
mod tests;
