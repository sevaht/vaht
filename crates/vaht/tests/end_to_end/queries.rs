//! What scripts ask of a running vaht, and what they are told when an action
//! cannot be done.

use std::path::Path;

use rstest::rstest;
use vaht_ipc::{Event, EventKind, Reply, Request, WindowDescription, WindowPlacement};
use vaht_test_support::{HeadlessVaht, TestClient};

use crate::common::{EXECUTABLE, done, refused, request, run};

/// Returns the only window `vaht` has.
fn only_window(vaht: &HeadlessVaht) -> WindowDescription {
    let reply = request(vaht, &Request::Windows { matching: None });
    let Reply::Windows { windows } = reply else {
        panic!("not a window list: {reply:?}");
    };
    let [window] = windows.as_slice() else {
        panic!("not one window: {windows:?}");
    };
    window.clone()
}

#[rstest]
#[case::workspace("workspace 99", "there is no workspace 99")]
#[case::no_window("close", "there is no window to act on")]
#[case::snapping_none("snap-step left", "there is no window to act on")]
#[case::mark("go-to-marked-window a", "no window is marked `a`")]
#[case::attention("focus-attention", "no window wants attention")]
#[case::pointer("start-moving", "only in mouse bindings")]
#[case::menu("custom-menu nowhere", "there is no such menu")]
#[case::key_mode("key-mode nowhere", "there is no key mode `nowhere`")]
#[case::button("click-button nowhere", "there is no taskbar button `nowhere`")]
#[case::tray_item("activate-tray-item 7", "the tray has no item 7")]
#[case::profile("apply-profile nowhere", "nowhere")]
#[case::output("set-primary-output NOWHERE-1", "NOWHERE-1")]
#[case::setting("set-setting focus.model sideways", "sideways")]
fn an_action_that_cannot_be_done_fails_and_says_why(#[case] action: &str, #[case] reason: &str) {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let told = refused(&vaht, &["run", action]);
    assert!(told.contains(reason), "{told}");
}

#[test]
fn a_window_sent_to_an_output_there_is_not_stays_and_the_command_says_so() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    let before = only_window(&vaht);
    let told = refused(&vaht, &["run", "send-to-output 9"]);
    assert!(told.contains("there is no output 9"), "{told}");
    assert_eq!(only_window(&vaht), before);
}

#[test]
fn a_window_is_described_where_it_is_and_as_it_is() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    run(&vaht, &["move-to 40 30"]);
    run(&vaht, &["set-alpha 200"]);
    run(&vaht, &["set-layer top"]);
    let window = only_window(&vaht);
    assert_eq!((window.area.x, window.area.y), (40, 30));
    assert!(window.content_area.y > window.area.y, "below the titlebar");
    assert!(window.content_area.height < window.area.height);
    assert_eq!(window.alpha, 200);
    assert_eq!(window.layer, "top");
    assert_eq!(window.placement, WindowPlacement::Floating);
    assert_eq!(
        window.pid,
        i32::try_from(std::process::id()).ok(),
        "the test's own client"
    );
    assert!(!window.is_x11);
    let output = window.output.as_deref().expect("an output is on");
    assert!(done(&vaht, &["outputs"]).contains(output));
    for (action, placement) in [
        ("maximize vertical", WindowPlacement::MaximizedVertically),
        ("maximize horizontal", WindowPlacement::Maximized),
        ("tile 0 0 500 1000", WindowPlacement::Tiled),
        ("fullscreen", WindowPlacement::Fullscreen),
    ] {
        run(&vaht, &[action]);
        assert_eq!(only_window(&vaht).placement, placement, "{action}");
    }
}

#[test]
fn the_status_tells_the_key_mode_as_it_changes() {
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[(
            "bindings.toml",
            "[key_modes.resize]\n\"Left\" = \"resize -10 0\"\n",
        )],
    );
    let mut subscriber = vaht_ipc::Client::connect(&vaht.ipc_socket()).expect("vaht listens");
    subscriber
        .subscribe(vec![EventKind::Status])
        .expect("vaht takes the subscription");
    let mut next_mode = || {
        let event = subscriber.next_event().expect("an event");
        let Event::Status { status } = event else {
            panic!("not the status: {event:?}");
        };
        assert!(!status.is_locked);
        status.key_mode
    };
    assert_eq!(next_mode(), "default", "sent at once");
    run(&vaht, &["key-mode resize"]);
    assert_eq!(next_mode(), "resize");
    assert!(done(&vaht, &["status"]).contains("key mode\tresize\n"));
}

#[test]
fn the_status_says_whether_the_session_is_locked() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let mut client = TestClient::connect(vaht.socket());
    assert!(done(&vaht, &["status"]).contains("locked\tno\n"));
    assert!(client.lock_session([0, 0, 0]), "vaht says it is locked");
    assert!(done(&vaht, &["status"]).contains("locked\tyes\n"));
    client.unlock_session();
    assert!(done(&vaht, &["status"]).contains("locked\tno\n"));
}

#[test]
fn the_tray_and_the_input_devices_are_empty_headless() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    assert_eq!(done(&vaht, &["tray"]), "");
    assert_eq!(done(&vaht, &["input-devices"]), "");
}

#[test]
fn the_actions_are_listed_without_a_running_vaht() {
    let output = std::process::Command::new(EXECUTABLE)
        .arg("actions")
        .env_remove(vaht_ipc::SOCKET_VARIABLE)
        .env_remove("WAYLAND_DISPLAY")
        .output()
        .expect("vaht runs");
    assert!(output.status.success(), "{output:?}");
    let listed = String::from_utf8(output.stdout).expect("a command's output is UTF-8");
    assert!(
        listed.contains("workspace <number>|<name>|next|previous|last\t"),
        "{listed}"
    );
}
