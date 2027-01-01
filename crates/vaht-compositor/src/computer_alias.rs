//! What this computer is called: an alias kept on it alone, else its host name.
//!
//! The alias is in the state directory, not with the configuration, so that a
//! copy of the configuration on another computer (one kept in a repository) does
//! not take it along. It is for two computers with one host name, and for one
//! whose host name changed.

use std::io::ErrorKind;
use std::path::PathBuf;

use vaht_ipc::{ComputerName, ThisComputer};

use crate::config::ConfigSource;

/// The file this computer's alias is kept in.
#[derive(Debug, Clone)]
pub struct ComputerAlias {
    /// Where it is, whether or not it is there.
    path: PathBuf,
}

/// The file's contents.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    /// The alias.
    name: ComputerName,
}

impl ComputerAlias {
    /// The file's name.
    const FILE_NAME: &'static str = "computer.toml";

    /// What the file says of itself.
    const HEADING: &'static str = "\
# What output profiles call this computer, in place of its host name.
# It is kept out of the configuration, which other computers may share.
# `vaht computer name` changes it.
";

    /// Returns the user's: `$XDG_STATE_HOME/vaht/computer.toml`, normally
    /// `~/.local/state/vaht/computer.toml`; none without a home.
    #[must_use]
    pub fn of_user() -> Option<Self> {
        let directory = vaht_ipc::places::vaht_directories().get_state_home()?;
        Some(Self {
            path: directory.join(Self::FILE_NAME),
        })
    }

    /// Returns what this computer is called now.
    #[must_use]
    pub fn this_computer() -> ThisComputer {
        let system = rustix::system::uname();
        let host_name = system.nodename().to_string_lossy();
        Self::of_user().map_or_else(
            || Self::by_host_name(&host_name),
            |alias| alias.or_host_name(&host_name),
        )
    }

    /// Returns what a computer with the host name `host_name` is called, with
    /// this file.
    ///
    /// One whose file cannot be read has no name: its host name may be the one
    /// the alias is there to tell it from.
    fn or_host_name(&self, host_name: &str) -> ThisComputer {
        let problem = |error: String| ThisComputer::Nothing {
            reason: format!("{} cannot be read: {error}", self.path.display()),
        };
        match std::fs::read_to_string(&self.path) {
            Ok(text) => match toml::from_str::<Written>(&text) {
                Ok(written) => ThisComputer::Alias { name: written.name },
                Err(error) => problem(error.message().to_owned()),
            },
            Err(error) if error.kind() == ErrorKind::NotFound => Self::by_host_name(host_name),
            Err(error) => problem(error.to_string()),
        }
    }

    /// Returns what a computer without an alias is called.
    fn by_host_name(host_name: &str) -> ThisComputer {
        ComputerName::of_host(host_name).map_or_else(
            || ThisComputer::Nothing {
                reason: "it has neither an alias nor a host name of its own".to_owned(),
            },
            |name| ThisComputer::HostName { name },
        )
    }

    /// Makes `name` the alias, or takes the alias away without one.
    ///
    /// # Errors
    ///
    /// Returns what is wrong, for a person: the file cannot be written or
    /// removed.
    pub fn set(&self, name: Option<&ComputerName>) -> Result<(), String> {
        let problem = |error: std::io::Error| format!("{}: {error}", self.path.display());
        let Some(name) = name else {
            return match std::fs::remove_file(&self.path) {
                Err(error) if error.kind() != ErrorKind::NotFound => Err(problem(error)),
                Ok(()) | Err(_) => Ok(()),
            };
        };
        if let Some(directory) = self.path.parent() {
            std::fs::create_dir_all(directory).map_err(problem)?;
        }
        let written = Written { name: name.clone() };
        let written = toml::to_string(&written).map_err(|error| error.to_string())?;
        ConfigSource::write_text(self.path.clone(), &format!("{}{written}", Self::HEADING))
            .map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Returns what `this` computer is called, if anything.
    fn name_of(this: &ThisComputer) -> Option<&str> {
        this.name().map(ComputerName::as_str)
    }

    #[test]
    fn an_alias_names_the_computer_until_it_is_taken_away() {
        let state = tempfile::tempdir().expect("the system takes temporary directories");
        let alias = ComputerAlias {
            path: state.path().join("vaht/computer.toml"),
        };
        assert_eq!(name_of(&alias.or_host_name("legion")), Some("legion"));
        let office: ComputerName = "legion \"office\"".parse().expect("a name");
        alias.set(Some(&office)).expect("the directory is made");
        assert_eq!(
            alias.or_host_name("legion"),
            ThisComputer::Alias { name: office }
        );
        for _ in 0..2 {
            alias.set(None).expect("gone already is as good");
            assert_eq!(name_of(&alias.or_host_name("legion")), Some("legion"));
        }
    }

    #[test]
    fn a_computer_whose_alias_cannot_be_read_does_not_go_by_its_host_name() {
        let state = tempfile::tempdir().expect("the system takes temporary directories");
        let alias = ComputerAlias {
            path: state.path().join("computer.toml"),
        };
        for text in ["name = ", "name = \" \"", "nmae = \"office\""] {
            std::fs::write(&alias.path, text).expect("the file can be written");
            let this = alias.or_host_name("legion");
            assert_eq!(name_of(&this), None, "{text}");
            assert!(this.to_string().contains("computer.toml"), "{this}");
        }
    }
}
