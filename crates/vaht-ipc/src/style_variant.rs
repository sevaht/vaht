//! Style variants: a style's options under a name, which outputs show.
//!
//! `settings.toml` holds them by style, then by name
//! (`[style_variants.classic."red tint"]`), apart from the look, which only
//! says what shows which: an output profile that carries a look names the same
//! ones. A style as it comes is a variant too, the *built-in* one, which has no
//! name of its own and cannot be changed. A variant can have another of its
//! style as its *parent*, and has what that has of all it leaves out.

use std::collections::BTreeMap;
use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::variant_family::unused_variant_name;
use crate::{ConfigPath, DialogTheme, LookChoice, UsesOfRemoved, VariantFamily, VariantProblem};

/// What a style variant says itself.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct StyleVariant {
    /// The variant of the same style it has all it leaves out from; the
    /// built-in one when absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// The choices of its style's options.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub style_options: BTreeMap<String, String>,
    /// The GTK theme vaht's own windows are drawn in; the desktop's where
    /// neither it nor its parent says.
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

    /// Returns what to call it where only its own style's are listed: its
    /// name, or the style's for the built-in one.
    #[must_use]
    pub fn title_in_style(&self) -> &str {
        match &self.style_variant {
            Some(name) => name,
            None if self.style == LookChoice::DEFAULT_STYLE => LookChoice::DEFAULT_STYLE_TITLE,
            None => &self.style,
        }
    }
}

impl Default for StyleVariantName {
    fn default() -> Self {
        Self::built_in(LookChoice::DEFAULT_STYLE)
    }
}

impl fmt::Display for StyleVariantName {
    /// Writes it as people are shown it: `classic`, `classic (red tint)`.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.style)?;
        match &self.style_variant {
            Some(name) => write!(formatter, " ({name})"),
            None => Ok(()),
        }
    }
}

/// What to call each style variant in a list of them.
///
/// The style is named only where there are several to tell apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StyleVariantTitles {
    /// All there are, or will be, are of one style: `red tint`.
    OfOneStyle,
    /// They are of several: `red tint (Classic)`.
    OfSeveralStyles,
}

impl StyleVariantTitles {
    /// Returns what to call variants where there are `style_count` styles.
    #[must_use]
    pub const fn of_styles(style_count: usize) -> Self {
        if style_count > 1 {
            Self::OfSeveralStyles
        } else {
            Self::OfOneStyle
        }
    }

    /// Returns what to call `variant`.
    ///
    /// A built-in one is called as its style.
    #[must_use]
    pub fn of(self, variant: &StyleVariantName) -> String {
        let title = variant.title_in_style();
        match self {
            Self::OfSeveralStyles if !variant.is_built_in() => {
                let style = StyleVariantName::built_in(&variant.style);
                format!("{title} ({})", style.title_in_style())
            }
            Self::OfOneStyle | Self::OfSeveralStyles => title.to_owned(),
        }
    }
}

/// All a style variant has, what its parent has included.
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

    /// Returns what the variant `child` is to say itself to have all it has now
    /// once its parent is removed, and that one's parent is its own.
    ///
    /// None for one that has no parent but the built-in one.
    #[must_use]
    pub fn without_parent(&self, child: &StyleVariantName) -> Option<StyleVariant> {
        let said = self.get(child)?;
        let removed = self.parent_of(child)?;
        let taken_on = self.get(&removed)?;
        let mut style_options = taken_on.style_options.clone();
        style_options.extend(said.style_options.clone());
        Some(StyleVariant {
            // One that is the parent of its own parent is left with none.
            parent: taken_on.parent.clone().filter(|parent| {
                let parent = StyleVariantName::named(&child.style, parent);
                parent != *child && parent != removed && self.contains(&parent)
            }),
            style_options,
            dialog_theme: said
                .dialog_theme
                .clone()
                .or_else(|| taken_on.dialog_theme.clone()),
        })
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

    /// Returns what is wrong with the variants' parents.
    #[must_use]
    pub fn problems(&self) -> Vec<VariantProblem<StyleVariantName>> {
        self.iter()
            .filter_map(|(variant, _)| self.problem_of(&variant))
            .collect()
    }

    /// Returns a name no variant of `style` has: `wanted`, or that and a
    /// number.
    #[must_use]
    pub fn unused_name(&self, style: &str, wanted: &str) -> StyleVariantName {
        let name = unused_variant_name(wanted, |name| {
            !self.contains(&StyleVariantName::named(style, name))
        });
        StyleVariantName::named(style, &name)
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
}

impl VariantFamily for StyleVariants {
    type Name = StyleVariantName;

    fn contains(&self, name: &StyleVariantName) -> bool {
        name.is_built_in() || self.get(name).is_some()
    }

    fn parent_of(&self, name: &StyleVariantName) -> Option<StyleVariantName> {
        Some(StyleVariantName {
            style: name.style.clone(),
            style_variant: self.get(name)?.parent.clone(),
        })
    }

    fn built_in_for(&self, name: &StyleVariantName) -> StyleVariantName {
        StyleVariantName::built_in(&name.style)
    }

    fn named_beside(&self, name: &StyleVariantName) -> Vec<StyleVariantName> {
        self.of_style(&name.style).collect()
    }
}

/// One change to a style variant that whatever names it follows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "edit", rename_all = "kebab-case", deny_unknown_fields)]
pub enum StyleVariantEdit {
    /// Gives it another name, also in what shows it, in the settings and every
    /// output profile, and in those whose parent it is.
    Rename {
        /// Its style.
        style: String,
        /// Its name now.
        from: String,
        /// Its new name.
        to: String,
    },
    /// Has it say itself all it has from its parent, whose parent then is its
    /// own: it looks the same, and no longer follows that one.
    AbsorbParent {
        /// Its style.
        style: String,
        /// Its name.
        name: String,
    },
    /// Removes it.
    Remove {
        /// Its style.
        style: String,
        /// Its name.
        name: String,
        /// What becomes of all that uses it.
        #[serde(default)]
        uses: UsesOfRemoved,
    },
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;
    use crate::{VariantNameError, check_variant_name};

    #[test]
    fn a_variant_is_found_by_its_style_and_name_and_named_with_both() {
        let variants: StyleVariants = serde_json::from_value(serde_json::json!({
            "classic": { "red tint": { "style_options": { "palette": "crimson" } } },
            "nord": { "night": {} },
        }))
        .expect("the test's JSON has the type's shape");
        let red = StyleVariantName::named("classic", "red tint");
        assert_eq!(red.to_string(), "classic (red tint)");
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
        assert_eq!(variants.get(&StyleVariantName::built_in("classic")), None);
        assert_eq!(
            variants.of_style("nord").collect::<Vec<_>>(),
            [StyleVariantName::named("nord", "night")]
        );
        assert_eq!(
            StyleVariants::key_of(&red, &[]).map(|key| key.to_string()),
            Some("style_variants.classic.\"red tint\"".to_owned())
        );
    }

    /// Variants of the style `classic`: `crimson` and `large` on `main`, and
    /// `huge` on `large`.
    fn family() -> StyleVariants {
        serde_json::from_value(serde_json::json!({ "classic": {
            "main": {
                "style_options": { "font": "Serif", "palette": "slate" },
                "dialog_theme": "HighContrast",
            },
            "crimson": { "parent": "main", "style_options": { "palette": "crimson" } },
            "large": { "parent": "main", "style_options": { "size": "large" } },
            "huge": {
                "parent": "large",
                "style_options": { "size": "huge" },
                "dialog_theme": "match_system",
            },
        } }))
        .expect("the test's JSON has the type's shape")
    }

    /// Returns the variants `names` of the style `classic`.
    fn named(names: &[&str]) -> Vec<StyleVariantName> {
        names
            .iter()
            .map(|name| StyleVariantName::named("classic", name))
            .collect()
    }

    #[rstest]
    #[case::one("main", &["font=Serif", "palette=slate"], "HighContrast")]
    #[case::on_another("crimson", &["font=Serif", "palette=crimson"], "HighContrast")]
    #[case::on_one_on_another("huge", &["font=Serif", "palette=slate", "size=huge"], "match_system")]
    #[case::none_there("gone", &[], "match_system")]
    fn a_variant_has_what_its_parent_has_and_its_own_over_that(
        #[case] name: &str,
        #[case] options: &[&str],
        #[case] theme: &str,
    ) {
        let resolved = family().resolved(&StyleVariantName::named("classic", name));
        let chosen: Vec<String> = resolved
            .style_options
            .iter()
            .map(|(option, choice)| format!("{option}={choice}"))
            .collect();
        assert_eq!(chosen, options);
        assert_eq!(String::from(resolved.dialog_theme), theme);
    }

    #[test]
    fn a_variant_has_all_it_had_once_its_parent_is_removed() {
        let mut variants: StyleVariants = serde_json::from_value(serde_json::json!({
            "classic": {
                "main": { "style_options": { "font": "Serif" } },
                "red": {
                    "parent": "main",
                    "dialog_theme": "Orchis",
                    "style_options": { "palette": "crimson", "size": "large" },
                },
                "tall": { "parent": "red", "style_options": { "size": "huge" } },
            },
        }))
        .expect("the test's JSON has the type's shape");
        let named = |name| StyleVariantName::named("classic", name);
        let tall = named("tall");
        let before = variants.resolved(&tall);
        let without = variants.without_parent(&tall).expect("its parent is red");
        assert_eq!(without.parent.as_deref(), Some("main"));
        assert!(
            !without.style_options.contains_key("font"),
            "main still says it"
        );
        let of_style = variants.0.get_mut("classic").expect("the style's variants");
        of_style.remove("red");
        of_style.insert("tall".to_owned(), without);
        assert_eq!(variants.resolved(&tall), before);
        assert_eq!(variants.without_parent(&named("main")), None);
    }

    #[test]
    fn the_parent_of_a_variant_can_be_any_but_itself_and_its_descendants() {
        let family = family();
        let offered = |name: &str| -> Vec<StyleVariantName> {
            family.parents_for(&StyleVariantName::named("classic", name))
        };
        let built_in = StyleVariantName::built_in("classic");
        assert_eq!(offered("main"), std::slice::from_ref(&built_in));
        assert_eq!(
            offered("large"),
            [vec![built_in], named(&["crimson", "main"])].concat()
        );
        assert_eq!(
            family.children_of(&StyleVariantName::named("classic", "main")),
            named(&["crimson", "large"])
        );
    }

    #[test]
    fn a_loop_and_a_missing_base_are_told_of_and_what_can_be_had_is() {
        let variants: StyleVariants = serde_json::from_value(serde_json::json!({ "classic": {
            "a": { "parent": "b", "style_options": { "font": "Serif" } },
            "b": { "parent": "a", "style_options": { "size": "large" } },
            "c": { "parent": "gone", "style_options": { "size": "small" } },
            "d": { "parent": "a" },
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
                "classic (a) is its own parent, or its parent's",
                "classic (b) is its own parent, or its parent's",
                "the parent of classic (c) is classic (gone), and there is no such variant",
            ]
        );
        let options_of = |name: &str| {
            variants
                .resolved(&StyleVariantName::named("classic", name))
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
            serde_json::json!({ "classic": { "custom": {}, "custom 2": {} } }),
        )
        .expect("the test's JSON has the type's shape");
        assert_eq!(
            [
                variants.unused_name("classic", "custom"),
                variants.unused_name("nord", "custom"),
            ],
            [
                StyleVariantName::named("classic", "custom 3"),
                StyleVariantName::named("nord", "custom"),
            ]
        );
    }

    #[rstest]
    #[case::words("red tint", Ok(()))]
    #[case::nothing("", Err(VariantNameError::Blank))]
    #[case::a_space_after("red ", Err(VariantNameError::Blank))]
    #[case::a_quotation_mark("the \"red\" one", Err(VariantNameError::Unwritable))]
    #[case::a_line_break("red\ntint", Err(VariantNameError::Unwritable))]
    fn a_name_is_one_a_key_can_be_written_with(
        #[case] name: &str,
        #[case] expected: Result<(), VariantNameError>,
    ) {
        assert_eq!(check_variant_name(name), expected);
    }
}
