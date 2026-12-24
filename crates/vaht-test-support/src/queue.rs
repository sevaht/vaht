//! Waiting on a Wayland connection for what vaht says.
//!
//! One loop, with a deadline that can fire: the connection is waited on, so it
//! never spins, and a test whose condition never comes true fails when the
//! patience runs out (General T9).

use std::time::{Duration, Instant};

use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
use smithay_client_toolkit::reexports::client::EventQueue;

/// Has `$state` ignore what the registry says after the start: a test's
/// client binds the globals listed when it connects, and no others.
macro_rules! ignore_registry_events {
    ($state:ty) => {
        impl
            smithay_client_toolkit::reexports::client::Dispatch<
                smithay_client_toolkit::reexports::client::protocol::wl_registry::WlRegistry,
                smithay_client_toolkit::reexports::client::globals::GlobalListContents,
            > for $state
        {
            fn event(
                _: &mut Self,
                _: &smithay_client_toolkit::reexports::client::protocol::wl_registry::WlRegistry,
                _: smithay_client_toolkit::reexports::client::protocol::wl_registry::Event,
                _: &smithay_client_toolkit::reexports::client::globals::GlobalListContents,
                _: &smithay_client_toolkit::reexports::client::Connection,
                _: &smithay_client_toolkit::reexports::client::QueueHandle<Self>,
            ) {
            }
        }
    };
}

pub(crate) use ignore_registry_events;

/// Reads vaht's events into `state` until `is_done` holds of it, or
/// `patience` runs out; returns whether `is_done` held.
///
/// # Panics
///
/// Panics if the connection to vaht fails.
pub(crate) fn dispatch_until<State>(
    queue: &mut EventQueue<State>,
    state: &mut State,
    patience: Duration,
    mut is_done: impl FnMut(&State) -> bool,
) -> bool {
    let deadline = Instant::now() + patience;
    loop {
        queue
            .dispatch_pending(state)
            .expect("vaht answers the request, or the test has found a bug");
        if is_done(state) {
            return true;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        queue
            .flush()
            .expect("vaht answers the request, or the test has found a bug");
        if let Some(guard) = queue.prepare_read() {
            let mut fds = [PollFd::new(guard.connection_fd(), PollFlags::POLLIN)];
            let milliseconds = u16::try_from(left.as_millis()).unwrap_or(u16::MAX);
            if poll(&mut fds, PollTimeout::from(milliseconds)).unwrap_or(0) > 0 {
                // A read that fails shows as an error at the next dispatch.
                let _ = guard.read();
            }
        }
    }
}
