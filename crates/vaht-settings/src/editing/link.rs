//! A window's line to vaht, served on GTK's main loop so that the window
//! never waits.
//!
//! One task makes the requests in order, one hears the events, and a request
//! whose reply waits for the user has a task and a connection of its own.
//! Each window says what its line does as a [`Service`].

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use futures_channel::mpsc::{self, UnboundedReceiver, UnboundedSender};
use futures_util::StreamExt as _;
use gtk::glib;
use vaht_ipc::{ClientError, Event, EventKind, Reply, Request};

use crate::connection::Connection;
use crate::link::unexpected;

/// What an event vaht sent is to the window.
#[derive(Debug)]
pub(crate) enum Heard<C, U> {
    /// A command, to carry out in its turn.
    Command(C),
    /// An update, to tell the window as it is.
    Update(U),
}

/// What a window's line does: the commands it carries out, the updates it
/// tells the window, and the events it follows.
pub(crate) trait Service: 'static {
    /// What the window asks.
    type Command: 'static;
    /// What it is told.
    type Update: 'static;

    /// Returns the events followed.
    fn events(&self) -> Vec<EventKind>;

    /// Returns what `event` is to the window.
    fn heard(&self, event: Event) -> Heard<Self::Command, Self::Update>;

    /// Returns what is asked of vaht before the first command, on
    /// `connection`.
    async fn opening(&self, connection: &Connection) -> Vec<Self::Update> {
        // By default nothing is asked, so the connection is not used.
        let _ = connection;
        Vec::new()
    }

    /// Carries out `command` on `connection`, and returns what the window
    /// should be told.
    async fn serve(&self, connection: &Connection, command: Self::Command) -> Vec<Self::Update>;
}

/// The line: commands of `S` go to vaht, its updates come back.
pub(crate) struct Line<S: Service> {
    /// Commands to the task that makes the requests. It may be used from
    /// any thread.
    commands: UnboundedSender<S::Command>,
    /// Where the tasks put their updates.
    sender: UnboundedSender<S::Update>,
    /// Updates from them.
    updates: RefCell<UnboundedReceiver<S::Update>>,
    /// Has the window read the updates.
    wake: Rc<dyn Fn()>,
}

impl<S: Service> std::fmt::Debug for Line<S> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Line").finish_non_exhaustive()
    }
}

impl<S: Service> Line<S> {
    /// Connects to the vaht this runs under, for `service`.
    ///
    /// `wake` is called on the main loop after updates arrive.
    ///
    /// It subscribes to the events at once, and so must be called before
    /// the main loop runs, as a window opens.
    ///
    /// # Errors
    ///
    /// Returns why vaht cannot be reached.
    pub(crate) fn connect(service: S, wake: impl Fn() + 'static) -> Result<Self, ClientError> {
        let requests = Connection::open()?;
        let hearing = Connection::open()?;
        glib::MainContext::default().block_on(hearing.subscribe(service.events()))?;
        let service = Rc::new(service);
        let wake: Rc<dyn Fn()> = Rc::new(wake);
        let (commands, mut command_queue) = mpsc::unbounded();
        let (sender, updates) = mpsc::unbounded();
        let heard = commands.clone();
        let told = sender.clone();
        let after_events = Rc::clone(&wake);
        let listener = Rc::clone(&service);
        glib::spawn_future_local(async move {
            while let Ok(event) = hearing.next_event().await {
                let is_heard = match listener.heard(event) {
                    Heard::Command(command) => heard.unbounded_send(command).is_ok(),
                    Heard::Update(update) => {
                        let is_told = told.unbounded_send(update).is_ok();
                        after_events();
                        is_told
                    }
                };
                if !is_heard {
                    return;
                }
            }
        });
        let told = sender.clone();
        let after_requests = Rc::clone(&wake);
        glib::spawn_future_local(async move {
            let opening = service.opening(&requests).await;
            if !Self::tell(&told, opening) {
                return;
            }
            after_requests();
            while let Some(command) = command_queue.next().await {
                let updates = service.serve(&requests, command).await;
                let is_told = Self::tell(&told, updates);
                after_requests();
                if !is_told {
                    return;
                }
            }
        });
        Ok(Self {
            commands,
            sender,
            updates: RefCell::new(updates),
            wake,
        })
    }

    /// Puts `updates` where the window reads them; returns whether the
    /// window is still there to.
    fn tell(told: &UnboundedSender<S::Update>, updates: Vec<S::Update>) -> bool {
        updates
            .into_iter()
            .all(|update| told.unbounded_send(update).is_ok())
    }

    /// Passes `command` on to vaht.
    pub(crate) fn send(&self, command: S::Command) {
        // The task ends only when vaht does, which the window learns of from
        // an update; a command sent meanwhile has nowhere to go.
        let _gone = self.commands.unbounded_send(command);
    }

    /// Returns what passes commands on to vaht from another thread, as
    /// [`Line::send`] does.
    pub(crate) fn commands(&self) -> UnboundedSender<S::Command> {
        self.commands.clone()
    }

    /// Returns the next update, if one has arrived.
    pub(crate) fn receive(&self) -> Option<S::Update> {
        self.updates.borrow_mut().try_recv().ok()
    }

    /// Returns the next update, running the main loop until `deadline` for
    /// one: what a window waits for before it is first drawn.
    ///
    /// It must be called before the main loop runs.
    pub(crate) fn wait(&self, deadline: Instant) -> Option<S::Update> {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let mut updates = self.updates.borrow_mut();
        glib::MainContext::default().block_on(async {
            let next = std::pin::pin!(updates.next());
            let timeout = std::pin::pin!(glib::timeout_future(remaining));
            match futures_util::future::select(next, timeout).await {
                futures_util::future::Either::Left((update, _)) => update,
                futures_util::future::Either::Right(((), _)) => None,
            }
        })
    }

    /// Makes `request` on a connection of its own, since its reply waits for
    /// the user.
    ///
    /// `told` makes an update of the reply.
    pub(crate) fn wait_for(&self, request: Request, told: fn(Result<Reply, String>) -> S::Update) {
        let sender = self.sender.clone();
        let wake = Rc::clone(&self.wake);
        glib::spawn_future_local(async move {
            let reply = match Connection::open() {
                Ok(connection) => connection
                    .request(&request)
                    .await
                    .map_err(|error| error.to_string()),
                Err(error) => Err(error.to_string()),
            };
            // The window may have closed meanwhile.
            if sender.unbounded_send(told(reply)).is_ok() {
                wake();
            }
        });
    }
}

/// Returns what to say of `reply`, which is not the one asked for.
pub(crate) fn refusal(reply: &Reply) -> String {
    if let Reply::Error { message, .. } = reply {
        message.clone()
    } else {
        unexpected(reply)
    }
}

/// Makes `request`, which changes something.
///
/// # Errors
///
/// Returns why vaht did not.
pub(crate) async fn change(connection: &Connection, request: &Request) -> Result<(), String> {
    match connection.request(request).await {
        Ok(Reply::Done {} | Reply::Ran { .. }) => Ok(()),
        Ok(reply) => Err(refusal(&reply)),
        Err(error) => Err(error.to_string()),
    }
}

/// Returns what vaht could not use of its configuration files.
///
/// # Errors
///
/// Returns why vaht did not say.
pub(crate) async fn problems(connection: &Connection) -> Result<Vec<String>, String> {
    match connection.request(&Request::ConfigFiles {}).await {
        Ok(Reply::ConfigFiles { problems, .. }) => Ok(problems),
        Ok(reply) => Err(refusal(&reply)),
        Err(error) => Err(error.to_string()),
    }
}

/// Returns what could finish the last word of the command line `line`;
/// none if vaht does not say, and the field is still typed in without them.
pub(crate) async fn completions(connection: &Connection, line: &str) -> Option<Vec<String>> {
    match connection
        .request(&Request::Complete {
            line: line.to_owned(),
        })
        .await
    {
        Ok(Reply::Completions { names }) => Some(names),
        Ok(_) | Err(_) => None,
    }
}
