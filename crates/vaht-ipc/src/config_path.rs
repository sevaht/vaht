//! Where a setting is in a configuration file.
//!
//! Its parts from the top, written `focus.model`, or
//! `input.device."My Mouse".accel_speed` when a part is not a plain word.
//!
//! One grammar for everything that names a setting: the `set-setting`
//! action, `vaht config set`, and the edits the Global settings window sends.

use std::borrow::Cow;
use std::fmt;

use schemars::{JsonSchema, Schema, SchemaGenerator};
use serde::{Deserialize, Serialize};

use crate::{Interface, InterfaceVariants, Look, StyleVariants, Wallpapers};

/// The address of a setting: the keys to follow from the top of its file.
///
/// It has at least one part, and no part is empty. In JSON it is the list of
/// its parts.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "Vec<String>", into = "Vec<String>")]
pub struct ConfigPath(Vec<String>);

/// Why text is not a [`ConfigPath`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConfigPathError {
    /// No key where one is needed.
    #[error("a key is needed, such as focus.model")]
    Missing,
    /// A quoted part is not closed.
    #[error("the key `{0}` has an unclosed quote")]
    UnclosedQuote(String),
    /// The text does not begin with a key.
    #[error("`{0}` does not begin with a key")]
    NotAKey(String),
}

impl ConfigPath {
    /// Returns the path through `parts`; none if there are none, or one is
    /// empty.
    #[must_use]
    pub fn from_parts(parts: Vec<String>) -> Option<Self> {
        let is_path = !parts.is_empty() && parts.iter().all(|part| !part.is_empty());
        is_path.then_some(Self(parts))
    }

    /// Returns the path through `parts`, written in vaht's own code.
    ///
    /// # Panics
    ///
    /// Panics if there are no parts, or one is empty: a key vaht's code
    /// names is a path, which its tests keep so.
    #[must_use]
    pub fn of_static(parts: &'static [&'static str]) -> Self {
        Self::from_parts(parts.iter().map(|&part| part.to_owned()).collect())
            .expect("a key written in vaht's code has parts, none empty")
    }

    /// Returns the keys to follow, from the top of the file.
    #[must_use]
    pub fn parts(&self) -> &[String] {
        &self.0
    }

    /// Returns the last key, and the tables that lead to it.
    ///
    /// # Panics
    ///
    /// Never: a path has at least one part.
    #[must_use]
    pub fn split_last(&self) -> (&String, &[String]) {
        self.0
            .split_last()
            .expect("a path has at least one part, as from_parts makes sure")
    }

    /// Returns whether it is `other`, or a setting inside it.
    #[must_use]
    pub fn is_within(&self, other: &Self) -> bool {
        self.0.starts_with(&other.0)
    }

    /// Reads the path `text` begins with, and returns it with what follows
    /// (trimmed). A part is a plain word (letters, digits, `_`, `-`) or
    /// quoted; parts are separated by `.`; the path ends at whitespace or
    /// the end.
    ///
    /// # Errors
    ///
    /// Returns what is wrong with the key.
    pub fn parse_leading(text: &str) -> Result<(Self, &str), ConfigPathError> {
        let mut parts = Vec::new();
        let mut rest = text.trim_start();
        loop {
            let (part, after) = if let Some(quoted) = rest.strip_prefix('"') {
                let end = quoted
                    .find('"')
                    .ok_or_else(|| ConfigPathError::UnclosedQuote(text.to_owned()))?;
                (&quoted[..end], &quoted[end + 1..])
            } else {
                let end = rest
                    .find(|character: char| !Self::is_plain(character))
                    .unwrap_or(rest.len());
                (&rest[..end], &rest[end..])
            };
            if part.is_empty() {
                return Err(ConfigPathError::Missing);
            }
            parts.push(part.to_owned());
            match after.strip_prefix('.') {
                Some(next) => rest = next,
                None if after.is_empty() || after.starts_with(char::is_whitespace) => {
                    return Ok((Self(parts), after.trim()));
                }
                None => return Err(ConfigPathError::NotAKey(text.to_owned())),
            }
        }
    }

    /// Reads `text`, all of it a path.
    ///
    /// # Errors
    ///
    /// Returns what is wrong with the key, or that more follows it.
    pub fn parse(text: &str) -> Result<Self, ConfigPathError> {
        let (path, rest) = Self::parse_leading(text)?;
        if rest.is_empty() {
            Ok(path)
        } else {
            Err(ConfigPathError::NotAKey(text.to_owned()))
        }
    }

    /// Returns whether it is the address of part of a look: a style, its
    /// options, or a scope's own.
    #[must_use]
    pub fn is_of_look(&self) -> bool {
        Look::is_key(&self.0)
    }

    /// Returns whether it is the address of part of a style variant.
    #[must_use]
    pub fn is_of_style_variant(&self) -> bool {
        StyleVariants::is_key(&self.0)
    }

    /// Returns whether it is the address of part of the wallpapers.
    #[must_use]
    pub fn is_of_wallpaper(&self) -> bool {
        Wallpapers::is_key(&self.0)
    }

    /// Returns whether it is the address of part of which interface variant
    /// shows where.
    #[must_use]
    pub fn is_of_interface(&self) -> bool {
        Interface::is_key(&self.0)
    }

    /// Returns whether it is the address of part of an interface variant.
    #[must_use]
    pub fn is_of_interface_variant(&self) -> bool {
        InterfaceVariants::is_key(&self.0)
    }

    /// Returns whether `character` may be in a part written without quotes.
    const fn is_plain(character: char) -> bool {
        character.is_ascii_alphanumeric() || character == '_' || character == '-'
    }
}

impl fmt::Display for ConfigPath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, part) in self.0.iter().enumerate() {
            if index > 0 {
                formatter.write_str(".")?;
            }
            if part.chars().all(Self::is_plain) {
                formatter.write_str(part)?;
            } else {
                write!(formatter, "\"{part}\"")?;
            }
        }
        Ok(())
    }
}

impl TryFrom<Vec<String>> for ConfigPath {
    type Error = ConfigPathError;

    fn try_from(parts: Vec<String>) -> Result<Self, Self::Error> {
        Self::from_parts(parts).ok_or(ConfigPathError::Missing)
    }
}

impl From<ConfigPath> for Vec<String> {
    fn from(path: ConfigPath) -> Self {
        path.0
    }
}

impl JsonSchema for ConfigPath {
    fn schema_name() -> Cow<'static, str> {
        "ConfigPath".into()
    }

    fn json_schema(_generator: &mut SchemaGenerator) -> Schema {
        schemars::json_schema!({
            "type": "array",
            "items": { "type": "string", "minLength": 1 },
            "minItems": 1,
        })
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::one_part("focus", &["focus"], "")]
    #[case::dotted("focus.model sloppy", &["focus", "model"], "sloppy")]
    #[case::quoted(
        r#"input.device."My Mouse".accel_speed 0.5"#,
        &["input", "device", "My Mouse", "accel_speed"],
        "0.5"
    )]
    #[case::a_dot_in_quotes(r#"a."b.c""#, &["a", "b.c"], "")]
    fn a_path_is_read_up_to_whitespace(
        #[case] text: &str,
        #[case] parts: &[&str],
        #[case] rest: &str,
    ) {
        let (path, after) = ConfigPath::parse_leading(text).expect("a path");
        assert_eq!(path.parts(), parts);
        assert_eq!(after, rest);
    }

    #[rstest]
    #[case::empty("")]
    #[case::leading_dot(".focus")]
    #[case::trailing_dot("focus.")]
    #[case::unclosed_quote(r#"a."b"#)]
    #[case::not_a_key("focus=1")]
    fn text_that_is_not_a_path_is_refused(#[case] text: &str) {
        assert!(ConfigPath::parse_leading(text).is_err(), "{text}");
    }

    #[rstest]
    #[case::plain("focus.model")]
    #[case::quoted(r#"input.device."My Mouse".accel_speed"#)]
    fn a_path_displays_as_it_parses(#[case] text: &str) {
        assert_eq!(
            ConfigPath::parse(text)
                .expect("the test's key is well-formed")
                .to_string(),
            text
        );
    }

    #[test]
    fn a_path_is_its_parts_in_json() {
        let path = ConfigPath::parse("blur.spread").expect("blur.spread is a path");
        let json = serde_json::to_string(&path).expect("a list of strings encodes");
        assert_eq!(json, r#"["blur","spread"]"#);
        assert_eq!(serde_json::from_str::<ConfigPath>(&json).ok(), Some(path));
    }

    #[rstest]
    #[case::no_parts("[]")]
    #[case::an_empty_part(r#"["blur",""]"#)]
    fn json_that_is_no_path_is_refused(#[case] json: &str) {
        assert!(serde_json::from_str::<ConfigPath>(json).is_err(), "{json}");
    }
}
