//! Doing what the command line asks, against any sound server.

use anyhow::{Context as _, Result};
use regex::Regex;
use vaht_ipc::{Client, Reply, Request};

use crate::{Arguments, Backend, Command, commands, rules, select, terminal};

/// Does what `arguments` ask of the sound server `backend`.
///
/// # Errors
///
/// Returns what went wrong: a server that cannot be asked, a file that cannot
/// be read, a pattern that is none, or no sink that matches.
pub fn run(arguments: &Arguments, backend: &impl Backend) -> Result<()> {
    match &arguments.command {
        Command::List => terminal::print(&commands::list(backend)?),
        Command::Cycle { profile } => {
            let rules = profile_rules(arguments, profile.as_deref())?;
            match commands::cycle(backend, &rules)? {
                Some(name) => terminal::print(&format!("{name}\n")),
                None => terminal::say("there is no sink to cycle to"),
            }
        }
        Command::Set { pattern } => {
            let rule =
                select::rule(pattern).with_context(|| format!("`{pattern}` is no pattern"))?;
            match commands::follow(backend, std::slice::from_ref(&rule))? {
                (Some(name), _) => terminal::print(&format!("{name}\n")),
                (None, _) => anyhow::bail!("no sink matches `{pattern}`"),
            }
        }
        Command::ForProfile { profile } => {
            let rules = profile_rules(arguments, profile.as_deref())?;
            if rules.is_empty() {
                return Ok(());
            }
            let (set, unmatched) = commands::follow(backend, &rules)?;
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

/// Returns the rules of `profile`, or of the profile applied if none is named.
///
/// There are none if there is no profile.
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

/// Returns the output profile the running vaht has applied, if there is one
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

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use clap::Parser as _;

    use super::*;
    use crate::Sink;

    /// A sound server with two sinks that remembers which is the default.
    struct Server {
        default: RefCell<String>,
    }

    impl Backend for Server {
        fn sinks(&self) -> Result<Vec<Sink>> {
            Ok(["speakers", "headphones"]
                .map(|name| Sink {
                    name: name.to_owned(),
                    description: String::new(),
                })
                .to_vec())
        }

        fn default_sink(&self) -> Result<String> {
            Ok(self.default.borrow().clone())
        }

        fn set_default_sink(&self, name: &str) -> Result<()> {
            name.clone_into(&mut self.default.borrow_mut());
            Ok(())
        }
    }

    fn server() -> Server {
        Server {
            default: RefCell::new("speakers".to_owned()),
        }
    }

    #[test]
    fn set_makes_the_sink_the_pattern_matches_the_default() {
        let server = server();
        let arguments = Arguments::parse_from(["vaht-audio", "set", "head"]);
        run(&arguments, &server).expect("a sink matches");
        assert_eq!(server.default.borrow().as_str(), "headphones");
    }

    #[test]
    fn set_fails_and_changes_nothing_when_no_sink_matches() {
        let server = server();
        let arguments = Arguments::parse_from(["vaht-audio", "set", "hdmi"]);
        let error = run(&arguments, &server).expect_err("no sink matches");
        assert!(error.to_string().contains("no sink matches"), "{error}");
        assert_eq!(server.default.borrow().as_str(), "speakers");
    }
}
