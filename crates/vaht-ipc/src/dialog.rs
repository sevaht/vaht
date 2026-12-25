//! The GTK theme of vaht's own windows.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The GTK theme vaht's own windows (GTK 4) are drawn in.
///
/// Written as `match_system`, or as a theme's name (`Adwaita`,
/// `HighContrast`, the name of a theme's directory).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "String", into = "String")]
#[schemars(
    with = "String",
    description = "match_system, or the name of a GTK theme (Adwaita, HighContrast, the name of a \
                   theme's directory)"
)]
pub enum DialogTheme {
    /// The desktop's GTK theme, and its dark or light preference, as every
    /// GTK program has them.
    #[default]
    MatchSystem,
    /// This GTK theme, dark or light as the desktop prefers.
    Named(Box<str>),
}

impl DialogTheme {
    /// How [`DialogTheme::MatchSystem`] is written.
    const MATCH_SYSTEM: &'static str = "match_system";

    /// Returns the choice as a list shows it.
    #[must_use]
    pub fn title(&self) -> &str {
        match self {
            Self::MatchSystem => "Match system",
            Self::Named(name) => name,
        }
    }
}

impl From<DialogTheme> for String {
    fn from(theme: DialogTheme) -> Self {
        match theme {
            DialogTheme::MatchSystem => DialogTheme::MATCH_SYSTEM.to_owned(),
            DialogTheme::Named(name) => name.into(),
        }
    }
}

impl TryFrom<String> for DialogTheme {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        match text.as_str() {
            Self::MATCH_SYSTEM => Ok(Self::MatchSystem),
            "" => Err("a theme's name is not empty: write match_system or a name".to_owned()),
            name => Ok(Self::Named(name.into())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_theme_is_written_as_match_system_or_its_name() {
        for (text, theme) in [
            ("match_system", DialogTheme::MatchSystem),
            ("Adwaita", DialogTheme::Named("Adwaita".into())),
            ("Orchis Dark", DialogTheme::Named("Orchis Dark".into())),
        ] {
            assert_eq!(
                serde_json::to_value(&theme).expect("plain data always converts to JSON"),
                text
            );
            let read: DialogTheme =
                serde_json::from_value(text.into()).expect("the test's JSON has the type's shape");
            assert_eq!(read, theme);
        }
        assert!(serde_json::from_value::<DialogTheme>("".into()).is_err());
    }
}
