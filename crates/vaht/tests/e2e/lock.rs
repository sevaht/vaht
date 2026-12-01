//! Session lock tests: a locker (swaylock) hides the session until it
//! unlocks, and has the keys meanwhile; if it dies, the session stays
//! locked.

use std::path::Path;

use vaht_test_support::{HeadlessVaht, OutputPowerControl, TestClient, WINDOW_COLOR, keys};

/// The executable cargo built for these tests.
const EXECUTABLE: &str = env!("CARGO_BIN_EXE_vaht");

/// The locker's color.
const LOCK_COLOR: [u8; 3] = [0x30, 0x30, 0x90];

/// Starts vaht and a client with one window; returns the window's
/// content.
fn desktop() -> (HeadlessVaht, TestClient, vaht_test_support::Bounds) {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    let content = client
        .screenshot()
        .bounds_of(WINDOW_COLOR)
        .expect("the window shows");
    (vaht, client, content)
}

#[test]
fn a_locked_session_shows_only_the_locker() {
    let (_vaht, mut client, content) = desktop();
    assert!(client.lock_session(LOCK_COLOR), "vaht says it is locked");
    let shown = client.screenshot();
    assert_eq!(shown.bounds_of(WINDOW_COLOR), None, "the window is hidden");
    assert_eq!(shown.rgb(content.left, content.top), LOCK_COLOR);
    assert_eq!(shown.rgb(5, 5), LOCK_COLOR, "the locker covers the output");
}

#[test]
fn keys_go_to_the_locker_and_bindings_rest() {
    let (_vaht, mut client, content) = desktop();
    assert!(client.lock_session(LOCK_COLOR));
    let before = client.received_keys().len();
    client.type_chord(&[keys::LEFT_SUPER, keys::UP]);
    assert_eq!(
        client.received_keys()[before..],
        [keys::LEFT_SUPER, keys::UP],
        "the locker got the keys"
    );
    client.unlock_session();
    assert_eq!(
        client.screenshot().bounds_of(WINDOW_COLOR),
        Some(content),
        "not maximized: the binding rested, and the window shows again"
    );
}

#[test]
fn a_locker_that_dies_leaves_the_session_locked() {
    let (vaht, mut client, _) = desktop();
    let mut locker = TestClient::connect(vaht.socket());
    assert!(locker.lock_session(LOCK_COLOR));
    drop(locker);
    vaht.wait_for_disconnections(1);
    let shown = client.screenshot();
    assert_eq!(shown.bounds_of(WINDOW_COLOR), None, "still hidden");
}

/// Starts vaht with `lock` (the `[lock]` settings) and a client with one
/// window, and watches the first output's power.
fn locking_desktop(lock: &str) -> (HeadlessVaht, TestClient, OutputPowerControl) {
    let settings = format!("[lock]\n{lock}");
    let vaht =
        HeadlessVaht::start_with_config(Path::new(EXECUTABLE), &[("settings.toml", &settings)]);
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    let mut power = OutputPowerControl::connect(vaht.socket());
    assert!(power.wait_for(true), "on to begin with");
    (vaht, client, power)
}

#[test]
fn locked_screens_sleep_once_unused_and_the_key_that_wakes_them_does_only_that() {
    let (_vaht, mut client, mut power) = locking_desktop("screens_off_after_seconds = 2\n");
    assert!(client.lock_session(LOCK_COLOR));
    assert!(
        power.wait_for(false),
        "asleep once nobody used them for the wait"
    );
    let before = client.received_keys().len();
    client.press_key(keys::UP);
    assert!(power.wait_for(true), "a key wakes them");
    client.release_key(keys::UP);
    assert_eq!(
        client.received_keys()[before..],
        [] as [u32; 0],
        "the locker did not get the key that woke them"
    );
    client.press_key(keys::DOWN);
    client.release_key(keys::DOWN);
    assert_eq!(
        client.received_keys()[before..],
        [keys::DOWN],
        "awake, keys reach the locker"
    );
}

#[test]
fn the_key_that_wakes_locked_screens_reaches_the_locker_if_the_settings_say() {
    let (_vaht, mut client, mut power) =
        locking_desktop("screens_off_after_seconds = 1\nswallow_waking_input = false\n");
    assert!(client.lock_session(LOCK_COLOR));
    assert!(power.wait_for(false));
    let before = client.received_keys().len();
    client.press_key(keys::UP);
    client.release_key(keys::UP);
    assert!(power.wait_for(true));
    assert_eq!(client.received_keys()[before..], [keys::UP]);
}

#[test]
fn screens_off_puts_the_screens_to_sleep_until_any_input() {
    let (vaht, mut client, mut power) = locking_desktop("");
    let output = std::process::Command::new(EXECUTABLE)
        .args(["run", "screens-off"])
        .env(vaht_ipc::SOCKET_VARIABLE, vaht.ipc_socket())
        .output()
        .expect("vaht runs");
    assert!(output.status.success(), "{output:?}");
    assert!(power.wait_for(false), "asleep at once");
    client.move_pointer_to(10, 10);
    assert!(power.wait_for(true), "input wakes them");
}
