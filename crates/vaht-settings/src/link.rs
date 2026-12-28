//! The line to vaht: commands the window sends, updates it receives.
//!
//! [`VahtLink`] talks to vaht on the main loop, and the window only ever
//! sends a [`Command`] and reads an [`Update`] when woken; [`Link`] is that
//! small interface, so the window is tested against a fake.

use std::cell::Cell;

use serde_json::Value;
use vaht_ipc::{
    ClientError, ConfigEdit, ConfigFile, ConfigPath, Event, EventKind, Reply, Request, Target,
};

use crate::connection::Connection;
use crate::editing::link::{Heard, Line, Service};

/// What the window asks of vaht.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Read the settings again.
    Reload,
    /// Make these edits in place, all or none.
    Edit(Vec<ConfigEdit>),
    /// Write the changes made in place into their files.
    Save,
    /// Drop the changes made in place.
    Revert,
    /// Run this command in vaht, written as a binding writes one.
    Run(String),
    /// Make the backlit screen look this bright, in percent; changes no
    /// setting.
    SetBrightness(u8),
}

/// Carries out `command` in vaht: what the windows that edit the settings
/// all send. Returns the reason if vaht would not.
pub(crate) async fn carry_out(connection: &Connection, command: &Command) -> Result<(), String> {
    let request = match command {
        Command::Reload => return Ok(()),
        Command::Edit(edits) => Request::ConfigEdit {
            file: ConfigFile::Settings,
            edits: edits.clone(),
        },
        Command::Save => Request::ConfigSave { file: None },
        Command::Revert => Request::ConfigRevert {
            file: Some(ConfigFile::Settings),
        },
        Command::Run(command) => Request::Run {
            command: command.as_str().into(),
            on: Target::Focused,
        },
        Command::SetBrightness(percent) => Request::Run {
            command: format!("brightness set {percent}").into(),
            on: Target::Focused,
        },
    };
    match connection.request(&request).await {
        Ok(Reply::Done {} | Reply::Ran { .. }) => Ok(()),
        Ok(Reply::Error { message, .. }) => Err(message),
        Ok(other) => Err(unexpected(&other)),
        Err(error) => Err(error.to_string()),
    }
}

/// Returns what to say of a reply that answers something else.
pub(crate) fn unexpected(reply: &Reply) -> String {
    format!("vaht answered something else: {reply:?}")
}

/// What vaht told the window.
#[derive(Debug, Clone, PartialEq)]
pub enum Update {
    /// The settings' schema (JSON Schema), sent once, first.
    Schema(Value),
    /// What the settings say now.
    Reading {
        /// The effective values.
        value: Value,
        /// What vaht defaults to.
        defaults: Value,
        /// The keys changed in place and not written.
        changed: Vec<ConfigPath>,
        /// The styles that can be chosen.
        styles: Vec<String>,
        /// What vaht could not use of the configuration files and left
        /// out.
        problems: Vec<String>,
    },
    /// An edit, save or revert was refused, for this reason.
    Refused(String),
    /// A save went through.
    Saved,
    /// How bright the backlit screen looks, in percent; none without a
    /// backlight. Sent once, and whenever it changes.
    Brightness(Option<u8>),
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
pub struct VahtLink(Line<SettingsService>);

impl VahtLink {
    /// Connects to the vaht this runs under, and has `wake` called whenever
    /// an update arrives (to repaint the window).
    ///
    /// # Errors
    ///
    /// Returns why vaht cannot be reached.
    pub fn connect(wake: impl Fn() + 'static) -> Result<Self, ClientError> {
        Line::connect(SettingsService::default(), wake).map(Self)
    }
}

/// What the Global settings window's line does.
#[derive(Debug, Default)]
pub(crate) struct SettingsService {
    /// Whether the schema was read: it is read once, first.
    has_schema: Cell<bool>,
}

impl Service for SettingsService {
    type Command = Command;
    type Update = Update;

    fn events(&self) -> Vec<EventKind> {
        vec![EventKind::Config, EventKind::Brightness]
    }

    /// A new configuration is news to follow, whoever made it; the
    /// brightness is told as it is.
    fn heard(&self, event: Event) -> Heard<Command, Update> {
        if let Event::Brightness { percent } = event {
            Heard::Update(Update::Brightness(percent))
        } else {
            Heard::Command(Command::Reload)
        }
    }

    async fn serve(&self, connection: &Connection, command: Command) -> Vec<Update> {
        let mut updates = Vec::new();
        match carry_out(connection, &command).await {
            Ok(()) => {
                if command == Command::Save {
                    updates.push(Update::Saved);
                }
            }
            Err(message) => updates.push(Update::Refused(message)),
        }
        // The brightness is no setting: there is nothing to read again, and
        // a slider dragged sends many.
        if matches!(command, Command::SetBrightness(_)) {
            return updates;
        }
        match self.read(connection).await {
            Ok(read) => updates.splice(0..0, read),
            Err(message) => {
                updates.push(Update::Disconnected(message));
                return updates;
            }
        };
        updates
    }
}

impl SettingsService {
    /// Reads the settings (and the schema, the first time).
    async fn read(&self, connection: &Connection) -> Result<Vec<Update>, String> {
        let mut updates = Vec::new();
        if !self.has_schema.get() {
            match connection
                .request(&Request::ConfigSchema {
                    file: ConfigFile::Settings,
                })
                .await
            {
                Ok(Reply::ConfigSchema { schema }) => {
                    self.has_schema.set(true);
                    updates.push(Update::Schema(schema));
                }
                Ok(other) => return Err(format!("vaht answered something else: {other:?}")),
                Err(error) => return Err(error.to_string()),
            }
        }
        let reading = connection
            .request(&Request::ConfigRead {
                file: ConfigFile::Settings,
                path: None,
            })
            .await;
        let styles = connection.request(&Request::ConfigFiles {}).await;
        match (reading, styles) {
            (
                Ok(Reply::ConfigRead {
                    value,
                    defaults,
                    changed,
                    ..
                }),
                Ok(Reply::ConfigFiles {
                    styles, problems, ..
                }),
            ) => updates.push(Update::Reading {
                value,
                defaults,
                changed,
                styles,
                problems,
            }),
            (Err(error), _) | (_, Err(error)) => return Err(error.to_string()),
            (Ok(other), _) => return Err(format!("vaht answered something else: {other:?}")),
        }
        Ok(updates)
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
