//! GTK as each of vaht's windows starts it, and the way work done on other
//! threads reaches it.
//!
//! [`Toolkit`] names the program for the compositor, starts GTK, colors the
//! windows as vaht says ([`Appearance`]), and runs the main loop until the
//! window closes. GTK is used from the thread that started it alone, so a
//! thread that talks to vaht hands what it learns to a [`MainLoopQueue`].

use futures_channel::mpsc::{self, UnboundedSender};
use futures_util::StreamExt as _;
use gtk::glib;
use gtk::prelude::*;

use crate::appearance::Appearance;

/// GTK, started for one window.
#[derive(Debug)]
pub(crate) struct Toolkit {
    /// What runs until the window closes.
    main_loop: glib::MainLoop,
    /// The windows' colors, followed while the program runs.
    _appearance: Appearance,
}

impl Toolkit {
    /// Starts GTK for a window whose application id is `app_id`, which window
    /// rules match.
    ///
    /// # Errors
    ///
    /// Returns an error if GTK cannot start, as when there is no display.
    pub(crate) fn start(app_id: &str) -> Result<Self, ToolkitError> {
        // GTK gives the compositor the program's name as the application id.
        glib::set_prgname(Some(app_id));
        gtk::init().map_err(ToolkitError::Start)?;
        let display = gtk::gdk::Display::default().ok_or(ToolkitError::NoDisplay)?;
        Ok(Self {
            main_loop: glib::MainLoop::new(None, false),
            _appearance: Appearance::follow(&display),
        })
    }

    /// Shows `window` and runs until it closes.
    pub(crate) fn run(&self, window: &impl IsA<gtk::Window>) {
        let main_loop = self.main_loop.clone();
        window.connect_close_request(move |_| {
            main_loop.quit();
            glib::Propagation::Proceed
        });
        window.present();
        self.main_loop.run();
    }
}

/// Why GTK could not start.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ToolkitError {
    /// GTK would not start.
    #[error("GTK cannot start (is there a Wayland display?)")]
    Start(#[source] glib::BoolError),
    /// GTK started with no display to show a window on.
    #[error("GTK has no display to show a window on")]
    NoDisplay,
}

/// Values sent from any thread to a function run on the main loop, where GTK
/// may be used.
#[derive(Debug)]
pub(crate) struct MainLoopQueue<T> {
    /// Where the values go in.
    sender: UnboundedSender<T>,
}

impl<T: 'static> MainLoopQueue<T> {
    /// Returns a queue whose values `receive` is given, one at a time and in
    /// order, on the main loop of the thread GTK runs on.
    ///
    /// It must be made on that thread. It ends when every sender is gone.
    pub(crate) fn new(mut receive: impl FnMut(T) + 'static) -> Self {
        let (sender, mut values) = mpsc::unbounded();
        glib::spawn_future_local(async move {
            while let Some(value) = values.next().await {
                receive(value);
            }
        });
        Self { sender }
    }

    /// Returns a way in, for another thread.
    #[must_use]
    pub(crate) fn sender(&self) -> UnboundedSender<T> {
        self.sender.clone()
    }
}

/// Word from another thread that something waits for the main loop, as a
/// line to vaht gives when an update arrives.
///
/// It is made before what it wakes, which needs the waking to be made.
#[derive(Debug)]
pub(crate) struct Wakeups {
    /// Where the word goes in.
    sender: UnboundedSender<()>,
    /// Where it comes out, until [`Wakeups::follow`] takes it.
    receiver: mpsc::UnboundedReceiver<()>,
}

impl Wakeups {
    /// Returns wakeups no one follows yet.
    pub(crate) fn new() -> Self {
        let (sender, receiver) = mpsc::unbounded();
        Self { sender, receiver }
    }

    /// Returns what wakes the main loop, from any thread.
    pub(crate) fn waker(&self) -> impl Fn() + Send + Sync + Clone + 'static {
        let sender = self.sender.clone();
        move || {
            // The window may have closed.
            let _gone = sender.unbounded_send(());
        }
    }

    /// Calls `woken` on the main loop of the thread GTK runs on, once for
    /// each wakeup, from now on.
    ///
    /// It must be called on that thread.
    pub(crate) fn follow(self, mut woken: impl FnMut() + 'static) {
        let Self {
            sender: _,
            mut receiver,
        } = self;
        glib::spawn_future_local(async move {
            while receiver.next().await.is_some() {
                woken();
            }
        });
    }
}
