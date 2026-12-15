//! Looks: the styles vaht draws with, as settings and output profiles name
//! them.
//!
//! A [`LookChoice`] is one style and its options. A [`Look`] is a whole
//! look: the choice every output has on every workspace, and those particular
//! workspaces, outputs ([`OutputLook`]) and workspaces of an output have in
//! its place, each of them a [`Scope`], which also says which an output shows.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{DialogColors, Scope, Scoped, WorkspaceNumber};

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
    /// What vaht's own windows are colored by there; as every output's on
    /// every workspace when absent, which is the style when that is absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dialog_colors: Option<DialogColors>,
}

impl LookChoice {
    /// The style used where none is named.
    pub const DEFAULT_STYLE: &str = "default";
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
    /// What vaht's own windows are colored by there; as every output's on
    /// every workspace when absent, which is the style when that is absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dialog_colors: Option<DialogColors>,
    /// The workspaces on which the output has a choice of its own.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub workspaces: BTreeMap<WorkspaceNumber, LookChoice>,
}

impl OutputLook {
    /// Returns the output's usual choice; none for one that says nothing of
    /// it, which where it names no workspace shows every output's.
    #[must_use]
    pub fn usual(&self) -> Option<LookChoice> {
        let has_one =
            self.style.is_some() || !self.style_options.is_empty() || self.dialog_colors.is_some();
        has_one.then(|| LookChoice {
            style: self.style.clone(),
            style_options: self.style_options.clone(),
            dialog_colors: self.dialog_colors.clone(),
        })
    }
}

impl From<LookChoice> for OutputLook {
    fn from(usual: LookChoice) -> Self {
        Self {
            style: usual.style,
            style_options: usual.style_options,
            dialog_colors: usual.dialog_colors,
            workspaces: BTreeMap::new(),
        }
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
    /// What vaht's own windows are colored by there; the style when absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dialog_colors: Option<DialogColors>,
    /// The workspaces on which every output without a choice of its own has
    /// another.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub workspace_styles: BTreeMap<WorkspaceNumber, LookChoice>,
    /// The outputs, by connector, with choices of their own.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub outputs: BTreeMap<String, OutputLook>,
}

impl Look {
    /// The keys of `settings.toml` a look is made of.
    pub const KEYS: [&str; 5] = [
        "style",
        "style_options",
        "dialog_colors",
        "workspace_styles",
        "outputs",
    ];

    /// Returns the choice of every output on every workspace.
    #[must_use]
    pub fn common(&self) -> LookChoice {
        LookChoice {
            style: self.style.clone(),
            style_options: self.style_options.clone(),
            dialog_colors: self.dialog_colors.clone(),
        }
    }

    /// Returns what colors vaht's windows on the output `connector` on
    /// `workspace`: what is said for there, else for every output.
    #[must_use]
    pub fn dialog_colors_on(
        &self,
        connector: &str,
        workspace: Option<WorkspaceNumber>,
    ) -> DialogColors {
        let (_, shown) = self.shown_on(connector, workspace);
        shown
            .dialog_colors
            .or_else(|| self.dialog_colors.clone())
            .unwrap_or_default()
    }

    /// Returns what the output `connector` shows on `workspace` (none: on a
    /// workspace without choices of its own), and the scope that says so.
    #[must_use]
    pub fn shown_on(
        &self,
        connector: &str,
        workspace: Option<WorkspaceNumber>,
    ) -> (Scope, LookChoice) {
        let own = self
            .outputs
            .get(connector)
            .map(|own| (own.usual(), &own.workspaces));
        Scope::shown(
            connector,
            workspace,
            own,
            (self.common(), &self.workspace_styles),
        )
    }

    /// Returns every choice made and its scope, the common one first.
    pub fn choices(&self) -> impl Iterator<Item = (Scope, LookChoice)> + '_ {
        let common = Scope::choices(None, Some(self.common()), &self.workspace_styles);
        let outputs = self.outputs.iter().flat_map(|(connector, own)| {
            Scope::choices(Some(connector), own.usual(), &own.workspaces)
        });
        common.chain(outputs)
    }

    /// Returns every workspace some choice is for.
    pub fn workspaces_named(&self) -> impl Iterator<Item = WorkspaceNumber> + '_ {
        self.workspace_styles
            .keys()
            .chain(self.outputs.values().flat_map(|own| own.workspaces.keys()))
            .copied()
    }
}

impl Scoped for Look {
    type Choice = LookChoice;

    fn shown_on(&self, connector: &str, workspace: Option<WorkspaceNumber>) -> (Scope, LookChoice) {
        Self::shown_on(self, connector, workspace)
    }

    fn scopes(&self) -> Vec<Scope> {
        self.choices().map(|(scope, _)| scope).collect()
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

    #[test]
    fn dialog_colors_are_what_is_said_there_else_for_every_output() {
        let mut light = choice("dell");
        light.dialog_colors = Some(DialogColors::Light);
        let look = Look {
            dialog_colors: Some(DialogColors::Dark),
            outputs: BTreeMap::from([
                ("DP-1".to_owned(), OutputLook::from(light)),
                ("DP-2".to_owned(), OutputLook::from(choice("dell"))),
            ]),
            ..Look::default()
        };
        assert_eq!(look.dialog_colors_on("DP-1", None), DialogColors::Light);
        assert_eq!(look.dialog_colors_on("DP-2", None), DialogColors::Dark);
        assert_eq!(look.dialog_colors_on("eDP-1", None), DialogColors::Dark);
        assert_eq!(
            Look::default().dialog_colors_on("eDP-1", None),
            DialogColors::MatchStyle
        );
    }
}
