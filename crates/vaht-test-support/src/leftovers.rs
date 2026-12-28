//! Finding the programs a test leaves running.

use std::fmt;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt as _;
use std::path::Path;
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::process::{Pid, PidfdFlags, Signal, pidfd_open, pidfd_send_signal};

/// How long programs have to end once what started them has.
const ENDING: Duration = Duration::from_secs(5);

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
    /// A program gives its environment on to what it starts, so these are
    /// found whoever their parent is by now.
    fn naming(directory: &Path) -> Vec<Self> {
        std::fs::read_dir("/proc")
            .expect("/proc is readable")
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
            .collect()
    }

    /// Waits until `deadline` for it to end, and returns whether it did.
    fn ends_by(&self, deadline: Instant) -> bool {
        let left = deadline.saturating_duration_since(Instant::now());
        let left = Timespec::try_from(left).expect("a few seconds fit in a time");
        let mut ending = [PollFd::new(&self.process, PollFlags::IN)];
        poll(&mut ending, Some(&left)).is_ok_and(|ended| ended > 0)
    }
}

impl fmt::Display for Leftover {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} ({})", self.command_line, self.process_id)
    }
}

/// Ends the programs that have `directory` in their environment and do not end
/// by themselves, and returns what they were.
///
/// `directory` is one a test made, and gave to what it started. A test calls
/// this once that has ended: what still runs would run on after the test.
#[must_use]
pub(crate) fn end_leftovers(directory: &Path) -> Vec<String> {
    let deadline = Instant::now() + ENDING;
    let mut ended = Vec::new();
    loop {
        // One that was starting another as it ended leaves that one, so they
        // are looked for until there are none.
        let running = Leftover::naming(directory);
        if running.is_empty() {
            return ended;
        }
        for leftover in running {
            if !leftover.ends_by(deadline) {
                ended.push(leftover.to_string());
                // It may have ended just now, which is as good.
                let _ended = pidfd_send_signal(&leftover.process, Signal::KILL);
                let _is_gone = leftover.ends_by(Instant::now() + ENDING);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;

    #[test]
    fn a_program_whose_parent_is_gone_is_found_and_ended() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        // The shell ends at once, leaving `sleep` to the system.
        let status = Command::new("sh")
            .args(["-c", "sleep 1000 >/dev/null 2>&1 &"])
            .env("XDG_RUNTIME_DIR", directory.path())
            .status()
            .expect("sh runs");
        assert!(status.success());
        let ended = end_leftovers(directory.path());
        assert_eq!(ended.len(), 1, "{ended:?}");
        assert!(ended[0].starts_with("sleep 1000"), "{ended:?}");
        assert_eq!(end_leftovers(directory.path()), Vec::<String>::new());
    }
}
