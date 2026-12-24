//! The colors of vaht's own windows, as a style gives them.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::Color;

/// A handful of colors a window of controls is painted with, derived from a
/// style.
///
/// Its menus' ground and text and its focused titlebar, each pushed lighter or
/// darker until it reads on what it is drawn on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DialogPalette {
    /// Whether the background is dark.
    pub is_dark: bool,
    /// Behind everything.
    pub background: Color,
    /// The strongest text: headings, and a control being used.
    pub text: Color,
    /// Text that matters less, such as a line of help.
    pub weak_text: Color,
    /// Labels: a step weaker than `text`, which headings and controls have.
    pub body_text: Color,
    /// Behind what is selected.
    pub accent: Color,
    /// Text on the accent.
    pub on_accent: Color,
    /// Text that is a link.
    pub link: Color,
}

/// What vaht's own windows (GTK 4) are colored by.
///
/// Written as a word (`match_style`) or, for a palette of the default style,
/// `palette:` and its name (`palette:crimson`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "String", into = "String")]
#[schemars(
    with = "String",
    description = "match_system, dark, light, match_style, or palette:<name> for a palette of the \
                   default style"
)]
pub enum DialogColors {
    /// The user's GTK theme, dark or light as the session's preference
    /// (`[session] color_scheme`) says.
    MatchSystem,
    /// The user's GTK theme in its dark variant, whatever the style.
    Dark,
    /// The user's GTK theme in its light variant, whatever the style.
    Light,
    /// The style shown where the window is.
    #[default]
    MatchStyle,
    /// The colors of this palette of the default style, whatever the style
    /// shown.
    Palette(Box<str>),
}

impl DialogColors {
    /// The choices that are words, in the order offered.
    pub const WORDS: [Self; 4] = [Self::MatchSystem, Self::Dark, Self::Light, Self::MatchStyle];

    /// What a palette's name follows in the written form.
    const PALETTE_PREFIX: &'static str = "palette:";

    /// Returns the choice as a list shows it.
    #[must_use]
    pub fn title(&self) -> String {
        match self {
            Self::MatchSystem => "Match system".to_owned(),
            Self::MatchStyle => "Match style".to_owned(),
            Self::Dark => "Dark".to_owned(),
            Self::Light => "Light".to_owned(),
            Self::Palette(name) => format!("Palette: {name}"),
        }
    }
}

impl From<DialogColors> for String {
    fn from(colors: DialogColors) -> Self {
        match colors {
            DialogColors::MatchSystem => "match_system".to_owned(),
            DialogColors::Dark => "dark".to_owned(),
            DialogColors::Light => "light".to_owned(),
            DialogColors::MatchStyle => "match_style".to_owned(),
            DialogColors::Palette(name) => format!("{}{name}", DialogColors::PALETTE_PREFIX),
        }
    }
}

impl TryFrom<String> for DialogColors {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        match text.as_str() {
            "match_system" => Ok(Self::MatchSystem),
            "dark" => Ok(Self::Dark),
            "light" => Ok(Self::Light),
            "match_style" => Ok(Self::MatchStyle),
            other => match other.strip_prefix(Self::PALETTE_PREFIX) {
                Some(name) if !name.is_empty() => Ok(Self::Palette(name.into())),
                _ => Err(format!(
                    "`{other}` is not match_system, dark, light, match_style or \
                     palette:<name>"
                )),
            },
        }
    }
}

/// What a window of vaht's is to look like where it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "scheme", rename_all = "snake_case")]
pub enum DialogAppearance {
    /// The user's GTK theme in its dark variant.
    Dark,
    /// The user's GTK theme in its light variant.
    Light,
    /// These, from the style shown there.
    Style {
        /// The colors.
        colors: DialogPalette,
        /// The family of the text's font, as fontconfig knows it: that of
        /// the style's menu items.
        typeface: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_is_written_as_a_word_or_a_palettes_name() {
        for (text, colors) in [
            ("match_system", DialogColors::MatchSystem),
            ("dark", DialogColors::Dark),
            ("light", DialogColors::Light),
            ("match_style", DialogColors::MatchStyle),
            ("palette:crimson", DialogColors::Palette("crimson".into())),
        ] {
            assert_eq!(
                serde_json::to_value(&colors).expect("plain data always converts to JSON"),
                text
            );
            let read: DialogColors =
                serde_json::from_value(text.into()).expect("the test's JSON has the type's shape");
            assert_eq!(read, colors);
        }
        for refused in ["", "palette:", "palette", "blue"] {
            assert!(
                serde_json::from_value::<DialogColors>(refused.into()).is_err(),
                "{refused}"
            );
        }
    }
}
