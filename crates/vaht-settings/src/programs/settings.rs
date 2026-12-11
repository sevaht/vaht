//! `vaht-settings`: the settings window of a running vaht.

use std::process::ExitCode;

use clap::Parser as _;
use vaht_settings::app::SettingsApp;
use vaht_settings::entry;

/// The settings window of a running vaht.
#[derive(Debug, clap::Parser)]
#[command(version, about)]
struct Arguments;

/// Runs the settings window.
pub(crate) fn main() -> ExitCode {
    Arguments::parse();
    entry::run("vaht-settings", SettingsApp::run)
}
