//! The rendering invariant: a frame stuck in the GPU driver delays the
//! picture and nothing else. Input and clients keep their pace while it is.

use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use vaht_test_support::{HeadlessVaht, TestClient, keys};

use crate::common::EXECUTABLE;

/// How long the frame is stalled for: longer than any NVIDIA lock seen.
const STALL: Duration = Duration::from_millis(1000);

/// The most all the work done during the stall may take.
///
/// Half the stall: work held up by it takes all of it, and the work needs
/// a small part of this even on a machine busy running every test at once.
const BUDGET: Duration = STALL.checked_div(2).expect("2 is not zero");

/// The round trips made during the stall.
const ROUND_TRIPS: usize = 20;

#[test]
fn a_stalled_frame_does_not_delay_input_or_round_trips() {
    let vaht = HeadlessVaht::start_with_environment(
        Path::new(EXECUTABLE),
        &[],
        &[("VAHT_DEBUG_HOOKS", "1")],
    );
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    client.wait_for_background_work();
    let asked = Command::new(EXECUTABLE)
        .args(["stall-render", &STALL.as_millis().to_string()])
        .env(vaht_ipc::SOCKET_VARIABLE, vaht.ipc_socket())
        .output()
        .expect("vaht runs");
    assert!(asked.status.success(), "{asked:?}");
    vaht.wait_for_logged("render stall begun", 1);

    let started = Instant::now();
    for _ in 0..ROUND_TRIPS {
        client.received_keys();
    }
    client.press_key(keys::LETTER_T);
    client.release_key(keys::LETTER_T);
    let took = started.elapsed();

    assert_eq!(
        vaht.logged_count("render stall ended"),
        0,
        "the work must be done while the frame is still stalled"
    );
    assert!(
        took < BUDGET,
        "round trips and a key took {took:?} during the stall"
    );
    vaht.wait_for_logged("render stall ended", 1);
    assert_eq!(vaht.logged_count("input waited for vaht"), 0);
    assert_eq!(
        vaht.logged_count("does not block the signals"),
        0,
        "the render thread must have the signals blocked"
    );
    // An ordinary slow frame in a debug build is not the stall (the first
    // takes about 100 ms unloaded, and several times that with every core
    // busy): what is looked for is the control thread waiting for the render
    // thread, which would be held up for about the stall's length.
    let held: Vec<String> = vaht
        .logged_lines("thread=\"main\"")
        .into_iter()
        .filter(|line| {
            line.split("took_milliseconds=")
                .nth(1)
                .and_then(|rest| rest.split_whitespace().next())
                .and_then(|millis| millis.parse::<u128>().ok())
                .is_some_and(|millis| millis >= STALL.as_millis() / 2)
        })
        .collect();
    assert_eq!(held, Vec::<String>::new(), "the control thread was held up");
}

/// How long a stall that outlasts vaht's patience is.
const LONG_STALL: Duration = Duration::from_secs(10);

/// The longest vaht may take to stop with a frame stuck in the driver.
///
/// The render thread is waited for a few seconds, then left behind.
const STOP_BUDGET: Duration = Duration::from_secs(6);

#[test]
fn vaht_stops_in_time_with_a_frame_stuck_in_the_driver() {
    let vaht = HeadlessVaht::start_with_environment(
        Path::new(EXECUTABLE),
        &[],
        &[("VAHT_DEBUG_HOOKS", "1")],
    );
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    client.wait_for_background_work();
    let asked = Command::new(EXECUTABLE)
        .args(["stall-render", &LONG_STALL.as_millis().to_string()])
        .env(vaht_ipc::SOCKET_VARIABLE, vaht.ipc_socket())
        .output()
        .expect("vaht runs");
    assert!(asked.status.success(), "{asked:?}");
    vaht.wait_for_logged("render stall begun", 1);
    drop(client);

    let started = Instant::now();
    let report = vaht.stop();
    let took = started.elapsed();

    assert!(took < STOP_BUDGET, "vaht took {took:?} to stop");
    assert_eq!(
        report.log_count("is left behind"),
        1,
        "the stuck thread should be named in the log"
    );
}
