//! What each scope of a look shows, with all its style variant has.

use crate::{
    DialogTheme, DisplayNames, Look, ResolvedStyleVariant, Scope, Scoped as _, ScopedChoice,
    StyleVariantName, StyleVariants, VariantFamily as _, WorkspaceNumber,
};

/// A look, and the style variants it may name.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LookWithVariants {
    /// The variant each scope is assigned.
    pub look: Look,
    /// Every style variant there is.
    pub variants: StyleVariants,
    /// What the displays are called that the look may name.
    pub displays: DisplayNames,
}

impl LookWithVariants {
    /// Returns the variant `scope` shows: its own, or the next wider scope's.
    #[must_use]
    pub fn variant_of(&self, scope: &Scope) -> StyleVariantName {
        scope
            .widening(&self.displays)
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
        let shown = self.look.shown_on(connector, workspace, &self.displays);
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
                "style": "classic",
                "style_variant": "main",
                "workspace_styles": { "2": { "style": "classic" } },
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
                "classic": {
                    "main": { "style_options": { "font": "Serif" } },
                    "crimson": { "parent": "main", "style_options": { "palette": "crimson" } },
                },
                "other": { "night": { "dialog_theme": "HighContrast" } },
            }))
            .expect("the variants have the type's shape"),
            displays: DisplayNames::default(),
        }
    }

    #[rstest]
    #[case::default("DP-1", 1, "classic (main)", &["font"])]
    #[case::one_never_heard_of("HDMI-A-9", 1, "classic (main)", &["font"])]
    #[case::the_default_on_a_workspace("DP-1", 2, "classic", &[])]
    #[case::its_own("DP-3", 1, "other (night)", &[])]
    #[case::its_own_before_a_workspaces("DP-3", 2, "other (night)", &[])]
    #[case::its_own_on_a_workspace("DP-4", 3, "classic (crimson)", &["font", "palette"])]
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
    fn a_scope_without_a_variant_shows_the_next_wider_ones() {
        let look = four_outputs();
        let titled = |output: Option<&str>, number: Option<usize>| {
            let scope = Scope {
                output: output.map(str::to_owned),
                workspace: number.map(workspace),
            };
            (
                look.look.wider_title(&scope, &look.displays),
                look.assigned_to(&scope).is_some(),
            )
        };
        assert_eq!(titled(None, None), (None, true));
        assert_eq!(titled(Some("DP-1"), None), (Some("Same as Default"), false));
        assert_eq!(titled(Some("DP-3"), None), (Some("Same as Default"), true));
        assert_eq!(
            titled(Some("DP-3"), Some(3)),
            (Some("Same on every workspace"), false)
        );
        assert_eq!(
            titled(None, Some(3)),
            (Some("Same on every workspace"), false)
        );
        assert_eq!(
            titled(Some("DP-1"), Some(2)),
            (Some("Same as Default"), false)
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
            [(Scope::default(), StyleVariantName::named("classic", "gone"))]
        );
        assert!(look.resolved(&Scope::default()).style_options.is_empty());
    }
}
