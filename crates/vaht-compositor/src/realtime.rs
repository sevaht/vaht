//! The right to run ahead of other programs, and the threads given it.
//!
//! A game that loads or compiles keeps every processor busy, and vaht then
//! waits its turn for one like any program: long enough, often enough, to miss
//! refreshes. The thread that handles input and clients and the one that draws
//! are therefore run at a real-time priority in a session. They need a few
//! percent of one processor, so programs lose next to nothing.
//!
//! The right is a file capability (`CAP_SYS_NICE`) the package gives the
//! installed `vaht`. Only one thread ever holds it, and only until it has
//! raised those two: a capability is a thread's own, and passes to each thread
//! started later, so [`RealtimeRight::set_aside`] comes before any other.
//!
//! What vaht starts, threads and programs alike, runs at the usual priority
//! (`SCHED_RESET_ON_FORK`).

use std::io;
use std::sync::mpsc;
use std::thread::JoinHandle;

use nix::errno::Errno;
use nix::libc;
use nix::unistd::Pid;
use rustix::thread::{CapabilitySet, CapabilitySets};

/// The right to give vaht's threads a real-time priority, if vaht was
/// installed with it.
///
/// Dropping it gives the right up.
#[derive(Debug)]
pub struct RealtimeRight {
    /// The thread that holds the right; none where vaht has none to hold.
    holder: Option<Holder>,
}

/// The thread that holds the right until it is used or dropped.
#[derive(Debug)]
struct Holder {
    /// Takes the threads to raise, once.
    threads: mpsc::Sender<Vec<Pid>>,
    /// Ends once it has raised them, or has none to raise.
    thread: JoinHandle<io::Result<()>>,
}

impl RealtimeRight {
    /// What the holding thread is called.
    const THREAD_NAME: &str = "vaht-priority";

    /// Moves the right from the calling thread to one that does nothing else.
    ///
    /// Call it once signals are blocked and before any other thread starts.
    #[must_use]
    pub fn set_aside() -> Self {
        let holder = if Self::is_held_here() {
            Holder::start().ok()
        } else {
            None
        };
        Self::give_up_here();
        Self { holder }
    }

    /// Takes the right from the calling thread, for a run of vaht that has no
    /// use for it.
    pub fn give_up_here() {
        let Ok(mut held) = rustix::thread::capabilities(None) else {
            return;
        };
        if !held.permitted.contains(CapabilitySet::SYS_NICE) {
            return;
        }
        let CapabilitySets {
            effective,
            permitted,
            inheritable,
        } = &mut held;
        for set in [effective, permitted, inheritable] {
            set.remove(CapabilitySet::SYS_NICE);
        }
        let given_up = rustix::thread::set_capabilities(None, held);
        debug_assert!(given_up.is_ok(), "a thread may always hold less");
    }

    /// Returns whether the calling thread holds the right.
    fn is_held_here() -> bool {
        rustix::thread::capabilities(None)
            .is_ok_and(|held| held.effective.contains(CapabilitySet::SYS_NICE))
    }

    /// Runs `threads` of this process at a real-time priority, and gives the
    /// right up.
    ///
    /// Without the right it is still tried: the system's limits may allow it
    /// (`RLIMIT_RTPRIO`).
    ///
    /// # Errors
    ///
    /// Returns the system's reason if a thread stays at the usual priority.
    pub(crate) fn give_to(self, threads: Vec<Pid>) -> io::Result<()> {
        match self.holder {
            Some(holder) => holder.raise(threads),
            None => raise_all(&threads),
        }
    }
}

impl Holder {
    /// Starts the thread, which holds what the calling one does.
    ///
    /// # Errors
    ///
    /// Returns an error if it cannot start.
    fn start() -> io::Result<Self> {
        let (threads, asked) = mpsc::channel::<Vec<Pid>>();
        let thread = std::thread::Builder::new()
            .name(RealtimeRight::THREAD_NAME.to_owned())
            .spawn(move || match asked.recv() {
                Ok(threads) => raise_all(&threads),
                // Dropped unused: there is nothing to raise.
                Err(mpsc::RecvError) => Ok(()),
            })?;
        Ok(Self { threads, thread })
    }

    /// Has the thread raise `threads`, and waits until it has ended.
    ///
    /// # Errors
    ///
    /// Returns the system's reason if one stays at the usual priority.
    fn raise(self, threads: Vec<Pid>) -> io::Result<()> {
        // It is gone only if it panicked, which joining it tells.
        let _ = self.threads.send(threads);
        self.thread
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("the thread that holds the right panicked")))
    }
}

/// Runs each of `threads` at a real-time priority.
///
/// # Errors
///
/// Returns the system's reason at the first it refuses.
fn raise_all(threads: &[Pid]) -> io::Result<()> {
    threads.iter().try_for_each(|&thread| raise(thread))
}

/// Runs `thread` at the lowest real-time priority, which is ahead of every
/// ordinary program and behind the kernel's own work.
///
/// Threads of the same priority take turns (`SCHED_RR`).
///
/// # Errors
///
/// Returns the system's reason for refusing.
#[expect(
    unsafe_code,
    reason = "neither nix nor rustix wraps the C library's function"
)]
fn raise(thread: Pid) -> io::Result<()> {
    // SAFETY: it takes a number and returns one.
    let lowest = unsafe { libc::sched_get_priority_min(libc::SCHED_RR) };
    let parameters = libc::sched_param {
        sched_priority: Errno::result(lowest)?,
    };
    let policy = libc::SCHED_RR | libc::SCHED_RESET_ON_FORK;
    // SAFETY: `parameters` outlives the call, which only reads it; a thread
    // that is gone or not this user's is refused, not touched.
    let taken = unsafe { libc::sched_setscheduler(thread.as_raw(), policy, &raw const parameters) };
    Errno::result(taken)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_thread_that_set_the_right_aside_holds_it_no_more() {
        let right = RealtimeRight::set_aside();
        assert!(!RealtimeRight::is_held_here());
        drop(right);
    }

    #[test]
    fn a_holder_with_nothing_to_raise_ends() {
        let holder = Holder::start().expect("a thread starts");
        holder
            .raise(Vec::new())
            .expect("there is nothing to refuse");
    }

    #[test]
    fn a_holder_dropped_unused_ends_its_thread() {
        let Holder { threads, thread } = Holder::start().expect("a thread starts");
        drop(threads);
        thread
            .join()
            .expect("it does not panic")
            .expect("there is nothing to refuse");
    }

    #[test]
    fn a_thread_that_is_gone_is_an_error() {
        let gone = std::thread::spawn(nix::unistd::gettid)
            .join()
            .expect("it does not panic");
        assert!(raise(gone).is_err());
    }
}
