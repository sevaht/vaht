//! What a program arranging outputs asks and is told.
//!
//! That is outputs' modes and turns, arrangements to try, and output profiles
//! to change.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{InterfaceSettings, Look, ModeDescription, Wallpapers};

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

/// A mode as a profile says it: a size, and a refresh rate.
///
/// The rate is left out when the output's best at that size is meant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProfileMode {
    /// Its width, in pixels.
    pub width: i32,
    /// Its height, in pixels.
    pub height: i32,
    /// Its refresh rate, in millihertz, if the profile says one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_millihertz: Option<i32>,
}

/// One output of a profile's layout: an entry of its `outputs`, or a
/// connected output it turns off.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProfileOutput {
    /// Which entry of the profile's `outputs` it is, from 0; none for a
    /// connected output the profile turns off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<usize>,
    /// What the entry matches, as written.
    ///
    /// It is a connector, or a make and model; the connector of an output the
    /// profile turns off.
    pub label: String,
    /// The connected output it is, by connector; none if none connected
    /// matches it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connector: Option<String>,
    /// Whether the profile turns it on.
    pub is_enabled: bool,
    /// Its mode, if the profile says one; the output's preferred one without.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<ProfileMode>,
    /// Where its top left corner goes, in logical pixels, if the profile says.
    ///
    /// Without, it goes in a row to the right of those it places.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<[i32; 2]>,
    /// How much larger everything is drawn on it.
    pub scale: f64,
    /// How it is turned.
    pub transform: OutputTransform,
    /// Whether it is the primary output while the profile is applied, as far
    /// as the profile says.
    pub is_primary: bool,
}

/// The layout a saved profile is given.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", content = "outputs", rename_all = "kebab-case")]
pub enum ProfileLayout {
    /// The outputs as they are now; a profile saved so counts as applied.
    AsTheOutputsAre,
    /// These outputs, as the profile is to set them up.
    ///
    /// The outputs on are its entries from now on, each keeping what else its
    /// entry said.
    Given(Vec<ProfileOutput>),
    /// The layout the profile has; it must exist.
    Unchanged,
}

/// One output profile of `outputs.toml`, as IPC describes it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProfileDescription {
    /// Its name.
    pub name: String,
    /// What can be chosen about it besides its layout.
    pub fields: ProfileFields,
    /// The outputs it turns on that are not connected; it can be applied
    /// when there are none.
    pub missing: Vec<String>,
    /// Whether it is the one applied.
    pub is_applied: bool,
    /// How it sets the outputs up: each entry of its `outputs`, then each
    /// connected output it turns off.
    pub layout: Vec<ProfileOutput>,
}

/// What a profile says besides how its outputs are laid out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProfileFields {
    /// Whether `cycle-profile` stops at it.
    pub is_cycled: bool,
    /// The outputs whose being connected applies it by itself.
    ///
    /// Each is named as its match is: a connector, else the display's make,
    /// model and serial.
    ///
    /// None for a profile that is only applied when asked. Of the profiles
    /// whose outputs are all connected, the one listing most applies.
    pub when_connected: Vec<String>,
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
    /// The interface settings while it is in use.
    ///
    /// They take the place of all of the settings'; without it, the settings
    /// say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interface: Option<Box<InterfaceSettings>>,
}

/// One change to the profiles in `outputs.toml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "edit", rename_all = "kebab-case", deny_unknown_fields)]
pub enum ProfileEdit {
    /// Writes the profile `name`: its layout as `layout` says, and `fields`.
    /// A profile of that name is written over, keeping what else it says;
    /// without one, a new one is made, which needs a layout.
    Save {
        /// The profile's name.
        name: String,
        /// What it says besides its layout.
        fields: ProfileFields,
        /// Its layout.
        layout: ProfileLayout,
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
    /// Moves the profile `name` to be the one at `index`, from 0.
    ///
    /// The order is the order `cycle-profile` goes through them.
    Move {
        /// The profile's name.
        name: String,
        /// Where it goes.
        index: usize,
    },
}
