//! The window itself: the profiles beside the picture of the monitors, what
//! can be set of the monitor and profile selected, and along the bottom the
//! buttons that try, keep and save.

use std::time::{Duration, Instant};

use eframe::egui::{self, Ui};
use vaht_audio::{Sink, select};
use vaht_ipc::{ModeDescription, OutputTransform, ProfileEdit, ProfileFields};
use vaht_settings_model::displays::{Displays, Monitor};

use super::canvas::{Canvas, Gesture};
use super::link::{Command, Link, Update, VahtLink};

/// The size the window opens at, in points.
const WINDOW_SIZE: [f32; 2] = [920.0, 720.0];

/// The scales offered, besides the one a monitor has.
const SCALES: [f64; 5] = [1.0, 1.25, 1.5, 1.75, 2.0];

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

    /// Draws the list of profiles and what changes it.
    fn profiles(&mut self, ui: &mut Ui) {
        ui.heading("Profiles");
        let selected = self
            .displays
            .selected_profile()
            .map(|profile| profile.name.clone());
        let mut clicked = None;
        for profile in self.displays.profiles() {
            let mut label = profile.name.clone();
            if !profile.fields.is_cycled {
                label.push_str("  (not cycled)");
            }
            if !profile.missing.is_empty() {
                label = format!("{label}  (needs {})", profile.missing.join(", "));
            }
            let mut text = egui::RichText::new(label);
            if profile.is_applied {
                text = text.strong();
            } else if !profile.missing.is_empty() {
                text = text.weak();
            }
            let is_selected = selected.as_deref() == Some(profile.name.as_str());
            if ui.selectable_label(is_selected, text).clicked() {
                clicked = Some(profile.name.clone());
            }
        }
        if let Some(name) = clicked {
            self.naming = None;
            self.is_deleting = false;
            if self.displays.select(&name) {
                self.send(Command::Apply(name));
            }
        }
        ui.separator();
        let has_selection = selected.is_some();
        ui.horizontal_wrapped(|ui| {
            if ui.button("New").clicked() {
                self.naming = Some(Naming::New(String::new()));
            }
            if ui
                .add_enabled(has_selection, egui::Button::new("Rename"))
                .clicked()
            {
                self.naming = selected.clone().map(Naming::Rename);
            }
            if ui
                .add_enabled(has_selection, egui::Button::new("Delete"))
                .clicked()
            {
                self.is_deleting = true;
            }
            for (label, is_earlier) in [("Move up", true), ("Move down", false)] {
                let edit = self.displays.move_selected(is_earlier);
                if ui
                    .add_enabled(edit.is_some(), egui::Button::new(label))
                    .clicked()
                {
                    self.edit(edit);
                }
            }
        });
        self.naming_row(ui);
        if self.is_deleting
            && let Some(name) = selected
            && ui.button(format!("Really delete {name}")).clicked()
        {
            self.is_deleting = false;
            let edit = self.displays.delete();
            self.edit(edit);
        }
    }

    /// Draws the box a name is typed into, if one is being typed.
    fn naming_row(&mut self, ui: &mut Ui) {
        let Some(mut naming) = self.naming.take() else {
            return;
        };
        let (is_new, name) = match &mut naming {
            Naming::New(name) => (true, name),
            Naming::Rename(name) => (false, name),
        };
        let label = ui.label(if is_new {
            "Name of the new profile"
        } else {
            "New name"
        });
        let response = ui.text_edit_singleline(name).labelled_by(label.id);
        let is_free = self.displays.is_free_name(name);
        let is_entered =
            response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
        let is_pending = self.displays.is_arranged() || self.is_waiting();
        let can_create = is_free && !(is_new && is_pending);
        let button = ui.add_enabled(
            can_create,
            egui::Button::new(if is_new { "Create" } else { "OK" }),
        );
        if can_create && (button.clicked() || is_entered) {
            let edit = if is_new {
                self.displays.save_new(name)
            } else {
                self.displays.rename(name)
            };
            self.edit(edit);
        } else {
            self.naming = Some(naming);
        }
    }

    /// Draws the picture of the monitors and the selected one's settings.
    fn monitors(&mut self, ui: &mut Ui) {
        let gesture = self
            .canvas
            .show(ui, self.displays.arrangement(), self.monitor.as_deref());
        match gesture {
            Some(Gesture::Select(connector)) => self.monitor = Some(connector),
            Some(Gesture::Move(connector, wanted)) => {
                self.displays.arrangement_mut().move_to(&connector, wanted);
            }
            None => {}
        }
        let Some(monitor) = self
            .monitor
            .as_deref()
            .and_then(|connector| self.displays.arrangement().monitor(connector))
            .cloned()
        else {
            return;
        };
        self.monitor_settings(ui, &monitor);
    }

    /// Draws what can be set of `monitor`.
    fn monitor_settings(&mut self, ui: &mut Ui, monitor: &Monitor) {
        let connector = monitor.connector();
        let description = &monitor.description;
        ui.strong(format!(
            "{connector} · {} {}",
            description.make, description.model
        ));
        let arrangement = self.displays.arrangement_mut();
        let setup = &monitor.setup;
        let mut is_enabled = setup.is_enabled;
        if ui.checkbox(&mut is_enabled, "On").changed() {
            arrangement.set_enabled(connector, is_enabled);
        }
        ui.add_enabled_ui(setup.is_enabled, |ui| {
            ui.horizontal(|ui| {
                let label = ui.label("Mode");
                let current = setup.mode.map_or_else(String::new, Self::mode_name);
                egui::ComboBox::from_id_salt("mode")
                    .selected_text(current)
                    .show_ui(ui, |ui| {
                        for &mode in &description.modes {
                            let is_current = setup.mode == Some(mode);
                            if ui
                                .selectable_label(is_current, Self::mode_name(mode))
                                .clicked()
                            {
                                arrangement.set_mode(connector, mode);
                            }
                        }
                    })
                    .response
                    .labelled_by(label.id);
                let label = ui.label("Scale");
                egui::ComboBox::from_id_salt("scale")
                    .selected_text(format!("{}", setup.scale))
                    .show_ui(ui, |ui| {
                        for scale in SCALES {
                            let is_current = (setup.scale - scale).abs() < f64::EPSILON;
                            if ui
                                .selectable_label(is_current, format!("{scale}"))
                                .clicked()
                            {
                                arrangement.set_scale(connector, scale);
                            }
                        }
                    })
                    .response
                    .labelled_by(label.id);
                let label = ui.label("Rotation");
                egui::ComboBox::from_id_salt("rotation")
                    .selected_text(Self::transform_name(setup.transform))
                    .show_ui(ui, |ui| {
                        for transform in OutputTransform::ALL {
                            let is_current = setup.transform == transform;
                            if ui
                                .selectable_label(is_current, Self::transform_name(transform))
                                .clicked()
                            {
                                arrangement.set_transform(connector, transform);
                            }
                        }
                    })
                    .response
                    .labelled_by(label.id);
            });
            if ui.radio(setup.is_primary, "Primary").clicked() {
                arrangement.set_primary(connector);
            }
        });
    }

    /// Draws what can be set of the selected profile, or of a new one.
    fn profile(&mut self, ui: &mut Ui) {
        let (heading, connections) = self.displays.selected_profile().map_or_else(
            || ("A new profile".to_owned(), Vec::new()),
            |profile| {
                (
                    format!("Profile \"{}\"", profile.name),
                    profile.connections.clone(),
                )
            },
        );
        ui.strong(heading);
        let mut fields = self.displays.fields();
        ui.checkbox(&mut fields.is_cycled, "Include in the profile cycle");
        let when = match connections.as_slice() {
            [] => "these monitors are".to_owned(),
            [one] => format!("{one} is"),
            several => format!("{} are", several.join(" and ")),
        };
        ui.checkbox(
            &mut fields.is_automatic,
            format!("Apply automatically when {when} connected"),
        );
        self.audio(ui, &mut fields);
        if fields != self.displays.fields() {
            self.displays.set_fields(fields);
        }
    }

    /// Draws the audio sinks `fields` prefers, and changes them.
    fn audio(&mut self, ui: &mut Ui, fields: &mut ProfileFields) {
        ui.label("Audio, best first:");
        let count = fields.audio.len();
        let mut moved = None;
        let mut removed = None;
        for (index, pattern) in fields.audio.iter_mut().enumerate() {
            let matched = select::rule(pattern)
                .ok()
                .map(|rule| self.sinks.iter().find(|sink| rule.is_match(&sink.name)));
            let (says, matched) = match matched {
                None => ("not a pattern".to_owned(), None),
                Some(None) => ("matches nothing now".to_owned(), None),
                Some(Some(sink)) => (sink.description.clone(), Some(sink.name.clone())),
            };
            ui.horizontal(|ui| {
                let number = ui.label(format!("{}.", index + 1));
                ui.add(egui::TextEdit::singleline(pattern).desired_width(320.0))
                    .labelled_by(number.id);
                if ui.add_enabled(index > 0, egui::Button::new("Up")).clicked() {
                    moved = Some(index - 1);
                }
                if ui
                    .add_enabled(index + 1 < count, egui::Button::new("Down"))
                    .clicked()
                {
                    moved = Some(index);
                }
                if ui.button("Remove").clicked() {
                    removed = Some(index);
                }
                if ui
                    .add_enabled(matched.is_some(), egui::Button::new("Use now"))
                    .clicked()
                    && let Some(name) = matched
                {
                    self.send(Command::UseSink(name));
                }
            });
            ui.indent(index, |ui| ui.weak(says));
        }
        if let Some(index) = moved {
            fields.audio.swap(index, index + 1);
        }
        if let Some(index) = removed {
            fields.audio.remove(index);
        }
        ui.menu_button("Add sink", |ui| {
            if self.sinks.is_empty() {
                ui.label("No sinks were found.");
            }
            for sink in &self.sinks {
                ui.menu_button(&sink.description, |ui| {
                    if ui.button("Any device of this kind").clicked() {
                        fields.audio.push(sink.kind_pattern());
                        ui.close();
                    }
                    if ui.button("This device only").clicked() {
                        fields.audio.push(sink.device_pattern());
                        ui.close();
                    }
                });
            }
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

impl<L: Link> DisplaysApp<L> {
    /// Returns how a mode is listed: `1920×1080 @ 60 Hz`.
    fn mode_name(mode: ModeDescription) -> String {
        let refresh = format!("{:.2}", f64::from(mode.refresh_millihertz) / 1000.0);
        let refresh = refresh.trim_end_matches('0').trim_end_matches('.');
        format!("{}×{} @ {refresh} Hz", mode.width, mode.height)
    }

    /// Returns how a turn is listed.
    const fn transform_name(transform: OutputTransform) -> &'static str {
        match transform {
            OutputTransform::Normal => "Normal",
            OutputTransform::Turned90 => "90°",
            OutputTransform::Turned180 => "180°",
            OutputTransform::Turned270 => "270°",
            OutputTransform::Flipped => "Mirrored",
            OutputTransform::Flipped90 => "Mirrored, 90°",
            OutputTransform::Flipped180 => "Mirrored, 180°",
            OutputTransform::Flipped270 => "Mirrored, 270°",
        }
    }
}

#[cfg(test)]
mod tests;
