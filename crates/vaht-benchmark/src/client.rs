//! The program whose windows load a compositor.
//!
//! Its windows draw nothing: each hands over a buffer it filled once, again and
//! again, when the compositor says it may draw. What a frame costs is then the
//! compositor's work alone. It uses only what every compositor offers.

mod buffers;
mod state;

use std::io;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::Context as _;
use nix::errno::Errno;
use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
use serde::{Deserialize, Serialize};
use smithay_client_toolkit::reexports::client::globals::registry_queue_init;
use smithay_client_toolkit::reexports::client::{Connection, EventQueue};

use self::state::ClientState;
use crate::frames::{FrameLog, FrameSummary};
use crate::output_mode::Mode;
use crate::size::Size;

/// How windows look.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WindowKind {
    /// Floating, of [`Client::WINDOW_SIZE`].
    Normal,
    /// Covering an output.
    Fullscreen,
}

/// Where the memory of the windows' buffers is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, strum::Display)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum BufferKind {
    /// In the GPU's, as games and most toolkits have it.
    #[strum(to_string = "GPU memory")]
    Gpu,
    /// In memory shared with the compositor, which copies it to the GPU.
    #[strum(to_string = "shared memory")]
    Shared,
}

/// An output that is on, as the compositor tells it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct ShownOutput {
    /// Its connector, or what the compositor calls it.
    pub(crate) name: String,
    /// The mode it shows.
    pub(crate) mode: Mode,
}

/// A client connected to a compositor.
#[derive(Debug)]
pub(crate) struct Client {
    /// Its events.
    queue: EventQueue<ClientState>,
    /// What it knows and has.
    state: ClientState,
}

impl Client {
    /// The size of a normal window.
    pub(crate) const WINDOW_SIZE: Size = Size {
        width: 200,
        height: 120,
    };

    /// The application id of its windows, by which compositors are told to let
    /// them float.
    const APPLICATION_ID: &str = "vaht-benchmark";

    /// How long the compositor has to do what it is asked.
    const PATIENCE: Duration = Duration::from_secs(20);

    /// Connects to the compositor at `socket`.
    ///
    /// # Errors
    ///
    /// Returns an error if it does not answer, or lacks a protocol needed.
    pub(crate) fn connect(socket: &Path) -> anyhow::Result<Self> {
        let stream = connect_when_listening(socket)?;
        let connection =
            Connection::from_socket(stream).context("the compositor's socket failed")?;
        let (globals, mut queue) =
            registry_queue_init(&connection).context("the compositor lists no protocols")?;
        let mut state = ClientState::bind(&globals, &queue.handle())?;
        // The outputs' modes and the clock, and then the kinds of buffer.
        queue.roundtrip(&mut state)?;
        queue.roundtrip(&mut state)?;
        state.choose_buffers();
        Ok(Self { queue, state })
    }

    /// Returns where its windows' buffers are.
    pub(crate) const fn buffer_kind(&self) -> BufferKind {
        self.state.buffer_kind()
    }

    /// Returns the outputs that are on.
    pub(crate) fn outputs(&self) -> Vec<ShownOutput> {
        self.state.shown_outputs()
    }

    /// Returns the mode the output `name` has that is about `wanted`.
    pub(crate) fn offered_mode(&self, name: &str, wanted: &Mode) -> Option<Mode> {
        self.state
            .modes_of(name)
            .into_iter()
            .find(|mode| wanted.is_about(mode))
    }

    /// Waits until the output `name` alone is on, in a mode about `wanted`.
    ///
    /// # Errors
    ///
    /// Returns an error naming the outputs if that does not happen in time.
    pub(crate) fn wait_for_output(&mut self, name: &str, wanted: &Mode) -> anyhow::Result<()> {
        let is_shown = self.dispatch_until(Self::PATIENCE, |state| {
            let outputs = state.shown_outputs();
            matches!(outputs.as_slice(), [only]
                if only.name == name && wanted.is_about(&only.mode))
        })?;
        anyhow::ensure!(
            is_shown,
            "it did not change to {name} at {wanted} alone, but shows {:?}",
            self.outputs()
        );
        Ok(())
    }

    /// Waits until the only output is `wanted` large.
    ///
    /// # Errors
    ///
    /// Returns an error naming the outputs if that does not happen in time.
    pub(crate) fn wait_for_size(&mut self, wanted: Size) -> anyhow::Result<()> {
        let is_shown = self.dispatch_until(Self::PATIENCE, |state| {
            matches!(state.shown_outputs().as_slice(), [only] if only.mode.size() == wanted)
        })?;
        anyhow::ensure!(
            is_shown,
            "its window did not change to {wanted:?}, but shows {:?}",
            self.outputs()
        );
        Ok(())
    }

    /// Opens `count` windows, and waits until each has shown.
    ///
    /// # Errors
    ///
    /// Returns an error if they do not show in time.
    pub(crate) fn open_windows(&mut self, count: usize, kind: WindowKind) -> anyhow::Result<()> {
        let handle = self.queue.handle();
        for _ in 0..count {
            self.state.open_window(&handle, Self::APPLICATION_ID, kind);
        }
        let are_shown = self.dispatch_until(Self::PATIENCE, ClientState::have_all_shown)?;
        anyhow::ensure!(
            are_shown,
            "{} of {count} windows never showed",
            self.state.unshown_count()
        );
        Ok(())
    }

    /// Closes every window, and waits until the compositor knows.
    ///
    /// # Errors
    ///
    /// Returns an error if the compositor has gone.
    pub(crate) fn close_windows(&mut self) -> anyhow::Result<()> {
        self.state.close_windows();
        self.queue.roundtrip(&mut self.state)?;
        Ok(())
    }

    /// Has every window show a new frame each time it may, from now on.
    pub(crate) fn animate(&mut self) {
        self.state.animate();
    }

    /// Forgets the frames shown so far.
    pub(crate) fn forget_frames(&mut self) {
        self.state.forget_frames();
    }

    /// Returns what the frames shown since [`Self::forget_frames`] amount to
    /// over `measured`; none if none showed.
    pub(crate) fn frames(&self, measured: Duration) -> Option<FrameSummary> {
        FrameLog::summarize(self.state.frame_logs(), measured)
    }

    /// Answers the compositor for `duration`, and returns how long that was.
    ///
    /// # Errors
    ///
    /// Returns an error if the compositor has gone.
    pub(crate) fn run_for(&mut self, duration: Duration) -> anyhow::Result<Duration> {
        let started = Instant::now();
        self.dispatch_until(duration, |_| false)?;
        Ok(started.elapsed())
    }

    /// Answers the compositor until `is_done` holds or `patience` runs out, and
    /// returns whether it held.
    ///
    /// # Errors
    ///
    /// Returns an error if the compositor has gone, or a window cannot be drawn.
    fn dispatch_until(
        &mut self,
        patience: Duration,
        is_done: impl Fn(&ClientState) -> bool,
    ) -> anyhow::Result<bool> {
        let deadline = Instant::now() + patience;
        loop {
            self.queue
                .dispatch_pending(&mut self.state)
                .context("the compositor closed the connection")?;
            let handle = self.queue.handle();
            self.state.draw_waiting(&handle)?;
            if is_done(&self.state) {
                return Ok(true);
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(false);
            }
            self.queue
                .flush()
                .context("the compositor closed the connection")?;
            if let Some(guard) = self.queue.prepare_read() {
                let mut waits = [PollFd::new(guard.connection_fd(), PollFlags::POLLIN)];
                // Rounded up, so that the last wait does not return early.
                let timeout =
                    PollTimeout::try_from(left.as_millis() + 1).unwrap_or(PollTimeout::MAX);
                match poll(&mut waits, timeout) {
                    // A read that fails shows as an error at the next dispatch.
                    Ok(ready) if ready > 0 => drop(guard.read()),
                    Ok(_) | Err(Errno::EINTR) => {}
                    Err(error) => return Err(error.into()),
                }
            }
        }
    }
}

/// Connects to `socket`, which there is but may not listen yet.
///
/// # Errors
///
/// Returns an error if it does not listen in time.
fn connect_when_listening(socket: &Path) -> anyhow::Result<UnixStream> {
    /// Between making a socket and listening on it a compositor does nothing.
    const LISTENING_DELAY: Duration = Duration::from_secs(1);
    let deadline = Instant::now() + LISTENING_DELAY;
    loop {
        match UnixStream::connect(socket) {
            Ok(stream) => {
                return Ok(stream);
            }
            // Nothing tells when a socket starts to listen.
            Err(error)
                if error.kind() == io::ErrorKind::ConnectionRefused
                    && Instant::now() < deadline =>
            {
                std::thread::yield_now();
            }
            Err(error) => {
                return Err(error)
                    .with_context(|| format!("could not connect to {}", socket.display()));
            }
        }
    }
}
