//! Settings tests: `settings.toml` changing how vaht places, frames, focuses
//! and starts, checked by screenshots and by the files programs write.

use std::path::{Path, PathBuf};

use vaht_test_support::{
    BUILT_IN_METRICS, BUTTON_LEFT, Bounds, HeadlessVaht, KeyRepeat, Screenshot, TestClient,
    WINDOW_COLOR, WINDOW_SIZE, wait_for_file,
};

use crate::common::{EXECUTABLE, interface_variant};

/// Starts vaht with `settings` as its `settings.toml`, and a client.
fn start(settings: &str) -> (HeadlessVaht, TestClient) {
    let vaht =
        HeadlessVaht::start_with_config(Path::new(EXECUTABLE), &[("settings.toml", settings)]);
    let client = TestClient::connect(vaht.socket());
    (vaht, client)
}

/// Returns the content areas of the windows in `screenshot`, left to right.
///
/// They are found as runs of the window color along the row `y`.
fn windows_along(screenshot: &Screenshot, y: u32) -> Vec<(u32, u32)> {
    let mut runs = Vec::new();
    let mut start = None;
    for x in 0..screenshot.width() {
        match (screenshot.rgb(x, y) == WINDOW_COLOR, start) {
            (true, None) => start = Some(x),
            (false, Some(first)) => {
                runs.push((first, x - 1));
                start = None;
            }
            (true, Some(_)) | (false, None) => {}
        }
    }
    if let Some(first) = start {
        runs.push((first, screenshot.width() - 1));
    }
    runs
}

/// Returns the middle of the titlebar above `content`, at `x`.
const fn titlebar_at(content: Bounds, x: u32) -> (u32, u32) {
    (
        x,
        content.top - BUILT_IN_METRICS.border_width - BUILT_IN_METRICS.titlebar_height / 2,
    )
}

#[test]
fn row_placement_puts_windows_side_by_side_from_the_corner() {
    let (_vaht, mut client) = start("");
    client.open_windows(2);
    let screenshot = client.screenshot();
    let content = screenshot
        .bounds_of(WINDOW_COLOR)
        .expect("windows are shown");
    assert_eq!(
        (content.left, content.top),
        (
            BUILT_IN_METRICS.border_width,
            2 * BUILT_IN_METRICS.border_width + BUILT_IN_METRICS.titlebar_height
        ),
        "the first window's frame is in the corner"
    );
    let frame_width = WINDOW_SIZE.0 + 2 * BUILT_IN_METRICS.border_width;
    assert_eq!(
        windows_along(&screenshot, content.top),
        [
            (BUILT_IN_METRICS.border_width, WINDOW_SIZE.0),
            (
                frame_width + BUILT_IN_METRICS.border_width,
                frame_width + WINDOW_SIZE.0
            ),
        ],
        "the second window's frame starts where the first's ends"
    );
}

#[test]
fn the_titlebar_has_the_buttons_settings_name() {
    let (_vaht, mut client) = start(&format!(
        "[placement]\nstrategy = \"center\"\n{}",
        interface_variant("windows.frame.titlebar_buttons = { left = [\"maximize\"], right = [] }")
    ));
    client.open_windows(1);
    let content = client
        .screenshot()
        .bounds_of(WINDOW_COLOR)
        .expect("the test's window is on the output in its own color");
    let (x, y) = titlebar_at(content, content.left + BUILT_IN_METRICS.titlebar_height / 2);
    client.click(x, y, BUTTON_LEFT);
    let maximized = client.screenshot();
    assert_eq!(
        maximized.bounds_of(WINDOW_COLOR),
        Some(Bounds {
            left: 0,
            top: BUILT_IN_METRICS.titlebar_height + BUILT_IN_METRICS.border_width,
            right: maximized.width() - 1,
            bottom: maximized.height() - 1 - BUILT_IN_METRICS.taskbar_height,
        }),
        "the left square is the maximize button"
    );
}

#[test]
fn the_autostart_script_runs_once_vaht_starts() {
    let files =
        tempfile::tempdir().expect("the system's temporary directory takes new directories");
    let marker = files.path().join("started");
    let script = format!("#!/bin/sh\necho started > '{}'\n", marker.display());
    let vaht = HeadlessVaht::start_with_config(Path::new(EXECUTABLE), &[("autostart", &script)]);
    let _client = TestClient::connect(vaht.socket());
    wait_for_file(&marker, |text| text.trim() == "started");
    vaht.wait_for_logged("program exited", 1);
}

/// Fake programs on a `PATH`, each of which writes the arguments it got to a
/// file of its name in the directory.
struct FakePrograms {
    /// Holds the programs and what they write.
    directory: tempfile::TempDir,
}

impl FakePrograms {
    /// Makes programs named `names`.
    fn new(names: &[&str]) -> Self {
        use std::os::unix::fs::PermissionsExt as _;
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        let bin = directory.path().join("bin");
        std::fs::create_dir(&bin).expect("a test's temporary directory takes directories");
        // The shell vaht's own scripts start programs with, and nothing else
        // of the machine's.
        std::os::unix::fs::symlink("/bin/sh", bin.join("sh"))
            .expect("a test's temporary directory takes links");
        for name in names {
            let program = bin.join(name);
            let marker = directory.path().join(format!("{name}.ran"));
            std::fs::write(
                &program,
                format!("#!/bin/sh\necho \"$*\" > '{}'\n", marker.display()),
            )
            .expect("a test's temporary directory takes files");
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755))
                .expect("made executable");
        }
        Self { directory }
    }

    /// Returns the `PATH` that finds them and nothing else, so what is
    /// installed on the machine does not matter.
    fn path(&self) -> String {
        self.directory.path().join("bin").display().to_string()
    }

    /// Returns the file the program `name` writes when it runs.
    fn marker(&self, name: &str) -> PathBuf {
        self.directory.path().join(format!("{name}.ran"))
    }

    /// Starts vaht as the session, `settings` being `[programs]` lines and
    /// `files` more of the configuration, with these programs on its `PATH`.
    fn start_session(&self, programs: &str, files: &[(&str, &[u8])]) -> HeadlessVaht {
        // Headless is not a session vaht runs, unless the setting says so.
        let settings = format!(
            "[session]\nupdate_activation_environment = \"always\"\n[programs]\n{programs}\n"
        );
        let mut all: Vec<(&str, &[u8])> = vec![("settings.toml", settings.as_bytes())];
        all.extend_from_slice(files);
        HeadlessVaht::start_with_environment(Path::new(EXECUTABLE), &all, &[("PATH", &self.path())])
    }
}

#[test]
fn playerctld_is_asked_to_run_when_vaht_runs_the_session() {
    let programs = FakePrograms::new(&["playerctld"]);
    let _vaht = programs.start_session("", &[]);
    wait_for_file(&programs.marker("playerctld"), |text| {
        text.trim() == "daemon"
    });
}

#[test]
fn mako_is_started_with_the_session_when_it_is_installed() {
    let programs = FakePrograms::new(&["mako"]);
    let _vaht = programs.start_session("", &[]);
    wait_for_file(&programs.marker("mako"), |text| text.trim().is_empty());
}

#[test]
fn a_notification_daemon_the_settings_name_starts_in_place_of_mako() {
    let programs = FakePrograms::new(&["mako", "dunst"]);
    let vaht = programs.start_session("notifications = \"dunst -conf x\"", &[]);
    wait_for_file(&programs.marker("dunst"), |text| text.trim() == "-conf x");
    assert_eq!(vaht.logged_count("what=\"mako\""), 0);
}

#[test]
fn no_notification_daemon_starts_when_the_settings_say_none() {
    let programs = FakePrograms::new(&["mako"]);
    let proof = programs.directory.path().join("autostart.ran");
    let script = format!("#!/bin/sh\necho ran > '{}'\n", proof.display());
    let vaht = programs.start_session(
        "notifications = \"none\"",
        &[("autostart", script.as_bytes())],
    );
    // The daemon's line comes before the script's in the order they are
    // started in, so once the script has run, mako would have been started.
    wait_for_file(&proof, |text| text.trim() == "ran");
    assert_eq!(vaht.logged_count("what=\"mako\""), 0);
    assert!(!programs.marker("mako").exists());
}

#[test]
fn vaht_without_mako_still_starts_and_says_so() {
    let programs = FakePrograms::new(&[]);
    let vaht = programs.start_session("", &[]);
    vaht.wait_for_logged(
        "mako is not installed, so vaht starts no notification daemon",
        1,
    );
}

#[test]
fn a_program_vaht_starts_is_in_the_home_directory_wherever_vaht_was_started() {
    let files =
        tempfile::tempdir().expect("the system's temporary directory takes new directories");
    let home = files
        .path()
        .canonicalize()
        .expect("it is there")
        .join("home");
    std::fs::create_dir(&home).expect("a test's temporary directory takes directories");
    let marker = files.path().join("started");
    // vaht's own `$PWD`, as the script's shell corrects its own.
    let script = format!(
        "#!/bin/sh\n{{ pwd -P; tr '\\0' '\\n' </proc/$PPID/environ | grep '^PWD='; }} >'{}'\n",
        marker.display()
    );
    let home_text = home.to_str().expect("the test's paths are UTF-8");
    // The tests run in their crate's directory, not in this home.
    let _vaht = HeadlessVaht::start_with_environment(
        Path::new(EXECUTABLE),
        &[("autostart", script.as_bytes())],
        &[("HOME", home_text)],
    );
    wait_for_file(&marker, |text| {
        text == format!("{home_text}\nPWD={home_text}\n")
    });
}

#[test]
fn an_autostart_script_that_is_not_executable_is_left_alone_with_a_warning() {
    let files =
        tempfile::tempdir().expect("the system's temporary directory takes new directories");
    let marker = files.path().join("started");
    // Without a `#!` line the harness leaves the file as plain data.
    let script = format!("touch '{}'\n", marker.display());
    let vaht = HeadlessVaht::start_with_config(Path::new(EXECUTABLE), &[("autostart", &script)]);
    let _client = TestClient::connect(vaht.socket());
    vaht.wait_for_logged("the autostart script is not executable", 1);
    assert!(!marker.exists(), "it did not run");
}

#[test]
fn with_sloppy_focus_the_window_under_the_pointer_takes_focus() {
    let (_vaht, mut client) = start("[focus]\nmodel = \"sloppy\"\n");
    client.open_windows(2);
    let screenshot = client.screenshot();
    let content = screenshot
        .bounds_of(WINDOW_COLOR)
        .expect("the test's window is on the output in its own color");
    let [first, second] = windows_along(&screenshot, content.top)[..] else {
        panic!("two windows side by side");
    };
    let first_title = titlebar_at(content, first.0 + 10);
    let second_title = titlebar_at(content, second.0 + 10);
    let title_color = |screenshot: &Screenshot, (x, y): (u32, u32)| screenshot.rgb(x, y);
    // The newer window has focus: its titlebar is drawn as focused.
    let focused = title_color(&screenshot, second_title);
    assert_ne!(title_color(&screenshot, first_title), focused);

    client.move_pointer_to(first.0 + 20, content.top + 20);
    let after = client.screenshot();
    assert_eq!(
        title_color(&after, first_title),
        focused,
        "the first has focus now"
    );
    assert_ne!(title_color(&after, second_title), focused);
}

#[test]
fn a_window_moved_near_the_output_edge_snaps_to_it() {
    let (_vaht, mut client) = start("[placement]\nstrategy = \"center\"\n");
    client.open_windows(1);
    let content = client
        .screenshot()
        .bounds_of(WINDOW_COLOR)
        .expect("the test's window is on the output in its own color");
    let grip = titlebar_at(content, content.left + 30);
    // Drag the frame's left edge to 6 pixels from the output's: within the
    // default 10 pixels, so it lands on the edge.
    let frame_left = content.left - BUILT_IN_METRICS.border_width;
    client.drag(grip, (grip.0 - frame_left + 6, grip.1), BUTTON_LEFT);
    let moved = client
        .screenshot()
        .bounds_of(WINDOW_COLOR)
        .expect("the test's window is on the output in its own color");
    assert_eq!(
        moved.left, BUILT_IN_METRICS.border_width,
        "the frame's left edge is the output's"
    );
}

#[test]
fn with_strict_sloppy_focus_a_window_moved_under_the_pointer_does_not_take_focus() {
    let focused_after_moving_within = |model: &str| -> u64 {
        let (vaht, mut client) = start(&format!("[focus]\nmodel = \"{model}\"\n"));
        client.open_windows(2);
        let screenshot = client.screenshot();
        let content = screenshot
            .bounds_of(WINDOW_COLOR)
            .expect("the test's window is on the output in its own color");
        let [first, _] = windows_along(&screenshot, content.top)[..] else {
            panic!("two windows side by side");
        };
        client.move_pointer_to(first.0 + 20, content.top + 20);
        let windows = |vaht: &HeadlessVaht| -> Vec<vaht_ipc::WindowDescription> {
            let output = std::process::Command::new(EXECUTABLE)
                .args(["--json", "windows"])
                .env(vaht_ipc::SOCKET_VARIABLE, vaht.ipc_socket())
                .output()
                .expect("vaht runs");
            let reply: vaht_ipc::Reply = serde_json::from_slice(&output.stdout).expect("a reply");
            let vaht_ipc::Reply::Windows { windows } = reply else {
                panic!("not windows: {reply:?}");
            };
            windows
        };
        let listed = windows(&vaht);
        let entered = listed
            .iter()
            .find(|window| window.is_focused)
            .expect("the test's setup lists it")
            .id;
        let other = listed
            .iter()
            .find(|window| window.id != entered)
            .expect("the test's setup lists it")
            .id;
        // The other window comes over the pointer, without it moving.
        for command in ["tile 0 0 500 1000", "raise"] {
            let output = std::process::Command::new(EXECUTABLE)
                .args(["run", "--window", &other.to_string(), command])
                .env(vaht_ipc::SOCKET_VARIABLE, vaht.ipc_socket())
                .output()
                .expect("vaht runs");
            assert!(output.status.success(), "{output:?}");
        }
        client.move_pointer_to(first.0 + 22, content.top + 22);
        let focused = windows(&vaht)
            .iter()
            .find(|window| window.is_focused)
            .expect("the test's setup lists it")
            .id;
        assert_ne!(focused, 0);
        if focused == entered { 1 } else { 2 }
    };
    assert_eq!(
        focused_after_moving_within("sloppy"),
        2,
        "sloppy: the one under it"
    );
    assert_eq!(
        focused_after_moving_within("strict-sloppy"),
        1,
        "strict: the one the pointer entered"
    );
}

#[test]
fn a_held_key_waits_a_typical_moment_before_it_repeats() {
    // Clients repeat a held key by their own clocks until they see it
    // released, so a short delay turns a moment's hold-up into repeated keys.
    let (_vaht, mut client) = start("");
    client.open_windows(1);
    assert_eq!(
        client.key_repeat_info(),
        Some(KeyRepeat {
            rate: 25,
            delay: 600
        })
    );
}

#[test]
fn the_keyboard_section_sets_how_a_held_key_repeats() {
    let (_vaht, mut client) =
        start("[keyboard]\nrepeat_delay_milliseconds = 450\nrepeat_rate = 30\n");
    client.open_windows(1);
    assert_eq!(
        client.key_repeat_info(),
        Some(KeyRepeat {
            rate: 30,
            delay: 450
        })
    );
}
