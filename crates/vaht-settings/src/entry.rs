//! What each program of this crate does around their work.
//!
//! Keep standard error writable, log to it, and turn the result into an exit
//! code (R-A4).

use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::OwnedFd;
use std::process::ExitCode;
use std::thread::{self, JoinHandle};

use tracing_subscriber::EnvFilter;

/// Runs a program's `work`, relaying standard error ([`Relay`]) and logging to
/// it.
///
/// It returns the exit code for how the work went.
pub fn run(program: &str, work: impl FnOnce() -> anyhow::Result<()>) -> ExitCode {
    let relay = Relay::start();
    install_tracing();
    let relay = relay
        .inspect_err(|error| tracing::warn!(%error, "standard error is not relayed"))
        .ok();
    let code = finish(program, work());
    if let Some(relay) = relay {
        relay.end();
    }
    code
}

/// Standard error made a pipe this process reads itself.
///
/// It passes the text on to where standard error went, so writing to it never
/// fails.
///
/// vaht reads its windows' standard error through a pipe. When vaht exits
/// first, that pipe has no reader; the Wayland libraries then print the lost
/// connection with `eprintln!`, which panics on the broken pipe, and
/// smithay-clipboard panics again while unwinding: the window aborted and left
/// a core dump (upstream.md, issue 16). Passed on here, what cannot be
/// delivered is dropped instead.
#[derive(Debug)]
pub struct Relay {
    /// Where standard error went, to put back at the end.
    original: OwnedFd,
    /// The thread passing it on.
    thread: JoinHandle<()>,
}

impl Relay {
    /// Starts relaying standard error.
    ///
    /// # Errors
    ///
    /// Returns an error if the pipe or the thread cannot be made; standard
    /// error is then as it was.
    pub fn start() -> io::Result<Self> {
        let original = nix::unistd::dup(io::stderr())?;
        let destination = File::from(original.try_clone()?);
        let (source, entrance) = io::pipe()?;
        let thread = thread::Builder::new()
            .name("stderr relay".to_owned())
            .spawn(move || pass_on(source, destination))?;
        nix::unistd::dup2_stderr(&entrance)?;
        Ok(Self { original, thread })
    }

    /// Puts standard error back and waits until all written before has been
    /// passed on.
    ///
    /// A program's last words are then not lost as it exits.
    pub fn end(self) {
        // Standard error was the pipe's last way in: replaced, the pipe ends.
        if nix::unistd::dup2_stderr(&self.original).is_ok() {
            let _relay_panicked = self.thread.join();
        }
    }
}

/// How many bytes the relay passes on at a time.
///
/// It is a page, as much as a pipe hands over at once.
const CHUNK_LENGTH: usize = 4096;

/// Copies what `source` gives to `destination` until `source` ends, dropping
/// what `destination` no longer takes.
fn pass_on(mut source: impl Read, mut destination: impl Write) {
    let mut chunk = [0; CHUNK_LENGTH];
    let mut is_taking = true;
    loop {
        match source.read(&mut chunk) {
            Ok(0) => return,
            Ok(length) => {
                is_taking = is_taking && destination.write_all(&chunk[..length]).is_ok();
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return,
        }
    }
}

/// Logs to standard error, at the level `VAHT_LOG` names (warnings by
/// default).
fn install_tracing() {
    let filter = EnvFilter::try_from_env("VAHT_LOG")
        .unwrap_or_else(|_unset_or_invalid| EnvFilter::new("warn"));
    // A second installation (in a test) changes nothing.
    let _already_installed = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(io::stderr)
        .try_init();
}

/// Returns the exit code for how the program's work went, reporting a failure
/// on standard error.
///
/// The program's final report, the one place an error is interpolated (R-A4).
fn finish(program: &str, result: anyhow::Result<()>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!("{program}: {error:#}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_cannot_be_passed_on_is_dropped_and_the_writer_never_hears_of_it() {
        let (source, mut entrance) = io::pipe().expect("a pipe");
        let (gone, destination) = io::pipe().expect("a pipe");
        drop(gone);
        let relay = thread::spawn(move || pass_on(source, destination));
        // Far more than a pipe holds: every write is taken all the same.
        for _ in 0..1000 {
            entrance
                .write_all(&[b'x'; 1024])
                .expect("the relay takes it");
        }
        drop(entrance);
        relay.join().expect("the relay ends when its source does");
    }

    #[test]
    fn what_can_be_passed_on_arrives_whole() {
        let (source, mut entrance) = io::pipe().expect("a pipe");
        let mut arrived = Vec::new();
        entrance.write_all(b"one\ntwo\n").expect("written");
        drop(entrance);
        pass_on(source, &mut arrived);
        assert_eq!(arrived, b"one\ntwo\n");
    }
}
