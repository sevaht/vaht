//! Closing input devices without holding vaht up.
//!
//! The last close of an input device's file waits for the kernel to finish
//! an RCU grace period (`evdev_release` → `synchronize_rcu`): about ten
//! milliseconds each, and a game's exit removes Steam's virtual controllers
//! five or more at once, so closing them on the main thread held vaht up for
//! 40 ms (seen by `tools/stall-watch`: asleep in `synchronize_rcu_normal`).
//!
//! libinput closes a device through [`QuickClose`], which has the seat let go
//! of its end at once and leaves the final close, a duplicate of the file
//! descriptor, to a thread: the device is released when the last copy goes.

use std::os::fd::OwnedFd;
use std::path::Path;
use std::sync::mpsc;
use std::thread;

use smithay::reexports::input::LibinputInterface;

/// A libinput interface that opens devices as `I` does, and has `I` close
/// them.
///
/// The last close is made on another thread.
#[derive(Debug)]
pub(crate) struct QuickClose<I> {
    /// Opens and closes the devices through the seat.
    inner: I,
    /// Takes the files to close.
    ///
    /// It is absent if the thread could not start, when closing is on the
    /// calling thread as before.
    closer: Option<mpsc::Sender<OwnedFd>>,
}

impl<I> QuickClose<I> {
    /// Opens and closes devices as `inner` does.
    pub(crate) fn new(inner: I) -> Self {
        let (sender, receiver) = mpsc::channel::<OwnedFd>();
        let closer = thread::Builder::new()
            .name("input-close".to_owned())
            .spawn(move || {
                // Ends when the interface, which holds the sender, goes.
                for file in receiver {
                    drop(file);
                }
            })
            .inspect_err(|error| {
                tracing::warn!(%error, "input devices will be closed on the main thread");
            })
            .ok()
            .map(|_| sender);
        Self { inner, closer }
    }
}

impl<I: LibinputInterface> LibinputInterface for QuickClose<I> {
    fn open_restricted(&mut self, path: &Path, flags: i32) -> Result<OwnedFd, i32> {
        self.inner.open_restricted(path, flags)
    }

    fn close_restricted(&mut self, fd: OwnedFd) {
        // The duplicate keeps the device open past `inner`'s close, which
        // lets the seat go of it and drops `fd`; the last copy closes it.
        let spare = self.closer.as_ref().and_then(|_| fd.try_clone().ok());
        self.inner.close_restricted(fd);
        if let (Some(spare), Some(closer)) = (spare, &self.closer) {
            // A closer that has gone returns the file, which drops here.
            drop(closer.send(spare));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read as _;
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    use super::*;

    /// Closes devices by dropping them, as the seat does.
    struct Dropping;

    impl LibinputInterface for Dropping {
        fn open_restricted(&mut self, _: &Path, _: i32) -> Result<OwnedFd, i32> {
            Err(1)
        }

        fn close_restricted(&mut self, fd: OwnedFd) {
            drop(fd);
        }
    }

    #[test]
    fn the_device_is_closed_for_good_by_the_thread() {
        let (device, mut peer) = UnixStream::pair().expect("the system has descriptors to spare");
        peer.set_read_timeout(Some(Duration::from_secs(5)))
            .expect("a timeout");
        let mut interface = QuickClose::new(Dropping);
        interface.close_restricted(device.into());
        // The peer reads the end of the stream only once every copy of the
        // device's file is closed, the thread's among them.
        let mut rest = Vec::new();
        peer.read_to_end(&mut rest).expect("the device is closed");
        assert_eq!(rest, Vec::<u8>::new());
    }
}
