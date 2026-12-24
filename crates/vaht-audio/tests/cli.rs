//! `vaht-audio` the program, against a pretend `pactl` on the path.

#![expect(
    clippy::disallowed_methods,
    reason = "the tests run the programs under test and read their output; Launcher starts a \
              user's programs"
)]

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::{Command, Output};

/// The program cargo built.
const EXECUTABLE: &str = env!("CARGO_BIN_EXE_vaht-audio");

/// Three sinks, as `pactl -f json list sinks` lists them.
const SINKS: &str = r#"[
    {"name": "alsa_output.usb-Yeti.analog-stereo", "properties": {"alsa.card": "0"}},
    {"name": "alsa_output.pci-0000_06.analog-stereo", "properties": {"alsa.card": "2"}},
    {"name": "alsa_output.pci-0000_01.hdmi-stereo", "properties": {"alsa.card": "1"}}
]"#;

/// A pretend `pactl` in a directory, with the files it reads and writes.
struct Pretend {
    directory: tempfile::TempDir,
}

impl Pretend {
    /// Makes the pretend `pactl`, whose default sink is `default`, and an
    /// `outputs.toml` with `outputs`.
    fn new(default: &str, outputs: &str) -> Self {
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        let path = directory.path();
        std::fs::write(path.join("sinks.json"), SINKS)
            .expect("a test's temporary directory takes files");
        std::fs::write(path.join("default"), default)
            .expect("a test's temporary directory takes files");
        std::fs::write(path.join("outputs.toml"), outputs)
            .expect("a test's temporary directory takes files");
        let script = path.join("bin/pactl");
        std::fs::create_dir_all(script.parent().expect("a file's path has a directory"))
            .expect("a test's temporary directory takes directories");
        std::fs::write(
            &script,
            "#!/bin/sh\n\
             echo \"$@\" >> \"$PRETEND/calls\"\n\
             case \"$1\" in\n\
             -f) cat \"$PRETEND/sinks.json\" ;;\n\
             get-default-sink) cat \"$PRETEND/default\" ;;\n\
             set-default-sink) printf '%s' \"$2\" > \"$PRETEND/default\" ;;\n\
             esac\n",
        )
        .expect("a test's temporary directory takes files");
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))
            .expect("the test owns the file it changes");
        Self { directory }
    }

    fn path(&self) -> &Path {
        self.directory.path()
    }

    /// Runs `vaht-audio` with `arguments`.
    fn run(&self, arguments: &[&str]) -> Output {
        let path = format!(
            "{}:{}",
            self.path().join("bin").display(),
            std::env::var("PATH").unwrap_or_default()
        );
        Command::new(EXECUTABLE)
            .args(["--config-directory"])
            .arg(self.path())
            .args(arguments)
            .env("PATH", path)
            .env("PRETEND", self.path())
            // No vaht to ask which profile is applied.
            .env_remove("VAHT_SOCKET")
            .env_remove("WAYLAND_DISPLAY")
            .output()
            .expect("vaht-audio runs")
    }

    /// Returns the default sink now.
    fn default(&self) -> String {
        std::fs::read_to_string(self.path().join("default"))
            .expect("the file was written before it is read")
    }
}

const OUTPUTS: &str = r#"
[[profile]]
name = "single"
audio = ['alsa_output\.pci-.*\.analog-stereo', 'alsa_output\.usb-.*']
outputs = []

[[profile]]
name = "office"
audio = ['alsa_output\.pci-.*\.hdmi-stereo']
outputs = []
"#;

#[test]
fn cycling_follows_the_profile_and_with_none_goes_through_every_sink() {
    let pretend = Pretend::new("alsa_output.usb-Yeti.analog-stereo", OUTPUTS);
    let output = pretend.run(&["cycle", "--profile", "single"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(pretend.default(), "alsa_output.pci-0000_06.analog-stereo");
    pretend.run(&["cycle", "--profile", "single"]);
    assert_eq!(
        pretend.default(),
        "alsa_output.usb-Yeti.analog-stereo",
        "wrapped"
    );
    // No profile named, and vaht not there to say: every sink.
    pretend.run(&["cycle"]);
    pretend.run(&["cycle"]);
    assert_eq!(pretend.default(), "alsa_output.pci-0000_01.hdmi-stereo");
}

#[test]
fn a_profile_sets_the_sink_it_prefers_and_one_without_audio_changes_nothing() {
    let pretend = Pretend::new("alsa_output.usb-Yeti.analog-stereo", OUTPUTS);
    let output = pretend.run(&["for-profile", "office"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(pretend.default(), "alsa_output.pci-0000_01.hdmi-stereo");
    let calls_before = std::fs::read_to_string(pretend.path().join("calls"))
        .expect("the file was written before it is read");
    let output = pretend.run(&["for-profile", "no-such-profile"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        std::fs::read_to_string(pretend.path().join("calls"))
            .expect("the file was written before it is read"),
        calls_before,
        "pactl was not asked anything"
    );
}

#[test]
fn listing_marks_the_default_and_a_pattern_sets_a_sink() {
    let pretend = Pretend::new("alsa_output.pci-0000_06.analog-stereo", OUTPUTS);
    let listed = pretend.run(&["list"]);
    assert_eq!(
        String::from_utf8_lossy(&listed.stdout),
        "  alsa_output.usb-Yeti.analog-stereo\n\
         * alsa_output.pci-0000_06.analog-stereo\n  alsa_output.pci-0000_01.hdmi-stereo\n"
    );
    let output = pretend.run(&["set", "alsa_output.usb"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(pretend.default(), "alsa_output.usb-Yeti.analog-stereo");
    let output = pretend.run(&["set", "bluez"]);
    assert!(!output.status.success(), "no sink matches");
}

#[test]
fn a_bad_pattern_in_the_profile_is_an_error_naming_it() {
    let pretend = Pretend::new(
        "x",
        "[[profile]]\nname = \"bad\"\naudio = [\"(\"]\noutputs = []\n",
    );
    let output = pretend.run(&["for-profile", "bad"]);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("`(`"),
        "{output:?}"
    );
}
