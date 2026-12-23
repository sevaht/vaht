//! What the Interface tab decides: the interface settings (02 §10.3) of each
//! scope.
//!
//! Every output's are the Default column's; a narrower scope says only the
//! settings it has its own of, and shows a wider one's for the rest.

use std::collections::BTreeSet;

use serde_json::Value;
use vaht_ipc::interface::{self, InterfaceKey};
use vaht_ipc::{ConfigEdit, ConfigPath, Scope, WorkspaceNumber};
use vaht_settings_model::Setting;
use vaht_settings_model::outputs::interface_changes;

use super::Outputs;
use crate::outputs::link::{Command, Link};

/// One interface setting's row of the tab.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct InterfaceRow {
    /// The interface key.
    pub(crate) key: InterfaceKey,
    /// The table it is under: "Taskbar".
    pub(crate) heading: String,
    /// What names it across the columns, by the tables it is in below the
    /// heading too ("Frame: Handle").
    pub(crate) title: String,
    /// What it is for, said once for a row of one setting.
    pub(crate) description: Option<String>,
    /// The settings at it or inside it: one, or a table's.
    pub(crate) settings: Vec<Setting>,
}

/// One column's part of an interface setting's row.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct InterfaceCell {
    /// Whether the column's scope has its own: what it shows can be changed.
    pub(crate) is_own: bool,
    /// The scope whose it shows.
    pub(crate) from: Scope,
}

impl<L: Link> Outputs<L> {
    /// Returns the interface settings' rows, in the order shown; none until
    /// vaht has described the settings.
    pub(crate) fn interface_rows(&self) -> Vec<InterfaceRow> {
        let Some(form) = &self.form else {
            return Vec::new();
        };
        interface::KEYS
            .into_iter()
            .filter_map(|key| {
                let settings: Vec<Setting> =
                    form.settings_within(key).into_iter().cloned().collect();
                let labels = form.labels_along(key);
                let heading = labels.first().filter(|_| !settings.is_empty())?.clone();
                let description = match settings.as_slice() {
                    [setting] if !setting.description.is_empty() => {
                        Some(setting.description.clone())
                    }
                    _ => None,
                };
                Some(InterfaceRow {
                    key,
                    heading,
                    title: labels.get(1..).unwrap_or_default().join(": "),
                    description,
                    settings,
                })
            })
            .collect()
    }

    /// Returns the workspaces some interface setting is said for.
    pub(crate) fn interface_workspaces(&self) -> BTreeSet<WorkspaceNumber> {
        self.model
            .shown_interface()
            .scopes()
            .into_iter()
            .filter_map(|scope| scope.workspace)
            .collect()
    }

    /// Returns the scopes besides the columns' with interface settings of
    /// their own.
    pub(crate) fn interface_also_set(&self) -> Vec<Scope> {
        self.columns().others(self.model.shown_interface().scopes())
    }

    /// Returns `scope`'s part of the row of `key`.
    pub(crate) fn interface_cell(&self, scope: &Scope, key: InterfaceKey) -> InterfaceCell {
        let shown = self.model.shown_interface();
        let from = shown
            .said_for(scope, key)
            .map_or_else(Scope::default, |(from, _)| from.clone());
        InterfaceCell {
            is_own: scope.is_everywhere() || from == *scope,
            from,
        }
    }

    /// Returns `setting` as `scope` has it: at the key scoped to it.
    pub(crate) fn scoped_setting(scope: &Scope, setting: &Setting) -> Option<Setting> {
        let path = ConfigPath::from_parts(scope.interface_key(setting.path.parts()))?;
        Some(Setting {
            path,
            ..setting.clone()
        })
    }

    /// Returns what `scope` shows of `setting`, and whether that is what it
    /// is when nothing says it.
    pub(crate) fn interface_value(
        &self,
        scope: &Scope,
        setting: &Setting,
    ) -> (Option<Value>, bool) {
        let shown = self.model.shown_interface();
        let said = shown
            .said_for(scope, setting.path.parts())
            .map(|(_, value)| value.clone());
        // A narrower scope's own is taken away by its Own box.
        let is_default = said.is_none() || !scope.is_everywhere();
        (said.or_else(|| setting.default.clone()), is_default)
    }

    /// Gives `scope` its own setting of `key`, starting as it shows, or takes
    /// it away.
    pub(crate) fn set_interface_own(&mut self, scope: &Scope, key: InterfaceKey, is_own: bool) {
        if scope.is_everywhere() {
            return;
        }
        let shown = self.model.shown_interface();
        let value = is_own
            .then(|| {
                shown
                    .said_for(scope, key)
                    .map(|(_, value)| value.clone())
                    .or_else(|| self.form.as_ref()?.default_at(key))
            })
            .flatten();
        if let Some(edit) = interface_changes::own(scope, key, value) {
            self.edit_interface(vec![edit]);
        }
    }

    /// Puts every interface setting back to the value vaht has built in, and
    /// takes away every output's and workspace's own.
    pub(crate) fn reset_interface(&mut self) {
        self.edit_interface(interface_changes::reset());
    }

    /// Makes `edits` to the interface settings shown.
    ///
    /// It sends them to vaht, unless the window keeps them for a profile not
    /// in use.
    pub(crate) fn edit_interface(&mut self, edits: Vec<ConfigEdit>) {
        match self.model.edit_interface(edits) {
            Ok(edits) if edits.is_empty() => {}
            Ok(edits) => self.send(Command::EditSettings(edits)),
            Err(why) => self.problem = Some(why),
        }
    }

    /// Returns what the Profile tab calls the interface setting at `key`.
    ///
    /// It is the tables it is in, then its own name ("Windows: Frame:
    /// Handle").
    pub(crate) fn interface_title(&self, key: InterfaceKey) -> String {
        self.form
            .as_ref()
            .map_or_else(|| key.join("."), |form| form.labels_along(key).join(": "))
    }
}
