//! `vaht pointer`: a script moves the pointer, clicks and drags as a hand does.

use std::path::Path;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use rstest::rstest;
use vaht_ipc::{Reply, Request, WindowDescription, WindowPlacement};
use vaht_test_support::{HeadlessVaht, TestClient};

use crate::common::{EXECUTABLE, done, message, refused, request};

/// The settings that let windows pass from one output to the next unhindered.
const NO_SNAPPING: &str = "[snap]\nto_edges = 0\nto_windows = 0\n";

/// Starts a vaht of two 800x600 outputs, `left` and `right`.
fn two_outputs(settings: &str) -> HeadlessVaht {
    HeadlessVaht::start_with_outputs(
        Path::new(EXECUTABLE),
        "left=800x600,right=800x600",
        &[("settings.toml", settings.as_bytes())],
    )
}

/// Returns where the pointer is.
fn location(vaht: &HeadlessVaht) -> (i32, i32) {
    let Reply::Pointer { x, y, .. } = request(vaht, &Request::Pointer {}) else {
        panic!("vaht tells where the pointer is");
    };
    (x, y)
}

/// Returns the topmost window.
fn topmost(vaht: &HeadlessVaht) -> WindowDescription {
    let Reply::Windows { windows } = request(vaht, &Request::Windows { matching: None }) else {
        panic!("vaht lists its windows");
    };
    windows.into_iter().next().expect("a window is open")
}

/// Starts `vaht pointer <arguments>` without waiting for it.
fn begin(vaht: &HeadlessVaht, arguments: &[&str]) -> Child {
    Command::new(EXECUTABLE)
        .arg("pointer")
        .args(arguments)
        .env(vaht_ipc::SOCKET_VARIABLE, vaht.ipc_socket())
        .spawn()
        .expect("vaht runs")
}

#[rstest]
#[case::pixels(&["120", "80"], (120, 80))]
#[case::share_of_the_layout(&["75%", "50%"], (1200, 300))]
#[case::on_an_output(&["10", "20", "--output", "right"], (810, 20))]
#[case::share_of_an_output(&["50%", "25%", "--output", "right"], (1200, 150))]
#[case::from_where_it_is(&["-30", "40", "--from-here"], (370, 340))]
#[case::past_the_edge(&["5000", "-7"], (1599, 0))]
fn the_pointer_goes_where_it_is_sent(#[case] arguments: &[&str], #[case] expected: (i32, i32)) {
    let vaht = two_outputs("");
    assert_eq!(
        location(&vaht),
        (400, 300),
        "the middle of the first output"
    );
    done(&vaht, &[&["pointer", "move"], arguments].concat());
    assert_eq!(location(&vaht), expected);
}

#[test]
fn a_place_can_be_within_a_window_and_its_frame() {
    let vaht = two_outputs("");
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    let area = topmost(&vaht).area;
    done(&vaht, &["pointer", "move", "50%", "5", "--match", "id=1"]);
    assert_eq!(location(&vaht), (area.x + area.width / 2, area.y + 5));
    assert!(
        refused(&vaht, &["pointer", "move", "0", "0", "--window", "9"]).contains("no window 9")
    );
    assert!(
        refused(&vaht, &["pointer", "move", "0", "0", "--output", "middle"]).contains("middle")
    );
}

#[test]
fn a_move_over_a_time_ends_when_the_pointer_is_there() {
    let vaht = two_outputs("");
    let started = Instant::now();
    done(&vaht, &["pointer", "move", "700", "500", "--over", "0.2"]);
    assert!(started.elapsed() >= Duration::from_millis(200));
    assert_eq!(location(&vaht), (700, 500));
}

#[test]
fn a_window_is_dragged_by_its_titlebar_to_the_next_output() {
    let vaht = two_outputs(NO_SNAPPING);
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    assert_eq!(topmost(&vaht).output.as_deref(), Some("left"));
    done(&vaht, &["pointer", "move", "50%", "5", "--window", "1"]);
    done(
        &vaht,
        &[
            "pointer", "drag", "50%", "50%", "--output", "right", "--over", "0.1",
        ],
    );
    let dragged = topmost(&vaht);
    assert_eq!(dragged.output.as_deref(), Some("right"));
    // The button is up again: the window stays as the pointer goes on.
    done(&vaht, &["pointer", "move", "10", "10"]);
    assert_eq!(topmost(&vaht).area, dragged.area);
}

#[test]
fn a_click_is_a_press_and_a_release_where_the_pointer_is() {
    let vaht = two_outputs("");
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    done(&vaht, &["pointer", "move", "50%", "5", "--window", "1"]);
    // As the default bindings have it, a double click maximizes the window.
    done(&vaht, &["pointer", "click", "--times", "2"]);
    assert_eq!(topmost(&vaht).placement, WindowPlacement::Maximized);
}

#[test]
fn a_button_stays_pressed_until_it_is_released() {
    let vaht = two_outputs("");
    done(&vaht, &["pointer", "press", "right"]);
    assert!(refused(&vaht, &["pointer", "press", "right"]).contains("already"));
    done(&vaht, &["pointer", "release", "right"]);
    assert!(refused(&vaht, &["pointer", "release", "right"]).contains("holds"));
}

#[test]
fn the_wheel_turns_a_notch_at_a_time() {
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[(
            "bindings.toml",
            "[mouse.desktop]\nScrollDown = \"workspace next\"\n",
        )],
    );
    done(&vaht, &["pointer", "scroll", "2"]);
    let workspaces = done(&vaht, &["--json", "workspaces"]);
    let reply: Reply = serde_json::from_str(&workspaces).expect("a JSON reply");
    let Reply::Workspaces { workspaces } = reply else {
        panic!("not the workspaces: {reply:?}");
    };
    let current = workspaces.iter().position(|workspace| workspace.is_current);
    assert_eq!(current, Some(2), "two notches from the first");
}

#[test]
fn a_drag_whose_script_is_gone_lets_go_where_it_is() {
    let vaht = two_outputs("");
    let mut dragging = begin(&vaht, &["drag", "790", "590", "--over", "600"]);
    vaht.wait_for_logged("a script moves the pointer", 1);
    assert!(refused(&vaht, &["pointer", "move", "0", "0"]).contains("already"));
    dragging.kill().expect("the script runs");
    dragging.wait().expect("the script was started here");
    vaht.wait_for_logged("the script moving the pointer is gone", 1);
    // Neither the pointer nor the button is held any more.
    done(&vaht, &["pointer", "move", "20", "30"]);
    assert_eq!(location(&vaht), (20, 30));
    assert!(refused(&vaht, &["pointer", "release"]).contains("holds"));
}

#[test]
fn a_locked_session_takes_no_script() {
    let vaht = two_outputs("");
    let mut client = TestClient::connect(vaht.socket());
    done(&vaht, &["pointer", "press"]);
    let dragging = begin(
        &vaht,
        &["drag", "790", "590", "--button", "right", "--over", "600"],
    );
    vaht.wait_for_logged("a script moves the pointer", 1);
    assert!(client.lock_session([10, 20, 30]), "vaht says it is locked");
    let ended = dragging.wait_with_output().expect("the script ends");
    assert!(!ended.status.success(), "{ended:?}");
    for asked in [
        &["move", "0", "0"][..],
        &["press"],
        &["release"],
        &["scroll", "1"],
    ] {
        let output = message(&vaht, &[&["pointer"], asked].concat());
        assert!(!output.status.success(), "{asked:?}: {output:?}");
    }
    client.unlock_session();
    assert!(
        refused(&vaht, &["pointer", "release"]).contains("holds"),
        "locking let go of what scripts held"
    );
}

#[test]
fn a_vaht_that_takes_no_commands_takes_no_pointer_either() {
    let vaht = two_outputs("[ipc]\nallow_commands = false\n");
    assert!(refused(&vaht, &["pointer", "move", "0", "0"]).contains("allow_commands"));
    assert!(
        done(&vaht, &["pointer"]).contains("400"),
        "asking is no command"
    );
}
