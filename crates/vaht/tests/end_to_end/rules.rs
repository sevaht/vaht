//! Rules tests: `rules.toml` placing particular windows when they open,
//! checked by screenshots. The test client's windows have the app id
//! `vaht.test` and the titles `test window 1`, `test window 2`, and so on,
//! in the order they open.

use std::path::Path;
use std::time::Duration;

use serde_json::json;
use vaht_ipc::{Client, ConfigState, Reply, Request, RuleEdit};
use vaht_test_support::{
    BUILT_IN_METRICS, BUTTON_LEFT, HeadlessVaht, TestClient, WINDOW_COLOR, WINDOW_SIZE, keys,
};

use crate::common::{EXECUTABLE, message, request};

/// Starts vaht with `rules` as its `rules.toml`, and a client.
fn start(rules: &str) -> (HeadlessVaht, TestClient) {
    let vaht = HeadlessVaht::start_with_config(Path::new(EXECUTABLE), &[("rules.toml", rules)]);
    let client = TestClient::connect(vaht.socket());
    (vaht, client)
}

#[test]
fn a_rule_made_over_the_socket_applies_and_is_written_when_saved() {
    let (vaht, mut client) = start("# Mine.\n");
    let path = vaht.config_directory().join("rules.toml");
    let mut ipc =
        Client::connect(&vaht.ipc_socket()).expect("a started test vaht takes IPC connections");
    let mut ask = |request: Request| {
        ipc.request(&request)
            .expect("a started test vaht answers requests")
    };
    let insert = |rule: serde_json::Value| Request::RulesEdit {
        edits: vec![RuleEdit::Insert { at: None, rule }],
    };
    let Reply::Error { message, .. } = ask(insert(json!({ "match": {}, "nope": 1 }))) else {
        panic!("an unknown key is no rule");
    };
    assert!(message.contains("nope"), "{message}");
    let rule = json!({ "match": { "app_id": "vaht.test" }, "workspace": 2 });
    assert_eq!(ask(insert(rule.clone())), Reply::Done {});
    assert_eq!(
        ask(Request::RulesRead {}),
        Reply::Rules {
            rules: vec![rule],
            has_file: true,
            state: ConfigState::Changed,
        }
    );
    client.open_windows(1);
    let Reply::Windows { windows } = ask(Request::Windows { matching: None }) else {
        panic!("not the windows");
    };
    assert_eq!(windows[0].workspace, Some(2));
    assert_eq!(
        std::fs::read_to_string(&path).expect("the file was written before it is read"),
        "# Mine.\n"
    );
    assert_eq!(ask(Request::ConfigSave { file: None }), Reply::Done {});
    assert_eq!(
        std::fs::read_to_string(&path).expect("the file was written before it is read"),
        "# Mine.\n\n[[rule]]\nmatch = { app_id = \"vaht.test\" }\nworkspace = 2\n"
    );
}

#[test]
fn a_position_rule_centers_the_frame() {
    let (_vaht, mut client) =
        start("[[rule]]\nmatch = { app_id = \"vaht.test\" }\nposition = { anchor = \"center\" }\n");
    client.open_windows(1);
    let screenshot = client.screenshot();
    let content = screenshot
        .bounds_of(WINDOW_COLOR)
        .expect("the test's window is on the output in its own color");
    let frame_width = WINDOW_SIZE.0 + 2 * BUILT_IN_METRICS.border_width;
    let frame_height =
        WINDOW_SIZE.1 + BUILT_IN_METRICS.above_content() + BUILT_IN_METRICS.below_content();
    let frame_left = content.left - BUILT_IN_METRICS.border_width;
    let frame_top =
        content.top - 2 * BUILT_IN_METRICS.border_width - BUILT_IN_METRICS.titlebar_height;
    assert_eq!(
        (frame_left, frame_top),
        (
            (screenshot.width() - frame_width) / 2,
            (screenshot.height() - BUILT_IN_METRICS.taskbar_height - frame_height) / 2
        ),
        "centered in what the taskbar leaves"
    );
}

#[test]
fn a_size_rule_sizes_the_frame() {
    let frame_width = 400 + 2 * BUILT_IN_METRICS.border_width;
    let frame_height = 300 + BUILT_IN_METRICS.above_content() + BUILT_IN_METRICS.below_content();
    let (_vaht, mut client) = start(&format!(
        "[[rule]]\nmatch = {{ title = \"test window 1\" }}\n\
         size = [{frame_width}, {frame_height}]\n"
    ));
    client.open_windows(1);
    let content = client
        .screenshot()
        .bounds_of(WINDOW_COLOR)
        .expect("the test's window is on the output in its own color");
    assert_eq!(
        (
            content.right - content.left + 1,
            content.bottom - content.top + 1
        ),
        (400, 300),
        "the content is the frame less its lines, titlebar and handle"
    );
}

#[test]
fn a_workspace_rule_opens_the_window_there() {
    let (_vaht, mut client) =
        start("[[rule]]\nmatch = { title = { regex = \"test window [0-9]+\" } }\nworkspace = 2\n");
    client.open_windows(1);
    assert_eq!(
        client.screenshot().bounds_of(WINDOW_COLOR),
        None,
        "not on workspace 1"
    );
    client.type_chord(&[keys::LEFT_SUPER, keys::F2]);
    assert!(
        client.screenshot().bounds_of(WINDOW_COLOR).is_some(),
        "on workspace 2"
    );
}

/// Returns the workspace of the window `vaht windows` lists first: none
/// when it is on every one.
fn first_window_workspace(vaht: &HeadlessVaht) -> Option<usize> {
    let output = std::process::Command::new(EXECUTABLE)
        .args(["--json", "windows"])
        .env(vaht_ipc::SOCKET_VARIABLE, vaht.ipc_socket())
        .output()
        .expect("vaht runs");
    let reply: Reply = serde_json::from_slice(&output.stdout).expect("vaht prints one JSON reply");
    let Reply::Windows { windows } = reply else {
        panic!("not a window list: {reply:?}");
    };
    windows.first().expect("a window").workspace
}

#[test]
fn reapplying_rules_gives_open_windows_the_traits_the_rules_now_say() {
    let (vaht, mut client) = start("");
    client.open_windows(1);
    assert_eq!(first_window_workspace(&vaht), Some(1));
    let reloads = vaht.logged_count("configuration reloaded");
    std::fs::write(
        vaht.config_directory().join("rules.toml"),
        "[[rule]]\nmatch = { app_id = \"vaht.test\" }\nsticky = true\n",
    )
    .expect("the rules are written");
    vaht.wait_for_logged("configuration reloaded", reloads + 1);
    assert_eq!(
        first_window_workspace(&vaht),
        Some(1),
        "rules are for windows opening, until asked"
    );
    let output = std::process::Command::new(EXECUTABLE)
        .args(["run", "reapply-rules"])
        .env(vaht_ipc::SOCKET_VARIABLE, vaht.ipc_socket())
        .output()
        .expect("vaht runs");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        first_window_workspace(&vaht),
        None,
        "now on every workspace"
    );
}

/// Asks vaht to pick a window, on another thread; the reply comes through
/// the receiver.
fn pick_window(
    vaht: &HeadlessVaht,
) -> (
    std::thread::JoinHandle<()>,
    std::sync::mpsc::Receiver<Reply>,
) {
    let socket = vaht.ipc_socket();
    let (reply, replies) = std::sync::mpsc::channel();
    let asking = std::thread::spawn(move || {
        let picked = Client::connect(&socket)
            .expect("a started test vaht takes IPC connections")
            .request(&Request::PickWindow {})
            .expect("a started test vaht answers requests");
        reply.send(picked).expect("the test still waits");
    });
    (asking, replies)
}

#[test]
fn a_window_is_picked_by_a_click_that_does_not_reach_it() {
    let vaht = HeadlessVaht::start_with_config(Path::new(EXECUTABLE), &[]);
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(2);
    let content = client
        .screenshot()
        .bounds_of(WINDOW_COLOR)
        .expect("the windows are on screen");
    let (asking, replies) = pick_window(&vaht);
    vaht.wait_for_logged("picking a window by a click", 1);
    // The corner only the older window shows.
    client.click(content.left + 2, content.top + 2, BUTTON_LEFT);
    let Ok(Reply::PickedWindow {
        window: Some(window),
    }) = replies.recv_timeout(Duration::from_secs(10))
    else {
        panic!("no window was picked");
    };
    assert_eq!(window.id, 1);
    assert_eq!(window.app_id, "vaht.test");
    asking.join().expect("the asking thread does not panic");
    let Reply::Windows { windows } = request(&vaht, &Request::Windows { matching: None }) else {
        panic!("not the windows");
    };
    assert!(
        windows[0].is_focused && !windows[1].is_focused,
        "the click picked the window and focused nothing: {windows:?}"
    );
    // Not picking any more: the same click reaches the window.
    client.click(content.left + 2, content.top + 2, BUTTON_LEFT);
    let Reply::Windows { windows } = request(&vaht, &Request::Windows { matching: None }) else {
        panic!("not the windows");
    };
    assert!(
        windows
            .iter()
            .any(|window| window.id == 1 && window.is_focused),
        "{windows:?}"
    );
}

#[test]
fn picking_a_window_ends_with_none_on_escape_or_a_click_on_no_window() {
    let vaht = HeadlessVaht::start_with_config(Path::new(EXECUTABLE), &[]);
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    let (asking, replies) = pick_window(&vaht);
    vaht.wait_for_logged("picking a window by a click", 1);
    client.press_key(keys::ESCAPE);
    assert_eq!(
        replies.recv_timeout(Duration::from_secs(10)),
        Ok(Reply::PickedWindow { window: None })
    );
    asking.join().expect("the asking thread does not panic");
    let (asking, replies) = pick_window(&vaht);
    vaht.wait_for_logged("picking a window by a click", 2);
    let screen = client.screenshot();
    client.click(screen.width() - 5, screen.height() / 2, BUTTON_LEFT);
    assert_eq!(
        replies.recv_timeout(Duration::from_secs(10)),
        Ok(Reply::PickedWindow { window: None })
    );
    asking.join().expect("the asking thread does not panic");
}

#[test]
fn a_rule_matches_the_tag_a_program_gives_its_window() {
    let rules = "[[rule]]\nmatch = { tag = \"main window\" }\nworkspace = 2\n";
    let vaht = HeadlessVaht::start_with_config(Path::new(EXECUTABLE), &[("rules.toml", rules)]);
    let mut client = TestClient::connect(vaht.socket());
    client.open_tagged_window("main window");
    client.open_tagged_window("settings");
    let output = message(&vaht, &["windows"]);
    let listed = String::from_utf8_lossy(&output.stdout);
    let line_of = |tag: &str| {
        listed
            .lines()
            .find(|line| line.contains(&format!("({tag})")))
            .unwrap_or_else(|| panic!("no window tagged {tag} in {listed}"))
    };
    assert!(line_of("main window").contains("\t2\t"), "{listed}");
    assert!(line_of("settings").contains("\t1\t"), "{listed}");
}

#[test]
fn a_tag_and_description_a_program_gives_a_shown_window_are_listed() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let mut client = TestClient::connect(vaht.socket());
    client.open_tagged_window("main window");
    client.retag_newest_window("settings", "preferences of the program");
    let output = message(&vaht, &["windows"]);
    let listed = String::from_utf8_lossy(&output.stdout);
    assert!(listed.contains("(settings)"), "{listed}");
    let output = message(&vaht, &["--json", "windows"]);
    let json = String::from_utf8_lossy(&output.stdout);
    assert!(json.contains("preferences of the program"), "{json}");
}
