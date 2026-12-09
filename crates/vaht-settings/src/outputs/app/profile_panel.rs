//! What can be set of the selected profile: its cycle, whether it applies
//! itself, and its audio sinks.

use eframe::egui::{self, Ui};
use vaht_audio::{PatternChoice, Sink, pattern, select};
use vaht_ipc::ProfileFields;

use super::OutputsApp;
use super::look_summary::LookSummary;
use super::wallpaper_summary::WallpaperSummary;
use crate::outputs::link::{Command, Link};

/// How wide the box a sink's pattern is written in is, in points.
const PATTERN_WIDTH: f32 = 320.0;

/// What a pattern finds among the sinks there are.
struct PatternFinds {
    /// What to say of it.
    says: String,
    /// The sink it would get now.
    picked: Option<String>,
    /// Whether it finds exactly one, as a pattern should.
    is_one: bool,
}

impl PatternFinds {
    /// Returns what `pattern` finds among `sinks`.
    fn of(pattern: &str, sinks: &[Sink]) -> Self {
        if pattern.trim().is_empty() {
            return Self {
                says: "type a regular expression; a blank line is not saved".to_owned(),
                picked: None,
                is_one: false,
            };
        }
        let Ok(found) = select::matching(sinks, pattern) else {
            return Self {
                says: "not a valid regular expression".to_owned(),
                picked: None,
                is_one: false,
            };
        };
        let says = match found.as_slice() {
            [] => "matches no device now".to_owned(),
            [one] => format!("matches {}", one.description),
            several => format!(
                "matches {} devices, and the first is used: {}",
                several.len(),
                several
                    .iter()
                    .map(|sink| sink.description.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        };
        Self {
            says,
            picked: found.first().map(|sink| sink.name.clone()),
            is_one: found.len() == 1,
        }
    }
}

impl<L: Link> OutputsApp<L> {
    /// Draws the menu item that adds `choice` to `audio`, saying how many of
    /// `sinks` it finds.
    fn choice_button(ui: &mut Ui, sinks: &[Sink], choice: PatternChoice, audio: &mut Vec<String>) {
        let found = select::matching(sinks, &choice.pattern).map_or(0, |found| found.len());
        let label = format!("{} ({found} connected now)", choice.label);
        if ui
            .button(label)
            .on_hover_text(format!("Adds the pattern {}", choice.pattern))
            .clicked()
        {
            audio.push(choice.pattern);
            ui.close();
        }
    }

    /// Draws what can be set of the selected profile, or of a new one.
    pub(super) fn profile(&mut self, ui: &mut Ui) {
        let (heading, connections) = self.window.selected_profile().map_or_else(
            || ("A new profile".to_owned(), Vec::new()),
            |profile| {
                (
                    format!("Profile \"{}\"", profile.name),
                    profile.connections.clone(),
                )
            },
        );
        ui.strong(heading);
        if self.window.selected_profile().is_some() && !self.window.saves_arrangement() {
            ui.weak(
                "Not applied: the outputs above are as they are now, not as this profile \
                 arranges them. Apply it to see and change its arrangement.",
            );
        }
        let mut fields = self.window.fields();
        ui.checkbox(&mut fields.is_cycled, "Include in the profile cycle");
        let when = match connections.as_slice() {
            [] => "these outputs are".to_owned(),
            [one] => format!("{one} is"),
            several => format!("{} are", several.join(" and ")),
        };
        ui.checkbox(
            &mut fields.is_automatic,
            format!("Apply automatically when {when} connected"),
        );
        self.audio(ui, &mut fields);
        self.style(ui, &mut fields);
        self.wallpaper(ui, &mut fields);
        if fields != self.window.fields() {
            self.window.set_fields(fields);
        }
    }

    /// Draws which style `fields` gives the outputs, if it gives one, and
    /// changes that: to the one they have now, or none.
    fn style(&self, ui: &mut Ui, fields: &mut ProfileFields) {
        ui.horizontal_wrapped(|ui| {
            let Some(look) = &fields.look else {
                ui.label("Style: not changed");
                if ui
                    .button("Use current style")
                    .on_hover_text("Gives the profile the style the outputs have now")
                    .clicked()
                {
                    fields.look = Some(self.current_look.clone());
                }
                return;
            };
            ui.label(format!("Style: {}", LookSummary(look)));
            if ui
                .add_enabled(
                    *look != self.current_look,
                    egui::Button::new("Update to current style"),
                )
                .on_disabled_hover_text("It is the style the outputs have now")
                .clicked()
            {
                fields.look = Some(self.current_look.clone());
            }
            if ui.button("Remove style").clicked() {
                fields.look = None;
            }
        });
    }

    /// Draws which wallpapers `fields` gives the outputs, if it gives any, and
    /// changes that: to the ones they have now, or none.
    fn wallpaper(&self, ui: &mut Ui, fields: &mut ProfileFields) {
        ui.horizontal_wrapped(|ui| {
            let Some(wallpaper) = &fields.wallpaper else {
                ui.label("Wallpaper: not changed");
                if ui
                    .button("Use current wallpaper")
                    .on_hover_text("Gives the profile the wallpapers the outputs have now")
                    .clicked()
                {
                    fields.wallpaper = Some(self.current_wallpaper.clone());
                }
                return;
            };
            ui.label(format!("Wallpaper: {}", WallpaperSummary(wallpaper)));
            if ui
                .add_enabled(
                    *wallpaper != self.current_wallpaper,
                    egui::Button::new("Update to current wallpaper"),
                )
                .on_disabled_hover_text("They are the wallpapers the outputs have now")
                .clicked()
            {
                fields.wallpaper = Some(self.current_wallpaper.clone());
            }
            if ui.button("Remove wallpaper").clicked() {
                fields.wallpaper = None;
            }
        });
    }

    /// Draws the audio sinks `fields` prefers, and changes them.
    fn audio(&mut self, ui: &mut Ui, fields: &mut ProfileFields) {
        ui.label("Audio, best first:");
        ui.weak(
            "Each line is a regular expression, matched against the start of a device's name. \
             The first line that finds a device picks it.",
        );
        let count = fields.audio.len();
        let mut moved = None;
        let mut removed = None;
        for (index, pattern) in fields.audio.iter_mut().enumerate() {
            let found = PatternFinds::of(pattern, &self.sinks);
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
                    .add_enabled(found.picked.is_some(), egui::Button::new("Use now"))
                    .clicked()
                    && let Some(name) = found.picked.clone()
                {
                    self.send(Command::UseSink(name));
                }
            });
            ui.indent(index, |ui| {
                if found.is_one {
                    ui.weak(&found.says);
                } else {
                    ui.colored_label(ui.visuals().error_fg_color, &found.says);
                }
            });
        }
        if let Some(index) = moved {
            fields.audio.swap(index, index + 1);
        }
        if let Some(index) = removed {
            fields.audio.remove(index);
        }
        ui.menu_button("Add sink", |ui| {
            let sinks = &self.sinks;
            for choice in pattern::general_choices() {
                Self::choice_button(ui, sinks, choice, &mut fields.audio);
            }
            ui.separator();
            ui.weak("Connected now:");
            if sinks.is_empty() {
                ui.weak("none were found");
            }
            for sink in sinks {
                ui.menu_button(&sink.description, |ui| {
                    for choice in sink.pattern_choices() {
                        Self::choice_button(ui, sinks, choice, &mut fields.audio);
                    }
                });
            }
            ui.separator();
            if ui
                .button("Type a pattern")
                .on_hover_text("Adds an empty line, for a regular expression of your own")
                .clicked()
            {
                fields.audio.push(String::new());
                ui.close();
            }
        });
    }
}
