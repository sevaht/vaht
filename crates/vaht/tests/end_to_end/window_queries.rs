//! Finding windows, acting on those found, waiting for them, and following
//! what changes of them.

use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use rstest::rstest;
use vaht_ipc::{Client, Event, EventKind, Reply, Request, WindowDescription};
use vaht_test_support::{HeadlessVaht, TestClient};

use crate::common::{EXECUTABLE, done, message, refused, request, run};

/// Returns the windows `vaht windows <arguments>` lists.
fn windows(vaht: &HeadlessVaht, arguments: &[&str]) -> Vec<WindowDescription> {
    let output = message(vaht, &[&["--json", "windows"], arguments].concat());
    let reply: Reply = serde_json::from_slice(&output.stdout).expect("a JSON reply");
    let Reply::Windows { windows } = reply else {
        panic!("not a window list: {reply:?}");
    };
    windows
}

/// Returns the ids of the windows `vaht windows <arguments>` lists.
fn ids(vaht: &HeadlessVaht, arguments: &[&str]) -> Vec<u64> {
    windows(vaht, arguments)
        .into_iter()
        .map(|window| window.id)
        .collect()
}

/// A vaht with two windows of `vaht.test`, 1 and 2, and one of `other` over
/// them, 3.
fn three_windows() -> (HeadlessVaht, TestClient) {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(2);
    client.open_window_of_program("other");
    assert_eq!(ids(&vaht, &[]), [3, 2, 1]);
    (vaht, client)
}

/// Runs `vaht run <arguments> -` with `lines` as its standard input.
fn run_lines(vaht: &HeadlessVaht, lines: &str) -> Output {
    let mut running = Command::new(EXECUTABLE)
        .args(["run", "-"])
        .env(vaht_ipc::SOCKET_VARIABLE, vaht.ipc_socket())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("vaht runs");
    running
        .stdin
        .take()
        .expect("the child's input was piped")
        .write_all(lines.as_bytes())
        .expect("vaht reads the lines");
    running.wait_with_output().expect("vaht ends")
}

#[rstest]
#[case::program(&["--match", "app_id=vaht.test"], &[2, 1])]
#[case::expression(&["--match", "app_id~=ot.*"], &[3])]
#[case::focused(&["--match", "focused=true"], &[3])]
#[case::id(&["--match", "id=2"], &[2])]
#[case::both(&["--match", "app_id=vaht.test", "--match", "id=1"], &[1])]
#[case::json(&["--match", r#"{"not":{"app_id":"other"},"workspace":1}"#], &[2, 1])]
#[case::elsewhere(&["--match", "workspace=2"], &[])]
#[case::no_such_output(&["--match", "output=NOWHERE-1"], &[])]
fn windows_are_found_by_what_they_are(#[case] arguments: &[&str], #[case] expected: &[u64]) {
    let (vaht, _client) = three_windows();
    assert_eq!(ids(&vaht, arguments), expected);
}

#[test]
fn windows_are_found_by_their_process_and_output() {
    let (vaht, _client) = three_windows();
    let window = windows(&vaht, &[]).remove(0);
    let output = format!("output={}", window.output.expect("an output is on"));
    let pid = format!("pid={}", window.pid.expect("a client has a process"));
    assert_eq!(
        ids(&vaht, &["--match", &output, "--match", &pid]),
        [3, 2, 1]
    );
}

#[test]
fn a_command_says_how_it_failed_by_what_it_ends_with() {
    let (vaht, _client) = three_windows();
    let ends = |arguments: &[&str]| message(&vaht, arguments).status.code();
    assert_eq!(ends(&["windows", "--match", "app_id=other"]), Some(0));
    assert_eq!(ends(&["windows", "--match", "app_id=none"]), Some(1));
    assert_eq!(ends(&["windows", "--match", "class=none"]), Some(2));
    assert_eq!(ends(&["run", "--match", "app_id=none", "close"]), Some(1));
    assert_eq!(ends(&["run", "dance"]), Some(2));
    assert_eq!(ends(&["run", "{dance"]), Some(2));
    let nowhere = Command::new(EXECUTABLE)
        .arg("windows")
        .env(vaht_ipc::SOCKET_VARIABLE, "/nonexistent/socket")
        .output()
        .expect("vaht runs");
    assert_eq!(nowhere.status.code(), Some(3), "{nowhere:?}");
}

#[test]
fn a_command_runs_on_the_topmost_window_that_matches_or_on_every_one() {
    let (vaht, _client) = three_windows();
    let shaded = || -> Vec<u64> {
        windows(&vaht, &[])
            .into_iter()
            .filter(|window| window.is_shaded)
            .map(|window| window.id)
            .collect()
    };
    run(&vaht, &["--match", "app_id=vaht.test", "shade", "on"]);
    assert_eq!(shaded(), [2]);
    let told = done(
        &vaht,
        &[
            "--json",
            "run",
            "--match",
            "app_id=vaht.test",
            "--all",
            "shade",
            "on",
        ],
    );
    assert_eq!(told.trim(), r#"{"reply":"ran","windows":[2,1]}"#);
    assert_eq!(shaded(), [2, 1]);
}

#[test]
fn a_command_takes_the_forms_a_binding_does() {
    let (vaht, _client) = three_windows();
    run(
        &vaht,
        &[r#"{"for_each":{"app_id":"vaht.test"},"do":"shade on"}"#],
    );
    run(
        &vaht,
        &["--window", "3", r#"["stick on", {"set-layer":"top"}]"#],
    );
    let listed = windows(&vaht, &[]);
    assert!(listed[1].is_shaded && listed[2].is_shaded, "{listed:?}");
    assert_eq!(listed[0].workspace, None, "on every one");
    assert_eq!(listed[0].layer, "top");
}

#[test]
fn a_sequence_goes_on_after_what_cannot_be_done_and_says_so() {
    let (vaht, _client) = three_windows();
    let told = refused(&vaht, &["run", r#"["workspace 99", "shade on"]"#]);
    assert!(told.contains("there is no workspace 99"), "{told}");
    assert!(windows(&vaht, &[])[0].is_shaded, "the rest was done");
}

#[test]
fn each_line_of_standard_input_is_run_and_a_failure_named_by_its_line() {
    let (vaht, _client) = three_windows();
    let output = run_lines(
        &vaht,
        "# the top one\nshade on\n\nworkspace 99\n{\"stick\":\"on\"}\n",
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let told = String::from_utf8_lossy(&output.stderr);
    assert!(told.contains("line 4: there is no workspace 99"), "{told}");
    let top = windows(&vaht, &[]).remove(0);
    assert!(top.is_shaded, "before it");
    assert_eq!(top.workspace, None, "and after it");
}

#[test]
fn a_window_out_of_sight_is_activated_but_not_focused() {
    let (vaht, _client) = three_windows();
    run(&vaht, &["minimize", "on"]);
    run(&vaht, &["workspace", "2"]);
    let told = refused(&vaht, &["run", "--window", "3", "focus"]);
    assert!(told.contains("`activate`"), "{told}");
    run(&vaht, &["--window", "3", "activate"]);
    let listed = windows(&vaht, &["--match", "focused=true"]);
    assert_eq!(listed[0].id, 3);
    assert!(!listed[0].is_minimized);
}

#[test]
fn a_program_sought_again_brings_its_next_window_forward() {
    let (vaht, _client) = three_windows();
    let focused = || ids(&vaht, &["--match", "focused=true"]);
    for expected in [2, 1, 2] {
        run(&vaht, &["focus-or-exec", "vaht.test", "false"]);
        assert_eq!(focused(), [expected]);
    }
}

#[test]
fn workspaces_and_outputs_are_named_in_commands() {
    let settings = "[workspaces]\nnames = [\"web\", \"my mail\"]\n";
    let vaht = HeadlessVaht::start_with_outputs(
        Path::new(EXECUTABLE),
        "800x600,640x480",
        &[("settings.toml", settings.as_bytes())],
    );
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    let Reply::Outputs { outputs, .. } = request(&vaht, &Request::Outputs {}) else {
        panic!("not the outputs");
    };
    let now_on = windows(&vaht, &[]).remove(0).output;
    let other = outputs
        .iter()
        .find(|output| Some(&output.connector) != now_on.as_ref())
        .expect("there are two outputs");
    run(&vaht, &["send-to-output", &other.connector]);
    assert_eq!(
        windows(&vaht, &[]).remove(0).output.as_ref(),
        Some(&other.connector)
    );
    let told = refused(&vaht, &["run", "send-to-output", "NOWHERE-1"]);
    assert!(told.contains("NOWHERE-1"), "{told}");

    run(&vaht, &["send-to-workspace", "my mail"]);
    let Reply::Workspaces { workspaces } = request(&vaht, &Request::Workspaces {}) else {
        panic!("not the workspaces");
    };
    let counts: Vec<usize> = workspaces
        .iter()
        .map(|workspace| workspace.window_count)
        .collect();
    assert_eq!(counts, [0, 1]);
    assert_eq!(workspaces[1].last_focused_window, Some(1));
    let told = refused(&vaht, &["run", "workspace", "nowhere"]);
    assert!(told.contains("no workspace named `nowhere`"), "{told}");
}

#[test]
fn the_pointer_is_told_with_the_window_under_it() {
    let (vaht, mut client) = three_windows();
    let area = windows(&vaht, &[])[0].content_area;
    client.move_pointer_to(
        u32::try_from(area.x + 5).expect("on the output"),
        u32::try_from(area.y + 5).expect("on the output"),
    );
    let Reply::Pointer { x, y, window, .. } = request(&vaht, &Request::Pointer {}) else {
        panic!("not the pointer");
    };
    assert_eq!((x, y, window), (area.x + 5, area.y + 5, Some(3)));
    run(&vaht, &["--under-pointer", "minimize"]);
    assert!(windows(&vaht, &["--match", "id=3"])[0].is_minimized);
    run(&vaht, &["show-desktop"]);
    let Reply::Pointer { window: None, .. } = request(&vaht, &Request::Pointer {}) else {
        panic!("no window is shown");
    };
    refused(&vaht, &["run", "--under-pointer", "close"]);
}

#[test]
fn a_program_waits_for_a_window_to_open_and_to_close() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let mut client = TestClient::connect(vaht.socket());
    let wait = |arguments: &[&str]| {
        Command::new(EXECUTABLE)
            .args([&["wait-window", "--match", "app_id=vaht.test"], arguments].concat())
            .env(vaht_ipc::SOCKET_VARIABLE, vaht.ipc_socket())
            .stdout(Stdio::piped())
            .spawn()
            .expect("vaht runs")
    };
    // Two at a time, each answered.
    let opening = [wait(&[]), wait(&["--timeout", "60"])];
    vaht.wait_for_logged("an IPC client waits for a window", 2);
    client.open_windows(1);
    for waiting in opening {
        let output = waiting.wait_with_output().expect("vaht ends");
        assert!(output.status.success(), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stdout).starts_with("1\t"),
            "the window: {output:?}"
        );
    }
    let closing = wait(&["--closed"]);
    vaht.wait_for_logged("an IPC client waits for a window", 3);
    client.close_windows();
    let output = closing.wait_with_output().expect("vaht ends");
    assert!(output.status.success(), "{output:?}");
    drop(client);
    vaht.stop().assert_nothing_left_behind();
}

#[test]
fn a_wait_ends_when_its_time_is_up() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let output = message(
        &vaht,
        &["wait-window", "--match", "app_id=none", "--timeout", "1"],
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    vaht.wait_for_ipc_disconnections(1);
    vaht.stop().assert_nothing_left_behind();
}

#[test]
fn a_follower_of_changes_is_told_every_window_and_then_only_what_changed() {
    let (vaht, mut client) = three_windows();
    let every = || Changes {
        opened: vec![3, 2, 1],
        ..Changes::default()
    };
    let mut first = subscribed(&vaht, EventKind::WindowChanges);
    assert_eq!(next_changes(&mut first), every());
    run(&vaht, &["--window", "1", "shade", "on"]);
    assert_eq!(
        next_changes(&mut first),
        Changes {
            changed: vec![1],
            ..Changes::default()
        }
    );
    let mut second = subscribed(&vaht, EventKind::WindowChanges);
    assert_eq!(next_changes(&mut second), every());
    client.close_windows();
    for follower in [&mut first, &mut second] {
        let mut gone = Vec::new();
        while gone.len() < 3 {
            let changes = next_changes(follower);
            assert!(changes.opened.is_empty(), "told already: {changes:?}");
            gone.extend(changes.closed);
        }
        gone.sort_unstable();
        assert_eq!(gone, [1, 2, 3]);
    }
}

#[test]
fn a_later_subscriber_is_sent_a_list_that_did_not_change_since() {
    let (vaht, _client) = three_windows();
    let mut first = subscribed(&vaht, EventKind::Workspaces);
    let told = first.next_event().expect("an event");
    let mut second = subscribed(&vaht, EventKind::Workspaces);
    assert_eq!(second.next_event().expect("an event"), told);
    run(&vaht, &["workspace", "2"]);
    let changed = first.next_event().expect("an event");
    assert_ne!(changed, told, "the first is not sent the same again");
    assert_eq!(second.next_event().expect("an event"), changed);
}

/// Returns a client of `vaht` that subscribed to `kind`.
fn subscribed(vaht: &HeadlessVaht, kind: EventKind) -> Client {
    let mut client =
        Client::connect(&vaht.ipc_socket()).expect("a started test vaht takes IPC connections");
    client
        .subscribe(vec![kind])
        .expect("vaht takes subscriptions");
    client
}

/// The ids of the windows that something happened to.
#[derive(Debug, Default, PartialEq, Eq)]
struct Changes {
    /// Those that opened.
    opened: Vec<u64>,
    /// Those that changed.
    changed: Vec<u64>,
    /// Those that closed.
    closed: Vec<u64>,
}

/// Waits for the next change of the windows `follower` is told of.
fn next_changes(follower: &mut Client) -> Changes {
    let event = follower.next_event().expect("an event");
    let Event::WindowChanges {
        opened,
        changed,
        closed,
    } = event
    else {
        panic!("not what changed: {event:?}");
    };
    let ids = |windows: Vec<WindowDescription>| windows.iter().map(|window| window.id).collect();
    Changes {
        opened: ids(opened),
        changed: ids(changed),
        closed,
    }
}
