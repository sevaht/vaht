//! Issue 8: EGL errors in Smithay's winit backend, running vaht nested.

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use super::{Verdict, report};

/// The executable cargo built for these tests.
const EXECUTABLE: &str = env!("CARGO_BIN_EXE_vaht");

/// How long the nested vaht runs before it is stopped.
const RUN: Duration = Duration::from_secs(8);

#[test]
#[ignore = "upstream probe: run tools/upstream-watch --probe"]
fn vaht_running_in_a_window_of_another_compositor() {
    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        report(
            8,
            Verdict::Inconclusive,
            "not inside a Wayland session, so there is nothing to nest in",
        );
        return;
    }
    let directory =
        tempfile::tempdir().expect("the system's temporary directory takes new directories");
    let (config, state) = (
        directory.path().join("config"),
        directory.path().join("state"),
    );
    std::fs::create_dir_all(&config).expect("a config directory");
    let mut child = Command::new(EXECUTABLE)
        .args(["--no-xwayland", "--journald", "off", "--log", "info"])
        .arg("--config-directory")
        .arg(&config)
        .env("XDG_STATE_HOME", &state)
        .env_remove("VAHT_SOCKET")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("vaht starts");
    std::thread::sleep(RUN);
    // SIGTERM, so vaht stops cleanly and its log is complete.
    Command::new("kill")
        .arg(child.id().to_string())
        .status()
        .expect("kill runs");
    child.wait().expect("vaht stops");
    let log = std::fs::read_to_string(Path::new(&state).join("vaht/vaht.log")).unwrap_or_default();
    if log.is_empty() {
        report(8, Verdict::Inconclusive, "the nested vaht wrote no log");
    } else if log.contains("BAD_SURFACE") || log.contains("Erroneous EGL call") {
        report(
            8,
            Verdict::Reproduced,
            "the nested winit backend logged EGL errors",
        );
    } else {
        report(
            8,
            Verdict::Gone,
            "the nested winit backend ran without logging EGL errors",
        );
    }
}
