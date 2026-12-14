//! The Bindings window's line to vaht, served by threads so that the window
//! never waits.

use std::sync::{Arc, mpsc};
use std::thread;

use vaht_ipc::{
    BindingEdit, BindingList, Client, ClientError, ConfigFile, ConfigState, EventKind, Reply,
    Request,
};

use crate::link::unexpected;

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
pub struct VahtLink {
    /// Commands to the thread that talks to vaht.
    commands: mpsc::Sender<Command>,
    /// Where the threads put their updates.
    sender: mpsc::Sender<Update>,
    /// Updates from them.
    updates: mpsc::Receiver<Update>,
    /// Has the window painted again, to read an update.
    wake: Arc<dyn Fn() + Send + Sync>,
}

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
        let mut requests = Client::connect_from_environment()?;
        let mut events = Client::connect_from_environment()?;
        events.subscribe(vec![EventKind::Config])?;
        let repaint: Arc<dyn Fn() + Send + Sync> = Arc::new(wake);
        let (commands, command_queue) = mpsc::channel();
        let (sender, updates) = mpsc::channel();
        // A new configuration is news to follow, whoever made it.
        let reload = commands.clone();
        let hears = Arc::clone(&repaint);
        let _events = thread::Builder::new()
            .name("vaht-bindings events".to_owned())
            .spawn(move || {
                while events.next_event().is_ok() {
                    if reload.send(Command::Reload).is_err() {
                        return;
                    }
                    hears();
                }
            });
        let told = sender.clone();
        let after_requests = Arc::clone(&repaint);
        let _requests = thread::Builder::new()
            .name("vaht-bindings requests".to_owned())
            .spawn(move || {
                for command in command_queue {
                    let sent = Self::serve(&mut requests, &command)
                        .into_iter()
                        .all(|update| told.send(update).is_ok());
                    after_requests();
                    if !sent {
                        return;
                    }
                }
            });
        Ok(Self {
            commands,
            sender,
            updates,
            wake: repaint,
        })
    }

    /// Records a chord on a connection and thread of its own: the reply
    /// waits for the press, and other requests must not.
    fn record(&self) {
        let told = self.sender.clone();
        let wake = Arc::clone(&self.wake);
        let spawned = thread::Builder::new()
            .name("vaht-bindings recording".to_owned())
            .spawn(move || {
                let reply = Client::connect_from_environment()
                    .and_then(|mut client| client.request(&Request::RecordChord {}));
                let update = match reply {
                    Ok(Reply::Chord { name }) => Update::Recorded(name),
                    Ok(Reply::Error { message }) => Update::Refused(message),
                    Ok(other) => Update::Refused(unexpected(&other)),
                    Err(error) => Update::Refused(error.to_string()),
                };
                // The window may have closed meanwhile.
                if told.send(update).is_ok() {
                    wake();
                }
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "no thread to record a chord on");
            let _gone = self.sender.send(Update::Recorded(None));
            (self.wake)();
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
        let answer = request.map(|request| match client.request(&request) {
            Ok(Reply::Done {}) => matches!(command, Command::Edit(_)).then_some(Update::Edited),
            Ok(Reply::Error { message }) => Some(Update::Refused(message)),
            Ok(other) => Some(Update::Refused(unexpected(&other))),
            Err(error) => Some(Update::Refused(error.to_string())),
        });
        let reading = match Self::read(client) {
            Ok(reading) => reading,
            Err(message) => Update::Disconnected(message),
        };
        std::iter::once(reading).chain(answer.flatten()).collect()
    }

    /// Returns what to say of `reply`, which is not the one asked for.
    fn refusal(reply: Reply) -> String {
        if let Reply::Error { message } = reply {
            message
        } else {
            unexpected(&reply)
        }
    }

    /// Reads the bindings and the configuration's problems.
    fn read(client: &mut Client) -> Result<Update, String> {
        let mut ask =
            |request: &Request| client.request(request).map_err(|error| error.to_string());
        let reply = ask(&Request::BindingsRead {})?;
        let Reply::Bindings { tables, state, .. } = reply else {
            return Err(Self::refusal(reply));
        };
        let reply = ask(&Request::ConfigFiles {})?;
        let Reply::ConfigFiles { problems, .. } = reply else {
            return Err(Self::refusal(reply));
        };
        Ok(Update::Reading {
            tables,
            is_changed: state == ConfigState::Changed,
            problems,
        })
    }
}

impl Link for VahtLink {
    fn send(&self, command: Command) {
        if command == Command::Record {
            self.record();
            return;
        }
        // The thread ends only when vaht does, which the window learns of
        // from an update; a command sent meanwhile has nowhere to go.
        let _gone = self.commands.send(command);
    }

    fn receive(&self) -> Option<Update> {
        self.updates.try_recv().ok()
    }
}
