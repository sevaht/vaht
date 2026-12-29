//! Letting go of files whose last close takes long, on a thread of their own.
//!
//! The last close of an input device waits for an RCU grace period in the
//! kernel, about ten milliseconds. That of a client's GPU buffer calls the
//! GPU's driver, and while a program ends NVIDIA's holds a lock every such
//! call waits for: 12 to 36 milliseconds for one that draws little, two
//! frames of a 60 Hz output and nine of a 240 Hz one.

use std::any::Any;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;

/// The way to the thread that lets go of what it is given; its copies share
/// the one thread.
///
/// The thread ends when the last copy goes.
#[derive(Debug, Clone)]
pub(crate) struct ReleaseThread {
    /// Takes what to let go of.
    ///
    /// It is absent if the thread could not start, when all is let go of on
    /// the calling thread.
    sender: Option<mpsc::Sender<Box<dyn Any + Send>>>,
    /// How much it was given and has not let go of yet.
    pending: Arc<AtomicUsize>,
}

impl ReleaseThread {
    /// Starts the thread.
    pub(crate) fn start() -> Self {
        let (sender, receiver) = mpsc::channel::<Box<dyn Any + Send>>();
        let pending = Arc::new(AtomicUsize::new(0));
        let released = Arc::clone(&pending);
        let sender = thread::Builder::new()
            .name("release".to_owned())
            .spawn(move || {
                for item in receiver {
                    drop(item);
                    released.fetch_sub(1, Ordering::Release);
                }
            })
            .inspect_err(|error| {
                tracing::warn!(%error, "files will be closed on the main thread");
            })
            .ok()
            .map(|_| sender);
        Self { sender, pending }
    }

    /// Has the thread let go of `item`.
    ///
    /// That spares the caller the wait only if the thread's is the last
    /// reference: let go of the others first.
    pub(crate) fn release(&self, item: impl Any + Send) {
        if let Some(sender) = &self.sender {
            self.pending.fetch_add(1, Ordering::Relaxed);
            // A thread that has gone returns the item, which drops here.
            if sender.send(Box::new(item)).is_err() {
                self.pending.fetch_sub(1, Ordering::Relaxed);
            }
        }
    }

    /// Returns how much is still to be let go of.
    pub(crate) fn pending(&self) -> usize {
        self.pending.load(Ordering::Acquire)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    /// Says over a channel which thread it was dropped on.
    struct TellsWhereDropped(mpsc::Sender<thread::ThreadId>);

    impl Drop for TellsWhereDropped {
        fn drop(&mut self) {
            let _ = self.0.send(thread::current().id());
        }
    }

    /// Waits to be let go of until its gate opens.
    struct WaitsToGo(mpsc::Receiver<()>);

    impl Drop for WaitsToGo {
        fn drop(&mut self) {
            let _ = self.0.recv();
        }
    }

    #[test]
    fn what_it_is_given_is_let_go_of_on_another_thread() {
        let (dropped, dropped_on) = mpsc::channel();
        ReleaseThread::start().release(TellsWhereDropped(dropped));
        let thread = dropped_on
            .recv_timeout(Duration::from_secs(5))
            .expect("it is let go of");
        assert_ne!(thread, thread::current().id());
    }

    #[test]
    fn what_was_let_go_of_is_no_longer_pending() {
        let releases = ReleaseThread::start();
        let (gate, opened) = mpsc::channel();
        let (dropped, dropped_on) = mpsc::channel();
        releases.release(WaitsToGo(opened));
        releases.release(TellsWhereDropped(dropped));
        assert_eq!(releases.pending(), 2);
        drop(gate);
        dropped_on
            .recv_timeout(Duration::from_secs(5))
            .expect("the second is let go of");
        // The second may still be counted; the first went before it.
        assert!(releases.pending() <= 1);
    }
}
