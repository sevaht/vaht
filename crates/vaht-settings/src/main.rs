//! `vaht-gui`: vaht's windows in one program, so the toolkit they share is
//! linked once. It is installed under the name of each window, and is the
//! window its name says (as `BusyBox` is the tool its name says):
//!
//! - `vaht-settings`: the settings window of a running vaht;
//! - `vaht-outputs`: its Outputs window;
//! - `vaht-dialog`: its run, command and title dialogs.
//!
//! vaht starts it by that name too, with `vaht-gui` as the file to run.

use std::ffi::OsStr;
use std::path::Path;
use std::process::ExitCode;

use vaht_settings::entry;

mod programs;

use programs::{dialog, outputs, settings};

fn main() -> ExitCode {
    let invoked = std::env::args_os().next();
    let name = invoked
        .as_deref()
        .and_then(|path| Path::new(path).file_name())
        .and_then(OsStr::to_str);
    match name {
        Some("vaht-settings") => settings::main(),
        Some("vaht-outputs") => outputs::main(),
        Some("vaht-dialog") => dialog::main(),
        other => {
            let called = other.unwrap_or("an unreadable name").to_owned();
            entry::run("vaht-gui", || {
                anyhow::bail!(
                    "vaht-gui is run by the name of the window it shows: vaht-settings, \
                     vaht-outputs or vaht-dialog, not {called}"
                )
            })
        }
    }
}
