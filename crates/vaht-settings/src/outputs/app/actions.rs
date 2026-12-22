//! The bar along the bottom: what is not saved, and the buttons.
//!
//! They apply the layout, revert, save, and save as a new profile. Revert and
//! Save are offered together, while something is not saved.

use eframe::egui::{self, Ui};
use vaht_settings_model::outputs::{NewSettings, Saving, Unsaved};

use super::{Naming, OutputsApp};
use crate::outputs::link::{Command, Link};

impl<L: Link> OutputsApp<L> {
    /// Returns whether the outputs are arranged otherwise than they are, and
    /// wait to be applied before anything is saved.
    pub(super) fn is_to_apply(&self) -> bool {
        self.window.edits_live() && self.window.is_arranged()
    }

    /// Returns what `unsaved` says, as the bar lists it: `layout, wallpaper`.
    pub(super) fn unsaved_list(unsaved: &[Unsaved]) -> String {
        unsaved
            .iter()
            .map(|unsaved| match unsaved {
                Unsaved::Layout => "layout",
                Unsaved::Profile => "profile settings",
                Unsaved::Style => "style",
                Unsaved::Wallpaper => "wallpaper",
                Unsaved::Interface => "interface",
            })
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// Draws the button that saves the outputs shown and these settings
    /// under a new name.
    pub(super) fn save_as_new_button(&mut self, ui: &mut Ui) {
        if ui
            .add_enabled(
                !self.is_to_apply(),
                egui::Button::new("Save as new profile…"),
            )
            .on_hover_text("Saves the outputs shown and these settings under a new name")
            .on_disabled_hover_text("Apply the layout first")
            .clicked()
        {
            self.naming = Some(Naming::New(String::new(), NewSettings::Shown));
        }
    }

    /// Drops every change not saved.
    ///
    /// That is vaht's of the settings, and the outputs set up otherwise than
    /// the profile in use says, by applying it again.
    pub(super) fn revert(&mut self) {
        self.wallpaper.forget_draft();
        let reverting = self.window.revert();
        if reverting.settings {
            self.thumbnails.forget();
            self.send(Command::RevertSettings);
        }
        if let Some(profile) = reverting.profile {
            self.send(Command::Apply(profile));
        }
    }

    /// Returns what the Save button says it writes: the selected profile,
    /// the defaults, or both.
    pub(super) fn save_label(&self, saving: &Saving) -> String {
        match self.window.selected_profile() {
            Some(profile) if saving.profile && saving.settings => {
                format!("Save to \"{}\" and defaults", profile.name)
            }
            Some(profile) if saving.profile || !saving.settings => {
                format!("Save to \"{}\"", profile.name)
            }
            Some(_) | None => "Save defaults".to_owned(),
        }
    }

    /// Returns what the Save button's hover says saving does.
    pub(super) fn save_hover(&self, saving: &Saving) -> String {
        let profile = if !saving.profile {
            None
        } else if self.window.edits_live() {
            Some("Saves the outputs as they are into the profile, with its settings")
        } else {
            Some("Saves the profile as shown; the outputs stay as they are")
        };
        let defaults = saving.settings.then_some(
            "Writes the default style, wallpapers and interface settings, which show already, \
             into settings.toml",
        );
        let said: Vec<&str> = profile.into_iter().chain(defaults).collect();
        if said.is_empty() {
            "Saves what is changed".to_owned()
        } else {
            said.join(". ")
        }
    }

    /// Saves what is changed: the selected profile, if it is, and the
    /// defaults into `settings.toml`, if they are.
    pub(super) fn save(&mut self) {
        let saving = self.window.save();
        if saving.profile {
            self.edit(saving.edit);
        }
        if saving.settings {
            self.send(Command::SaveSettings);
        }
    }

    /// Draws the bar along the bottom.
    pub(super) fn actions(&mut self, ui: &mut Ui) {
        if let Some(problem) = &self.problem {
            ui.colored_label(ui.visuals().error_fg_color, problem);
        }
        let unsaved = self.window.unsaved();
        ui.horizontal_wrapped(|ui| {
            let is_to_apply = self.is_to_apply();
            if self.window.edits_live()
                && ui
                    .add_enabled(is_to_apply, egui::Button::new("Apply layout"))
                    .on_hover_text("Sets the outputs up as shown, to keep or go back from")
                    .clicked()
            {
                let arrangement = self.window.arrangement().request();
                self.send(Command::Arrange(arrangement));
            }
            if ui
                .add_enabled(!unsaved.is_empty(), egui::Button::new("Revert"))
                .on_hover_text("Drops every change not saved")
                .on_disabled_hover_text("Nothing is changed")
                .clicked()
            {
                self.revert();
            }
            let saving = self.window.save();
            let why_not = if saving.has_changes {
                "Apply the layout first"
            } else {
                "Nothing is changed"
            };
            if ui
                .add_enabled(
                    saving.has_changes && !is_to_apply,
                    egui::Button::new(self.save_label(&saving)),
                )
                .on_hover_text(self.save_hover(&saving))
                .on_disabled_hover_text(why_not)
                .clicked()
            {
                self.save();
            }
            self.save_as_new_button(ui);
            if !unsaved.is_empty() {
                ui.weak(format!("Not saved: {}", Self::unsaved_list(&unsaved)));
            }
        });
        if matches!(self.naming, Some(Naming::New(_, NewSettings::Shown))) {
            ui.horizontal(|ui| self.naming_row(ui));
        }
    }
}
