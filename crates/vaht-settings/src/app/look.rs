//! Choosing the look: the style and its options, for every monitor or for
//! one with a look of its own.

use std::collections::HashMap;

use eframe::egui::{self, Ui};
use serde_json::Value;
use vaht_ipc::{ConfigEdit, ConfigPath, OutputStyleOptions, StyleOptionChoice};
use vaht_settings_model::{Setting, SettingsEditor};

/// What the window calls choosing for every monitor.
const EVERY_MONITOR: &str = "All monitors";

/// Which monitor the style is being chosen for, and the options on offer.
#[derive(Debug, Default)]
pub(super) struct LookChooser {
    /// The options of the style every monitor shares, as vaht last said.
    common: Vec<StyleOptionChoice>,
    /// Each connected output and the options of its look.
    outputs: Vec<OutputStyleOptions>,
    /// Choices made and not yet answered, by option.
    pending_options: HashMap<String, String>,
    /// The connector of the monitor chosen for; every monitor when none.
    selected: Option<String>,
}

impl LookChooser {
    /// Takes what vaht says of the options now.
    pub(super) fn read(
        &mut self,
        common: Vec<StyleOptionChoice>,
        outputs: Vec<OutputStyleOptions>,
    ) {
        self.common = common;
        self.outputs = outputs;
        self.pending_options.clear();
    }

    /// Draws which monitor the style is for, where there is a choice: with
    /// several monitors, or a look of some monitor's own. Returns whether
    /// there is a style to choose: every monitor's, or the chosen one's own.
    pub(super) fn monitor_rows(
        &mut self,
        ui: &mut Ui,
        editor: &SettingsEditor,
        edits: &mut Vec<ConfigEdit>,
    ) -> bool {
        let with_own: Vec<String> = Self::value_at(editor, &["outputs"])
            .and_then(Value::as_object)
            .map(|outputs| outputs.keys().cloned().collect())
            .unwrap_or_default();
        let mut connectors: Vec<String> = self
            .outputs
            .iter()
            .map(|output| output.connector.clone())
            .collect();
        for connector in &with_own {
            if !connectors.contains(connector) {
                connectors.push(connector.clone());
            }
        }
        if connectors.len() < 2 && with_own.is_empty() {
            self.selected = None;
            return true;
        }
        let before = self.selected.clone();
        ui.horizontal(|ui| {
            let label = ui.label("Style for");
            let combo = egui::ComboBox::from_id_salt("style-monitor")
                .selected_text(self.selected.as_deref().unwrap_or(EVERY_MONITOR))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.selected, None, EVERY_MONITOR);
                    for connector in &connectors {
                        ui.selectable_value(&mut self.selected, Some(connector.clone()), connector);
                    }
                });
            combo.response.labelled_by(label.id);
        });
        if self.selected != before {
            self.pending_options.clear();
        }
        let Some(connector) = &self.selected else {
            return true;
        };
        let had_own = with_own.contains(connector);
        let mut is_ticked = had_own;
        ui.checkbox(&mut is_ticked, "A look of its own");
        if is_ticked != had_own {
            let path = self.path(&[]);
            edits.push(if is_ticked {
                ConfigEdit::Set {
                    path,
                    value: Self::copy_of_common(editor),
                }
            } else {
                ConfigEdit::Unset { path }
            });
        }
        if !had_own {
            ui.weak("It has the same style as all monitors.");
        }
        had_own
    }

    /// Returns `setting`, the style, as the monitor chosen for has it.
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
        match &self.selected {
            None => &self.common,
            Some(connector) => self
                .outputs
                .iter()
                .find(|output| output.connector == *connector)
                .map_or(&[], |output| output.style_options.as_slice()),
        }
    }

    /// Returns the path of the setting `rest` within the look chosen for.
    fn path(&self, rest: &[&str]) -> ConfigPath {
        let monitor = self
            .selected
            .as_deref()
            .map(|connector| ["outputs", connector]);
        let parts = monitor
            .into_iter()
            .flatten()
            .chain(rest.iter().copied())
            .map(str::to_owned)
            .collect();
        ConfigPath::from_parts(parts).expect("a look's settings have keys")
    }

    /// Returns the setting at `parts`, if it is set.
    fn value_at<'editor>(
        editor: &'editor SettingsEditor,
        parts: &[&str],
    ) -> Option<&'editor Value> {
        let parts = parts.iter().map(|&part| part.to_owned()).collect();
        editor.value_of(&ConfigPath::from_parts(parts)?)
    }

    /// Returns every monitor's look, as a look of one's own begins.
    fn copy_of_common(editor: &SettingsEditor) -> Value {
        let mut look = serde_json::Map::new();
        let style = Self::value_at(editor, &["style"])
            .and_then(Value::as_str)
            .unwrap_or("default");
        look.insert("style".to_owned(), Value::from(style));
        if let Some(options) = Self::value_at(editor, &["style_options"]).filter(|options| {
            options
                .as_object()
                .is_some_and(|options| !options.is_empty())
        }) {
            look.insert("style_options".to_owned(), options.clone());
        }
        Value::Object(look)
    }
}
