//! `vaht-dialog`: one of vaht's dialogs, a window with a line to type in.
//!
//! vaht starts it for the `run-dialog`, `command-dialog` and
//! `set-title-dialog` actions: once, as `vaht-dialog serve`, which keeps
//! running and shows the dialog each line it is sent names, so a dialog
//! shows without GTK starting first; or for one dialog, named on its command
//! line, if that one cannot be had.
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
    /// Keeps running, and shows the dialog each line of standard input
    /// names (`run`, `command`, `title --window <id>`) until it ends.
    Serve,
}

/// Runs the dialog the command line names.
pub(crate) fn main() -> ExitCode {
    let arguments = Arguments::parse();
    entry::run("vaht-dialog", || match &arguments.dialog {
        DialogKind::Serve => DialogWindow::serve(served),
        kind @ (DialogKind::Run | DialogKind::Command | DialogKind::Title { .. }) => {
            dialog(kind).and_then(DialogWindow::run)
        }
    })
}

/// Returns the dialog `kind` names.
fn dialog(kind: &DialogKind) -> anyhow::Result<Dialog> {
    Ok(match kind {
        DialogKind::Run => RunDialog::new().into(),
        DialogKind::Command => CommandDialog::new().into(),
        DialogKind::Title { window } => TitleDialog::new(*window, &title_of(*window)?).into(),
        DialogKind::Serve => anyhow::bail!("a dialog served is not another server"),
    })
}

/// Returns the dialog a line sent to `vaht-dialog serve` names: its command
/// line without the program's name.
fn served(line: &str) -> anyhow::Result<Dialog> {
    let arguments =
        Arguments::try_parse_from(std::iter::once("vaht-dialog").chain(line.split_whitespace()))?;
    dialog(&arguments.dialog)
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
