//! `vaht-wallpaper`: the wallpapers of a running vaht.

use std::process::ExitCode;

use clap::Parser as _;
use vaht_settings::entry;
use vaht_settings::wallpaper::WallpaperApp;

/// Chooses the wallpaper of each output and workspace of a running vaht.
#[derive(Debug, clap::Parser)]
#[command(version, about)]
struct Arguments;

fn main() -> ExitCode {
    Arguments::parse();
    entry::run("vaht-wallpaper", WallpaperApp::run)
}
