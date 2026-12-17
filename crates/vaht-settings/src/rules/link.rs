//! The Window rules window's line to vaht.

use vaht_ipc::{ClientError, ConfigFile, ConfigState, Event, EventKind, Reply, Request, RuleEdit};

use crate::editing::link::{Threads, change, problems, refusal};

/// What the window asks of vaht.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Read the rules again.
    Reload,
    /// Say what windows are open, and whether a rule was asked for one.
    Look,
    /// Make these edits in place, all or none.
    Edit(Vec<RuleEdit>),
    /// Write the changes made in place into their files.
    Save,
    /// Drop the changes made to the rules.
    Revert,
    /// Apply what rules can to the windows already open.
    ApplyToOpen,
    /// Wait for a click on a window, and say which it was.
    Pick,
}

/// A window open now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenWindow {
    /// Its application id.
    pub app_id: String,
    /// Its title.
    pub title: String,
}

/// What vaht told the window.
#[derive(Debug, Clone, PartialEq)]
pub enum Update {
    /// The rules now.
    Reading {
        /// Each, as the file writes it.
        rules: Vec<serde_json::Value>,
        /// Whether there are changes not written.
        is_changed: bool,
        /// What vaht could not use of its configuration files and left out.
        problems: Vec<String>,
    },
    /// The windows open now.
    Windows(Vec<OpenWindow>),
    /// A rule was asked for the windows of this application.
    Asked(String),
    /// The window clicked to be picked; none if the pick ended without one.
    Picked(Option<OpenWindow>),
    /// The edits were made.
    Edited,
    /// An edit, save or revert was refused, for this reason.
    Refused(String),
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
            "vaht-rules",
            vec![EventKind::Config, EventKind::Windows],
            wake,
            // vaht brings this window forward when a rule is asked for, so
            // the windows changing is when to look.
            |event| {
                Some(if matches!(event, Event::Windows { .. }) {
                    Command::Look
                } else {
                    Command::Reload
                })
            },
            Self::serve,
        )
        .map(Self)
    }

    /// Carries out `command` and returns what the window should be told.
    fn serve(client: &mut vaht_ipc::Client, command: &Command) -> Vec<Update> {
        let request = match command {
            Command::Reload | Command::Pick => None,
            Command::Look => {
                return Self::look(client)
                    .unwrap_or_else(|message| vec![Update::Disconnected(message)]);
            }
            Command::Edit(edits) => Some(Request::RulesEdit {
                edits: edits.clone(),
            }),
            Command::Save => Some(Request::ConfigSave {}),
            Command::Revert => Some(Request::ConfigRevert {
                file: ConfigFile::Rules,
            }),
            Command::ApplyToOpen => Some(Request::Run {
                command: "reapply-rules".to_owned(),
                window: None,
            }),
        };
        let answer = request.and_then(|request| match change(client, &request) {
            Ok(()) => matches!(command, Command::Edit(_)).then_some(Update::Edited),
            Err(message) => Some(Update::Refused(message)),
        });
        let reading = Self::read(client).unwrap_or_else(Update::Disconnected);
        std::iter::once(reading).chain(answer).collect()
    }

    /// Makes `request` and returns the reply.
    fn ask(client: &mut vaht_ipc::Client, request: &Request) -> Result<Reply, String> {
        client.request(request).map_err(|error| error.to_string())
    }

    /// Reads the windows open, and takes any rule asked for.
    fn look(client: &mut vaht_ipc::Client) -> Result<Vec<Update>, String> {
        let reply = Self::ask(client, &Request::Windows {})?;
        let Reply::Windows { windows } = reply else {
            return Err(refusal(&reply));
        };
        let reply = Self::ask(client, &Request::TakeRuleSubject {})?;
        let Reply::RuleSubject { app_id } = reply else {
            return Err(refusal(&reply));
        };
        let windows = windows
            .into_iter()
            .map(|window| OpenWindow {
                app_id: window.app_id,
                title: window.title,
            })
            .collect();
        Ok(std::iter::once(Update::Windows(windows))
            .chain(app_id.map(Update::Asked))
            .collect())
    }

    /// Makes the update of the reply to a pick.
    fn picked(reply: Result<Reply, String>) -> Update {
        match reply {
            Ok(Reply::PickedWindow { window }) => Update::Picked(window.map(|window| OpenWindow {
                app_id: window.app_id,
                title: window.title,
            })),
            Ok(reply) => Update::Refused(refusal(&reply)),
            Err(message) => Update::Refused(message),
        }
    }

    /// Reads the rules and the configuration's problems.
    fn read(client: &mut vaht_ipc::Client) -> Result<Update, String> {
        let reply = Self::ask(client, &Request::RulesRead {})?;
        let Reply::Rules { rules, state, .. } = reply else {
            return Err(refusal(&reply));
        };
        Ok(Update::Reading {
            rules,
            is_changed: state == ConfigState::Changed,
            problems: problems(client)?,
        })
    }
}

impl Link for VahtLink {
    fn send(&self, command: Command) {
        if command == Command::Pick {
            self.0
                .wait_for(Request::PickWindow {}, Self::picked, Update::Picked(None));
            return;
        }
        self.0.send(command);
    }

    fn receive(&self) -> Option<Update> {
        self.0.receive()
    }
}
