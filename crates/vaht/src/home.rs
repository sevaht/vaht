//! The compositor runs in the user's home directory, wherever it was started
//! from.
//!
//! Programs it starts open there, as they do from a login screen.

use std::os::unix::process::CommandExt as _;
use std::path::PathBuf;
use std::process::Command;
use std::{env, io};

/// Replaces this process with the same program and arguments run from `$HOME`,
/// unless it is there already.
///
/// `$PWD` names it.
///
/// What starting vaht from home would have done. Call it before anything else
/// has started.
///
/// Returns only if there is nothing to do: without a usable home directory
/// vaht stays where it is.
///
/// # Errors
///
/// Returns why the program cannot be run again.
#[expect(
    clippy::disallowed_methods,
    reason = "vaht itself, run again before there is a launcher or anything to launch"
)]
pub fn start_in_home() -> io::Result<()> {
    let Some(home) = env::var_os("HOME").map(PathBuf::from) else {
        return Ok(());
    };
    // The same directory by another path (a link) is being there already.
    let Ok(resolved) = home.canonicalize() else {
        return Ok(());
    };
    if !resolved.is_dir() || env::current_dir().is_ok_and(|current| current == resolved) {
        return Ok(());
    }
    let mut arguments = env::args_os();
    let mut again = Command::new(env::current_exe()?);
    if let Some(name) = arguments.next() {
        again.arg0(name);
    }
    Err(again
        .args(arguments)
        .current_dir(&home)
        .env("PWD", &home)
        .exec())
}
