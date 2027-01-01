//! Where a choice of look or wallpaper applies, and which of several an
//! output shows.
//!
//! Every output has a usual choice and may have others for particular
//! workspaces; so may any one output, in their place. An output with a choice
//! of its own shows its own: for the workspace shown if it has one for it,
//! else its usual one. Only where it has neither does it show every output's,
//! again the workspace's first.

use std::collections::{BTreeMap, BTreeSet};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{ConfigPath, Wallpapers, WorkspaceNumber};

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

    /// Returns the key of the setting `rest` within a style's choice
    /// (`["style"]`).
    ///
    /// With none, it is the key of the scope's own choice, the table it is
    /// in. Every output's choice has none: its settings stand at the top of
    /// the file, among the others, so it is none then; and none if a part
    /// is empty.
    #[must_use]
    pub fn look_key(&self, rest: &[&str]) -> Option<ConfigPath> {
        ConfigPath::from_parts(self.key(&[], "workspace_styles", rest))
    }

    /// Returns the key of the setting `rest` within a wallpaper's choice, as
    /// [`Self::look_key`] does a style's.
    #[must_use]
    pub fn wallpaper_key(&self, rest: &[&str]) -> Option<ConfigPath> {
        ConfigPath::from_parts(self.key(&[Wallpapers::KEY], "workspaces", rest))
    }

    /// Returns the key of the interface setting `rest` for the scope.
    ///
    /// As it is for every output on every workspace (`taskbar.edge`), else
    /// within the `interface` table (`interface.outputs.DP-2.taskbar.edge`);
    /// none for no setting, as [`Self::look_key`] has it.
    #[must_use]
    pub fn interface_key<Part: AsRef<str>>(&self, rest: &[Part]) -> Option<ConfigPath> {
        let rest: Vec<&str> = rest.iter().map(AsRef::as_ref).collect();
        let parts = if self.is_everywhere() {
            rest.iter().map(|part| (*part).to_owned()).collect()
        } else {
            self.key(&["interface"], "workspaces", &rest)
        };
        ConfigPath::from_parts(parts)
    }

    /// Returns the parts that lead to the scope's own table of interface
    /// settings, within that `interface` table or a profile's.
    ///
    /// None for every output on every workspace, `outputs.DP-2`,
    /// `workspaces.2`, `outputs.DP-2.workspaces.2`.
    #[must_use]
    pub fn interface_table(&self) -> Vec<String> {
        self.key(&[], "workspaces", &[])
    }

    /// Returns it and each wider scope an output takes a setting from where it
    /// says none, narrowest first.
    ///
    /// An output on a workspace, the output, the workspace, then every output
    /// on every workspace.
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

/// A choice and the scope it is made for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopedChoice<C> {
    /// Where the choice applies.
    pub scope: Scope,
    /// What is chosen there.
    pub choice: C,
}

/// The choices every output shows where it has none of its own.
#[derive(Debug)]
pub struct CommonChoices<'table, C> {
    /// The choice on every workspace without one of its own.
    pub usual: C,
    /// The choices for particular workspaces.
    pub workspaces: &'table BTreeMap<WorkspaceNumber, C>,
}

/// The choices of one output's own table.
#[derive(Debug)]
pub struct OwnChoices<'table, C> {
    /// The output's usual choice; none for a table that names only
    /// workspaces, so that elsewhere the output shows every output's.
    pub usual: Option<C>,
    /// The output's choices for particular workspaces.
    pub workspaces: &'table BTreeMap<WorkspaceNumber, C>,
}

/// Choices made for scopes, as the looks and the wallpapers are.
///
/// Each output shows the choice of the narrowest scope that has one: its own
/// for the workspace shown, its own usual one, every output's for that
/// workspace, then every output's usual one. Implementations say only where
/// their choices are; the lookups are the trait's.
pub trait Scoped {
    /// What is chosen for a scope.
    type Choice: Clone;

    /// Returns every output's choices.
    fn common_choices(&self) -> CommonChoices<'_, Self::Choice>;

    /// Returns the choices of each output with a table of its own, by
    /// connector.
    fn own_choices(&self) -> impl Iterator<Item = (&str, OwnChoices<'_, Self::Choice>)>;

    /// Returns whether `choice` says anything: one that does not is none.
    fn says_something(_choice: &Self::Choice) -> bool {
        true
    }

    /// Returns the choices of the output `connector`, if it has a table of
    /// its own.
    fn own_choices_of(&self, connector: &str) -> Option<OwnChoices<'_, Self::Choice>> {
        self.own_choices()
            .find(|(own, _)| *own == connector)
            .map(|(_, choices)| choices)
    }

    /// Returns the choice made for `scope`, if it has one of its own.
    fn choice_of(&self, scope: &Scope) -> Option<Self::Choice> {
        self.choices()
            .into_iter()
            .find(|made| made.scope == *scope)
            .map(|made| made.choice)
    }

    /// Returns the choice made for the output `connector` on `workspace` by the
    /// narrowest scope with one, and that scope.
    ///
    /// With no workspace it is a workspace without choices of its own.
    fn shown_on(
        &self,
        connector: &str,
        workspace: Option<WorkspaceNumber>,
    ) -> ScopedChoice<Self::Choice> {
        let said = |workspaces: &BTreeMap<WorkspaceNumber, Self::Choice>| {
            workspace
                .and_then(|number| workspaces.get(&number))
                .filter(|choice| Self::says_something(choice))
                .cloned()
        };
        if let Some(own) = self.own_choices_of(connector) {
            let scope = Scope::output(connector);
            if let Some(choice) = said(own.workspaces) {
                return ScopedChoice {
                    scope: Scope { workspace, ..scope },
                    choice,
                };
            }
            if let Some(choice) = own.usual {
                return ScopedChoice { scope, choice };
            }
        }
        let common = self.common_choices();
        match said(common.workspaces) {
            Some(choice) => ScopedChoice {
                scope: Scope {
                    output: None,
                    workspace,
                },
                choice,
            },
            None => ScopedChoice {
                scope: Scope::default(),
                choice: common.usual,
            },
        }
    }

    /// Returns every choice made and its scope, every output's on every
    /// workspace first.
    fn choices(&self) -> Vec<ScopedChoice<Self::Choice>> {
        let common = self.common_choices();
        let mut choices = Vec::new();
        let mut add = |output: Option<&str>,
                       usual: Option<Self::Choice>,
                       workspaces: &BTreeMap<WorkspaceNumber, Self::Choice>| {
            let at = |workspace| Scope {
                output: output.map(str::to_owned),
                workspace,
            };
            choices.extend(usual.map(|choice| ScopedChoice {
                scope: at(None),
                choice,
            }));
            choices.extend(
                workspaces
                    .iter()
                    .filter(|(_, choice)| Self::says_something(choice))
                    .map(|(number, choice)| ScopedChoice {
                        scope: at(Some(*number)),
                        choice: choice.clone(),
                    }),
            );
        };
        add(None, Some(common.usual), common.workspaces);
        for (connector, own) in self.own_choices() {
            add(Some(connector), own.usual, own.workspaces);
        }
        choices
    }

    /// Returns each scope with a choice of its own, every output's on every
    /// workspace first.
    fn scopes(&self) -> Vec<Scope> {
        self.choices().into_iter().map(|made| made.scope).collect()
    }

    /// Returns whether `scope` has a choice of its own.
    fn has_own(&self, scope: &Scope) -> bool {
        self.choice_of(scope).is_some()
    }

    /// Returns the scope whose choice `scope` shows without one of its own;
    /// none for every output on every workspace.
    #[must_use]
    fn next_wider(&self, scope: &Scope) -> Option<Scope> {
        scope
            .widening()
            .into_iter()
            .skip(1)
            .find(|wider| self.has_own(wider))
    }

    /// Returns what to call showing what the next wider scope than `scope`
    /// does; none for every output on every workspace.
    ///
    /// `Same on every workspace` where that is the same output's, or every
    /// output's, without a workspace, else `Same as Default`.
    #[must_use]
    fn wider_title(&self, scope: &Scope) -> Option<&'static str> {
        let wider = self.next_wider(scope)?;
        Some(if wider.output == scope.output {
            "Same on every workspace"
        } else {
            "Same as Default"
        })
    }

    /// Returns whether the output `connector` shows a choice of its own on
    /// `workspace`.
    ///
    /// That is one it does not share with every output.
    fn is_own_on(&self, connector: &str, workspace: Option<WorkspaceNumber>) -> bool {
        self.shown_on(connector, workspace).scope.output.is_some()
    }

    /// Returns each workspace some choice is for.
    fn workspaces_with_own(&self) -> BTreeSet<WorkspaceNumber> {
        self.scopes()
            .into_iter()
            .filter_map(|scope| scope.workspace)
            .collect()
    }

    /// Returns whether the choice of `scope` shares its output's table with
    /// workspaces' choices.
    ///
    /// Such a choice is written a key at a time rather than as the whole table.
    fn shares_table_with_workspaces(&self, scope: &Scope) -> bool {
        scope.workspace.is_none()
            && scope
                .output
                .as_deref()
                .and_then(|connector| self.own_choices_of(connector))
                .is_some_and(|own| !own.workspaces.is_empty())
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
            workspace: workspace.map(|number| {
                WorkspaceNumber::new(NonZeroUsize::new(number).expect("the number is not zero"))
            }),
        };
        let written = |key: Option<ConfigPath>| key.map(|key| key.to_string());
        assert_eq!(
            written(scope.wallpaper_key(&["image"])).as_deref(),
            Some(wallpaper)
        );
        assert_eq!(written(scope.look_key(&["image"])).as_deref(), Some(look));
    }

    #[test]
    fn every_outputs_choice_has_no_table_of_its_own() {
        assert_eq!(Scope::default().look_key(&[]), None);
        assert_eq!(
            Scope::output("DP-2")
                .look_key(&[])
                .map(|key| key.to_string()),
            Some("outputs.DP-2".to_owned())
        );
    }
}
