//! What can be set of the selected profile: its cycle, whether it applies
//! itself, and its audio sinks.

use eframe::egui::{self, Color32, Ui, Vec2};
use vaht_audio::{PatternChoice, Sink, pattern, select};
use vaht_ipc::ProfileFields;
use vaht_settings_model::outputs::summary::{self, Piece, SummaryLine};
use vaht_settings_model::outputs::{AutoApply, Outranking, OwnWallpaper};

use super::OutputsApp;
use crate::outputs::link::{Command, Link};

/// How vaht picks the profile that applies by itself, for a person.
const AUTO_APPLY_RULE: &str = "When outputs are connected or vaht starts, the profile whose ticked \
     outputs are all connected applies by itself; if several are, the one ticking the most, \
     and on a tie the one listed first.";

/// The room above each of the tab's parts, in points.
const SECTION_SPACE: f32 = 8.0;

/// How wide and high a color's square is, in points.
const SWATCH_SIZE: f32 = 12.0;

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

    /// Draws the Profile tab: what can be set of the selected profile.
    pub(super) fn profile_tab(&mut self, ui: &mut Ui) {
        let Some(profile) = self.window.selected_profile() else {
            ui.label("No profile is in use.");
            ui.weak(
                "A profile remembers how the outputs are set up, and can carry the audio \
                 device, style and wallpapers to use with them.",
            );
            self.save_as_new_button(ui);
            return;
        };
        ui.strong(format!("Profile \"{}\"", profile.name));
        let mut fields = self.window.fields();
        ui.checkbox(&mut fields.is_cycled, "Include in the profile cycle");
        self.connections(ui, &mut fields);
        self.audio(ui, &mut fields);
        self.style(ui, &mut fields);
        if fields != self.window.fields() {
            self.window.set_fields(fields);
        }
        self.own_wallpaper(ui);
    }

    /// Draws the outputs whose being connected applies the profile by itself,
    /// each to tick, and whether it would apply now.
    fn connections(&self, ui: &mut Ui, fields: &mut ProfileFields) {
        ui.label("Applies by itself when these are connected:")
            .on_hover_text(AUTO_APPLY_RULE);
        ui.horizontal_wrapped(|ui| {
            for name in self.window.connection_choices() {
                let was_listed = fields.when_connected.contains(&name);
                let mut is_listed = was_listed;
                ui.checkbox(&mut is_listed, &name)
                    .on_hover_text(AUTO_APPLY_RULE);
                if is_listed && !was_listed {
                    fields.when_connected.push(name);
                } else if was_listed && !is_listed {
                    fields.when_connected.retain(|listed| *listed != name);
                }
            }
        });
        let note = match self.window.auto_apply() {
            None | Some(AutoApply::WhenAsked) => {
                "With none ticked, it is applied only when chosen.".to_owned()
            }
            Some(AutoApply::NotConnected) => "Not every output ticked is connected now.".to_owned(),
            Some(AutoApply::Applies) => {
                "With the outputs connected now, it applies by itself.".to_owned()
            }
            Some(AutoApply::Outranked { by, reason }) => {
                let why = match reason {
                    Outranking::ListsMore => "it lists more outputs",
                    Outranking::WrittenFirst => "it lists as many and comes first",
                };
                format!(
                    "With the outputs connected now, \"{by}\" applies by itself instead: {why}."
                )
            }
        };
        ui.weak(note);
    }

    /// Draws the style `fields` carries, a line for each choice, and changes
    /// it: to the style the outputs have now, or none.
    fn style(&self, ui: &mut Ui, fields: &mut ProfileFields) {
        ui.add_space(SECTION_SPACE);
        ui.strong("Style");
        let Some(look) = &fields.look else {
            ui.weak("Not carried: the outputs keep the settings' style.");
            if ui
                .button("Carry the current style")
                .on_hover_text("Gives the profile the style the outputs have now")
                .clicked()
            {
                fields.look = Some(self.current_look.clone());
            }
            return;
        };
        Self::summary(ui, &summary::look_lines(look));
        let is_current = *look == self.current_look;
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!is_current, egui::Button::new("Update to current style"))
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

    /// Draws the wallpapers the profile carries, a line for each choice, and
    /// changes that: to the ones shown, or none.
    fn own_wallpaper(&mut self, ui: &mut Ui) {
        ui.add_space(SECTION_SPACE);
        ui.strong("Wallpaper");
        let Some(wallpapers) = self.window.fields().wallpaper else {
            ui.weak("Not carried: the outputs show the settings' wallpapers.");
            if ui
                .button("Carry the wallpapers shown")
                .on_hover_text(
                    "Gives the profile the wallpapers shown, to change on the Wallpaper tab",
                )
                .clicked()
            {
                self.window.set_own_wallpaper(OwnWallpaper::AsShown);
            }
            return;
        };
        Self::summary(ui, &summary::wallpaper_lines(&wallpapers));
        ui.weak("Changes on the Wallpaper tab go into the profile.");
        if ui
            .button("Remove wallpaper")
            .on_hover_text("The outputs show the settings' wallpapers again")
            .clicked()
        {
            self.window.set_own_wallpaper(OwnWallpaper::None);
        }
    }

    /// Draws `lines`, each its scope then its words and colors.
    fn summary(ui: &mut Ui, lines: &[SummaryLine]) {
        for line in lines {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.label(format!("{}: ", line.scope));
                for piece in &line.pieces {
                    match piece {
                        Piece::Text(text) => {
                            ui.label(text);
                        }
                        Piece::Swatch(color) => {
                            let (rect, _) = ui.allocate_exact_size(
                                Vec2::splat(SWATCH_SIZE),
                                egui::Sense::hover(),
                            );
                            ui.painter().rect_filled(
                                rect,
                                1.0,
                                Color32::from_rgba_unmultiplied(
                                    color.red,
                                    color.green,
                                    color.blue,
                                    color.alpha,
                                ),
                            );
                            ui.painter().rect_stroke(
                                rect,
                                1.0,
                                ui.visuals().widgets.noninteractive.fg_stroke,
                                egui::StrokeKind::Inside,
                            );
                            ui.label(format!(" {color}"));
                        }
                    }
                }
            });
        }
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
