//! The window itself: the profiles beside the picture of the outputs, what
//! can be set of the output and profile selected, and along the bottom the
//! buttons that try, keep and save.

use std::time::{Duration, Instant};

use eframe::egui::{self, Ui};
use vaht_audio::Sink;
use vaht_ipc::{Look, ProfileEdit, Wallpapers};
use vaht_settings_model::outputs::{NewSettings, OutputsWindow, Unsaved};

use super::canvas::Canvas;
use super::link::{Command, Link, Update, VahtLink};

mod look_summary;
mod output_panel;
mod profile_panel;
mod sidebar;
mod spinner;
mod wallpaper_summary;

/// The room between the question to keep and its buttons, in points.
const PROMPT_GAP: f32 = 8.0;

/// The size the window opens at, in points.
const WINDOW_SIZE: [f32; 2] = [920.0, 760.0];

/// A name being typed.
#[derive(Debug, Clone)]
enum Naming {
    /// For a new profile: along the bottom for a copy of what is shown, in
    /// the sidebar for one with default settings.
    New(String, NewSettings),
    /// For the selected one, in the sidebar.
    Rename(String),
}

/// The Outputs window.
#[derive(Debug)]
pub struct OutputsApp<L: Link> {
    /// The line to vaht.
    link: L,
    /// What is shown and what is changed.
    window: OutputsWindow,
    /// The picture of the outputs.
    canvas: Canvas,
    /// The output whose settings show, by connector.
    output: Option<String>,
    /// The audio sinks there are.
    sinks: Vec<Sink>,
    /// How the outputs look now, which a profile can be given.
    current_look: Look,
    /// The wallpapers now, which a profile can be given.
    current_wallpaper: Box<Wallpapers>,
    /// The name being typed, if one is.
    naming: Option<Naming>,
    /// Whether Delete was pressed and waits to be meant.
    is_deleting: bool,
    /// What went wrong last, if anything did.
    problem: Option<String>,
}

impl OutputsApp<VahtLink> {
    /// Opens the window on the vaht this runs under, and runs until it is
    /// closed.
    ///
    /// # Errors
    ///
    /// Returns why vaht cannot be reached, or the window cannot open.
    pub fn run() -> anyhow::Result<()> {
        let options = eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_title("Outputs")
                .with_app_id("vaht-outputs")
                .with_inner_size(WINDOW_SIZE),
            ..eframe::NativeOptions::default()
        };
        eframe::run_native(
            "Outputs",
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
        .map_err(|error| anyhow::anyhow!("the Outputs window failed: {error}"))
    }
}

impl<L: Link> OutputsApp<L> {
    /// Returns a window on `link`, which has not told it anything yet.
    pub fn new(link: L) -> Self {
        Self {
            link,
            window: OutputsWindow::default(),
            canvas: Canvas::default(),
            output: None,
            sinks: Vec::new(),
            current_look: Look::default(),
            current_wallpaper: Box::default(),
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
                    current_look,
                    current_wallpaper,
                    general_wallpaper,
                    sinks,
                } => {
                    self.current_look = current_look;
                    self.window.read_wallpapers(
                        (*current_wallpaper).clone(),
                        *general_wallpaper,
                        false,
                    );
                    self.current_wallpaper = current_wallpaper;
                    self.window.read_outputs(&outputs);
                    self.window.read_profiles(profiles);
                    match sinks {
                        Ok(sinks) => self.sinks = sinks,
                        Err(why) => self.problem = Some(why),
                    }
                    let arrangement = self.window.arrangement();
                    if self
                        .output
                        .as_deref()
                        .is_none_or(|connector| arrangement.output(connector).is_none())
                    {
                        self.output = arrangement
                            .outputs()
                            .iter()
                            .find(|output| output.setup.is_primary)
                            .map(|output| output.connector().to_owned());
                    }
                }
                Update::Tried => self.window.tried(Instant::now()),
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
                    self.outputs(ui);
                    ui.separator();
                    self.profile(ui);
                });
        });
        self.keep_or_go_back(ui);
    }

    /// Asks, over the whole window, whether to keep what was tried, while
    /// vaht waits to be told; Escape goes back.
    fn keep_or_go_back(&mut self, ui: &Ui) {
        let Some(seconds) = self.window.seconds_to_keep(Instant::now()) else {
            return;
        };
        // The count shows though nothing else happens.
        ui.ctx().request_repaint_after(Duration::from_millis(250));
        let modal = egui::Modal::new(egui::Id::unique("keep or go back")).show(ui.ctx(), |ui| {
            ui.heading("Keep these output settings?");
            ui.label(format!(
                "The outputs go back to how they were in {seconds} s."
            ));
            ui.add_space(PROMPT_GAP);
            ui.horizontal(|ui| {
                if ui.button("Keep").clicked() {
                    Some(Command::Keep)
                } else if ui.button("Go back").clicked() {
                    Some(Command::Revert)
                } else {
                    None
                }
            })
            .inner
        });
        let is_escaped = ui.input(|input| input.key_pressed(egui::Key::Escape));
        let answer = modal.inner.or(is_escaped.then_some(Command::Revert));
        if let Some(command) = answer {
            self.window.settled();
            self.send(command);
        }
    }

    /// Returns whether something tried waits to be kept.
    fn is_waiting(&self) -> bool {
        self.window.seconds_to_keep(Instant::now()).is_some()
    }

    /// Draws the buttons along the bottom.
    fn actions(&mut self, ui: &mut Ui) {
        if let Some(problem) = &self.problem {
            ui.colored_label(ui.visuals().error_fg_color, problem);
        }
        ui.horizontal(|ui| {
            let edits_live = self.window.edits_live();
            // A layout tried waits to be applied; a profile's is saved.
            let is_to_apply = edits_live && self.window.is_arranged();
            if ui
                .add_enabled(self.window.is_arranged(), egui::Button::new("Reset"))
                .on_hover_text("Show the outputs as they were")
                .clicked()
            {
                self.window.reset_arrangement();
            }
            if edits_live
                && ui
                    .add_enabled(is_to_apply, egui::Button::new("Apply"))
                    .clicked()
            {
                let arrangement = self.window.arrangement().request();
                self.send(Command::Arrange(arrangement));
            }
            let saving = self.window.save();
            let (label, hover) = match self.window.selected_profile() {
                None => ("Save".to_owned(), ""),
                Some(profile) if edits_live => (
                    format!("Save to \"{}\"", profile.name),
                    "Saves the outputs as they are and these settings",
                ),
                Some(profile) => (
                    format!("Save to \"{}\"", profile.name),
                    "Saves the profile as shown; the outputs stay as they are",
                ),
            };
            if ui
                .add_enabled(
                    saving.edit.is_some() && !is_to_apply,
                    egui::Button::new(label),
                )
                .on_hover_text(hover)
                .on_disabled_hover_text("Apply the arrangement first, or select a profile")
                .clicked()
            {
                self.edit(saving.edit);
            }
            if ui
                .add_enabled(!is_to_apply, egui::Button::new("Save as new profile…"))
                .on_hover_text("Saves the outputs shown and these settings under a new name")
                .on_disabled_hover_text("Apply the arrangement first")
                .clicked()
            {
                self.naming = Some(Naming::New(String::new(), NewSettings::Shown));
            }
            if self
                .window
                .unsaved()
                .iter()
                .any(|unsaved| *unsaved != Unsaved::Layout || !edits_live)
            {
                ui.weak("The profile has changes not saved.");
            }
        });
        if matches!(self.naming, Some(Naming::New(_, NewSettings::Shown))) {
            ui.horizontal(|ui| self.naming_row(ui));
        }
    }
}

impl<L: Link> eframe::App for OutputsApp<L> {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.show(ui);
    }
}

#[cfg(test)]
mod tests;
