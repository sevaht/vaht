//! The compositor runs in the user's home directory, wherever it was started
//! from.
//!
//! Programs it starts open there, as they do from a login screen.

use std::os::unix::process::CommandExt as _;
use std::process::Command;
use std::{env, io};

use crate::environment::Variables;

/// Replaces this process with the same program and arguments run from `$HOME`,
/// unless it is there already.
///
/// `$PWD` names it, and `withheld`, which this process was started with and
/// lacks, is passed on.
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
pub fn start_in_home(withheld: &Variables) -> io::Result<()> {
    let Some(home) = vaht_ipc::places::home() else {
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
        .envs(withheld)
        .env("PWD", &home)
        .exec())
}
