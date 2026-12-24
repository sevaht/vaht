//! Lengths the settings say in more than one unit.
//!
//! Pixels, for what other styles and desktops give, and percents of the output
//! or of the taskbar's own size, which suit a small screen and a large one
//! alike.

use std::num::NonZeroU32;

use serde::de::{self, Deserializer};

/// How much of an edge or width, as a whole percentage from 1 to 100.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct WidthPercent(u32);

impl WidthPercent {
    /// The whole edge.
    pub(crate) const WHOLE: Self = Self(100);

    /// Returns the percentage.
    pub(crate) const fn get(self) -> u32 {
        self.0
    }

    /// Returns the percentage, or `None` outside 1 to 100.
    pub(crate) const fn new(percent: u32) -> Option<Self> {
        if percent >= 1 && percent <= Self::WHOLE.0 {
            Some(Self(percent))
        } else {
            None
        }
    }

    /// Returns this percent of `length`, at least 1.
    pub(crate) fn of(self, length: i32) -> i32 {
        let part = i64::from(length) * i64::from(self.0) / i64::from(Self::WHOLE.0);
        i32::try_from(part).unwrap_or(length).max(1)
    }
}

impl serde::Serialize for WidthPercent {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u32(self.0)
    }
}

impl schemars::JsonSchema for WidthPercent {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "WidthPercent".into()
    }

    fn json_schema(_generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        crate::config::schema::bounded_integer(1, i64::from(Self::WHOLE.0))
    }
}

impl<'de> serde::Deserialize<'de> for WidthPercent {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let percent = u32::deserialize(deserializer)?;
        Self::new(percent).ok_or_else(|| {
            de::Error::custom(format!("{percent} is no width: it is 1 to 100 percent"))
        })
    }
}

/// How long something is.
///
/// A number of pixels (`300`), a percent of the width of the output the taskbar
/// is on (`{ percent = 20 }`), or a number of taskbar heights
/// (`{ heights = 8 }`, as tall as the style's taskbar row, so it grows with the
/// style).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Length {
    /// This many pixels.
    Pixels(NonZeroU32),
    /// This percent of the output's width.
    Percent(WidthPercent),
    /// This many times the height of a taskbar row.
    Heights(NonZeroU32),
}

impl Length {
    /// What the schema suggests for a number of pixels.
    pub(crate) const SUGGESTED_PIXELS: u32 = 300;

    /// What the schema suggests for a percent of the output's width.
    pub(crate) const SUGGESTED_PERCENT: u32 = 20;

    /// What the schema suggests for a number of taskbar heights.
    pub(crate) const SUGGESTED_HEIGHTS: u32 = 8;

    /// Returns `pixels` pixels; none for 0.
    pub(crate) fn pixels(pixels: u32) -> Option<Self> {
        NonZeroU32::new(pixels).map(Self::Pixels)
    }

    /// Returns how many pixels it is, on an output `output_width` wide with
    /// a taskbar whose rows are `row_height` tall.
    pub(crate) fn in_pixels(self, output_width: i32, row_height: u32) -> u32 {
        match self {
            Self::Pixels(pixels) => pixels.get(),
            Self::Percent(percent) => u32::try_from(percent.of(output_width)).unwrap_or(0),
            Self::Heights(heights) => heights.get().saturating_mul(row_height),
        }
    }

    /// Returns the schema of a length whose three ways are titled `pixels`,
    /// `percent` and `heights`.
    ///
    /// Each has its description and the value to start from.
    pub(crate) fn schema_titled(titles: [&str; 3], description: &str) -> schemars::Schema {
        let [pixels, percent, heights] = titles;
        schemars::json_schema!({
            "oneOf": [
                {
                    "type": "integer", "minimum": 1,
                    "title": pixels, "description": description,
                    "x-unit": "pixels",
                    "default": Self::SUGGESTED_PIXELS,
                },
                {
                    "type": "object", "title": percent, "description": description,
                    "properties": {
                        "percent": {
                            "type": "integer", "title": "Percent",
                            "minimum": 1, "maximum": WidthPercent::WHOLE.get(),
                            "x-unit": "%",
                        },
                    },
                    "required": ["percent"],
                    "additionalProperties": false,
                    "default": { "percent": Self::SUGGESTED_PERCENT },
                },
                {
                    "type": "object", "title": heights, "description": description,
                    "properties": {
                        "heights": {
                            "type": "integer", "title": "Heights", "minimum": 1,
                            "x-unit": "taskbar heights",
                        },
                    },
                    "required": ["heights"],
                    "additionalProperties": false,
                    "default": { "heights": Self::SUGGESTED_HEIGHTS },
                },
            ],
        })
    }
}

impl serde::Serialize for Length {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap as _;
        match self {
            Self::Pixels(pixels) => serializer.serialize_u32(pixels.get()),
            Self::Percent(percent) => {
                let mut percent_table = serializer.serialize_map(Some(1))?;
                percent_table.serialize_entry("percent", percent)?;
                percent_table.end()
            }
            Self::Heights(heights) => {
                let mut count = serializer.serialize_map(Some(1))?;
                count.serialize_entry("heights", heights)?;
                count.end()
            }
        }
    }
}

impl schemars::JsonSchema for Length {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Length".into()
    }

    fn json_schema(_generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        Self::schema_titled(
            ["Pixels", "Percent of the output's width", "Taskbar heights"],
            "How long, in pixels, as a percent of the width of the output the taskbar is on, or as \
             a number of taskbar rows' heights.",
        )
    }
}

impl<'de> serde::Deserialize<'de> for Length {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        /// What a length may say.
        #[derive(serde::Deserialize)]
        #[serde(untagged)]
        enum Given {
            /// A number of pixels.
            Pixels(u32),
            /// A percent of the output's width.
            Percent(PercentTable),
            /// A number of taskbar heights.
            Count(Count),
        }
        /// `{ percent = <1 to 100> }`.
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct PercentTable {
            /// The percent, as a whole number.
            percent: u32,
        }
        /// `{ heights = <1 or more> }`.
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Count {
            /// How many taskbar heights.
            heights: u32,
        }
        let message = "a length is a number of pixels, { percent = <1 to 100> } \
                       or { heights = <1 or more> }";
        match Given::deserialize(deserializer) {
            Ok(Given::Pixels(pixels)) => {
                Self::pixels(pixels).ok_or_else(|| de::Error::custom(message))
            }
            Ok(Given::Percent(PercentTable { percent })) => WidthPercent::new(percent)
                .map(Self::Percent)
                .ok_or_else(|| de::Error::custom(message)),
            Ok(Given::Count(Count { heights })) => NonZeroU32::new(heights)
                .map(Self::Heights)
                .ok_or_else(|| de::Error::custom(message)),
            Err(_) => Err(de::Error::custom(message)),
        }
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    /// Reads a length from `text`, a value.
    fn length(text: &str) -> Result<Length, String> {
        #[derive(serde::Deserialize)]
        struct Holder {
            /// The length.
            length: Length,
        }
        toml::from_str::<Holder>(&format!("length = {text}\n"))
            .map(|holder| holder.length)
            .map_err(|error| error.message().to_owned())
    }

    #[rstest]
    #[case::pixels("300", 300)]
    #[case::a_percent("{ percent = 25 }", 480)]
    #[case::the_whole_width("{ percent = 100 }", 1920)]
    #[case::heights("{ heights = 8 }", 8 * 24)]
    fn a_length_is_pixels_a_percent_of_the_output_or_taskbar_heights(
        #[case] text: &str,
        #[case] pixels: u32,
    ) {
        assert_eq!(
            length(text)
                .expect("the test's input is well-formed")
                .in_pixels(1920, 24),
            pixels
        );
    }

    #[test]
    fn a_percent_follows_the_output_and_heights_follow_the_taskbar() {
        let percent = length("{ percent = 10 }").expect("the test's input is well-formed");
        assert_eq!(percent.in_pixels(1920, 24), 192);
        assert_eq!(percent.in_pixels(1280, 24), 128);
        let heights = length("{ heights = 10 }").expect("the test's input is well-formed");
        assert_eq!(heights.in_pixels(1920, 24), 240);
        assert_eq!(heights.in_pixels(1920, 48), 480);
    }

    #[rstest]
    #[case::no_pixels("0")]
    #[case::no_percent("{ percent = 0 }")]
    #[case::too_much("{ percent = 101 }")]
    #[case::no_heights("{ heights = 0 }")]
    #[case::a_word("\"wide\"")]
    #[case::another_key("{ max = 5 }")]
    fn what_is_no_length_is_refused(#[case] text: &str) {
        let error = length(text).expect_err(text);
        assert!(error.contains("a length is a number of pixels"), "{error}");
    }

    #[test]
    fn a_length_is_written_as_it_is_read() {
        for text in ["300", "{ percent = 20 }", "{ heights = 8 }"] {
            let value = length(text).expect("the test's input is well-formed");
            let written = serde_json::to_value(value).expect("plain data always converts to JSON");
            assert_eq!(
                written,
                serde_json::to_value(
                    toml::from_str::<toml::Value>(&format!("v = {text}"))
                        .expect("the test's TOML is well-formed")["v"]
                        .clone()
                )
                .expect("plain data always converts to JSON"),
                "{text}"
            );
        }
    }
}
