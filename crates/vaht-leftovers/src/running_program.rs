//! A program that ends with the one that started it.

use std::ffi::OsStr;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::process::{Child, Command, ExitStatus};
use std::{fmt, io};

use rustix::event::{PollFd, PollFlags, Timespec};
use rustix::process::{Pid, PidfdFlags, Signal, pidfd_open, pidfd_send_signal};

use crate::stop_signals::StopSignals;

/// A program that runs for as long as this value lives, at most.
pub struct RunningProgram {
    /// The program.
    child: Child,
    /// The process, which is readable once it has ended.
    process: OwnedFd,
}

impl RunningProgram {
    /// How long it has to end once asked, before it is killed.
    const ENDING: Timespec = Timespec {
        tv_sec: 5,
        tv_nsec: 0,
    };

    /// Returns the command that runs `program` until this one ends, however
    /// that happens.
    ///
    /// The program ends when the thread that starts it does, so that is to be
    /// the main one.
    #[expect(
        clippy::disallowed_methods,
        reason = "setpriv has the kernel end the program when this one ends, killed or not"
    )]
    #[must_use]
    pub fn command(program: &OsStr) -> Command {
        let mut command = Command::new("setpriv");
        command.args(["--pdeathsig", "TERM", "--"]).arg(program);
        command
    }

    /// Starts `command`, made by [`Self::command`].
    ///
    /// # Errors
    ///
    /// Returns an error if it cannot be started.
    pub fn start(command: &mut Command) -> io::Result<Self> {
        let mut child = StopSignals::unblocked_during(|| command.spawn())?;
        // Not reaped yet, so the number is still its own.
        match pidfd_open(Pid::from_child(&child), PidfdFlags::empty()) {
            Ok(process) => Ok(Self { child, process }),
            Err(error) => {
                child.kill()?;
                child.wait()?;
                Err(error.into())
            }
        }
    }

    /// Returns its output, if it was piped and not taken yet.
    pub const fn take_output(&mut self) -> Option<std::process::ChildStdout> {
        self.child.stdout.take()
    }

    /// Returns how it ended, if it has.
    ///
    /// # Errors
    ///
    /// Returns an error if the system does not say.
    pub fn ended(&mut self) -> io::Result<Option<ExitStatus>> {
        self.child.try_wait()
    }

    /// Returns its process id, which stays its own until it is seen to end.
    #[must_use]
    pub fn process_id(&self) -> u32 {
        self.child.id()
    }

    /// Asks it to end, kills it if it does not, and returns how it ended.
    ///
    /// # Errors
    ///
    /// Returns an error if the system does not say.
    pub fn end(&mut self) -> io::Result<ExitStatus> {
        if let Some(status) = self.child.try_wait()? {
            return Ok(status);
        }
        pidfd_send_signal(&self.process, Signal::TERM)?;
        let mut ending = [PollFd::new(&self.process, PollFlags::IN)];
        if rustix::event::poll(&mut ending, Some(&Self::ENDING))? == 0 {
            self.child.kill()?;
        }
        self.child.wait()
    }
}

impl AsFd for RunningProgram {
    /// Returns a descriptor that is readable once it has ended.
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.process.as_fd()
    }
}

impl fmt::Debug for RunningProgram {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("RunningProgram")
            .field(&self.child.id())
            .finish()
    }
}

impl Drop for RunningProgram {
    fn drop(&mut self) {
        if let Err(error) = self.end() {
            crate::report_failure(&error);
        }
    }
}

/// Waits until one of `sources` is readable, or has ended, and returns which.
///
/// # Errors
///
/// Returns an error if the system cannot wait.
pub fn wait_for_any<const COUNT: usize>(
    sources: [BorrowedFd<'_>; COUNT],
) -> io::Result<[bool; COUNT]> {
    let mut waits = sources.map(|source| PollFd::from_borrowed_fd(source, PollFlags::IN));
    rustix::io::retry_on_intr(|| rustix::event::poll(&mut waits, None))?;
    Ok(waits.map(|wait| !wait.revents().is_empty()))
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    fn a_program_is_ended_with_the_value() {
        let mut command = RunningProgram::command(OsStr::new("sleep"));
        let started = Instant::now();
        let mut program = RunningProgram::start(command.arg("1000")).expect("sleep runs");
        assert!(program.ended().expect("it is a child").is_none());
        let status = program.end().expect("it is a child");
        assert!(!status.success(), "{status}");
        assert!(started.elapsed() < Duration::from_secs(5), "TERM ended it");
    }
}
