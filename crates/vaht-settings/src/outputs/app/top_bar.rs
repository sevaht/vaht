//! The bar along the top.
//!
//! The profile being edited, chosen from a list, the button that applies it
//! (Apply profile), and the menu that makes, renames, deletes and moves
//! profiles; and the box a profile's name is typed into.

use eframe::egui::{self, Ui};
use vaht_settings_model::outputs::{CycleStep, NewSettings};

use super::{Naming, OutputsApp};
use crate::keyboard::ListItems;
use crate::outputs::link::{Command, Link};

/// How wide the list of profiles is, in points: room for a name and what is
/// said of it.
const PROFILE_LIST_WIDTH: f32 = 260.0;

/// What the list calls the outputs as they are, when no profile is in use.
const CURRENT_OUTPUTS: &str = "Current outputs";

impl<L: Link> OutputsApp<L> {
    /// Draws the bar along the top.
    pub(super) fn top_bar(&mut self, ui: &mut Ui) {
        let selected = self
            .window
            .selected_profile()
            .map(|profile| profile.name.clone());
        ui.horizontal_wrapped(|ui| {
            let label = ui.label("Profile:");
            self.profile_list(ui, selected.as_deref())
                .labelled_by(label.id);
            if selected.is_some()
                && ui
                    .add_enabled(
                        self.window.applicable().is_some(),
                        egui::Button::new("Apply profile"),
                    )
                    .on_hover_text("Sets the outputs up as the profile says")
                    .on_disabled_hover_text(
                        "It is in use already, or an output it needs is not connected",
                    )
                    .clicked()
            {
                self.apply_selected();
            }
            self.profile_menu(ui, selected.as_deref());
        });
        if !self.window.edits_live() {
            ui.weak(
                "Not in use: the picture shows the outputs as this profile sets them up. \
                 Changes are saved to the profile; your outputs stay as they are.",
            );
        }
        if matches!(
            self.naming,
            Some(Naming::Rename(_) | Naming::New(_, NewSettings::Default))
        ) {
            ui.horizontal(|ui| self.naming_row(ui));
        }
        if self.is_deleting
            && let Some(name) = selected
        {
            ui.horizontal(|ui| {
                if ui.button(format!("Really delete \"{name}\"")).clicked() {
                    self.is_deleting = false;
                    let edit = self.window.delete();
                    self.edit(edit);
                }
                let cancel = ui.button("Cancel");
                // The safe answer, for a press too many.
                crate::keyboard::start_at(ui, &cancel, "deleting");
                if cancel.clicked() || ui.input(|input| input.key_pressed(egui::Key::Escape)) {
                    self.is_deleting = false;
                }
            });
        }
    }

    /// Returns what the list calls the profile `name`, or the outputs as they
    /// are for none.
    fn profile_title(&self, name: Option<&str>) -> String {
        let Some(profile) = name.and_then(|name| {
            self.window
                .profiles()
                .iter()
                .find(|profile| profile.name == name)
        }) else {
            return CURRENT_OUTPUTS.to_owned();
        };
        let mut title = profile.name.clone();
        if profile.is_applied {
            title.push_str(" (in use)");
        } else if !profile.missing.is_empty() {
            title = format!("{title} (needs {})", profile.missing.join(", "));
        }
        if !profile.fields.is_cycled {
            title.push_str(" (not cycled)");
        }
        title
    }

    /// Draws the list the profile to edit is chosen from, `selected` being the
    /// one now.
    ///
    /// Choosing one shows it, and applies nothing. The outputs as they are are
    /// offered while no profile is in use.
    fn profile_list(&mut self, ui: &mut Ui, selected: Option<&str>) -> egui::Response {
        let mut chosen: Option<Option<String>> = None;
        let names: Vec<String> = self
            .window
            .profiles()
            .iter()
            .map(|profile| profile.name.clone())
            .collect();
        let is_one_in_use = self
            .window
            .profiles()
            .iter()
            .any(|profile| profile.is_applied);
        let response = ListItems::drop_down(
            ui,
            egui::ComboBox::from_id_salt("profile")
                .selected_text(self.profile_title(selected))
                .width(PROFILE_LIST_WIDTH),
            |ui, items| {
                if !is_one_in_use
                    && items
                        .entry(ui, selected.is_none(), CURRENT_OUTPUTS)
                        .clicked()
                {
                    chosen = Some(None);
                }
                for name in &names {
                    let is_selected = selected == Some(name.as_str());
                    if items
                        .entry(ui, is_selected, self.profile_title(Some(name)))
                        .clicked()
                    {
                        chosen = Some(Some(name.clone()));
                    }
                }
            },
        );
        if let Some(name) = chosen
            && name.as_deref() != selected
        {
            self.naming = None;
            self.is_deleting = false;
            self.wallpaper.forget_draft();
            match name {
                Some(name) => self.window.select(&name),
                None => self.window.select_live(),
            }
        }
        response
    }

    /// Draws the menu that makes, renames, deletes and moves profiles, those
    /// for one acting on `selected`.
    fn profile_menu(&mut self, ui: &mut Ui, selected: Option<&str>) {
        let has_selection = selected.is_some();
        let is_pending = self.is_to_apply() || self.is_waiting();
        ListItems::menu(ui, "Profiles…", |ui, items| {
            if items
                .add_button(ui.add_enabled(!is_pending, egui::Button::new("New profile…")))
                .on_hover_text(
                    "Saves the outputs as they are as a new profile: in the cycle, \
                     applying itself, with no audio",
                )
                .on_disabled_hover_text("Apply the arrangement first")
                .clicked()
            {
                self.naming = Some(Naming::New(String::new(), NewSettings::Default));
            }
            if items
                .add_button(ui.add_enabled(has_selection, egui::Button::new("Rename…")))
                .clicked()
            {
                self.naming = selected.map(|name| Naming::Rename(name.to_owned()));
            }
            if items
                .add_button(ui.add_enabled(has_selection, egui::Button::new("Delete")))
                .clicked()
            {
                self.is_deleting = true;
            }
            ui.separator();
            for (label, step) in [
                ("Move earlier in the cycle", CycleStep::Earlier),
                ("Move later in the cycle", CycleStep::Later),
            ] {
                let edit = self.window.move_selected(step);
                if items
                    .add_button(ui.add_enabled(edit.is_some(), egui::Button::new(label)))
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
        crate::keyboard::start_at(ui, &response, "naming");
        let is_free = self.window.is_free_name(name);
        let is_entered =
            response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
        let is_cancelled = ui.input(|input| input.key_pressed(egui::Key::Escape));
        let is_pending = self.is_to_apply() || self.is_waiting();
        let can_create = is_free && !(is_new && is_pending);
        let button = ui.add_enabled(
            can_create,
            egui::Button::new(if is_new { "Save" } else { "OK" }),
        );
        let cancel = ui.button("Cancel");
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
