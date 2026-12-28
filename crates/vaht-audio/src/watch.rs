//! Hearing of sinks coming and going, from `pactl subscribe`.

use std::io::{BufRead as _, BufReader};
use std::process::{Child, Command, Stdio};
use std::thread;

use anyhow::{Context as _, Result};

/// A watch on the sound server's sinks, which ends when dropped.
///
/// It also ends with the thread that started it, however that ends: a program
/// left running would keep one of the 64 connections the sound server takes.
///
/// [`Pactl::watch_sinks`](crate::Pactl::watch_sinks) starts one.
#[derive(Debug)]
pub struct SinkWatch {
    /// The program that says what happens.
    child: Child,
}

impl SinkWatch {
    /// Watches the events that `command`, a program and its arguments, prints,
    /// a line each.
    #[expect(
        clippy::disallowed_methods,
        reason = "the output of pactl is read: it is no program Launcher starts for a user; \
                  the kernel ends it with the thread that starts it"
    )]
    pub(crate) fn of(command: &[&str], mut changed: impl FnMut() + Send + 'static) -> Result<Self> {
        // `setpriv` has the kernel end the program when its starter ends:
        // nothing is dropped in a window that exits or is killed.
        let mut child = Command::new("setpriv")
            .args(["--pdeathsig", "TERM"])
            .args(command)
            // The words are matched, so they are not to be translated.
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .context("could not run setpriv (the util-linux package)")?;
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

    /// Returns whether `line` says a sink appeared or went away.
    ///
    /// Other news, such as a change of volume, is not that.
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
    fn sinks_arriving_and_leaving_are_heard_of_and_nothing_else() {
        let command = [
            "printf",
            "%s\\n",
            "Event 'change' on sink #56",
            "Event 'new' on sink-input #90",
            "Event 'new' on sink #312",
            "Event 'new' on client #7",
            "Event 'remove' on sink #312",
        ];
        let (heard, events) = mpsc::channel();
        let _watch = SinkWatch::of(&command, move || {
            heard.send(()).expect("the test listens");
        })
        .expect("the stand-in for pactl runs");
        let deadline = Duration::from_secs(5);
        events.recv_timeout(deadline).expect("the arrival");
        events.recv_timeout(deadline).expect("the departure");
        // The program ending closes the channel with nothing more in it.
        assert_eq!(
            events.recv_timeout(deadline),
            Err(mpsc::RecvTimeoutError::Disconnected)
        );
    }

    #[test]
    fn the_program_ends_with_its_starter_though_the_watch_is_never_dropped() {
        let (heard, events) = mpsc::channel();
        let deadline = Duration::from_secs(5);
        let events = thread::spawn(move || {
            let says_it_runs = "echo \"Event 'new' on sink #1\"; exec sleep infinity";
            let watch = SinkWatch::of(&["sh", "-c", says_it_runs], move || {
                heard.send(()).expect("the test listens");
            })
            .expect("the stand-in for pactl runs");
            events.recv_timeout(deadline).expect("the program runs");
            std::mem::forget(watch);
            events
        })
        .join()
        .expect("the program is started");
        // The program ending closes the channel.
        assert_eq!(
            events.recv_timeout(deadline),
            Err(mpsc::RecvTimeoutError::Disconnected)
        );
    }
}
