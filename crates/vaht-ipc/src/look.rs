//! Looks: the styles vaht draws with, as settings and output profiles name
//! them.
//!
//! A [`LookChoice`] is one style and its options. A [`Look`] is a whole
//! look: the choice every output has on every workspace, and those particular
//! workspaces, outputs ([`OutputLook`]) and workspaces of an output have in
//! its place, each of them a [`Scope`]; [`Scoped`] says which an output shows.
//!
//! A narrower choice says only what differs: what it leaves out is as the next
//! wider one of the same style has it ([`Look::resolved`], [`MatchedLook`]).

use std::collections::{BTreeMap, BTreeSet};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{CommonChoices, DialogTheme, OwnChoices, Scope, Scoped, ScopedChoice, WorkspaceNumber};

/// A style and the choices of its options.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct LookChoice {
    /// The style: `styles/<name>.toml`; the next wider choice's when absent,
    /// and `default` where none names one.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-vaht-names" = "styles"))]
    pub style: Option<String>,
    /// The choice made of each option the style declares.
    ///
    /// One left out is as the next wider choice of the same style has it, and
    /// the style's default where none names it.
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

    /// Returns it with what it leaves out as `wider` has it.
    ///
    /// The options of another style are not taken: they are not this one's.
    fn over(self, wider: Self) -> Self {
        let is_same_style = self
            .style
            .as_ref()
            .is_none_or(|style| style == wider.style_name());
        let mut style_options = if is_same_style {
            wider.style_options
        } else {
            BTreeMap::new()
        };
        style_options.extend(self.style_options);
        Self {
            style: self.style.or(wider.style),
            style_options,
            dialog_theme: self.dialog_theme.or(wider.dialog_theme),
        }
    }
}

/// What a narrower choice of look matches where it says nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchedLook {
    /// The next wider scope with a choice.
    pub scope: Scope,
    /// What the narrower one shows of all it leaves out, in its own style.
    pub choice: LookChoice,
    /// The options the narrower one says itself, which match nothing.
    pub own_options: BTreeSet<String>,
}

impl MatchedLook {
    /// Returns whether the option `name` is left to match.
    #[must_use]
    pub fn is_matching(&self, name: &str) -> bool {
        !self.own_options.contains(name)
    }

    /// Returns what to call matching it: `Match default`, `Match DP-2`,
    /// `Match workspace 2`.
    #[must_use]
    pub fn title(&self) -> String {
        match (&self.scope.output, self.scope.workspace) {
            (Some(connector), _) => format!("Match {connector}"),
            (None, Some(number)) => format!("Match workspace {number}"),
            (None, None) => "Match default".to_owned(),
        }
    }
}

/// An output's own choices.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct OutputLook {
    /// The output's usual style; every output's when absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-vaht-names" = "styles"))]
    pub style: Option<String>,
    /// The choices of that style's options; one left out is as every
    /// output's, if they have the same style.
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
            .unwrap_or_default()
    }

    /// Returns what `scope` shows: its own choice, and what that leaves out as
    /// each wider scope has it, the next wider first.
    #[must_use]
    pub fn resolved(&self, scope: &Scope) -> LookChoice {
        self.laid_over(&scope.widening())
    }

    /// Returns the choices of `scopes`, the narrowest first, each laid over
    /// those after it.
    fn laid_over(&self, scopes: &[Scope]) -> LookChoice {
        scopes
            .iter()
            .rev()
            .filter_map(|scope| self.choice_of(scope))
            .fold(LookChoice::default(), |wider, own| own.over(wider))
    }

    /// Returns what `scope` matches where its own choice says nothing; none
    /// for every output on every workspace, which has no wider one.
    #[must_use]
    pub fn matched_by(&self, scope: &Scope) -> Option<MatchedLook> {
        let scopes = scope.widening();
        let (_, wider) = scopes.split_first()?;
        let next = wider.iter().find(|scope| self.has_own(scope))?;
        let own = self.choice_of(scope).unwrap_or_default();
        let bare = LookChoice {
            style: own.style,
            ..LookChoice::default()
        };
        Some(MatchedLook {
            scope: next.clone(),
            choice: bare.over(self.laid_over(wider)),
            own_options: own.style_options.into_keys().collect(),
        })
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

    fn shown_on(
        &self,
        connector: &str,
        workspace: Option<WorkspaceNumber>,
    ) -> ScopedChoice<LookChoice> {
        let there = Scope {
            output: Some(connector.to_owned()),
            workspace,
        };
        let scope = there
            .widening()
            .into_iter()
            .find(|scope| self.has_own(scope))
            .unwrap_or_default();
        ScopedChoice {
            scope,
            choice: self.resolved(&there),
        }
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
        assert_eq!(look.choice_of(&shown.scope), Some(choice(expected)));
    }

    /// Returns the look written as `value`.
    fn look(value: serde_json::Value) -> Look {
        serde_json::from_value(value).expect("the test's JSON has the type's shape")
    }

    /// A look whose outputs' choices leave much out.
    fn sparse() -> Look {
        look(serde_json::json!({
            "style_options": { "font": "Adwaita Sans", "shading": "deep" },
            "workspace_styles": { "2": { "style_options": { "shading": "soft" } } },
            "outputs": {
                "DP-1": { "style": "other", "style_options": { "palette": "blue" } },
                "DP-2": {
                    "style": "default",
                    "style_options": { "palette": "crimson" },
                    "workspaces": { "3": { "style_options": { "font": "Serif" } } },
                },
            },
        }))
    }

    #[rstest]
    #[case::what_it_leaves_out_is_every_outputs("DP-2", 1, &[
        ("font", "Adwaita Sans"), ("palette", "crimson"), ("shading", "deep"),
    ])]
    #[case::or_every_outputs_on_the_workspace("DP-2", 2, &[
        ("font", "Adwaita Sans"), ("palette", "crimson"), ("shading", "soft"),
    ])]
    #[case::a_workspaces_is_the_outputs("DP-2", 3, &[
        ("font", "Serif"), ("palette", "crimson"), ("shading", "deep"),
    ])]
    #[case::another_style_takes_none("DP-1", 1, &[("palette", "blue")])]
    fn an_outputs_choice_matches_the_wider_ones_where_it_says_nothing(
        #[case] connector: &str,
        #[case] number: usize,
        #[case] expected: &[(&str, &str)],
    ) {
        let shown = sparse().shown_on(connector, Some(workspace(number)));
        let options: Vec<(&str, &str)> = shown
            .choice
            .style_options
            .iter()
            .map(|(name, choice)| (name.as_str(), choice.as_str()))
            .collect();
        assert_eq!(options, expected);
    }

    #[test]
    fn a_choice_with_no_style_named_has_the_wider_ones() {
        let look = look(serde_json::json!({
            "style": "dark",
            "outputs": { "DP-2": { "style_options": { "palette": "crimson" } } },
        }));
        let shown = look.shown_on("DP-2", None).choice;
        assert_eq!(shown.style_name(), "dark");
        assert_eq!(shown.style_options["palette"], "crimson");
    }

    #[test]
    fn what_a_choice_matches_is_the_next_wider_scope_with_one() {
        let look = sparse();
        assert_eq!(look.matched_by(&Scope::default()), None);
        let matched = look
            .matched_by(&Scope::output("DP-2"))
            .expect("every output's is wider");
        assert_eq!(matched.title(), "Match default");
        assert!(matched.is_matching("font"));
        assert!(!matched.is_matching("palette"));
        assert_eq!(matched.choice.style_options["font"], "Adwaita Sans");
        assert!(!matched.choice.style_options.contains_key("palette"));
        let titled = |connector: &str, number| {
            let scope = Scope {
                output: Some(connector.to_owned()),
                workspace: Some(workspace(number)),
            };
            look.matched_by(&scope).map(|matched| matched.title())
        };
        assert_eq!(titled("DP-2", 3).as_deref(), Some("Match DP-2"));
        assert_eq!(titled("eDP-1", 2).as_deref(), Some("Match workspace 2"));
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
