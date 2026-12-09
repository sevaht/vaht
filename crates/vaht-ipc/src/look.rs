//! Looks: the styles vaht draws with, as settings and output profiles name
//! them.
//!
//! A [`LookChoice`] is one style and its options. A [`Look`] is a whole
//! look: the choice every output has on every workspace, and those particular
//! workspaces, outputs ([`OutputLook`]) and workspaces of an output have in
//! its place, each of them a [`LookScope`].
//!
//! An output with a choice of its own shows its own: for the workspace shown
//! if it has one for it, else its usual one. Only where it has neither does
//! it show every output's, again the workspace's first.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::WorkspaceNumber;

/// A style and the choices of its options.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct LookChoice {
    /// The style: `styles/<name>.toml`; `default` when absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-vaht-names" = "styles"))]
    pub style: Option<String>,
    /// The choice made of each option the style declares; one left out has
    /// its default choice.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub style_options: BTreeMap<String, String>,
}

/// An output's own choices.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct OutputLook {
    /// The output's usual style; `default` when absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-vaht-names" = "styles"))]
    pub style: Option<String>,
    /// The choices of that style's options.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub style_options: BTreeMap<String, String>,
    /// The workspaces on which the output has a choice of its own.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub workspaces: BTreeMap<WorkspaceNumber, LookChoice>,
}

impl OutputLook {
    /// Returns the output's usual choice; none for one naming no style and
    /// no option, which where it names no workspace shows every output's.
    #[must_use]
    pub fn usual(&self) -> Option<LookChoice> {
        let has_one = self.style.is_some() || !self.style_options.is_empty();
        has_one.then(|| LookChoice {
            style: self.style.clone(),
            style_options: self.style_options.clone(),
        })
    }
}

impl From<LookChoice> for OutputLook {
    fn from(usual: LookChoice) -> Self {
        Self {
            style: usual.style,
            style_options: usual.style_options,
            workspaces: BTreeMap::new(),
        }
    }
}

/// Where a choice of look applies: every output or one, on every workspace or
/// one. The default is every output on every workspace.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize, JsonSchema,
)]
#[serde(deny_unknown_fields)]
pub struct LookScope {
    /// The connector of the one output.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    /// The one workspace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<WorkspaceNumber>,
}

impl LookScope {
    /// Returns the output `connector`, on every workspace.
    #[must_use]
    pub fn output(connector: &str) -> Self {
        Self {
            output: Some(connector.to_owned()),
            workspace: None,
        }
    }

    /// Returns the setting's key, as its parts, `rest` being its parts within
    /// a look's choice (`["style"]`); with none, the key of the whole choice.
    #[must_use]
    pub fn key(&self, rest: &[&str]) -> Vec<String> {
        let workspace = self.workspace.map(|number| number.to_string());
        let table = match (&self.output, &workspace) {
            (None, None) => Vec::new(),
            (None, Some(number)) => vec!["workspace_styles", number],
            (Some(connector), None) => vec!["outputs", connector],
            (Some(connector), Some(number)) => {
                vec!["outputs", connector, "workspaces", number]
            }
        };
        table
            .into_iter()
            .chain(rest.iter().copied())
            .map(str::to_owned)
            .collect()
    }
}

/// What every output looks like.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Look {
    /// The style of every output without one of its own; `default` when
    /// absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
    /// The choices of that style's options.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub style_options: BTreeMap<String, String>,
    /// The workspaces on which every output without a choice of its own has
    /// another.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub workspace_styles: BTreeMap<WorkspaceNumber, LookChoice>,
    /// The outputs, by connector, with choices of their own.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub outputs: BTreeMap<String, OutputLook>,
}

impl Look {
    /// Returns the choice of every output on every workspace.
    #[must_use]
    pub fn common(&self) -> LookChoice {
        LookChoice {
            style: self.style.clone(),
            style_options: self.style_options.clone(),
        }
    }

    /// Returns what the output `connector` shows on `workspace` (none: on a
    /// workspace without choices of its own), and the scope that says so.
    #[must_use]
    pub fn shown_on(
        &self,
        connector: &str,
        workspace: Option<WorkspaceNumber>,
    ) -> (LookScope, LookChoice) {
        let at = |output: Option<&str>, workspace| LookScope {
            output: output.map(str::to_owned),
            workspace,
        };
        if let Some(own) = self.outputs.get(connector) {
            if let Some(choice) = workspace.and_then(|number| own.workspaces.get(&number)) {
                return (at(Some(connector), workspace), choice.clone());
            }
            if let Some(usual) = own.usual() {
                return (at(Some(connector), None), usual);
            }
        }
        match workspace.and_then(|number| self.workspace_styles.get(&number)) {
            Some(choice) => (at(None, workspace), choice.clone()),
            None => (LookScope::default(), self.common()),
        }
    }

    /// Returns every choice made and its scope, the common one first.
    pub fn choices(&self) -> impl Iterator<Item = (LookScope, LookChoice)> + '_ {
        let common = (LookScope::default(), self.common());
        let workspaces = self.workspace_styles.iter().map(|(number, choice)| {
            let scope = LookScope {
                output: None,
                workspace: Some(*number),
            };
            (scope, choice.clone())
        });
        let outputs = self.outputs.iter().flat_map(|(connector, own)| {
            let usual = own
                .usual()
                .map(|choice| (LookScope::output(connector), choice));
            let particular = own.workspaces.iter().map(|(number, choice)| {
                let scope = LookScope {
                    output: Some(connector.clone()),
                    workspace: Some(*number),
                };
                (scope, choice.clone())
            });
            usual.into_iter().chain(particular)
        });
        std::iter::once(common).chain(workspaces).chain(outputs)
    }

    /// Returns every workspace some choice is for.
    pub fn workspaces_named(&self) -> impl Iterator<Item = WorkspaceNumber> + '_ {
        self.workspace_styles
            .keys()
            .chain(self.outputs.values().flat_map(|own| own.workspaces.keys()))
            .copied()
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroUsize;

    use rstest::rstest;

    use super::*;

    /// A choice of the style `name`.
    fn choice(name: &str) -> LookChoice {
        LookChoice {
            style: Some(name.to_owned()),
            ..LookChoice::default()
        }
    }

    /// Workspace `number`.
    fn workspace(number: usize) -> WorkspaceNumber {
        WorkspaceNumber::new(NonZeroUsize::new(number).expect("from 1"))
    }

    #[rstest]
    #[case::every_outputs("HDMI-A-1", 1, "common")]
    #[case::every_outputs_on_a_workspace("HDMI-A-1", 2, "two")]
    #[case::an_outputs_own_beats_a_workspaces("DP-2", 2, "dell")]
    #[case::an_outputs_own_on_a_workspace("DP-2", 3, "dell three")]
    #[case::one_with_a_workspace_alone_elsewhere("eDP-1", 2, "two")]
    #[case::one_with_a_workspace_alone_there("eDP-1", 3, "panel three")]
    fn an_output_shows_its_own_choice_before_every_outputs(
        #[case] connector: &str,
        #[case] number: usize,
        #[case] expected: &str,
    ) {
        let mut dell = OutputLook::from(choice("dell"));
        dell.workspaces.insert(workspace(3), choice("dell three"));
        let panel = OutputLook {
            workspaces: BTreeMap::from([(workspace(3), choice("panel three"))]),
            ..OutputLook::default()
        };
        let look = Look {
            style: Some("common".to_owned()),
            workspace_styles: BTreeMap::from([(workspace(2), choice("two"))]),
            outputs: BTreeMap::from([("DP-2".to_owned(), dell), ("eDP-1".to_owned(), panel)]),
            ..Look::default()
        };
        let (scope, shown) = look.shown_on(connector, Some(workspace(number)));
        assert_eq!(shown, choice(expected));
        assert!(
            look.choices()
                .any(|made| made == (scope.clone(), shown.clone())),
            "{scope:?}"
        );
    }
}
