//! `vaht-audio`: cycles the default audio sink, and sets it for a display
//! profile; see the library's documentation.

use std::process::ExitCode;

use clap::Parser as _;
use vaht_audio::{Arguments, Pactl, run, terminal};

fn main() -> ExitCode {
    match run::run(&Arguments::parse(), &Pactl) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            terminal::say(&format!("{error:#}"));
            ExitCode::FAILURE
        }
    }
}
