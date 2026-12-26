//! The Bindings window's line to vaht, served on the main loop so that the
//! window never waits.

use vaht_ipc::{
    BindingEdit, BindingList, ClientError, ConfigFile, ConfigState, Event, EventKind, Reply,
    Request,
};

use crate::connection::Connection;
use crate::editing::link::{Heard, Line, Service, change, completions, problems, refusal};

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
#[derive(Debug)]
pub struct VahtLink(Line<BindingsService>);

impl VahtLink {
    /// Connects to the vaht this runs under, and has `wake` called whenever
    /// an update arrives.
    ///
    /// # Errors
    ///
    /// Returns why vaht cannot be reached.
    pub fn connect(wake: impl Fn() + 'static) -> Result<Self, ClientError> {
        Line::connect(BindingsService, wake).map(Self)
    }

    /// Returns what a recording's reply tells the window.
    fn recorded(reply: Result<Reply, String>) -> Update {
        match reply {
            Ok(Reply::Chord { name }) => Update::Recorded(name),
            Ok(reply) => Update::Refused(refusal(&reply)),
            Err(message) => Update::Refused(message),
        }
    }
}

/// What the Bindings window's line does.
#[derive(Debug)]
pub(crate) struct BindingsService;

impl Service for BindingsService {
    type Command = Command;
    type Update = Update;

    fn events(&self) -> Vec<EventKind> {
        vec![EventKind::Config]
    }

    /// A new configuration is news to follow, whoever made it.
    fn heard(&self, _event: Event) -> Heard<Command, Update> {
        Heard::Command(Command::Reload)
    }

    async fn serve(&self, connection: &Connection, command: Command) -> Vec<Update> {
        let request = match &command {
            Command::Reload | Command::Record => None,
            Command::Edit(edits) => Some(Request::BindingsEdit {
                edits: edits.clone(),
            }),
            Command::Save => Some(Request::ConfigSave { file: None }),
            Command::Revert => Some(Request::ConfigRevert {
                file: Some(ConfigFile::Bindings),
            }),
            Command::Complete(line) => {
                return completions(connection, line)
                    .await
                    .map(|names| Update::Completions {
                        line: line.clone(),
                        names,
                    })
                    .into_iter()
                    .collect();
            }
        };
        let answer = match request {
            Some(request) => match change(connection, &request).await {
                Ok(()) => matches!(command, Command::Edit(_)).then_some(Update::Edited),
                Err(message) => Some(Update::Refused(message)),
            },
            None => None,
        };
        let reading = read(connection).await.unwrap_or_else(Update::Disconnected);
        std::iter::once(reading).chain(answer).collect()
    }
}

/// Reads the bindings and the configuration's problems.
async fn read(connection: &Connection) -> Result<Update, String> {
    let reply = connection
        .request(&Request::BindingsRead {})
        .await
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
        problems: problems(connection).await?,
    })
}

impl Link for VahtLink {
    fn send(&self, command: Command) {
        if command == Command::Record {
            self.0.wait_for(Request::RecordChord {}, VahtLink::recorded);
            return;
        }
        self.0.send(command);
    }

    fn receive(&self) -> Option<Update> {
        self.0.receive()
    }
}
