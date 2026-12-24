//! A laptop screen's backlight and the changes to its brightness
//! (`brightness up`, `down` and `set`).
//!
//! The kernel lists backlights in `/sys/class/backlight`, each with a
//! level from 0 to a maximum its driver picks. Eyes see light on a curve,
//! so vaht's percentages are of what is perceived: each step of 5% looks
//! like the same step, where on the raw level the steps near full are
//! invisible and those near dark jump ([`Backlight::percent`]). A backlight
//! never goes to level 0, which is often as dark as off.

use std::fmt;
use std::path::Path;

/// Where the kernel lists backlights.
pub(crate) const BACKLIGHT_DIRECTORY: &str = "/sys/class/backlight";

/// What a backlight's driver says it is, which says how good it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum BacklightKind {
    /// The firmware's (ACPI video or vendor), made for the keys.
    Firmware,
    /// A platform driver's.
    Platform,
    /// The hardware's registers as they are.
    Raw,
}

impl BacklightKind {
    /// Returns the kind the kernel's `type` file text `text` names.
    fn from_text(text: &str) -> Option<Self> {
        match text.trim() {
            "firmware" => Some(Self::Firmware),
            "platform" => Some(Self::Platform),
            "raw" => Some(Self::Raw),
            _ => None,
        }
    }
}

/// One backlight and how bright it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Backlight {
    /// Its name in `/sys/class/backlight`.
    name: String,
    /// What its driver says it is.
    kind: BacklightKind,
    /// Its level now.
    level: u32,
    /// Its highest level; more than 0.
    maximum: u32,
}

impl Backlight {
    /// The exponent of the curve the eye sees light on: sRGB's, about.
    const PERCEPTION_EXPONENT: f64 = 2.2;

    /// Returns the best backlight listed under `directory`: the best kind,
    /// then the first by name.
    pub(crate) fn find_in(directory: &Path) -> Option<Self> {
        let mut found: Vec<Self> = std::fs::read_dir(directory)
            .ok()?
            .filter_map(Result::ok)
            .filter_map(|entry| Self::read(&entry.path()))
            .collect();
        found.sort_by(|left, right| left.kind.cmp(&right.kind).then(left.name.cmp(&right.name)));
        found.into_iter().next()
    }

    /// Reads the backlight in `directory`, if it is one with a level.
    fn read(directory: &Path) -> Option<Self> {
        let number = |file: &str| -> Option<u32> {
            std::fs::read_to_string(directory.join(file))
                .ok()?
                .trim()
                .parse()
                .ok()
        };
        let kind =
            BacklightKind::from_text(&std::fs::read_to_string(directory.join("type")).ok()?)?;
        let maximum = number("max_brightness").filter(|maximum| *maximum > 0)?;
        Some(Self {
            name: directory.file_name()?.to_str()?.to_owned(),
            kind,
            level: number("brightness")?.min(maximum),
            maximum,
        })
    }

    /// Returns its name, which logind knows it by.
    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    /// Returns how bright it looks, from 1 to 100.
    pub(crate) fn percent(&self) -> u8 {
        let seen =
            (f64::from(self.level) / f64::from(self.maximum)).powf(1.0 / Self::PERCEPTION_EXPONENT);
        // A fraction to 1, as a percentage: within a byte.
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a fraction from 0 to 1 times 100, rounded, fits a byte"
        )]
        let percent = (seen * 100.0).round() as u8;
        percent.clamp(1, 100)
    }

    /// Returns this backlight at `level`, which it is once the change is
    /// written.
    pub(crate) fn at_level(&self, level: u32) -> Self {
        Self {
            level: level.min(self.maximum),
            ..self.clone()
        }
    }

    /// Returns the level that looks `percent` bright, never 0.
    fn level_for(&self, percent: u8) -> u32 {
        let seen = f64::from(percent.min(100)) / 100.0;
        let fraction = seen.powf(Self::PERCEPTION_EXPONENT);
        // A level of at most the maximum, rounded: within a `u32`.
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a fraction to 1 of a `u32` maximum, rounded, fits a `u32`"
        )]
        let level = (fraction * f64::from(self.maximum)).round() as u32;
        level.clamp(1, self.maximum)
    }

    /// Returns the level `change` leads to. A step always moves at least
    /// one level, so the ends of a coarse backlight are reached.
    pub(crate) fn level_after(&self, change: BrightnessChange) -> u32 {
        let target = match change {
            BrightnessChange::Set(percent) => self.level_for(percent),
            BrightnessChange::Up(step) => self
                .level_for(self.percent().saturating_add(step))
                .max(self.level.saturating_add(1)),
            BrightnessChange::Down(step) => self
                .level_for(self.percent().saturating_sub(step))
                .min(self.level.saturating_sub(1)),
        };
        target.clamp(1, self.maximum)
    }
}

/// A change to a backlight's brightness.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BrightnessChange {
    /// Brighter by this many percent.
    Up(u8),
    /// Dimmer by this many percent.
    Down(u8),
    /// To this percent.
    Set(u8),
}

impl BrightnessChange {
    /// How much `up` and `down` change it without a step.
    const DEFAULT_STEP: u8 = 5;

    /// Parses `brightness`'s arguments: `up` or `down` with a step in
    /// percent (5 without), or `set` with a percent.
    pub(crate) fn parse(arguments: &str) -> Result<Self, String> {
        let percent = |text: &str| {
            text.parse::<u8>()
                .ok()
                .filter(|percent| *percent <= 100)
                .ok_or_else(|| format!("`brightness` takes percents to 100, not `{text}`"))
        };
        let values: Vec<&str> = arguments.split_whitespace().collect();
        match values.as_slice() {
            ["up"] => Ok(Self::Up(Self::DEFAULT_STEP)),
            ["up", step] => percent(step).map(Self::Up),
            ["down"] => Ok(Self::Down(Self::DEFAULT_STEP)),
            ["down", step] => percent(step).map(Self::Down),
            ["set", value] => percent(value).map(Self::Set),
            _ => Err("`brightness` takes `up`, `down` or `set`, then a percent: \
                      `brightness up 10`, `brightness set 50`"
                .to_owned()),
        }
    }
}

impl fmt::Display for BrightnessChange {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Up(step) => write!(formatter, "brightness up {step}"),
            Self::Down(step) => write!(formatter, "brightness down {step}"),
            Self::Set(percent) => write!(formatter, "brightness set {percent}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    fn backlight(level: u32, maximum: u32) -> Backlight {
        Backlight {
            name: "test".to_owned(),
            kind: BacklightKind::Raw,
            level,
            maximum,
        }
    }

    #[rstest]
    #[case("up", BrightnessChange::Up(5))]
    #[case("up 10", BrightnessChange::Up(10))]
    #[case("down", BrightnessChange::Down(5))]
    #[case("down 20", BrightnessChange::Down(20))]
    #[case("set 50", BrightnessChange::Set(50))]
    fn changes_are_parsed_and_written_back(#[case] text: &str, #[case] expected: BrightnessChange) {
        let parsed = BrightnessChange::parse(text).expect("the test's input is well-formed");
        assert_eq!(parsed, expected);
        assert_eq!(
            BrightnessChange::parse(
                parsed
                    .to_string()
                    .strip_prefix("brightness ")
                    .expect("written with its name")
            ),
            Ok(expected)
        );
    }

    #[rstest]
    #[case("")]
    #[case("set")]
    #[case("set 101")]
    #[case("up ten")]
    #[case("louder")]
    fn bad_changes_are_refused(#[case] text: &str) {
        assert!(BrightnessChange::parse(text).is_err());
    }

    #[test]
    fn percents_follow_what_is_seen_not_the_raw_level() {
        // Half the light looks about three quarters as bright.
        assert_eq!(backlight(50, 100).percent(), 73);
        assert_eq!(backlight(100, 100).percent(), 100);
        assert_eq!(backlight(0, 100).percent(), 1);
    }

    #[test]
    fn setting_a_percent_picks_the_level_that_looks_it() {
        assert_eq!(
            backlight(100, 100).level_after(BrightnessChange::Set(73)),
            50
        );
        assert_eq!(
            backlight(100, 100).level_after(BrightnessChange::Set(100)),
            100
        );
    }

    #[test]
    fn a_backlight_never_goes_to_level_zero() {
        assert_eq!(backlight(100, 100).level_after(BrightnessChange::Set(0)), 1);
        assert_eq!(backlight(1, 100).level_after(BrightnessChange::Down(50)), 1);
    }

    #[test]
    fn a_step_moves_at_least_one_level_until_the_end() {
        // 5% of what is seen is under one level at the dark end of 100.
        let at_dark = backlight(1, 100);
        assert_eq!(at_dark.level_after(BrightnessChange::Up(1)), 2);
        let at_light = backlight(99, 100);
        assert_eq!(at_light.level_after(BrightnessChange::Down(1)), 98);
        assert_eq!(
            backlight(100, 100).level_after(BrightnessChange::Up(5)),
            100
        );
    }

    #[test]
    fn stepping_up_from_the_middle_is_brighter_and_down_is_dimmer() {
        let middle = backlight(50, 100);
        assert!(middle.level_after(BrightnessChange::Up(5)) > 50);
        assert!(middle.level_after(BrightnessChange::Down(5)) < 50);
    }

    #[test]
    fn the_best_backlight_of_those_listed_is_found() {
        let directory = std::env::temp_dir().join(format!("vaht-backlight-{}", std::process::id()));
        for (name, kind, level) in [
            ("a_raw", "raw", "10"),
            ("b_firmware", "firmware", "20"),
            ("c_platform", "platform", "30"),
        ] {
            let backlight = directory.join(name);
            std::fs::create_dir_all(&backlight).expect("a directory in the temporary one");
            for (file, text) in [
                ("type", kind),
                ("brightness", level),
                ("max_brightness", "100"),
            ] {
                std::fs::write(backlight.join(file), text).expect("a file in it");
            }
        }
        let found = Backlight::find_in(&directory).expect("three are listed");
        std::fs::remove_dir_all(&directory).expect("the directory just made");
        assert_eq!((found.name(), found.level), ("b_firmware", 20));
    }

    #[test]
    fn a_machine_without_backlights_has_none() {
        let missing = std::env::temp_dir().join("vaht-backlight-test-missing-directory");
        assert_eq!(Backlight::find_in(&missing), None);
    }
}
