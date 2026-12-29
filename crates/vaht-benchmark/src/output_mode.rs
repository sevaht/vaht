//! The output and mode the compositors are measured on, on the hardware.
//!
//! Each chooses outputs and modes by itself, differently, so each is told once
//! it runs: one output, in one mode, unscaled.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::compositor::Compositor;
use crate::size::Size;

/// A size and a refresh rate, such as `1920x1080@60`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(crate) struct Mode {
    /// The width in pixels.
    pub(crate) width: u32,
    /// The height in pixels.
    pub(crate) height: u32,
    /// The refresh rate.
    pub(crate) refresh_hertz: f64,
}

/// An output, by its connector, and the mode to show on it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct OutputMode {
    /// The connector, such as `eDP-1`.
    pub(crate) output: String,
    /// The mode.
    pub(crate) mode: Mode,
}

impl Eq for OutputMode {}

impl Mode {
    /// How far a refresh rate may be from the one asked for: outputs have
    /// 59.94 Hz where a person writes 60.
    const REFRESH_TOLERANCE_HERTZ: f64 = 0.6;

    /// Returns how large it is.
    pub(crate) const fn size(&self) -> Size {
        Size {
            width: self.width,
            height: self.height,
        }
    }

    /// Returns whether `other` is this mode, give or take what a person rounds.
    pub(crate) fn is_about(&self, other: &Self) -> bool {
        self.width == other.width
            && self.height == other.height
            && (self.refresh_hertz - other.refresh_hertz).abs() < Self::REFRESH_TOLERANCE_HERTZ
    }
}

impl fmt::Display for Mode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{}x{}@{}",
            self.width, self.height, self.refresh_hertz
        )
    }
}

impl FromStr for Mode {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        text.split_once('@')
            .and_then(|(size, refresh)| {
                let (width, height) = size.split_once('x')?;
                Some(Self {
                    width: width.parse().ok()?,
                    height: height.parse().ok()?,
                    refresh_hertz: refresh.parse().ok()?,
                })
            })
            .filter(|mode| mode.width > 0 && mode.height > 0 && mode.refresh_hertz > 0.0)
            .ok_or_else(|| anyhow::anyhow!("\"{text}\" is not a mode such as 1920x1080@60"))
    }
}

impl fmt::Display for OutputMode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} at {}", self.output, self.mode)
    }
}

impl OutputMode {
    /// Returns the command that has `compositor` show this alone, and turn off
    /// the `others`.
    ///
    /// `offered` is the mode as the output has it, whose rate is exact.
    pub(crate) fn command(
        &self,
        compositor: Compositor,
        offered: &Mode,
        others: &[String],
    ) -> Vec<String> {
        let output = &self.output;
        match compositor {
            Compositor::KWin => {
                let mut words = vec![
                    "kscreen-doctor".to_owned(),
                    format!("output.{output}.enable"),
                    format!(
                        "output.{output}.mode.{}x{}@{:.0}",
                        offered.width, offered.height, offered.refresh_hertz
                    ),
                    format!("output.{output}.scale.1"),
                    format!("output.{output}.position.0,0"),
                ];
                words.extend(others.iter().map(|other| format!("output.{other}.disable")));
                words
            }
            Compositor::Vaht
            | Compositor::Labwc
            | Compositor::Sway
            | Compositor::Hyprland
            | Compositor::Niri => {
                let mode = format!(
                    "{}x{}@{:.6}Hz",
                    offered.width, offered.height, offered.refresh_hertz
                );
                let mut words: Vec<String> = [
                    "wlr-randr",
                    "--output",
                    output,
                    "--on",
                    "--mode",
                    &mode,
                    "--scale",
                    "1",
                    "--pos",
                    "0,0",
                ]
                .map(str::to_owned)
                .into();
                for other in others {
                    words.extend(["--output", other, "--off"].map(str::to_owned));
                }
                words
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    /// Returns the mode `text` says.
    fn mode(text: &str) -> Mode {
        text.parse().expect(text)
    }

    #[rstest]
    #[case::whole("1920x1080@60", "1920x1080@59.94", true)]
    #[case::exact("2560x1600@165", "2560x1600@165.018997", true)]
    #[case::other_rate("2560x1600@165", "2560x1600@60.008", false)]
    #[case::other_size("2560x1600@60", "1920x1080@60", false)]
    fn a_rounded_rate_is_the_mode_meant(
        #[case] asked: &str,
        #[case] offered: &str,
        #[case] is_it: bool,
    ) {
        assert_eq!(mode(asked).is_about(&mode(offered)), is_it);
    }

    #[rstest]
    #[case::no_rate("1920x1080")]
    #[case::no_size("@60")]
    #[case::nothing("0x0@60")]
    fn what_is_no_mode_is_refused(#[case] text: &str) {
        assert!(text.parse::<Mode>().is_err());
    }

    #[test]
    fn the_other_outputs_are_turned_off() {
        let wanted = OutputMode {
            output: "eDP-1".to_owned(),
            mode: mode("2560x1600@165"),
        };
        let offered = mode("2560x1600@165.018997");
        let others = ["DP-2".to_owned()];
        assert_eq!(
            wanted
                .command(Compositor::Sway, &offered, &others)
                .join(" "),
            "wlr-randr --output eDP-1 --on --mode 2560x1600@165.018997Hz --scale 1 --pos 0,0 \
             --output DP-2 --off"
        );
        assert_eq!(
            wanted
                .command(Compositor::KWin, &offered, &others)
                .join(" "),
            "kscreen-doctor output.eDP-1.enable output.eDP-1.mode.2560x1600@165 \
             output.eDP-1.scale.1 output.eDP-1.position.0,0 output.DP-2.disable"
        );
    }
}
