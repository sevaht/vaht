//! What the Style, Wallpaper and Interface tabs show around their choices.
//!
//! Where a change goes, the workspace they are for, the scopes listed, and every
//! other scope with a choice of its own, to go to.

use std::collections::BTreeSet;
use std::num::NonZeroUsize;

use vaht_ipc::{Scope, Scoped, WorkspaceNumber};
use vaht_settings_model::outputs::scoped::{ListedScopes, ScopeColumns};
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

/// A workspace the columns can be for.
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
        )
    }

    /// Returns what a tab's list calls `scope`, on the workspace chosen above
    /// it: `Default`, `DP-2`.
    pub(crate) fn listed_title(&self, scope: &Scope) -> String {
        match &scope.output {
            None => "Default".to_owned(),
            Some(connector) if self.is_there(connector) => connector.clone(),
            Some(connector) => format!("{connector} (not connected)"),
        }
    }

    /// Returns whether the output `connector` is pictured and connected.
    fn is_there(&self, connector: &str) -> bool {
        self.model.arrangement().output(connector).is_some() && !self.model.is_missing(connector)
    }

    /// Returns the selected output's scope on the workspace chosen, or every
    /// output's with none selected.
    pub(super) fn selected_scope(&self) -> Scope {
        let columns = self.columns();
        columns.output.unwrap_or(columns.default)
    }

    /// Selects the output of `scope`, if it is of one that is pictured.
    pub(super) fn select_scope(&mut self, scope: &Scope) {
        if let Some(connector) = &scope.output
            && self.model.arrangement().output(connector).is_some()
        {
            self.select_output(connector);
        }
    }

    /// Returns the scopes of the two columns: every output's and the selected
    /// one's, on the workspace chosen.
    pub(crate) fn columns(&self) -> ScopeColumns {
        ScopeColumns::of(self.output.as_deref(), self.scoped_workspace)
    }

    /// Returns the workspace the columns are for; none for every one.
    pub(crate) const fn scoped_workspace(&self) -> Option<WorkspaceNumber> {
        self.scoped_workspace
    }

    /// Returns the workspaces the columns can be for, every one first; those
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

    /// Has the columns be for `workspace`; none for every one.
    pub(crate) const fn choose_workspace(&mut self, workspace: Option<WorkspaceNumber>) {
        self.scoped_workspace = workspace;
    }

    /// Shows `scope` in the columns: its output selected, and its workspace
    /// chosen.
    pub(crate) fn show_scope(&mut self, scope: &Scope) {
        if let Some(output) = &scope.output {
            self.output = Some(output.clone());
        }
        self.scoped_workspace = scope.workspace;
    }
}
