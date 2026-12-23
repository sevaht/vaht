//! `vaht-rules`: the Window rules window of a running vaht.

use std::process::ExitCode;

use clap::Parser as _;
use vaht_settings::entry;
use vaht_settings::rules::RulesWindow;

/// Shows and changes what a running vaht does with particular windows.
#[derive(Debug, clap::Parser)]
#[command(version, about)]
struct Arguments;

/// Runs the Window rules window.
pub(crate) fn main() -> ExitCode {
    Arguments::parse();
    entry::run("vaht-rules", RulesWindow::run)
}
