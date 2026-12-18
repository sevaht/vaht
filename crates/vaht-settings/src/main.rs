//! `vaht-gui`: vaht's windows in one program, so the toolkit they share is
//! linked once. It is installed under the name of each window, and is the
//! window its name says (as `BusyBox` is the tool its name says):
//!
//! - `vaht-settings`: the Global settings window of a running vaht;
//! - `vaht-outputs`: its Output settings window;
//! - `vaht-bindings`: its Bindings window;
//! - `vaht-rules`: its Window rules window;
//! - `vaht-dialog`: its run, command and title dialogs.
//!
//! vaht starts it by the name of its link when that is installed, and by
//! `vaht-gui` (with the name as the command's first word) when it is not. Either
//! way the process takes the window's name, so `pkill vaht-outputs` finds it.

use std::ffi::{CString, OsStr};
use std::io::Write as _;
use std::path::Path;
use std::process::ExitCode;

use vaht_settings::entry;

mod programs;

use programs::{bindings, dialog, menus, outputs, rules, settings};

/// Gives the process `name` as its short name, which `ps`, `top` and `pkill`
/// match.
///
/// It is otherwise the file that was run, which may be `vaht-gui`. Only a
/// label: a name that cannot be set leaves the process as it was.
fn name_process(name: &str) {
    if let Ok(name) = CString::new(name)
        && let Err(error) = nix::sys::prctl::set_name(&name)
    {
        // Logging is not set up yet, so standard error is where it goes.
        let _ = writeln!(
            std::io::stderr(),
            "vaht-gui: the process is not renamed: {error}"
        );
    }
}

fn main() -> ExitCode {
    let invoked = std::env::args_os().next();
    let name = invoked
        .as_deref()
        .and_then(|path| Path::new(path).file_name())
        .and_then(OsStr::to_str);
    if let Some(name) = name {
        name_process(name);
    }
    match name {
        Some("vaht-settings") => settings::main(),
        Some("vaht-outputs") => outputs::main(),
        Some("vaht-bindings") => bindings::main(),
        Some("vaht-rules") => rules::main(),
        Some("vaht-menus") => menus::main(),
        Some("vaht-dialog") => dialog::main(),
        other => {
            let called = other.unwrap_or("an unreadable name").to_owned();
            entry::run("vaht-gui", || {
                anyhow::bail!(
                    "vaht-gui is run by the name of the window it shows: vaht-settings, \
                     vaht-outputs, vaht-bindings, vaht-rules, vaht-menus or vaht-dialog, not \
                     {called}"
                )
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_process_is_known_by_the_name_of_its_window() {
        // On its own thread, so the test runner's names are left alone.
        std::thread::spawn(|| {
            name_process("vaht-outputs");
            let name = std::fs::read_to_string("/proc/thread-self/comm").expect("a name");
            assert_eq!(name.trim_end(), "vaht-outputs");
        })
        .join()
        .expect("the thread ended");
    }
}
