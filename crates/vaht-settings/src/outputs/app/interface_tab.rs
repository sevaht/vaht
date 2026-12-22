//! The Interface tab, of the interface settings (02 §10.3).
//!
//! They are under the heading of each table, side by side for the Default and
//! the selected output on the workspace chosen. A narrower scope says only the
//! settings ticked **Own**; the rest show what a wider one says.

use std::collections::BTreeSet;

use eframe::egui::{self, Id, Ui};
use vaht_ipc::interface::{self, InterfaceKey};
use vaht_ipc::{ConfigEdit, ConfigPath, InterfaceSettings, Scope, WorkspaceNumber};
use vaht_settings_model::outputs::scoped::{self, ScopeColumns};
use vaht_settings_model::outputs::{Part, interface_changes};
use vaht_settings_model::{Form, Setting};

use super::OutputsApp;
use super::scoped::{COLUMNS_SPACE, DEFAULT_SAYS};
use crate::controls::SettingView;
use crate::outputs::link::{Command, Link};

/// The room above a table's heading, in points.
const HEADING_SPACE: f32 = 8.0;

/// The room between settings' frames, in points.
const SETTING_SPACE: f32 = 8.0;

/// What a narrower scope's column says where the Default's says what it
/// is for.
const NARROWER_SAYS: &str = "Settings not ticked Own show a wider one's.";

/// One column's part of an interface setting's row.
struct InterfaceCell<'cell> {
    /// The interface settings shown, of every scope.
    shown: &'cell InterfaceSettings,
    /// The column's scope.
    scope: &'cell Scope,
    /// The label naming the row across the columns.
    title: Id,
}

/// The heading of the taskbar's settings.
const TASKBAR_HEADING: &str = "Taskbar";

/// One interface setting's row: its key, and the settings of the form
/// inside it (one, or a table's).
struct InterfaceRow<'form> {
    /// The interface key.
    key: InterfaceKey,
    /// The settings at it or inside it.
    settings: Vec<&'form Setting>,
}

impl<L: Link> OutputsApp<L> {
    /// Draws the Interface tab.
    ///
    /// Where a change goes, the workspace chosen, every interface setting for
    /// the two columns' scopes, the other scopes with their own, and the button
    /// that puts them all back to their defaults.
    pub(super) fn interface_tab(&mut self, ui: &mut Ui) {
        self.target_note(ui, Part::Interface);
        let Some(form) = self.form.take() else {
            ui.label("Waiting for vaht…");
            return;
        };
        let shown = self.window.shown_interface();
        let with_own: BTreeSet<WorkspaceNumber> = shown
            .scopes()
            .into_iter()
            .filter_map(|scope| scope.workspace)
            .collect();
        self.workspace_row(ui, &with_own);
        let columns = ScopeColumns::of(self.output.as_deref(), self.scoped_workspace);
        let scopes: Vec<Scope> = columns.scopes().cloned().collect();
        ui.add_space(COLUMNS_SPACE);
        ui.columns(scopes.len(), |halves| {
            for (half, scope) in halves.iter_mut().zip(&scopes) {
                half.strong(scoped::scope_name(scope));
                Self::fixed_row(half, |ui| {
                    ui.weak(if scope.is_everywhere() {
                        DEFAULT_SAYS
                    } else {
                        NARROWER_SAYS
                    });
                });
            }
        });
        let mut edits = Vec::new();
        let mut table = None;
        for key in interface::KEYS {
            let row = InterfaceRow {
                key,
                settings: form.settings_within(key),
            };
            let labels = form.labels_along(key);
            let Some(heading) = labels.first().filter(|_| !row.settings.is_empty()) else {
                continue;
            };
            if table.as_ref() != Some(heading) {
                // The taskbar's buttons close the Taskbar's settings.
                if table.as_deref() == Some(TASKBAR_HEADING) {
                    self.taskbar_buttons(ui, &form);
                }
                ui.add_space(HEADING_SPACE);
                ui.strong(heading);
                ui.separator();
                table = Some(heading.clone());
            }
            // A frame for each, so each reads as one block: named once across
            // both columns, by the tables it is in below the heading too
            // ("Frame: Handle"), with what it is for, then the columns.
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.set_width(ui.available_width());
                let title = ui.strong(labels.get(1..).unwrap_or_default().join(": "));
                if let [setting] = row.settings.as_slice()
                    && !setting.description.is_empty()
                {
                    ui.weak(&setting.description);
                }
                ui.columns(scopes.len(), |halves| {
                    for (half, scope) in halves.iter_mut().zip(&scopes) {
                        half.push_id(scoped::scope_name(scope), |ui| {
                            let cell = InterfaceCell {
                                shown: &shown,
                                scope,
                                title: title.id,
                            };
                            edits.extend(self.interface_cell(ui, &form, &cell, &row));
                        });
                    }
                });
            });
            ui.add_space(SETTING_SPACE);
        }
        if table.as_deref() == Some(TASKBAR_HEADING) {
            self.taskbar_buttons(ui, &form);
        }
        self.form = Some(form);
        self.also_set_row(ui, &columns.others(shown.scopes()));
        ui.add_space(HEADING_SPACE);
        if ui
            .button("Reset all to vaht's built-in values")
            .on_hover_text(
                "Puts every default interface setting back to the value vaht has built in, \
                 and takes away every output's and workspace's own",
            )
            .clicked()
        {
            edits.extend(interface_changes::reset());
        }
        if !edits.is_empty() {
            self.edit_interface(edits);
        }
    }

    /// Draws `row` in `cell`'s column.
    ///
    /// For a scope narrower than every output's, an Own box (whether it has its
    /// own) and which it shows otherwise, then under them each setting's
    /// control, which only its own can change. Returns the edits made.
    fn interface_cell(
        &mut self,
        ui: &mut Ui,
        form: &Form,
        cell: &InterfaceCell<'_>,
        row: &InterfaceRow<'_>,
    ) -> Vec<ConfigEdit> {
        let said = cell.shown.said_for(cell.scope, row.key);
        let from = said
            .as_ref()
            .map_or_else(Scope::default, |(from, _)| from.clone());
        let is_own = cell.scope.is_everywhere() || from == *cell.scope;
        let mut edits = Vec::new();
        let own_box = |ui: &mut Ui| {
            if cell.scope.is_everywhere() {
                return None;
            }
            let mut wants_own = is_own;
            let toggled = ui
                .checkbox(&mut wants_own, "Own")
                .on_hover_text("Whether this has its own, starting as shown")
                .changed();
            if !toggled {
                return None;
            }
            let value = wants_own
                .then(|| {
                    said.as_ref()
                        .map(|(_, value)| (*value).clone())
                        .or_else(|| form.default_at(row.key))
                })
                .flatten();
            interface_changes::own(cell.scope, row.key, value)
        };
        let shows = |ui: &mut Ui| {
            if !is_own {
                ui.weak(format!("Shows {}.", scoped::scope_name(&from)));
            }
        };
        // The Own box above the controls, on a row every column has (empty
        // in the Default's) so the columns' controls line up.
        Self::fixed_row(ui, |ui| {
            edits.extend(own_box(ui));
            shows(ui);
        });
        ui.add_enabled_ui(is_own, |ui| {
            if let [setting] = row.settings.as_slice() {
                edits.extend(self.interface_control(ui, cell, setting, cell.title));
                return;
            }
            for setting in &row.settings {
                // Named by its own label in each column ("Left"), the row's
                // title being the table's.
                let label = ui.label(&setting.label);
                if !setting.description.is_empty() {
                    label.clone().on_hover_text(&setting.description);
                }
                edits.extend(self.interface_control(ui, cell, setting, label.id));
            }
        });
        edits
    }

    /// Draws the control of `setting` for `cell`'s scope, labeled by
    /// `named_by`; returns the edit made, if one was.
    fn interface_control(
        &mut self,
        ui: &mut Ui,
        cell: &InterfaceCell<'_>,
        setting: &Setting,
        named_by: Id,
    ) -> Option<ConfigEdit> {
        let path = ConfigPath::from_parts(cell.scope.interface_key(setting.path.parts()))?;
        let scoped_setting = Setting {
            path,
            ..setting.clone()
        };
        let value = cell
            .shown
            .said_for(cell.scope, setting.path.parts())
            .map(|(_, value)| value);
        SettingView {
            setting: &scoped_setting,
            value: value.or(setting.default.as_ref()),
            // A narrower scope's own is taken away by its Own box.
            is_default: value.is_none() || !cell.scope.is_everywhere(),
            is_changed: false,
            names: &[],
            named_by: Some(named_by),
        }
        .show(ui, &mut self.drafts)
    }

    /// Makes `edits` to the interface settings shown.
    ///
    /// It sends them to vaht, unless the window keeps them for a profile not
    /// in use.
    fn edit_interface(&mut self, edits: Vec<ConfigEdit>) {
        match self.window.edit_interface(edits) {
            Ok(edits) if edits.is_empty() => {}
            Ok(edits) => self.send(Command::EditSettings(edits)),
            Err(why) => self.problem = Some(why),
        }
    }

    /// Returns what the Profile tab calls the interface setting at `key`.
    ///
    /// It is the tables it is in, then its own name ("Windows: Frame:
    /// Handle").
    pub(super) fn interface_title(&self, key: InterfaceKey) -> String {
        self.form
            .as_ref()
            .map_or_else(|| key.join("."), |form| form.labels_along(key).join(": "))
    }
}
