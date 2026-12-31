//! Looks: the styles vaht draws with, as settings and output profiles name
//! them.
//!
//! A [`LookChoice`] is one style and its options. A [`Look`] is a whole
//! look: the choice every output has on every workspace, and those particular
//! workspaces, outputs ([`OutputLook`]) and workspaces of an output have in
//! its place, each of them a [`Scope`](crate::Scope); [`Scoped`] says which an output shows.
//!
//! A choice says only what differs from what it starts from: a style, a
//! variant of one, or without either the next wider choice.
//! [`LookWithVariants`](crate::LookWithVariants) says what each scope shows.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{CommonChoices, DialogTheme, OwnChoices, Scoped, StyleBase, WorkspaceNumber};

/// A style and the choices of its options.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct LookChoice {
    /// The style it starts from: `styles/<name>.toml`.
    ///
    /// Without it and a variant, it starts from the next wider choice as that
    /// is, and from the style `default` where there is none.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-vaht-names" = "styles"))]
    pub style: Option<String>,
    /// The variant of the style it starts from, by its name in
    /// `style_variants`; the style as it is when absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style_variant: Option<String>,
    /// The choice made of each option the style declares.
    ///
    /// One left out is as what the choice starts from has it.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub style_options: BTreeMap<String, String>,
    /// The GTK theme vaht's own windows are drawn in there.
    ///
    /// When absent it is as the next wider choice's, and the desktop's where
    /// none names one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dialog_theme: Option<DialogTheme>,
}

impl LookChoice {
    /// The style used where none is named.
    pub const DEFAULT_STYLE: &str = "default";

    /// Returns the name of the style it chooses.
    #[must_use]
    pub fn style_name(&self) -> &str {
        self.style.as_deref().unwrap_or(Self::DEFAULT_STYLE)
    }

    /// Returns whether it says what it starts from; if not, it starts from the
    /// next wider choice.
    #[must_use]
    pub const fn names_base(&self) -> bool {
        self.style.is_some() || self.style_variant.is_some()
    }

    /// Returns the base it names, of the default style if it names no style.
    #[must_use]
    pub fn base(&self) -> StyleBase {
        StyleBase {
            style: self.style_name().to_owned(),
            style_variant: self.style_variant.clone(),
        }
    }

    /// Returns whether it says nothing at all, so is no choice.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// An output's own choices.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct OutputLook {
    /// The style the output usually starts from; without it and a variant, it
    /// starts from every output's look.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-vaht-names" = "styles"))]
    pub style: Option<String>,
    /// The variant of that style, by its name in `style_variants`; the style as
    /// it is when absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style_variant: Option<String>,
    /// The choices of that style's options; one left out is as what it starts
    /// from has it.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub style_options: BTreeMap<String, String>,
    /// The GTK theme vaht's own windows are drawn in there; every output's
    /// when absent.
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
        let usual = LookChoice {
            style: self.style.clone(),
            style_variant: self.style_variant.clone(),
            style_options: self.style_options.clone(),
            dialog_theme: self.dialog_theme.clone(),
        };
        (!usual.is_empty()).then_some(usual)
    }
}

impl From<LookChoice> for OutputLook {
    fn from(usual: LookChoice) -> Self {
        Self {
            style: usual.style,
            style_variant: usual.style_variant,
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
    /// The variant of that style, by its name in `style_variants`; the style as
    /// it is when absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style_variant: Option<String>,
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
    pub const KEYS: [&str; 6] = [
        "style",
        "style_variant",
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
            style_variant: self.style_variant.clone(),
            style_options: self.style_options.clone(),
            dialog_theme: self.dialog_theme.clone(),
        }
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

    fn says_something(choice: &LookChoice) -> bool {
        !choice.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroUsize;

    use rstest::rstest;

    use super::*;
    use crate::Scope;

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
        assert_eq!(look.choice_of(&shown.scope), Some(choice(expected)));
    }

    #[test]
    fn a_choice_that_says_nothing_is_none() {
        let look: Look = serde_json::from_value(serde_json::json!({
            "workspace_styles": { "2": {}, "3": { "style_variant": "night" } },
            "outputs": { "DP-2": { "style_options": {}, "workspaces": { "2": {} } } },
        }))
        .expect("the test's JSON has the type's shape");
        let third = Scope {
            output: None,
            workspace: Some(workspace(3)),
        };
        assert_eq!(look.scopes(), [Scope::default(), third]);
        assert_eq!(
            look.shown_on("DP-2", Some(workspace(2))).scope,
            Scope::default()
        );
    }
}
