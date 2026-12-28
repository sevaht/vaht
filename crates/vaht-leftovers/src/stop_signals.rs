//! The signals that ask a program to stop, read as events.

use std::io;
use std::os::fd::{AsFd, BorrowedFd};

use nix::errno::Errno;
use nix::sys::signal::{SigSet, Signal};
use nix::sys::signalfd::{SfdFlags, SignalFd};

/// The signals, blocked and readable.
#[derive(Debug)]
pub struct StopSignals(SignalFd);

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
    pub fn block() -> io::Result<Self> {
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
    pub fn arrived(&self) -> io::Result<Option<Signal>> {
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
    /// One that comes meanwhile ends this program at once, and what it started with it.
    ///
    /// # Errors
    ///
    /// Returns the error of `start`, or one if the signals cannot be changed.
    pub fn unblocked_during<T>(start: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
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
