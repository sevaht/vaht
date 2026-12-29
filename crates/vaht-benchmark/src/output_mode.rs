//! The output and mode the compositors are measured on, on the hardware.
//!
//! Each chooses outputs and modes by itself, differently, so each is told once
//! it runs: one output, in one mode, unscaled.

use std::fmt;
use std::str::FromStr;

use anyhow::Context as _;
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

/// An output as `wlr-randr --json` tells of it.
#[derive(Debug, Deserialize)]
struct ListedOutput {
    /// The connector, such as `eDP-1`.
    name: String,
    /// The modes it can show.
    modes: Vec<ListedMode>,
}

/// A mode as `wlr-randr --json` tells of it.
#[derive(Debug, Deserialize)]
struct ListedMode {
    /// The width in pixels.
    width: u32,
    /// The height in pixels.
    height: u32,
    /// The refresh rate in hertz, exactly.
    refresh: f64,
}

impl From<ListedMode> for Mode {
    fn from(listed: ListedMode) -> Self {
        Self {
            width: listed.width,
            height: listed.height,
            refresh_hertz: listed.refresh,
        }
    }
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
    /// The command whose answer [`Self::exact_mode`] reads.
    pub(crate) const LIST_COMMAND: [&'static str; 2] = ["wlr-randr", "--json"];

    /// Returns the mode meant as the output has it, `listed` by
    /// [`Self::LIST_COMMAND`]: `wlr-randr` takes no rounded rate.
    ///
    /// # Errors
    ///
    /// Returns an error if the list cannot be read, or has no such mode.
    pub(crate) fn exact_mode(&self, listed: &str) -> anyhow::Result<Mode> {
        let outputs: Vec<ListedOutput> =
            serde_json::from_str(listed).context("could not read what wlr-randr lists")?;
        let distance = |mode: &Mode| (mode.refresh_hertz - self.mode.refresh_hertz).abs();
        outputs
            .into_iter()
            .filter(|output| output.name == self.output)
            .flat_map(|output| output.modes)
            .map(Mode::from)
            .filter(|mode| self.mode.is_about(mode))
            .min_by(|one, other| distance(one).total_cmp(&distance(other)))
            .with_context(|| format!("it offers no {self}"))
    }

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

    #[rstest]
    #[case::rounded("eDP-1", "2560x1600@165", Some("2560x1600@165.018997"))]
    #[case::the_nearest("eDP-1", "2560x1600@60", Some("2560x1600@60.008"))]
    #[case::other_output("DP-2", "2560x1600@165", None)]
    #[case::no_such_rate("eDP-1", "2560x1600@120", None)]
    fn the_exact_mode_is_the_one_the_output_lists(
        #[case] output: &str,
        #[case] asked: &str,
        #[case] exact: Option<&str>,
    ) {
        const LISTED: &str = r#"[
            {"name": "DP-2", "modes": [{"width": 1920, "height": 1080, "refresh": 60.0}]},
            {"name": "eDP-1", "enabled": true, "modes": [
                {"width": 2560, "height": 1600, "refresh": 59.94, "current": false},
                {"width": 2560, "height": 1600, "refresh": 60.008, "current": true},
                {"width": 2560, "height": 1600, "refresh": 165.018997, "current": false}
            ]}
        ]"#;
        let wanted = OutputMode {
            output: output.to_owned(),
            mode: mode(asked),
        };
        assert_eq!(wanted.exact_mode(LISTED).ok(), exact.map(mode));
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
