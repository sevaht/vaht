//! The signals that end the launcher of a nested vaht, read as events.

use std::io;
use std::os::fd::{AsFd, BorrowedFd};

use nix::errno::Errno;
use nix::sys::signal::{SigSet, Signal};
use nix::sys::signalfd::{SfdFlags, SignalFd};

/// The signals, blocked and readable.
#[derive(Debug)]
pub(super) struct StopSignals(SignalFd);

impl StopSignals {
    /// Returns the signals.
    fn set() -> SigSet {
        SigSet::from_iter([Signal::SIGINT, Signal::SIGTERM, Signal::SIGHUP])
    }

    /// Blocks them in this thread, which is to be the only one.
    ///
    /// # Errors
    ///
    /// Returns an error if they cannot be read as events.
    pub(super) fn block() -> io::Result<Self> {
        let signals = Self::set();
        signals.thread_block()?;
        let flags = SfdFlags::SFD_CLOEXEC | SfdFlags::SFD_NONBLOCK;
        Ok(Self(SignalFd::with_flags(&signals, flags)?))
    }

    /// Returns the one that came, if any has.
    ///
    /// # Errors
    ///
    /// Returns an error if they cannot be read.
    pub(super) fn arrived(&self) -> io::Result<Option<Signal>> {
        match self.0.read_signal() {
            Ok(signal) => Ok(signal
                .and_then(|signal| i32::try_from(signal.ssi_signo).ok())
                .and_then(|number| Signal::try_from(number).ok())),
            Err(Errno::EAGAIN | Errno::EINTR) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    /// Runs `start` with them unblocked, so that a program it starts can be
    /// ended by them.
    ///
    /// One that comes meanwhile ends the launcher at once. What it started ends
    /// with it, and the next launcher removes its directory.
    pub(super) fn unblocked_during<T>(start: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
        let before = SigSet::thread_get_mask()?;
        Self::set().thread_unblock()?;
        let started = start();
        before.thread_set_mask()?;
        started
    }
}

impl AsFd for StopSignals {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}
