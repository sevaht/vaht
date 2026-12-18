//! Issue 13: Smithay logs an error instead of telling the client of a protocol
//! error.
//!
//! It logs "surface missing from known toplevels" when a client destroys its
//! `xdg_toplevel` and then attaches a buffer before acknowledging a configure.

use std::path::Path;

use vaht_test_support::{HeadlessVaht, TestClient, TheToplevel};

use super::{Verdict, report};

/// What Smithay logs when it has no toplevel to post the error on.
const LOGGED: &str = "surface missing from known toplevels";

/// The executable cargo built for these tests.
const EXECUTABLE: &str = env!("CARGO_BIN_EXE_vaht");

/// What one run showed.
struct Outcome {
    /// Whether the client's connection survived.
    survived: bool,
    /// How many times Smithay logged it.
    logged: usize,
}

/// Runs vaht headless and has a client commit a buffer before
/// acknowledging, with the toplevel as `toplevel_is` says.
fn run(toplevel_is: TheToplevel) -> Outcome {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let mut client = TestClient::connect(vaht.socket());
    let survived = client.commit_a_buffer_before_acknowledging(toplevel_is);
    drop(client);
    Outcome {
        survived,
        logged: vaht.stop().log_count(LOGGED),
    }
}

#[test]
#[ignore = "upstream probe: run tools/upstream-watch --probe"]
fn a_buffer_on_a_surface_whose_toplevel_is_gone_is_logged_as_an_error() {
    // The control: with the toplevel there, Smithay ends the connection with
    // the protocol error, and logs nothing. If it did not, this machine or
    // vaht cannot show the difference, and the probe means nothing.
    let Outcome { survived, logged } = run(TheToplevel::Kept);
    if survived || logged != 0 {
        report(
            13,
            Verdict::Inconclusive,
            &format!("the control did not behave (survived={survived}, logged={logged})"),
        );
        return;
    }
    let Outcome { survived, logged } = run(TheToplevel::Destroyed);
    if logged > 0 {
        report(
            13,
            Verdict::Reproduced,
            &format!(
                "with the toplevel destroyed, the error was logged (client survived={survived})"
            ),
        );
    } else {
        report(
            13,
            Verdict::Gone,
            &format!(
                "with the toplevel destroyed, nothing was logged (client survived={survived})"
            ),
        );
    }
}
