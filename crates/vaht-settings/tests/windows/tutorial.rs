//! The example tutorial (`examples/tutorial`), run on a window of vaht's own.

use std::path::Path;
use std::process::Command;

use crate::{Desktop, GUI_EXECUTABLE};

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test waits for the command it runs, which ends all it started"
)]
fn the_example_drags_a_window_to_the_other_output_and_back() {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/tutorial");
    let runtime = tempfile::Builder::new()
        .prefix("vaht-")
        .tempdir()
        .expect("the system's temporary directory takes new directories");
    // vaht-gui is the window its name says.
    let dialog = runtime.path().join("vaht-dialog");
    std::os::unix::fs::symlink(GUI_EXECUTABLE, &dialog)
        .expect("a test's temporary directory takes links");
    let output = Command::new(Desktop::vaht_executable())
        .args(["nested", "--headless"])
        .arg(example.join("configuration"))
        .arg("--")
        .arg(example.join("drag-between-outputs"))
        // Any program with a window does, and this one is always there.
        .arg(&dialog)
        .arg("run")
        .env("TUTORIAL_PACE", "0")
        .env("XDG_RUNTIME_DIR", runtime.path())
        .env("GSETTINGS_BACKEND", "keyfile")
        .env("GTK_A11Y", "none")
        // As for the other windows (`Desktop::open`).
        .env("GSK_RENDERER", "cairo")
        .env("GDK_DISABLE", "gl,vulkan")
        .env_remove("VAHT_CONFIG_DIRECTORY")
        .env_remove("GTK_THEME")
        .output()
        .expect("vaht runs");
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
}
