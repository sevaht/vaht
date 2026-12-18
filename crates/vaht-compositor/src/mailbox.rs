//! Work other threads hand to the compositor's thread.
//!
//! Anything that takes long (decoding an image, finding an icon, encoding a
//! screenshot) runs on a thread of its own, so the compositor, which does
//! everything else on one thread, is never held up by it (see
//! [`crate::event_source::hold`]). A [`Mailbox`] is how such a thread hands
//! back what it made: it posts a function, and the event loop runs it on
//! the compositor's thread, where the state is.

use std::fmt;

use calloop::LoopHandle;
use calloop::channel::{self, Channel, Event, Sender};

use crate::Compositor;
use crate::event_source::EventSource;
use crate::resources::ResourceLedger;

/// What a thread posts.
///
/// What it is, for the log if running it holds the compositor up, and a
/// function to run on the compositor's thread.
type Delivery = (&'static str, Box<dyn FnOnce(&mut Compositor) + Send>);

/// Where threads post what they made; cloned to as many as need it.
#[derive(Clone)]
pub(crate) struct Mailbox {
    /// The way into the event loop.
    sender: Sender<Delivery>,
}

impl Mailbox {
    /// Opens a mailbox the event loop `handle` runs deliveries from for as
    /// long as the returned source lives.
    ///
    /// # Errors
    ///
    /// Returns an error if the mailbox cannot be registered.
    pub(crate) fn open(
        handle: &LoopHandle<'static, Compositor>,
        ledger: &ResourceLedger,
    ) -> Result<(Self, EventSource<Compositor>), calloop::Error> {
        let (sender, receiver): (Sender<Delivery>, Channel<Delivery>) = channel::channel();
        // Each delivery is timed under its own name.
        let source = EventSource::insert_named(
            handle,
            ledger,
            "",
            receiver,
            |event, (), compositor: &mut Compositor| {
                if let Event::Msg((name, delivery)) = event {
                    let started = std::time::Instant::now();
                    delivery(compositor);
                    crate::event_source::hold::note(name, None, started.elapsed());
                }
            },
        )
        .map_err(|error| error.error)?;
        Ok((Self { sender }, source))
    }

    /// Has the compositor run `delivery` on its thread, called `name` where
    /// work that holds the compositor up is logged.
    ///
    /// Returns false if it has stopped, and there is no one to run it.
    pub(crate) fn post(
        &self,
        name: &'static str,
        delivery: impl FnOnce(&mut Compositor) + Send + 'static,
    ) -> bool {
        self.sender.send((name, Box::new(delivery))).is_ok()
    }
}

impl fmt::Debug for Mailbox {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Mailbox").finish_non_exhaustive()
    }
}
