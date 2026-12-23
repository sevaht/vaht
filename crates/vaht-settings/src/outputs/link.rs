//! The Output settings window's line to vaht and to the sound server.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;
use std::time::Instant;

use serde_json::Value;
use vaht_audio::{Backend as _, Pactl, Sink, SinkWatch};
use vaht_ipc::interface;
use vaht_ipc::{
    Client, ClientError, ConfigEdit, ConfigFile, EventKind, Look, OutputArrangement,
    OutputDescription, ProfileDescription, ProfileEdit, Reply, Request, StyleOptionChoice,
    WallpaperChoice, WallpaperPreview, WorkspaceDescription,
};
use vaht_settings_model::outputs::{REVERT_AFTER_SECONDS, SettingsNow};

use super::thumbnails::Pixels;
use crate::link::{self, carry_out, unexpected};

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
    Edit(Box<ProfileEdit>),
    /// Make the sink of this name the one that sounds.
    UseSink(String),
    /// Change the settings in place: the look, the wallpapers or the
    /// interface settings.
    EditSettings(Vec<ConfigEdit>),
    /// Find out the options of the style of this name.
    StyleOptions(String),
    /// Say what could finish the last word of this command line.
    Complete(String),
    /// Write the settings changed in place into `settings.toml`.
    SaveSettings,
    /// Drop the settings changed in place.
    RevertSettings,
}

/// How things are now, as vaht and the sound server say.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    /// The outputs.
    pub outputs: Vec<OutputDescription>,
    /// The profiles.
    pub profiles: Vec<ProfileDescription>,
    /// The look and wallpapers now, and the settings' own.
    pub settings: SettingsNow,
    /// The styles that can be chosen.
    pub styles: Vec<String>,
    /// The workspaces.
    pub workspaces: Vec<WorkspaceDescription>,
    /// Where vaht's configuration is, which a relative image path is from.
    pub directory: PathBuf,
    /// The audio sinks, or why they cannot be listed.
    pub sinks: Result<Vec<Sink>, String>,
    /// The taskbar buttons of the user's own, each as the settings say it.
    pub buttons: BTreeMap<String, Value>,
    /// The buttons vaht describes itself, as it describes them: one of the
    /// same name in the settings replaces it.
    pub built_in_buttons: BTreeMap<String, Value>,
    /// The names of the menus there are.
    pub menus: Vec<String>,
}

impl Default for Reading {
    fn default() -> Self {
        Self {
            outputs: Vec::new(),
            profiles: Vec::new(),
            settings: SettingsNow::default(),
            styles: Vec::new(),
            workspaces: Vec::new(),
            directory: PathBuf::new(),
            sinks: Ok(Vec::new()),
            buttons: BTreeMap::new(),
            built_in_buttons: BTreeMap::new(),
            menus: Vec::new(),
        }
    }
}

/// A wallpaper vaht has painted, small.
#[derive(Debug, Clone, PartialEq)]
pub struct Preview {
    /// The wallpaper.
    pub wallpaper: WallpaperChoice,
    /// The size of the output it was painted for, in its pixels.
    pub output_pixels: [u32; 2],
    /// The picture.
    pub image: Pixels,
}

/// What the window is told.
#[derive(Debug, Clone, PartialEq)]
pub enum Update {
    /// The settings' schema (JSON Schema), sent once, first: what the
    /// Interface tab draws its controls from.
    Schema(Value),
    /// The wallpapers vaht has painted, sent once, before the first reading.
    Previews(Vec<Preview>),
    /// How things are now.
    Reading(Box<Reading>),
    /// What was asked to be tried was done, and waits to be kept.
    Tried,
    /// The options of the style of this name, each with its default chosen,
    /// or why the style cannot be read.
    StyleOptions(String, Result<Vec<StyleOptionChoice>, String>),
    /// What could finish a command line.
    Completions {
        /// The line asked about.
        line: String,
        /// The words.
        names: Vec<String>,
    },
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
    pub fn connect(wake: impl Fn() + Send + 'static) -> Result<Self, ClientError> {
        let mut requests = Client::connect_from_environment()?;
        let mut events = Client::connect_from_environment()?;
        events.subscribe(vec![
            EventKind::Outputs,
            EventKind::Config,
            EventKind::Workspaces,
        ])?;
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
                if update_sender.send(Self::previews(&mut requests)).is_err()
                    || update_sender.send(Self::schema(&mut requests)).is_err()
                {
                    return;
                }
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
            Command::Edit(edit) => Some(Request::EditProfiles { edit: *edit }),
            Command::UseSink(name) => {
                return Pactl
                    .set_default_sink(&name)
                    .err()
                    .map(|error| Update::Refused(format!("{error:#}")))
                    .into_iter()
                    .collect();
            }
            Command::EditSettings(edits) => {
                return Self::serve_settings(client, &link::Command::Edit(edits));
            }
            Command::Complete(line) => return Self::completions(client, line),
            Command::SaveSettings => return Self::serve_settings(client, &link::Command::Save),
            Command::StyleOptions(style) => return vec![Self::style_options(client, style)],
            Command::RevertSettings => {
                return Self::serve_settings(client, &link::Command::Revert);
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

    /// Asks what could finish the last word of `line`; without an answer the
    /// field is still typed in.
    fn completions(client: &mut Client, line: String) -> Vec<Update> {
        match client.request(&Request::Complete { line: line.clone() }) {
            Ok(Reply::Completions { names }) => vec![Update::Completions { line, names }],
            Ok(_) | Err(_) => Vec::new(),
        }
    }

    /// Asks for the wallpapers vaht has painted; without them the window
    /// paints its own.
    fn previews(client: &mut Client) -> Update {
        let previews = match client.request(&Request::WallpaperPreviews {}) {
            Ok(Reply::WallpaperPreviews { previews }) => previews,
            Ok(other) => {
                tracing::debug!(reply = ?other, "vaht gave no wallpaper previews");
                Vec::new()
            }
            Err(error) => {
                tracing::debug!(%error, "vaht gave no wallpaper previews");
                Vec::new()
            }
        };
        Update::Previews(previews.into_iter().filter_map(Self::preview).collect())
    }

    /// Reads the file of `preview`; none if it is not what it says.
    fn preview(preview: WallpaperPreview) -> Option<Preview> {
        let [width, height] = preview
            .preview_pixels
            .map(|side| usize::try_from(side).unwrap_or_default());
        let bytes = std::fs::read(&preview.path)
            .inspect_err(|error| tracing::debug!(%error, "a wallpaper preview cannot be read"))
            .ok()?;
        (bytes.len() == width * height * 4).then_some(Preview {
            wallpaper: preview.wallpaper,
            output_pixels: preview.output_pixels,
            image: Pixels {
                size: preview.preview_pixels,
                bytes,
            },
        })
    }

    /// Asks for the settings' schema.
    fn schema(client: &mut Client) -> Update {
        match client.request(&Request::ConfigSchema {
            file: ConfigFile::Settings,
        }) {
            Ok(Reply::ConfigSchema { schema }) => Update::Schema(schema),
            Ok(Reply::Error { message }) => Update::Refused(message),
            Ok(other) => Update::Disconnected(unexpected(&other)),
            Err(error) => Update::Disconnected(error.to_string()),
        }
    }

    /// Asks for the options of the style `style`, none of them chosen.
    fn style_options(client: &mut Client, style: String) -> Update {
        let request = Request::StyleOptions {
            style: style.clone(),
            style_options: BTreeMap::new(),
        };
        let options = match client.request(&request) {
            Ok(Reply::StyleOptions { style_options }) => Ok(style_options),
            Ok(Reply::Error { message }) => Err(message),
            Ok(other) => Err(unexpected(&other)),
            Err(error) => Err(error.to_string()),
        };
        Update::StyleOptions(style, options)
    }

    /// Carries out `command`, a change of the settings, and returns what the
    /// window should be told.
    fn serve_settings(client: &mut Client, command: &link::Command) -> Vec<Update> {
        let mut updates = Vec::new();
        if let Err(message) = carry_out(client, command) {
            updates.push(Update::Refused(message));
        }
        updates.push(Self::read(client).unwrap_or_else(Update::Disconnected));
        updates
    }

    /// Reads the outputs, profiles, wallpapers, workspaces and sinks.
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
            general_look,
            current_interface,
            general_interface,
        } = reply
        else {
            return Err(unexpected(&reply));
        };
        let reply = ask(Request::ConfigRead {
            file: ConfigFile::Settings,
        })?;
        let Reply::ConfigRead {
            changed,
            value,
            defaults,
        } = reply
        else {
            return Err(unexpected(&reply));
        };
        let buttons_at = |settings: &Value| -> BTreeMap<String, Value> {
            settings
                .pointer("/taskbar/buttons")
                .and_then(Value::as_object)
                .map(|buttons| {
                    buttons
                        .iter()
                        .map(|(name, button)| (name.clone(), button.clone()))
                        .collect()
                })
                .unwrap_or_default()
        };
        let (buttons, built_in_buttons) = (buttons_at(&value), buttons_at(&defaults));
        let reply = ask(Request::MenusRead {})?;
        let Reply::Menus {
            menus, built_in, ..
        } = reply
        else {
            return Err(unexpected(&reply));
        };
        // A menu in the file replaces vaht's of its name.
        let mut menus: Vec<String> = menus.iter().map(|menu| menu.menu.clone()).collect();
        for menu in &built_in {
            if !menus.contains(&menu.menu) {
                menus.push(menu.menu.clone());
            }
        }
        let reply = ask(Request::ConfigFiles {})?;
        let Reply::ConfigFiles {
            directory, styles, ..
        } = reply
        else {
            return Err(unexpected(&reply));
        };
        let reply = ask(Request::Workspaces {})?;
        let Reply::Workspaces { workspaces } = reply else {
            return Err(unexpected(&reply));
        };
        Ok(Update::Reading(Box::new(Reading {
            outputs,
            profiles,
            settings: SettingsNow {
                current_look,
                general_look: *general_look,
                current_wallpaper: *current_wallpaper,
                general_wallpaper: *general_wallpaper,
                is_look_unsaved: changed.iter().any(|key| {
                    key.first()
                        .is_some_and(|part| Look::KEYS.contains(&part.as_str()))
                }),
                is_wallpaper_unsaved: changed
                    .iter()
                    .any(|key| key.first().is_some_and(|part| part == "wallpaper")),
                current_interface: *current_interface,
                general_interface: *general_interface,
                is_interface_unsaved: changed.iter().any(|key| interface::is_interface(key)),
            },
            styles,
            workspaces,
            directory: PathBuf::from(directory),
            sinks: Pactl.sinks().map_err(|error| format!("{error:#}")),
            buttons,
            built_in_buttons,
            menus,
        })))
    }
}

impl VahtLink {
    /// Returns the next update, waiting until `deadline` for one.
    pub(super) fn wait(&self, deadline: Instant) -> Option<Update> {
        let remaining = deadline.saturating_duration_since(Instant::now());
        self.updates.recv_timeout(remaining).ok()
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
