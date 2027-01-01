//! What each scope of a look shows, with all its style variant has.

use crate::{
    DialogTheme, Look, ResolvedStyleVariant, Scope, Scoped as _, ScopedChoice, StyleVariantName,
    StyleVariants, WorkspaceNumber,
};

/// A look, and the style variants it may name.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LookWithVariants {
    /// The variant each scope is assigned.
    pub look: Look,
    /// Every style variant there is.
    pub variants: StyleVariants,
}

impl LookWithVariants {
    /// Returns the variant `scope` shows: its own, or the next wider scope's.
    #[must_use]
    pub fn variant_of(&self, scope: &Scope) -> StyleVariantName {
        scope
            .widening()
            .iter()
            .find_map(|scope| self.look.choice_of(scope))
            .unwrap_or_default()
            .variant()
    }

    /// Returns the variant assigned to `scope` itself; none where it shows the
    /// next wider scope's.
    #[must_use]
    pub fn assigned_to(&self, scope: &Scope) -> Option<StyleVariantName> {
        self.look
            .has_own(scope)
            .then(|| self.variant_of(scope))
            .or_else(|| scope.is_everywhere().then(StyleVariantName::default))
    }

    /// Returns all that the variant `scope` shows has.
    #[must_use]
    pub fn resolved(&self, scope: &Scope) -> ResolvedStyleVariant {
        self.variants.resolved(&self.variant_of(scope))
    }

    /// Returns what the output `connector` shows on `workspace`, and the scope
    /// it is assigned to.
    ///
    /// With no workspace it is a workspace without choices of its own.
    #[must_use]
    pub fn shown_on(
        &self,
        connector: &str,
        workspace: Option<WorkspaceNumber>,
    ) -> ScopedChoice<ResolvedStyleVariant> {
        let shown = self.look.shown_on(connector, workspace);
        ScopedChoice {
            scope: shown.scope,
            choice: self.variants.resolved(&shown.choice.variant()),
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
        self.shown_on(connector, workspace).choice.dialog_theme
    }

    /// Returns the scope whose variant `scope` shows without one of its own;
    /// none for every output on every workspace.
    #[must_use]
    pub fn next_wider(&self, scope: &Scope) -> Option<Scope> {
        scope
            .widening()
            .into_iter()
            .skip(1)
            .find(|wider| self.look.has_own(wider))
    }

    /// Returns what to call showing what the next wider scope than `scope` does
    /// (`Match default`, `Match DP-2`, `Match workspace 2`); none for every
    /// output on every workspace.
    #[must_use]
    pub fn wider_title(&self, scope: &Scope) -> Option<String> {
        let wider = self.next_wider(scope)?;
        Some(match (wider.output, wider.workspace) {
            (Some(connector), _) => format!("Match {connector}"),
            (None, Some(number)) => format!("Match workspace {number}"),
            (None, None) => "Match default".to_owned(),
        })
    }

    /// Returns the scopes the variant `name` is assigned to.
    ///
    /// Every output's shows the default style's built-in one with none
    /// assigned.
    #[must_use]
    pub fn scopes_assigned(&self, name: &StyleVariantName) -> Vec<Scope> {
        self.look
            .choices()
            .into_iter()
            .filter(|made| made.choice.variant() == *name)
            .map(|made| made.scope)
            .collect()
    }

    /// Returns each scope assigned a variant there is none of, and its name.
    #[must_use]
    pub fn missing_variants(&self) -> Vec<(Scope, StyleVariantName)> {
        self.look
            .choices()
            .into_iter()
            .map(|made| (made.scope, made.choice.variant()))
            .filter(|(_, name)| !self.variants.contains(name))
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

    /// Four outputs, two showing each of two variants of two styles, and one of
    /// them another on workspace 3.
    fn four_outputs() -> LookWithVariants {
        LookWithVariants {
            look: serde_json::from_value(json!({
                "style": "default",
                "style_variant": "main",
                "workspace_styles": { "2": { "style": "default" } },
                "outputs": {
                    "DP-3": { "style": "other", "style_variant": "night" },
                    "DP-4": {
                        "style": "other",
                        "style_variant": "night",
                        "workspaces": { "3": { "style_variant": "crimson" } },
                    },
                },
            }))
            .expect("the look has the type's shape"),
            variants: serde_json::from_value(json!({
                "default": {
                    "main": { "style_options": { "font": "Serif" } },
                    "crimson": { "based_on": "main", "style_options": { "palette": "crimson" } },
                },
                "other": { "night": { "dialog_theme": "HighContrast" } },
            }))
            .expect("the variants have the type's shape"),
        }
    }

    #[rstest]
    #[case::default("DP-1", 1, "default (main)", &["font"])]
    #[case::one_never_heard_of("HDMI-A-9", 1, "default (main)", &["font"])]
    #[case::the_default_on_a_workspace("DP-1", 2, "default", &[])]
    #[case::its_own("DP-3", 1, "other (night)", &[])]
    #[case::its_own_before_a_workspaces("DP-3", 2, "other (night)", &[])]
    #[case::its_own_on_a_workspace("DP-4", 3, "default (crimson)", &["font", "palette"])]
    fn an_output_shows_the_variant_of_the_narrowest_scope_with_one(
        #[case] connector: &str,
        #[case] number: usize,
        #[case] variant: &str,
        #[case] options: &[&str],
    ) {
        let look = four_outputs();
        let shown = look.shown_on(connector, Some(workspace(number))).choice;
        assert_eq!(shown.name.to_string(), variant);
        assert_eq!(shown.style_options.keys().collect::<Vec<_>>(), options);
        let there = Scope {
            output: Some(connector.to_owned()),
            workspace: Some(workspace(number)),
        };
        assert_eq!(look.resolved(&there), shown);
    }

    #[test]
    fn the_theme_of_vahts_windows_is_the_variants() {
        let look = four_outputs();
        assert_eq!(
            [
                look.dialog_theme_on("DP-3", None),
                look.dialog_theme_on("DP-1", None)
            ],
            [
                DialogTheme::Named("HighContrast".into()),
                DialogTheme::MatchSystem
            ]
        );
    }

    #[test]
    fn a_scope_without_a_variant_matches_the_next_wider_one() {
        let look = four_outputs();
        let titled = |output: Option<&str>, number: Option<usize>| {
            let scope = Scope {
                output: output.map(str::to_owned),
                workspace: number.map(workspace),
            };
            (look.wider_title(&scope), look.assigned_to(&scope).is_some())
        };
        let title = |title: &str| Some(title.to_owned());
        assert_eq!(titled(None, None), (None, true));
        assert_eq!(titled(Some("DP-1"), None), (title("Match default"), false));
        assert_eq!(titled(Some("DP-3"), None), (title("Match default"), true));
        assert_eq!(titled(Some("DP-3"), Some(3)), (title("Match DP-3"), false));
        assert_eq!(
            titled(Some("DP-1"), Some(2)),
            (title("Match workspace 2"), false)
        );
    }

    #[test]
    fn the_scopes_of_a_variant_and_those_of_a_missing_one_are_told() {
        let mut look = four_outputs();
        let night = StyleVariantName::named("other", "night");
        assert_eq!(
            look.scopes_assigned(&night),
            [Scope::output("DP-3"), Scope::output("DP-4")]
        );
        assert_eq!(look.missing_variants(), []);
        look.look.style_variant = Some("gone".to_owned());
        assert_eq!(
            look.missing_variants(),
            [(Scope::default(), StyleVariantName::named("default", "gone"))]
        );
        assert!(look.resolved(&Scope::default()).style_options.is_empty());
    }
}
