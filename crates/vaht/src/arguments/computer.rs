//! `vaht computer`: what this computer is called, and the computers output
//! profiles are for.

use vaht_ipc::{ComputerEdit, ComputerName, ProfilesOfRemoved, Request};

/// What `vaht computer` does; without one, it says what this computer is
/// called.
#[derive(Debug, Clone, clap::Subcommand)]
pub enum ComputerCommand {
    /// Gives this computer an alias, which profiles then know it by: `vaht
    /// computer name legion-office`.
    ///
    /// It is for two computers with one host name, and for one whose host name
    /// changed. It is kept in `~/.local/state/vaht`, out of the configuration.
    /// No profile changes, and the outputs stay as they are: it counts from the
    /// next time a profile is chosen. It needs no running vaht.
    Name {
        /// The alias.
        #[arg(required_unless_present = "clear", conflicts_with = "clear")]
        name: Option<ComputerName>,
        /// Takes the alias away: the computer goes by its host name.
        #[arg(long)]
        clear: bool,
    },
    /// Lists the computers the profiles are for, this one marked `*`, each with
    /// its profiles.
    List,
    /// Calls a computer something else in every profile for it: `vaht computer
    /// rename legion study`.
    ///
    /// If it is this one, its alias is then the new name.
    Rename {
        /// What the profiles call it.
        from: ComputerName,
        /// What they are to call it.
        to: ComputerName,
    },
    /// Takes a computer out of every profile for it: `vaht computer remove
    /// legion`.
    ///
    /// With profiles for it alone, nothing is removed and they are named,
    /// without `--delete-profiles`.
    Remove {
        /// What the profiles call it.
        name: ComputerName,
        /// Deletes the profiles that are for it alone.
        #[arg(long)]
        delete_profiles: bool,
    },
}

impl ComputerCommand {
    /// Returns the request that asks vaht for this.
    #[must_use]
    pub fn to_request(&self) -> Request {
        let edit = match self {
            Self::List => return Request::Profiles {},
            Self::Name { name, .. } => name
                .clone()
                .map_or(ComputerEdit::CallByHostName {}, |name| ComputerEdit::Call {
                    name,
                }),
            Self::Rename { from, to } => ComputerEdit::Rename {
                from: from.clone(),
                to: to.clone(),
            },
            Self::Remove {
                name,
                delete_profiles,
            } => ComputerEdit::Remove {
                name: name.clone(),
                profiles: if *delete_profiles {
                    ProfilesOfRemoved::Delete
                } else {
                    ProfilesOfRemoved::Refuse
                },
            },
        };
        Request::EditComputer { edit }
    }
}
