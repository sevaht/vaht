//! What a program arranging outputs asks and is told: outputs' modes and
//! turns, arrangements to try, and output profiles to change.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Look, ModeDescription, Wallpapers};

/// How an output is turned, clockwise, and whether it is mirrored first.
///
/// It reads and writes as `outputs.toml` does (`normal`, `90`, `flipped-90`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub enum OutputTransform {
    /// As it is.
    #[default]
    #[serde(rename = "normal")]
    Normal,
    /// A quarter turn.
    #[serde(rename = "90")]
    Turned90,
    /// Upside down.
    #[serde(rename = "180")]
    Turned180,
    /// Three quarters of a turn.
    #[serde(rename = "270")]
    Turned270,
    /// Mirrored.
    #[serde(rename = "flipped")]
    Flipped,
    /// Mirrored, then a quarter turn.
    #[serde(rename = "flipped-90")]
    Flipped90,
    /// Mirrored, then upside down.
    #[serde(rename = "flipped-180")]
    Flipped180,
    /// Mirrored, then three quarters of a turn.
    #[serde(rename = "flipped-270")]
    Flipped270,
}

impl OutputTransform {
    /// Every transform: the turns, then the mirrored turns.
    pub const ALL: [Self; 8] = [
        Self::Normal,
        Self::Turned90,
        Self::Turned180,
        Self::Turned270,
        Self::Flipped,
        Self::Flipped90,
        Self::Flipped180,
        Self::Flipped270,
    ];

    /// Returns how `outputs.toml` writes this one.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Turned90 => "90",
            Self::Turned180 => "180",
            Self::Turned270 => "270",
            Self::Flipped => "flipped",
            Self::Flipped90 => "flipped-90",
            Self::Flipped180 => "flipped-180",
            Self::Flipped270 => "flipped-270",
        }
    }

    /// Returns whether the output's width and height swap places.
    #[must_use]
    pub const fn swaps_sides(self) -> bool {
        matches!(
            self,
            Self::Turned90 | Self::Turned270 | Self::Flipped90 | Self::Flipped270
        )
    }
}

/// How one output is to be set up.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OutputArrangement {
    /// Its connector's name, such as `HDMI-A-1`.
    pub connector: String,
    /// Whether it is on; the rest is not looked at when it is not.
    pub is_enabled: bool,
    /// One of the modes it offers; the one it has without it.
    pub mode: Option<ModeDescription>,
    /// Where its top left corner goes in the layout, in logical pixels.
    pub position: [i32; 2],
    /// How much larger everything is drawn on it, 0.25 to 8.
    pub scale: f64,
    /// How it is turned.
    pub transform: OutputTransform,
    /// Whether it is the primary output.
    pub is_primary: bool,
}

/// One output profile of `outputs.toml`, as IPC describes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProfileDescription {
    /// Its name.
    pub name: String,
    /// What can be chosen about it besides its layout.
    pub fields: ProfileFields,
    /// The outputs whose being connected applies it, or would if it applied
    /// itself: its `when_connected`, else the outputs it turns on.
    pub connections: Vec<String>,
    /// The outputs it turns on that are not connected; it can be applied
    /// when there are none.
    pub missing: Vec<String>,
    /// Whether it is the one applied.
    pub is_applied: bool,
}

/// What a profile says besides how its outputs are laid out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProfileFields {
    /// Whether `cycle-profile` stops at it.
    pub is_cycled: bool,
    /// Whether it applies itself when its outputs are connected.
    pub is_automatic: bool,
    /// The audio sinks it prefers, as patterns on their names, best first.
    pub audio: Vec<String>,
    /// How the outputs look while it is in use; without it, as the settings
    /// say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<Look>,
    /// The wallpapers while it is in use, in place of all of the settings';
    /// without it, as the settings say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wallpaper: Option<Box<Wallpapers>>,
}

/// One change to the profiles in `outputs.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "edit", rename_all = "kebab-case", deny_unknown_fields)]
pub enum ProfileEdit {
    /// Writes the outputs as they are now as the profile `name`, in place of
    /// the one of that name if there is one; it counts as applied.
    Save {
        /// The profile's name.
        name: String,
        /// The rest of what it says.
        fields: ProfileFields,
    },
    /// Changes what the profile `name` says, but not its outputs.
    SetFields {
        /// The profile's name.
        name: String,
        /// What it says from now on.
        fields: ProfileFields,
    },
    /// Makes the profile `name` carry these wallpapers, and nothing else of
    /// it changes.
    SetWallpaper {
        /// The profile's name.
        name: String,
        /// The wallpapers it carries from now on.
        wallpaper: Box<Wallpapers>,
    },
    /// Gives the profile `from` the name `to`.
    Rename {
        /// Its name now.
        from: String,
        /// Its new name.
        to: String,
    },
    /// Removes the profile `name`.
    Delete {
        /// The profile's name.
        name: String,
    },
    /// Moves the profile `name` to be the one at `index`, from 0: the order
    /// is the order `cycle-profile` goes through them.
    Move {
        /// The profile's name.
        name: String,
        /// Where it goes.
        index: usize,
    },
}
