//! Style variants: a style's options under a name, which a look starts from.
//!
//! `settings.toml` holds them by style, then by name
//! (`[style_variants.default."red tint"]`), apart from the look: an output
//! profile that carries a look names the same ones. A [`StyleBase`] is what a
//! look starts from, a style or a variant of it.

use std::collections::BTreeMap;
use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{ConfigPath, DialogTheme, LookChoice};

/// What a look has that starts from a style variant.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct StyleVariant {
    /// The choices of its style's options; the style's default for one left
    /// out.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub style_options: BTreeMap<String, String>,
    /// The GTK theme vaht's own windows are drawn in.
    ///
    /// When absent, it is as for a look that starts from the style itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dialog_theme: Option<DialogTheme>,
}

/// What a look starts from: a style as it is, or a variant of it.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(deny_unknown_fields)]
pub struct StyleBase {
    /// The style's name.
    pub style: String,
    /// The variant's name; none for the style as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style_variant: Option<String>,
}

impl StyleBase {
    /// Returns the style `style` as it is.
    #[must_use]
    pub fn plain(style: &str) -> Self {
        Self {
            style: style.to_owned(),
            style_variant: None,
        }
    }

    /// Returns the variant `name` of `style`.
    #[must_use]
    pub fn variant(style: &str, name: &str) -> Self {
        Self {
            style: style.to_owned(),
            style_variant: Some(name.to_owned()),
        }
    }
}

impl Default for StyleBase {
    fn default() -> Self {
        Self::plain(LookChoice::DEFAULT_STYLE)
    }
}

impl fmt::Display for StyleBase {
    /// Writes it as people are shown it: `default`, `default (red tint)`.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.style)?;
        match &self.style_variant {
            Some(name) => write!(formatter, " ({name})"),
            None => Ok(()),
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

    /// Returns the variant `base` names; none for a style as it is, and for a
    /// variant there is none of.
    #[must_use]
    pub fn get(&self, base: &StyleBase) -> Option<&StyleVariant> {
        self.0.get(&base.style)?.get(base.style_variant.as_ref()?)
    }

    /// Returns the variants of `style`, by name.
    pub fn of_style(&self, style: &str) -> impl Iterator<Item = StyleBase> {
        self.0
            .get(style)
            .into_iter()
            .flat_map(BTreeMap::keys)
            .map(|name| StyleBase::variant(style, name))
    }

    /// Returns each variant and what it is a base of, by style, then by name.
    pub fn iter(&self) -> impl Iterator<Item = (StyleBase, &StyleVariant)> {
        self.0.iter().flat_map(|(style, variants)| {
            variants
                .iter()
                .map(|(name, variant)| (StyleBase::variant(style, name), variant))
        })
    }

    /// Returns the key of the variant `base` names; none for a style as it is,
    /// or where a name is empty.
    #[must_use]
    pub fn key_of(base: &StyleBase) -> Option<ConfigPath> {
        let name = base.style_variant.as_ref()?;
        ConfigPath::from_parts(vec![Self::KEY.to_owned(), base.style.clone(), name.clone()])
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
    /// Gives it another name, in the settings and in every output profile that
    /// names it.
    Rename {
        /// Its style.
        style: String,
        /// Its name now.
        from: String,
        /// Its new name.
        to: String,
    },
    /// Removes it, if nothing names it.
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
        let red = StyleBase::variant("default", "red tint");
        assert_eq!(red.to_string(), "default (red tint)");
        assert_eq!(
            variants
                .get(&red)
                .map(|found| &found.style_options["palette"]),
            Some(&"crimson".to_owned())
        );
        assert_eq!(variants.get(&StyleBase::variant("nord", "red tint")), None);
        assert_eq!(variants.get(&StyleBase::plain("default")), None);
        assert_eq!(
            variants.of_style("nord").collect::<Vec<_>>(),
            [StyleBase::variant("nord", "night")]
        );
        assert_eq!(
            StyleVariants::key_of(&red).map(|key| key.to_string()),
            Some("style_variants.default.\"red tint\"".to_owned())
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
