//! Issues 1 and 6, through vaht running Xwayland.
//!
//! What calloop and Smithay's window manager log when Xwayland is torn down,
//! and when windows come and go quickly.

use std::path::Path;

use vaht_test_support::{HeadlessVaht, X11Client};

use super::{Verdict, report};

/// The executable cargo built for these tests.
const EXECUTABLE: &str = env!("CARGO_BIN_EXE_vaht");

/// How many windows one client opens before its connection closes.
///
/// It also says how many such clients the probe runs in a row.
const WINDOWS: usize = 40;
const CLIENTS: usize = 5;

#[test]
#[ignore = "upstream probe: run tools/upstream-watch --probe"]
fn xwayland_is_torn_down_when_vaht_stops() {
    let vaht = HeadlessVaht::start_with_xwayland(Path::new(EXECUTABLE), &[]);
    let _display = vaht.x_display();
    let log = vaht.stop();
    let seen = log.log_count("Failed to unregister source from the polling system");
    if seen > 0 {
        report(
            1,
            Verdict::Reproduced,
            &format!("{seen} warning at Xwayland's teardown"),
        );
    } else {
        report(
            1,
            Verdict::Gone,
            "no warning when Xwayland is torn down (calloop or Smithay changed)",
        );
    }
}

#[test]
#[ignore = "upstream probe: run tools/upstream-watch --probe"]
fn x11_windows_destroyed_as_soon_as_they_are_mapped() {
    let vaht = HeadlessVaht::start_with_xwayland(Path::new(EXECUTABLE), &[]);
    let display = vaht.x_display();
    for _ in 0..CLIENTS {
        let mut client = X11Client::connect(&display);
        for _ in 0..WINDOWS {
            client.open_window((64, 64), [200, 40, 40], "gone", "probe");
        }
        // Dropped: the connection closes and every window is destroyed before
        // the window manager has finished with them, as when a browser closes.
    }
    let log = vaht.stop();
    let seen = log.log_count("Got X11 Error");
    if seen > 0 {
        report(
            6,
            Verdict::Reproduced,
            &format!("{seen} X11 errors logged for {} windows", WINDOWS * CLIENTS),
        );
    } else {
        report(
            6,
            Verdict::Inconclusive,
            &format!(
                "no X11 error for {} windows opened and dropped together: the race did not happen \
                 here",
                WINDOWS * CLIENTS
            ),
        );
    }
}
