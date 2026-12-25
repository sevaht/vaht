//! Looks: the styles vaht draws with, as settings and output profiles name
//! them.
//!
//! A [`LookChoice`] is one style and its options. A [`Look`] is a whole
//! look: the choice every output has on every workspace, and those particular
//! workspaces, outputs ([`OutputLook`]) and workspaces of an output have in
//! its place, each of them a [`Scope`](crate::Scope); [`Scoped`] says which
//! an output shows.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{CommonChoices, DialogTheme, OwnChoices, Scoped, WorkspaceNumber};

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
    /// The GTK theme vaht's own windows are drawn in there.
    ///
    /// When absent it is as every output's on every workspace, which is the
    /// desktop's when that is absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dialog_theme: Option<DialogTheme>,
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
    /// The GTK theme vaht's own windows are drawn in there.
    ///
    /// When absent it is as every output's on every workspace, which is the
    /// desktop's when that is absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dialog_theme: Option<DialogTheme>,
    /// The workspaces on which the output has a choice of its own.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub workspaces: BTreeMap<WorkspaceNumber, LookChoice>,
}

impl OutputLook {
    /// Returns the output's usual choice.
    ///
    /// It is none for one that says nothing of it, which where it names no
    /// workspace shows every output's.
    #[must_use]
    pub fn usual(&self) -> Option<LookChoice> {
        let has_one =
            self.style.is_some() || !self.style_options.is_empty() || self.dialog_theme.is_some();
        has_one.then(|| LookChoice {
            style: self.style.clone(),
            style_options: self.style_options.clone(),
            dialog_theme: self.dialog_theme.clone(),
        })
    }
}

impl From<LookChoice> for OutputLook {
    fn from(usual: LookChoice) -> Self {
        Self {
            style: usual.style,
            style_options: usual.style_options,
            dialog_theme: usual.dialog_theme,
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
    /// The GTK theme vaht's own windows are drawn in; the desktop's when
    /// absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dialog_theme: Option<DialogTheme>,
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
        "dialog_theme",
        "workspace_styles",
        "outputs",
    ];

    /// Returns whether the setting at `key`, its parts, is part of a look.
    #[must_use]
    pub fn is_key<Part: AsRef<str>>(key: &[Part]) -> bool {
        key.first()
            .is_some_and(|first| Self::KEYS.contains(&first.as_ref()))
    }

    /// Returns the choice of every output on every workspace.
    #[must_use]
    pub fn common(&self) -> LookChoice {
        LookChoice {
            style: self.style.clone(),
            style_options: self.style_options.clone(),
            dialog_theme: self.dialog_theme.clone(),
        }
    }

    /// Returns the GTK theme of vaht's windows on the output `connector` on
    /// `workspace`: what is said for there, else for every output.
    #[must_use]
    pub fn dialog_theme_on(
        &self,
        connector: &str,
        workspace: Option<WorkspaceNumber>,
    ) -> DialogTheme {
        self.shown_on(connector, workspace)
            .choice
            .dialog_theme
            .or_else(|| self.dialog_theme.clone())
            .unwrap_or_default()
    }
}

impl Scoped for Look {
    type Choice = LookChoice;

    fn common_choices(&self) -> CommonChoices<'_, LookChoice> {
        CommonChoices {
            usual: self.common(),
            workspaces: &self.workspace_styles,
        }
    }

    fn own_choices(&self) -> impl Iterator<Item = (&str, OwnChoices<'_, LookChoice>)> {
        self.outputs.iter().map(|(connector, own)| {
            let choices = OwnChoices {
                usual: own.usual(),
                workspaces: &own.workspaces,
            };
            (connector.as_str(), choices)
        })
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
        WorkspaceNumber::new(NonZeroUsize::new(number).expect("the number is not zero"))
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
        let shown = look.shown_on(connector, Some(workspace(number)));
        assert_eq!(shown.choice, choice(expected));
        assert!(look.choices().contains(&shown), "{:?}", shown.scope);
    }

    #[test]
    fn a_dialog_theme_is_what_is_said_there_else_for_every_output() {
        let named = |name: &str| DialogTheme::Named(name.into());
        let mut contrast = choice("dell");
        contrast.dialog_theme = Some(named("HighContrast"));
        let look = Look {
            dialog_theme: Some(named("Adwaita")),
            outputs: BTreeMap::from([
                ("DP-1".to_owned(), OutputLook::from(contrast)),
                ("DP-2".to_owned(), OutputLook::from(choice("dell"))),
            ]),
            ..Look::default()
        };
        assert_eq!(look.dialog_theme_on("DP-1", None), named("HighContrast"));
        assert_eq!(look.dialog_theme_on("DP-2", None), named("Adwaita"));
        assert_eq!(look.dialog_theme_on("eDP-1", None), named("Adwaita"));
        assert_eq!(
            Look::default().dialog_theme_on("eDP-1", None),
            DialogTheme::MatchSystem
        );
    }
}
