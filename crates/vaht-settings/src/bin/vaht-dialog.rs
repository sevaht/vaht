//! `vaht-dialog`: one of vaht's dialogs, a window with a line to type in.
//! vaht starts it for the `run-dialog`, `command-dialog`,
//! `save-profile-dialog` and `set-title-dialog` actions.
//!
//! It lives in this crate, not in `vaht-dialog`, because the window is drawn
//! with the toolkit this crate has; the `vaht-dialog` library stays free of it.

use std::process::ExitCode;

use clap::{Parser as _, Subcommand};
use vaht_dialog::{CommandDialog, LineDialog, ProfileDialog, RunDialog, TitleDialog};
use vaht_ipc::{Client, Reply, Request};
use vaht_settings::dialog::DialogApp;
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
    /// Saves the outputs as a profile, named by what is typed.
    Profile,
    /// Sets the title of a window to what is typed.
    Title {
        /// The window's id.
        #[arg(long)]
        window: u64,
    },
}

fn main() -> ExitCode {
    let arguments = Arguments::parse();
    entry::install_tracing();
    entry::finish(
        "vaht-dialog",
        dialog(&arguments.dialog).and_then(DialogApp::run),
    )
}

/// Returns the dialog `kind` names.
fn dialog(kind: &DialogKind) -> anyhow::Result<Box<dyn LineDialog>> {
    Ok(match kind {
        DialogKind::Run => Box::new(RunDialog::new()),
        DialogKind::Command => Box::new(CommandDialog::new()),
        DialogKind::Profile => Box::new(ProfileDialog::new()),
        DialogKind::Title { window } => Box::new(TitleDialog::new(*window, &title_of(*window)?)),
    })
}

/// Returns the title of the window `window` (by id), asking vaht.
fn title_of(window: u64) -> anyhow::Result<String> {
    let reply = Client::connect_from_environment()?.request(&Request::Windows {})?;
    let Reply::Windows { windows } = reply else {
        anyhow::bail!("vaht did not list its windows: {reply:?}");
    };
    windows
        .into_iter()
        .find(|listed| listed.id == window)
        .map(|listed| listed.title)
        .ok_or_else(|| anyhow::anyhow!("there is no window {window}"))
}
