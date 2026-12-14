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
    /// Text.
    pub text: Color,
    /// Text that matters less, such as a line of help.
    pub weak_text: Color,
    /// Behind what is selected.
    pub accent: Color,
    /// Text on the accent.
    pub on_accent: Color,
    /// Text that is a link.
    pub link: Color,
}
