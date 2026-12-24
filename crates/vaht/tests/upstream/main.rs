//! Probes that reproduce the problems in `upstream.md`, to find out whether
//! each is still there.
//!
//! Every probe is ignored, so `cargo test` never runs them: they need things a
//! normal run does not have (a GPU, a Wayland session to nest in, Xwayland).
//! `tools/upstream-watch --probe` runs them and reads what they print. A probe
//! never fails because a problem is gone; it prints one line,
//!
//! ```text
//! PROBE <issue> <reproduced|gone|inconclusive> <what was seen>
//! ```
//!
//! - `reproduced`: the problem is still there, and so is the need for the
//!   workaround.
//! - `gone`: the problem did not show where it is known to, with a control
//!   showing the probe can see it. The workaround can be looked at.
//! - `inconclusive`: this machine cannot tell (no GPU, no session, a race that
//!   did not happen). Says why.
//!
//! A probe that panics is a bug in the probe, not news about upstream.
//!
//! The probes are one test binary, not one per file, since each links all of
//! vaht and Smithay.

#![expect(
    clippy::disallowed_methods,
    reason = "the tests run the programs under test and read their output; Launcher starts a \
              user's programs"
)]

use std::fmt::Debug;
use std::sync::{Arc, Mutex};

use tracing::field::{Field, Visit};
use tracing_subscriber::Registry;
use tracing_subscriber::layer::{Context, Layer, SubscriberExt as _};

mod calloop_disable;
mod nested_egl;
mod readback;
mod xdg_toplevel;
mod xwayland;

/// What a probe found out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    /// The problem is still there.
    Reproduced,
    /// The problem did not show, and the probe could have seen it.
    Gone,
    /// This machine cannot tell.
    Inconclusive,
}

/// Prints what the probe for `issue` found.
fn report(issue: u32, verdict: Verdict, seen: &str) {
    let word = match verdict {
        Verdict::Reproduced => "reproduced",
        Verdict::Gone => "gone",
        Verdict::Inconclusive => "inconclusive",
    };
    #[expect(
        clippy::print_stdout,
        reason = "the line is how the probe reports to tools/upstream-watch"
    )]
    {
        println!("PROBE {issue} {word} {seen}");
    }
}

/// The text of the events a subscriber saw.
#[derive(Debug, Clone, Default)]
struct Seen(Arc<Mutex<Vec<String>>>);

/// Records each event as its level, target and message.
struct Record(Seen);

/// Finds an event's message.
struct Message<'text>(&'text mut String);

impl Visit for Message<'_> {
    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        if field.name() == "message" {
            *self.0 = format!("{value:?}");
        }
    }
}

impl<S: tracing::Subscriber> Layer<S> for Record {
    fn on_event(&self, event: &tracing::Event<'_>, _context: Context<'_, S>) {
        let mut message = String::new();
        event.record(&mut Message(&mut message));
        let meta = event.metadata();
        self.0
            .0
            .lock()
            .expect("no holder of the lock panics")
            .push(format!("{} {}: {message}", meta.level(), meta.target()));
    }
}

/// Runs `run`, and returns what it returned and every `tracing` event it
/// caused on this thread.
fn capturing<T>(run: impl FnOnce() -> T) -> (T, Vec<String>) {
    let seen = Seen::default();
    let subscriber = Registry::default().with(Record(seen.clone()));
    let result = tracing::subscriber::with_default(subscriber, run);
    let lines = seen.0.lock().expect("no holder of the lock panics").clone();
    (result, lines)
}
