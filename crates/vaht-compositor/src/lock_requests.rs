//! Locking the session when logind asks: `loginctl lock-session`.
//!
//! Idle managers and lid handlers use it too (02 §3.2 `[programs]`).
//!
//! logind announces a request to lock as the `Lock` signal of the session
//! object of the login session vaht runs in. [`LockRequests`] listens for it
//! on the system bus and has vaht start the screen locker, as the `lock`
//! action does. `Unlock` is not listened for: only the locker, through
//! `ext-session-lock`, can unlock the session.

use calloop::LoopHandle;
use futures_util::future::Either;
use futures_util::{Stream, StreamExt, stream};
use zbus::OwnedObjectPath;

use crate::Compositor;
use crate::bus::Bus;
use crate::config::{Action, ProgramRole};
use crate::event_source::StreamSource;
use crate::resources::ResourceLedger;

/// logind's manager object, which finds a process's session.
#[zbus::proxy(
    interface = "org.freedesktop.login1.Manager",
    default_service = "org.freedesktop.login1",
    default_path = "/org/freedesktop/login1"
)]
trait Manager {
    /// Returns the session the process `pid` is in.
    fn get_session_by_pid(&self, pid: u32) -> zbus::Result<OwnedObjectPath>;
}

/// One login session of logind's.
#[zbus::proxy(
    interface = "org.freedesktop.login1.Session",
    default_service = "org.freedesktop.login1"
)]
trait Session {
    /// Announces a request to lock the session.
    #[zbus(signal)]
    fn lock(&self) -> zbus::Result<()>;
}

/// A request from logind to lock the session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LockRequest;

/// Listens for logind's requests to lock the session, for as long as this
/// lives.
#[derive(Debug)]
pub(crate) struct LockRequests {
    /// The listening, on the event loop.
    _listening: StreamSource<Compositor>,
}

impl LockRequests {
    /// Starts listening on `bus` (normally [`Bus::System`]) for requests to
    /// lock the session `process` is in.
    ///
    /// A bus that cannot be heard is logged.
    ///
    /// # Errors
    ///
    /// Returns an error if the listening cannot be put on the event loop.
    pub(crate) fn start(
        handle: &LoopHandle<'static, Compositor>,
        ledger: &ResourceLedger,
        bus: Bus,
        process: u32,
    ) -> Result<Self, calloop::Error> {
        let listening = StreamSource::start(
            handle,
            ledger,
            Self::requests(bus, process),
            |_request, compositor| compositor.lock_requested(),
        )?;
        Ok(Self {
            _listening: listening,
        })
    }

    /// Returns the requests logind makes to lock the session `process` is in.
    ///
    /// They come until the bus is gone; none if it cannot be reached, which is
    /// logged.
    fn requests(bus: Bus, process: u32) -> impl Stream<Item = LockRequest> + 'static {
        stream::once(async move { Self::subscribe(&bus, process).await }).flat_map(|subscribed| {
            match subscribed {
                Ok(requests) => Either::Left(requests),
                Err(error) => {
                    tracing::info!(
                        error = &error as &dyn std::error::Error,
                        "logind cannot be asked to lock the session: loginctl lock-session does nothing"
                    );
                    Either::Right(stream::empty())
                }
            }
        })
    }

    /// Subscribes on `bus` to the `Lock` signal of the session of `process`.
    async fn subscribe(
        bus: &Bus,
        process: u32,
    ) -> zbus::Result<impl Stream<Item = LockRequest> + 'static + use<>> {
        let connection = bus.connect().await?;
        let session = ManagerProxy::new(&connection)
            .await?
            .get_session_by_pid(process)
            .await?;
        let session = SessionProxy::builder(&connection)
            .path(session)
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
            .await?;
        Ok(session.receive_lock().await?.map(|_signal| LockRequest))
    }
}

impl Compositor {
    /// Starts hearing logind's requests to lock the session.
    pub(crate) fn listen_for_lock_requests(&mut self) {
        match LockRequests::start(
            &self.loop_handle,
            &self.ledger,
            Bus::System,
            std::process::id(),
        ) {
            Ok(requests) => self.lock_requests = Some(requests),
            Err(error) => tracing::warn!(
                error = &error as &dyn std::error::Error,
                "logind cannot be asked to lock the session: loginctl lock-session does nothing"
            ),
        }
    }

    /// Starts the screen locker because logind asked, unless the session is
    /// locked already.
    pub(crate) fn lock_requested(&mut self) {
        if self.session_lock.is_locked() {
            tracing::debug!("logind asked to lock the session, which is locked");
            return;
        }
        tracing::info!("logind asked to lock the session");
        if let Err(reason) = self.start_program(ProgramRole::ScreenLocker) {
            reason.log(&Action::StartProgram(ProgramRole::ScreenLocker));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;
    use crate::bus::PrivateBus;

    /// The session's path on the test bus.
    const SESSION_PATH: &str = "/org/freedesktop/login1/session/_31";

    /// How long a test waits for a request that must come.
    const PATIENCE: Duration = Duration::from_secs(5);

    /// Plays logind's manager, which knows one process's session.
    struct FakeManager {
        /// The process that is in the session.
        process: u32,
    }

    #[zbus::interface(name = "org.freedesktop.login1.Manager")]
    impl FakeManager {
        fn get_session_by_pid(&self, pid: u32) -> zbus::fdo::Result<OwnedObjectPath> {
            if pid != self.process {
                return Err(zbus::fdo::Error::Failed(format!("no session for {pid}")));
            }
            OwnedObjectPath::try_from(SESSION_PATH)
                .map_err(|error| zbus::fdo::Error::Failed(error.to_string()))
        }
    }

    /// Plays the session object.
    struct FakeSession;

    #[zbus::interface(name = "org.freedesktop.login1.Session")]
    impl FakeSession {
        /// Announces the request, as `loginctl lock-session` makes logind do.
        #[zbus(signal)]
        async fn lock(emitter: &zbus::object_server::SignalEmitter<'_>) -> zbus::Result<()>;
    }

    #[test]
    fn logind_asking_to_lock_the_session_is_heard() {
        let private = PrivateBus::start();
        zbus::block_on(async {
            let logind = private
                .bus()
                .builder()
                .name("org.freedesktop.login1")
                .serve_at("/org/freedesktop/login1", FakeManager { process: 4242 })
                .serve_at(SESSION_PATH, FakeSession)
                .build()
                .await
                .expect("logind is on the test bus");
            let mut requests = Box::pin(LockRequests::requests(private.bus(), 4242));
            // The subscription is made when the stream is first polled, so
            // the signal is sent until it is heard.
            let deadline = Instant::now() + PATIENCE;
            let mut heard = None;
            while heard.is_none() && Instant::now() < deadline {
                let emitter = logind
                    .object_server()
                    .interface::<_, FakeSession>(SESSION_PATH)
                    .await
                    .expect("the session is served");
                FakeSession::lock(emitter.signal_emitter())
                    .await
                    .expect("the signal is sent");
                if let Either::Left((request, _)) =
                    futures_util::future::select(requests.next(), Box::pin(pause())).await
                {
                    heard = request;
                }
            }
            assert_eq!(heard, Some(LockRequest), "no request was heard in time");
        });
    }

    /// Waits a moment without holding the thread, which the bus's work shares.
    async fn pause() {
        let end = Instant::now() + Duration::from_millis(50);
        futures_util::future::poll_fn(|context| {
            if Instant::now() >= end {
                std::task::Poll::Ready(())
            } else {
                context.waker().wake_by_ref();
                std::task::Poll::Pending
            }
        })
        .await;
    }

    #[test]
    fn a_bus_without_logind_gives_no_requests() {
        let private = PrivateBus::start();
        let requests = LockRequests::requests(private.bus(), 1);
        let heard: Vec<LockRequest> = zbus::block_on(requests.collect());
        assert_eq!(heard, Vec::<LockRequest>::new());
    }
}
