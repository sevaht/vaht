//! The threads behind a window's line to vaht, so that it never waits.
//!
//! One makes the requests in order, one hears the events, and a request whose
//! reply waits for the user has a thread of its own.

use std::sync::{Arc, mpsc};
use std::thread;

use vaht_ipc::{Client, ClientError, Event, EventKind, Reply, Request};

use crate::link::unexpected;

/// The line: commands of type `C` go to vaht, updates of type `U` come back.
pub(crate) struct Threads<C, U> {
    /// Commands to the thread that makes the requests.
    commands: mpsc::Sender<C>,
    /// Where the threads put their updates.
    sender: mpsc::Sender<U>,
    /// Updates from them.
    updates: mpsc::Receiver<U>,
    /// Has the window painted again, to read an update.
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl<C: Send + 'static, U: Send + 'static> Threads<C, U> {
    /// Connects to the vaht this runs under for the window `program`.
    ///
    /// Each command sent is given to `serve`, whose updates come back; each
    /// of `events` vaht sends is a command where `on_event` makes it one.
    /// `wake` is called whenever an update may have arrived.
    ///
    /// # Errors
    ///
    /// Returns why vaht cannot be reached.
    pub(crate) fn connect(
        program: &str,
        events: Vec<EventKind>,
        wake: impl Fn() + Send + Sync + 'static,
        on_event: fn(Event) -> Option<C>,
        serve: fn(&mut Client, &C) -> Vec<U>,
    ) -> Result<Self, ClientError> {
        let mut requests = Client::connect_from_environment()?;
        let mut hearing = Client::connect_from_environment()?;
        hearing.subscribe(events)?;
        let repaint: Arc<dyn Fn() + Send + Sync> = Arc::new(wake);
        let (commands, command_queue) = mpsc::channel();
        let (sender, updates) = mpsc::channel();
        let heard = commands.clone();
        let after_events = Arc::clone(&repaint);
        let _events = thread::Builder::new()
            .name(format!("{program} events"))
            .spawn(move || {
                while let Ok(event) = hearing.next_event() {
                    if let Some(command) = on_event(event) {
                        if heard.send(command).is_err() {
                            return;
                        }
                        after_events();
                    }
                }
            });
        let told = sender.clone();
        let after_requests = Arc::clone(&repaint);
        let _requests = thread::Builder::new()
            .name(format!("{program} requests"))
            .spawn(move || {
                for command in command_queue {
                    let sent = serve(&mut requests, &command)
                        .into_iter()
                        .all(|update| told.send(update).is_ok());
                    after_requests();
                    if !sent {
                        return;
                    }
                }
            });
        Ok(Self {
            commands,
            sender,
            updates,
            wake: repaint,
        })
    }

    /// Passes `command` on to vaht.
    pub(crate) fn send(&self, command: C) {
        // The thread ends only when vaht does, which the window learns of
        // from an update; a command sent meanwhile has nowhere to go.
        let _gone = self.commands.send(command);
    }

    /// Returns the next update, if one has arrived.
    pub(crate) fn receive(&self) -> Option<U> {
        self.updates.try_recv().ok()
    }

    /// Makes `request` on a connection and thread of its own, since its reply
    /// waits for the user.
    ///
    /// `told` makes an update of the reply.
    ///
    /// `unstarted` is sent if there is no thread to be had.
    pub(crate) fn wait_for(
        &self,
        request: Request,
        told: fn(Result<Reply, String>) -> U,
        unstarted: U,
    ) {
        let sender = self.sender.clone();
        let wake = Arc::clone(&self.wake);
        let spawned = thread::Builder::new()
            .name("vaht waiting request".to_owned())
            .spawn(move || {
                let reply = Client::connect_from_environment()
                    .and_then(|mut client| client.request(&request))
                    .map_err(|error| error.to_string());
                // The window may have closed meanwhile.
                if sender.send(told(reply)).is_ok() {
                    wake();
                }
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "no thread to wait for a reply on");
            let _gone = self.sender.send(unstarted);
            (self.wake)();
        }
    }
}

/// Returns what to say of `reply`, which is not the one asked for.
pub(crate) fn refusal(reply: &Reply) -> String {
    if let Reply::Error { message } = reply {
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
pub(crate) fn change(client: &mut Client, request: &Request) -> Result<(), String> {
    match client.request(request) {
        Ok(Reply::Done {}) => Ok(()),
        Ok(reply) => Err(refusal(&reply)),
        Err(error) => Err(error.to_string()),
    }
}

/// Returns what vaht could not use of its configuration files.
///
/// # Errors
///
/// Returns why vaht did not say.
pub(crate) fn problems(client: &mut Client) -> Result<Vec<String>, String> {
    match client.request(&Request::ConfigFiles {}) {
        Ok(Reply::ConfigFiles { problems, .. }) => Ok(problems),
        Ok(reply) => Err(refusal(&reply)),
        Err(error) => Err(error.to_string()),
    }
}
