//! Carrying out vaht commands for a dialog: over IPC, or anything a test
//! puts in its place.

use vaht_ipc::{Client, ClientError, Reply, Request, Target};

/// Carries out vaht commands.
pub trait Commander {
    /// Runs `command`, written as a binding writes one, on `window` (by
    /// id), or the focused window when none.
    ///
    /// # Errors
    ///
    /// Returns whether vaht refused the command, or could not be asked.
    fn run(&mut self, command: &str, window: Option<u64>) -> Result<(), CommandError>;

    /// Returns the words that could finish the last word of `_line`, a command
    /// being typed.
    ///
    /// None if vaht cannot be asked, and none from a commander that does not
    /// complete.
    fn complete(&mut self, _line: &str) -> Vec<String> {
        Vec::new()
    }
}

/// Why a command was not carried out.
#[derive(Debug, thiserror::Error)]
pub enum CommandError {
    /// vaht refused it, saying why: an unknown action, say.
    #[error("vaht refused the command: {0}")]
    Refused(String),
    /// vaht could not be asked.
    #[error("could not ask vaht to run the command")]
    Unreachable(#[source] ClientError),
    /// vaht answered with something that is no answer to a command.
    #[error("vaht answered the command with {0}")]
    Unexpected(String),
}

/// Asks the vaht this program runs under, over IPC.
#[derive(Debug, Clone, Copy, Default)]
pub struct IpcCommander;

impl IpcCommander {
    /// Asks vaht `request`, and returns its reply.
    ///
    /// # Errors
    ///
    /// Returns why vaht could not be asked.
    fn ask(request: &Request) -> Result<Reply, CommandError> {
        Client::connect_from_environment()
            .and_then(|mut client| client.request(request))
            .map_err(CommandError::Unreachable)
    }
}

impl Commander for IpcCommander {
    fn run(&mut self, command: &str, window: Option<u64>) -> Result<(), CommandError> {
        let reply = Self::ask(&Request::Run {
            command: command.into(),
            on: window.map_or(Target::Focused, Target::Id),
        })?;
        match reply {
            Reply::Ran { .. } => Ok(()),
            Reply::Error { message, .. } => Err(CommandError::Refused(message)),
            other @ (Reply::Version { .. }
            | Reply::Done {}
            | Reply::Pointer { .. }
            | Reply::Diagnostics { .. }
            | Reply::Brightness { .. }
            | Reply::BackgroundWork { .. }
            | Reply::Status { .. }
            | Reply::Tray { .. }
            | Reply::InputDevices { .. }
            | Reply::DialogTheme { .. }
            | Reply::Style { .. }
            | Reply::WallpaperPreviews { .. }
            | Reply::FramePreview { .. }
            | Reply::Windows { .. }
            | Reply::Workspaces { .. }
            | Reply::Outputs { .. }
            | Reply::Profiles { .. }
            | Reply::Completions { .. }
            | Reply::LogFilter { .. }
            | Reply::Picked { .. }
            | Reply::ConfigFiles { .. }
            | Reply::StyleFiles { .. }
            | Reply::StyleFile { .. }
            | Reply::StyleOptions { .. }
            | Reply::ConfigSchema { .. }
            | Reply::ConfigRead { .. }
            | Reply::ConfigExport { .. }
            | Reply::ConfigChanges { .. }
            | Reply::Bindings { .. }
            | Reply::Rules { .. }
            | Reply::Menus { .. }
            | Reply::RuleSubject { .. }
            | Reply::Chord { .. }
            | Reply::PickedWindow { .. }) => Err(CommandError::Unexpected(format!("{other:?}"))),
        }
    }

    fn complete(&mut self, line: &str) -> Vec<String> {
        let request = Request::Complete {
            line: line.to_owned(),
        };
        // Anything else, Tab does nothing; Return still says what is wrong.
        if let Ok(Reply::Completions { names }) = Self::ask(&request) {
            names
        } else {
            Vec::new()
        }
    }
}
