//! The list of profiles beside the monitors, and what changes it; and the
//! box a profile's name is typed into.

use eframe::egui::{self, Ui};
use vaht_settings_model::outputs::{CycleStep, NewSettings};

use super::{Naming, OutputsApp};
use crate::outputs::link::{Command, Link};

impl<L: Link> OutputsApp<L> {
    /// Draws the list of profiles and what changes it.
    pub(super) fn profiles(&mut self, ui: &mut Ui) {
        ui.heading("Profiles");
        let selected = self
            .window
            .selected_profile()
            .map(|profile| profile.name.clone());
        self.profile_list(ui, selected.as_deref());
        ui.separator();
        self.profile_buttons(ui, selected.as_deref());
        if matches!(
            self.naming,
            Some(Naming::Rename(_) | Naming::New(_, NewSettings::Default))
        ) {
            self.naming_row(ui);
        }
        if self.is_deleting
            && let Some(name) = selected
            && ui.button(format!("Really delete {name}")).clicked()
        {
            self.is_deleting = false;
            let edit = self.window.delete();
            self.edit(edit);
        }
    }

    /// Draws the profiles, `selected` marked: a click selects one, a
    /// double-click applies it.
    fn profile_list(&mut self, ui: &mut Ui, selected: Option<&str>) {
        let mut chosen = None;
        let mut is_to_apply = false;
        for profile in self.window.profiles() {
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
            let is_selected = selected == Some(profile.name.as_str());
            let response = ui
                .selectable_label(is_selected, text)
                .on_hover_text("Click to see and change it; double-click to apply it");
            if response.clicked() || response.double_clicked() {
                chosen = Some(profile.name.clone());
                is_to_apply = response.double_clicked();
            }
        }
        if let Some(name) = chosen {
            if selected != Some(name.as_str()) {
                self.naming = None;
                self.is_deleting = false;
            }
            self.window.select(&name);
            if is_to_apply {
                self.apply_selected();
            }
        }
    }

    /// Draws the buttons that make, apply, rename, delete and move profiles,
    /// those for one acting on `selected`.
    fn profile_buttons(&mut self, ui: &mut Ui, selected: Option<&str>) {
        let has_selection = selected.is_some();
        ui.horizontal_wrapped(|ui| {
            let is_pending = self.window.is_arranged() || self.is_waiting();
            if ui
                .add_enabled(!is_pending, egui::Button::new("New profile"))
                .on_hover_text(
                    "Saves the monitors as they are as a new profile: in the cycle, \
                     applying itself, with no audio",
                )
                .on_disabled_hover_text("Apply the arrangement first")
                .clicked()
            {
                self.naming = Some(Naming::New(String::new(), NewSettings::Default));
            }
            if ui
                .add_enabled(
                    self.window.applicable().is_some(),
                    egui::Button::new("Apply profile"),
                )
                .on_disabled_hover_text(
                    "It is applied already, or a monitor it needs is not connected",
                )
                .clicked()
            {
                self.apply_selected();
            }
            if ui
                .add_enabled(has_selection, egui::Button::new("Rename"))
                .clicked()
            {
                self.naming = selected.map(|name| Naming::Rename(name.to_owned()));
            }
            if ui
                .add_enabled(has_selection, egui::Button::new("Delete"))
                .clicked()
            {
                self.is_deleting = true;
            }
            for (label, step) in [
                ("Move up", CycleStep::Earlier),
                ("Move down", CycleStep::Later),
            ] {
                let edit = self.window.move_selected(step);
                if ui
                    .add_enabled(edit.is_some(), egui::Button::new(label))
                    .clicked()
                {
                    self.edit(edit);
                }
            }
        });
    }

    /// Applies the selected profile, if it can be.
    fn apply_selected(&mut self) {
        if let Some(name) = self.window.applicable() {
            let name = name.to_owned();
            self.send(Command::Apply(name));
        }
    }

    /// Draws the box a name is typed into, if one is being typed; Cancel or
    /// Escape puts it away.
    pub(super) fn naming_row(&mut self, ui: &mut Ui) {
        let Some(mut naming) = self.naming.take() else {
            return;
        };
        let (new_settings, name) = match &mut naming {
            Naming::New(name, settings) => (Some(*settings), name),
            Naming::Rename(name) => (None, name),
        };
        let is_new = new_settings.is_some();
        let label = ui.label(if is_new {
            "Name of the new profile"
        } else {
            "New name"
        });
        let response = ui.text_edit_singleline(name).labelled_by(label.id);
        let is_free = self.window.is_free_name(name);
        let is_entered =
            response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
        let is_cancelled = ui.input(|input| input.key_pressed(egui::Key::Escape));
        let is_pending = self.window.is_arranged() || self.is_waiting();
        let can_create = is_free && !(is_new && is_pending);
        let (button, cancel) = ui
            .horizontal(|ui| {
                let button = ui.add_enabled(
                    can_create,
                    egui::Button::new(if is_new { "Save" } else { "OK" }),
                );
                (button, ui.button("Cancel"))
            })
            .inner;
        if cancel.clicked() || is_cancelled {
            return;
        }
        if can_create && (button.clicked() || is_entered) {
            let edit = match new_settings {
                Some(settings) => self.window.save_new(name, settings),
                None => self.window.rename(name),
            };
            self.edit(edit);
        } else {
            self.naming = Some(naming);
        }
    }
}
