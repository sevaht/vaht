//! `vaht outputs` and `vaht profiles`: setting the outputs up, and their
//! profiles, from a script.

use std::path::Path;

use vaht_ipc::{OutputDescription, OutputTransform, Reply, Request, Vrr};
use vaht_test_support::HeadlessVaht;

use crate::common::{EXECUTABLE, message, request};
use crate::outputs::two_outputs;

/// Runs `vaht <arguments>`, which must succeed, and returns what it printed.
fn done(vaht: &HeadlessVaht, arguments: &[&str]) -> String {
    let output = message(vaht, arguments);
    assert!(output.status.success(), "{arguments:?}: {output:?}");
    String::from_utf8(output.stdout).expect("a command's output is UTF-8")
}

/// Runs `vaht <arguments>`, which must fail, and returns why it says it did.
fn refused(vaht: &HeadlessVaht, arguments: &[&str]) -> String {
    let output = message(vaht, arguments);
    assert!(!output.status.success(), "{arguments:?}: {output:?}");
    String::from_utf8(output.stderr).expect("a command's output is UTF-8")
}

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
    let text = std::fs::read_to_string(vaht.config_directory().join("outputs.toml"))
        .expect("outputs.toml is there");
    assert_eq!(
        text,
        "# Mine.\n\n# At the desk.\n[[profile]]\nname = \"desk\"\n\
         outputs = [{ match = { connector = \"HEADLESS-1\" } }]\naudio = [\"hdmi\"]\n"
    );
}
