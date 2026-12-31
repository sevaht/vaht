//! What saving a look as a style variant writes, and changing one.
//!
//! A variant is in `settings.toml`, and the look that starts from it in the
//! settings or in an output profile, so the two are edited apart
//! ([`StyleVariantChange`]).

use vaht_ipc::{
    ConfigEdit, ConfigPath, LookWithVariants, Scope, Scoped as _, StyleBase, StyleVariant,
    StyleVariants,
};

use super::edit_value;
use super::look_changes::{self, LookChange};

/// The edits that change a style variant, and the look it was changed from.
#[derive(Debug, Clone, PartialEq)]
pub struct StyleVariantChange {
    /// Of the variant, in `settings.toml`.
    pub variant: Vec<ConfigEdit>,
    /// Of the look, which starts from the variant after.
    pub look: Vec<ConfigEdit>,
}

/// Returns `variants` with `edits` made, as `settings.toml` would have them.
///
/// # Errors
///
/// Returns what is wrong if an edit is not of a variant or leaves one
/// unreadable.
pub fn apply(variants: &StyleVariants, edits: &[ConfigEdit]) -> Result<StyleVariants, String> {
    edit_value::apply(variants, edits, |parts| {
        parts
            .split_first()
            .and_then(|(first, within)| (first == StyleVariants::KEY).then_some(within))
    })
}

/// Returns why what `scope` shows cannot be saved as the variant `name` of its
/// style; none if it can.
#[must_use]
pub fn name_problem(now: &LookWithVariants, scope: &Scope, name: &str) -> Option<String> {
    let base = StyleBase::variant(&now.base_of(scope).style, name);
    StyleVariants::check_name(name)
        .map_err(|error| error.to_string())
        .and_then(|()| match now.variants.get(&base) {
            Some(_) => Err(format!("there is a style variant {base} already")),
            None => Ok(()),
        })
        .err()
}

/// Returns the change that saves what `scope` shows as the variant `name` of
/// its style, and has the scope start from it.
///
/// It looks as before, and says nothing itself. A theme of vaht's windows that
/// it has from a wider scope stays that scope's. None if no variant can have
/// the name.
#[must_use]
pub fn save_as(now: &LookWithVariants, scope: &Scope, name: &str) -> Option<StyleVariantChange> {
    if name_problem(now, scope, name).is_some() {
        return None;
    }
    let shown = now.resolved(scope);
    let own = now.look.choice_of(scope).unwrap_or_default();
    let of_variant = own
        .style_variant
        .as_ref()
        .and_then(|_| now.variants.get(&shown.base()))
        .and_then(|variant| variant.dialog_theme.clone());
    let variant = StyleVariant {
        style_options: shown.style_options.clone(),
        dialog_theme: own.dialog_theme.or(of_variant),
    };
    change(
        now,
        scope,
        &StyleBase::variant(shown.style_name(), name),
        &variant,
    )
}

/// Returns the change that has the variant `scope` starts from say what the
/// scope's own look says beside it; none if it starts from no variant, or says
/// nothing.
#[must_use]
pub fn update(now: &LookWithVariants, scope: &Scope) -> Option<StyleVariantChange> {
    let own = now.look.choice_of(scope)?;
    own.style_variant.as_ref()?;
    if own.style_options.is_empty() && own.dialog_theme.is_none() {
        return None;
    }
    let base = now.base_of(scope);
    let mut variant = now.variants.get(&base)?.clone();
    variant.style_options.extend(own.style_options);
    variant.dialog_theme = own.dialog_theme.or(variant.dialog_theme);
    change(now, scope, &base, &variant)
}

/// Returns the change that writes `variant` as `base`, and has `scope` start
/// from it and say nothing else.
fn change(
    now: &LookWithVariants,
    scope: &Scope,
    base: &StyleBase,
    variant: &StyleVariant,
) -> Option<StyleVariantChange> {
    let key: ConfigPath = StyleVariants::key_of(base)?;
    let mut look = look_changes::edits(now, scope, &LookChange::Base(Some(base.clone())));
    look.push(ConfigEdit::Unset {
        path: scope.look_key(&["dialog_theme"])?,
    });
    Some(StyleVariantChange {
        variant: vec![ConfigEdit::Set {
            path: key,
            value: serde_json::to_value(variant).ok()?,
        }],
        look,
    })
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::json;

    use super::*;

    /// A look with a style variant, one output changing something of it and
    /// another matching every output's.
    fn now() -> LookWithVariants {
        LookWithVariants {
            look: serde_json::from_value(json!({
                "dialog_theme": "Adwaita",
                "style_options": { "font": "Serif" },
                "outputs": {
                    "DP-1": {
                        "style": "default",
                        "style_variant": "night",
                        "style_options": { "shading": "soft" },
                    },
                    "DP-2": { "style_options": { "palette": "crimson" } },
                },
            }))
            .expect("the test's JSON has the type's shape"),
            variants: serde_json::from_value(json!({
                "default": { "night": {
                    "style_options": { "shading": "deep", "palette": "blue" },
                } },
            }))
            .expect("the test's JSON has the type's shape"),
        }
    }

    /// Returns `now` with `change` made.
    fn changed(now: &LookWithVariants, change: &StyleVariantChange) -> LookWithVariants {
        LookWithVariants {
            look: look_changes::apply(&now.look, &change.look).expect("the edits are of the look"),
            variants: apply(&now.variants, &change.variant).expect("the edits are of variants"),
        }
    }

    #[rstest]
    #[case::every_output(Scope::default())]
    #[case::one_starting_from_a_variant(Scope::output("DP-1"))]
    #[case::one_matching_every_output(Scope::output("DP-2"))]
    fn saved_as_a_variant_a_scope_looks_the_same_and_says_only_that(#[case] scope: Scope) {
        let before = now();
        let change = save_as(&before, &scope, "red tint").expect("the name is free");
        let after = changed(&before, &change);
        let red = StyleBase::variant("default", "red tint");
        assert_eq!(after.base_of(&scope), red);
        assert_eq!(
            after.resolved(&scope).style_options,
            before.resolved(&scope).style_options
        );
        assert_eq!(
            after.resolved(&scope).dialog_theme,
            before.resolved(&scope).dialog_theme
        );
        let own = after.look.choice_of(&scope).expect("it names the variant");
        assert!(own.style_options.is_empty());
        assert_eq!(own.dialog_theme, None);
    }

    #[test]
    fn an_updated_variant_takes_the_scopes_own_choices_for_all_that_start_from_it() {
        let mut before = now();
        before.look.outputs.insert(
            "DP-3".to_owned(),
            serde_json::from_value(json!({ "style": "default", "style_variant": "night" }))
                .expect("the test's JSON has the type's shape"),
        );
        let dp1 = Scope::output("DP-1");
        let after = changed(
            &before,
            &update(&before, &dp1).expect("it changes the variant"),
        );
        assert_eq!(after.resolved(&dp1), before.resolved(&dp1));
        let other = after.resolved(&Scope::output("DP-3"));
        assert_eq!(other.style_options["shading"], "soft");
        assert_eq!(other.style_options["palette"], "blue");
        assert_eq!(update(&after, &dp1), None, "nothing is left to take");
        assert_eq!(
            update(&before, &Scope::output("DP-2")),
            None,
            "it starts from no variant itself"
        );
    }

    #[rstest]
    #[case::free("day", true)]
    #[case::taken("night", false)]
    #[case::empty("", false)]
    fn a_name_is_free_in_the_scopes_style(#[case] name: &str, #[case] is_free: bool) {
        let problem = name_problem(&now(), &Scope::default(), name);
        assert_eq!(problem.is_none(), is_free, "{problem:?}");
        assert_eq!(save_as(&now(), &Scope::default(), name).is_some(), is_free);
    }
}
