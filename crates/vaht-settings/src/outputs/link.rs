//! The Output settings window's line to vaht and to the sound server.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Instant;

use gtk::{gdk, gio, glib};
use serde::de::DeserializeOwned;
use serde_json::Value;
use vaht_audio::{Backend as _, Pactl, Sink, SinkWatch};
use vaht_ipc::{
    ClientError, ComputerEdit, ConfigEdit, ConfigFile, ConfigPath, Event, EventKind,
    FramePreviewRequest, InterfaceVariantEdit, InterfaceVariants, OutputChange, OutputDescription,
    ProfileDescription, ProfileEdit, Reply, Request, StyleOptionChoice, StyleVariantEdit,
    StyleVariants, ThisComputer, WallpaperChoice, WallpaperPreview, WorkspaceDescription,
};
use vaht_settings_model::outputs::{OutlineNow, REVERT_AFTER_SECONDS, SettingsNow, VariantsNow};

use super::state::FramePicture;
use super::thumbnails::Pixels;
use crate::connection::Connection;
use crate::editing::link::{Heard, Line, Service, completions};
use crate::link::{self, carry_out, unexpected};

/// What the window asks to be done.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Read the outputs, profiles and sinks again.
    Reload,
    /// Try the profile of this name.
    Apply(String),
    /// Try this arrangement.
    Arrange(Vec<OutputChange>),
    /// Keep what was tried.
    Keep,
    /// Go back from what was tried.
    Revert,
    /// Change the profiles.
    Edit(Box<ProfileEdit>),
    /// Rename or remove a style variant.
    EditStyleVariant(StyleVariantEdit),
    /// Rename or remove an interface variant.
    EditInterfaceVariant(InterfaceVariantEdit),
    /// Change what this computer is called, or others in the profiles.
    EditComputer(ComputerEdit),
    /// Make the sink of this name the one that sounds.
    UseSink(String),
    /// Change the settings in place: the look, the wallpapers, the interface or
    /// the variants.
    EditSettings(Vec<ConfigEdit>),
    /// Find out the options of the style of this name.
    StyleOptions(String),
    /// Paint this window frame, to draw an output in.
    PaintFrame(Box<FramePreviewRequest>),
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
    /// What this computer is called.
    pub computer: ThisComputer,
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
            computer: ThisComputer::default(),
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
    /// The changes of the settings sent longest ago were made or refused; how
    /// things are then comes next.
    SettingsAnswered,
    /// What was asked to be tried was done, and waits to be kept.
    Tried,
    /// The options of the style of this name, each with its default chosen,
    /// or why the style cannot be read.
    StyleOptions(String, Result<Vec<StyleOptionChoice>, String>),
    /// The frame asked for, painted; none if it cannot be.
    Frame(Box<FramePreviewRequest>, Option<FramePicture>),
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

/// The real line: vaht's IPC socket and `pactl`.
#[derive(Debug)]
pub struct VahtLink {
    /// The line to vaht.
    line: Line<OutputsService>,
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
    pub fn connect(wake: impl Fn() + 'static) -> Result<Self, ClientError> {
        let line = Line::connect(OutputsService, wake)?;
        let heard = line.commands();
        let sinks = Pactl
            .watch_sinks(move || {
                // The window is closing if nothing takes it.
                let _is_closing = heard.unbounded_send(Command::Reload);
            })
            .inspect_err(|error| {
                tracing::warn!(error = %error, "audio devices are not followed");
            })
            .ok();
        Ok(Self {
            line,
            _sinks: sinks,
        })
    }

    /// Returns the next update, waiting until `deadline` for one.
    pub(super) fn wait(&self, deadline: Instant) -> Option<Update> {
        self.line.wait(deadline)
    }
}

/// What the Output settings window's line does.
#[derive(Debug)]
pub(crate) struct OutputsService;

impl Service for OutputsService {
    type Command = Command;
    type Update = Update;

    fn events(&self) -> Vec<EventKind> {
        vec![EventKind::Outputs, EventKind::Config, EventKind::Workspaces]
    }

    fn heard(&self, _event: Event) -> Heard<Command, Update> {
        Heard::Command(Command::Reload)
    }

    async fn opening(&self, connection: &Connection) -> Vec<Update> {
        vec![previews(connection).await, schema(connection).await]
    }

    async fn serve(&self, connection: &Connection, command: Command) -> Vec<Update> {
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
            Command::EditStyleVariant(edit) => Some(Request::EditStyleVariant { edit }),
            Command::EditInterfaceVariant(edit) => Some(Request::EditInterfaceVariant { edit }),
            Command::EditComputer(edit) => Some(Request::EditComputer { edit }),
            Command::UseSink(name) => {
                return off_the_main_loop(move || Pactl.set_default_sink(&name))
                    .await
                    .and_then(|result| result.map_err(|error| format!("{error:#}")))
                    .err()
                    .map(Update::Refused)
                    .into_iter()
                    .collect();
            }
            Command::EditSettings(edits) => {
                let mut updates = vec![Update::SettingsAnswered];
                updates.extend(serve_settings(connection, &link::Command::Edit(edits)).await);
                return updates;
            }
            Command::Complete(line) => {
                return completions(connection, &line)
                    .await
                    .map(|names| Update::Completions { line, names })
                    .into_iter()
                    .collect();
            }
            Command::SaveSettings => {
                return serve_settings(connection, &link::Command::Save).await;
            }
            Command::StyleOptions(style) => return vec![style_options(connection, style).await],
            Command::PaintFrame(asked) => {
                let picture = painted_frame(connection, &asked)
                    .await
                    .inspect_err(|error| tracing::debug!(error, "a frame cannot be shown"))
                    .ok();
                return vec![Update::Frame(asked, picture)];
            }
            Command::RevertSettings => {
                return serve_settings(connection, &link::Command::Revert).await;
            }
        };
        let mut updates = Vec::new();
        if let Some(request) = request {
            match connection.request(&request).await {
                Ok(Reply::Done {}) if is_tried => updates.push(Update::Tried),
                Ok(Reply::Done {}) => {}
                Ok(Reply::Error { message, .. }) => updates.push(Update::Refused(message)),
                Ok(other) => updates.push(Update::Disconnected(unexpected(&other))),
                Err(error) => updates.push(Update::Disconnected(error.to_string())),
            }
        }
        updates.push(read(connection).await.unwrap_or_else(Update::Disconnected));
        updates
    }
}

/// Runs `work`, which waits on a program or a file, on GIO's threads for
/// such work, so the window does not wait; returns what it returns.
///
/// # Errors
///
/// Returns why it did not run to its end.
async fn off_the_main_loop<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    gio::spawn_blocking(work)
        .await
        .map_err(|_panic| "the work stopped part way".to_owned())
}

/// Asks for the wallpapers vaht has painted; without them the window paints
/// its own.
async fn previews(connection: &Connection) -> Update {
    let previews = match connection.request(&Request::WallpaperPreviews {}).await {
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
    let read =
        off_the_main_loop(move || previews.into_iter().filter_map(preview).collect::<Vec<_>>())
            .await;
    Update::Previews(read.unwrap_or_default())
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
async fn schema(connection: &Connection) -> Update {
    match connection
        .request(&Request::ConfigSchema {
            file: ConfigFile::Settings,
        })
        .await
    {
        Ok(Reply::ConfigSchema { schema }) => Update::Schema(schema),
        Ok(Reply::Error { message, .. }) => Update::Refused(message),
        Ok(other) => Update::Disconnected(unexpected(&other)),
        Err(error) => Update::Disconnected(error.to_string()),
    }
}

/// Asks for the options of the style `style`, none of them chosen.
async fn style_options(connection: &Connection, style: String) -> Update {
    let request = Request::StyleOptions {
        style: Some(style.clone()),
        style_options: BTreeMap::new(),
    };
    let options = match connection.request(&request).await {
        Ok(Reply::StyleOptions { style_options }) => Ok(style_options),
        Ok(Reply::Error { message, .. }) => Err(message),
        Ok(other) => Err(unexpected(&other)),
        Err(error) => Err(error.to_string()),
    };
    Update::StyleOptions(style, options)
}

/// Has vaht paint the frame `asked` for, and reads it.
///
/// Or returns why it cannot be had.
async fn painted_frame(
    connection: &Connection,
    asked: &FramePreviewRequest,
) -> Result<FramePicture, String> {
    let request = Request::FramePreview(asked.clone());
    let (path, content, complete_size) = match connection.request(&request).await {
        Ok(Reply::FramePreview {
            path,
            content,
            complete_size,
        }) => (path, content, complete_size),
        Ok(Reply::Error { message, .. }) => return Err(message),
        Ok(other) => return Err(unexpected(&other)),
        Err(error) => return Err(error.to_string()),
    };
    let texture = off_the_main_loop(move || {
        let png = std::fs::read(&path).map_err(|error| error.to_string())?;
        gdk::Texture::from_bytes(&glib::Bytes::from_owned(png)).map_err(|error| error.to_string())
    })
    .await??;
    Ok(FramePicture {
        texture,
        size: asked.size,
        content,
        complete_size,
    })
}

/// Carries out `command`, a change of the settings, and returns what the
/// window should be told.
async fn serve_settings(connection: &Connection, command: &link::Command) -> Vec<Update> {
    let mut updates = Vec::new();
    if let Err(message) = carry_out(connection, command).await {
        updates.push(Update::Refused(message));
    }
    updates.push(read(connection).await.unwrap_or_else(Update::Disconnected));
    updates
}

/// Reads the outputs, profiles, wallpapers, workspaces and sinks.
async fn read(connection: &Connection) -> Result<Update, String> {
    let ask = async |request| {
        connection
            .request(&request)
            .await
            .map_err(|error| error.to_string())
    };
    let reply = ask(Request::Outputs {}).await?;
    let Reply::Outputs { outputs, .. } = reply else {
        return Err(unexpected(&reply));
    };
    let reply = ask(Request::Profiles {}).await?;
    let Reply::Profiles {
        profiles,
        computer,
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
        path: None,
    })
    .await?;
    let Reply::ConfigRead {
        changed,
        value,
        defaults,
        ..
    } = reply
    else {
        return Err(unexpected(&reply));
    };
    let (buttons, built_in_buttons) = (buttons_at(&value), buttons_at(&defaults));
    let menus = menu_names(connection).await?;
    let reply = ask(Request::ConfigFiles {}).await?;
    let Reply::ConfigFiles {
        directory, styles, ..
    } = reply
    else {
        return Err(unexpected(&reply));
    };
    let reply = ask(Request::Workspaces {}).await?;
    let Reply::Workspaces { workspaces } = reply else {
        return Err(unexpected(&reply));
    };
    let sinks = off_the_main_loop(|| Pactl.sinks())
        .await
        .and_then(|sinks| sinks.map_err(|error| format!("{error:#}")));
    Ok(Update::Reading(Box::new(Reading {
        outputs,
        profiles,
        computer,
        settings: SettingsNow {
            current_look,
            general_look: *general_look,
            current_wallpaper: *current_wallpaper,
            general_wallpaper: *general_wallpaper,
            style_variants: VariantsNow {
                all: variants_at(&value, StyleVariants::KEY),
                is_unsaved: changed.iter().any(ConfigPath::is_of_style_variant),
            },
            is_look_unsaved: changed.iter().any(ConfigPath::is_of_look),
            is_wallpaper_unsaved: changed.iter().any(ConfigPath::is_of_wallpaper),
            current_interface: *current_interface,
            general_interface: *general_interface,
            interface_variants: VariantsNow {
                all: variants_at(&value, InterfaceVariants::KEY),
                is_unsaved: changed.iter().any(ConfigPath::is_of_interface_variant),
            },
            is_interface_unsaved: changed.iter().any(ConfigPath::is_of_interface),
            outline: OutlineNow {
                is_on: value
                    .pointer("/outputs_picture/outline_selected")
                    .and_then(Value::as_bool)
                    .unwrap_or_default(),
                is_unsaved: changed
                    .iter()
                    .any(|path| path.is_within(&ConfigPath::of_static(&["outputs_picture"]))),
            },
        },
        styles,
        workspaces,
        directory: PathBuf::from(directory),
        sinks,
        buttons,
        built_in_buttons,
        menus,
    })))
}

/// Returns the variants `settings` have at `key`; none, said in the log, if they
/// cannot be read.
fn variants_at<Variants: Default + DeserializeOwned>(settings: &Value, key: &str) -> Variants {
    settings
        .get(key)
        .cloned()
        .map_or_else(|| Ok(Variants::default()), serde_json::from_value)
        .unwrap_or_else(|error| {
            tracing::warn!(%error, key, "the variants cannot be read");
            Variants::default()
        })
}

/// Returns the taskbar buttons `settings` describe, by name.
fn buttons_at(settings: &Value) -> BTreeMap<String, Value> {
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
}

/// Returns the names of the menus there are: the file's, then vaht's own
/// that the file does not replace.
async fn menu_names(connection: &Connection) -> Result<Vec<String>, String> {
    let reply = connection
        .request(&Request::MenusRead {})
        .await
        .map_err(|error| error.to_string())?;
    let Reply::Menus {
        menus, built_in, ..
    } = reply
    else {
        return Err(unexpected(&reply));
    };
    // A menu in the file replaces vaht's of its name.
    let mut names: Vec<String> = menus.iter().map(|menu| menu.menu.clone()).collect();
    for menu in &built_in {
        if !names.contains(&menu.menu) {
            names.push(menu.menu.clone());
        }
    }
    Ok(names)
}

impl Link for VahtLink {
    fn send(&self, command: Command) {
        self.line.send(command);
    }

    fn receive(&self) -> Option<Update> {
        self.line.receive()
    }
}
