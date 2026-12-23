//! `vaht-outputs`: the outputs and output profiles of a running vaht.

use std::process::ExitCode;

use clap::Parser as _;
use vaht_settings::entry;
use vaht_settings::outputs::OutputsWindow;

/// Arranges the outputs of a running vaht and manages its output profiles.
#[derive(Debug, clap::Parser)]
#[command(version, about)]
struct Arguments;

/// Runs the Output settings window.
pub(crate) fn main() -> ExitCode {
    Arguments::parse();
    entry::run("vaht-outputs", OutputsWindow::run)
}
