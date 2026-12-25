//! IPC tests: the commands that ask a running vaht, and programs vaht starts
//! finding its socket.

use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Command, Stdio};

use vaht_ipc::{
    Client, ConfigEdit, ConfigFile, ConfigPath, DialogAppearance, Event, EventKind, Reply, Request,
    WindowDescription,
};
use vaht_test_support::{HeadlessVaht, Screenshot, TestClient, wait_for_file};

use crate::common::{EXECUTABLE, message, request};

/// Runs `vaht --json` with `arguments` and returns the reply.
fn ask(vaht: &HeadlessVaht, arguments: &[&str]) -> Reply {
    let output = message(vaht, &[&["--json"], arguments].concat());
    serde_json::from_slice(&output.stdout).expect("vaht prints one JSON reply")
}

/// Returns the windows vaht lists.
fn windows(vaht: &HeadlessVaht) -> Vec<WindowDescription> {
    let reply = ask(vaht, &["windows"]);
    let Reply::Windows { windows } = reply else {
        panic!("not a window list: {reply:?}");
    };
    windows
}

#[test]
fn windows_are_listed_topmost_first_with_the_focused_one_marked() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(2);
    let listed = windows(&vaht);
    assert_eq!(listed.len(), 2, "{listed:?}");
    assert!(listed[0].is_focused, "the newest window is on top, focused");
    assert!(!listed[1].is_focused);
    assert_eq!(listed[0].workspace, Some(1));
    let readable = message(&vaht, &["windows"]);
    assert!(readable.status.success());
    assert_eq!(
        String::from_utf8_lossy(&readable.stdout).lines().count(),
        2,
        "a line per window"
    );
}

#[test]
fn a_command_runs_on_the_window_named() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(2);
    let below = windows(&vaht)[1].id.to_string();
    let output = message(&vaht, &["run", "--window", &below, "shade"]);
    assert!(output.status.success(), "{output:?}");
    let shaded: Vec<bool> = windows(&vaht)
        .iter()
        .map(|window| window.is_shaded)
        .collect();
    assert_eq!(shaded, [false, true], "only the window named");
}

#[test]
fn a_command_changes_the_workspace_shown() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let output = message(&vaht, &["run", "workspace", "2"]);
    assert!(output.status.success(), "{output:?}");
    let listed = String::from_utf8(message(&vaht, &["workspaces"]).stdout)
        .expect("the output is UTF-8 text");
    assert!(listed.contains("* 2\tWorkspace 2"), "{listed}");
}

#[test]
fn a_command_vaht_does_not_know_fails_with_its_reason() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let output = message(&vaht, &["run", "dance"]);
    assert!(!output.status.success());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains("dance"), "{error}");
    let output = message(&vaht, &["run", "--window", "999", "close"]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("no window 999"));
}

#[test]
fn the_log_filter_is_told_changed_and_reset_while_vaht_runs() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let filter = |arguments: &[&str]| {
        let reply = ask(&vaht, &[&["log-filter"], arguments].concat());
        let Reply::LogFilter { directives } = reply else {
            panic!("not a filter: {reply:?}");
        };
        directives
    };
    let started = filter(&[]);
    // A single directive: tracing prints several in an order of its own.
    assert_eq!(filter(&["vaht_compositor=trace"]), "vaht_compositor=trace");
    assert_eq!(filter(&[]), "vaht_compositor=trace", "kept");
    assert_eq!(
        filter(&["reset"]),
        started,
        "back to the one it started with"
    );
}

#[test]
fn an_invalid_log_filter_is_refused_and_the_filter_kept() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let before = message(&vaht, &["log-filter"]);
    let output = message(&vaht, &["log-filter", "vaht=nonsense"]);
    assert!(!output.status.success(), "refused");
    assert_eq!(
        message(&vaht, &["log-filter"]).stdout,
        before.stdout,
        "unchanged"
    );
}

#[test]
fn programs_vaht_starts_are_told_where_its_socket_is() {
    let files =
        tempfile::tempdir().expect("the system's temporary directory takes new directories");
    let marker = files.path().join("socket");
    let script = format!(
        "#!/bin/sh\nprintf %s \"$VAHT_SOCKET\" > '{}'\n",
        marker.display()
    );
    let vaht = HeadlessVaht::start_with_config(Path::new(EXECUTABLE), &[("autostart", &script)]);
    let told = wait_for_file(&marker, |contents| !contents.is_empty());
    assert_eq!(Path::new(&told), vaht.ipc_socket());
}

#[test]
fn the_running_vaht_tells_what_it_knows_of_itself() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let mut client =
        Client::connect(&vaht.ipc_socket()).expect("a started test vaht takes IPC connections");
    let Reply::Diagnostics {
        version,
        backend,
        is_lid_closed,
        ..
    } = client
        .request(&Request::Diagnostics {})
        .expect("a started test vaht answers requests")
    else {
        panic!("not diagnostics");
    };
    assert_eq!(version, env!("CARGO_PKG_VERSION"));
    assert_eq!(backend, "headless");
    assert!(!is_lid_closed);
    drop(client);
    vaht.wait_for_ipc_disconnections(1);
    vaht.stop().assert_nothing_left_behind();
}

#[test]
fn a_screenshot_of_the_output_is_saved_as_a_png_of_its_size() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let directory =
        tempfile::tempdir().expect("the system's temporary directory takes new directories");
    let saved = message(
        &vaht,
        &[
            "run",
            "screenshot",
            "output",
            directory
                .path()
                .to_str()
                .expect("the test's paths are UTF-8"),
        ],
    );
    assert!(saved.status.success(), "{saved:?}");
    let shot = Screenshot::saved_in(directory.path());
    let Reply::Outputs { outputs, .. } = ask(&vaht, &["outputs"]) else {
        panic!("not outputs");
    };
    let mode = outputs[0].mode.expect("the output is on");
    assert_eq!(
        (shot.width(), shot.height()),
        (
            u32::try_from(mode.width).expect("the test's numbers fit the type"),
            u32::try_from(mode.height).expect("the test's numbers fit the type")
        )
    );
    vaht.stop().assert_nothing_left_behind();
}

#[test]
fn doctor_reports_on_a_running_vaht() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let output = message(&vaht, &["--json", "doctor"]);
    let report: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("a JSON report on standard output");
    let findings = report.as_array().expect("a list of findings");
    let says = |section: &str, text: &str| {
        findings.iter().any(|finding| {
            finding["section"] == section
                && finding["message"]
                    .as_str()
                    .is_some_and(|message| message.contains(text))
        })
    };
    assert!(says("versions", "the running vaht is"), "{findings:?}");
    assert!(says("graphics", "headless backend"), "{findings:?}");
}

#[test]
fn a_connection_is_open_while_any_copy_of_its_socket_is() {
    // A program another test thread starts holds a copy of this test's
    // sockets until it begins; here a program holds one on purpose, every
    // time, so the connection outlives the test dropping its own.
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let socket =
        UnixStream::connect(vaht.ipc_socket()).expect("a started test vaht takes IPC connections");
    let copy = socket.try_clone().expect("the socket is copied");
    let mut holder = Command::new("sleep")
        .arg("60")
        .stdin(Stdio::from(OwnedFd::from(copy)))
        .spawn()
        .expect("sleep runs");
    drop(socket);
    // Another connection asks and goes; once vaht has seen that one end,
    // it has read everything that came before it, the first connection's
    // closed copy included.
    assert!(matches!(ask(&vaht, &["version"]), Reply::Version { .. }));
    vaht.wait_for_ipc_disconnections(1);
    assert_eq!(
        vaht.logged_count("IPC client gone"),
        1,
        "only the asking one ended: the copy keeps the first open"
    );
    holder.kill().expect("sleep is stopped");
    holder.wait().expect("sleep is waited for");
    vaht.wait_for_ipc_disconnections(2);
    vaht.stop().assert_nothing_left_behind();
}

#[test]
fn connections_leave_nothing_behind() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    for _ in 0..3 {
        assert!(matches!(ask(&vaht, &["version"]), Reply::Version { .. }));
    }
    let socket = vaht.ipc_socket();
    let report = vaht.stop();
    report.assert_nothing_left_behind();
    assert!(!socket.exists(), "the socket is removed as vaht stops");
}

#[test]
fn a_window_in_a_lower_layer_stays_under_when_raised() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(2);
    let top = windows(&vaht)[0].id;
    let id = top.to_string();
    for command in [["set-layer", "bottom"], ["raise", ""]] {
        let mut arguments = vec!["run", "--window", &id, command[0]];
        arguments.extend(command[1..].iter().filter(|word| !word.is_empty()));
        let output = message(&vaht, &arguments);
        assert!(output.status.success(), "{output:?}");
    }
    let order: Vec<u64> = windows(&vaht).iter().map(|window| window.id).collect();
    assert_eq!(
        order.last(),
        Some(&top),
        "under the normal window: {order:?}"
    );
}

#[test]
fn cycling_in_opening_order_goes_through_windows_as_they_opened() {
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[(
            "bindings.toml",
            "[keys]\nF1 = { action = \"next-window\", order = \"opening\" }\n",
        )],
    );
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(3);
    let focused = |vaht: &HeadlessVaht| {
        windows(vaht)
            .into_iter()
            .find(|window| window.is_focused)
            .map(|window| window.id)
    };
    let mut opened: Vec<u64> = windows(&vaht).iter().map(|window| window.id).collect();
    opened.sort_unstable();
    assert_eq!(focused(&vaht), Some(opened[2]), "the newest");
    client.type_chord(&[vaht_test_support::keys::F1]);
    assert_eq!(focused(&vaht), Some(opened[0]), "around to the first");
    client.type_chord(&[vaht_test_support::keys::F1]);
    assert_eq!(focused(&vaht), Some(opened[1]));
}

#[test]
fn commands_can_be_turned_off_for_other_programs() {
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[("settings.toml", "[ipc]\nallow_commands = false\n")],
    );
    let output = message(&vaht, &["run", "workspace", "2"]);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("allow_commands"),
        "{output:?}"
    );
    assert!(
        message(&vaht, &["workspaces"]).status.success(),
        "asking is still allowed"
    );
}

#[test]
fn programs_vaht_starts_learn_the_desktop_and_session() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let directory = tempfile::tempdir().expect("a directory for the result");
    let result = directory.path().join("environment");
    let command = format!(
        "exec printf '%s %s %s' \"$XDG_CURRENT_DESKTOP\" \"$XDG_SESSION_DESKTOP\" \
         \"$XDG_SESSION_TYPE\" > {}",
        result.display()
    );
    let output = message(&vaht, &["run", &command]);
    assert!(output.status.success(), "{output:?}");
    wait_for_file(&result, |text| text == "vaht vaht wayland");
}

#[test]
fn a_subscriber_hears_each_list_at_once_and_whenever_it_changes() {
    use std::io::BufRead as _;

    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let mut follower = Command::new(EXECUTABLE)
        .args(["--json", "subscribe", "workspaces", "windows"])
        .env(vaht_ipc::SOCKET_VARIABLE, vaht.ipc_socket())
        .stdout(Stdio::piped())
        .spawn()
        .expect("vaht runs");
    let (lines, received) = std::sync::mpsc::channel();
    let stdout = follower
        .stdout
        .take()
        .expect("the child's output was piped");
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(stdout)
            .lines()
            .map_while(Result::ok)
        {
            if lines.send(line).is_err() {
                return;
            }
        }
    });
    let next = || -> Event {
        let line = received
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("an event in time");
        serde_json::from_str(&line).expect("an event")
    };
    let current = |event: &Event| match event {
        Event::Workspaces { workspaces } => workspaces
            .iter()
            .find(|workspace| workspace.is_current)
            .map(|workspace| workspace.number),
        Event::Windows { .. }
        | Event::Outputs { .. }
        | Event::Config { .. }
        | Event::Brightness { .. }
        | Event::DialogAppearance { .. }
        | Event::BackgroundWork { .. } => None,
    };
    let first = [next(), next()];
    assert!(
        first.iter().any(|event| current(event) == Some(1)),
        "{first:?}"
    );
    assert!(
        first
            .iter()
            .any(|event| matches!(event, Event::Windows { windows } if windows.is_empty())),
        "{first:?}"
    );

    assert!(message(&vaht, &["run", "workspace", "2"]).status.success());
    assert_eq!(current(&next()), Some(2), "only the list that changed");

    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    let opened = loop {
        if let Event::Windows { windows } = next()
            && !windows.is_empty()
        {
            break windows;
        }
    };
    assert_eq!(opened[0].app_id, "vaht.test");
    follower
        .kill()
        .expect("the child runs until the test stops it");
    // Reaps it; how a killed process exited says nothing here.
    let _ = follower.wait();
}

#[test]
fn a_modal_dialog_is_listed_with_its_parent_and_keeps_the_focus() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(2);
    client.open_dialog(0, true);
    let id_of = |title: &str| {
        windows(&vaht)
            .into_iter()
            .find(|window| window.title == title)
            .unwrap_or_else(|| panic!("{title} is listed"))
            .id
    };
    let (parent, other, dialog) = (
        id_of("test window 1"),
        id_of("test window 2"),
        id_of("test dialog"),
    );
    let listed = windows(&vaht);
    assert_eq!(listed[0].id, dialog, "the new dialog is on top: {listed:?}");
    assert_eq!(listed[0].parent, Some(parent));
    let focus = |window: u64| {
        let output = message(&vaht, &["run", "--window", &window.to_string(), "focus"]);
        assert!(output.status.success(), "{output:?}");
        windows(&vaht)
            .into_iter()
            .find(|window| window.is_focused)
            .map(|window| window.id)
    };
    assert_eq!(focus(other), Some(other));
    assert_eq!(focus(parent), Some(dialog), "the modal dialog keeps it");
}

/// Starts `vaht pick --title Share` with `items` on its standard input,
/// once vaht shows them, and returns it running.
fn start_pick(vaht: &HeadlessVaht, items: &str) -> std::process::Child {
    use std::io::Write as _;
    let mut pick = Command::new(EXECUTABLE)
        .args(["pick", "--title", "Share"])
        .env(vaht_ipc::SOCKET_VARIABLE, vaht.ipc_socket())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("vaht pick runs");
    pick.stdin
        .take()
        .expect("its input")
        .write_all(items.as_bytes())
        .expect("the items are written");
    vaht.wait_for_logged("asking the user to pick", 1);
    pick
}

#[test]
fn a_pick_prints_the_item_chosen_from_vahts_menu() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let mut client = TestClient::connect(vaht.socket());
    let items = ["Output: HEADLESS-1", "Window: notes"];
    let pick = start_pick(&vaht, &format!("{}\n\n{}\n", items[0], items[1]));
    client.press_key(vaht_test_support::keys::DOWN);
    client.release_key(vaht_test_support::keys::DOWN);
    client.press_key(vaht_test_support::keys::ENTER);
    client.release_key(vaht_test_support::keys::ENTER);
    let output = pick.wait_with_output().expect("vaht pick ends");
    assert!(output.status.success(), "{output:?}");
    let chosen = String::from_utf8(output.stdout).expect("the output is UTF-8 text");
    assert!(
        items.contains(&chosen.trim_end()),
        "one of the items: {chosen:?}"
    );
    assert!(
        chosen.ends_with('\n') && chosen.lines().count() == 1,
        "{chosen:?}"
    );
}

#[test]
fn a_pick_closed_without_a_choice_fails_and_prints_nothing() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let mut client = TestClient::connect(vaht.socket());
    let pick = start_pick(&vaht, "Output: HEADLESS-1\n");
    client.press_key(vaht_test_support::keys::ESCAPE);
    client.release_key(vaht_test_support::keys::ESCAPE);
    let output = pick.wait_with_output().expect("vaht pick ends");
    assert!(!output.status.success(), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
}

#[test]
fn nothing_to_pick_fails_at_once() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let output = Command::new(EXECUTABLE)
        .args(["pick"])
        .env(vaht_ipc::SOCKET_VARIABLE, vaht.ipc_socket())
        .stdin(Stdio::null())
        .output()
        .expect("vaht pick runs");
    assert!(
        !output.status.success() && output.stdout.is_empty(),
        "{output:?}"
    );
}

/// Runs `vaht --json config <arguments>` and returns the reply.
fn config(vaht: &HeadlessVaht, arguments: &[&str]) -> Reply {
    ask(vaht, &[&["config"], arguments].concat())
}

#[test]
fn the_configuration_files_are_listed_with_their_state_and_the_styles() {
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[("styles/mine.toml", "[default]\ntext_color = \"white\"\n")],
    );
    let Reply::ConfigFiles {
        files,
        directory,
        styles,
        style_options,
        problems,
    } = config(&vaht, &["files"])
    else {
        panic!("not a file list");
    };
    assert_eq!(
        files,
        [
            ConfigFile::Settings,
            ConfigFile::Bindings,
            ConfigFile::Rules,
            ConfigFile::Menus,
        ]
        .map(|file| vaht_ipc::ConfigFileStatus {
            file,
            state: vaht_ipc::ConfigState::Clean,
        })
    );
    assert_eq!(
        Path::new(&directory),
        vaht.config_directory(),
        "where a relative path is from"
    );
    assert!(styles.contains(&"mine".to_owned()), "{styles:?}");
    assert_eq!(
        styles.first().map(String::as_str),
        Some("default"),
        "the default style, which needs no file, first"
    );
    let declared: Vec<&str> = style_options
        .iter()
        .map(|option| option.name.as_str())
        .collect();
    assert_eq!(
        declared,
        [
            "outline",
            "shading",
            "palette",
            "taskbar_outline",
            "taskbar_shading",
            "focused_palette",
            "focused_outline",
            "focused_shading",
            "unfocused_palette",
            "unfocused_outline",
            "unfocused_shading",
            "menu_palette",
            "menu_outline",
            "menu_shading",
            "attention_palette",
            "attention_outline",
            "attention_shading",
            "taskbar_size",
            "titlebar_size",
            "menu_size"
        ],
        "the built-in style's options"
    );
    assert_eq!(style_options[2].name, "palette");
    assert_eq!(style_options[2].chosen, "graphite");
    assert_eq!(
        problems,
        Vec::<String>::new(),
        "a valid configuration has none"
    );
}

#[test]
fn the_schema_describes_each_setting_with_its_range_and_documentation() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let Reply::ConfigSchema { schema } = request(
        &vaht,
        &Request::ConfigSchema {
            file: ConfigFile::Settings,
        },
    ) else {
        panic!("not a schema");
    };
    assert_eq!(
        schema["$schema"], "https://json-schema.org/draft/2020-12/schema",
        "{schema}"
    );
    let passes = &schema["$defs"]["BlurPasses"];
    assert_eq!(
        (&passes["minimum"], &passes["maximum"]),
        (&1.into(), &6.into()),
        "{passes}"
    );
    assert!(
        schema["$defs"]["BlurSettings"]["properties"]["enabled"]["description"]
            .as_str()
            .is_some_and(|text| text.contains("blur")),
        "the documentation is the doc comment's"
    );
}

#[test]
fn what_the_settings_say_now_is_read_with_what_is_changed_in_place() {
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[("settings.toml", "[blur]\npasses = 5\n")],
    );
    let Reply::ConfigRead {
        value,
        defaults,
        changed,
        ..
    } = config(&vaht, &["get", "settings"])
    else {
        panic!("not a reading");
    };
    assert_eq!(value["blur"]["passes"], 5, "the file's value");
    assert_eq!(defaults["blur"]["passes"], 3, "vaht's default");
    assert_eq!(
        value["blur"]["spread"], 3,
        "what the file leaves out, as defaulted"
    );
    assert!(changed.is_empty(), "{changed:?}");
    let run = |command: &str| {
        let output = message(&vaht, &["run", "set-setting", command]);
        assert!(output.status.success(), "{output:?}");
    };
    run("blur.spread 7");
    let Reply::ConfigRead { value, changed, .. } = config(&vaht, &["get", "settings"]) else {
        panic!("not a reading");
    };
    assert_eq!(value["blur"]["spread"], 7, "a change made in place shows");
    assert_eq!(
        changed,
        [ConfigPath::parse("blur.spread").expect("blur.spread is a path")]
    );
    run("blur.spread 3");
    let Reply::ConfigRead { changed, .. } = config(&vaht, &["get", "settings"]) else {
        panic!("not a reading");
    };
    assert!(changed.is_empty(), "back to vaht's own: {changed:?}");
}

#[test]
fn a_table_changed_and_changed_back_as_the_outputs_window_does_is_no_change() {
    // A file that leaves the buttons out: back means back to vaht's own.
    let vaht = HeadlessVaht::start_with_config(Path::new(EXECUTABLE), &[("settings.toml", "")]);
    let Reply::ConfigRead { defaults, .. } = config(&vaht, &["get", "settings"]) else {
        panic!("not a reading");
    };
    let buttons = defaults["windows"]["frame"]["titlebar_buttons"].clone();
    let mut moved = buttons.clone();
    moved["right"]
        .as_array_mut()
        .expect("a list of buttons")
        .reverse();
    let set = |value: &serde_json::Value| {
        let reply = request(
            &vaht,
            &Request::ConfigEdit {
                file: ConfigFile::Settings,
                edits: vec![ConfigEdit::Set {
                    path: ConfigPath::parse("windows.frame.titlebar_buttons")
                        .expect("the test's key is well-formed"),
                    value: value.clone(),
                }],
            },
        );
        assert!(matches!(reply, Reply::Done {}), "{reply:?}");
        let Reply::ConfigRead { changed, .. } = config(&vaht, &["get", "settings"]) else {
            panic!("not a reading");
        };
        changed
    };
    assert_eq!(set(&moved).len(), 1, "a button moved");
    assert!(set(&buttons).is_empty(), "moved back");
}

#[test]
fn a_file_not_described_yet_is_refused_plainly() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let Reply::Error { message } = request(
        &vaht,
        &Request::ConfigSchema {
            file: ConfigFile::Bindings,
        },
    ) else {
        panic!("not an error");
    };
    assert!(message.contains("bindings.toml"), "{message}");
}

#[test]
fn what_msg_config_get_prints_is_a_line_per_setting() {
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[("settings.toml", "[blur]\npasses = 5\n")],
    );
    let output = message(&vaht, &["config", "get"]);
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).expect("the output is UTF-8 text");
    assert!(text.contains("  blur.passes = 5\n"), "{text}");
    assert!(
        text.contains("  logging.delete_after_days = unset\n"),
        "{text}"
    );
}

/// Waits until vaht lists `count` windows, as a subscriber hears of them.
fn wait_for_windows(vaht: &HeadlessVaht, count: usize) -> Vec<WindowDescription> {
    let mut events =
        Client::connect(&vaht.ipc_socket()).expect("a started test vaht takes IPC connections");
    events
        .set_read_timeout(Some(std::time::Duration::from_secs(20)))
        .expect("a Unix socket takes a read timeout");
    events
        .subscribe(vec![EventKind::Windows])
        .expect("a started test vaht takes subscriptions");
    loop {
        // The list comes at once, then whenever it changes.
        match events.next_event() {
            Ok(Event::Windows { windows }) if windows.len() == count => return windows,
            Ok(_) => {}
            Err(error) => panic!("vaht never listed {count} windows: {error}"),
        }
    }
}

#[test]
fn each_dialog_is_shown_by_one_program_under_its_own_application_id() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let mut shown = Vec::new();
    for (action, app_id) in [
        ("run-dialog", "vaht-run"),
        ("command-dialog", "vaht-command"),
        ("run-dialog", "vaht-run"),
    ] {
        assert!(message(&vaht, &["run", action]).status.success());
        let dialog = wait_for_windows(&vaht, 1).remove(0);
        assert_eq!(dialog.app_id, app_id);
        let server = vaht
            .child_status("vaht-dialog")
            .expect("the dialogs' program runs");
        shown.push(server.pid());
        close(&vaht, dialog.id);
        wait_for_windows(&vaht, 0);
    }
    assert!(
        shown.windows(2).all(|pair| pair[0] == pair[1]),
        "one program showed them all: {shown:?}"
    );
}

#[test]
fn the_dialogs_program_that_ends_leaves_no_warning_and_is_started_again() {
    // The reader of its error output removes itself when it ends; removing a
    // source that was only disabled makes calloop warn.
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    assert!(message(&vaht, &["run", "run-dialog"]).status.success());
    let dialog = wait_for_windows(&vaht, 1).remove(0);
    let server = vaht
        .child_status("vaht-dialog")
        .expect("the dialogs' program runs");
    close(&vaht, dialog.id);
    wait_for_windows(&vaht, 0);
    terminate(server.pid());
    vaht.wait_for_logged("program exited", 1);
    assert!(message(&vaht, &["run", "run-dialog"]).status.success());
    assert_eq!(wait_for_windows(&vaht, 1).remove(0).app_id, "vaht-run");
    let report = vaht.stop();
    assert_eq!(
        report.log_count("Failed to unregister source"),
        0,
        "calloop warned about a source"
    );
}

/// Closes the window `id`, as its close button does.
fn close(vaht: &HeadlessVaht, id: u64) {
    assert!(
        message(vaht, &["run", "--window", &id.to_string(), "close"])
            .status
            .success()
    );
}

/// Ends the process `pid` as `kill` does.
fn terminate(pid: u32) {
    let status = Command::new("kill")
        .arg(pid.to_string())
        .status()
        .expect("kill runs");
    assert!(status.success(), "the process {pid} was ended");
}

#[test]
fn a_command_being_typed_completes_from_what_vaht_knows() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let completed = |line: &str| -> Vec<String> {
        let Reply::Completions { names } = ask(&vaht, &["complete", line]) else {
            panic!("completions for {line}");
        };
        names
    };
    assert_eq!(completed("set-sty"), ["set-style"]);
    assert_eq!(completed("set-primary-output "), ["HEADLESS-1"]);
    assert!(
        completed("set-setting focus.").contains(&"focus.model".to_owned()),
        "the settings' own keys"
    );
    let readable = message(&vaht, &["complete", "maximize "]);
    assert_eq!(
        String::from_utf8_lossy(&readable.stdout),
        "horizontal\nvertical\n"
    );
}

#[test]
fn a_style_is_shown_with_its_options_applied_whether_or_not_it_is_in_use() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let show = |arguments: &[&str]| {
        let reply = ask(&vaht, &[&["style", "show"], arguments].concat());
        let Reply::Style {
            style,
            colors,
            elements,
        } = reply
        else {
            panic!("not a style: {reply:?}");
        };
        (style, colors, elements)
    };
    let (name, graphite, elements) = show(&[]);
    assert_eq!(name, "default");
    assert!(graphite.is_dark);
    assert_eq!(elements["menu.frame"]["corner_radius"], 8);
    let (_, soft, _) = show(&["default", "--option", "focused_shading=soft"]);
    assert_ne!(soft.accent, graphite.accent);
    let readable = message(&vaht, &["style", "show"]);
    let text = String::from_utf8(readable.stdout).expect("the output is UTF-8 text");
    assert!(
        text.contains("\nelements.menu.frame.corner_radius = 8\n"),
        "{text}"
    );
    for refused in [
        &["style", "show", "no-such-style"][..],
        &["style", "show", "--option", "menu_palette=no-such-palette"],
        &["style", "show", "--output", "no-such-output"],
    ] {
        assert!(!message(&vaht, refused).status.success(), "{refused:?}");
    }
}

#[test]
fn a_window_is_told_the_styles_colors_unless_the_settings_say_otherwise() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let mut events =
        Client::connect(&vaht.ipc_socket()).expect("a started test vaht takes IPC connections");
    events
        .subscribe(vec![EventKind::DialogAppearance])
        .expect("a started test vaht takes subscriptions");
    let mut told = || loop {
        if let Event::DialogAppearance { appearance } = events.next_event().expect("an event") {
            return appearance;
        }
    };
    let set = |key: &str, value: &str| {
        let arguments = ["config", "set", key, value];
        assert!(message(&vaht, &arguments).status.success(), "{key} {value}");
    };
    let DialogAppearance::Style { colors, typeface } = told() else {
        panic!("the style's");
    };
    assert!(colors.is_dark);
    // The default style's menu items'.
    assert_eq!(typeface, "DejaVu Sans");
    set("dialog_colors", "match_system");
    assert_eq!(told(), DialogAppearance::Dark);
    set("session.color_scheme", "light");
    assert_eq!(told(), DialogAppearance::Light);
    set("dialog_colors", "dark");
    assert_eq!(told(), DialogAppearance::Dark);
}

#[test]
fn a_window_may_be_colored_by_a_palette_whatever_the_style_shown() {
    // The files are the project's own: the installed ones would be read
    // otherwise.
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[
            (
                "styles/default.toml",
                include_str!("../../../../data/styles/default.toml"),
            ),
            (
                "options/palette/crimson.toml",
                include_str!("../../../../data/options/palette/crimson.toml"),
            ),
        ],
    );
    let mut events =
        Client::connect(&vaht.ipc_socket()).expect("a started test vaht takes IPC connections");
    events
        .subscribe(vec![EventKind::DialogAppearance])
        .expect("a started test vaht takes subscriptions");
    let mut told = || loop {
        if let Event::DialogAppearance { appearance } = events.next_event().expect("an event") {
            return appearance;
        }
    };
    let set = |value: &str| {
        let arguments = ["config", "set", "dialog_colors", value];
        assert!(message(&vaht, &arguments).status.success(), "{value}");
    };
    let graphite = told();
    set("palette:crimson");
    let (
        DialogAppearance::Style {
            colors: crimson, ..
        },
        DialogAppearance::Style { colors: usual, .. },
    ) = (told(), graphite.clone())
    else {
        panic!("a palette's colors");
    };
    assert!(crimson.is_dark);
    assert_ne!(crimson.accent, usual.accent);
    // A palette there is none of is the style shown, and is said so.
    set("palette:no-such-palette");
    assert_eq!(told(), graphite);
    // The written form is checked.
    for refused in ["palette:", "palette", "blue"] {
        let arguments = ["config", "set", "dialog_colors", refused];
        assert!(!message(&vaht, &arguments).status.success(), "{refused}");
    }
}
