//! `vaht outputs` and `vaht profiles`: how the outputs are set up, and the
//! profiles of that.

use std::num::{NonZeroU32, NonZeroUsize};

use clap::builder::PossibleValuesParser;
use clap::builder::TypedValueParser as _;
use vaht_ipc::{
    ConfigEdit, ConfigFile, ConfigPath, OutputChange, OutputKey, OutputTransform, ProfileEdit,
    Request, Vrr, WantedMode,
};

use super::{parse_config_path, value_of};

/// How long a change is tried before it goes back.
#[derive(Debug, Clone, Copy, clap::Args)]
pub struct Trial {
    /// Goes back after so many seconds, unless `vaht outputs keep` comes
    /// first.
    #[arg(long, value_name = "SECONDS")]
    revert_after: Option<NonZeroU32>,
}

impl Trial {
    /// Returns the seconds as the protocol gives them.
    fn seconds(self) -> Option<u32> {
        self.revert_after.map(NonZeroU32::get)
    }
}

/// What `vaht outputs` does; without one, it lists the outputs.
///
/// What is changed lasts until the outputs are set up again: `vaht profiles
/// save` writes how they are as a profile.
#[derive(Debug, Clone, clap::Subcommand)]
pub enum OutputsCommand {
    /// Lists the outputs, the primary one marked `*` and those off `-`, each
    /// with matches to paste into `outputs.toml`.
    List,
    /// Lists the modes an output offers, a line each, the one it has marked
    /// `*` and the one it prefers `+`.
    Modes {
        /// The output, by connector.
        connector: String,
    },
    /// Changes how an output is set up: `vaht outputs set DP-2 --mode
    /// 2560x1440@144 --position 1920,0`. What is not said stays as it is.
    Set {
        /// The output, by connector.
        connector: String,
        /// What changes.
        #[command(flatten)]
        change: Box<OutputOptions>,
        /// How long it is tried.
        #[command(flatten)]
        trial: Trial,
    },
    /// Changes how several outputs are set up at once, as one step.
    ///
    /// They are given as a JSON list: `[{"connector": "DP-1", "position": [0,
    /// 0]}, {"connector": "DP-2", "is_enabled": false}]`, with the keys `vaht
    /// ipc-schema` gives `OutputChange`.
    Arrange {
        /// The changes.
        #[arg(value_parser = OutputsCommand::changes)]
        changes: OutputChanges,
        /// How long it is tried.
        #[command(flatten)]
        trial: Trial,
    },
    /// Keeps the change being tried: the outputs do not go back.
    Keep,
    /// Goes back now from the change being tried.
    Revert,
}

/// The changes `vaht outputs arrange` is given.
#[derive(Debug, Clone)]
pub struct OutputChanges(Vec<OutputChange>);

/// What `vaht outputs set` changes.
#[derive(Debug, Clone, clap::Args)]
#[group(required = true, multiple = true)]
pub struct OutputOptions {
    /// Turns it on, right of the others unless `--position` says where.
    #[arg(long, conflicts_with = "off")]
    on: bool,
    /// Turns it off.
    #[arg(long, conflicts_with_all = ["mode", "position", "scale", "transform", "primary", "vrr", "hdr"])]
    off: bool,
    /// Its mode: `1920x1080@60`, or `1920x1080` for its best rate at that
    /// size.
    #[arg(long, value_parser = Self::mode)]
    mode: Option<WantedMode>,
    /// Where its top left corner goes in the layout, in logical pixels:
    /// `1920,0`.
    #[arg(long, value_name = "X,Y", value_parser = Self::position, allow_hyphen_values = true)]
    position: Option<[i32; 2]>,
    /// How much larger everything is drawn on it, 0.25 to 8.
    #[arg(long)]
    scale: Option<f64>,
    /// How it is turned, clockwise.
    #[arg(long, value_parser = Self::transforms())]
    transform: Option<OutputTransform>,
    /// Makes it the primary output.
    #[arg(long)]
    primary: bool,
    /// When its refresh rate follows what is shown.
    #[arg(long, value_parser = Self::vrr_choices())]
    vrr: Option<Vrr>,
    /// Whether it is driven in HDR, if it can be.
    #[arg(long, value_name = "ON", num_args = 0..=1, default_missing_value = "true")]
    hdr: Option<bool>,
}

impl OutputOptions {
    /// Reads a mode.
    fn mode(text: &str) -> Result<WantedMode, String> {
        WantedMode::parse(text)
            .ok_or_else(|| "written as 1920x1080 or 1920x1080@60, a rate in Hz".to_owned())
    }

    /// Reads a position: `1920,0`.
    fn position(text: &str) -> Result<[i32; 2], String> {
        text.split_once(',')
            .and_then(|(x, y)| Some([x.trim().parse().ok()?, y.trim().parse().ok()?]))
            .ok_or_else(|| "written as X,Y: 1920,0".to_owned())
    }

    /// Reads a turn by its name.
    fn transforms() -> impl clap::builder::TypedValueParser<Value = OutputTransform> {
        PossibleValuesParser::new(OutputTransform::ALL.map(OutputTransform::name)).try_map(|name| {
            OutputTransform::ALL
                .into_iter()
                .find(|transform| transform.name() == name)
                .ok_or("not a turn")
        })
    }

    /// Reads a choice of [`Vrr`] by its name.
    fn vrr_choices() -> impl clap::builder::TypedValueParser<Value = Vrr> {
        PossibleValuesParser::new(Vrr::ALL.map(Vrr::name)).try_map(|name| {
            Vrr::ALL
                .into_iter()
                .find(|vrr| vrr.name() == name)
                .ok_or("not a choice")
        })
    }

    /// Returns the change they make to the output on `connector`.
    fn change(&self, connector: &str) -> OutputChange {
        OutputChange {
            connector: connector.to_owned(),
            is_enabled: (self.on || self.off).then_some(self.on),
            mode: self.mode,
            position: self.position,
            scale: self.scale,
            transform: self.transform,
            is_primary: self.primary,
            vrr: self.vrr,
            hdr: self.hdr,
        }
    }
}

impl OutputsCommand {
    /// Reads the changes given to `arrange`.
    fn changes(text: &str) -> Result<OutputChanges, String> {
        serde_json::from_str(text)
            .map(OutputChanges)
            .map_err(|error| error.to_string())
    }

    /// Returns the request as the protocol writes it.
    #[must_use]
    pub fn to_request(&self) -> Request {
        match self {
            // The modes are among what the list says of each output.
            Self::List | Self::Modes { .. } => Request::Outputs {},
            Self::Set {
                connector,
                change,
                trial,
            } => Request::ArrangeOutputs {
                outputs: vec![change.change(connector)],
                revert_after_seconds: trial.seconds(),
            },
            Self::Arrange {
                changes: OutputChanges(outputs),
                trial,
            } => Request::ArrangeOutputs {
                outputs: outputs.clone(),
                revert_after_seconds: trial.seconds(),
            },
            Self::Keep => Request::KeepOutputs {},
            Self::Revert => Request::RevertOutputs {},
        }
    }
}

/// What `vaht profiles` does; without one, it lists the profiles.
///
/// A profile is changed in `outputs.toml` at once, keeping its comments.
#[derive(Debug, Clone, clap::Subcommand)]
pub enum ProfilesCommand {
    /// Lists the profiles in order, the one applied marked `*`.
    List,
    /// Prints the profiles as a JSON list, each with the keys the file gives
    /// it, as `put` takes one.
    Show,
    /// Applies a profile.
    Apply {
        /// Its name.
        name: String,
        /// How long it is tried.
        #[command(flatten)]
        trial: Trial,
    },
    /// Saves the outputs as they are now as a profile, in place of the layout
    /// of the one of that name, which keeps what else it says.
    Save {
        /// Its name.
        name: String,
    },
    /// Makes a profile, in place of the one of its name: `vaht profiles put
    /// '{"name": "desk", "outputs": [{"match": {"connector": "DP-1"}}]}'`.
    Put {
        /// The profile, as JSON with the keys `outputs.toml` gives one.
        #[arg(value_parser = ProfilesCommand::profile)]
        profile: serde_json::Map<String, serde_json::Value>,
    },
    /// Changes a key of a profile: `vaht profiles set desk cycle false`.
    Set {
        /// The profile's name.
        name: String,
        /// The key, such as `audio` or `look.style`.
        #[arg(value_parser = parse_config_path)]
        key: ConfigPath,
        /// Its new value: JSON, or a bare word taken as a string.
        value: String,
    },
    /// Takes a key out of a profile.
    Unset {
        /// The profile's name.
        name: String,
        /// The key.
        #[arg(value_parser = parse_config_path)]
        key: ConfigPath,
    },
    /// Chooses what a profile finds an output by: its display, on any connector,
    /// or its connector, with any display: `vaht profiles find-by desk HDMI-A-1
    /// connector`.
    FindBy {
        /// The profile's name.
        name: String,
        /// The output, by connector: one connected that the profile turns on.
        output: String,
        /// What it is found by.
        #[arg(value_parser = ProfilesCommand::output_keys())]
        key: OutputKey,
    },
    /// Gives a profile another name.
    Rename {
        /// Its name.
        from: String,
        /// Its new name.
        to: String,
    },
    /// Removes a profile.
    Remove {
        /// Its name.
        name: String,
    },
    /// Moves a profile in the order `cycle-profile` goes through them.
    Move {
        /// Its name.
        name: String,
        /// Its new place, from 1.
        number: NonZeroUsize,
    },
}

impl ProfilesCommand {
    /// Reads a profile given to `put`.
    fn profile(text: &str) -> Result<serde_json::Map<String, serde_json::Value>, String> {
        serde_json::from_str(text).map_err(|error| error.to_string())
    }

    /// Reads a choice of [`OutputKey`] by its name.
    fn output_keys() -> impl clap::builder::TypedValueParser<Value = OutputKey> {
        PossibleValuesParser::new(OutputKey::ALL.map(OutputKey::name)).try_map(|name| {
            OutputKey::ALL
                .into_iter()
                .find(|key| key.name() == name)
                .ok_or("neither `display` nor `connector`")
        })
    }

    /// Returns the request as the protocol writes it.
    #[must_use]
    pub fn to_request(&self) -> Request {
        let edit = match self.clone() {
            Self::List => return Request::Profiles {},
            Self::Show => {
                return Request::ConfigRead {
                    file: ConfigFile::Outputs,
                    path: ConfigPath::parse("profile").ok(),
                };
            }
            Self::Apply { name, trial } => {
                return Request::ApplyProfile {
                    name,
                    revert_after_seconds: trial.seconds(),
                };
            }
            Self::Save { name } => ProfileEdit::SaveLayout { name },
            Self::Put { profile } => ProfileEdit::Put { profile },
            Self::Set { name, key, value } => ProfileEdit::Change {
                name,
                edits: vec![ConfigEdit::Set {
                    path: key,
                    value: value_of(&value),
                }],
            },
            Self::Unset { name, key } => ProfileEdit::Change {
                name,
                edits: vec![ConfigEdit::Unset { path: key }],
            },
            Self::FindBy { name, output, key } => ProfileEdit::FindBy {
                name,
                connector: output,
                key,
            },
            Self::Rename { from, to } => ProfileEdit::Rename { from, to },
            Self::Remove { name } => ProfileEdit::Delete { name },
            Self::Move { name, number } => ProfileEdit::Move {
                name,
                index: number.get() - 1,
            },
        };
        Request::EditProfiles { edit }
    }
}
