//! What the Style, Wallpaper and Interface tabs show around their choices.
//!
//! Where a change goes, the workspace they are for, the scopes listed, and every
//! other scope with a choice of its own, to go to.

use std::collections::BTreeSet;
use std::num::NonZeroUsize;

use vaht_ipc::{OutputKey, Scope, Scoped, WorkspaceNumber};
use vaht_settings_model::outputs::scoped::ListedScopes;
use vaht_settings_model::outputs::{ArrangedOutput, ChangeTarget, Part};

use super::Outputs;
use crate::outputs::link::Link;

/// What the list calls every workspace.
const EVERY_WORKSPACE: &str = "All workspaces";

/// Where a change on a scoped tab goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Target {
    /// Into the default settings: no profile is shown.
    Settings,
    /// Into the profile of this name, which has its own.
    Profile(String),
    /// Into the default settings, which the profile of this name uses, having
    /// none of its own.
    Shared(String),
}

/// A workspace a tab's list can be for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WorkspaceChoice {
    /// It; none for every one.
    pub(crate) number: Option<WorkspaceNumber>,
    /// What the list calls it.
    pub(crate) title: String,
}

/// What people are told of something that can be chosen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Offered<T> {
    /// What choosing it chooses.
    pub(crate) value: T,
    /// What it is called.
    pub(crate) title: String,
}

impl<L: Link> Outputs<L> {
    /// Returns where a change of `part` goes.
    pub(crate) fn target(&self, part: Part) -> Target {
        let Some(name) = self.selected_name() else {
            return Target::Settings;
        };
        match self.model.change_target(part) {
            ChangeTarget::Profile => Target::Profile(name.to_owned()),
            ChangeTarget::Settings => Target::Shared(name.to_owned()),
        }
    }

    /// Returns the scopes a tab lists the choices of, `choices`: every output's
    /// and each output's, on the workspace chosen.
    pub(crate) fn listed_scopes(&self, choices: &impl Scoped) -> ListedScopes {
        let outputs = self.model.arrangement().outputs();
        ListedScopes::of(
            outputs.iter().map(ArrangedOutput::connector),
            self.scoped_workspace,
            choices,
            &self.model.displays(),
            self.output_key,
        )
    }

    /// Returns what a tab's list calls `scope` of `choices`, on the workspace
    /// chosen above it: `Default`, `DP-2`.
    pub(crate) fn listed_title(&self, scope: &Scope, choices: &impl Scoped) -> String {
        scope.output.as_deref().map_or_else(
            || "Default".to_owned(),
            |table| {
                self.model
                    .output_title(table, choices, self.output_key)
                    .unwrap_or_else(|| format!("{table} (not connected)"))
            },
        )
    }

    /// Returns the one output pictured that `scope` is of, by connector; none
    /// for every output's, and for a display on several or on none.
    fn output_of(&self, scope: &Scope) -> Option<String> {
        let is_pictured = |name: &str| self.model.arrangement().output(name).is_some();
        let table = scope.output.as_deref()?;
        if is_pictured(table) {
            return Some(table.to_owned());
        }
        let displays = self.model.displays();
        let mut outputs = displays
            .connectors_of(table)
            .filter(|connector| is_pictured(connector));
        outputs
            .next()
            .filter(|_| outputs.next().is_none())
            .map(str::to_owned)
    }

    /// Returns the selected output's scope on the workspace chosen, or every
    /// output's with none selected.
    pub(super) fn selected_scope(&self) -> Scope {
        Scope {
            output: self.output.clone(),
            workspace: self.scoped_workspace,
        }
    }

    /// Selects the output of `scope`, if it is of one that is pictured.
    pub(super) fn select_scope(&mut self, scope: &Scope) {
        if let Some(connector) = self.output_of(scope) {
            self.select_output(&connector);
        }
    }

    /// Returns the workspace the lists are for; none for every one.
    pub(crate) const fn scoped_workspace(&self) -> Option<WorkspaceNumber> {
        self.scoped_workspace
    }

    /// Returns the workspaces the lists can be for, every one first; those
    /// in `with_own` are marked as having choices of their own.
    pub(crate) fn workspace_choices(
        &self,
        with_own: &BTreeSet<WorkspaceNumber>,
    ) -> Vec<WorkspaceChoice> {
        let mut numbers: Vec<WorkspaceNumber> = self
            .workspaces
            .iter()
            .filter_map(|workspace| NonZeroUsize::new(workspace.number))
            .map(WorkspaceNumber::new)
            .chain(with_own.iter().copied())
            .collect();
        numbers.sort_unstable();
        numbers.dedup();
        let title = |number: WorkspaceNumber| {
            let name = self
                .workspaces
                .iter()
                .find(|workspace| workspace.number == number.get().get())
                .map(|workspace| workspace.name.as_str())
                .filter(|name| *name != number.to_string());
            let mut title = match name {
                Some(name) => format!("Workspace {number} ({name})"),
                None => format!("Workspace {number}"),
            };
            if with_own.contains(&number) {
                title.push_str(" · has its own");
            }
            title
        };
        std::iter::once(WorkspaceChoice {
            number: None,
            title: EVERY_WORKSPACE.to_owned(),
        })
        .chain(numbers.into_iter().map(|number| WorkspaceChoice {
            number: Some(number),
            title: title(number),
        }))
        .collect()
    }

    /// Has the lists be for `workspace`; none for every one.
    pub(crate) const fn choose_workspace(&mut self, workspace: Option<WorkspaceNumber>) {
        self.scoped_workspace = workspace;
    }

    /// Returns what an output's own choices in the lists are made for.
    pub(crate) const fn output_key(&self) -> OutputKey {
        self.output_key
    }

    /// Has an output's own choices in the lists be made for what `key` says.
    pub(crate) const fn choose_output_key(&mut self, key: OutputKey) {
        self.output_key = key;
    }

    /// Returns whether an output has a display to make its choices for, so that
    /// there is something to choose between.
    pub(crate) fn has_output_keys(&self) -> bool {
        let displays = self.model.displays();
        self.model
            .arrangement()
            .outputs()
            .iter()
            .map(ArrangedOutput::connector)
            .any(|connector| displays.table_for_new(connector) != connector)
    }

    /// Shows `scope` in the lists: its output selected, and its workspace
    /// chosen.
    pub(crate) fn show_scope(&mut self, scope: &Scope) {
        if let Some(output) = &scope.output {
            self.output = self.output_of(scope).or_else(|| Some(output.clone()));
        }
        self.scoped_workspace = scope.workspace;
    }
}
