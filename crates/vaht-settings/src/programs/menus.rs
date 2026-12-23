//! `vaht-menus`: the Menus window of a running vaht.

use std::process::ExitCode;

use clap::Parser as _;
use vaht_settings::entry;
use vaht_settings::menus::MenusWindow;

/// Shows and changes the menus of a running vaht.
///
/// That is the root menu, the window menu and any others, and the buttons that
/// open them.
#[derive(Debug, clap::Parser)]
#[command(version, about)]
struct Arguments;

/// Runs the Menus window.
pub(crate) fn main() -> ExitCode {
    Arguments::parse();
    entry::run("vaht-menus", MenusWindow::run)
}
