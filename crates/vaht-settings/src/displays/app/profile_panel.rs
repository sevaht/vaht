//! What can be set of the selected profile: its cycle, whether it applies
//! itself, and its audio sinks.

use eframe::egui::{self, Ui};
use vaht_audio::select;
use vaht_ipc::ProfileFields;

use super::DisplaysApp;
use crate::displays::link::{Command, Link};

/// How wide the box a sink's pattern is written in is, in points.
const PATTERN_WIDTH: f32 = 320.0;

impl<L: Link> DisplaysApp<L> {
    /// Draws what can be set of the selected profile, or of a new one.
    pub(super) fn profile(&mut self, ui: &mut Ui) {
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
                ui.add(egui::TextEdit::singleline(pattern).desired_width(PATTERN_WIDTH))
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
}
