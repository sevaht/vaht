//! Running programs so that nothing is left of them.
//!
//! A [`RunningProgram`] ends with the value that stands for it, and with the
//! program that started it if that is killed. What it writes goes to a
//! [`PrivatePlace`], which is removed with all that still runs for it.
//!
//! A program gives its environment on to what it starts, so all that came of
//! one can be found by a directory made for it alone and named in its
//! environment, whoever their parent is by now ([`end_leftovers`]).

mod private_place;
mod running_program;
mod stop_signals;

use std::fmt;
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt as _;
use std::path::Path;
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::process::{Pid, PidfdFlags, Signal, pidfd_open, pidfd_send_signal};

pub use self::private_place::{PlaceError, PrivatePlace};
pub use self::running_program::{RunningProgram, wait_for_any};
pub use self::stop_signals::StopSignals;

/// How long programs have to end by themselves, and again once asked to.
const ENDING: Duration = Duration::from_secs(5);

/// Whether leftovers get time to end by themselves before they are ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Leeway {
    /// They have some seconds first: what started them has only just ended.
    ToEnd,
    /// They are asked to end at once.
    None,
}

/// A program still running.
#[derive(Debug)]
struct Leftover {
    /// Its process id.
    process_id: Pid,
    /// The process itself, which is readable once it has ended.
    process: OwnedFd,
    /// Its command line.
    command_line: String,
}

impl Leftover {
    /// Returns every process that has `directory` in its environment.
    ///
    /// # Errors
    ///
    /// Returns an error if `/proc` cannot be read.
    fn naming(directory: &Path) -> io::Result<Vec<Self>> {
        Ok(std::fs::read_dir("/proc")?
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let process_id = Pid::from_raw(entry.file_name().to_str()?.parse().ok()?)?;
                // Opened first, so that a process that ends and whose number
                // is given on is not taken for the next one.
                let process = pidfd_open(process_id, PidfdFlags::empty()).ok()?;
                // Another user's, or one that has ended, cannot be read.
                let environment = std::fs::read(entry.path().join("environ")).ok()?;
                let is_named = environment
                    .windows(directory.as_os_str().len())
                    .any(|part| part == directory.as_os_str().as_bytes());
                let command_line = std::fs::read(entry.path().join("cmdline")).ok()?;
                is_named.then(|| Self {
                    process_id,
                    process,
                    command_line: String::from_utf8_lossy(&command_line)
                        .trim_end_matches('\0')
                        .replace('\0', " "),
                })
            })
            .collect())
    }

    /// Asks it to end with `signal`.
    fn send(&self, signal: Signal) {
        // It may have ended just now, which is as good.
        let _ended = pidfd_send_signal(&self.process, signal);
    }

    /// Waits until `deadline` for it to end, and returns whether it did.
    fn ends_by(&self, deadline: Instant) -> bool {
        let left = deadline.saturating_duration_since(Instant::now());
        // Only a time of ages does not fit.
        let Ok(left) = Timespec::try_from(left) else {
            return false;
        };
        let mut ending = [PollFd::new(&self.process, PollFlags::IN)];
        poll(&mut ending, Some(&left)).is_ok_and(|ended| ended > 0)
    }
}

impl fmt::Display for Leftover {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} ({})", self.command_line, self.process_id)
    }
}

/// Returns the process ids of the programs that have `directory` in their
/// environment.
///
/// # Errors
///
/// Returns an error if the running programs cannot be listed.
pub fn processes_naming(directory: &Path) -> io::Result<Vec<i32>> {
    let running = Leftover::naming(directory)?;
    Ok(running
        .iter()
        .map(|leftover| leftover.process_id.as_raw_nonzero().get())
        .collect())
}

/// Ends the programs that have `directory` in their environment, and returns
/// what they were: those that did not end by themselves, given `leeway`.
///
/// Each is asked to end, and killed if it does not. `directory` is one made for
/// what started them, which has ended; the caller must not have it in its own
/// environment.
///
/// # Errors
///
/// Returns an error if the running programs cannot be listed.
pub fn end_leftovers(directory: &Path, leeway: Leeway) -> io::Result<Vec<String>> {
    let own_deadline = match leeway {
        Leeway::ToEnd => Instant::now() + ENDING,
        Leeway::None => Instant::now(),
    };
    let mut ended = Vec::new();
    loop {
        // One that was starting another as it ended leaves that one, so they
        // are looked for until there are none.
        let mut running = Leftover::naming(directory)?;
        if running.is_empty() {
            return Ok(ended);
        }
        running.retain(|leftover| !leftover.ends_by(own_deadline));
        for leftover in &running {
            leftover.send(Signal::TERM);
        }
        let asked_deadline = Instant::now() + ENDING;
        for leftover in running {
            ended.push(leftover.to_string());
            if !leftover.ends_by(asked_deadline) {
                leftover.send(Signal::KILL);
                let _is_gone = leftover.ends_by(Instant::now() + ENDING);
            }
        }
    }
}

/// Says that something could not be cleaned up, where no one can be handed the
/// error.
#[expect(
    clippy::print_stderr,
    reason = "a value being dropped has no one to return an error to, and tools without logs use it"
)]
fn report_failure(error: &dyn std::error::Error) {
    eprint!("error: {error}");
    let mut source = error.source();
    while let Some(cause) = source {
        eprint!(": {cause}");
        source = cause.source();
    }
    eprintln!();
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;

    /// Leaves `script` running in the background, with `directory` in its
    /// environment and nobody waiting for it.
    #[expect(
        clippy::disallowed_methods,
        reason = "a test's own program, which the test ends"
    )]
    fn leave_running(script: &str, directory: &Path) {
        let status = Command::new("sh")
            .args(["-c", &format!("({script}) >/dev/null 2>&1 &")])
            .env("XDG_RUNTIME_DIR", directory)
            .status()
            .expect("sh runs");
        assert!(status.success());
    }

    #[test]
    fn a_program_whose_parent_is_gone_is_found_and_ended() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        leave_running("exec sleep 1000", directory.path());
        let ended = end_leftovers(directory.path(), Leeway::None).expect("/proc is readable");
        assert_eq!(ended.len(), 1, "{ended:?}");
        assert!(ended[0].starts_with("sleep 1000"), "{ended:?}");
        let again = end_leftovers(directory.path(), Leeway::None).expect("/proc is readable");
        assert_eq!(again, Vec::<String>::new());
    }

    #[test]
    fn one_that_ends_by_itself_in_time_is_not_a_leftover() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        leave_running("exec sleep 0.2", directory.path());
        let ended = end_leftovers(directory.path(), Leeway::ToEnd).expect("/proc is readable");
        assert_eq!(ended, Vec::<String>::new());
    }
}
