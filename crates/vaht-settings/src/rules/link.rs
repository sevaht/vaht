//! The Window rules window's line to vaht.

use vaht_ipc::{
    ClientError, ConfigFile, ConfigState, Event, EventKind, Reply, Request, RuleEdit, Target,
};

use crate::connection::Connection;
use crate::editing::link::{Heard, Line, Service, change, problems, refusal};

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
#[derive(Debug)]
pub struct VahtLink(Line<RulesService>);

impl VahtLink {
    /// Connects to the vaht this runs under, and has `wake` called whenever
    /// an update arrives.
    ///
    /// # Errors
    ///
    /// Returns why vaht cannot be reached.
    pub fn connect(wake: impl Fn() + 'static) -> Result<Self, ClientError> {
        Line::connect(RulesService, wake).map(Self)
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
}

/// What the Window rules window's line does.
#[derive(Debug)]
pub(crate) struct RulesService;

impl Service for RulesService {
    type Command = Command;
    type Update = Update;

    fn events(&self) -> Vec<EventKind> {
        vec![EventKind::Config, EventKind::Windows]
    }

    /// vaht brings this window forward when a rule is asked for, so the
    /// windows changing is when to look.
    fn heard(&self, event: Event) -> Heard<Command, Update> {
        Heard::Command(if matches!(event, Event::Windows { .. }) {
            Command::Look
        } else {
            Command::Reload
        })
    }

    async fn serve(&self, connection: &Connection, command: Command) -> Vec<Update> {
        let request = match &command {
            Command::Reload | Command::Pick => None,
            Command::Look => {
                return look(connection)
                    .await
                    .unwrap_or_else(|message| vec![Update::Disconnected(message)]);
            }
            Command::Edit(edits) => Some(Request::RulesEdit {
                edits: edits.clone(),
            }),
            Command::Save => Some(Request::ConfigSave { file: None }),
            Command::Revert => Some(Request::ConfigRevert {
                file: Some(ConfigFile::Rules),
            }),
            Command::ApplyToOpen => Some(Request::Run {
                command: "reapply-rules".into(),
                on: Target::Focused,
            }),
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

/// Makes `request` and returns the reply.
async fn ask(connection: &Connection, request: &Request) -> Result<Reply, String> {
    connection
        .request(request)
        .await
        .map_err(|error| error.to_string())
}

/// Reads the windows open, and takes any rule asked for.
async fn look(connection: &Connection) -> Result<Vec<Update>, String> {
    let reply = ask(connection, &Request::Windows { matching: None }).await?;
    let Reply::Windows { windows } = reply else {
        return Err(refusal(&reply));
    };
    let reply = ask(connection, &Request::TakeRuleSubject {}).await?;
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

/// Reads the rules and the configuration's problems.
async fn read(connection: &Connection) -> Result<Update, String> {
    let reply = ask(connection, &Request::RulesRead {}).await?;
    let Reply::Rules { rules, state, .. } = reply else {
        return Err(refusal(&reply));
    };
    Ok(Update::Reading {
        rules,
        is_changed: state == ConfigState::Changed,
        problems: problems(connection).await?,
    })
}

impl Link for VahtLink {
    fn send(&self, command: Command) {
        if command == Command::Pick {
            self.0.wait_for(Request::PickWindow {}, VahtLink::picked);
            return;
        }
        self.0.send(command);
    }

    fn receive(&self) -> Option<Update> {
        self.0.receive()
    }
}
