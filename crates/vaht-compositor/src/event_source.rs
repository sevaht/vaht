//! Event-loop registrations that unregister themselves when dropped.
//!
//! An [`EventSource`] is the only way vaht registers anything with the event
//! loop (clippy's `disallowed_methods` forbids calling `insert_source`
//! elsewhere). Its owner holds it for exactly as long as the source should
//! fire; dropping it removes the source. A window that owns its auto-raise
//! [`Timer`] therefore cannot leave a timer firing after it closes. Each
//! registration is counted in the [`ResourceLedger`].
//!
//! Asynchronous work (a D-Bus signal stream) runs on the event loop too: a
//! [`StreamSource`] polls a stream there and hands each item to its owner's
//! callback, and dropping it drops the stream.

use std::cell::Cell;
use std::fmt;
use std::panic::Location;
use std::pin::Pin;
use std::rc::Rc;
use std::time::{Duration, Instant};

use calloop::futures::{Scheduler, executor};
use calloop::timer::{TimeoutAction, Timer as LoopTimer};
use calloop::{InsertError, LoopHandle, RegistrationToken};
use futures_util::{Stream, StreamExt};
use nix::sys::inotify::{Inotify, InotifyEvent};
use smithay::backend::renderer::sync::SyncPoint;

use crate::resources::{ResourceKind, ResourceLedger, Tracked};

/// Noticing work that holds the event loop up.
///
/// Everything vaht does between two waits for events runs on one thread,
/// so work that takes long delays all else: a key's release, a frame, a
/// client. Each source's handler is timed, and one that takes longer than
/// [`hold::LIMIT`] is logged with the source's type, at most once a second.
pub(crate) mod hold {
    use std::cell::Cell;
    use std::panic::Location;
    use std::time::{Duration, Instant};

    use crate::log_fields;
    use crate::rate_limit::RateLimit;

    /// How long work may hold the loop up unremarked: about a frame at 60
    /// Hz.
    pub(crate) const LIMIT: Duration = Duration::from_millis(16);

    /// The most often one is logged.
    const EVERY: Duration = Duration::from_secs(1);

    thread_local! {
        /// Lets one be logged once a second, counting those left out.
        static WARNINGS: Cell<RateLimit> = const { Cell::new(RateLimit::new(EVERY)) };
    }

    /// Logs that `what` held the loop up for `took`, if that is long enough to
    /// remark on.
    ///
    /// `at` is where it was registered, if known. Nothing is logged if one was
    /// just now.
    pub(crate) fn note(what: &str, at: Option<&Location<'_>>, took: Duration) {
        if took < LIMIT {
            return;
        }
        let skipped = RateLimit::note_in(&WARNINGS, Instant::now());
        if let Some(skipped) = skipped {
            tracing::warn!(
                what,
                thread = std::thread::current().name(),
                at = at.map(tracing::field::display),
                took_milliseconds = log_fields::milliseconds(took),
                also_slow_since_last = skipped,
                "work held the event loop up"
            );
        }
    }
}

/// Tells which source goes when one is removed, for finding who removes the
/// source calloop then warns about.
///
/// The warning is "Received an event for non-existent source": an event
/// already waiting for a source that went before it was handled; calloop names
/// only its token.
///
/// A game makes a thousand of these a second, so they are logged at debug
/// level under [`removal::TARGET`], off in the default filter; switch them
/// on for a while with `vaht log-filter info,TARGET=debug` and match the
/// token to calloop's warning.
pub(crate) mod removal {
    use std::panic::Location;

    use calloop::RegistrationToken;

    /// The log target removals are told under.
    pub(crate) const TARGET: &str = "vaht_compositor::event_source::removal";

    /// Tells that the source `name`, registered at `origin` under `token`,
    /// is being removed.
    pub(crate) fn note(name: &str, origin: &Location<'_>, token: RegistrationToken) {
        tracing::debug!(target: TARGET, name, %origin, ?token, "source removed");
    }
}

/// A source registered with the event loop for as long as this value lives.
///
/// Never drop an `EventSource` from inside its own callback: calloop is still
/// dispatching it then, and unregistering it at that moment panics. A
/// callback that wants its source gone records that, and the owner drops the
/// source afterwards ([`Timer::has_fired`] is the pattern).
pub struct EventSource<State: 'static> {
    /// The loop the source is registered with.
    handle: LoopHandle<'static, State>,
    /// Identifies the registration to remove.
    token: RegistrationToken,
    /// What the source is, and where in vaht it was registered.
    ///
    /// It is told when it is removed (see [`removal`]) and when it holds the
    /// loop up.
    name: &'static str,
    /// Where in vaht the source was registered.
    origin: &'static Location<'static>,
    /// Whether removal waits until the loop has handled the events it
    /// already has (see [`Self::remove_after_events`]).
    deferred: bool,
    /// Counts the registration while it exists.
    _tracked: Tracked,
}

impl<State: 'static> EventSource<State> {
    /// Registers `source`, calling `callback` for each of its events.
    ///
    /// # Errors
    ///
    /// Returns calloop's error, which hands the source back, if the source
    /// could not be registered.
    #[track_caller]
    pub fn insert<Source, Callback>(
        handle: &LoopHandle<'static, State>,
        ledger: &ResourceLedger,
        source: Source,
        callback: Callback,
    ) -> Result<Self, InsertError<Source>>
    where
        Source: calloop::EventSource + 'static,
        Callback: FnMut(Source::Event, &mut Source::Metadata, &mut State) -> Source::Ret + 'static,
    {
        Self::insert_named(
            handle,
            ledger,
            std::any::type_name::<Source>(),
            source,
            callback,
        )
    }

    /// Registers `source` as [`Self::insert`] does, called `name` where work
    /// that holds the loop up is logged.
    ///
    /// With an empty `name` its callbacks are not timed, for one that times
    /// its own work.
    ///
    /// # Errors
    ///
    /// Returns calloop's error, which hands the source back, if the source
    /// could not be registered.
    #[track_caller]
    pub fn insert_named<Source, Callback>(
        handle: &LoopHandle<'static, State>,
        ledger: &ResourceLedger,
        name: &'static str,
        source: Source,
        callback: Callback,
    ) -> Result<Self, InsertError<Source>>
    where
        Source: calloop::EventSource + 'static,
        Callback: FnMut(Source::Event, &mut Source::Metadata, &mut State) -> Source::Ret + 'static,
    {
        let mut callback = callback;
        let origin = Location::caller();
        let timed = move |event, metadata: &mut Source::Metadata, state: &mut State| {
            let started = Instant::now();
            let returned = callback(event, metadata, state);
            if !name.is_empty() {
                hold::note(name, Some(origin), started.elapsed());
            }
            returned
        };
        #[expect(
            clippy::disallowed_methods,
            reason = "EventSource is the one place allowed to register sources"
        )]
        let token = handle.insert_source(source, timed)?;
        Ok(Self {
            handle: handle.clone(),
            token,
            name,
            origin,
            deferred: false,
            _tracked: ledger.track(ResourceKind::EventSource),
        })
    }

    /// Makes dropping this source remove it only once the loop has handled
    /// the events it already holds, not at once.
    ///
    /// Removing a source whose event is already waiting in the loop's
    /// current batch makes calloop warn that the event is for a
    /// non-existent source. Only for a source whose callback does nothing
    /// once its owner is gone (a [`Timer`] sees to that), since it may
    /// still be called until then.
    fn remove_after_events(&mut self) {
        self.deferred = true;
    }
}

/// Returns the changes `inotify` holds, `what` naming them for the log.
///
/// None waiting is no changes, and a failed read is logged and taken as
/// none: the next change wakes the source again.
pub(crate) fn read_changes(inotify: &Inotify, what: &str) -> Vec<InotifyEvent> {
    match inotify.read_events() {
        Ok(events) => events,
        Err(nix::errno::Errno::EAGAIN) => Vec::new(),
        Err(error) => {
            tracing::warn!(%error, what, "could not read the changes watched");
            Vec::new()
        }
    }
}

impl<State: 'static> Drop for EventSource<State> {
    fn drop(&mut self) {
        // Removing a source that already removed itself (a timer that fired
        // with TimeoutAction::Drop) is a no-op in calloop.
        removal::note(self.name, self.origin, self.token);
        if self.deferred {
            let (handle, token) = (self.handle.clone(), self.token);
            self.handle.insert_idle(move |_| handle.remove(token));
        } else {
            self.handle.remove(self.token);
        }
    }
}

impl<State: 'static> fmt::Debug for EventSource<State> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("EventSource")
            .field("token", &self.token)
            .finish_non_exhaustive()
    }
}

/// A one-shot timeout; dropping it before it fires cancels it.
#[derive(Debug)]
pub struct Timer<State: 'static> {
    /// The registered timer.
    _source: EventSource<State>,
    /// Set once the timer has fired; calloop has removed it by then.
    fired: Rc<Cell<bool>>,
    /// Set when the timer is dropped.
    ///
    /// Its callback, called once more if its event was already waiting, then
    /// does nothing.
    is_canceled: Rc<Cell<bool>>,
}

impl<State: 'static> Drop for Timer<State> {
    fn drop(&mut self) {
        self.is_canceled.set(true);
    }
}

impl<State: 'static> Timer<State> {
    /// Calls `callback` once, `delay` from now, unless dropped first.
    ///
    /// # Errors
    ///
    /// Returns an error if the timer could not be registered.
    #[track_caller]
    pub fn once(
        handle: &LoopHandle<'static, State>,
        ledger: &ResourceLedger,
        delay: Duration,
        callback: impl FnOnce(&mut State) + 'static,
    ) -> Result<Self, calloop::Error> {
        let mut callback = Some(callback);
        let fired = Rc::new(Cell::new(false));
        let fired_in_callback = Rc::clone(&fired);
        let is_canceled = Rc::new(Cell::new(false));
        let is_canceled_in_callback = Rc::clone(&is_canceled);
        let mut source = EventSource::insert(
            handle,
            ledger,
            LoopTimer::from_duration(delay),
            move |_deadline, (), state| {
                if is_canceled_in_callback.get() {
                    return TimeoutAction::Drop;
                }
                fired_in_callback.set(true);
                if let Some(callback) = callback.take() {
                    callback(state);
                }
                TimeoutAction::Drop
            },
        )
        .map_err(|error| error.error)?;
        source.remove_after_events();
        Ok(Self {
            _source: source,
            fired,
            is_canceled,
        })
    }

    /// Returns whether the timer has fired; it can then be dropped or
    /// replaced (outside its own callback).
    #[must_use]
    pub fn has_fired(&self) -> bool {
        self.fired.get()
    }
}

/// Work that waits for the GPU to reach a point, and runs once it has.
///
/// Waiting on the event loop thread would hold up everything else for as
/// long as the GPU takes; here the loop carries on, and is told: through
/// the point's fence, when it can be exported as a file descriptor, else by
/// looking again every millisecond.
#[derive(Debug)]
pub struct GpuWait<State: 'static> {
    /// What calls the work.
    _source: EventSource<State>,
    /// Whether the work has run.
    done: Rc<Cell<bool>>,
}

impl<State: 'static> GpuWait<State> {
    /// How long a point without a fence to wait on is left between looks.
    const LOOK_EVERY: Duration = Duration::from_millis(1);

    /// Calls `then` once the GPU has reached `point`, unless dropped first.
    ///
    /// If it already has, `then` is called on the next turn of the loop.
    ///
    /// # Errors
    ///
    /// Returns an error if the wait could not be registered.
    #[track_caller]
    pub fn until(
        handle: &LoopHandle<'static, State>,
        ledger: &ResourceLedger,
        name: &'static str,
        point: SyncPoint,
        then: impl FnOnce(&mut State) + 'static,
    ) -> Result<Self, calloop::Error> {
        let mut then = Some(then);
        let done = Rc::new(Cell::new(false));
        let done_in_callback = Rc::clone(&done);
        let fence = if point.is_reached() {
            None
        } else {
            point.export()
        };
        let source = match fence {
            Some(fence) => EventSource::insert_named(
                handle,
                ledger,
                name,
                calloop::generic::Generic::new(
                    fence,
                    calloop::Interest::READ,
                    calloop::Mode::OneShot,
                ),
                move |_readiness, _fence, state| {
                    done_in_callback.set(true);
                    if let Some(then) = then.take() {
                        then(state);
                    }
                    Ok(calloop::PostAction::Remove)
                },
            )
            .map_err(|error| error.error)?,
            None => EventSource::insert_named(
                handle,
                ledger,
                name,
                LoopTimer::from_duration(Duration::ZERO),
                move |_deadline, (), state| {
                    if !point.is_reached() {
                        return TimeoutAction::ToDuration(Self::LOOK_EVERY);
                    }
                    done_in_callback.set(true);
                    if let Some(then) = then.take() {
                        then(state);
                    }
                    TimeoutAction::Drop
                },
            )
            .map_err(|error| error.error)?,
        };
        Ok(Self {
            _source: source,
            done,
        })
    }

    /// Returns whether the work has run; the wait can then be dropped
    /// (outside its own work).
    #[must_use]
    pub fn is_done(&self) -> bool {
        self.done.get()
    }
}

/// A timeout that fires again and again until dropped: once after a first
/// delay, then at a steady interval. A held key's repeat is one.
#[derive(Debug)]
pub struct RepeatingTimer<State: 'static> {
    /// The registered timer.
    _source: EventSource<State>,
}

impl<State: 'static> RepeatingTimer<State> {
    /// Calls `callback` `delay` from now, then every `interval`, until the
    /// timer is dropped.
    ///
    /// # Errors
    ///
    /// Returns an error if the timer could not be registered.
    #[track_caller]
    pub fn start(
        handle: &LoopHandle<'static, State>,
        ledger: &ResourceLedger,
        delay: Duration,
        interval: Duration,
        mut callback: impl FnMut(&mut State) + 'static,
    ) -> Result<Self, calloop::Error> {
        let source = EventSource::insert(
            handle,
            ledger,
            LoopTimer::from_duration(delay),
            move |_deadline, (), state| {
                callback(state);
                TimeoutAction::ToDuration(interval)
            },
        )
        .map_err(|error| error.error)?;
        Ok(Self { _source: source })
    }
}

/// A source that may end on its own, as a listener whose peer hung up does.
///
/// Its owner sees that it ended, and drops it (outside its callback).
#[derive(Debug)]
pub struct EndingSource<State: 'static> {
    /// The registered source.
    _source: EventSource<State>,
    /// Set once the source has asked to be removed; calloop has removed
    /// it by then.
    ended: Rc<Cell<bool>>,
}

impl<State: 'static> EndingSource<State> {
    /// Registers `source`, calling `callback` for each of its events.
    ///
    /// # Errors
    ///
    /// Returns an error if the source could not be registered.
    #[track_caller]
    pub fn insert<Source, Callback>(
        handle: &LoopHandle<'static, State>,
        ledger: &ResourceLedger,
        source: Source,
        callback: Callback,
    ) -> Result<Self, calloop::Error>
    where
        Source: calloop::EventSource + 'static,
        Callback: FnMut(Source::Event, &mut Source::Metadata, &mut State) -> Source::Ret + 'static,
    {
        let ended = Rc::new(Cell::new(false));
        let noticing = NoticingEnd {
            inner: source,
            ended: Rc::clone(&ended),
        };
        let source =
            EventSource::insert(handle, ledger, noticing, callback).map_err(|error| error.error)?;
        Ok(Self {
            _source: source,
            ended,
        })
    }

    /// Returns whether the source has ended; it can then be dropped
    /// (outside its own callback).
    #[must_use]
    pub fn has_ended(&self) -> bool {
        self.ended.get()
    }
}

/// A source passing everything to `inner`, noting when it asks to be
/// removed.
struct NoticingEnd<Source> {
    /// The source.
    inner: Source,
    /// Set once it asks to be removed.
    ended: Rc<Cell<bool>>,
}

impl<Source: calloop::EventSource> calloop::EventSource for NoticingEnd<Source> {
    type Event = Source::Event;
    type Metadata = Source::Metadata;
    type Ret = Source::Ret;
    type Error = Source::Error;

    const NEEDS_EXTRA_LIFECYCLE_EVENTS: bool = Source::NEEDS_EXTRA_LIFECYCLE_EVENTS;

    fn process_events<Callback>(
        &mut self,
        readiness: calloop::Readiness,
        token: calloop::Token,
        callback: Callback,
    ) -> Result<calloop::PostAction, Self::Error>
    where
        Callback: FnMut(Self::Event, &mut Self::Metadata) -> Self::Ret,
    {
        let action = self.inner.process_events(readiness, token, callback)?;
        if matches!(action, calloop::PostAction::Remove) {
            self.ended.set(true);
        }
        Ok(action)
    }

    fn register(
        &mut self,
        poll: &mut calloop::Poll,
        token_factory: &mut calloop::TokenFactory,
    ) -> calloop::Result<()> {
        self.inner.register(poll, token_factory)
    }

    fn reregister(
        &mut self,
        poll: &mut calloop::Poll,
        token_factory: &mut calloop::TokenFactory,
    ) -> calloop::Result<()> {
        self.inner.reregister(poll, token_factory)
    }

    fn unregister(&mut self, poll: &mut calloop::Poll) -> calloop::Result<()> {
        self.inner.unregister(poll)
    }

    fn before_sleep(&mut self) -> calloop::Result<Option<(calloop::Readiness, calloop::Token)>> {
        self.inner.before_sleep()
    }

    fn before_handle_events(&mut self, events: calloop::EventIterator<'_>) {
        self.inner.before_handle_events(events);
    }
}

/// A stream polled on the event loop, each item handed to a callback.
///
/// It runs until the stream ends or this is dropped.
#[derive(Debug)]
pub struct StreamSource<State: 'static> {
    /// The executor polling the stream, registered with the loop.
    _executor: EventSource<State>,
}

impl<State: 'static> StreamSource<State> {
    /// Polls `stream` on the loop, calling `callback` with each item.
    ///
    /// # Errors
    ///
    /// Returns an error if the executor cannot be created or registered.
    #[track_caller]
    pub fn start<Item: 'static>(
        handle: &LoopHandle<'static, State>,
        ledger: &ResourceLedger,
        stream: impl Stream<Item = Item> + 'static,
        mut callback: impl FnMut(Item, &mut State) + 'static,
    ) -> Result<Self, calloop::Error> {
        // The executor runs futures to one output each, so each future
        // waits for one item and hands the stream back with it, to be
        // scheduled again.
        let (executor, scheduler) = executor::<NextItem<Item>>()?;
        let stream: PendingStream<Item> = Box::pin(stream);
        Self::schedule_next(&scheduler, stream);
        let source = EventSource::insert(
            handle,
            ledger,
            executor,
            move |(item, stream), (), state| {
                if let Some(item) = item {
                    callback(item, state);
                    Self::schedule_next(&scheduler, stream);
                }
            },
        )
        .map_err(|error| error.error)?;
        Ok(Self { _executor: source })
    }

    /// Schedules waiting for `stream`'s next item.
    fn schedule_next<Item: 'static>(
        scheduler: &Scheduler<NextItem<Item>>,
        mut stream: PendingStream<Item>,
    ) {
        // The executor is gone only once the source is dropped, and with
        // it the wish for more items.
        let _ = scheduler.schedule(async move { (stream.next().await, stream) });
    }
}

/// A stream whose items a [`StreamSource`] waits for.
type PendingStream<Item> = Pin<Box<dyn Stream<Item = Item>>>;

/// A stream's next item, if it has not ended, and the stream.
type NextItem<Item> = (Option<Item>, PendingStream<Item>);

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use calloop::EventLoop;
    use calloop::ping::make_ping;

    use super::*;

    /// What a test's callbacks record.
    type Events = Vec<&'static str>;

    /// How long a test waits for a timer it expects to have fired.
    const TIMER_WAIT: Duration = Duration::from_millis(50);

    /// A fence a test signals, that can be polled and, if it has one,
    /// waited for through a descriptor.
    #[derive(Debug)]
    struct TestFence {
        /// Whether the fence is signaled.
        is_signaled: std::sync::atomic::AtomicBool,
        /// What becomes readable when it is.
        reader: std::os::fd::OwnedFd,
        /// Whether it can be exported.
        is_exportable: bool,
    }

    impl smithay::backend::renderer::sync::Fence for TestFence {
        fn is_signaled(&self) -> bool {
            self.is_signaled.load(std::sync::atomic::Ordering::SeqCst)
        }

        fn wait(&self) -> Result<(), smithay::backend::renderer::sync::Interrupted> {
            Ok(())
        }

        fn is_exportable(&self) -> bool {
            self.is_exportable
        }

        fn export(&self) -> Option<std::os::fd::OwnedFd> {
            self.is_exportable
                .then(|| self.reader.try_clone().ok())
                .flatten()
        }
    }

    /// Returns a point that is reached when the returned function is called.
    ///
    /// It also returns whether it has a descriptor to be waited for by.
    fn point(is_exportable: bool) -> (SyncPoint, impl FnOnce()) {
        let (reader, mut writer) = std::io::pipe().expect("the system has descriptors to spare");
        let fence = Arc::new(TestFence {
            is_signaled: std::sync::atomic::AtomicBool::new(false),
            reader: std::os::fd::OwnedFd::from(reader),
            is_exportable,
        });
        let signal = Arc::clone(&fence);
        let point = SyncPoint::from(ArcFence(fence));
        (point, move || {
            signal
                .is_signaled
                .store(true, std::sync::atomic::Ordering::SeqCst);
            std::io::Write::write_all(&mut writer, b"x")
                .expect("a pipe's other end is open while the test writes");
        })
    }

    /// Lets a shared test fence be a sync point.
    #[derive(Debug)]
    struct ArcFence(Arc<TestFence>);

    impl smithay::backend::renderer::sync::Fence for ArcFence {
        fn is_signaled(&self) -> bool {
            self.0.is_signaled()
        }

        fn wait(&self) -> Result<(), smithay::backend::renderer::sync::Interrupted> {
            self.0.wait()
        }

        fn is_exportable(&self) -> bool {
            self.0.is_exportable()
        }

        fn export(&self) -> Option<std::os::fd::OwnedFd> {
            self.0.export()
        }
    }

    #[rstest::rstest]
    fn work_waiting_for_the_gpu_runs_once_it_is_reached(
        #[values(false, true)] is_exportable: bool,
    ) {
        let mut event_loop: EventLoop<'static, Events> =
            EventLoop::try_new().expect("the system has an epoll descriptor to spare");
        let ledger = ResourceLedger::new();
        let (point, reach) = point(is_exportable);
        let wait = GpuWait::until(
            &event_loop.handle(),
            &ledger,
            "test",
            point,
            |events: &mut Events| {
                events.push("reached");
            },
        )
        .expect("the wait registers");
        let mut events = Events::new();

        event_loop
            .dispatch(TIMER_WAIT, &mut events)
            .expect("the test's event sources do not fail");
        assert!(events.is_empty(), "not before: {events:?}");
        assert!(!wait.is_done());

        reach();
        for _ in 0..20 {
            event_loop
                .dispatch(TIMER_WAIT, &mut events)
                .expect("the test's event sources do not fail");
            if wait.is_done() {
                break;
            }
        }
        assert_eq!(events, ["reached"]);
        assert!(wait.is_done());
        event_loop
            .dispatch(TIMER_WAIT, &mut events)
            .expect("the test's event sources do not fail");
        assert_eq!(events, ["reached"], "once");
    }

    #[test]
    fn work_waiting_for_a_point_already_reached_runs_on_the_next_turn() {
        let mut event_loop: EventLoop<'static, Events> =
            EventLoop::try_new().expect("the system has an epoll descriptor to spare");
        let ledger = ResourceLedger::new();
        let wait = GpuWait::until(
            &event_loop.handle(),
            &ledger,
            "test",
            SyncPoint::signaled(),
            |events: &mut Events| events.push("reached"),
        )
        .expect("the wait registers");
        let mut events = Events::new();
        event_loop
            .dispatch(TIMER_WAIT, &mut events)
            .expect("the test's event sources do not fail");
        assert_eq!(events, ["reached"]);
        assert!(wait.is_done());
    }

    #[test]
    fn work_waiting_for_the_gpu_does_not_run_once_dropped() {
        let mut event_loop: EventLoop<'static, Events> =
            EventLoop::try_new().expect("the system has an epoll descriptor to spare");
        let ledger = ResourceLedger::new();
        let (point, reach) = point(true);
        let wait = GpuWait::until(
            &event_loop.handle(),
            &ledger,
            "test",
            point,
            |events: &mut Events| {
                events.push("reached");
            },
        )
        .expect("the wait registers");
        drop(wait);
        reach();
        let mut events = Events::new();
        event_loop
            .dispatch(TIMER_WAIT, &mut events)
            .expect("the test's event sources do not fail");
        assert_eq!(events, Events::new());
    }

    #[test]
    fn a_source_fires_while_held_and_is_removed_when_dropped() {
        let mut event_loop: EventLoop<'static, Events> =
            EventLoop::try_new().expect("the system has an epoll descriptor to spare");
        let ledger = ResourceLedger::new();
        let (ping, ping_source) = make_ping().expect("a ping source");
        let source = EventSource::insert(
            &event_loop.handle(),
            &ledger,
            ping_source,
            |(), (), events: &mut Events| {
                events.push("pinged");
            },
        )
        .expect("the ping registers");
        let mut events = Events::new();

        ping.ping();
        event_loop
            .dispatch(Duration::ZERO, &mut events)
            .expect("the test's event sources do not fail");
        assert_eq!(events, ["pinged"]);
        assert_eq!(ledger.count(ResourceKind::EventSource).live, 1);

        drop(source);
        ping.ping();
        event_loop
            .dispatch(Duration::ZERO, &mut events)
            .expect("the test's event sources do not fail");
        assert_eq!(events, ["pinged"], "a dropped source no longer fires");
        assert_eq!(ledger.count(ResourceKind::EventSource).live, 0);
    }

    #[test]
    fn an_ending_source_says_when_it_ended() {
        use std::io::Write as _;

        let mut event_loop: EventLoop<'static, Events> =
            EventLoop::try_new().expect("the system has an epoll descriptor to spare");
        let ledger = ResourceLedger::new();
        let (mut writer, reader) =
            std::os::unix::net::UnixStream::pair().expect("the system has descriptors to spare");
        let generic =
            calloop::generic::Generic::new(reader, calloop::Interest::READ, calloop::Mode::Level);
        let source = EndingSource::insert(
            &event_loop.handle(),
            &ledger,
            generic,
            |_readiness, _reader, events: &mut Events| {
                events.push("hung up");
                Ok(calloop::PostAction::Remove)
            },
        )
        .expect("the source registers");
        let mut events = Events::new();
        event_loop
            .dispatch(Duration::ZERO, &mut events)
            .expect("the test's event sources do not fail");
        assert!(!source.has_ended());

        writer
            .write_all(b"x")
            .expect("a pipe's other end is open while the test writes");
        event_loop
            .dispatch(Duration::ZERO, &mut events)
            .expect("the test's event sources do not fail");
        assert_eq!(events, ["hung up"]);
        assert!(source.has_ended());
        drop(source);
        assert_eq!(ledger.count(ResourceKind::EventSource).live, 0);
    }

    #[test]
    fn a_timer_fires_once() {
        let mut event_loop: EventLoop<'static, Events> =
            EventLoop::try_new().expect("the system has an epoll descriptor to spare");
        let ledger = ResourceLedger::new();
        let timer = Timer::once(
            &event_loop.handle(),
            &ledger,
            Duration::from_millis(1),
            |events: &mut Events| {
                events.push("fired");
            },
        )
        .expect("the timer registers");
        let mut events = Events::new();
        assert!(!timer.has_fired());
        event_loop
            .dispatch(TIMER_WAIT, &mut events)
            .expect("the test's event sources do not fail");
        event_loop
            .dispatch(TIMER_WAIT, &mut events)
            .expect("the test's event sources do not fail");
        assert_eq!(events, ["fired"]);
        assert!(timer.has_fired());
        drop(timer);
        assert_eq!(ledger.count(ResourceKind::EventSource).live, 0);
    }

    #[test]
    fn a_timer_dropped_while_its_event_waits_never_fires() {
        let mut event_loop: EventLoop<'static, Events> =
            EventLoop::try_new().expect("the system has an epoll descriptor to spare");
        let ledger = ResourceLedger::new();
        let handle = event_loop.handle();
        let victim: Rc<std::cell::RefCell<Option<Timer<Events>>>> = Rc::default();
        let victim_in_callback = Rc::clone(&victim);
        let first = Timer::once(
            &handle,
            &ledger,
            Duration::ZERO,
            move |events: &mut Events| {
                events.push("first");
                victim_in_callback.borrow_mut().take();
            },
        )
        .expect("the timer registers");
        *victim.borrow_mut() = Some(
            Timer::once(&handle, &ledger, Duration::ZERO, |events: &mut Events| {
                events.push("second");
            })
            .expect("the timer registers"),
        );
        let mut events = Events::new();
        for _ in 0..3 {
            event_loop
                .dispatch(TIMER_WAIT, &mut events)
                .expect("the test's event sources do not fail");
        }
        // Whichever event the loop handles first, a timer dropped before
        // its own was handled does not run.
        if events.first() == Some(&"first") {
            assert_eq!(events, ["first"]);
        }
        assert!(first.has_fired() || events.contains(&"second"));
    }

    #[test]
    fn dropping_a_timer_before_it_fires_cancels_it() {
        let mut event_loop: EventLoop<'static, Events> =
            EventLoop::try_new().expect("the system has an epoll descriptor to spare");
        let ledger = ResourceLedger::new();
        let timer = Timer::once(
            &event_loop.handle(),
            &ledger,
            Duration::from_millis(5),
            |events: &mut Events| {
                events.push("fired");
            },
        )
        .expect("the timer registers");
        drop(timer);
        let mut events = Events::new();
        event_loop
            .dispatch(TIMER_WAIT, &mut events)
            .expect("the test's event sources do not fail");
        assert_eq!(events, Events::new(), "a canceled timer never fires");
    }

    #[test]
    fn a_stream_source_hands_over_each_item_until_the_stream_ends() {
        let mut event_loop: EventLoop<'static, Events> =
            EventLoop::try_new().expect("the system has an epoll descriptor to spare");
        let ledger = ResourceLedger::new();
        let items = futures_util::stream::iter(["first", "second"]);
        let source = StreamSource::start(
            &event_loop.handle(),
            &ledger,
            items,
            |item, events: &mut Events| events.push(item),
        )
        .expect("the stream registers");
        let mut events = Events::new();
        for _ in 0..3 {
            event_loop
                .dispatch(Duration::ZERO, &mut events)
                .expect("the test's event sources do not fail");
        }
        assert_eq!(events, ["first", "second"]);
        drop(source);
        assert_eq!(ledger.count(ResourceKind::EventSource).live, 0);
    }

    #[test]
    fn a_repeating_timer_fires_until_dropped() {
        let mut event_loop: EventLoop<'static, Events> =
            EventLoop::try_new().expect("the system has an epoll descriptor to spare");
        let ledger = ResourceLedger::new();
        let timer = RepeatingTimer::start(
            &event_loop.handle(),
            &ledger,
            Duration::from_millis(1),
            Duration::from_millis(1),
            |events: &mut Events| {
                events.push("fired");
            },
        )
        .expect("the timer registers");
        let mut events = Events::new();
        while events.len() < 3 {
            event_loop
                .dispatch(TIMER_WAIT, &mut events)
                .expect("the test's event sources do not fail");
        }
        drop(timer);
        assert_eq!(ledger.count(ResourceKind::EventSource).live, 0);
        let fired = events.len();
        event_loop
            .dispatch(TIMER_WAIT, &mut events)
            .expect("the test's event sources do not fail");
        assert_eq!(events.len(), fired, "a dropped timer stops firing");
    }
}
