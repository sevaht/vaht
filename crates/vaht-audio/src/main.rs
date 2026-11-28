//! `vaht-audio`: cycles the default audio sink, and sets it for a display
//! profile; see the library's documentation.

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context as _, Result};
use clap::{Parser, Subcommand};
use regex::Regex;
use vaht_audio::{Pactl, commands, rules, select, terminal};
use vaht_ipc::{Client, Reply, Request};

/// The default audio sink, by key and by display profile.
#[derive(Debug, Parser)]
#[command(version, about)]
struct Arguments {
    /// vaht's configuration directory, where `outputs.toml` says each
    /// profile's `audio` sinks; `$XDG_CONFIG_HOME/vaht` by default.
    #[arg(long, value_name = "DIRECTORY", global = true)]
    config_directory: Option<PathBuf>,
    /// What to do.
    #[command(subcommand)]
    command: Command,
}

/// What `vaht-audio` does.
#[derive(Debug, Subcommand)]
enum Command {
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

fn main() -> ExitCode {
    match run(&Arguments::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            terminal::say(&format!("{error:#}"));
            ExitCode::FAILURE
        }
    }
}

/// Does what `arguments` ask.
fn run(arguments: &Arguments) -> Result<()> {
    let backend = Pactl;
    match &arguments.command {
        Command::List => terminal::print(&commands::list(&backend)?),
        Command::Cycle { profile } => {
            let rules = profile_rules(arguments, profile.as_deref())?;
            match commands::cycle(&backend, &rules)? {
                Some(name) => terminal::print(&format!("{name}\n")),
                None => terminal::say("there is no sink to cycle to"),
            }
        }
        Command::Set { pattern } => {
            let rule =
                select::rule(pattern).with_context(|| format!("`{pattern}` is no pattern"))?;
            match commands::follow(&backend, std::slice::from_ref(&rule))? {
                (Some(name), _) => terminal::print(&format!("{name}\n")),
                (None, _) => anyhow::bail!("no sink matches `{pattern}`"),
            }
        }
        Command::ForProfile { profile } => {
            let rules = profile_rules(arguments, profile.as_deref())?;
            if rules.is_empty() {
                return Ok(());
            }
            let (set, unmatched) = commands::follow(&backend, &rules)?;
            for pattern in unmatched {
                terminal::say(&format!("no sink matched {pattern}"));
            }
            match set {
                Some(name) => terminal::print(&format!("{name}\n")),
                None => terminal::say("no sink the profile prefers is there"),
            }
        }
    }
    Ok(())
}

/// Returns the rules of `profile`, or of the one vaht has applied if none
/// is named: none if there is no profile.
fn profile_rules(arguments: &Arguments, profile: Option<&str>) -> Result<Vec<Regex>> {
    let Some(profile) = profile.map(str::to_owned).or_else(applied_profile) else {
        return Ok(Vec::new());
    };
    let directory = rules::configuration_directory(arguments.config_directory.as_deref())?;
    let path = directory.join("outputs.toml");
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => {
            return Err(error).with_context(|| format!("could not read {}", path.display()));
        }
    };
    rules::audio_of(&text, &profile)?
        .iter()
        .map(|pattern| {
            select::rule(pattern)
                .with_context(|| format!("`{pattern}` in the audio of `{profile}` is no pattern"))
        })
        .collect()
}

/// Returns the display profile the running vaht has applied, if there is one
/// and vaht answers.
fn applied_profile() -> Option<String> {
    let reply = Client::connect_from_environment()
        .ok()?
        .request(&Request::Outputs {})
        .ok()?;
    let Reply::Outputs { profile, .. } = reply else {
        return None;
    };
    profile
}
