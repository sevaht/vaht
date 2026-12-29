//! The compositors that are compared, and how each is run.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use vaht_compositor::NESTED_SWAP_VARIABLES;

use crate::placement::WindowPlace;
use crate::size::Size;
use crate::stage::Stage;

/// A compositor that is compared.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    clap::ValueEnum,
    strum::VariantArray,
    strum::Display,
)]
#[serde(rename_all = "lowercase")]
#[value(rename_all = "lowercase")]
pub(crate) enum Compositor {
    /// This repository's.
    #[strum(to_string = "vaht")]
    Vaht,
    /// labwc: stacking, on wlroots.
    #[strum(to_string = "labwc")]
    Labwc,
    /// Sway: tiling, on wlroots.
    #[strum(to_string = "Sway")]
    Sway,
    /// Hyprland: tiling, on its own library.
    #[strum(to_string = "Hyprland")]
    Hyprland,
    /// niri: scrolling, on Smithay as vaht is.
    #[strum(to_string = "niri")]
    Niri,
    /// `KWin`: Plasma's, stacking.
    #[strum(to_string = "KWin")]
    KWin,
}

/// A file of a compositor's configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ConfigurationFile {
    /// Where it goes in the configuration directory.
    place: &'static str,
    /// What it says.
    contents: String,
}

/// A program and what it is given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Invocation {
    /// The program, by name or path.
    pub(crate) program: PathBuf,
    /// Its arguments.
    pub(crate) arguments: Vec<OsString>,
    /// What its environment has for it alone.
    pub(crate) variables: &'static [(&'static str, &'static str)],
}

impl Compositor {
    /// Returns the name of its program.
    pub(crate) const fn program(self) -> &'static str {
        match self {
            Self::Vaht => "vaht",
            Self::Labwc => "labwc",
            Self::Sway => "sway",
            Self::Hyprland => "Hyprland",
            Self::Niri => "niri",
            Self::KWin => "kwin_wayland",
        }
    }

    /// Returns the Arch packages it needs to be measured: its own, and what
    /// changes its output's mode.
    pub(crate) const fn packages(self) -> &'static [&'static str] {
        match self {
            Self::Vaht => &["vaht"],
            Self::Labwc => &["labwc"],
            Self::Sway => &["sway"],
            Self::Hyprland => &["hyprland"],
            Self::Niri => &["niri"],
            // libkscreen has kscreen-doctor.
            Self::KWin => &["kwin", "libkscreen"],
        }
    }

    /// Returns the files of its configuration for the benchmark, the main one
    /// first: where each goes in the configuration directory
    /// (`$XDG_CONFIG_HOME`), and what it says.
    fn configuration(self) -> Vec<ConfigurationFile> {
        let rules: String = WindowPlace::all().map(|place| place.rule(self)).collect();
        let file = |place, contents: String| ConfigurationFile { place, contents };
        match self {
            Self::Vaht => vec![
                file(
                    "vaht/settings.toml",
                    include_str!("../configurations/vaht.toml").to_owned(),
                ),
                file("vaht/rules.toml", rules),
            ],
            Self::Labwc => {
                let main = include_str!("../configurations/labwc.xml");
                let end = "</labwc_config>";
                let rules = format!("  <windowRules>\n{rules}  </windowRules>\n{end}");
                vec![file("labwc/rc.xml", main.replace(end, &rules))]
            }
            Self::Sway => vec![file(
                "sway/config",
                include_str!("../configurations/sway.conf").to_owned() + &rules,
            )],
            Self::Hyprland => vec![file(
                "hypr/hyprland.lua",
                include_str!("../configurations/hyprland.lua").to_owned() + &rules,
            )],
            Self::Niri => vec![file(
                "niri/config.kdl",
                include_str!("../configurations/niri.kdl").to_owned() + &rules,
            )],
            Self::KWin => vec![
                file(
                    "kwinrc",
                    include_str!("../configurations/kwinrc").to_owned(),
                ),
                file("kwinrulesrc", rules),
            ],
        }
    }

    /// Writes its configuration into `directory`, and returns the main file.
    ///
    /// # Errors
    ///
    /// Returns an error if it cannot be written.
    pub(crate) fn write_configuration(self, directory: &Path) -> std::io::Result<PathBuf> {
        let files = self.configuration();
        for ConfigurationFile { place, contents } in &files {
            let file = directory.join(place);
            if let Some(parent) = file.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(file, contents)?;
        }
        let main = files.first().map(|file| directory.join(file.place));
        Ok(main.unwrap_or_else(|| directory.to_owned()))
    }

    /// Returns how `program` is run on `stage`, configured by the file
    /// `configuration`.
    pub(crate) fn invocation(
        self,
        program: PathBuf,
        stage: &Stage,
        configuration: &Path,
    ) -> Invocation {
        let file = configuration.as_os_str().to_owned();
        let Size { width, height } = Stage::WINDOW_SIZE;
        let words = |words: &[&str]| words.iter().map(OsString::from).collect::<Vec<_>>();
        let arguments = match self {
            Self::Vaht => {
                let mut arguments = words(&["--no-xwayland"]);
                if let Stage::Desktop { .. } = stage {
                    arguments.extend(["--outputs".into(), format!("{width}x{height}").into()]);
                }
                arguments
            }
            // --unsupported-gpu: Sway refuses NVIDIA's driver without it.
            Self::Sway => vec!["--unsupported-gpu".into(), "--config".into(), file],
            Self::Labwc | Self::Hyprland | Self::Niri => vec!["--config".into(), file],
            Self::KWin => {
                let mut arguments = words(&[
                    "--no-lockscreen",
                    "--no-global-shortcuts",
                    "--no-kactivities",
                ]);
                match stage {
                    Stage::Desktop { display } => arguments.extend([
                        "--wayland-display".into(),
                        display.as_os_str().to_owned(),
                        "--width".into(),
                        width.to_string().into(),
                        "--height".into(),
                        height.to_string().into(),
                    ]),
                    Stage::Hardware(_) => arguments.push("--drm".into()),
                }
                arguments
            }
        };
        let variables: &[_] = match (self, stage) {
            // As `vaht nested` starts it. niri shows as many frames as it can
            // with these.
            (Self::Vaht, Stage::Desktop { .. }) => &NESTED_SWAP_VARIABLES,
            (
                Self::Vaht | Self::Labwc | Self::Sway | Self::Hyprland | Self::Niri | Self::KWin,
                Stage::Desktop { .. } | Stage::Hardware(_),
            ) => &[],
        };
        Invocation {
            program,
            arguments,
            variables,
        }
    }

    /// Returns what checks the file `configuration` without running it, for
    /// those that can.
    pub(crate) fn configuration_check(self, configuration: &Path) -> Option<Vec<OsString>> {
        let file = configuration.as_os_str().to_owned();
        match self {
            Self::Vaht => {
                let directory = configuration.parent()?.as_os_str().to_owned();
                Some(vec![
                    "config".into(),
                    "check".into(),
                    "--config-directory".into(),
                    directory,
                ])
            }
            Self::Sway => Some(vec![
                "--unsupported-gpu".into(),
                "--validate".into(),
                "--config".into(),
                file,
            ]),
            Self::Hyprland => Some(vec!["--verify-config".into(), "--config".into(), file]),
            Self::Niri => Some(vec!["validate".into(), "--config".into(), file]),
            Self::Labwc | Self::KWin => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use strum::VariantArray as _;

    use super::*;

    #[test]
    fn each_is_given_the_configuration_that_was_written() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        for compositor in Compositor::VARIANTS {
            let file = compositor
                .write_configuration(directory.path())
                .expect("a writable directory");
            assert!(file.is_file(), "{compositor}");
        }
    }

    #[test]
    fn only_a_nested_vaht_is_told_not_to_wait_for_the_desktop() {
        let stage = Stage::Desktop {
            display: "/run/user/1000/wayland-1".into(),
        };
        for compositor in Compositor::VARIANTS {
            let invocation = compositor.invocation("any".into(), &stage, Path::new("/any"));
            assert_eq!(
                invocation.variables.is_empty(),
                *compositor != Compositor::Vaht,
                "{compositor}"
            );
        }
    }

    #[test]
    fn kwin_opens_its_window_on_the_desktop_it_is_told() {
        let stage = Stage::Desktop {
            display: "/run/user/1000/wayland-1".into(),
        };
        let invocation =
            Compositor::KWin.invocation("kwin_wayland".into(), &stage, Path::new("/kwinrc"));
        let display = invocation
            .arguments
            .iter()
            .position(|argument| argument == "--wayland-display")
            .expect("KWin is told the display");
        assert_eq!(
            invocation.arguments[display + 1],
            "/run/user/1000/wayland-1"
        );
    }
}
