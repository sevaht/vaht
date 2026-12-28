//! `vaht nested`: a vaht apart from the user's, which leaves nothing behind.
//!
//! The tests show it nowhere (`--headless`): a window needs a host with a GPU.

use std::io::{BufRead as _, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};

use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
use tempfile::TempDir;
use vaht_leftovers::{Leeway, end_leftovers};

use crate::common::EXECUTABLE;

/// A user's session to run nested ones from.
struct Host {
    /// The user's runtime directory.
    runtime: TempDir,
}

impl Host {
    /// Makes one.
    fn new() -> Self {
        let runtime = tempfile::Builder::new()
            .prefix("vaht-")
            .tempdir()
            .expect("a temporary directory");
        Self { runtime }
    }

    /// Returns `vaht nested <arguments>`, to run in it.
    fn nested(&self, arguments: &[&str]) -> Command {
        let mut command = Command::new(EXECUTABLE);
        command
            .arg("nested")
            .args(arguments)
            .env("XDG_RUNTIME_DIR", self.runtime.path())
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("DISPLAY")
            .env_remove("VAHT_CONFIG_DIRECTORY")
            .stdin(Stdio::null());
        command
    }

    /// Runs `script` in a nested vaht started with `arguments`.
    fn run(&self, arguments: &[&str], script: &str) -> Output {
        self.nested(&["--headless"])
            .args(arguments)
            .args(["--", "sh", "-euc", script])
            .output()
            .expect("vaht runs")
    }

    /// Starts one whose script prints a line once it runs, and waits for that.
    ///
    /// The script then lasts, and has left a program in the background.
    fn start_lasting(&self) -> Child {
        let mut launcher = self
            .nested(&["--headless", "--", "sh", "-c"])
            .arg("sleep 1000 & echo runs; exec sleep 1000")
            .stdout(Stdio::piped())
            .spawn()
            .expect("vaht runs");
        let output = launcher.stdout.take().expect("the output was piped");
        let mut line = String::new();
        BufReader::new(output)
            .read_line(&mut line)
            .expect("the script prints a line");
        assert_eq!(line, "runs\n");
        launcher
    }

    /// Returns the private directories of nested vahts there are.
    fn places(&self) -> Vec<PathBuf> {
        std::fs::read_dir(self.runtime.path())
            .expect("the test's directory is readable")
            .map(|entry| entry.expect("the test's directory is readable").path())
            .filter(|path| path.is_dir())
            .collect()
    }

    /// Fails the test if anything of a nested vaht is left.
    fn assert_nothing_left(&self) {
        assert_eq!(self.places(), Vec::<PathBuf>::new());
        let left = end_leftovers(self.runtime.path(), Leeway::None).expect("/proc is readable");
        assert_eq!(left, Vec::<String>::new());
    }
}

/// Sends `signal` to `launcher`.
fn signal(launcher: &Child, signal: Signal) {
    let id = i32::try_from(launcher.id()).expect("process ids fit in an i32");
    kill(Pid::from_raw(id), signal).expect("the launcher runs");
}

/// Returns what `output` has on standard output.
fn printed(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn a_script_acts_on_the_nested_vaht_and_its_end_is_passed_on() {
    let host = Host::new();
    let output = host.run(
        &["--outputs", "first=800x600,second=640x480"],
        "vaht pointer move 50% 50% --output second
         vaht --json pointer
         vaht --json outputs
         exit 7",
    );
    assert_eq!(output.status.code(), Some(7), "{output:?}");
    let printed = printed(&output);
    assert!(
        printed.contains(r#""x":1120,"y":240,"output":"second""#),
        "{printed}"
    );
    assert!(printed.contains(r#""connector":"first""#), "{printed}");
    host.assert_nothing_left();
}

#[test]
fn nothing_in_it_is_the_users_own() {
    let host = Host::new();
    let output = host.run(
        &[],
        r#"test "$(ls -A "$HOME")" = "" || ls -A "$HOME" >&2
           test -S "$WAYLAND_DISPLAY"
           test -S "$VAHT_SOCKET"
           test -z "${DISPLAY:-}"
           test -z "${XDG_CONFIG_HOME:-}"
           dbus-update-activation-environment A=b
           echo "$HOME" "$XDG_RUNTIME_DIR" "$DBUS_SESSION_BUS_ADDRESS" "$PULSE_SERVER""#,
    );
    assert!(output.status.success(), "{output:?}");
    let printed = printed(&output);
    let runtime = host.runtime.path().display().to_string();
    for place in printed.split_whitespace() {
        assert!(
            place.contains(&format!("{runtime}/vaht-nested-")),
            "{place}"
        );
    }
    host.assert_nothing_left();
}

#[test]
fn it_reads_and_saves_the_configuration_it_is_given() {
    let host = Host::new();
    let directory = tempfile::tempdir().expect("a temporary directory");
    std::fs::write(
        directory.path().join("settings.toml"),
        "[windows]\ndouble_click_milliseconds = 333\n",
    )
    .expect("a writable directory");
    let name = directory.path().to_string_lossy();
    let output = host.run(
        &[&name],
        "vaht config get windows.double_click_milliseconds
         vaht config set windows.double_click_milliseconds 444
         vaht config save",
    );
    assert!(output.status.success(), "{output:?}");
    assert!(printed(&output).contains("333"), "{output:?}");
    let saved = std::fs::read_to_string(directory.path().join("settings.toml"))
        .expect("the settings are there");
    assert!(saved.contains("444"), "{saved}");
}

#[test]
fn asked_to_stop_it_leaves_nothing() {
    let host = Host::new();
    let mut launcher = host.start_lasting();
    assert_eq!(host.places().len(), 1);
    signal(&launcher, Signal::SIGINT);
    let status = launcher.wait().expect("the launcher is a child");
    assert_eq!(status.code(), Some(130), "{status}");
    host.assert_nothing_left();
}

#[test]
fn killed_its_programs_end_and_the_next_one_removes_what_it_left() {
    let host = Host::new();
    let mut launcher = host.start_lasting();
    let place = host.places().remove(0);
    signal(&launcher, Signal::SIGKILL);
    launcher.wait().expect("the launcher is a child");
    // The next one ends the script's background program, which has no parent to
    // end with.
    let output = host.run(&[], "true");
    assert!(output.status.success(), "{output:?}");
    assert!(!place.exists());
    host.assert_nothing_left();
}

#[test]
fn killed_the_vaht_and_the_bus_end_at_once() {
    let host = Host::new();
    let mut launcher = host.start_lasting();
    signal(&launcher, Signal::SIGKILL);
    launcher.wait().expect("the launcher is a child");
    // What the script left in the background, and services the bus started, are
    // for the next one to end.
    let left = end_leftovers(host.runtime.path(), Leeway::ToEnd).expect("/proc is readable");
    assert!(left.iter().any(|program| program.starts_with("sleep")));
    assert!(
        !left
            .iter()
            .any(|program| program.contains("dbus-daemon") || program.contains("--backend")),
        "{left:?}"
    );
}

#[test]
fn what_is_wrong_is_said() {
    let host = Host::new();
    let fails = |command: &mut Command| -> String {
        let output = command.output().expect("vaht runs");
        assert!(!output.status.success(), "{output:?}");
        String::from_utf8_lossy(&output.stderr).into_owned()
    };
    let missing = fails(&mut host.nested(&["--headless", "/nonexistent/tutorial"]));
    assert!(missing.contains("/nonexistent/tutorial"), "{missing}");
    let nowhere = fails(&mut host.nested(&[]));
    assert!(nowhere.contains("WAYLAND_DISPLAY"), "{nowhere}");
    // The nested vaht itself says why it cannot start.
    let no_host = fails(host.nested(&[]).env("WAYLAND_DISPLAY", "wayland-none"));
    assert!(no_host.contains("could not open a window"), "{no_host}");
    let misnamed = fails(&mut host.nested(&["--config-directory", "/tmp"]));
    assert!(misnamed.contains("vaht nested <directory>"), "{misnamed}");
    host.assert_nothing_left();
}
