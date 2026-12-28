//! Bindings tests: keys and buttons running commands, and the configuration
//! that binds them, edited while vaht runs.
//!
//! Each test gives a headless vaht its own `bindings.toml`, types on a
//! virtual keyboard or clicks a virtual pointer, and checks what the bound
//! command did: usually a program it started wrote a file.

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use vaht_compositor::{KEY_MODE_POPUP_HIDDEN, KEY_MODE_POPUP_SHOWN};
use vaht_ipc::{BindingEdit, BindingTable, Client, ConfigState, Reply, Request};
use vaht_test_support::{
    BUTTON_LEFT, Bounds, HeadlessVaht, KeyboardFocus, Screenshot, TestClient, WINDOW_COLOR, keys,
    wait_for_file,
};

use crate::common::EXECUTABLE;

/// Super+T, as typed.
const SUPER_T: [u32; 2] = [keys::LEFT_SUPER, keys::LETTER_T];

/// A directory for the files the bound programs write.
struct WrittenFiles(tempfile::TempDir);

impl WrittenFiles {
    /// Creates the directory.
    fn new() -> Self {
        Self(tempfile::tempdir().expect("the system's temporary directory takes new directories"))
    }

    /// Returns the path of the output file `name`.
    fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    /// Waits until the output file `name` exists with something in it, and
    /// returns its contents.
    fn wait_for(&self, name: &str) -> String {
        wait_for_file(&self.path(name), |contents| !contents.is_empty())
    }
}

/// Returns a bindings file binding Super+T to write `text` into `path`.
fn super_t_writes(path: &Path, text: &str) -> String {
    format!(
        "[keys]\n\"Super+T\" = \"exec echo {text} > '{}'\"\n",
        path.display()
    )
}

#[test]
fn a_key_binding_starts_a_program_that_vaht_reaps() {
    let files = WrittenFiles::new();
    // `ls` lists its own descriptors: 0, 1 and 2, plus the one it reads the
    // directory with. Anything more would be inherited from vaht.
    let bindings = format!(
        "[keys]\n\"Super+T\" = \"exec ls /proc/self/fd > '{}'; \
         grep -E 'SigBlk|SigIgn' /proc/self/status > '{}'\"\n",
        files.path("descriptors").display(),
        files.path("mask").display()
    );
    // Started the way a shell without job control, or a build, starts
    // programs: its job-control signals ignored, which vaht must not pass on.
    let ignoring = files.path("vaht-ignoring-job-control");
    std::fs::write(
        &ignoring,
        format!("#!/bin/sh\ntrap '' TSTP TTIN TTOU\nexec '{EXECUTABLE}' \"$@\"\n"),
    )
    .expect("the wrapper is written");
    std::fs::set_permissions(&ignoring, std::fs::Permissions::from_mode(0o755))
        .expect("the wrapper can be run");
    let vaht = HeadlessVaht::start_with_config(&ignoring, &[("bindings.toml", &bindings)]);
    let mut client = TestClient::connect(vaht.socket());
    client.type_chord(&SUPER_T);
    let mask = files.wait_for("mask");
    assert_eq!(
        files.wait_for("descriptors"),
        "0\n1\n2\n3\n",
        "programs must inherit no descriptors from vaht"
    );
    assert_eq!(
        mask.trim(),
        "SigBlk:\t0000000000000000\nSigIgn:\t0000000000000000",
        "programs must not inherit the signals vaht blocks or ignores"
    );
    vaht.wait_for_logged("program exited", 1);
    drop(client);
    // The client's memory pool goes with the frame after it leaves.
    vaht.wait_for_disconnections(1);
    let report = vaht.stop();
    assert_eq!(report.live_count("program"), 0, "the program was reaped");
    report.assert_nothing_left_behind();
}

#[test]
fn a_program_a_key_starts_may_bring_a_window_forward_with_its_activation_token() {
    let files = WrittenFiles::new();
    let bindings = format!(
        "[keys]\n\"Super+T\" = \"exec echo $XDG_ACTIVATION_TOKEN > '{}'\"\n",
        files.path("token").display()
    );
    let vaht =
        HeadlessVaht::start_with_config(Path::new(EXECUTABLE), &[("bindings.toml", &bindings)]);
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(2);
    assert_eq!(
        client.keyboard_focus(),
        KeyboardFocus::Window(1),
        "the second window has the focus"
    );
    // Without the token, an ask from a program the user did not just start
    // is refused.
    client.activate_window(0, "not-a-token");
    assert_eq!(client.keyboard_focus(), KeyboardFocus::Window(1));
    client.type_chord(&SUPER_T);
    let token = files.wait_for("token");
    assert!(!token.trim().is_empty(), "the program was given a token");
    // The program the key started asks for the first window with it.
    client.activate_window(0, token.trim());
    assert_eq!(client.keyboard_focus(), KeyboardFocus::Window(0));
}

#[test]
fn focus_or_exec_brings_the_applications_window_forward_or_else_runs_the_command() {
    let files = WrittenFiles::new();
    let bindings = format!(
        "[keys]\n\"Super+T\" = \"focus-or-exec VAHT.test echo ran >> '{}'\"\n",
        files.path("ran").display()
    );
    let vaht =
        HeadlessVaht::start_with_config(Path::new(EXECUTABLE), &[("bindings.toml", &bindings)]);
    let mut client = TestClient::connect(vaht.socket());
    // With no window of the application, the command runs.
    client.type_chord(&SUPER_T);
    assert_eq!(files.wait_for("ran"), "ran\n");
    // With a window of the application (its application id is
    // `vaht.test`, the case aside), the key runs nothing.
    client.open_windows(1);
    client.type_chord(&SUPER_T);
    assert_eq!(client.keyboard_focus(), KeyboardFocus::Window(0));
    // Nothing happens that could be waited for: a program that should not
    // have started needs the time to show.
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        std::fs::read_to_string(files.path("ran")).expect("the file was written before it is read"),
        "ran\n",
        "the command ran only the once"
    );
}

#[test]
fn changing_the_bindings_file_takes_effect_and_a_broken_one_leaves_the_last_good() {
    let files = WrittenFiles::new();
    let first = super_t_writes(&files.path("result"), "first");
    let vaht = HeadlessVaht::start_with_config(Path::new(EXECUTABLE), &[("bindings.toml", &first)]);
    let mut client = TestClient::connect(vaht.socket());
    let bindings_file = vaht.config_directory().join("bindings.toml");

    // Saved the way editors save: written beside, then renamed over.
    let second = super_t_writes(&files.path("result"), "second");
    let temporary = vaht.config_directory().join(".bindings.toml.swp");
    std::fs::write(&temporary, second).expect("the file is written");
    std::fs::rename(&temporary, &bindings_file).expect("the file is renamed");
    vaht.wait_for_logged("configuration reloaded", 1);
    client.type_chord(&SUPER_T);
    assert_eq!(files.wait_for("result").trim(), "second");

    std::fs::remove_file(files.path("result")).expect("the output is removed");
    std::fs::write(&bindings_file, "[keys]\n\"Super+T\" = \"explode\"\n")
        .expect("a test's temporary directory takes files");
    vaht.wait_for_logged("the configuration has a problem", 1);
    client.type_chord(&SUPER_T);
    assert_eq!(
        files.wait_for("result").trim(),
        "second",
        "the last valid bindings stay in effect"
    );
}

#[test]
fn a_repeating_binding_repeats_while_its_key_is_held_and_stops_on_release() {
    let bindings = "[keys]\n\"Super+T\" = { repeat = \"exec true\", rate = 50 }\n";
    let vaht =
        HeadlessVaht::start_with_config(Path::new(EXECUTABLE), &[("bindings.toml", bindings)]);
    let mut client = TestClient::connect(vaht.socket());
    client.press_key(keys::LEFT_SUPER);
    client.press_key(keys::LETTER_T);
    vaht.wait_for_logged("program started", 3);
    client.release_key(keys::LETTER_T);
    client.release_key(keys::LEFT_SUPER);
    // Long enough for the log to catch up, and for a repeat that failed to
    // stop to show.
    let settle = Duration::from_millis(300);
    std::thread::sleep(settle);
    let started_at_release = vaht.logged_count("program started");
    std::thread::sleep(settle);
    assert_eq!(
        vaht.logged_count("program started"),
        started_at_release,
        "no more repeats after the release"
    );
}

#[test]
fn double_clicking_the_titlebar_runs_its_binding() {
    let files = WrittenFiles::new();
    let bindings = format!(
        "[mouse.titlebar]\n\"Double+Left\" = \"exec touch '{}'\"\n\
         \"Drag+Left\" = \"start-moving\"\n",
        files.path("double").display()
    );
    let vaht =
        HeadlessVaht::start_with_config(Path::new(EXECUTABLE), &[("bindings.toml", &bindings)]);
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    let content = client
        .screenshot()
        .bounds_of(WINDOW_COLOR)
        .expect("the window is on screen");
    // On the title: a little into the titlebar, which is directly above the
    // content.
    let title = (content.left + 20, content.top - 10);
    client.click(title.0, title.1, BUTTON_LEFT);
    client.click(title.0, title.1, BUTTON_LEFT);
    vaht.wait_for_logged("program exited", 1);
    assert!(files.path("double").exists());
}

#[test]
fn a_binding_made_over_the_socket_runs_at_once_and_is_written_when_saved() {
    let file = "# Mine.\n[keys]\n\"Super+A\" = \"reload\"\n";
    let vaht = HeadlessVaht::start_with_config(Path::new(EXECUTABLE), &[("bindings.toml", file)]);
    let path = vaht.config_directory().join("bindings.toml");
    let mut client =
        Client::connect(&vaht.ipc_socket()).expect("a started test vaht takes IPC connections");
    let mut ask = |request: Request| {
        client
            .request(&request)
            .expect("a started test vaht answers requests")
    };
    let set = |trigger: &str, command: &str| Request::BindingsEdit {
        edits: vec![BindingEdit::Set {
            table: BindingTable::Keys,
            trigger: trigger.to_owned(),
            command: command.into(),
        }],
    };
    assert_eq!(ask(set("Super+T", "exit")), Reply::Done {});
    let Reply::Error { message, .. } = ask(set("Mod4+t", "reload")) else {
        panic!("one chord cannot be bound twice");
    };
    assert!(message.contains("bound twice"), "{message}");
    assert_eq!(
        std::fs::read_to_string(&path).expect("the file was written before it is read"),
        file
    );
    let Reply::Bindings {
        tables,
        has_file,
        state,
        ..
    } = ask(Request::BindingsRead {})
    else {
        panic!("not the bindings");
    };
    assert!(has_file);
    assert_eq!(state, ConfigState::Changed);
    assert_eq!(tables[0].bindings.len(), 2, "{tables:?}");
    assert_eq!(ask(Request::ConfigSave { file: None }), Reply::Done {});
    assert_eq!(
        std::fs::read_to_string(&path).expect("the file was written before it is read"),
        format!("{file}\"Super+T\" = \"exit\"\n")
    );
    let mut keyboard = TestClient::connect(vaht.socket());
    keyboard.press_key(keys::LEFT_SUPER);
    keyboard.press_key(keys::LETTER_T);
    assert_eq!(vaht.wait_for_exit().live_count("window"), 0);
}

#[test]
fn a_bound_chord_is_recorded_instead_of_run() {
    let bindings = "[keys]\n\"Super+T\" = \"exit\"\n";
    let vaht =
        HeadlessVaht::start_with_config(Path::new(EXECUTABLE), &[("bindings.toml", bindings)]);
    let socket = vaht.ipc_socket();
    let (reply, replies) = std::sync::mpsc::channel();
    let recording = std::thread::spawn(move || {
        let recorded = Client::connect(&socket)
            .expect("a started test vaht takes IPC connections")
            .request(&Request::RecordChord {})
            .expect("a started test vaht answers requests");
        reply.send(recorded).expect("the test still waits");
    });
    vaht.wait_for_logged("recording the next key chord", 1);
    let mut keyboard = TestClient::connect(vaht.socket());
    keyboard.type_chord(&[keys::LEFT_SUPER, keys::LETTER_T]);
    assert_eq!(
        replies.recv_timeout(Duration::from_secs(10)),
        Ok(Reply::Chord {
            name: Some("Super+t".to_owned())
        })
    );
    recording
        .join()
        .expect("the recording thread does not panic");
    // Not recording any more, so the same chord runs its binding.
    keyboard.press_key(keys::LEFT_SUPER);
    keyboard.press_key(keys::LETTER_T);
    assert_eq!(vaht.wait_for_exit().live_count("window"), 0);
}

#[test]
fn the_exit_action_stops_vaht_cleanly() {
    let bindings = "[keys]\n\"Super+T\" = \"exit\"\n";
    let vaht =
        HeadlessVaht::start_with_config(Path::new(EXECUTABLE), &[("bindings.toml", bindings)]);
    let mut client = TestClient::connect(vaht.socket());
    client.press_key(keys::LEFT_SUPER);
    client.press_key(keys::LETTER_T);
    let report = vaht.wait_for_exit();
    assert_eq!(report.live_count("window"), 0);
}

/// Starts vaht with Super+T bound to `command` (a TOML value), and a client
/// with one window; returns them.
fn bound(command: &str) -> (HeadlessVaht, TestClient) {
    let bindings = format!("[keys]\n\"Super+T\" = {command}\n");
    let vaht =
        HeadlessVaht::start_with_config(Path::new(EXECUTABLE), &[("bindings.toml", &bindings)]);
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    (vaht, client)
}

#[test]
fn a_toggle_runs_its_commands_in_turn() {
    let files = WrittenFiles::new();
    let log = files.path("log");
    let (vaht, mut client) = bound(&format!(
        "{{ toggle = [\"exec echo first >> '{0}'\", \"exec echo second >> '{0}'\"] }}",
        log.display()
    ));
    for presses in 1..=3 {
        client.type_chord(&SUPER_T);
        // Only a wait: what the file holds is checked once, after.
        let _ = wait_for_file(&log, |text| text.lines().count() == presses);
    }
    assert_eq!(files.wait_for("log"), "first\nsecond\nfirst\n");
    drop(vaht);
}

#[test]
fn if_runs_what_the_windows_match_says() {
    let files = WrittenFiles::new();
    let (_vaht, mut client) = bound(&format!(
        "{{ if = {{ not = {{ app_id = \"vaht.test\" }} }}, then = \"exec echo no > '{0}'\", \
         else = \"exec echo test window > '{0}'\" }}",
        files.path("which").display()
    ));
    client.type_chord(&SUPER_T);
    assert_eq!(files.wait_for("which"), "test window\n");
}

#[test]
fn for_each_runs_on_every_window_matching() {
    let files = WrittenFiles::new();
    let (vaht, mut client) = bound(&format!(
        "[{{ for_each = {{ app_id = \"vaht.test\" }}, do = \"minimize\" }}, \
         \"exec echo done > '{}'\"]",
        files.path("done").display()
    ));
    client.open_windows(1);
    client.type_chord(&SUPER_T);
    // The program starts after every window was minimized.
    let _ = files.wait_for("done");
    let output = std::process::Command::new(EXECUTABLE)
        .args(["--json", "windows"])
        .env(vaht_ipc::SOCKET_VARIABLE, vaht.ipc_socket())
        .output()
        .expect("vaht runs");
    let windows = String::from_utf8(output.stdout).expect("the output is UTF-8 text");
    assert_eq!(
        windows.matches("\"is_minimized\":true").count(),
        2,
        "{windows}"
    );
}

#[test]
fn a_delay_run_again_before_its_time_runs_once() {
    let files = WrittenFiles::new();
    let log = files.path("log");
    // Super+F1 writes a marker later than the delay could run a second
    // time, so once the marker is there, every run has happened.
    let bindings = format!(
        "[keys]\n\"Super+T\" = {{ delay_milliseconds = 200, do = \"exec echo ran >> '{0}'\" }}\n\
         \"Super+F1\" = {{ delay_milliseconds = 600, do = \"exec echo marker >> '{0}'\" }}\n",
        log.display()
    );
    let vaht =
        HeadlessVaht::start_with_config(Path::new(EXECUTABLE), &[("bindings.toml", &bindings)]);
    let mut client = TestClient::connect(vaht.socket());
    client.type_chord(&SUPER_T);
    client.type_chord(&SUPER_T);
    client.type_chord(&[keys::LEFT_SUPER, keys::F1]);
    let written = wait_for_file(&log, |text| text.contains("marker"));
    assert_eq!(written, "ran\nmarker\n");
}

#[test]
fn a_key_chain_runs_on_its_last_chord_and_a_key_mode_until_escape() {
    let files = WrittenFiles::new();
    let log = files.path("log");
    let bindings = format!(
        "[keys]\n\"Super+F1 Super+T\" = \"exec echo chain >> '{0}'\"\n\
         \"Super+F2\" = \"key-mode typing\"\n\
         [key_modes.typing]\n\"t\" = \"exec echo mode >> '{0}'\"\n",
        log.display()
    );
    let vaht =
        HeadlessVaht::start_with_config(Path::new(EXECUTABLE), &[("bindings.toml", &bindings)]);
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    client.type_chord(&[keys::LEFT_SUPER, keys::F1]);
    client.type_chord(&SUPER_T);
    // Only waits: what the file holds is checked once, at the end.
    let _ = wait_for_file(&log, |text| text == "chain\n");

    client.type_chord(&[keys::LEFT_SUPER, keys::F2]);
    client.type_chord(&[keys::LETTER_T]);
    let _ = wait_for_file(&log, |text| text == "chain\nmode\n");
    client.type_chord(&[keys::ESCAPE]);
    client.type_chord(&[keys::LETTER_T]);
    let received = client.received_keys();
    assert_eq!(
        received
            .iter()
            .filter(|&&key| key != keys::LEFT_SUPER)
            .collect::<Vec<_>>(),
        [&keys::LETTER_T],
        "only T after the mode ended reaches the window"
    );
    assert_eq!(files.wait_for("log"), "chain\nmode\n");
}

/// Returns the part of `shot` the key mode popup is drawn in: low, in the
/// middle.
fn popup_area(shot: &Screenshot) -> Bounds {
    let (width, height) = (shot.width(), shot.height());
    Bounds {
        left: width / 2 - 120,
        top: height - 260,
        right: width / 2 + 120,
        bottom: height - 110,
    }
}

#[test]
fn a_key_mode_shows_its_popup_until_it_ends() {
    let bindings = "[keys]\n\"Super+F2\" = \"key-mode typing\"\n\
         [key_modes.typing]\n\"t\" = \"exec true\"\n";
    let vaht =
        HeadlessVaht::start_with_config(Path::new(EXECUTABLE), &[("bindings.toml", bindings)]);
    let mut client = TestClient::connect(vaht.socket());
    let before = client.screenshot();
    client.type_chord(&[keys::LEFT_SUPER, keys::F2]);
    vaht.wait_for_logged(KEY_MODE_POPUP_SHOWN, 1);
    let shown = client.screenshot();
    assert!(
        shown.differs_within(&before, popup_area(&shown)),
        "the mode's popup is on screen"
    );
    client.type_chord(&[keys::ESCAPE]);
    vaht.wait_for_logged(KEY_MODE_POPUP_HIDDEN, 1);
    let after = client.screenshot();
    assert!(
        !after.differs_within(&before, popup_area(&after)),
        "the popup goes when the mode ends"
    );
}

#[test]
fn a_mode_that_passes_keys_on_shows_its_popup_a_moment() {
    let bindings = "[keys]\n\"Super+F2\" = \"key-mode off\"\n\
         [key_modes.off]\n";
    let vaht =
        HeadlessVaht::start_with_config(Path::new(EXECUTABLE), &[("bindings.toml", bindings)]);
    let mut client = TestClient::connect(vaht.socket());
    let before = client.screenshot();
    client.type_chord(&[keys::LEFT_SUPER, keys::F2]);
    vaht.wait_for_logged(KEY_MODE_POPUP_SHOWN, 1);
    let shown = client.screenshot();
    assert!(
        shown.differs_within(&before, popup_area(&shown)),
        "shown on entry"
    );
    // It hides itself, with the mode still on.
    vaht.wait_for_logged(KEY_MODE_POPUP_HIDDEN, 1);
    let later = client.screenshot();
    assert!(
        !later.differs_within(&before, popup_area(&later)),
        "it is gone a few seconds later"
    );
}

#[test]
fn a_popup_set_with_the_command_line_is_listed_and_written_when_saved() {
    let file = "[keys]\n\"Super+P\" = \"key-mode power\"\n\n[key_modes.power]\nL = \"exec true\"\n";
    let vaht = HeadlessVaht::start_with_config(Path::new(EXECUTABLE), &[("bindings.toml", file)]);
    let logs = tempfile::tempdir().expect("the system's temporary directory takes new directories");
    let run = |arguments: &[&str]| {
        let output = std::process::Command::new(EXECUTABLE)
            .args(arguments)
            .env(vaht_ipc::SOCKET_VARIABLE, vaht.ipc_socket())
            .env("VAHT_LOG_DIRECTORY", logs.path())
            .env("VAHT_JOURNALD", "off")
            .output()
            .expect("the program built for the tests runs");
        assert!(output.status.success(), "{output:?}");
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    run(&[
        "bindings",
        "popup",
        "power",
        "--title",
        "Power",
        "--show",
        "on-entry",
        "--label",
        "L=Lock the screen",
    ]);
    let listed = run(&["bindings", "list"]);
    assert!(
        listed.contains("key-mode-popup\tpower\t")
            && listed.contains("Lock the screen")
            && listed.contains("on-entry"),
        "{listed}"
    );
    run(&["config", "save"]);
    let written = std::fs::read_to_string(vaht.config_directory().join("bindings.toml"))
        .expect("the file was written before it is read");
    assert!(written.contains("[key_mode_popups.power]"), "{written}");
    assert!(written.contains("title = \"Power\""), "{written}");
    // No flags removes it.
    run(&["bindings", "popup", "power"]);
    assert!(!run(&["bindings", "list"]).contains("key-mode-popup"));
}

#[test]
fn every_key_mode_template_is_added_in_one_request_and_makes_a_valid_file() {
    use vaht_settings_model::bindings::{TEMPLATES, TemplateDraft};

    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[("bindings.toml", "[keys]\n\"Super+T\" = \"exec true\"\n")],
    );
    let mut client =
        Client::connect(&vaht.ipc_socket()).expect("a started test vaht takes IPC connections");
    for template in &TEMPLATES {
        let edits = TemplateDraft::of(template, &[])
            .edits(&[], &["Super+T"])
            .expect("a template makes edits");
        let reply = client
            .request(&Request::BindingsEdit { edits })
            .expect("a started test vaht answers requests");
        assert_eq!(reply, Reply::Done {}, "{}", template.name);
    }
    assert_eq!(
        client
            .request(&Request::ConfigSave { file: None })
            .expect("a started test vaht answers requests"),
        Reply::Done {}
    );
    let logs = tempfile::tempdir().expect("the system's temporary directory takes new directories");
    let checked = std::process::Command::new(EXECUTABLE)
        .args(["config", "check", "--config-directory"])
        .arg(vaht.config_directory())
        .env("VAHT_LOG_DIRECTORY", logs.path())
        .env("VAHT_JOURNALD", "off")
        .output()
        .expect("the program built for the tests runs");
    assert!(
        checked.status.success(),
        "{}",
        String::from_utf8_lossy(&checked.stderr)
    );
    let written = std::fs::read_to_string(vaht.config_directory().join("bindings.toml"))
        .expect("the file was written before it is read");
    for template in &TEMPLATES {
        assert!(
            written.contains(&format!("[key_modes.{}]", template.mode)) || template.keys.is_empty(),
            "{}: {written}",
            template.name
        );
    }
}
