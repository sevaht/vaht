//! The list of profiles beside the monitors, and what changes it.

use eframe::egui::{self, Ui};
use vaht_settings_model::displays::CycleStep;

use super::{DisplaysApp, Naming};
use crate::displays::link::{Command, Link};

impl<L: Link> DisplaysApp<L> {
    /// Draws the list of profiles and what changes it.
    pub(super) fn profiles(&mut self, ui: &mut Ui) {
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
            for (label, step) in [
                ("Move up", CycleStep::Earlier),
                ("Move down", CycleStep::Later),
            ] {
                let edit = self.displays.move_selected(step);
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
}
