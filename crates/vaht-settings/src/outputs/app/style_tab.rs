//! The Style tab.
//!
//! It has where a change goes, the workspace chosen, and side by side the
//! Default style and the selected output's. Each shows its style and the
//! options that style offers, or which it shows without its own.

use std::collections::BTreeMap;

use eframe::egui::{self, Ui};
use vaht_ipc::{ConfigEdit, DialogColors, Look, LookChoice, Scope, Scoped, StyleOptionChoice};
use vaht_settings_model::outputs::Part;
use vaht_settings_model::outputs::look_changes::{self, LookChange};
use vaht_settings_model::outputs::scoped::{self, ColumnState, ScopeColumns};
use vaht_settings_model::outputs::style_option_lists::Wanted;

use super::OutputsApp;
use super::scoped::COLUMNS_SPACE;
use crate::keyboard::ListItems;
use crate::outputs::link::{Command, Link};

/// The room between the options' groups, in points.
const GROUP_SPACE: f32 = 4.0;

impl<L: Link> OutputsApp<L> {
    /// Draws the Style tab.
    pub(super) fn style_tab(&mut self, ui: &mut Ui) {
        self.target_note(ui, Part::Style);
        let look = self.window.shown_look();
        self.workspace_row(ui, &look.workspaces_with_own());
        let columns = ScopeColumns::of(self.output.as_deref(), self.scoped_workspace);
        ui.add_space(COLUMNS_SPACE);
        ui.columns(2, |halves| {
            for (half, scope) in halves.iter_mut().zip(columns.scopes()) {
                self.style_column(half, scope, &look);
            }
        });
        self.also_set_row(ui, &columns.also_set(&look));
    }

    /// Makes `edits` to the look shown: into the profile not in use, which
    /// the window keeps, or by vaht.
    fn edit_look(&mut self, edits: Vec<ConfigEdit>) {
        match self.window.edit_look(edits) {
            Ok(edits) if edits.is_empty() => {}
            Ok(edits) => self.send(Command::EditSettings(edits)),
            Err(why) => self.problem = Some(why),
        }
    }

    /// Draws the look of `scope` in `look`.
    ///
    /// It shows its name, whether it has its own or which it shows, its style
    /// and that style's options.
    fn style_column(&mut self, ui: &mut Ui, scope: &Scope, look: &Look) {
        ui.push_id(scoped::scope_name(scope), |ui| {
            let state = ColumnState::of(look, scope);
            let connector = scope.output.as_deref().unwrap_or_default();
            let shown = look.shown_on(connector, scope.workspace).choice;
            if let Some(is_own) = Self::column_head(ui, scope, &state, "Own style") {
                let edits = if is_own {
                    look_changes::give(scope, &shown, look)
                } else {
                    look_changes::take_away(scope, look)
                };
                self.edit_look(edits);
            }
            let mut changes = Vec::new();
            ui.add_enabled_ui(state == ColumnState::Own, |ui| {
                changes.extend(self.style_list(ui, &shown));
                let is_every_output = *scope == Scope::default();
                changes.extend(self.dialog_colors_list(ui, &shown, is_every_output));
                changes.extend(self.options_list(ui, &shown));
            });
            for change in changes {
                let change = self.written_as_saved(scope, &shown, change);
                self.edit_look(look_changes::edits(scope, &change));
            }
        });
    }

    /// Returns `change` of `scope`'s look, writing defaults out as the selected
    /// profile does.
    ///
    /// An option's default is written out where the profile saves it written
    /// out, so choosing what is saved again leaves nothing to save.
    fn written_as_saved(
        &mut self,
        scope: &Scope,
        shown: &LookChoice,
        change: LookChange,
    ) -> LookChange {
        let LookChange::Option { name, choice: None } = change else {
            return change;
        };
        let is_written = self
            .window
            .selected_profile()
            .and_then(|profile| profile.fields.look.as_ref())
            .is_some_and(|look| look_changes::says_option(look, scope, &name));
        let default = is_written
            .then(|| self.options_of(shown)?.ok())
            .flatten()
            .and_then(|options| options.into_iter().find(|option| option.name == name))
            .map(|option| option.default);
        LookChange::Option {
            name,
            choice: default,
        }
    }

    /// Draws the list of styles to choose from, `shown` naming the one chosen.
    ///
    /// It returns the change if another is chosen.
    fn style_list(&self, ui: &mut Ui, shown: &LookChoice) -> Option<LookChange> {
        let now = shown.style.as_deref().unwrap_or(LookChoice::DEFAULT_STYLE);
        let mut picked = None;
        ui.horizontal(|ui| {
            let label = ui.label("Style:");
            ListItems::drop_down(
                ui,
                egui::ComboBox::from_id_salt("style").selected_text(now),
                |ui, items| {
                    for style in &self.styles {
                        if items.entry(ui, style == now, style).clicked() && style != now {
                            picked = Some(style.clone());
                        }
                    }
                },
            )
            .labelled_by(label.id);
        });
        picked.map(LookChange::Style)
    }

    /// Returns the palettes of the default style, which vaht's windows may be
    /// colored by.
    ///
    /// None until vaht says, which it is asked to the first time.
    fn palette_names(&mut self) -> Vec<String> {
        let style = LookChoice::DEFAULT_STYLE;
        let wanted = self.style_options.wanted(style);
        let is_to_ask = wanted == Wanted::ToAsk;
        let names = wanted
            .options()
            .and_then(|known| known.as_ref().ok())
            .and_then(|options| options.iter().find(|option| option.name == "palette"))
            .map(|option| option.choices.clone())
            .unwrap_or_default();
        if is_to_ask {
            self.link.send(Command::StyleOptions(style.to_owned()));
        }
        names
    }

    /// Draws the list of what colors vaht's own windows, `shown` saying which
    /// is chosen.
    ///
    /// It returns the change if another is. Every output's own choice
    /// (`is_every_output`) has no other to match.
    fn dialog_colors_list(
        &mut self,
        ui: &mut Ui,
        shown: &LookChoice,
        is_every_output: bool,
    ) -> Option<LookChange> {
        /// The entry that leaves every output's choice to say.
        const MATCH_DEFAULT: &str = "Match default";
        // Unsaid, every output's is by the style; so that is what it shows.
        let now = if is_every_output {
            Some(shown.dialog_colors.clone().unwrap_or_default())
        } else {
            shown.dialog_colors.clone()
        };
        let title = |colors: &Option<DialogColors>| {
            colors
                .as_ref()
                .map_or_else(|| MATCH_DEFAULT.to_owned(), DialogColors::title)
        };
        let offered: Vec<Option<DialogColors>> = (!is_every_output)
            .then_some(None)
            .into_iter()
            .chain(DialogColors::WORDS.map(Some))
            .chain(
                self.palette_names()
                    .into_iter()
                    .map(|name| Some(DialogColors::Palette(name.into()))),
            )
            .collect();
        let mut picked = None;
        ui.horizontal(|ui| {
            let label = ui.label("Dialog colors (egui):");
            ListItems::drop_down(
                ui,
                egui::ComboBox::from_id_salt("dialog-colors").selected_text(title(&now)),
                |ui, items| {
                    for colors in offered {
                        let is_now = colors == now;
                        if items.entry(ui, is_now, title(&colors)).clicked() && !is_now {
                            picked = Some(LookChange::DialogColors(colors));
                        }
                    }
                },
            )
            .labelled_by(label.id);
        });
        picked
    }

    /// Returns the options of the style `shown` names, as it chooses them.
    ///
    /// It is none until vaht says, which it is asked to the first time.
    fn options_of(&mut self, shown: &LookChoice) -> Option<Result<Vec<StyleOptionChoice>, String>> {
        let style = Self::style_name(shown);
        let wanted = self.style_options.wanted(&style);
        let is_to_ask = wanted == Wanted::ToAsk;
        let options = wanted.options().map(|known| {
            known
                .as_ref()
                .map(|options| look_changes::as_chosen(options, shown))
                .map_err(Clone::clone)
        });
        if is_to_ask {
            self.link.send(Command::StyleOptions(style));
        }
        options
    }

    /// Returns the name of the style `shown` names.
    fn style_name(shown: &LookChoice) -> String {
        shown
            .style
            .clone()
            .unwrap_or_else(|| LookChoice::DEFAULT_STYLE.to_owned())
    }

    /// Asks vaht again for the options of each style whose options are
    /// shown: the configuration changed, maybe a style's file.
    pub(super) fn read_style_options_again(&self) {
        for style in self.style_options.to_read_again() {
            self.link.send(Command::StyleOptions(style));
        }
    }

    /// Says so if the style file `shown` names changed since its options were
    /// read.
    ///
    /// A button shows them as they are now.
    fn newer_options_note(&mut self, ui: &mut Ui, shown: &LookChoice) {
        let style = Self::style_name(shown);
        if !self.style_options.has_newer(&style) {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!("The file of style {style} changed."),
            );
            if ui
                .button("Reload options")
                .on_hover_text("Shows the style's options as its file has them now")
                .clicked()
            {
                self.style_options.show_newer(&style);
            }
        });
    }

    /// Draws a list for each option of the style `shown` names, under its
    /// group's heading.
    ///
    /// It also draws the button that puts them all back.
    ///
    /// Returns the change made, if one is.
    fn options_list(&mut self, ui: &mut Ui, shown: &LookChoice) -> Option<LookChange> {
        self.newer_options_note(ui, shown);
        let options = match self.options_of(shown) {
            None => {
                ui.weak("Reading the style's options...");
                return None;
            }
            Some(Err(why)) => {
                ui.colored_label(ui.visuals().error_fg_color, why);
                return None;
            }
            Some(Ok(options)) if options.is_empty() => {
                ui.weak("The style has no options.");
                return None;
            }
            Some(Ok(options)) => options,
        };
        let mut change = None;
        let is_changed = options.iter().any(|option| option.chosen != option.default);
        // In a row, as wide as its words: a column stretches what it holds.
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    is_changed,
                    egui::Button::new("Reset options to the style's own"),
                )
                .clicked()
            {
                change = Some(LookChange::ResetOptions);
            }
        });
        // A heading where the options' group changes: the options are in the
        // order the style gives, so a group's are together.
        let mut shown_group: Option<Option<&str>> = None;
        for option in &options {
            if shown_group != Some(option.group.as_deref()) {
                shown_group = Some(option.group.as_deref());
                ui.add_space(GROUP_SPACE);
                ui.strong(option.group.as_deref().unwrap_or("General"));
            }
            if let Some(choice) = Self::option_list(ui, option) {
                change = Some(LookChange::Option {
                    choice: (choice != option.default).then_some(choice),
                    name: option.name.clone(),
                });
            }
        }
        change
    }

    /// Draws the list of `option`'s choices, and returns the choice picked, if
    /// another is.
    ///
    /// The default is first, a line below it, then the choices in no group,
    /// then each group under its heading. Returns the choice picked, if
    /// another is.
    fn option_list(ui: &mut Ui, option: &StyleOptionChoice) -> Option<String> {
        let mut picked = None;
        ui.horizontal(|ui| {
            let label = ui.label(option.label.as_deref().unwrap_or(&option.name));
            let combo = ListItems::drop_down(
                ui,
                egui::ComboBox::from_id_salt(("style-option", &option.name))
                    .selected_text(vaht_ipc::choice_title(&option.chosen)),
                |ui, items| {
                    let mut ungrouped = Vec::new();
                    let mut headed: BTreeMap<&str, Vec<&String>> = BTreeMap::new();
                    for choice in &option.choices {
                        match option.groups.get(choice) {
                            Some(group) if *choice != option.default => {
                                headed.entry(group).or_default().push(choice);
                            }
                            _ => ungrouped.push(choice),
                        }
                    }
                    let mut draw = |ui: &mut Ui, choice: &String| {
                        if items
                            .entry(ui, *choice == option.chosen, vaht_ipc::choice_title(choice))
                            .clicked()
                            && *choice != option.chosen
                        {
                            picked = Some(choice.clone());
                        }
                    };
                    for (index, choice) in ungrouped.into_iter().enumerate() {
                        if index == 1 {
                            ui.separator();
                        }
                        draw(ui, choice);
                    }
                    for (group, choices) in headed {
                        ui.separator();
                        ui.weak(group);
                        for choice in choices {
                            draw(ui, choice);
                        }
                    }
                },
            );
            combo.labelled_by(label.id);
        });
        picked
    }
}
