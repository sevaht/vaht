//! The Menus window's line to vaht, served on the main loop so that the
//! window never waits.

use std::ffi::OsStr;
use std::path::PathBuf;

use gtk::{gio, glib};
use vaht_ipc::{
    ClientError, ConfigFile, ConfigState, Event, EventKind, MenuChoice, MenuEdit,
    MenuImportPreview, MenuListing, MenuOpening, Reply, Request,
};

use crate::connection::Connection;
use crate::editing::link::{Heard, Line, Service, change, completions, problems, refusal};

/// What the window asks of vaht.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Read the menus again.
    Reload,
    /// Make these edits in place, all or none.
    Edit(Vec<MenuEdit>),
    /// Write the changes made in place into their files.
    Save,
    /// Drop the changes made to the menus.
    Revert,
    /// Say what could finish the last word of this command line.
    Complete(String),
    /// Read a Fluxbox menu file and say what importing it would add.
    PreviewImport {
        /// The file; the default one if empty.
        file: String,
        /// What the top menu is to be called.
        name: String,
    },
}

/// What vaht said of the menus.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    /// The menus the file defines.
    pub menus: Vec<MenuListing>,
    /// vaht's own menus.
    pub built_in: Vec<MenuListing>,
    /// The lists an item may generate.
    pub generators: Vec<MenuChoice>,
    /// The window states an item may toggle.
    pub toggles: Vec<MenuChoice>,
    /// The menu each menu action opens.
    pub opens: Vec<MenuOpening>,
    /// Whether there are changes not written.
    pub is_changed: bool,
    /// What vaht could not use of its configuration files and left out.
    pub problems: Vec<String>,
}

/// What vaht told the window.
#[derive(Debug, Clone, PartialEq)]
pub enum Update {
    /// The menus now.
    Reading(Box<Reading>),
    /// The edits were made.
    Edited,
    /// An edit, save or revert was refused, for this reason.
    Refused(String),
    /// What could finish a command line.
    Completions {
        /// The line asked about.
        line: String,
        /// The words.
        names: Vec<String>,
    },
    /// What importing a Fluxbox menu file would add, or why it cannot be
    /// read.
    ImportPreview(Result<MenuImportPreview, String>),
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
pub struct VahtLink(Line<MenusService>);

impl VahtLink {
    /// Connects to the vaht this runs under, and has `wake` called whenever
    /// an update arrives.
    ///
    /// # Errors
    ///
    /// Returns why vaht cannot be reached.
    pub fn connect(wake: impl Fn() + 'static) -> Result<Self, ClientError> {
        Line::connect(MenusService, wake).map(Self)
    }
}

/// What the Menus window's line does.
#[derive(Debug)]
pub(crate) struct MenusService;

impl Service for MenusService {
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
            Command::Reload => None,
            Command::Edit(edits) => Some(Request::MenusEdit {
                edits: edits.clone(),
            }),
            Command::Save => Some(Request::ConfigSave { file: None }),
            Command::Revert => Some(Request::ConfigRevert {
                file: Some(ConfigFile::Menus),
            }),
            Command::PreviewImport { file, name } => {
                return vec![Update::ImportPreview(preview_import(file, name).await)];
            }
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

/// Has `vaht import fluxbox-menu --preview` read the menu file `file` (the
/// default one if empty), as the command line would.
async fn preview_import(file: &str, name: &str) -> Result<MenuImportPreview, String> {
    let program = vaht_program();
    let mut arguments: Vec<&OsStr> = vec![
        program.as_os_str(),
        OsStr::new("import"),
        OsStr::new("fluxbox-menu"),
        OsStr::new("--preview"),
        OsStr::new("--name"),
        OsStr::new(name),
    ];
    if !file.trim().is_empty() {
        arguments.push(OsStr::new(file.trim()));
    }
    #[expect(
        clippy::disallowed_methods,
        reason = "it ends by itself once it has read the file"
    )]
    let process = gio::Subprocess::newv(
        &arguments,
        gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_PIPE,
    )
    .map_err(|error| format!("vaht cannot be run: {error}"))?;
    let (output, said) = process
        .communicate_future(None)
        .await
        .map_err(|error| format!("vaht cannot be run: {error}"))?;
    let bytes =
        |output: Option<glib::Bytes>| output.map(|bytes| bytes.to_vec()).unwrap_or_default();
    if !process.is_successful() {
        let said = String::from_utf8_lossy(&bytes(said)).into_owned();
        return Err(said.trim().trim_start_matches("error: ").to_owned());
    }
    serde_json::from_slice(&bytes(output))
        .map_err(|error| format!("vaht said something else than a preview: {error}"))
}

/// Returns the `vaht` program: the one beside this, else the one found on
/// the path.
fn vaht_program() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|own| own.parent().map(|directory| directory.join("vaht")))
        .filter(|program| program.exists())
        .unwrap_or_else(|| PathBuf::from("vaht"))
}

/// Reads the menus and the configuration's problems.
async fn read(connection: &Connection) -> Result<Update, String> {
    let reply = connection
        .request(&Request::MenusRead {})
        .await
        .map_err(|error| error.to_string())?;
    let Reply::Menus {
        menus,
        built_in,
        generators,
        toggles,
        opens,
        state,
        ..
    } = reply
    else {
        return Err(refusal(&reply));
    };
    Ok(Update::Reading(Box::new(Reading {
        menus,
        built_in,
        generators,
        toggles,
        opens,
        is_changed: state == ConfigState::Changed,
        problems: problems(connection).await?,
    })))
}

impl Link for VahtLink {
    fn send(&self, command: Command) {
        self.0.send(command);
    }

    fn receive(&self) -> Option<Update> {
        self.0.receive()
    }
}
