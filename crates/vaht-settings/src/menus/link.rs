//! The Menus window's line to vaht, served by threads so that the window
//! never waits.

use vaht_ipc::{
    Client, ClientError, ConfigFile, ConfigState, EventKind, MenuChoice, MenuEdit, MenuListing,
    MenuOpening, Reply, Request,
};

use crate::editing::link::{Threads, change, problems, refusal};

/// What the window asks of vaht.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Read the menus again.
    Reload,
    /// Make these edits in place, all or none.
    Edit(Vec<MenuEdit>),
    /// Write the changes made in place into their files.
    Save,
    /// Drop the changes made to the menus.
    Revert,
    /// Say what could finish the last word of this command line.
    Complete(String),
}

/// What vaht said of the menus.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    /// The menus the file defines.
    pub menus: Vec<MenuListing>,
    /// vaht's own menus.
    pub built_in: Vec<MenuListing>,
    /// The lists an item may generate.
    pub generators: Vec<MenuChoice>,
    /// The window states an item may toggle.
    pub toggles: Vec<MenuChoice>,
    /// The menu each menu action opens.
    pub opens: Vec<MenuOpening>,
    /// Whether there are changes not written.
    pub is_changed: bool,
    /// What vaht could not use of its configuration files and left out.
    pub problems: Vec<String>,
}

/// What vaht told the window.
#[derive(Debug, Clone, PartialEq)]
pub enum Update {
    /// The menus now.
    Reading(Box<Reading>),
    /// The edits were made.
    Edited,
    /// An edit, save or revert was refused, for this reason.
    Refused(String),
    /// What could finish a command line.
    Completions {
        /// The line asked about.
        line: String,
        /// The words.
        names: Vec<String>,
    },
    /// vaht cannot be reached: the reason.
    Disconnected(String),
}

/// The line to vaht, as the window uses it.
pub trait Link {
    /// Passes `command` on to vaht.
    fn send(&self, command: Command);

    /// Returns the next update, if one has arrived.
    fn receive(&self) -> Option<Update>;
}

/// The real line: vaht's IPC socket.
pub struct VahtLink(Threads<Command, Update>);

impl std::fmt::Debug for VahtLink {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("VahtLink").finish_non_exhaustive()
    }
}

impl VahtLink {
    /// Connects to the vaht this runs under, and has `wake` called whenever
    /// an update arrives.
    ///
    /// # Errors
    ///
    /// Returns why vaht cannot be reached.
    pub fn connect(wake: impl Fn() + Send + Sync + 'static) -> Result<Self, ClientError> {
        Threads::connect(
            "vaht-menus",
            vec![EventKind::Config],
            wake,
            // A new configuration is news to follow, whoever made it.
            |_event| Some(Command::Reload),
            Self::serve,
        )
        .map(Self)
    }

    /// Carries out `command` and returns what the window should be told.
    fn serve(client: &mut Client, command: &Command) -> Vec<Update> {
        let request = match command {
            Command::Reload => None,
            Command::Edit(edits) => Some(Request::MenusEdit {
                edits: edits.clone(),
            }),
            Command::Save => Some(Request::ConfigSave {}),
            Command::Revert => Some(Request::ConfigRevert {
                file: ConfigFile::Menus,
            }),
            Command::Complete(line) => {
                return match client.request(&Request::Complete { line: line.clone() }) {
                    Ok(Reply::Completions { names }) => vec![Update::Completions {
                        line: line.clone(),
                        names,
                    }],
                    // Without them the field is still typed in.
                    Ok(_) | Err(_) => Vec::new(),
                };
            }
        };
        let answer = request.and_then(|request| match change(client, &request) {
            Ok(()) => matches!(command, Command::Edit(_)).then_some(Update::Edited),
            Err(message) => Some(Update::Refused(message)),
        });
        let reading = Self::read(client).unwrap_or_else(Update::Disconnected);
        std::iter::once(reading).chain(answer).collect()
    }

    /// Reads the menus and the configuration's problems.
    fn read(client: &mut Client) -> Result<Update, String> {
        let reply = client
            .request(&Request::MenusRead {})
            .map_err(|error| error.to_string())?;
        let Reply::Menus {
            menus,
            built_in,
            generators,
            toggles,
            opens,
            state,
            ..
        } = reply
        else {
            return Err(refusal(&reply));
        };
        Ok(Update::Reading(Box::new(Reading {
            menus,
            built_in,
            generators,
            toggles,
            opens,
            is_changed: state == ConfigState::Changed,
            problems: problems(client)?,
        })))
    }
}

impl Link for VahtLink {
    fn send(&self, command: Command) {
        self.0.send(command);
    }

    fn receive(&self) -> Option<Update> {
        self.0.receive()
    }
}
