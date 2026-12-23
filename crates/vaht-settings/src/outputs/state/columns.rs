//! What the Style, Wallpaper and Interface tabs show around their two columns.
//!
//! Where a change goes, the workspace they are for, and every other scope with
//! a choice of its own, to go to.

use std::collections::BTreeSet;
use std::num::NonZeroUsize;

use vaht_ipc::{Scope, WorkspaceNumber};
use vaht_settings_model::outputs::scoped::ScopeColumns;
use vaht_settings_model::outputs::{ChangeTarget, Part};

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
