//! Where a choice of look or wallpaper applies, and which of several an
//! output shows.
//!
//! Every output has a usual choice and may have others for particular
//! workspaces; so may any one output, in their place. An output with a choice
//! of its own shows its own: for the workspace shown if it has one for it,
//! else its usual one. Only where it has neither does it show every output's,
//! again the workspace's first.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::WorkspaceNumber;

/// Where a choice applies: every output or one, on every workspace or one.
/// The default is every output on every workspace.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize, JsonSchema,
)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    /// The connector of the one output.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    /// The one workspace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<WorkspaceNumber>,
}

impl Scope {
    /// Returns the output `connector`, on every workspace.
    #[must_use]
    pub fn output(connector: &str) -> Self {
        Self {
            output: Some(connector.to_owned()),
            workspace: None,
        }
    }

    /// Returns what the output `connector` shows on `workspace` (none: on a
    /// workspace without choices of its own), and the scope that says so.
    /// `own` is that output's usual choice and those for workspaces, if it has
    /// a table; `every` is every output's.
    #[must_use]
    pub fn shown<C: Clone>(
        connector: &str,
        workspace: Option<WorkspaceNumber>,
        own: Option<(Option<C>, &BTreeMap<WorkspaceNumber, C>)>,
        (usual, workspaces): (C, &BTreeMap<WorkspaceNumber, C>),
    ) -> (Self, C) {
        if let Some((own_usual, own_workspaces)) = own {
            let scope = Self::output(connector);
            if let Some(choice) = workspace.and_then(|number| own_workspaces.get(&number)) {
                return (Self { workspace, ..scope }, choice.clone());
            }
            if let Some(own_usual) = own_usual {
                return (scope, own_usual);
            }
        }
        match workspace.and_then(|number| workspaces.get(&number)) {
            Some(choice) => {
                let scope = Self {
                    output: None,
                    workspace,
                };
                (scope, choice.clone())
            }
            None => (Self::default(), usual),
        }
    }

    /// Returns each choice of the output `connector` (none: of every output)
    /// and its scope: `usual`, if there is one, then those of `workspaces`.
    pub fn choices<'choices, C: Clone + 'choices>(
        connector: Option<&'choices str>,
        usual: Option<C>,
        workspaces: &'choices BTreeMap<WorkspaceNumber, C>,
    ) -> impl Iterator<Item = (Self, C)> + 'choices {
        let at = move |workspace| Self {
            output: connector.map(str::to_owned),
            workspace,
        };
        usual.map(|choice| (at(None), choice)).into_iter().chain(
            workspaces
                .iter()
                .map(move |(number, choice)| (at(Some(*number)), choice.clone())),
        )
    }

    /// Returns the key of the setting `rest` within a style's choice
    /// (`["style"]`), as its parts; with none, the key of the whole choice.
    #[must_use]
    pub fn look_key(&self, rest: &[&str]) -> Vec<String> {
        self.key(&[], "workspace_styles", rest)
    }

    /// Returns the key of the setting `rest` within a wallpaper's choice, as
    /// [`Self::look_key`] does a style's.
    #[must_use]
    pub fn wallpaper_key(&self, rest: &[&str]) -> Vec<String> {
        self.key(&["wallpaper"], "workspaces", rest)
    }

    /// Returns the key of the interface setting `rest` for the scope: as it
    /// is for every output on every workspace (`taskbar.edge`), else within
    /// the `interface` table (`interface.outputs.DP-2.taskbar.edge`).
    #[must_use]
    pub fn interface_key<Part: AsRef<str>>(&self, rest: &[Part]) -> Vec<String> {
        let rest: Vec<&str> = rest.iter().map(AsRef::as_ref).collect();
        if self.is_everywhere() {
            return rest.iter().map(|part| (*part).to_owned()).collect();
        }
        self.key(&["interface"], "workspaces", &rest)
    }

    /// Returns the parts that lead to the scope's own table of interface
    /// settings, within that `interface` table or a profile's: none for
    /// every output on every workspace, `outputs.DP-2`, `workspaces.2`,
    /// `outputs.DP-2.workspaces.2`.
    #[must_use]
    pub fn interface_table(&self) -> Vec<String> {
        self.key(&[], "workspaces", &[])
    }

    /// Returns it and each wider scope an output takes a setting from where
    /// it says none, narrowest first: an output on a workspace, the output,
    /// the workspace, then every output on every workspace.
    #[must_use]
    pub fn widening(&self) -> Vec<Self> {
        let mut scopes = vec![self.clone()];
        if self.output.is_some() && self.workspace.is_some() {
            scopes.push(Self {
                workspace: None,
                ..self.clone()
            });
            scopes.push(Self {
                output: None,
                ..self.clone()
            });
        }
        if !self.is_everywhere() {
            scopes.push(Self::default());
        }
        scopes
    }

    /// Returns whether it is every output on every workspace.
    #[must_use]
    pub const fn is_everywhere(&self) -> bool {
        self.output.is_none() && self.workspace.is_none()
    }

    /// Returns the key of `rest` in the table `within`, whose choices for
    /// every output on a workspace are in `workspaces_table`.
    fn key(&self, within: &[&str], workspaces_table: &str, rest: &[&str]) -> Vec<String> {
        let number = self.workspace.map(|number| number.to_string());
        let table = match (&self.output, &number) {
            (None, None) => Vec::new(),
            (None, Some(number)) => vec![workspaces_table, number],
            (Some(connector), None) => vec!["outputs", connector],
            (Some(connector), Some(number)) => {
                vec!["outputs", connector, "workspaces", number]
            }
        };
        within
            .iter()
            .copied()
            .chain(table)
            .chain(rest.iter().copied())
            .map(str::to_owned)
            .collect()
    }
}

/// Choices made for scopes, as the looks and the wallpapers are: each output
/// shows the choice of the narrowest scope that has one ([`Scope::shown`]).
pub trait Scoped {
    /// What is chosen for a scope.
    type Choice;

    /// Returns what the output `connector` shows on `workspace` (none: on a
    /// workspace without choices of its own), and the scope that says so.
    fn shown_on(
        &self,
        connector: &str,
        workspace: Option<WorkspaceNumber>,
    ) -> (Scope, Self::Choice);

    /// Returns each scope with a choice of its own, every output's on every
    /// workspace first.
    fn scopes(&self) -> Vec<Scope>;

    /// Returns whether `scope` has a choice of its own.
    fn has_own(&self, scope: &Scope) -> bool {
        self.scopes().contains(scope)
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroUsize;

    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::everywhere(None, None, "wallpaper.image", "image")]
    #[case::a_workspace(
        None,
        Some(2),
        "wallpaper.workspaces.2.image",
        "workspace_styles.2.image"
    )]
    #[case::an_output(
        Some("DP-2"),
        None,
        "wallpaper.outputs.DP-2.image",
        "outputs.DP-2.image"
    )]
    #[case::both(
        Some("DP-2"),
        Some(2),
        "wallpaper.outputs.DP-2.workspaces.2.image",
        "outputs.DP-2.workspaces.2.image"
    )]
    fn a_choices_settings_have_their_keys(
        #[case] output: Option<&str>,
        #[case] workspace: Option<usize>,
        #[case] wallpaper: &str,
        #[case] look: &str,
    ) {
        let scope = Scope {
            output: output.map(str::to_owned),
            workspace: workspace
                .map(|number| WorkspaceNumber::new(NonZeroUsize::new(number).expect("from 1"))),
        };
        assert_eq!(scope.wallpaper_key(&["image"]).join("."), wallpaper);
        assert_eq!(scope.look_key(&["image"]).join("."), look);
    }
}
