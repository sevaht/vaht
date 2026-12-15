//! The Bindings window's line to vaht, served by threads so that the window
//! never waits.

use vaht_ipc::{
    BindingEdit, BindingList, Client, ClientError, ConfigFile, ConfigState, EventKind, Reply,
    Request,
};

use crate::editing::link::{Threads, change, problems, refusal};

/// What the window asks of vaht.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Read the bindings again.
    Reload,
    /// Make these edits in place, all or none.
    Edit(Vec<BindingEdit>),
    /// Write the changes made in place into their files.
    Save,
    /// Drop the changes made to the bindings.
    Revert,
    /// Take the next key chord pressed.
    Record,
    /// Say what could finish the last word of this command line.
    Complete(String),
}

/// What vaht told the window.
#[derive(Debug, Clone, PartialEq)]
pub enum Update {
    /// What is bound now.
    Reading {
        /// Every table.
        tables: Vec<BindingList>,
        /// What each key mode's popup says.
        popups: std::collections::BTreeMap<String, vaht_ipc::KeyModePopup>,
        /// Whether there are changes not written.
        is_changed: bool,
        /// What vaht could not use of its configuration files and left out.
        problems: Vec<String>,
    },
    /// The edits were made.
    Edited,
    /// An edit, save or revert was refused, for this reason.
    Refused(String),
    /// The chord recorded; none if the recording ended without one.
    Recorded(Option<String>),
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
            "vaht-bindings",
            vec![EventKind::Config],
            wake,
            // A new configuration is news to follow, whoever made it.
            |_event| Some(Command::Reload),
            Self::serve,
        )
        .map(Self)
    }

    /// Returns what a recording's reply tells the window.
    fn recorded(reply: Result<Reply, String>) -> Update {
        match reply {
            Ok(Reply::Chord { name }) => Update::Recorded(name),
            Ok(reply) => Update::Refused(refusal(&reply)),
            Err(message) => Update::Refused(message),
        }
    }

    /// Carries out `command` and returns what the window should be told.
    fn serve(client: &mut Client, command: &Command) -> Vec<Update> {
        let request = match command {
            Command::Reload | Command::Record => None,
            Command::Edit(edits) => Some(Request::BindingsEdit {
                edits: edits.clone(),
            }),
            Command::Save => Some(Request::ConfigSave {}),
            Command::Revert => Some(Request::ConfigRevert {
                file: ConfigFile::Bindings,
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

    /// Reads the bindings and the configuration's problems.
    fn read(client: &mut Client) -> Result<Update, String> {
        let reply = client
            .request(&Request::BindingsRead {})
            .map_err(|error| error.to_string())?;
        let Reply::Bindings {
            tables,
            popups,
            state,
            ..
        } = reply
        else {
            return Err(refusal(&reply));
        };
        Ok(Update::Reading {
            tables,
            popups,
            is_changed: state == ConfigState::Changed,
            problems: problems(client)?,
        })
    }
}

impl Link for VahtLink {
    fn send(&self, command: Command) {
        if command == Command::Record {
            self.0.wait_for(
                Request::RecordChord {},
                Self::recorded,
                Update::Recorded(None),
            );
            return;
        }
        self.0.send(command);
    }

    fn receive(&self) -> Option<Update> {
        self.0.receive()
    }
}
