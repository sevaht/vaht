//! The line to vaht: commands the window sends, updates it receives.
//!
//! Talking to vaht blocks, so [`VahtLink`] does it on threads of its own and
//! the window only ever sends a [`Command`] and polls for an [`Update`];
//! [`Link`] is that small interface, so the window is tested against a fake.

use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;

use vaht_ipc::{
    Client, ClientError, ConfigFile, EventKind, OutputDescription, ProfileDescription, Reply,
    Request, Wallpapers, WorkspaceDescription,
};

pub use crate::link::Command;
use crate::link::carry_out;

/// What the window is shown: how things are now.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Reading {
    /// The wallpapers the settings say, which a profile in use may have
    /// replaced.
    pub wallpapers: Wallpapers,
    /// The workspaces.
    pub workspaces: Vec<WorkspaceDescription>,
    /// The outputs.
    pub outputs: Vec<OutputDescription>,
    /// Where vaht's configuration is, which a relative image path is from.
    pub directory: PathBuf,
    /// The output profile in use, if it sets the wallpapers.
    pub profile: Option<String>,
    /// Whether there are changes made in place and not saved.
    pub has_changes: bool,
}

/// What the window is told.
#[derive(Debug, Clone, PartialEq)]
pub enum Update {
    /// How things are now.
    Reading(Box<Reading>),
    /// An edit, save or revert was refused, for this reason.
    Refused(String),
    /// A save went through.
    Saved,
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

/// The real line: vaht's IPC socket, served by threads.
#[derive(Debug)]
pub struct VahtLink {
    /// Commands to the thread that talks to vaht.
    commands: mpsc::Sender<Command>,
    /// Updates from it.
    updates: mpsc::Receiver<Update>,
}

impl VahtLink {
    /// Connects to the vaht this runs under, and has `wake` called whenever
    /// an update arrives (to repaint the window).
    ///
    /// # Errors
    ///
    /// Returns why vaht cannot be reached.
    pub fn connect(wake: impl Fn() + Send + Clone + 'static) -> Result<Self, ClientError> {
        let mut requests = Client::connect_from_environment()?;
        let mut events = Client::connect_from_environment()?;
        events.subscribe(vec![
            EventKind::Config,
            EventKind::Workspaces,
            EventKind::Outputs,
        ])?;
        let (commands, command_queue) = mpsc::channel();
        let (update_sender, updates) = mpsc::channel();
        // Whatever changes the wallpapers, the workspace shown or the outputs
        // is news to follow.
        let reload = commands.clone();
        let hears = wake.clone();
        let _events = thread::Builder::new()
            .name("vaht-wallpaper events".to_owned())
            .spawn(move || {
                while events.next_event().is_ok() {
                    if reload.send(Command::Reload).is_err() {
                        return;
                    }
                    hears();
                }
            });
        let _requests = thread::Builder::new()
            .name("vaht-wallpaper requests".to_owned())
            .spawn(move || {
                for command in command_queue {
                    let sent = Self::serve(&mut requests, &command)
                        .into_iter()
                        .all(|update| update_sender.send(update).is_ok());
                    wake();
                    if !sent {
                        return;
                    }
                }
            });
        Ok(Self { commands, updates })
    }

    /// Carries out `command` and returns what the window should be told.
    fn serve(client: &mut Client, command: &Command) -> Vec<Update> {
        let mut updates = Vec::new();
        match carry_out(client, command) {
            Ok(()) => {
                if *command == Command::Save {
                    updates.push(Update::Saved);
                }
            }
            Err(message) => updates.push(Update::Refused(message)),
        }
        match Self::read(client) {
            Ok(reading) => updates.insert(0, Update::Reading(Box::new(reading))),
            Err(message) => updates.push(Update::Disconnected(message)),
        }
        updates
    }

    /// Reads the wallpapers, the workspaces, the outputs and the profile in
    /// use.
    fn read(client: &mut Client) -> Result<Reading, String> {
        let mut ask = |request| client.request(&request).map_err(|error| error.to_string());
        let Reply::ConfigRead { value, changed, .. } = ask(Request::ConfigRead {
            file: ConfigFile::Settings,
        })?
        else {
            return Err("vaht did not say what the settings are".to_owned());
        };
        let Reply::ConfigFiles { directory, .. } = ask(Request::ConfigFiles {})? else {
            return Err("vaht did not say where its configuration is".to_owned());
        };
        let Reply::Outputs { outputs, profile } = ask(Request::Outputs {})? else {
            return Err("vaht did not list its outputs".to_owned());
        };
        let Reply::Workspaces { workspaces } = ask(Request::Workspaces {})? else {
            return Err("vaht did not list its workspaces".to_owned());
        };
        let Reply::Profiles { profiles, .. } = ask(Request::Profiles {})? else {
            return Err("vaht did not list its profiles".to_owned());
        };
        let wallpapers = value
            .get("wallpaper")
            .cloned()
            .map(serde_json::from_value)
            .transpose()
            .map_err(|error| format!("the wallpapers cannot be read: {error}"))?
            .unwrap_or_default();
        Ok(Reading {
            wallpapers,
            workspaces,
            outputs,
            directory: PathBuf::from(directory),
            profile: profile.filter(|name| Self::sets_wallpapers(&profiles, name)),
            has_changes: changed
                .iter()
                .any(|key| key.first().is_some_and(|part| part == "wallpaper")),
        })
    }

    /// Returns whether the profile `name` among `profiles` sets the
    /// wallpapers.
    fn sets_wallpapers(profiles: &[ProfileDescription], name: &str) -> bool {
        profiles
            .iter()
            .any(|profile| profile.name == name && profile.fields.wallpaper.is_some())
    }
}

impl Link for VahtLink {
    fn send(&self, command: Command) {
        // The thread ends only when vaht does, which the window learns of
        // from an update; a command sent meanwhile has nowhere to go.
        let _ = self.commands.send(command);
    }

    fn receive(&self) -> Option<Update> {
        self.updates.try_recv().ok()
    }
}
