//! The signals vaht handles (stop, reload, a program it started exited), read
//! as events.
//!
//! The kernel delivers a process-directed signal to any thread that does not
//! block it. The default action of SIGTERM, SIGINT and SIGHUP ends the whole
//! process, and SIGCHLD is discarded by default, so all of them must be
//! blocked in *every* thread, which means blocking them before the first
//! thread starts: threads inherit the mask of their creator. vaht starts
//! threads early (the log writer, the renderer's), so
//! [`ProcessSignals::block`] belongs at the top of `main`, and the compositor
//! then reads the blocked signals as ordinary events.
//!
//! Programs vaht starts do not inherit the blocked mask: the launcher
//! spawns them with an empty one (a binding test checks this). Xwayland is
//! the one program Smithay starts, with `std::process::Command`, which passes
//! the mask on and offers no hook to clear it (upstream.md, 15), so vaht
//! unblocks the signals in the starting thread for the instant of the spawn
//! ([`ProcessSignals::unblocked_during`]); another test checks that.

use calloop::signals::{Signal, Signals};
use smithay::reexports::calloop::LoopHandle;

use crate::Compositor;
use crate::event_source::EventSource;
use crate::resources::ResourceLedger;

/// What a signal asks of vaht.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SignalRequest {
    /// Stop cleanly (SIGTERM, SIGINT).
    Stop,
    /// Read the configuration again (SIGHUP).
    Reload,
    /// A program vaht started has exited and can be reaped (SIGCHLD).
    ReapPrograms,
}

impl SignalRequest {
    /// Returns what `signal` asks for; only the signals [`ProcessSignals`]
    /// blocks ever arrive.
    fn of(signal: Signal) -> Option<Self> {
        if matches!(signal, Signal::SIGTERM | Signal::SIGINT) {
            Some(Self::Stop)
        } else if signal == Signal::SIGHUP {
            Some(Self::Reload)
        } else if signal == Signal::SIGCHLD {
            Some(Self::ReapPrograms)
        } else {
            None
        }
    }
}

/// The signals vaht handles, blocked and waiting to be read as events.
#[derive(Debug)]
pub struct ProcessSignals {
    /// The blocked signals, readable through a signalfd.
    signals: Signals,
}

impl ProcessSignals {
    /// The signals vaht reads as events.
    const SIGNALS: [Signal; 4] = [
        Signal::SIGTERM,
        Signal::SIGINT,
        Signal::SIGHUP,
        Signal::SIGCHLD,
    ];

    /// Returns the signals as a set, for blocking and unblocking.
    fn as_set() -> nix::sys::signal::SigSet {
        let mut set = nix::sys::signal::SigSet::empty();
        for signal in Self::SIGNALS {
            set.add(
                nix::sys::signal::Signal::try_from(signal as i32)
                    .expect("calloop's signals are signals nix knows"),
            );
        }
        set
    }

    /// Runs `start` with the signals unblocked, so a program it spawns inherits
    /// an empty mask.
    ///
    /// They are unblocked in the calling thread only, and blocked again
    /// afterwards, even if `start` panics.
    ///
    /// Only the calling thread is unblocked, so the signals can arrive only
    /// here, and only while `start` runs: a stop request in that instant ends
    /// vaht without its clean stop, and a child's exit goes unreaped until
    /// the next one. Keep `start` to the spawn itself.
    pub(crate) fn unblocked_during<T>(start: impl FnOnce() -> T) -> T {
        /// Blocks the signals again when dropped.
        struct Reblock(nix::sys::signal::SigSet);

        impl Drop for Reblock {
            fn drop(&mut self) {
                self.0
                    .thread_block()
                    .expect("signals blocked before can be blocked again");
            }
        }

        let set = Self::as_set();
        set.thread_unblock()
            .expect("the signals vaht blocks can be unblocked");
        let _reblock = Reblock(set);
        start()
    }

    /// Returns whether every signal vaht reads as an event is blocked in the calling thread.
    ///
    /// A thread where one is not could receive it and end the process, or lose
    /// it.
    pub(crate) fn are_blocked_here() -> bool {
        let Ok(blocked) = nix::sys::signal::SigSet::thread_get_mask() else {
            return false;
        };
        Self::SIGNALS.iter().all(|signal| {
            nix::sys::signal::Signal::try_from(*signal as i32)
                .is_ok_and(|signal| blocked.contains(signal))
        })
    }

    /// Blocks the signals in the calling thread, and so in every thread it
    /// starts afterwards.
    ///
    /// Call it before any thread starts: a thread started earlier keeps the
    /// signals unblocked, and a signal it receives ends the process or is
    /// lost.
    ///
    /// # Errors
    ///
    /// Returns an error if the signals cannot be blocked or their signalfd
    /// cannot be created.
    pub fn block() -> Result<Self, calloop::Error> {
        Ok(Self {
            signals: Signals::new(&Self::SIGNALS)?,
        })
    }

    /// Registers the signals with the event loop, which then acts on each
    /// as its [`SignalRequest`] says. A termination request stops vaht
    /// cleanly: clients are told, and the exit resource report is written.
    ///
    /// # Errors
    ///
    /// Returns an error if the event loop refuses the registration.
    pub(crate) fn watch(
        self,
        handle: &LoopHandle<'static, Compositor>,
        ledger: &ResourceLedger,
    ) -> Result<EventSource<Compositor>, calloop::Error> {
        EventSource::insert(handle, ledger, self.signals, |event, (), compositor| {
            match SignalRequest::of(event.signal()) {
                Some(SignalRequest::Stop) => {
                    tracing::info!(signal = ?event.signal(), "asked to stop");
                    compositor.stop();
                }
                Some(SignalRequest::Reload) => compositor.reload_configuration(),
                Some(SignalRequest::ReapPrograms) => compositor.launcher.reap(),
                None => {}
            }
        })
        .map_err(|error| error.error)
    }
}

#[cfg(test)]
mod thread_tests {
    use nix::sys::signal::SigSet;

    use super::*;

    #[test]
    fn a_thread_is_found_to_block_the_signals_only_once_it_does() {
        std::thread::spawn(|| {
            assert!(!ProcessSignals::are_blocked_here());
            let mut set = SigSet::empty();
            for signal in ProcessSignals::SIGNALS {
                set.add(nix::sys::signal::Signal::try_from(signal as i32).expect("a known signal"));
            }
            set.thread_block().expect("signals can be blocked");
            assert!(ProcessSignals::are_blocked_here());
        })
        .join()
        .expect("the thread finishes");
    }
}
