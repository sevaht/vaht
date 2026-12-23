//! `vaht-bindings`: the Bindings window of a running vaht.

use std::process::ExitCode;

use clap::Parser as _;
use vaht_settings::bindings::BindingsWindow;
use vaht_settings::entry;

/// Shows and changes what the keys and mouse buttons of a running vaht do.
#[derive(Debug, clap::Parser)]
#[command(version, about)]
struct Arguments;

/// Runs the Bindings window.
pub(crate) fn main() -> ExitCode {
    Arguments::parse();
    entry::run("vaht-bindings", BindingsWindow::run)
}
