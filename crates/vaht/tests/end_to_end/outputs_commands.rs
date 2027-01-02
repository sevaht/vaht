//! `vaht outputs` and `vaht profiles`: setting the outputs up, and their
//! profiles, from a script.

use std::path::Path;

use vaht_ipc::{OutputDescription, OutputTransform, Reply, Request, Vrr};
use vaht_test_support::HeadlessVaht;

use crate::common::{EXECUTABLE, done, refused, request};
use crate::outputs::two_outputs;

/// Starts vaht with one output, HEADLESS-1.
fn start() -> HeadlessVaht {
    HeadlessVaht::start(Path::new(EXECUTABLE))
}

/// Returns how each output is set up.
fn outputs(vaht: &HeadlessVaht) -> Vec<OutputDescription> {
    let reply = request(vaht, &Request::Outputs {});
    let Reply::Outputs { outputs, .. } = reply else {
        panic!("not outputs: {reply:?}");
    };
    outputs
}

/// Returns how HEADLESS-1 is set up.
fn output(vaht: &HeadlessVaht) -> OutputDescription {
    outputs(vaht).remove(0)
}

#[test]
fn an_output_is_set_up_by_what_is_said_and_the_rest_stays() {
    let vaht = start();
    let before = output(&vaht);
    done(
        &vaht,
        &[
            "outputs",
            "set",
            "HEADLESS-1",
            "--transform",
            "90",
            "--vrr",
            "on",
        ],
    );
    done(&vaht, &["outputs", "set", "HEADLESS-1", "--scale", "1.5"]);
    assert_eq!(
        output(&vaht),
        OutputDescription {
            transform: OutputTransform::Turned90,
            vrr: Vrr::On,
            scale: 1.5,
            ..before
        }
    );
    let listed = done(&vaht, &["outputs"]);
    assert!(listed.contains("scale 1.5\tturned 90\tvrr on"), "{listed}");
}

#[test]
fn an_output_off_is_set_up_by_turning_it_on_and_goes_right_of_the_others() {
    let (vaht, _client) = two_outputs();
    done(&vaht, &["outputs", "set", "HEADLESS-2", "--off"]);
    let error = refused(&vaht, &["outputs", "set", "HEADLESS-2", "--scale", "2"]);
    assert!(error.contains("HEADLESS-2 is off: turn it on"), "{error}");
    done(
        &vaht,
        &[
            "outputs",
            "arrange",
            r#"[{"connector": "HEADLESS-1", "scale": 2.0},
                {"connector": "HEADLESS-2", "is_enabled": true, "is_primary": true}]"#,
        ],
    );
    let [first, second] = outputs(&vaht)
        .try_into()
        .expect("the test's vaht has two outputs");
    let first_mode = first.mode.expect("HEADLESS-1 is on");
    assert!(second.is_enabled && second.is_primary && !first.is_primary);
    assert_eq!(second.position, [first_mode.width / 2, 0]);
}

#[test]
fn a_change_tried_goes_back_when_told_and_stays_when_kept() {
    let vaht = start();
    let set = |arguments: &[&str]| {
        let command = ["outputs", "set", "HEADLESS-1", "--scale"];
        done(&vaht, &[&command, arguments].concat());
    };
    set(&["2", "--revert-after", "600"]);
    done(&vaht, &["outputs", "revert"]);
    assert!((output(&vaht).scale - 1.0).abs() < f64::EPSILON);
    set(&["2", "--revert-after", "600"]);
    done(&vaht, &["outputs", "keep"]);
    done(&vaht, &["outputs", "revert"]);
    assert!((output(&vaht).scale - 2.0).abs() < f64::EPSILON, "kept");
}

#[test]
fn an_output_change_that_cannot_be_made_says_why() {
    let vaht = start();
    for (arguments, reason) in [
        (&["HEADLESS-1", "--off"][..], "has to stay on"),
        (&["HEADLESS-1", "--scale", "100"], "scale"),
        (&["HEADLESS-1", "--mode", "7x7"], "no mode 7x7"),
        (&["DP-9", "--on"], "DP-9 is not connected"),
    ] {
        let error = refused(&vaht, &[&["outputs", "set"], arguments].concat());
        assert!(error.contains(reason), "{error}");
    }
    let error = refused(&vaht, &["outputs", "modes", "DP-9"]);
    assert!(error.contains("no output DP-9"), "{error}");
    let modes = done(&vaht, &["outputs", "modes", "HEADLESS-1"]);
    assert!(modes.starts_with("*+ "), "{modes}");
}

#[test]
fn a_profile_is_made_changed_and_removed_keeping_the_files_comments() {
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[(
            "outputs.toml",
            "# Mine.\n\n# At the desk.\n[[profile]]\nname = \"desk\"\n\
             outputs = [{ match = { connector = \"HEADLESS-1\" } }]\n",
        )],
    );
    done(&vaht, &["profiles", "set", "desk", "cycle", "false"]);
    done(&vaht, &["profiles", "set", "desk", "audio", r#"["hdmi"]"#]);
    done(&vaht, &["profiles", "unset", "desk", "cycle"]);
    let television = r#"{"name": "television", "outputs": [{"match": {"connector": "HDMI-A-1"}}]}"#;
    done(&vaht, &["profiles", "put", television]);
    done(&vaht, &["profiles", "move", "television", "1"]);
    done(&vaht, &["profiles", "apply", "desk"]);
    assert_eq!(done(&vaht, &["profiles"]), "  television\n* desk\n");
    let error = refused(&vaht, &["profiles", "set", "desk", "cycel", "false"]);
    assert!(error.contains("cycel"), "{error}");

    done(&vaht, &["profiles", "remove", "television"]);
    let find_by = |key| done(&vaht, &["profiles", "find-by", "desk", "HEADLESS-1", key]);
    find_by("display");
    let shown = done(&vaht, &["profiles", "show"]);
    assert!(shown.contains("\"make\""), "{shown}");
    assert!(!shown.contains("\"connector\""), "{shown}");
    find_by("connector");
    let text = std::fs::read_to_string(vaht.config_directory().join("outputs.toml"))
        .expect("outputs.toml is there");
    assert_eq!(
        text,
        "# Mine.\n\n# At the desk.\n[[profile]]\nname = \"desk\"\n\
         outputs = [{ match = { connector = \"HEADLESS-1\" } }]\naudio = [\"hdmi\"]\n"
    );
}

/// Returns the vaht command with `arguments` and the state directory `state`,
/// where no vaht runs.
fn without_vaht(state: &Path, arguments: &[&str]) -> String {
    let output = std::process::Command::new(EXECUTABLE)
        .args(arguments)
        .env("XDG_STATE_HOME", state)
        .env("XDG_RUNTIME_DIR", state)
        .env_remove("VAHT_SOCKET")
        .env_remove("WAYLAND_DISPLAY")
        .output()
        .expect("vaht was built");
    assert!(output.status.success(), "{arguments:?}: {output:?}");
    String::from_utf8(output.stdout).expect("vaht prints text")
}

#[test]
fn a_computer_is_given_an_alias_without_a_running_vaht() {
    let state = tempfile::tempdir().expect("the system takes temporary directories");
    let unnamed = without_vaht(state.path(), &["computer"]);
    without_vaht(state.path(), &["computer", "name", "legion-office"]);
    assert_eq!(
        without_vaht(state.path(), &["computer"]),
        "legion-office (its alias)\n"
    );
    without_vaht(state.path(), &["computer", "name", "--clear"]);
    assert_eq!(without_vaht(state.path(), &["computer"]), unnamed);
}

#[test]
fn profiles_for_other_computers_are_not_used_and_can_still_be_managed() {
    let profile = |name: &str, computers: &str| {
        format!(
            "[[profile]]\nname = \"{name}\"\ncomputers = [{computers}]\n\
             when_connected = [{{ make = \"vaht\" }}]\noutputs = [{{ match = {{ make = \"vaht\" }} }}]\n\n"
        )
    };
    let file = [
        profile("old", "\"attic\""),
        profile("shared", "\"attic\", \"desk\""),
        profile("mine", "\"desk\""),
    ]
    .concat();
    let vaht = HeadlessVaht::start_with_config(Path::new(EXECUTABLE), &[("outputs.toml", &file)]);
    let on = |name: &str, computers: &str| format!("  {name}\tonly on {computers}\n");
    let all = [
        on("old", "attic"),
        on("shared", "attic, desk"),
        on("mine", "desk"),
    ];
    assert_eq!(done(&vaht, &["profiles"]), all.concat(), "none is for here");
    let error = refused(&vaht, &["profiles", "apply", "mine"]);
    assert!(error.contains("mine is for desk"), "{error}");

    // A clash of host names, or a new one, is settled by an alias.
    done(&vaht, &["computer", "name", "desk"]);
    assert_eq!(
        done(&vaht, &["computer", "list"]),
        "* desk\tmine, (shared)\n  attic\told, (shared)\n"
    );
    assert_eq!(
        done(&vaht, &["profiles"]),
        all.concat(),
        "nothing is applied for being named"
    );
    done(&vaht, &["profiles", "apply", "mine"]);

    // This one renamed goes by the new name, so its profiles are still used.
    done(&vaht, &["computer", "rename", "desk", "study"]);
    done(&vaht, &["profiles", "apply", "shared"]);

    // What is written at once waits for what is not saved.
    done(&vaht, &["config", "set", "focus.model", "sloppy"]);
    let error = refused(&vaht, &["computer", "remove", "attic"]);
    assert!(error.contains("save or revert"), "{error}");
    done(&vaht, &["config", "revert"]);

    // One there is no more is removed from here.
    let error = refused(&vaht, &["computer", "remove", "attic"]);
    assert!(error.contains("deleted with it: old"), "{error}");
    done(&vaht, &["computer", "remove", "attic", "--delete-profiles"]);
    assert_eq!(
        done(&vaht, &["profiles"]),
        "* shared\tonly on study\n  mine\tonly on study\n"
    );
}
