//! What assigning a style variant to a scope writes.
//!
//! The edits of `settings.toml`, which are also made to the look a profile not
//! in use is to carry ([`apply`]). What a [`Scope`] is assigned is at
//! [`Scope::look_key`]; a narrower scope with nothing there shows what the next
//! wider one does.

use vaht_ipc::{ConfigEdit, Look, Scope, Scoped, StyleVariantName};

use super::edit_value;

/// Returns the edit that has the setting `rest` of what `scope` is assigned say
/// `value`, or nothing.
fn said(scope: &Scope, rest: &[&str], value: Option<&str>) -> ConfigEdit {
    let path = scope
        .look_key(rest)
        .expect("a look's settings are named, and a narrower scope's table too");
    match value {
        Some(value) => ConfigEdit::Set {
            path,
            value: serde_json::Value::from(value),
        },
        None => ConfigEdit::Unset { path },
    }
}

/// Returns the edits that have `scope` show `variant`, or without one what the
/// next wider scope does, its look being `now`.
///
/// A narrower scope left with none has its table taken away. For every output
/// none is written of what they show unsaid.
#[must_use]
pub fn assigning(now: &Look, scope: &Scope, variant: Option<&StyleVariantName>) -> Vec<ConfigEdit> {
    let variant = variant
        .filter(|variant| !(scope.is_everywhere() && **variant == StyleVariantName::default()));
    if variant.is_none() && !scope.is_everywhere() && !now.shares_table_with_workspaces(scope) {
        return vec![said(scope, &[], None)];
    }
    vec![
        said(
            scope,
            &["style"],
            variant.map(|variant| variant.style.as_str()),
        ),
        said(
            scope,
            &["style_variant"],
            variant.and_then(|variant| variant.style_variant.as_deref()),
        ),
    ]
}

/// Returns `look` with `edits` made, as `settings.toml` would have it.
///
/// # Errors
///
/// Returns what is wrong if an edit is not of the look or leaves it
/// unreadable.
pub fn apply(look: &Look, edits: &[ConfigEdit]) -> Result<Look, String> {
    // A look's keys are the file's own.
    edit_value::apply(look, edits, |parts| Look::is_key(parts).then_some(parts))
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::json;
    use vaht_ipc::ConfigPath;

    use super::*;

    /// Returns `look` with `variant` assigned to `scope`.
    fn assigned(look: &Look, scope: &Scope, variant: Option<&StyleVariantName>) -> Look {
        apply(look, &assigning(look, scope, variant)).expect("the edits are of the look")
    }

    #[rstest]
    #[case::with_nothing_else(json!({ "style": "dark" }))]
    #[case::with_a_workspace(json!({
        "outputs": { "DP-2": { "workspaces": { "2": { "style": "light" } } } },
    }))]
    fn a_scope_has_its_own_variant_until_it_matches_again(#[case] before: serde_json::Value) {
        let before: Look =
            serde_json::from_value(before).expect("the test's JSON has the type's shape");
        let dp2 = Scope::output("DP-2");
        let night = StyleVariantName::named("light", "night");
        let given = assigned(&before, &dp2, Some(&night));
        assert_eq!(
            given.outputs["DP-2"].usual().map(|own| own.variant()),
            Some(night)
        );
        let built_in = StyleVariantName::built_in("light");
        let plain = assigned(&given, &dp2, Some(&built_in));
        assert_eq!(
            plain.outputs["DP-2"].usual().map(|own| own.variant()),
            Some(built_in)
        );
        assert_eq!(assigned(&plain, &dp2, None), before);
    }

    #[test]
    fn the_default_style_for_every_output_leaves_the_look_as_it_was() {
        let before = Look::default();
        let everywhere = Scope::default();
        let dark = StyleVariantName::built_in("dark");
        let chosen = assigned(&before, &everywhere, Some(&dark));
        assert_ne!(chosen, before);
        let default = StyleVariantName::default();
        assert_eq!(assigned(&chosen, &everywhere, Some(&default)), before);
        // An output's own is its own though it is the same.
        let own = assigned(&before, &Scope::output("DP-2"), Some(&default));
        assert!(own.has_own(&Scope::output("DP-2")));
    }

    #[test]
    fn an_edit_of_another_setting_is_refused() {
        let edit = ConfigEdit::Unset {
            path: ConfigPath::parse("wallpaper.image").expect("the test's key is well-formed"),
        };
        assert!(apply(&Look::default(), &[edit]).is_err());
    }
}
