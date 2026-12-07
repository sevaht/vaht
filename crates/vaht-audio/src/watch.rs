//! Hearing of sinks coming and going, from `pactl subscribe`.

use std::io::{BufRead as _, BufReader};
use std::process::{Child, Command, Stdio};
use std::thread;

use anyhow::{Context as _, Result};

use crate::backend::Pactl;

/// A watch on the sound server's sinks, which ends when dropped.
#[derive(Debug)]
pub struct SinkWatch {
    /// The program that says what happens.
    child: Child,
}

impl Pactl {
    /// Calls `changed` whenever a sink appears or goes away, until the watch
    /// returned is dropped.
    ///
    /// # Errors
    ///
    /// Returns an error if the watch cannot be started.
    #[expect(
        clippy::disallowed_methods,
        reason = "the output of pactl is read: it is no program Launcher starts for a user"
    )]
    pub fn watch_sinks(&self, changed: impl FnMut() + Send + 'static) -> Result<SinkWatch> {
        let mut command = Command::new("pactl");
        // The words are matched, so they are not to be translated.
        command.arg("subscribe").env("LC_ALL", "C");
        SinkWatch::of(command, changed)
    }
}

impl SinkWatch {
    /// Watches the events `command` prints, a line each.
    fn of(mut command: Command, mut changed: impl FnMut() + Send + 'static) -> Result<Self> {
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .context("could not run pactl (the libpulse package)")?;
        let events = child.stdout.take().context("pactl's output is not piped")?;
        let watch = Self { child };
        thread::Builder::new()
            .name("vaht-audio sinks".to_owned())
            .spawn(move || {
                for line in BufReader::new(events).lines().map_while(Result::ok) {
                    if Self::is_arrival_or_departure(&line) {
                        changed();
                    }
                }
            })
            .context("could not start reading pactl")?;
        Ok(watch)
    }

    /// Returns whether `line` says a sink appeared or went away, rather than
    /// that one changed (its volume) or that something else happened.
    fn is_arrival_or_departure(line: &str) -> bool {
        ["Event 'new' on sink #", "Event 'remove' on sink #"]
            .iter()
            .any(|start| line.starts_with(start))
    }
}

impl Drop for SinkWatch {
    fn drop(&mut self) {
        // It may have ended by itself, which is as good.
        let _already_ended = self.child.kill();
        let _status_unused = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;

    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "a stand-in for pactl, run by the test alone"
    )]
    fn sinks_arriving_and_leaving_are_heard_of_and_nothing_else() {
        let mut command = Command::new("printf");
        command.arg("%s\\n").args([
            "Event 'change' on sink #56",
            "Event 'new' on sink-input #90",
            "Event 'new' on sink #312",
            "Event 'new' on client #7",
            "Event 'remove' on sink #312",
        ]);
        let (heard, events) = mpsc::channel();
        let _watch = SinkWatch::of(command, move || {
            heard.send(()).expect("the test listens");
        })
        .expect("started");
        let deadline = Duration::from_secs(5);
        events.recv_timeout(deadline).expect("the arrival");
        events.recv_timeout(deadline).expect("the departure");
        // The program ending closes the channel with nothing more in it.
        assert_eq!(
            events.recv_timeout(deadline),
            Err(mpsc::RecvTimeoutError::Disconnected)
        );
    }
}
