//! What a program arranging outputs asks and is told.
//!
//! That is outputs' modes and turns, arrangements to try, and output profiles
//! to change.

use std::collections::BTreeSet;
use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Computers, ConfigEdit, Interface, Look, ModeDescription, OutputKey, Wallpapers};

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

/// When an output's refresh rate follows what is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Vrr {
    /// Never.
    Off,
    /// Always.
    On,
    /// While a fullscreen window is shown: games and video.
    #[default]
    Fullscreen,
}

impl Vrr {
    /// Every choice.
    pub const ALL: [Self; 3] = [Self::Off, Self::On, Self::Fullscreen];

    /// Returns how `outputs.toml` writes this one.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
            Self::Fullscreen => "fullscreen",
        }
    }
}

/// What is to change of how one output is set up.
///
/// What it does not say stays as it is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OutputChange {
    /// Its connector's name, such as `HDMI-A-1`.
    pub connector: String,
    /// Whether it is on.
    ///
    /// One turned on goes right of the others unless a position is given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_enabled: Option<bool>,
    /// One of the modes it offers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<WantedMode>,
    /// Where its top left corner goes in the layout, in logical pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<[i32; 2]>,
    /// How much larger everything is drawn on it, 0.25 to 8.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<f64>,
    /// How it is turned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transform: Option<OutputTransform>,
    /// Whether it becomes the primary output.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_primary: bool,
    /// When its refresh rate follows what is shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vrr: Option<Vrr>,
    /// Whether it is driven in HDR, if it can be.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hdr: Option<bool>,
}

impl OutputChange {
    /// Returns a change to the output on `connector` that says nothing yet.
    #[must_use]
    pub const fn to(connector: String) -> Self {
        Self {
            connector,
            is_enabled: None,
            mode: None,
            position: None,
            scale: None,
            transform: None,
            is_primary: false,
            vrr: None,
            hdr: None,
        }
    }

    /// Returns whether it says anything besides that the output is on or off.
    #[must_use]
    pub fn sets_up(&self) -> bool {
        *self
            != Self {
                is_enabled: self.is_enabled,
                ..Self::to(self.connector.clone())
            }
    }
}

/// A mode asked for: a size, and a refresh rate.
///
/// The rate is left out when the output's best at that size is meant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WantedMode {
    /// Its width, in pixels.
    pub width: i32,
    /// Its height, in pixels.
    pub height: i32,
    /// Its refresh rate, in millihertz, if one is asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_millihertz: Option<i32>,
}

impl WantedMode {
    /// The refresh rates a mode can be written with, in hertz.
    const HERTZ: std::ops::RangeInclusive<f64> = 1.0..=1000.0;

    /// Reads `WIDTHxHEIGHT` with an optional `@HERTZ` (which may end in
    /// `Hz`); none if it is not one.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let (size, refresh) = match text.split_once('@') {
            Some((size, refresh)) => (size, Some(refresh)),
            None => (text, None),
        };
        let (width, height) = size.split_once('x')?;
        let (width, height): (i32, i32) = (width.parse().ok()?, height.parse().ok()?);
        if width <= 0 || height <= 0 {
            return None;
        }
        let refresh_millihertz = match refresh {
            Some(hertz) => {
                let hertz = hertz
                    .strip_suffix("Hz")
                    .or_else(|| hertz.strip_suffix("hz"))
                    .unwrap_or(hertz);
                let hertz: f64 = hertz.parse().ok()?;
                if !Self::HERTZ.contains(&hertz) {
                    return None;
                }
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "at most a million millihertz, checked above"
                )]
                Some((hertz * 1000.0).round() as i32)
            }
            None => None,
        };
        Some(Self {
            width,
            height,
            refresh_millihertz,
        })
    }
}

impl fmt::Display for WantedMode {
    /// As `outputs.toml` writes it: `1920x1080@60`.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}x{}", self.width, self.height)?;
        if let Some(millihertz) = self.refresh_millihertz {
            write!(formatter, "@{}", f64::from(millihertz) / 1000.0)?;
        }
        Ok(())
    }
}

impl From<ModeDescription> for WantedMode {
    fn from(mode: ModeDescription) -> Self {
        Self {
            width: mode.width,
            height: mode.height,
            refresh_millihertz: Some(mode.refresh_millihertz),
        }
    }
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
    /// What the profile finds it by, for a person.
    ///
    /// It is the make and model of a display, a connector, or a display on a
    /// connector. For an output the profile turns off, it is what its entry
    /// would match.
    pub label: String,
    /// The name of its table in what one output is given: in a look, wallpapers
    /// and interface variants.
    ///
    /// It is its display's make and model, or a connector its entry names.
    pub table: String,
    /// The connected output it is, by connector; none if none connected
    /// matches it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connector: Option<String>,
    /// Whether the profile turns it on.
    pub is_enabled: bool,
    /// Its mode, if the profile says one; the output's preferred one without.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<WantedMode>,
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
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum ProfileLayout {
    /// The outputs as they are now; a profile saved so counts as applied.
    AsTheOutputsAre,
    /// These outputs, as the profile is to set them up.
    ///
    /// The outputs on are its entries from now on, each keeping what else its
    /// entry said.
    Given {
        /// The outputs.
        outputs: Vec<ProfileOutput>,
        /// The profile it starts as a copy of, whose entries those of `outputs`
        /// are; it must be new then. Its own without.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        copied_from: Option<String>,
    },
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
    /// The computers it is for; without them, any.
    ///
    /// It is not applied on others, by itself or by name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub computers: Option<Computers>,
    /// Whether `cycle-profile` stops at it.
    pub is_cycled: bool,
    /// The outputs whose being connected applies it by itself.
    ///
    /// Each is named as its match is: the display's make, model and serial, a
    /// connector, or the display on a connector (`Acme TV on DP-1`). A connected
    /// one may be named by its connector however it is matched.
    ///
    /// None for a profile that is only applied when asked. Of the profiles
    /// for this computer whose outputs are all connected, the one listing most
    /// applies, and of those listing as many, one naming this computer.
    pub when_connected: Vec<String>,
    /// The connectors it turns on whatever display is on them.
    ///
    /// Each is one that an entry of its `outputs` names alone. It finds the
    /// others by what their display is. One not connected that is taken out
    /// stays, as there is no display to find it by.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub by_connector: BTreeSet<String>,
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
    /// Which interface variant shows where while it is in use, in place of all
    /// the settings say of it; without it, as the settings say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interface: Option<Box<Interface>>,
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
        fields: Box<ProfileFields>,
        /// Its layout.
        layout: ProfileLayout,
    },
    /// Gives the profile `name` the outputs as they are now, keeping what else
    /// it says; without one of that name, makes it.
    SaveLayout {
        /// The profile's name.
        name: String,
    },
    /// Makes `profile` a profile, in place of the one of its name if there is
    /// one.
    Put {
        /// The profile, with the keys `outputs.toml` gives one.
        profile: serde_json::Map<String, serde_json::Value>,
    },
    /// Changes keys of the profile `name`, all of them or none.
    Change {
        /// The profile's name.
        name: String,
        /// What to change, in order. A key is one of the profile's own, such as
        /// `audio`; its name is changed with [`ProfileEdit::Rename`].
        edits: Vec<ConfigEdit>,
    },
    /// Has the profile `name` find the connected output `connector`, one it
    /// turns on, by what `key` says.
    FindBy {
        /// The profile's name.
        name: String,
        /// The output.
        connector: String,
        /// Its display or its connector.
        key: OutputKey,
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
