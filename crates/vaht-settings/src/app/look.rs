//! Choosing the look: the style and its options, for every output and
//! workspace, or for one of either with a look of its own.

use std::collections::HashMap;

use eframe::egui::{self, Ui};
use serde_json::Value;
use vaht_ipc::{
    ConfigEdit, ConfigPath, Look, LookChoice, LookScope, StyleOptionChoice, WorkspaceNumber,
};
use vaht_settings_model::{Setting, SettingsEditor};

use crate::link::StyleOffers;

/// What the window calls choosing for every output.
const EVERY_OUTPUT: &str = "All outputs";

/// What the window calls choosing for every workspace.
const EVERY_WORKSPACE: &str = "All workspaces";

/// Which output and workspace the style is being chosen for, and the options
/// on offer.
#[derive(Debug, Default)]
pub(super) struct LookChooser {
    /// What vaht last said is offered.
    offers: StyleOffers,
    /// Choices made and not yet answered, by option.
    pending_options: HashMap<String, String>,
    /// What is being chosen for.
    selected: LookScope,
}

impl LookChooser {
    /// Takes what vaht says of the options now.
    pub(super) fn read(&mut self, offers: StyleOffers) {
        self.offers = offers;
        self.pending_options.clear();
    }

    /// Draws what the style is for, where there is a choice: with several
    /// outputs or workspaces, or a look of some one's own. Returns whether
    /// there is a style to choose: every output's, or the chosen one's own.
    pub(super) fn output_rows(
        &mut self,
        ui: &mut Ui,
        editor: &SettingsEditor,
        edits: &mut Vec<ConfigEdit>,
    ) -> bool {
        let look = Self::look_of(editor);
        let before = self.selected.clone();
        let connectors = self.connectors(&look);
        let workspaces = Self::workspaces(editor, &look);
        let offers_outputs = connectors.len() > 1 || !look.outputs.is_empty();
        let offers_workspaces = workspaces.len() > 1 || look.workspaces_named().next().is_some();
        if !offers_outputs {
            self.selected.output = None;
        }
        if !offers_workspaces {
            self.selected.workspace = None;
        }
        if !offers_outputs && !offers_workspaces {
            return true;
        }
        ui.horizontal_wrapped(|ui| {
            let label = ui.label("Style for");
            if offers_outputs {
                self.output_list(ui, &connectors).labelled_by(label.id);
            }
            if offers_workspaces {
                let on = ui.label("on");
                self.workspace_list(ui, &workspaces).labelled_by(on.id);
            }
        });
        if self.selected != before {
            self.pending_options.clear();
        }
        if self.selected == LookScope::default() {
            return true;
        }
        let had_own = look.choices().any(|(scope, _)| scope == self.selected);
        let mut is_ticked = had_own;
        ui.checkbox(&mut is_ticked, "A look of its own");
        if is_ticked != had_own {
            if is_ticked {
                self.give(&look, edits);
            } else {
                self.take_away(&look, edits);
            }
        }
        if !had_own {
            ui.weak("It has the style it would without one.");
        }
        had_own
    }

    /// Draws the list of outputs to choose for.
    fn output_list(&mut self, ui: &mut Ui, connectors: &[String]) -> egui::Response {
        let selected = &mut self.selected.output;
        egui::ComboBox::from_id_salt("style-output")
            .selected_text(selected.as_deref().unwrap_or(EVERY_OUTPUT))
            .show_ui(ui, |ui| {
                ui.selectable_value(selected, None, EVERY_OUTPUT);
                for connector in connectors {
                    ui.selectable_value(selected, Some(connector.clone()), connector);
                }
            })
            .response
    }

    /// Draws the list of workspaces to choose for, each with its title.
    fn workspace_list(
        &mut self,
        ui: &mut Ui,
        workspaces: &[(WorkspaceNumber, String)],
    ) -> egui::Response {
        let selected = &mut self.selected.workspace;
        let title = workspaces
            .iter()
            .find(|(number, _)| Some(*number) == *selected)
            .map_or(EVERY_WORKSPACE, |(_, title)| title);
        egui::ComboBox::from_id_salt("style-workspace")
            .selected_text(title)
            .show_ui(ui, |ui| {
                ui.selectable_value(selected, None, EVERY_WORKSPACE);
                for (number, title) in workspaces {
                    ui.selectable_value(selected, Some(*number), title);
                }
            })
            .response
    }

    /// Returns the connected outputs, then any other with choices of its own.
    fn connectors(&self, look: &Look) -> Vec<String> {
        let mut connectors = self.offers.connected.clone();
        for connector in look.outputs.keys() {
            if !connectors.contains(connector) {
                connectors.push(connector.clone());
            }
        }
        connectors
    }

    /// Returns each workspace there is or has a choice, and what to call it.
    fn workspaces(editor: &SettingsEditor, look: &Look) -> Vec<(WorkspaceNumber, String)> {
        let names: Vec<&str> = Self::value_at(editor, &["workspaces", "names"])
            .and_then(Value::as_array)
            .map(|names| names.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let mut numbers: Vec<WorkspaceNumber> = (1..=names.len())
            .filter_map(std::num::NonZeroUsize::new)
            .map(WorkspaceNumber::new)
            .chain(look.workspaces_named())
            .collect();
        numbers.sort_unstable();
        numbers.dedup();
        numbers
            .into_iter()
            .map(|number| {
                let name = names.get(number.get().get() - 1).copied();
                let title = match name {
                    Some(name) if name != number.to_string() => {
                        format!("Workspace {number} ({name})")
                    }
                    _ => format!("Workspace {number}"),
                };
                (number, title)
            })
            .collect()
    }

    /// Gives what is chosen for a look of its own: a copy of the one it has.
    fn give(&self, look: &Look, edits: &mut Vec<ConfigEdit>) {
        // An empty connector is no output's, for every output's own choice.
        let connector = self.selected.output.as_deref().unwrap_or_default();
        let (_, shown) = look.shown_on(connector, self.selected.workspace);
        let LookChoice {
            style,
            style_options,
        } = shown;
        let style = style.unwrap_or_else(|| "default".to_owned());
        let mut set = |rest: &[&str], value: Value| {
            edits.push(ConfigEdit::Set {
                path: self.path(rest),
                value,
            });
        };
        let options: serde_json::Map<String, Value> = style_options
            .into_iter()
            .map(|(option, choice)| (option, Value::from(choice)))
            .collect();
        // An output's workspaces are in its table: only its usual choice is
        // written, a key at a time.
        if self.keeps_workspaces(look) {
            set(&["style"], Value::from(style));
            if !options.is_empty() {
                set(&["style_options"], Value::Object(options));
            }
            return;
        }
        let mut choice = serde_json::Map::new();
        choice.insert("style".to_owned(), Value::from(style));
        if !options.is_empty() {
            choice.insert("style_options".to_owned(), Value::Object(options));
        }
        set(&[], Value::Object(choice));
    }

    /// Takes the own look of what is chosen for away.
    fn take_away(&self, look: &Look, edits: &mut Vec<ConfigEdit>) {
        let mut unset = |rest: &[&str]| {
            edits.push(ConfigEdit::Unset {
                path: self.path(rest),
            });
        };
        if self.keeps_workspaces(look) {
            unset(&["style"]);
            unset(&["style_options"]);
        } else {
            unset(&[]);
        }
    }

    /// Returns whether what is chosen for is an output with choices for
    /// workspaces, which a change of its usual one leaves.
    fn keeps_workspaces(&self, look: &Look) -> bool {
        self.selected.workspace.is_none()
            && self
                .selected
                .output
                .as_ref()
                .and_then(|connector| look.outputs.get(connector))
                .is_some_and(|own| !own.workspaces.is_empty())
    }

    /// Returns the look the settings say, as far as it can be read.
    fn look_of(editor: &SettingsEditor) -> Look {
        let mut table = serde_json::Map::new();
        for key in ["style", "style_options", "workspace_styles", "outputs"] {
            if let Some(value) = Self::value_at(editor, &[key]).filter(|value| !value.is_null()) {
                table.insert(key.to_owned(), value.clone());
            }
        }
        serde_json::from_value(Value::Object(table)).unwrap_or_default()
    }

    /// Returns `setting`, the style, as the output chosen for has it.
    pub(super) fn style_setting(&self, setting: &Setting) -> Setting {
        Setting {
            path: self.path(&["style"]),
            ..setting.clone()
        }
    }

    /// Draws the choices the style chosen for offers, in a collapsed section
    /// of its own, if it offers any: a list to choose from for each of its
    /// options. Choosing the default puts the setting back, so the file keeps
    /// no line for it.
    pub(super) fn options_section(&mut self, ui: &mut Ui, edits: &mut Vec<ConfigEdit>) {
        if self.options().is_empty() {
            return;
        }
        egui::CollapsingHeader::new("Style options")
            .id_salt("style-options")
            .show(ui, |ui| self.options_list(ui, edits));
    }

    /// Draws the lists of the options of the style chosen for, and the button
    /// that puts them all back.
    fn options_list(&mut self, ui: &mut Ui, edits: &mut Vec<ConfigEdit>) {
        let options = self.options().to_vec();
        let is_changed = options.iter().any(|option| {
            self.pending_options
                .get(&option.name)
                .unwrap_or(&option.chosen)
                != &option.default
        });
        if ui
            .add_enabled(is_changed, egui::Button::new("Reset all to defaults"))
            .clicked()
        {
            edits.push(ConfigEdit::Unset {
                path: self.path(&["style_options"]),
            });
            self.pending_options = options
                .iter()
                .map(|option| (option.name.clone(), option.default.clone()))
                .collect();
        }
        // A heading where the options' group changes: the options are in the
        // order the style gives, so a group's are together.
        let mut shown_group: Option<Option<&str>> = None;
        for option in &options {
            if shown_group != Some(option.group.as_deref()) {
                shown_group = Some(option.group.as_deref());
                ui.add_space(4.0);
                ui.strong(option.group.as_deref().unwrap_or("General"));
            }
            let now = self
                .pending_options
                .get(&option.name)
                .unwrap_or(&option.chosen);
            let title = option.label.as_deref().unwrap_or(&option.name);
            let mut picked = None;
            ui.horizontal(|ui| {
                let label = ui.label(title);
                let combo = egui::ComboBox::from_id_salt(("style-option", &option.name))
                    .selected_text(now.as_str())
                    .show_ui(ui, |ui| {
                        // The default is first, a line below it; then the choices
                        // in no group, then each group under its heading.
                        let mut shown = Vec::new();
                        let mut headed: std::collections::BTreeMap<&str, Vec<&String>> =
                            std::collections::BTreeMap::new();
                        for choice in &option.choices {
                            match option.groups.get(choice) {
                                Some(group) if *choice != option.default => {
                                    headed.entry(group).or_default().push(choice);
                                }
                                _ => shown.push(choice),
                            }
                        }
                        let mut draw = |ui: &mut Ui, choice: &String| {
                            if ui
                                .selectable_label(choice == now, vaht_ipc::choice_title(choice))
                                .clicked()
                                && choice != now
                            {
                                picked = Some(choice.clone());
                            }
                        };
                        for (index, choice) in shown.into_iter().enumerate() {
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
                    });
                combo.response.labelled_by(label.id);
            });
            if let Some(choice) = picked {
                let path = self.path(&["style_options", &option.name]);
                edits.push(if choice == option.default {
                    ConfigEdit::Unset { path }
                } else {
                    ConfigEdit::Set {
                        path,
                        value: Value::String(choice.clone()),
                    }
                });
                self.pending_options.insert(option.name.clone(), choice);
            }
            ui.add_space(4.0);
        }
    }

    /// Returns the options of the style chosen for.
    fn options(&self) -> &[StyleOptionChoice] {
        if self.selected == LookScope::default() {
            return &self.offers.common;
        }
        self.offers
            .looks
            .iter()
            .find(|look| look.scope == self.selected)
            .map_or(&[], |look| look.style_options.as_slice())
    }

    /// Returns the path of the setting `rest` within the look chosen for.
    fn path(&self, rest: &[&str]) -> ConfigPath {
        ConfigPath::from_parts(self.selected.key(rest)).expect("a look's settings have keys")
    }

    /// Returns the setting at `parts`, if it is set.
    fn value_at<'editor>(
        editor: &'editor SettingsEditor,
        parts: &[&str],
    ) -> Option<&'editor Value> {
        let parts = parts.iter().map(|&part| part.to_owned()).collect();
        editor.value_of(&ConfigPath::from_parts(parts)?)
    }
}
