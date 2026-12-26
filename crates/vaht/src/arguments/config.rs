//! `vaht config`: the configuration's files, a key at a time or whole.

use std::path::PathBuf;

/// What `vaht config` does. `check` and `schema` need no running vaht; the
/// rest ask the running one.
#[derive(Debug, Clone, PartialEq, Eq, clap::Subcommand)]
pub enum ConfigCommand {
    /// Checks the configuration files without running vaht, and lists
    /// everything wrong with them.
    Check {
        /// Prints vaht's built-in configuration files instead: what applies
        /// when a file does not exist.
        #[arg(long)]
        print_defaults: bool,
    },
    /// Prints a file's schema (JSON Schema): every key with its type,
    /// documentation, default and range.
    Schema {
        /// The file.
        #[arg(value_enum, default_value_t)]
        file: ConfigFileArgument,
    },
    /// Lists the files that can be read, and whether each has changes not written.
    ///
    /// It also lists the styles there are, and what vaht left out of the files
    /// because it could not use it.
    Files,
    /// Prints what a file says now, a `key = value` line each, or one key's
    /// value alone.
    ///
    /// `vaht config get blur.spread` prints `3`. The keys changed in place and
    /// not written are marked `*`.
    Get {
        /// The key, such as `focus.model` or `keys."Super+T"`; every key
        /// without one.
        #[arg(value_parser = parse_config_path)]
        key: Option<vaht_ipc::ConfigPath>,
        /// The file.
        #[arg(long, value_enum, default_value_t)]
        file: ConfigFileArgument,
    },
    /// Changes a setting in place, until `save` writes it: `vaht config
    /// set blur.spread 7`. The value is JSON (`true`, `7`,
    /// `"sloppy"`, `[1, 2]`), or a bare word taken as a string. Nothing
    /// changes if the whole configuration would not be valid. A table or list
    /// is set whole.
    Set {
        /// The key, such as `focus.model` or `input.device."My
        /// Mouse".accel_speed`.
        #[arg(value_parser = parse_config_path)]
        key: vaht_ipc::ConfigPath,
        /// Its new value.
        value: String,
        /// The file.
        #[arg(long, value_enum, default_value_t)]
        file: ConfigFileArgument,
    },
    /// Puts a setting back to its default, in place, until `save` leaves
    /// it out of the file. What only the file says, such as a binding, is gone.
    Unset {
        /// The key.
        #[arg(value_parser = parse_config_path)]
        key: vaht_ipc::ConfigPath,
        /// The file.
        #[arg(long, value_enum, default_value_t)]
        file: ConfigFileArgument,
    },
    /// Prints the configuration as it runs, as one definition `apply` takes:
    /// each file's keys under its name (`[settings.focus]`), in TOML with the
    /// files' comments, or in JSON with `--json`.
    Export {
        /// The one file to print, as it would be saved; every file without it.
        #[arg(value_enum)]
        file: Option<ConfigFileArgument>,
        /// Writes each file into this directory instead, under its own name.
        #[arg(long, value_name = "DIRECTORY")]
        directory: Option<PathBuf>,
    },
    /// Makes the configuration say what a definition does, in place, until
    /// `save` writes it, and lists what changed: all of it, or nothing if the
    /// whole configuration would not be valid.
    ///
    /// Only the keys the definition names change, so applying it again changes
    /// nothing. A list, such as the window rules, is one value and is replaced
    /// whole. In JSON, a key that is `null` goes back to its default.
    Apply {
        /// The definition, in TOML or JSON: a file, a directory of
        /// configuration files, or `-` for standard input.
        from: PathBuf,
        /// Takes it as this file's own keys, as the file is written.
        #[arg(long, value_enum)]
        file: Option<ConfigFileArgument>,
        /// Makes each file it names say nothing else: what it leaves out goes
        /// back to its default.
        #[arg(long)]
        replace: bool,
        /// Lists what would change, and changes nothing.
        #[arg(long)]
        dry_run: bool,
    },
    /// Lists what is changed in place and not written.
    Diff {
        /// The one file to look at; every file without it.
        #[arg(value_enum)]
        file: Option<ConfigFileArgument>,
    },
    /// Writes the changes made in place into their files, keeping the
    /// files' comments and layout.
    Save {
        /// The one file to write; every file without it.
        #[arg(value_enum)]
        file: Option<ConfigFileArgument>,
    },
    /// Drops the changes made in place: a file runs as it says.
    Revert {
        /// The one file to put back; every file without it.
        #[arg(value_enum)]
        file: Option<ConfigFileArgument>,
    },
}

impl ConfigCommand {
    /// Returns the request as the protocol writes it; none for what is not one
    /// request alone: `check` and `schema` need no running vaht, and `export`
    /// and `apply` read or write files too ([`crate::definition`]).
    #[must_use]
    pub fn to_request(&self) -> Option<vaht_ipc::Request> {
        Some(match self {
            Self::Check { .. } | Self::Schema { .. } | Self::Export { .. } | Self::Apply { .. } => {
                return None;
            }
            Self::Diff { file } => vaht_ipc::Request::ConfigDiff {
                file: file.map(ConfigFileArgument::file),
            },
            Self::Files => vaht_ipc::Request::ConfigFiles {},
            Self::Get { key, file } => vaht_ipc::Request::ConfigRead {
                file: file.file(),
                path: key.clone(),
            },
            Self::Set { key, value, file } => vaht_ipc::Request::ConfigEdit {
                file: file.file(),
                edits: vec![vaht_ipc::ConfigEdit::Set {
                    path: key.clone(),
                    value: value_of(value),
                }],
            },
            Self::Unset { key, file } => vaht_ipc::Request::ConfigEdit {
                file: file.file(),
                edits: vec![vaht_ipc::ConfigEdit::Unset { path: key.clone() }],
            },
            Self::Save { file } => vaht_ipc::Request::ConfigSave {
                file: file.map(ConfigFileArgument::file),
            },
            Self::Revert { file } => vaht_ipc::Request::ConfigRevert {
                file: file.map(ConfigFileArgument::file),
            },
        })
    }
}

/// A configuration file `vaht config` is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, clap::ValueEnum)]
pub enum ConfigFileArgument {
    /// `settings.toml`.
    #[default]
    Settings,
    /// `outputs.toml`.
    Outputs,
    /// `bindings.toml`.
    Bindings,
    /// `rules.toml`.
    Rules,
    /// `menus.toml`.
    Menus,
}

impl ConfigFileArgument {
    /// Returns the file as the protocol names it.
    #[must_use]
    pub const fn file(self) -> vaht_ipc::ConfigFile {
        match self {
            Self::Settings => vaht_ipc::ConfigFile::Settings,
            Self::Outputs => vaht_ipc::ConfigFile::Outputs,
            Self::Bindings => vaht_ipc::ConfigFile::Bindings,
            Self::Rules => vaht_ipc::ConfigFile::Rules,
            Self::Menus => vaht_ipc::ConfigFile::Menus,
        }
    }
}

/// Reads a setting's key for `vaht config`.
pub(super) fn parse_config_path(text: &str) -> Result<vaht_ipc::ConfigPath, String> {
    vaht_ipc::ConfigPath::parse(text).map_err(|error| error.to_string())
}

/// Returns the value `text`, given on the command line, is: JSON where it is,
/// else a string, so a bare word needs no quotes of its own.
pub(super) fn value_of(text: &str) -> serde_json::Value {
    serde_json::from_str(text).unwrap_or_else(|_| serde_json::Value::String(text.to_owned()))
}
