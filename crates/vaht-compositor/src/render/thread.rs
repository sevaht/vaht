//! The render thread: an event loop of its own that applies the control
//! thread's requests.

use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::Duration;

use calloop::channel::{self, Channel, Event};
use calloop::{EventLoop, LoopHandle};
use nix::unistd::Pid;

use super::{ChangedOutputs, RenderEvent, RenderRequest};
use crate::backend::BackendError;
use crate::event_source::EventSource;
use crate::log_fields;
use crate::mailbox::Mailbox;
use crate::resources::{ResourceKind, ResourceLedger, Tracked};

/// What runs on the render thread.
pub(crate) trait RenderWork: 'static {
    /// Applies `request`; returns whether to go on.
    fn handle(&mut self, request: RenderRequest) -> bool;
}

/// The render thread, as the control thread holds it.
///
/// Dropping it stops the thread: it is told, and given [`Self::SHUTDOWN_WAIT`]
/// to finish what it is doing; a thread stuck in the driver for longer is
/// left behind.
pub(crate) struct RenderThread {
    /// Where requests go.
    requests: channel::Sender<RenderRequest>,
    /// The outputs it was told changed since it last asked for pictures.
    changes_told: ChangedOutputs,
    /// The thread, until it is joined.
    thread: Option<JoinHandle<()>>,
    /// The thread, as the system numbers it.
    id: Pid,
    /// Told when the thread's loop has ended.
    stopped: mpsc::Receiver<()>,
    /// Counts the thread while it runs.
    _tracked: Tracked,
}

impl RenderThread {
    /// How long a stopping thread is waited for.
    const SHUTDOWN_WAIT: Duration = Duration::from_secs(3);

    /// How long a starting thread is waited for.
    const STARTUP_WAIT: Duration = Duration::from_secs(10);

    /// Starts the thread, which makes its work with `make`, and returns
    /// once the work exists.
    ///
    /// # Errors
    ///
    /// Returns an error if the thread cannot start, or its work cannot be
    /// made.
    pub(crate) fn spawn<Work, Make>(
        ledger: &ResourceLedger,
        mailbox: &Mailbox,
        make: Make,
    ) -> Result<Self, BackendError>
    where
        Work: RenderWork,
        Make: FnOnce(
                &LoopHandle<'static, Work>,
                &ResourceLedger,
                Mailbox,
                channel::Sender<RenderRequest>,
            ) -> Result<Work, BackendError>
            + Send
            + 'static,
    {
        let (requests, receiver) = channel::channel::<RenderRequest>();
        let (ready_sender, ready) = mpsc::channel::<Result<Pid, BackendError>>();
        let (stopped_sender, stopped) = mpsc::channel::<()>();
        let (thread_ledger, thread_mailbox) = (ledger.clone(), mailbox.clone());
        let thread_sender = requests.clone();
        let thread = std::thread::Builder::new()
            .name("vaht-render".to_owned())
            .spawn(move || {
                Self::run(
                    &thread_ledger,
                    &thread_mailbox,
                    (receiver, thread_sender),
                    make,
                    &ready_sender,
                );
                // The side waiting for the stop is gone only if vaht already moved on.
                let _ = stopped_sender.send(());
            })
            .map_err(BackendError::SpawnRenderThread)?;
        match ready.recv_timeout(Self::STARTUP_WAIT) {
            Ok(Ok(id)) => Ok(Self {
                requests,
                changes_told: ChangedOutputs::default(),
                thread: Some(thread),
                id,
                stopped,
                _tracked: ledger.track(ResourceKind::Thread),
            }),
            Ok(Err(error)) => {
                // The thread already reported why it failed; a panic in it adds nothing to say.
                let _ = thread.join();
                Err(error)
            }
            Err(error) => Err(BackendError::RenderThreadSilent(error)),
        }
    }

    /// Runs the thread's loop until the work says to stop.
    fn run<Work, Make>(
        ledger: &ResourceLedger,
        mailbox: &Mailbox,
        (receiver, sender): (Channel<RenderRequest>, channel::Sender<RenderRequest>),
        make: Make,
        ready: &mpsc::Sender<Result<Pid, BackendError>>,
    ) where
        Work: RenderWork,
        Make: FnOnce(
            &LoopHandle<'static, Work>,
            &ResourceLedger,
            Mailbox,
            channel::Sender<RenderRequest>,
        ) -> Result<Work, BackendError>,
    {
        // A signal must reach the control thread, which reads them as
        // events; a thread started before they were blocked would take one.
        if !crate::signals::ProcessSignals::are_blocked_here() {
            tracing::warn!("the render thread does not block the signals vaht reads");
        }
        let mut event_loop = match EventLoop::<Work>::try_new() {
            Ok(event_loop) => event_loop,
            Err(error) => {
                // Nobody is waiting for the start once the caller gave up on it.
                let _ = ready.send(Err(BackendError::RenderThreadLoop(Box::new(error))));
                return;
            }
        };
        let handle = event_loop.handle();
        let signal = event_loop.get_signal();
        let mut work = match make(&handle, ledger, mailbox.clone(), sender) {
            Ok(work) => work,
            Err(error) => {
                // Nobody is waiting for the start once the caller gave up on it.
                let _ = ready.send(Err(error));
                return;
            }
        };
        let source = EventSource::insert(
            &handle,
            ledger,
            receiver,
            move |event, (), work: &mut Work| match event {
                Event::Msg(request) => {
                    if !work.handle(request) {
                        signal.stop();
                    }
                }
                Event::Closed => signal.stop(),
            },
        );
        let _source = match source {
            Ok(source) => source,
            Err(error) => {
                // Nobody is waiting for the start once the caller gave up on it.
                let _ = ready.send(Err(BackendError::RenderThreadLoop(Box::new(error.error))));
                return;
            }
        };
        // Nobody is waiting for the start once the caller gave up on it.
        let _ = ready.send(Ok(nix::unistd::gettid()));
        // A panic must not leave the screen frozen with nobody told: the
        // control thread is told the thread stopped, and stops vaht.
        let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            event_loop.run(None, &mut work, |_| {})
        }));
        match ran {
            Ok(Ok(())) => {}
            Ok(Err(error)) => tracing::error!(
                error = &error as &dyn std::error::Error,
                "the render thread's loop failed"
            ),
            Err(payload) => tracing::error!(
                panic = Self::describe(payload.as_ref()),
                "the render thread panicked"
            ),
        }
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drop(work))).is_err() {
            tracing::error!("the render thread panicked letting go of what it held");
        }
        mailbox.post("the render thread stopping", |compositor| {
            compositor.follow_render_event(RenderEvent::Stopped);
        });
    }

    /// Returns the thread as the system numbers it.
    pub(crate) const fn id(&self) -> Pid {
        self.id
    }

    /// Returns what a panic's payload says.
    fn describe(payload: &(dyn std::any::Any + Send)) -> String {
        payload
            .downcast_ref::<&str>()
            .map(ToString::to_string)
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "no message".to_owned())
    }

    /// Waits up to `wait` for the thread to have stopped; returns whether it
    /// has.
    #[cfg(test)]
    pub(crate) fn has_stopped(&self, wait: Duration) -> bool {
        self.stopped.recv_timeout(wait).is_ok()
    }

    /// Sends `request`; returns false if the thread is gone.
    pub(crate) fn send(&self, request: RenderRequest) -> bool {
        self.requests.send(request).is_ok()
    }

    /// Tells the thread what `outputs` show changed, unless it was told and
    /// has not asked for pictures since.
    pub(crate) fn tell_changed(&mut self, outputs: &ChangedOutputs) {
        if self.changes_told.covers(outputs) {
            return;
        }
        if self.send(RenderRequest::SceneChanged(outputs.clone())) {
            self.changes_told.add(outputs);
        }
    }

    /// Notes that the thread asked for pictures: what changes from now on may
    /// not be in them, so it is told again.
    pub(crate) fn pictures_wanted(&mut self) {
        self.changes_told = ChangedOutputs::default();
    }
}

impl Drop for RenderThread {
    fn drop(&mut self) {
        // A render thread that already ended has no use for the request.
        let _ = self.requests.send(RenderRequest::Shutdown);
        let Some(thread) = self.thread.take() else {
            return;
        };
        if self.stopped.recv_timeout(Self::SHUTDOWN_WAIT).is_ok() {
            // A thread that panicked has said so in the log already.
            let _ = thread.join();
        } else {
            tracing::warn!(
                wait_milliseconds = log_fields::milliseconds(Self::SHUTDOWN_WAIT),
                "the render thread did not stop in time and is left behind"
            );
        }
    }
}

impl std::fmt::Debug for RenderThread {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("RenderThread")
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Compositor;

    /// Work that panics when asked to stall, and stops when asked to.
    struct Fragile;

    impl RenderWork for Fragile {
        #[expect(
            clippy::wildcard_enum_match_arm,
            reason = "a test double that only cares about two requests"
        )]
        fn handle(&mut self, request: RenderRequest) -> bool {
            match request {
                RenderRequest::Stall(_) => panic!("the driver fell over"),
                RenderRequest::Shutdown => false,
                _ => true,
            }
        }
    }

    fn spawn_fragile() -> (RenderThread, EventLoop<'static, Compositor>) {
        let event_loop = EventLoop::<Compositor>::try_new().expect("a loop");
        let ledger = ResourceLedger::new();
        let (mailbox, source) = Mailbox::open(&event_loop.handle(), &ledger)
            .expect("the system has an event descriptor to spare");
        std::mem::forget(source);
        let thread = RenderThread::spawn(&ledger, &mailbox, |_, _, _, _| Ok(Fragile))
            .expect("the thread starts");
        (thread, event_loop)
    }

    #[test]
    fn a_thread_that_panics_is_found_stopped() {
        let (thread, _event_loop) = spawn_fragile();
        assert!(thread.send(RenderRequest::Stall(Duration::ZERO)));
        assert!(thread.has_stopped(Duration::from_secs(5)));
    }

    #[test]
    fn a_thread_asked_to_shut_down_stops() {
        let (thread, _event_loop) = spawn_fragile();
        assert!(thread.send(RenderRequest::Shutdown));
        assert!(thread.has_stopped(Duration::from_secs(5)));
    }
}
