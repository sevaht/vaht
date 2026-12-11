//! The Interface tab: the interface settings (02 §10.3), each with the
//! control the Settings window gives it, under the heading of its table.

use eframe::egui::Ui;
use vaht_ipc::ConfigEdit;
use vaht_ipc::interface::{self, InterfaceKey};
use vaht_settings_model::Setting;
use vaht_settings_model::outputs::{Part, interface_changes};

use super::OutputsApp;
use crate::controls::SettingView;
use crate::outputs::link::{Command, Link};

/// The room above a table's heading, in points.
const HEADING_SPACE: f32 = 8.0;

/// The room under each setting, in points.
const SETTING_SPACE: f32 = 4.0;

impl<L: Link> OutputsApp<L> {
    /// Draws the Interface tab: where a change goes, then every interface
    /// setting, and the button that puts them all back to their defaults.
    pub(super) fn interface_tab(&mut self, ui: &mut Ui) {
        self.target_note(ui, Part::Interface);
        let Some(form) = self.form.take() else {
            ui.label("Waiting for vaht…");
            return;
        };
        let shown = self.window.shown_interface();
        let mut edits = Vec::new();
        let mut table = None;
        for key in interface::KEYS {
            for setting in form.settings_within(key) {
                let labels = form.labels_along(setting.path.parts());
                let Some((heading, within)) = labels.split_first() else {
                    continue;
                };
                if table.as_ref() != Some(heading) {
                    ui.add_space(HEADING_SPACE);
                    ui.strong(heading);
                    ui.separator();
                    table = Some(heading.clone());
                }
                // Named by the tables it is in below the heading too:
                // "Frame: Handle".
                let named = Setting {
                    label: within.join(": "),
                    ..setting.clone()
                };
                let said = shown.get(setting.path.parts());
                let view = SettingView {
                    setting: &named,
                    value: said.or(setting.default.as_ref()),
                    is_default: said.is_none(),
                    is_changed: false,
                    names: &[],
                };
                edits.extend(view.show(ui, &mut self.drafts));
                ui.add_space(SETTING_SPACE);
            }
        }
        self.form = Some(form);
        ui.add_space(HEADING_SPACE);
        if ui
            .button("Reset all to defaults")
            .on_hover_text("Puts every interface setting back to its default")
            .clicked()
        {
            edits.extend(interface_changes::reset());
        }
        if !edits.is_empty() {
            self.edit_interface(edits);
        }
    }

    /// Makes `edits` to the interface settings shown: sends them to vaht,
    /// unless the window keeps them for a profile not in use.
    fn edit_interface(&mut self, edits: Vec<ConfigEdit>) {
        match self.window.edit_interface(edits) {
            Ok(edits) if edits.is_empty() => {}
            Ok(edits) => self.send(Command::EditSettings(edits)),
            Err(why) => self.problem = Some(why),
        }
    }

    /// Returns what the Profile tab calls the interface setting at `key`:
    /// the tables it is in, then its own name ("Windows: Frame: Handle").
    pub(super) fn interface_title(&self, key: InterfaceKey) -> String {
        self.form
            .as_ref()
            .map_or_else(|| key.join("."), |form| form.labels_along(key).join(": "))
    }
}
