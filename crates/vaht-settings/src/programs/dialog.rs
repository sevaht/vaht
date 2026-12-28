//! `vaht-dialog`: one of vaht's dialogs, a window with a line to type in.
//!
//! vaht starts it for the `run-dialog`, `command-dialog` and
//! `set-title-dialog` actions.
//!
//! It lives in this crate, not in `vaht-dialog`, because the window is drawn
//! with GTK, as this crate's windows are; the `vaht-dialog` library stays free
//! of it.

use std::process::ExitCode;

use clap::{Parser as _, Subcommand};
use vaht_dialog::{CommandDialog, Dialog, RunDialog, TitleDialog};
use vaht_ipc::{Client, Reply, Request};
use vaht_settings::dialog::DialogWindow;
use vaht_settings::entry;

/// One of vaht's dialogs.
#[derive(Debug, clap::Parser)]
#[command(version, about)]
struct Arguments {
    /// Which dialog to show.
    #[command(subcommand)]
    dialog: DialogKind,
}

/// The dialogs there are.
#[derive(Debug, Subcommand)]
enum DialogKind {
    /// Runs a program, from a command line typed.
    Run,
    /// Runs a vaht command typed.
    Command,
    /// Sets the title of a window to what is typed.
    Title {
        /// The window's id.
        #[arg(long)]
        window: u64,
    },
}

/// Runs the dialog the command line names.
pub(crate) fn main() -> ExitCode {
    let arguments = Arguments::parse();
    entry::run("vaht-dialog", || {
        dialog(&arguments.dialog).and_then(DialogWindow::run)
    })
}

/// Returns the dialog `kind` names.
fn dialog(kind: &DialogKind) -> anyhow::Result<Dialog> {
    Ok(match kind {
        DialogKind::Run => RunDialog::new().into(),
        DialogKind::Command => CommandDialog::new().into(),
        DialogKind::Title { window } => TitleDialog::new(*window, &title_of(*window)?).into(),
    })
}

/// Returns the title of the window `window` (by id), asking vaht.
fn title_of(window: u64) -> anyhow::Result<String> {
    let reply =
        Client::connect_from_environment()?.request(&Request::Windows { matching: None })?;
    let Reply::Windows { windows } = reply else {
        anyhow::bail!("vaht did not list its windows: {reply:?}");
    };
    windows
        .into_iter()
        .find(|listed| listed.id == window)
        .map(|listed| listed.title)
        .ok_or_else(|| anyhow::anyhow!("there is no window {window}"))
}
