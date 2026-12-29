//! Clients told when their frames showed (`wp_presentation`).
//!
//! Their frames are paced (`wp_fifo_v1`) and timed (`wp_commit_timing_v1`), as
//! video players and games use them.

use std::path::Path;
use std::time::Duration;

use vaht_test_support::{HeadlessVaht, Presentation, TestClient, monotonic_now};

use crate::common::EXECUTABLE;

/// `CLOCK_MONOTONIC`, as `clock_gettime` numbers it.
const CLOCK_MONOTONIC: u32 = 1;

/// The headless outputs' refresh interval: 60 Hz.
const HEADLESS_REFRESH: Duration = Duration::from_nanos(16_666_666);

#[test]
fn a_frame_is_reported_shown_by_the_monotonic_clock() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    let before = monotonic_now();
    let reported = client.redraw_reported(0, [0x20, 0x40, 0x80]);
    let after = monotonic_now();
    let Presentation::Shown {
        clock,
        time,
        refresh,
        ..
    } = reported
    else {
        panic!("the frame was not shown: {reported:?}");
    };
    assert_eq!(clock, CLOCK_MONOTONIC);
    assert!(
        (before..=after).contains(&time),
        "{time:?} is not between {before:?} and {after:?}"
    );
    assert_eq!(refresh, HEADLESS_REFRESH);
}

#[test]
fn a_frame_of_a_window_clipped_to_its_geometry_is_reported_shown() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let mut client = TestClient::connect(vaht.socket());
    // Drawn past its geometry, as a GTK window's shadow is, so it is clipped.
    client.open_window_drawing_outside_its_geometry(10);
    let reported = client.redraw_reported(0, [0x20, 0x40, 0x80]);
    assert!(
        matches!(reported, Presentation::Shown { .. }),
        "the frame was not shown: {reported:?}"
    );
}

#[test]
fn each_frame_shown_comes_later_in_the_outputs_count() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    let sequence = |reported| match reported {
        Presentation::Shown { sequence, .. } => sequence,
        Presentation::Discarded => panic!("the frame was not shown"),
    };
    let first = sequence(client.redraw_reported(0, [0x20, 0x40, 0x80]));
    let second = sequence(client.redraw_reported(0, [0x80, 0x40, 0x20]));
    assert!(second > first, "{second} follows {first}");
}

#[test]
fn paced_frames_each_show_in_turn() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    let colors = [
        [0x10, 0x20, 0x30],
        [0x20, 0x30, 0x40],
        [0x30, 0x40, 0x50],
        [0x40, 0x50, 0x60],
    ];
    let reported = client.redraw_paced(0, &colors);
    assert!(
        matches!(reported, Presentation::Shown { .. }),
        "the last frame showed: {reported:?}"
    );
    assert!(
        client.screenshot().bounds_of([0x40, 0x50, 0x60]).is_some(),
        "the window shows its last frame"
    );
}

#[test]
fn a_timed_frame_shows_no_sooner_than_asked() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    let at = monotonic_now() + Duration::from_millis(300);
    let reported = client.redraw_at(0, [0x60, 0x20, 0x20], at);
    let Presentation::Shown { time, .. } = reported else {
        panic!("the frame was not shown: {reported:?}");
    };
    // It is let in by the frame that shows within a refresh of the moment.
    assert!(
        time + HEADLESS_REFRESH >= at,
        "shown at {time:?}, more than a refresh before {at:?}"
    );
    assert!(
        time < at + Duration::from_secs(1),
        "shown at {time:?}, long after {at:?}"
    );
}

#[test]
fn a_timed_frame_is_drawn_once() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    let mut shown_as = |color| {
        let at = monotonic_now() + Duration::from_millis(150);
        match client.redraw_at(0, color, at) {
            Presentation::Shown { sequence, .. } => sequence,
            Presentation::Discarded => panic!("the frame was not shown"),
        }
    };
    let first = shown_as([0x60, 0x20, 0x20]);
    let second = shown_as([0x20, 0x60, 0x20]);
    // One drawn again with nothing changed keeps an output from the next
    // refresh, which a game showing a frame at each then misses.
    assert_eq!(second, first + 1, "nothing was drawn between the two");
}
