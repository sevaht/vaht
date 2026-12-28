//! Moving the pointer and pressing its buttons, as a script does.

use std::fmt;
use std::str::FromStr;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::targets::Target;

/// A button of the pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum PointerButton {
    /// The one that clicks and drags.
    #[default]
    Left,
    /// The wheel, pressed.
    Middle,
    /// The one that opens menus.
    Right,
    /// The back button on a mouse's side.
    Back,
    /// The forward button on a mouse's side.
    Forward,
}

/// Where the pointer is to go.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PointerPlace {
    /// How far right of the left edge of what it is within.
    pub x: Distance,
    /// How far down from its top edge.
    pub y: Distance,
    /// What it is within: every output together when absent.
    #[serde(default)]
    pub within: PointerFrame,
}

/// What a [`PointerPlace`] is measured in.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum PointerFrame {
    /// The layout of the outputs, as [`crate::Request::Pointer`] tells where
    /// the pointer is.
    #[default]
    Layout,
    /// The output on this connector.
    Output(String),
    /// A window with its frame, the topmost of those meant.
    Window(Target),
    /// Where the pointer is now, from which it is moved so far.
    Pointer,
}

/// How far into something a place is: logical pixels (`120`), or a share of its
/// width or height (`"50%"`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "WrittenDistance", into = "WrittenDistance")]
pub enum Distance {
    /// So many logical pixels.
    Pixels(i32),
    /// So many hundredths of the width or height.
    Percent(f64),
}

/// A [`Distance`] as JSON has it.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
enum WrittenDistance {
    /// A number of pixels.
    Pixels(i32),
    /// A number of pixels, or of hundredths with `%` after it.
    Text(String),
}

/// A text that is no [`Distance`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("\"{0}\" is not a distance: write pixels, such as 120, or a share, such as 50%")]
pub struct DistanceError(String);

impl Distance {
    /// Returns how many logical pixels it is into something `whole` pixels
    /// wide or high.
    #[must_use]
    pub fn within(self, whole: i32) -> f64 {
        match self {
            Self::Pixels(pixels) => f64::from(pixels),
            Self::Percent(percent) => f64::from(whole) * percent / 100.0,
        }
    }
}

impl fmt::Display for Distance {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Pixels(pixels) => write!(formatter, "{pixels}"),
            Self::Percent(percent) => write!(formatter, "{percent}%"),
        }
    }
}

impl FromStr for Distance {
    type Err = DistanceError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let read = match text.strip_suffix('%') {
            Some(percent) => percent
                .parse()
                .ok()
                .filter(|percent: &f64| percent.is_finite())
                .map(Self::Percent),
            None => text.parse().ok().map(Self::Pixels),
        };
        read.ok_or_else(|| DistanceError(text.to_owned()))
    }
}

impl TryFrom<WrittenDistance> for Distance {
    type Error = DistanceError;

    fn try_from(written: WrittenDistance) -> Result<Self, Self::Error> {
        match written {
            WrittenDistance::Pixels(pixels) => Ok(Self::Pixels(pixels)),
            WrittenDistance::Text(text) => text.parse(),
        }
    }
}

impl From<Distance> for WrittenDistance {
    fn from(distance: Distance) -> Self {
        match distance {
            Distance::Pixels(pixels) => Self::Pixels(pixels),
            Distance::Percent(_) => Self::Text(distance.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::pixels("120", Distance::Pixels(120), 120.0)]
    #[case::left_of_the_edge("-8", Distance::Pixels(-8), -8.0)]
    #[case::middle("50%", Distance::Percent(50.0), 400.0)]
    #[case::part_of_a_percent("12.5%", Distance::Percent(12.5), 100.0)]
    fn a_distance_is_pixels_or_a_share(
        #[case] written: &str,
        #[case] expected: Distance,
        #[case] into_800: f64,
    ) {
        let read: Distance = written.parse().expect(written);
        assert_eq!(read, expected);
        assert!((read.within(800) - into_800).abs() < f64::EPSILON);
        assert_eq!(read.to_string(), written);
    }

    #[rstest]
    #[case::nothing("")]
    #[case::word("middle")]
    #[case::share_of_nothing("%")]
    #[case::endless("inf%")]
    #[case::part_of_a_pixel("1.5")]
    fn what_is_no_distance_is_refused(#[case] written: &str) {
        assert_eq!(
            written.parse::<Distance>(),
            Err(DistanceError(written.to_owned()))
        );
    }

    #[test]
    fn a_place_reads_as_it_is_written() {
        let written = r#"{"x":"50%","y":12,"within":{"window":{"id":7}}}"#;
        let place: PointerPlace = serde_json::from_str(written).expect(written);
        assert_eq!(
            place,
            PointerPlace {
                x: Distance::Percent(50.0),
                y: Distance::Pixels(12),
                within: PointerFrame::Window(Target::Id(7)),
            }
        );
        assert_eq!(serde_json::to_string(&place).expect("plain data"), written);
    }
}
