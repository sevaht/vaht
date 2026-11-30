//! The `vaht-audio` command line, as a typed model.
//!
//! The doc comments on these types become `--help`, the man page and the
//! shell completions.

use std::path::PathBuf;

use clap::{Parser, Subcommand};

/// The default audio sink, by key and by output profile.
#[derive(Debug, Parser)]
#[command(version, about)]
pub struct Arguments {
    /// vaht's configuration directory, where `outputs.toml` says each
    /// profile's `audio` sinks; `$XDG_CONFIG_HOME/vaht` by default.
    #[arg(long, value_name = "DIRECTORY", global = true)]
    pub config_directory: Option<PathBuf>,
    /// What to do.
    #[command(subcommand)]
    pub command: Command,
}

/// What `vaht-audio` does.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Lists the sinks, the default one marked `*`.
    List,
    /// Makes the next sink the default: of those the profile's `audio` picks,
    /// or all of them.
    Cycle {
        /// The profile, if not the one vaht has applied.
        #[arg(long)]
        profile: Option<String>,
    },
    /// Makes the first sink a regular expression matches (at the start of its
    /// name) the default.
    Set {
        /// The expression.
        pattern: String,
    },
    /// Makes the default the first sink the profile's `audio` finds: what
    /// vaht's `profile_applied` hook runs, given the profile's name.
    ForProfile {
        /// The profile, if not the one vaht has applied.
        profile: Option<String>,
    },
}
