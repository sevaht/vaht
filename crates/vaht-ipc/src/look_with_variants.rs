//! What each scope of a look shows, its style variants applied.
//!
//! A [`LookChoice`] that names a style or a variant starts from that, its
//! *base*, and takes no option from a wider choice. One that names neither
//! matches the next wider choice, base and all. Either way what it says itself
//! goes on top.

use std::collections::BTreeSet;

use crate::{
    DialogTheme, Look, LookChoice, Scope, Scoped as _, ScopedChoice, StyleBase, StyleVariants,
    WorkspaceNumber,
};

/// A look, and the style variants it may name.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LookWithVariants {
    /// The choice made for each scope.
    pub look: Look,
    /// Every style variant there is.
    pub variants: StyleVariants,
}

/// What a choice matches where it says nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MatchedSource {
    /// The style variant of this name, which it starts from.
    Variant(String),
    /// The next wider scope with a choice.
    Scope(Scope),
}

impl MatchedSource {
    /// Returns what to call matching it: `Match default`, `Match DP-2`,
    /// `Match workspace 2`, `Match red tint`.
    #[must_use]
    pub fn title(&self) -> String {
        match self {
            Self::Variant(name) => format!("Match {name}"),
            Self::Scope(Scope {
                output: Some(connector),
                ..
            }) => format!("Match {connector}"),
            Self::Scope(Scope {
                workspace: Some(number),
                ..
            }) => format!("Match workspace {number}"),
            Self::Scope(_) => "Match default".to_owned(),
        }
    }
}

/// What a scope shows of the options its own choice leaves out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchedLook {
    /// What it matches.
    pub source: MatchedSource,
    /// What it shows of all it leaves out.
    pub choice: LookChoice,
    /// The options it says itself, which match nothing.
    pub own_options: BTreeSet<String>,
}

impl MatchedLook {
    /// Returns whether the option `name` is left to match.
    #[must_use]
    pub fn is_matching(&self, name: &str) -> bool {
        !self.own_options.contains(name)
    }
}

/// The GTK theme of vaht's windows a scope has where it says none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchedTheme {
    /// What it matches.
    pub source: MatchedSource,
    /// The theme.
    pub theme: DialogTheme,
}

impl LookWithVariants {
    /// Returns what `scope` shows, every choice made that is not the style's
    /// default.
    #[must_use]
    pub fn resolved(&self, scope: &Scope) -> LookChoice {
        self.laid_over(&scope.widening())
    }

    /// Returns what `scope` starts from: its own base, or the one it matches.
    #[must_use]
    pub fn base_of(&self, scope: &Scope) -> StyleBase {
        self.resolved(scope).base()
    }

    /// Returns what the output `connector` shows on `workspace`, and the
    /// narrowest scope there with a choice of its own.
    ///
    /// With no workspace it is a workspace without choices of its own.
    #[must_use]
    pub fn shown_on(
        &self,
        connector: &str,
        workspace: Option<WorkspaceNumber>,
    ) -> ScopedChoice<LookChoice> {
        let there = Scope {
            output: Some(connector.to_owned()),
            workspace,
        };
        ScopedChoice {
            scope: self.look.shown_on(connector, workspace).scope,
            choice: self.resolved(&there),
        }
    }

    /// Returns the GTK theme of vaht's windows on the output `connector` on
    /// `workspace`.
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

    /// Returns the choices of `scopes`, the narrowest first, each laid over
    /// those after it.
    fn laid_over(&self, scopes: &[Scope]) -> LookChoice {
        scopes
            .iter()
            .rev()
            .filter_map(|scope| self.look.choice_of(scope))
            .fold(LookChoice::default(), |wider, own| {
                let mut shown = self.beneath(&own, wider);
                shown.style_options.extend(own.style_options);
                shown.dialog_theme = own.dialog_theme.or(shown.dialog_theme);
                shown
            })
    }

    /// Returns what `own` shows of all it leaves out: what its base has, or
    /// without one, `wider`.
    ///
    /// A variant named without a style is of the one `wider` has. The theme of
    /// vaht's windows is no style's, so a base that says none leaves it as
    /// `wider` has it.
    fn beneath(&self, own: &LookChoice, wider: LookChoice) -> LookChoice {
        if !own.names_base() {
            return wider;
        }
        let base = StyleBase {
            style: own
                .style
                .clone()
                .unwrap_or_else(|| wider.style_name().to_owned()),
            style_variant: own.style_variant.clone(),
        };
        let variant = self.variants.get(&base).cloned().unwrap_or_default();
        LookChoice {
            style: Some(base.style),
            style_variant: base.style_variant,
            style_options: variant.style_options,
            dialog_theme: variant.dialog_theme.or(wider.dialog_theme),
        }
    }

    /// Returns the next wider scope than `scope` with a choice; none for every
    /// output on every workspace.
    #[must_use]
    pub fn next_wider(&self, scope: &Scope) -> Option<Scope> {
        scope
            .widening()
            .into_iter()
            .skip(1)
            .find(|wider| self.look.has_own(wider))
    }

    /// Returns what to call matching the next wider scope than `scope`, base and
    /// all; none for every output on every workspace.
    #[must_use]
    pub fn wider_title(&self, scope: &Scope) -> Option<String> {
        Some(MatchedSource::Scope(self.next_wider(scope)?).title())
    }

    /// Returns what `scope` shows of the options its own choice leaves out.
    ///
    /// None where that is the style as it is: for a scope that starts from
    /// one, and for every output's without a base.
    #[must_use]
    pub fn matched_by(&self, scope: &Scope) -> Option<MatchedLook> {
        let own = self.look.choice_of(scope).unwrap_or_default();
        let source = match &own.style_variant {
            Some(name) => MatchedSource::Variant(name.clone()),
            None if own.style.is_some() => return None,
            None => MatchedSource::Scope(self.next_wider(scope)?),
        };
        let wider = self.laid_over(&scope.widening()[1..]);
        Some(MatchedLook {
            source,
            choice: self.beneath(&own, wider),
            own_options: own.style_options.into_keys().collect(),
        })
    }

    /// Returns the GTK theme of vaht's windows `scope` has where its own
    /// choice says none.
    ///
    /// None where that is the desktop's, no variant or wider scope being there
    /// to say another.
    #[must_use]
    pub fn theme_matched_by(&self, scope: &Scope) -> Option<MatchedTheme> {
        let own = self.look.choice_of(scope).unwrap_or_default();
        let base = StyleBase {
            style_variant: own.style_variant.clone(),
            ..self.base_of(scope)
        };
        let of_variant = self
            .variants
            .get(&base)
            .and_then(|variant| variant.dialog_theme.clone());
        if let (Some(name), Some(theme)) = (own.style_variant, of_variant) {
            return Some(MatchedTheme {
                source: MatchedSource::Variant(name),
                theme,
            });
        }
        let source = MatchedSource::Scope(self.next_wider(scope)?);
        let wider = self.laid_over(&scope.widening()[1..]);
        Some(MatchedTheme {
            source,
            theme: wider.dialog_theme.unwrap_or_default(),
        })
    }

    /// Returns the scopes whose own choice starts from the style variant
    /// `base`.
    #[must_use]
    pub fn scopes_starting_from(&self, base: &StyleBase) -> Vec<Scope> {
        self.look
            .choices()
            .into_iter()
            .filter(|made| made.choice.style_variant.is_some())
            .map(|made| made.scope)
            .filter(|scope| self.base_of(scope) == *base)
            .collect()
    }

    /// Returns each scope whose own choice names a style variant there is none
    /// of, and what it names.
    #[must_use]
    pub fn missing_variants(&self) -> Vec<(Scope, StyleBase)> {
        self.look
            .choices()
            .into_iter()
            .filter(|made| made.choice.style_variant.is_some())
            .map(|made| (self.base_of(&made.scope), made.scope))
            .filter(|(base, _)| self.variants.get(base).is_none())
            .map(|(base, scope)| (scope, base))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroUsize;

    use rstest::rstest;
    use serde_json::json;

    use super::*;

    /// Workspace `number`.
    fn workspace(number: usize) -> WorkspaceNumber {
        WorkspaceNumber::new(NonZeroUsize::new(number).expect("the number is not zero"))
    }

    /// Returns the look and variants written as `look` and `variants`.
    fn dressed(look: serde_json::Value, variants: serde_json::Value) -> LookWithVariants {
        LookWithVariants {
            look: serde_json::from_value(look).expect("the look has the type's shape"),
            variants: serde_json::from_value(variants).expect("the variants have the type's shape"),
        }
    }

    /// Returns the options of `choice`, as `font=Serif`.
    fn options(choice: &LookChoice) -> Vec<String> {
        choice
            .style_options
            .iter()
            .map(|(name, chosen)| format!("{name}={chosen}"))
            .collect()
    }

    /// Four outputs, two starting from each of two variants of two styles, and
    /// one of them with an option of its own.
    fn four_outputs() -> LookWithVariants {
        dressed(
            json!({
                "style": "default",
                "style_variant": "red tint",
                "outputs": {
                    "DP-3": { "style": "other", "style_variant": "night" },
                    "DP-4": {
                        "style": "other",
                        "style_variant": "night",
                        "style_options": { "shading": "soft" },
                    },
                },
            }),
            json!({
                "default": { "red tint": {
                    "style_options": { "palette": "crimson", "font": "Adwaita Sans" },
                } },
                "other": { "night": {
                    "style_options": { "shading": "deep", "size": "large" },
                    "dialog_theme": "HighContrast",
                } },
            }),
        )
    }

    #[rstest]
    #[case::default("DP-1", "default (red tint)", &["font=Adwaita Sans", "palette=crimson"])]
    #[case::another("DP-2", "default (red tint)", &["font=Adwaita Sans", "palette=crimson"])]
    #[case::the_other("DP-3", "other (night)", &["shading=deep", "size=large"])]
    #[case::the_other_changed("DP-4", "other (night)", &["shading=soft", "size=large"])]
    fn four_outputs_share_two_variants_with_nothing_said_twice(
        #[case] connector: &str,
        #[case] base: &str,
        #[case] expected: &[&str],
    ) {
        let shown = four_outputs().shown_on(connector, None).choice;
        assert_eq!(shown.base().to_string(), base);
        assert_eq!(options(&shown), expected);
    }

    #[test]
    fn a_variant_changed_changes_each_output_that_starts_from_it() {
        let mut dressed = four_outputs();
        dressed.variants = serde_json::from_value(json!({
            "other": { "night": { "style_options": { "shading": "deep", "size": "small" } } },
        }))
        .expect("the variants have the type's shape");
        for (connector, expected) in [
            ("DP-3", ["shading=deep", "size=small"]),
            ("DP-4", ["shading=soft", "size=small"]),
        ] {
            assert_eq!(options(&dressed.shown_on(connector, None).choice), expected);
        }
    }

    /// A look whose outputs' choices leave much out.
    fn sparse() -> LookWithVariants {
        dressed(
            json!({
                "style_options": { "font": "Adwaita Sans", "shading": "deep" },
                "workspace_styles": { "2": { "style_options": { "shading": "soft" } } },
                "outputs": {
                    "DP-1": { "style": "default", "style_options": { "palette": "blue" } },
                    "DP-2": {
                        "style_options": { "palette": "crimson" },
                        "workspaces": { "3": { "style_options": { "font": "Serif" } } },
                    },
                },
            }),
            json!({}),
        )
    }

    #[rstest]
    #[case::what_it_leaves_out_is_every_outputs(
        "DP-2", 1, &["font=Adwaita Sans", "palette=crimson", "shading=deep"])]
    #[case::or_every_outputs_on_the_workspace(
        "DP-2", 2, &["font=Adwaita Sans", "palette=crimson", "shading=soft"])]
    #[case::a_workspaces_is_the_outputs(
        "DP-2", 3, &["font=Serif", "palette=crimson", "shading=deep"])]
    #[case::one_that_names_a_style_starts_from_it_alone("DP-1", 1, &["palette=blue"])]
    #[case::on_every_workspace("DP-1", 2, &["palette=blue"])]
    fn a_choice_without_a_base_matches_the_wider_ones(
        #[case] connector: &str,
        #[case] number: usize,
        #[case] expected: &[&str],
    ) {
        let shown = sparse().shown_on(connector, Some(workspace(number)));
        assert_eq!(options(&shown.choice), expected);
    }

    #[test]
    fn a_choice_without_a_base_has_the_wider_ones_and_its_own_options_on_top() {
        let mut dressed = four_outputs();
        dressed.look.outputs.insert(
            "DP-2".to_owned(),
            serde_json::from_value(json!({ "style_options": { "palette": "blue" } }))
                .expect("the look has the type's shape"),
        );
        let shown = dressed.shown_on("DP-2", None);
        assert_eq!(shown.scope, Scope::output("DP-2"));
        assert_eq!(shown.choice.base().to_string(), "default (red tint)");
        assert_eq!(
            options(&shown.choice),
            ["font=Adwaita Sans", "palette=blue"]
        );
    }

    #[test]
    fn what_a_scope_matches_is_its_variant_or_the_next_wider_choice() {
        let four = four_outputs();
        let matched = four
            .matched_by(&Scope::output("DP-4"))
            .expect("it starts from a variant");
        assert_eq!(matched.source.title(), "Match night");
        assert!(matched.is_matching("size"));
        assert!(!matched.is_matching("shading"));
        assert_eq!(matched.choice.style_options["shading"], "deep");
        let everywhere = four.matched_by(&Scope::default()).expect("a variant too");
        assert_eq!(everywhere.source.title(), "Match red tint");

        let sparse = sparse();
        assert_eq!(sparse.matched_by(&Scope::default()), None);
        assert_eq!(
            sparse.matched_by(&Scope::output("DP-1")),
            None,
            "a style as it is"
        );
        let title = |connector: &str, number| {
            let scope = Scope {
                output: Some(connector.to_owned()),
                workspace: number,
            };
            sparse
                .matched_by(&scope)
                .map(|matched| matched.source.title())
        };
        assert_eq!(title("DP-2", None).as_deref(), Some("Match default"));
        assert_eq!(
            title("DP-2", Some(workspace(3))).as_deref(),
            Some("Match DP-2")
        );
        assert_eq!(
            title("DP-5", Some(workspace(2))).as_deref(),
            Some("Match workspace 2")
        );
    }

    #[test]
    fn the_theme_of_vahts_windows_is_the_variants_or_the_wider_ones() {
        let mut dressed = four_outputs();
        dressed.look.dialog_theme = Some(DialogTheme::Named("Adwaita".into()));
        let themed = |scope: &Scope| {
            dressed
                .theme_matched_by(scope)
                .map(|matched| (matched.source.title(), matched.theme.title().to_owned()))
        };
        assert_eq!(themed(&Scope::default()), None, "red tint says none");
        assert_eq!(
            themed(&Scope::output("DP-3")),
            Some(("Match night".to_owned(), "HighContrast".to_owned()))
        );
        assert_eq!(
            themed(&Scope::output("DP-2")),
            Some(("Match default".to_owned(), "Adwaita".to_owned()))
        );
        assert_eq!(
            dressed.dialog_theme_on("DP-3", None),
            DialogTheme::Named("HighContrast".into())
        );
        assert_eq!(
            dressed.dialog_theme_on("DP-2", None),
            DialogTheme::Named("Adwaita".into())
        );
    }

    #[test]
    fn a_missing_variant_leaves_the_plain_style_and_is_told_of() {
        let mut dressed = four_outputs();
        dressed.variants = StyleVariants::default();
        let shown = dressed.shown_on("DP-4", None).choice;
        assert_eq!(shown.style_name(), "other");
        assert_eq!(options(&shown), ["shading=soft"]);
        assert_eq!(
            dressed.missing_variants(),
            [
                (Scope::default(), StyleBase::variant("default", "red tint")),
                (Scope::output("DP-3"), StyleBase::variant("other", "night")),
                (Scope::output("DP-4"), StyleBase::variant("other", "night")),
            ]
        );
    }

    #[test]
    fn the_scopes_that_start_from_a_variant_are_told_by_its_style_too() {
        let mut dressed = four_outputs();
        // A variant named without a style is of the one matched.
        dressed.look.outputs.insert(
            "DP-2".to_owned(),
            serde_json::from_value(json!({ "style_variant": "night" }))
                .expect("the look has the type's shape"),
        );
        assert_eq!(
            dressed.scopes_starting_from(&StyleBase::variant("other", "night")),
            [Scope::output("DP-3"), Scope::output("DP-4")]
        );
        assert_eq!(
            dressed.scopes_starting_from(&StyleBase::variant("default", "night")),
            [Scope::output("DP-2")]
        );
    }
}
