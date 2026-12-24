//! vaht's text dialogs: ordinary Wayland windows with a line to edit, such
//! as the run dialog.
//!
//! A dialog is a client like any other (01 §2): vaht frames it, focuses
//! it, lists it on the taskbar, and applies rules to it. It acts through
//! vaht's IPC, so what it runs starts from vaht itself, with vaht's
//! environment, and vaht reaps it.
//!
//! [`LineDialog`] is what a dialog is: a line, and what its keys do.
//! [`RunDialog`] runs a program, [`CommandDialog`] a vaht command, and
//! [`TitleDialog`] retitles a window; each asks vaht through a
//! [`Commander`]. The window (GTK, in `vaht-settings`) draws the field and
//! edits its text.

use std::io;
use std::path::PathBuf;

mod command;
mod commander;
mod dialog;
mod history;
mod key;
mod line;
mod prompt;
mod run;
mod tab;
mod title;

pub use command::CommandDialog;
pub use commander::{CommandError, Commander, IpcCommander};
pub use dialog::Dialog;
pub use key::EditKey;
pub use run::RunDialog;
pub use title::TitleDialog;

/// A dialog: a line of text, with what Return, Escape, Tab, Up and Down do.
/// The window it is in edits the text itself and tells the dialog.
pub trait LineDialog {
    /// Returns the window's title, which may change after a key.
    fn title(&self) -> &str;

    /// Returns the window's application id, which rules match.
    fn app_id(&self) -> &str;

    /// Returns the line.
    fn text(&self) -> &str;

    /// Returns the cursor, as a byte offset into the line.
    fn cursor(&self) -> usize;

    /// Takes the line as the user's field has it now, the cursor at the byte
    /// offset `cursor`. Telling a dialog what it already has changes nothing.
    fn edit(&mut self, text: &str, cursor: usize);

    /// Does what `key` asks.
    ///
    /// # Errors
    ///
    /// Returns why the dialog could not do what was asked; the dialog then
    /// closes, and the window's program reports the error.
    fn press(&mut self, key: EditKey) -> Result<Outcome, DialogError>;
}

/// Why a dialog could not do what a key asked.
#[derive(Debug, thiserror::Error)]
pub enum DialogError {
    /// vaht could not run what the dialog asked.
    #[error(transparent)]
    Command(#[from] CommandError),
    /// The line was run, and its history could not be kept.
    #[error("could not save the history to {}", path.display())]
    History {
        /// The history's file.
        path: PathBuf,
        /// Why it could not be written.
        #[source]
        source: io::Error,
    },
}

/// Whether a dialog stays open after a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// It stays open.
    Open,
    /// It is done, and closes.
    Close,
}
