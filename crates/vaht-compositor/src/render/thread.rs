//! The render thread: an event loop of its own that applies the control
//! thread's requests.

use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::Duration;

use calloop::channel::{self, Channel, Event};
use calloop::{EventLoop, LoopHandle};

use super::{RenderEvent, RenderRequest};
use crate::backend::BackendError;
use crate::event_source::EventSource;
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
    /// The thread, until it is joined.
    thread: Option<JoinHandle<()>>,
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
        let (ready_sender, ready) = mpsc::channel::<Result<(), BackendError>>();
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
                let _ = stopped_sender.send(());
            })
            .map_err(|error| BackendError::RenderThread(error.to_string()))?;
        match ready.recv_timeout(Self::STARTUP_WAIT) {
            Ok(Ok(())) => Ok(Self {
                requests,
                thread: Some(thread),
                stopped,
                _tracked: ledger.track(ResourceKind::Thread),
            }),
            Ok(Err(error)) => {
                let _ = thread.join();
                Err(error)
            }
            Err(error) => Err(BackendError::RenderThread(format!(
                "it did not start: {error}"
            ))),
        }
    }

    /// Runs the thread's loop until the work says to stop.
    fn run<Work, Make>(
        ledger: &ResourceLedger,
        mailbox: &Mailbox,
        (receiver, sender): (Channel<RenderRequest>, channel::Sender<RenderRequest>),
        make: Make,
        ready: &mpsc::Sender<Result<(), BackendError>>,
    ) where
        Work: RenderWork,
        Make: FnOnce(
            &LoopHandle<'static, Work>,
            &ResourceLedger,
            Mailbox,
            channel::Sender<RenderRequest>,
        ) -> Result<Work, BackendError>,
    {
        let mut event_loop = match EventLoop::<Work>::try_new() {
            Ok(event_loop) => event_loop,
            Err(error) => {
                let _ = ready.send(Err(BackendError::RenderThread(error.to_string())));
                return;
            }
        };
        let handle = event_loop.handle();
        let signal = event_loop.get_signal();
        let mut work = match make(&handle, ledger, mailbox.clone(), sender) {
            Ok(work) => work,
            Err(error) => {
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
                let _ = ready.send(Err(BackendError::RenderThread(error.error.to_string())));
                return;
            }
        };
        let _ = ready.send(Ok(()));
        if let Err(error) = event_loop.run(None, &mut work, |_| {}) {
            tracing::error!(
                error = &error as &dyn std::error::Error,
                "the render thread's loop failed"
            );
        }
        drop(work);
        mailbox.post("the render thread stopping", |compositor| {
            compositor.follow_render_event(RenderEvent::Stopped);
        });
    }

    /// Sends `request`; returns false if the thread is gone.
    pub(crate) fn send(&self, request: RenderRequest) -> bool {
        self.requests.send(request).is_ok()
    }
}

impl Drop for RenderThread {
    fn drop(&mut self) {
        let _ = self.requests.send(RenderRequest::Shutdown);
        let Some(thread) = self.thread.take() else {
            return;
        };
        if self.stopped.recv_timeout(Self::SHUTDOWN_WAIT).is_ok() {
            let _ = thread.join();
        } else {
            tracing::warn!(
                wait_ms = Self::SHUTDOWN_WAIT.as_millis(),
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
