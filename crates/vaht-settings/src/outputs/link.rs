//! The Outputs window's line to vaht and to the sound server.

use std::sync::mpsc;
use std::thread;

use vaht_audio::{Backend as _, Pactl, Sink, SinkWatch};
use vaht_ipc::{
    Client, ClientError, EventKind, Look, OutputArrangement, OutputDescription, ProfileDescription,
    ProfileEdit, Reply, Request, Wallpapers,
};
use vaht_settings_model::outputs::REVERT_AFTER_SECONDS;

use crate::link::unexpected;

/// What the window asks to be done.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Read the outputs, profiles and sinks again.
    Reload,
    /// Try the profile of this name.
    Apply(String),
    /// Try this arrangement.
    Arrange(Vec<OutputArrangement>),
    /// Keep what was tried.
    Keep,
    /// Go back from what was tried.
    Revert,
    /// Change the profiles.
    Edit(ProfileEdit),
    /// Make the sink of this name the one that sounds.
    UseSink(String),
}

/// What the window is told.
#[derive(Debug, Clone, PartialEq)]
pub enum Update {
    /// How things are now.
    Reading {
        /// The outputs.
        outputs: Vec<OutputDescription>,
        /// The profiles.
        profiles: Vec<ProfileDescription>,
        /// How the outputs look now.
        current_look: Look,
        /// The wallpapers now.
        current_wallpaper: Box<Wallpapers>,
        /// The wallpapers the settings say, beneath the profile in use's.
        general_wallpaper: Box<Wallpapers>,
        /// The audio sinks, or why they cannot be listed.
        sinks: Result<Vec<Sink>, String>,
    },
    /// What was asked to be tried was done, and waits to be kept.
    Tried,
    /// Something was refused, for this reason.
    Refused(String),
    /// vaht cannot be reached.
    Disconnected(String),
}

/// The line, as the window uses it.
pub trait Link {
    /// Passes `command` on.
    fn send(&self, command: Command);

    /// Returns the next update, if one has arrived.
    fn receive(&self) -> Option<Update>;
}

/// The real line: vaht's IPC socket and `pactl`, served by threads.
#[derive(Debug)]
pub struct VahtLink {
    /// Commands to the thread that carries them out.
    commands: mpsc::Sender<Command>,
    /// Updates from it.
    updates: mpsc::Receiver<Update>,
    /// Hears of sinks coming and going, where it can.
    _sinks: Option<SinkWatch>,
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
        events.subscribe(vec![EventKind::Outputs, EventKind::Config])?;
        let (commands, command_queue) = mpsc::channel();
        let (update_sender, updates) = mpsc::channel();
        let reload = commands.clone();
        let heard = commands.clone();
        let sinks = Pactl
            .watch_sinks(move || {
                // The window is closing if nothing takes it.
                let _is_closing = heard.send(Command::Reload);
            })
            .inspect_err(|error| {
                tracing::warn!(error = %error, "audio devices are not followed");
            })
            .ok();
        let _events = thread::Builder::new()
            .name("vaht-outputs events".to_owned())
            .spawn(move || {
                while events.next_event().is_ok() {
                    if reload.send(Command::Reload).is_err() {
                        return;
                    }
                }
            });
        let _requests = thread::Builder::new()
            .name("vaht-outputs requests".to_owned())
            .spawn(move || {
                for command in command_queue {
                    let sent = Self::serve(&mut requests, command)
                        .into_iter()
                        .all(|update| update_sender.send(update).is_ok());
                    wake();
                    if !sent {
                        return;
                    }
                }
            });
        Ok(Self {
            commands,
            updates,
            _sinks: sinks,
        })
    }

    /// Carries out `command` and returns what the window should be told.
    fn serve(client: &mut Client, command: Command) -> Vec<Update> {
        let is_tried = matches!(command, Command::Apply(_) | Command::Arrange(_));
        let request = match command {
            Command::Reload => None,
            Command::Apply(name) => Some(Request::ApplyProfile {
                name,
                revert_after_seconds: Some(REVERT_AFTER_SECONDS),
            }),
            Command::Arrange(outputs) => Some(Request::ArrangeOutputs {
                outputs,
                revert_after_seconds: Some(REVERT_AFTER_SECONDS),
            }),
            Command::Keep => Some(Request::KeepOutputs {}),
            Command::Revert => Some(Request::RevertOutputs {}),
            Command::Edit(edit) => Some(Request::EditProfiles { edit }),
            Command::UseSink(name) => {
                return Pactl
                    .set_default_sink(&name)
                    .err()
                    .map(|error| Update::Refused(format!("{error:#}")))
                    .into_iter()
                    .collect();
            }
        };
        let mut updates = Vec::new();
        if let Some(request) = request {
            match client.request(&request) {
                Ok(Reply::Done {}) if is_tried => updates.push(Update::Tried),
                Ok(Reply::Done {}) => {}
                Ok(Reply::Error { message }) => updates.push(Update::Refused(message)),
                Ok(other) => updates.push(Update::Disconnected(unexpected(&other))),
                Err(error) => updates.push(Update::Disconnected(error.to_string())),
            }
        }
        updates.push(Self::read(client).unwrap_or_else(Update::Disconnected));
        updates
    }

    /// Reads the outputs, profiles and sinks.
    fn read(client: &mut Client) -> Result<Update, String> {
        let mut ask = |request| client.request(&request).map_err(|error| error.to_string());
        let reply = ask(Request::Outputs {})?;
        let Reply::Outputs { outputs, .. } = reply else {
            return Err(unexpected(&reply));
        };
        let reply = ask(Request::Profiles {})?;
        let Reply::Profiles {
            profiles,
            current_look,
            current_wallpaper,
            general_wallpaper,
        } = reply
        else {
            return Err(unexpected(&reply));
        };
        Ok(Update::Reading {
            outputs,
            profiles,
            current_look,
            current_wallpaper,
            general_wallpaper,
            sinks: Pactl.sinks().map_err(|error| format!("{error:#}")),
        })
    }
}

impl Link for VahtLink {
    fn send(&self, command: Command) {
        if self.commands.send(command).is_err() {
            tracing::warn!("the line to vaht is gone");
        }
    }

    fn receive(&self) -> Option<Update> {
        self.updates.try_recv().ok()
    }
}
