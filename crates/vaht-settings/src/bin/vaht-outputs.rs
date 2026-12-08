//! `vaht-outputs`: the monitors and output profiles of a running vaht.

use std::process::ExitCode;

use clap::Parser as _;
use vaht_settings::entry;
use vaht_settings::outputs::OutputsApp;

/// Arranges the monitors of a running vaht and manages its output profiles.
#[derive(Debug, clap::Parser)]
#[command(version, about)]
struct Arguments;

fn main() -> ExitCode {
    Arguments::parse();
    entry::install_tracing();
    entry::finish("vaht-outputs", OutputsApp::run())
}
