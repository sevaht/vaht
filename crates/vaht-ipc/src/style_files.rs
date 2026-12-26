//! The files a look is made of: styles, and the choices of their options.

use std::borrow::Cow;
use std::fmt;
use std::str::FromStr;

use schemars::{JsonSchema, Schema, SchemaGenerator};
use serde::{Deserialize, Serialize};

use crate::ConfigEdit;

/// The name of a style's file, or of a choice's that styles share (02 §10.5).
///
/// It is written `mine` for `styles/mine.toml`, and `palette/dusk` for
/// `options/palette/dusk.toml`. Neither part is a path.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct StyleFileName {
    /// The option it is a choice of; none for a style.
    option: Option<String>,
    /// The style's name, or the choice's.
    name: String,
}

/// Why text is not a [`StyleFileName`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "{0:?} is no name of a style, such as `mine`, or of an option's choice, such as `palette/dusk`"
)]
pub struct NotAStyleFileName(String);

impl StyleFileName {
    /// Returns whether `name` names a file without being a path to one.
    #[must_use]
    pub fn is_plain(name: &str) -> bool {
        !name.is_empty() && !name.contains(['/', '\0']) && !name.starts_with('.')
    }

    /// Returns the name of the style `name`; none if it is not a plain name.
    #[must_use]
    pub fn of_style(name: &str) -> Option<Self> {
        Self::is_plain(name).then(|| Self {
            option: None,
            name: name.to_owned(),
        })
    }

    /// Returns the name of the choice `choice` of `option`; none if either is
    /// not a plain name.
    #[must_use]
    pub fn of_choice(option: &str, choice: &str) -> Option<Self> {
        (Self::is_plain(option) && Self::is_plain(choice)).then(|| Self {
            option: Some(option.to_owned()),
            name: choice.to_owned(),
        })
    }

    /// Returns the option it is a choice of; none for a style.
    #[must_use]
    pub fn option(&self) -> Option<&str> {
        self.option.as_deref()
    }

    /// Returns the style's name, or the choice's.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }
}

impl fmt::Display for StyleFileName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(option) = &self.option {
            write!(formatter, "{option}/")?;
        }
        formatter.write_str(&self.name)
    }
}

impl FromStr for StyleFileName {
    type Err = NotAStyleFileName;

    fn from_str(text: &str) -> Result<Self, NotAStyleFileName> {
        match text.split_once('/') {
            Some((option, choice)) => Self::of_choice(option, choice),
            None => Self::of_style(text),
        }
        .ok_or_else(|| NotAStyleFileName(text.to_owned()))
    }
}

impl TryFrom<String> for StyleFileName {
    type Error = NotAStyleFileName;

    fn try_from(text: String) -> Result<Self, NotAStyleFileName> {
        text.parse()
    }
}

impl From<StyleFileName> for String {
    fn from(name: StyleFileName) -> Self {
        name.to_string()
    }
}

impl JsonSchema for StyleFileName {
    fn schema_name() -> Cow<'static, str> {
        "StyleFileName".into()
    }

    fn json_schema(_generator: &mut SchemaGenerator) -> Schema {
        schemars::json_schema!({
            "type": "string",
            "description": "A style's name, as `mine`, or an option's choice's, as `palette/dusk`.",
            "pattern": "^[^./][^/]*(/[^./][^/]*)?$",
        })
    }
}

/// A style's file, or a choice's that styles share.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StyleFileDescription {
    /// Its name.
    pub name: StyleFileName,
    /// Whether the configuration directory has it; it is then used in place of
    /// an installed one of the name.
    pub is_yours: bool,
    /// Whether one of the name comes with vaht.
    pub is_installed: bool,
    /// Whether the settings or an output profile choose it.
    pub is_in_use: bool,
}

/// One change to a style's file, or a choice's.
///
/// What is installed with vaht stays as it is: the change makes a file of the
/// name in the configuration directory, which is used in its place.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "edit", rename_all = "kebab-case", deny_unknown_fields)]
pub enum StyleFileEdit {
    /// Makes the file say `text`, whether or not there is one.
    Put {
        /// The whole file, as TOML.
        text: String,
    },
    /// Changes keys of the file, keeping its comments and all else it says.
    Change {
        /// The changes, made in order.
        edits: Vec<ConfigEdit>,
    },
    /// Removes the file from the configuration directory. An installed one of
    /// the name is then used again.
    Remove {},
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::style("mine", None, "mine")]
    #[case::choice("palette/dusk", Some("palette"), "dusk")]
    fn a_name_reads_as_it_is_written(
        #[case] text: &str,
        #[case] option: Option<&str>,
        #[case] name: &str,
    ) {
        let read: StyleFileName = text.parse().expect("a style file's name");
        assert_eq!((read.option(), read.name()), (option, name));
        assert_eq!(read.to_string(), text);
    }

    #[rstest]
    #[case::empty("")]
    #[case::out_of_the_directory("../settings")]
    #[case::hidden(".secret")]
    #[case::no_choice("palette/")]
    #[case::too_deep("palette/dusk/deeper")]
    fn a_path_is_no_name(#[case] text: &str) {
        text.parse::<StyleFileName>().expect_err(text);
    }
}
