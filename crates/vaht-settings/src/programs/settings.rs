//! `vaht-settings`: the Global settings window of a running vaht.

use std::process::ExitCode;

use clap::Parser as _;
use vaht_settings::entry;
use vaht_settings::settings::SettingsWindow;

/// The Global settings window of a running vaht.
#[derive(Debug, clap::Parser)]
#[command(version, about)]
struct Arguments;

/// Runs the Global settings window.
pub(crate) fn main() -> ExitCode {
    Arguments::parse();
    entry::run("vaht-settings", SettingsWindow::run)
}
