//! The colors of vaht's own windows, as a style gives them.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::Color;

/// A handful of colors a window of controls is painted with, derived from a
/// style: its menus' ground and text and its focused titlebar, each pushed
/// lighter or darker until it reads on what it is drawn on.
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
    /// Labels and what is typed in controls: a step weaker than `text`, which
    /// headings and the control being used have.
    pub body_text: Color,
    /// Behind what is selected.
    pub accent: Color,
    /// Text on the accent.
    pub on_accent: Color,
    /// Text that is a link.
    pub link: Color,
}

/// What vaht's own windows (egui's) are colored by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DialogColors {
    /// egui's own dark or light colors, as the session's preference
    /// (`[session] color_scheme`) says.
    MatchSystem,
    /// egui's own dark colors, whatever the style.
    Dark,
    /// egui's own light colors, whatever the style.
    Light,
    /// The style shown where the window is.
    #[default]
    MatchStyle,
}

impl DialogColors {
    /// Every choice, in the order offered.
    pub const ALL: [Self; 4] = [Self::MatchSystem, Self::Dark, Self::Light, Self::MatchStyle];

    /// Returns the choice as a list shows it.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::MatchSystem => "Match system",
            Self::MatchStyle => "Match style",
            Self::Dark => "Dark",
            Self::Light => "Light",
        }
    }
}

/// The colors a window of vaht's is to have where it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "scheme", rename_all = "snake_case")]
pub enum DialogAppearance {
    /// egui's own dark colors.
    Dark,
    /// egui's own light colors.
    Light,
    /// These, from the style shown there.
    Style {
        /// The colors.
        colors: DialogPalette,
    },
}
