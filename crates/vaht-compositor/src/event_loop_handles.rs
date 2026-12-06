//! The two things code that registers an event source needs together.

use calloop::LoopHandle;

use crate::Compositor;
use crate::resources::ResourceLedger;

/// The event loop to register a source on and the ledger that counts it.
///
/// Code that starts a timer, a socket or a watch takes this, and passes it to
/// [`crate::event_source::EventSource`], which registers the source and tracks
/// it in the ledger.
#[derive(Debug, Clone, Copy)]
pub(crate) struct EventLoopHandles<'a> {
    /// Registers sources on the loop.
    pub(crate) handle: &'a LoopHandle<'static, Compositor>,
    /// Counts what is registered.
    pub(crate) ledger: &'a ResourceLedger,
}

impl<'a> EventLoopHandles<'a> {
    /// Returns the handles of `handle`'s loop and `ledger`.
    pub(crate) const fn new(
        handle: &'a LoopHandle<'static, Compositor>,
        ledger: &'a ResourceLedger,
    ) -> Self {
        Self { handle, ledger }
    }
}
