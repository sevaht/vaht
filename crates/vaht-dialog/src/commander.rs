//! Carrying out vaht commands for a dialog: over IPC, or anything a test
//! puts in its place.

use vaht_ipc::{Client, Reply, Request};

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
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CommandError {
    /// vaht refused it, saying why: an unknown action, say.
    #[error("{0}")]
    Refused(String),
    /// vaht could not be asked.
    #[error("{0}")]
    Unreachable(String),
}

/// Asks the vaht this program runs under, over IPC.
#[derive(Debug, Clone, Copy, Default)]
pub struct IpcCommander;

impl IpcCommander {
    /// Asks vaht `request`, and returns its reply.
    ///
    /// # Errors
    ///
    /// Returns why vaht could not be asked, with the causes.
    fn ask(request: &Request) -> Result<Reply, CommandError> {
        Client::connect_from_environment()
            .and_then(|mut client| client.request(request))
            .map_err(|error| {
                // The causes, as `{:#}` would show them.
                let mut message = error.to_string();
                let mut source = std::error::Error::source(&error);
                while let Some(cause) = source {
                    message.push_str(": ");
                    message.push_str(&cause.to_string());
                    source = cause.source();
                }
                CommandError::Unreachable(message)
            })
    }
}

impl Commander for IpcCommander {
    fn run(&mut self, command: &str, window: Option<u64>) -> Result<(), CommandError> {
        let reply = Self::ask(&Request::Run {
            command: command.to_owned(),
            window,
        })?;
        match reply {
            Reply::Done {} => Ok(()),
            Reply::Error { message } => Err(CommandError::Refused(message)),
            other @ (Reply::Version { .. }
            | Reply::Diagnostics { .. }
            | Reply::Brightness { .. }
            | Reply::BackgroundWork { .. }
            | Reply::DialogAppearance { .. }
            | Reply::Style { .. }
            | Reply::WallpaperPreviews { .. }
            | Reply::Windows { .. }
            | Reply::Workspaces { .. }
            | Reply::Outputs { .. }
            | Reply::Profiles { .. }
            | Reply::Completions { .. }
            | Reply::LogFilter { .. }
            | Reply::Picked { .. }
            | Reply::ConfigFiles { .. }
            | Reply::StyleOptions { .. }
            | Reply::ConfigSchema { .. }
            | Reply::ConfigRead { .. }
            | Reply::Bindings { .. }
            | Reply::Rules { .. }
            | Reply::Menus { .. }
            | Reply::RuleSubject { .. }
            | Reply::Chord { .. }
            | Reply::PickedWindow { .. }) => Err(CommandError::Unreachable(format!(
                "vaht answered something else: {other:?}"
            ))),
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
