//! Style variants: a style's options under a name, which outputs show.
//!
//! `settings.toml` holds them by style, then by name
//! (`[style_variants.default."red tint"]`), apart from the look, which only
//! says what shows which: an output profile that carries a look names the same
//! ones. A style as it comes is a variant too, the *built-in* one, which has no
//! name of its own and cannot be changed. A variant can be based on another of
//! its style, and has what that has of all it leaves out.

use std::collections::BTreeMap;
use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{ConfigPath, DialogTheme, LookChoice};

/// What a style variant says itself.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct StyleVariant {
    /// The variant of the same style it has all it leaves out from; the
    /// built-in one when absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub based_on: Option<String>,
    /// The choices of its style's options.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub style_options: BTreeMap<String, String>,
    /// The GTK theme vaht's own windows are drawn in; the desktop's where
    /// neither it nor what it is based on says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dialog_theme: Option<DialogTheme>,
}

/// Which style variant: its style, and its name in that.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(deny_unknown_fields)]
pub struct StyleVariantName {
    /// The style's name.
    pub style: String,
    /// The variant's name; none for the built-in one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style_variant: Option<String>,
}

impl StyleVariantName {
    /// Returns the built-in variant of `style`: the style as it comes.
    #[must_use]
    pub fn built_in(style: &str) -> Self {
        Self {
            style: style.to_owned(),
            style_variant: None,
        }
    }

    /// Returns the variant `name` of `style`.
    #[must_use]
    pub fn named(style: &str, name: &str) -> Self {
        Self {
            style: style.to_owned(),
            style_variant: Some(name.to_owned()),
        }
    }

    /// Returns whether it is a style as it comes, which cannot be changed.
    #[must_use]
    pub const fn is_built_in(&self) -> bool {
        self.style_variant.is_none()
    }

    /// Returns what to call having what it has: `Match red tint`.
    #[must_use]
    pub fn match_title(&self) -> String {
        format!(
            "Match {}",
            self.style_variant.as_ref().unwrap_or(&self.style)
        )
    }
}

impl Default for StyleVariantName {
    fn default() -> Self {
        Self::built_in(LookChoice::DEFAULT_STYLE)
    }
}

impl fmt::Display for StyleVariantName {
    /// Writes it as people are shown it: `default`, `default (red tint)`.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.style)?;
        match &self.style_variant {
            Some(name) => write!(formatter, " ({name})"),
            None => Ok(()),
        }
    }
}

/// All a style variant has, what it is based on included.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ResolvedStyleVariant {
    /// Which it is.
    pub name: StyleVariantName,
    /// The choices of its style's options; the style's default for one left
    /// out.
    pub style_options: BTreeMap<String, String>,
    /// The GTK theme vaht's own windows are drawn in.
    pub dialog_theme: DialogTheme,
}

/// What is wrong with what a style variant is based on.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StyleVariantProblem {
    /// There is no such variant.
    #[error("{variant} is based on {based_on}, and there is no such style variant")]
    MissingBase {
        /// The variant.
        variant: StyleVariantName,
        /// What it names.
        based_on: StyleVariantName,
    },
    /// It is based on itself, by way of others or not.
    #[error("{variant} is based on itself")]
    Loop {
        /// The variant.
        variant: StyleVariantName,
    },
}

impl StyleVariantProblem {
    /// Returns the variant whose base is wrong.
    #[must_use]
    pub const fn variant(&self) -> &StyleVariantName {
        match self {
            Self::MissingBase { variant, .. } | Self::Loop { variant } => variant,
        }
    }
}

/// Why a style variant cannot have a name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum StyleVariantNameError {
    /// It is empty, or begins or ends with a space.
    #[error("a style variant's name cannot be empty, nor begin or end with a space")]
    Blank,
    /// It has a character no setting's key can be written with.
    #[error("a style variant's name cannot have a quotation mark, a backslash or a line break")]
    Unwritable,
}

/// Every style variant there is, by style, then by name.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct StyleVariants(BTreeMap<String, BTreeMap<String, StyleVariant>>);

impl StyleVariants {
    /// The key of `settings.toml` they are at.
    pub const KEY: &str = "style_variants";

    /// Returns whether the setting at `key`, its parts, is part of a style
    /// variant.
    #[must_use]
    pub fn is_key<Part: AsRef<str>>(key: &[Part]) -> bool {
        key.first().is_some_and(|first| first.as_ref() == Self::KEY)
    }

    /// Returns what the variant `name` says; none for a built-in one, and where
    /// there is no such variant.
    #[must_use]
    pub fn get(&self, name: &StyleVariantName) -> Option<&StyleVariant> {
        self.0.get(&name.style)?.get(name.style_variant.as_ref()?)
    }

    /// Returns whether there is a variant `name`; each style has its built-in
    /// one.
    #[must_use]
    pub fn contains(&self, name: &StyleVariantName) -> bool {
        name.is_built_in() || self.get(name).is_some()
    }

    /// Returns the variants of `style`, by name, without the built-in one.
    pub fn of_style(&self, style: &str) -> impl Iterator<Item = StyleVariantName> {
        self.0
            .get(style)
            .into_iter()
            .flat_map(BTreeMap::keys)
            .map(|name| StyleVariantName::named(style, name))
    }

    /// Returns each variant's name and what it says, by style, then by name.
    pub fn iter(&self) -> impl Iterator<Item = (StyleVariantName, &StyleVariant)> {
        self.0.iter().flat_map(|(style, variants)| {
            variants
                .iter()
                .map(|(name, variant)| (StyleVariantName::named(style, name), variant))
        })
    }

    /// Returns what the variant `name` is based on; none for a built-in one, and
    /// where there is no such variant.
    #[must_use]
    pub fn base_of(&self, name: &StyleVariantName) -> Option<StyleVariantName> {
        Some(StyleVariantName {
            style: name.style.clone(),
            style_variant: self.get(name)?.based_on.clone(),
        })
    }

    /// Returns the variants based on `name` itself.
    #[must_use]
    pub fn based_on(&self, name: &StyleVariantName) -> Vec<StyleVariantName> {
        self.of_style(&name.style)
            .filter(|variant| self.base_of(variant).as_ref() == Some(name))
            .collect()
    }

    /// Returns `name` and all it is based on, nearest first.
    ///
    /// It ends with the built-in variant, or before one there is none of or one
    /// already named.
    #[must_use]
    pub fn lineage(&self, name: &StyleVariantName) -> Vec<StyleVariantName> {
        let mut lineage = Vec::new();
        let mut next = Some(name.clone());
        while let Some(name) = next.filter(|name| self.contains(name) && !lineage.contains(name)) {
            next = self.base_of(&name);
            lineage.push(name);
        }
        lineage
    }

    /// Returns all the variant `name` has; what the style comes with, if there
    /// is no such variant.
    #[must_use]
    pub fn resolved(&self, name: &StyleVariantName) -> ResolvedStyleVariant {
        let mut resolved = ResolvedStyleVariant {
            name: name.clone(),
            ..ResolvedStyleVariant::default()
        };
        for variant in self
            .lineage(name)
            .iter()
            .rev()
            .filter_map(|name| self.get(name))
        {
            resolved.style_options.extend(variant.style_options.clone());
            if let Some(theme) = &variant.dialog_theme {
                resolved.dialog_theme = theme.clone();
            }
        }
        resolved
    }

    /// Returns what the variant `name` has where it says nothing.
    ///
    /// None where that is the style as it comes, which needs no telling.
    #[must_use]
    pub fn matched_by(&self, name: &StyleVariantName) -> Option<ResolvedStyleVariant> {
        self.base_of(name)
            .filter(|base| !base.is_built_in())
            .map(|base| self.resolved(&base))
    }

    /// Returns what the variant `name` can be based on: its style's built-in
    /// variant, then each other that is not based on it.
    pub fn bases_for(&self, name: &StyleVariantName) -> impl Iterator<Item = StyleVariantName> {
        std::iter::once(StyleVariantName::built_in(&name.style)).chain(
            self.of_style(&name.style)
                .filter(move |other| !self.lineage(other).contains(name)),
        )
    }

    /// Returns what is wrong with what the variants are based on.
    #[must_use]
    pub fn problems(&self) -> Vec<StyleVariantProblem> {
        self.iter()
            .filter_map(|(variant, _)| {
                let based_on = self.base_of(&variant)?;
                if !self.contains(&based_on) {
                    return Some(StyleVariantProblem::MissingBase { variant, based_on });
                }
                self.lineage(&based_on)
                    .contains(&variant)
                    .then_some(StyleVariantProblem::Loop { variant })
            })
            .collect()
    }

    /// Returns a name no variant of `style` has: `wanted`, or that and a
    /// number.
    ///
    /// # Panics
    ///
    /// Never: one more name is tried than there are variants.
    #[must_use]
    pub fn unused_name(&self, style: &str, wanted: &str) -> StyleVariantName {
        std::iter::once(wanted.to_owned())
            .chain(
                (2..=self.of_style(style).count() + 1).map(|number| format!("{wanted} {number}")),
            )
            .map(|name| StyleVariantName::named(style, &name))
            .find(|name| !self.contains(name))
            .expect("one more name is tried than there are variants")
    }

    /// Returns the key of the setting `rest` of the variant `name`, or without
    /// one the variant's own.
    ///
    /// None for a built-in variant, or where a part is empty.
    #[must_use]
    pub fn key_of(name: &StyleVariantName, rest: &[&str]) -> Option<ConfigPath> {
        let parts = [
            Self::KEY,
            name.style.as_str(),
            name.style_variant.as_deref()?,
        ];
        ConfigPath::from_parts(
            parts
                .into_iter()
                .chain(rest.iter().copied())
                .map(str::to_owned)
                .collect(),
        )
    }

    /// Checks that a variant can be called `name`.
    ///
    /// # Errors
    ///
    /// Returns why it cannot.
    pub fn check_name(name: &str) -> Result<(), StyleVariantNameError> {
        if name.is_empty() || name.trim() != name {
            return Err(StyleVariantNameError::Blank);
        }
        if name
            .contains(|character: char| matches!(character, '"' | '\\') || character.is_control())
        {
            return Err(StyleVariantNameError::Unwritable);
        }
        Ok(())
    }
}

/// One change to a style variant that whatever names it follows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "edit", rename_all = "kebab-case", deny_unknown_fields)]
pub enum StyleVariantEdit {
    /// Gives it another name, also in what shows it, in the settings and every
    /// output profile, and in what is based on it.
    Rename {
        /// Its style.
        style: String,
        /// Its name now.
        from: String,
        /// Its new name.
        to: String,
    },
    /// Removes it, if nothing shows it or is based on it.
    Remove {
        /// Its style.
        style: String,
        /// Its name.
        name: String,
    },
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[test]
    fn a_variant_is_found_by_its_style_and_name_and_named_with_both() {
        let variants: StyleVariants = serde_json::from_value(serde_json::json!({
            "default": { "red tint": { "style_options": { "palette": "crimson" } } },
            "nord": { "night": {} },
        }))
        .expect("the test's JSON has the type's shape");
        let red = StyleVariantName::named("default", "red tint");
        assert_eq!(red.to_string(), "default (red tint)");
        assert_eq!(
            variants
                .get(&red)
                .map(|found| &found.style_options["palette"]),
            Some(&"crimson".to_owned())
        );
        assert_eq!(
            variants.get(&StyleVariantName::named("nord", "red tint")),
            None
        );
        assert_eq!(variants.get(&StyleVariantName::built_in("default")), None);
        assert_eq!(
            variants.of_style("nord").collect::<Vec<_>>(),
            [StyleVariantName::named("nord", "night")]
        );
        assert_eq!(
            StyleVariants::key_of(&red, &[]).map(|key| key.to_string()),
            Some("style_variants.default.\"red tint\"".to_owned())
        );
    }

    /// Variants of the style `default`: `crimson` and `large` on `main`, and
    /// `huge` on `large`.
    fn family() -> StyleVariants {
        serde_json::from_value(serde_json::json!({ "default": {
            "main": {
                "style_options": { "font": "Serif", "palette": "slate" },
                "dialog_theme": "HighContrast",
            },
            "crimson": { "based_on": "main", "style_options": { "palette": "crimson" } },
            "large": { "based_on": "main", "style_options": { "size": "large" } },
            "huge": {
                "based_on": "large",
                "style_options": { "size": "huge" },
                "dialog_theme": "match_system",
            },
        } }))
        .expect("the test's JSON has the type's shape")
    }

    /// Returns the variants `names` of the style `default`.
    fn named(names: &[&str]) -> Vec<StyleVariantName> {
        names
            .iter()
            .map(|name| StyleVariantName::named("default", name))
            .collect()
    }

    #[rstest]
    #[case::one("main", &["font=Serif", "palette=slate"], "HighContrast")]
    #[case::on_another("crimson", &["font=Serif", "palette=crimson"], "HighContrast")]
    #[case::on_one_on_another("huge", &["font=Serif", "palette=slate", "size=huge"], "match_system")]
    #[case::none_there("gone", &[], "match_system")]
    fn a_variant_has_what_it_is_based_on_and_its_own_over_that(
        #[case] name: &str,
        #[case] options: &[&str],
        #[case] theme: &str,
    ) {
        let resolved = family().resolved(&StyleVariantName::named("default", name));
        let chosen: Vec<String> = resolved
            .style_options
            .iter()
            .map(|(option, choice)| format!("{option}={choice}"))
            .collect();
        assert_eq!(chosen, options);
        assert_eq!(String::from(resolved.dialog_theme), theme);
    }

    #[test]
    fn a_variant_can_be_based_on_any_but_itself_and_those_on_it() {
        let family = family();
        let offered = |name: &str| -> Vec<StyleVariantName> {
            family
                .bases_for(&StyleVariantName::named("default", name))
                .collect()
        };
        let built_in = StyleVariantName::built_in("default");
        assert_eq!(offered("main"), std::slice::from_ref(&built_in));
        assert_eq!(
            offered("large"),
            [vec![built_in], named(&["crimson", "main"])].concat()
        );
        assert_eq!(
            family.based_on(&StyleVariantName::named("default", "main")),
            named(&["crimson", "large"])
        );
    }

    #[test]
    fn a_loop_and_a_missing_base_are_told_of_and_what_can_be_had_is() {
        let variants: StyleVariants = serde_json::from_value(serde_json::json!({ "default": {
            "a": { "based_on": "b", "style_options": { "font": "Serif" } },
            "b": { "based_on": "a", "style_options": { "size": "large" } },
            "c": { "based_on": "gone", "style_options": { "size": "small" } },
            "d": { "based_on": "a" },
        } }))
        .expect("the test's JSON has the type's shape");
        let told: Vec<String> = variants
            .problems()
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(
            told,
            [
                "default (a) is based on itself",
                "default (b) is based on itself",
                "default (c) is based on default (gone), and there is no such style variant",
            ]
        );
        let options_of = |name: &str| {
            variants
                .resolved(&StyleVariantName::named("default", name))
                .style_options
                .len()
        };
        assert_eq!(options_of("a"), 2);
        assert_eq!(options_of("c"), 1);
        assert_eq!(family().problems(), []);
    }

    #[test]
    fn a_name_in_use_gets_a_number() {
        let variants: StyleVariants = serde_json::from_value(
            serde_json::json!({ "default": { "custom": {}, "custom 2": {} } }),
        )
        .expect("the test's JSON has the type's shape");
        assert_eq!(
            [
                variants.unused_name("default", "custom"),
                variants.unused_name("nord", "custom"),
            ],
            [
                StyleVariantName::named("default", "custom 3"),
                StyleVariantName::named("nord", "custom"),
            ]
        );
    }

    #[rstest]
    #[case::words("red tint", Ok(()))]
    #[case::nothing("", Err(StyleVariantNameError::Blank))]
    #[case::a_space_after("red ", Err(StyleVariantNameError::Blank))]
    #[case::a_quotation_mark("the \"red\" one", Err(StyleVariantNameError::Unwritable))]
    #[case::a_line_break("red\ntint", Err(StyleVariantNameError::Unwritable))]
    fn a_name_is_one_a_key_can_be_written_with(
        #[case] name: &str,
        #[case] expected: Result<(), StyleVariantNameError>,
    ) {
        assert_eq!(StyleVariants::check_name(name), expected);
    }
}
