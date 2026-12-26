//! Every configuration file through the same commands: a key at a time, and
//! whole, as one definition.

use std::io::Write as _;
use std::path::Path;
use std::process::{Output, Stdio};

use rstest::rstest;
use vaht_test_support::HeadlessVaht;

use crate::common::{EXECUTABLE, config, message, run};

/// Starts vaht with no configuration files.
fn start() -> HeadlessVaht {
    HeadlessVaht::start(Path::new(EXECUTABLE))
}

/// Runs `vaht config apply <arguments> -` with `definition` on its standard
/// input.
fn apply(vaht: &HeadlessVaht, arguments: &[&str], definition: &str) -> Output {
    let mut child = std::process::Command::new(EXECUTABLE)
        .args(["config", "apply"])
        .args(arguments)
        .arg("-")
        .env(vaht_ipc::SOCKET_VARIABLE, vaht.ipc_socket())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("vaht runs");
    child
        .stdin
        .take()
        .expect("standard input is piped")
        .write_all(definition.as_bytes())
        .expect("vaht reads its standard input");
    child.wait_with_output().expect("vaht ends")
}

/// Returns what [`apply`] printed, which must succeed.
fn applied(vaht: &HeadlessVaht, arguments: &[&str], definition: &str) -> String {
    let output = apply(vaht, arguments, definition);
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).expect("a command's output is UTF-8")
}

/// Returns what `file` in vaht's configuration directory says.
fn text_of(vaht: &HeadlessVaht, file: &str) -> String {
    std::fs::read_to_string(vaht.config_directory().join(file))
        .expect("the file was written before it is read")
}

#[rstest]
#[case::settings("settings", "blur.spread", "7")]
#[case::bindings("bindings", r#"keys."Super+F9""#, "close")]
#[case::outputs("outputs", "lid_closed", "ignore")]
#[case::menus(
    "menus",
    "menu.games",
    r#"{"items":[{"command":"exec steam","label":"Steam"}]}"#
)]
#[case::rules("rules", "rule", r#"[{"match":{"app_id":"kitty"},"sticky":true}]"#)]
fn a_key_of_any_file_is_set_kept_out_of_the_file_saved_and_unset(
    #[case] file: &str,
    #[case] key: &str,
    #[case] value: &str,
) {
    let vaht = start();
    let in_file = ["--file", file];
    let get = || config(&vaht, &[&["--json", "get", key], &in_file[..]].concat());
    let before = get();
    config(&vaht, &[&["set", key, value], &in_file[..]].concat());
    let set = get();
    assert_ne!(set, before, "it says the new value");
    assert!(config(&vaht, &["diff", file]).contains(key), "it is listed");
    let on_disk = vaht.config_directory().join(format!("{file}.toml"));
    assert!(!on_disk.exists(), "nothing is written yet");

    config(&vaht, &["revert", file]);
    assert_eq!(get(), before, "reverting puts it back");
    config(&vaht, &[&["set", key, value], &in_file[..]].concat());
    config(&vaht, &["save", file]);
    assert!(on_disk.exists(), "saving writes it");
    assert_eq!(config(&vaht, &["diff"]), "", "nothing waits to be saved");

    config(&vaht, &[&["unset", key], &in_file[..]].concat());
    let after = config(&vaht, &["diff", file]);
    assert!(after.trim_end().ends_with("-> unset"), "{after}");
}

#[test]
fn a_definition_of_several_files_is_made_and_making_it_again_changes_nothing() {
    let vaht = start();
    let definition = "[settings.blur]\npasses = 4\n\n[outputs]\nlid_closed = \"ignore\"\n\n\
                      [bindings.keys]\n\"Super+F9\" = \"close\"\n";
    let would = applied(&vaht, &["--dry-run"], definition);
    assert_eq!(would.lines().count(), 3, "{would}");
    assert_eq!(config(&vaht, &["diff"]), "", "a dry run changes nothing");
    assert_eq!(applied(&vaht, &[], definition), would);
    assert_eq!(config(&vaht, &["get", "blur.passes"]), "4\n");
    assert_eq!(applied(&vaht, &[], definition), "", "it says so already");
    config(&vaht, &["save"]);
    assert_eq!(text_of(&vaht, "outputs.toml"), "lid_closed = \"ignore\"\n");
}

#[test]
fn a_definition_wrong_in_one_file_changes_none() {
    let vaht = start();
    let output = apply(
        &vaht,
        &[],
        r#"{"outputs": {"lid_closed": "ignore"}, "settings": {"blur": {"passes": 99}}}"#,
    );
    assert!(!output.status.success(), "{output:?}");
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains("blur.passes"), "it says which key: {error}");
    assert_eq!(config(&vaht, &["diff"]), "", "neither file changed");
}

#[test]
fn an_export_given_back_puts_everything_as_it_was() {
    let vaht = start();
    applied(&vaht, &[], "[settings.blur]\npasses = 4\n");
    let exported = config(&vaht, &["export"]);
    applied(
        &vaht,
        &[],
        "[settings.blur]\npasses = 5\nspread = 9\n\n[[rules.rule]]\nmatch = {}\nsticky = true\n",
    );
    let changed = applied(&vaht, &["--replace"], &exported);
    assert_eq!(changed.lines().count(), 3, "{changed}");
    assert_eq!(config(&vaht, &["export"]), exported);
    assert_eq!(applied(&vaht, &["--replace"], &exported), "");
}

#[test]
fn every_file_is_described_printed_and_taken_back() {
    let vaht = start();
    for file in vaht_ipc::ConfigFile::ALL {
        let name = file.file_name().trim_end_matches(".toml");
        let schema = config(&vaht, &["schema", name]);
        assert!(schema.contains("\"properties\""), "{name}: {schema}");
        config(&vaht, &["get", "--file", name]);
        let printed = config(&vaht, &["export", name]);
        let changed = applied(&vaht, &["--file", name, "--replace"], &printed);
        assert_eq!(changed, "", "{name} says what it said");
    }
}

#[test]
fn a_directory_exported_is_a_configuration_directory_and_is_not_written_over() {
    let vaht = start();
    let kept = tempfile::tempdir().expect("the system's temporary directory takes new directories");
    let directory = kept.path().join("exported");
    let path = directory
        .to_str()
        .expect("a temporary directory's path is UTF-8");
    applied(&vaht, &["--file", "outputs"], "lid_closed = \"ignore\"\n");
    config(&vaht, &["export", "--directory", path]);
    let output = message(&vaht, &["config", "export", "--directory", path]);
    assert!(!output.status.success(), "{output:?}");
    config(&vaht, &["revert"]);
    let changed = config(&vaht, &["apply", "--replace", path]);
    assert_eq!(changed, "outputs.toml\tlid_closed\tunset -> \"ignore\"\n");
}

#[test]
fn a_profile_saved_while_outputs_wait_to_be_saved_loses_neither() {
    let vaht = start();
    config(&vaht, &["set", "--file", "outputs", "lid_closed", "ignore"]);
    run(&vaht, &["save-profile", "desk"]);
    let on_disk = text_of(&vaht, "outputs.toml");
    assert!(
        on_disk.contains("name = \"desk\"") && !on_disk.contains("lid_closed"),
        "the profile is written, what waits is not: {on_disk}"
    );
    assert_eq!(
        config(&vaht, &["diff"]),
        "outputs.toml\tlid_closed\tunset -> \"ignore\"\n"
    );
    config(&vaht, &["save"]);
    let on_disk = text_of(&vaht, "outputs.toml");
    assert!(
        on_disk.contains("name = \"desk\"") && on_disk.contains("lid_closed = \"ignore\""),
        "{on_disk}"
    );
}
