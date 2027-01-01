//! Interface variants end-to-end: what each output shows by them, and renaming,
//! removing and having one absorb its parent, with all that uses them.

use std::path::Path;

use vaht_ipc::{Reply, Request};
use vaht_test_support::HeadlessVaht;

use crate::common::{EXECUTABLE, config, done, refused, request};

/// Interface variants: `small`, its child `dense`, and that one's, `raised`.
///
/// Every output shows `small`, and the second `dense`.
const SETTINGS: &str = "\
[interface]
variant = \"small\"
[interface.outputs.HEADLESS-2]
variant = \"dense\"
[interface_variants.small]
taskbar.rows = 2
[interface_variants.dense]
parent = \"small\"
menus.icons = false
[interface_variants.raised]
parent = \"dense\"
taskbar.edge = \"top\"
";

/// An output profile, not in use, that shows `dense`.
const PROFILE: &str = "\
[[profile]]
name = \"tv\"
outputs = [{ match = { connector = \"HEADLESS-1\" } }]
interface = { variant = \"dense\" }
";

/// Starts vaht on two outputs with [`SETTINGS`] and [`PROFILE`].
fn start() -> HeadlessVaht {
    HeadlessVaht::start_with_outputs(
        Path::new(EXECUTABLE),
        "800x600,800x600",
        &[
            ("settings.toml", SETTINGS.as_bytes()),
            ("outputs.toml", PROFILE.as_bytes()),
        ],
    )
}

/// Returns `file` of `vaht`'s configuration as it is written.
fn written(vaht: &HeadlessVaht, file: &str) -> toml::Table {
    std::fs::read_to_string(vaht.config_directory().join(file))
        .expect("the file is there")
        .parse()
        .expect("vaht writes TOML")
}

/// Returns TOML `text` as a table.
fn table(text: &str) -> toml::Table {
    text.parse().expect("the test's TOML is valid")
}

/// Returns the variant the profile in `vaht`'s `outputs.toml` shows.
fn profiles_variant(vaht: &HeadlessVaht) -> Option<String> {
    let profiles = written(vaht, "outputs.toml");
    let interface = profiles["profile"][0].get("interface")?;
    interface.get("variant")?.as_str().map(str::to_owned)
}

#[test]
fn a_variant_renamed_keeps_its_children_and_all_that_shows_it() {
    let vaht = start();
    done(&vaht, &["interface", "rename-variant", "dense", "compact"]);
    let settings = written(&vaht, "settings.toml");
    let variants = &settings["interface_variants"];
    assert!(variants.get("dense").is_none(), "{settings}");
    assert_eq!(variants["raised"]["parent"].as_str(), Some("compact"));
    assert_eq!(
        settings["interface"]["outputs"]["HEADLESS-2"]["variant"].as_str(),
        Some("compact")
    );
    assert_eq!(profiles_variant(&vaht).as_deref(), Some("compact"));
}

#[test]
fn a_variant_in_use_is_removed_only_with_its_uses_given_its_parent() {
    let vaht = start();
    let remove = ["interface", "remove-variant", "dense"];
    let why = refused(&vaht, &remove);
    for user in ["HEADLESS-2", "the profile \"tv\"", "raised"] {
        assert!(why.contains(user), "{user}: {why}");
    }
    done(&vaht, &[&remove[..], &["--use-parent"]].concat());
    let settings = written(&vaht, "settings.toml");
    assert_eq!(
        settings["interface_variants"].as_table(),
        Some(&table(
            "[small]\ntaskbar.rows = 2\n\
             [raised]\nparent = \"small\"\nmenus.icons = false\ntaskbar.edge = \"top\"\n"
        )),
        "its child has as its own what it had from it"
    );
    assert_eq!(
        settings["interface"]["outputs"]["HEADLESS-2"]["variant"].as_str(),
        Some("small")
    );
    assert_eq!(profiles_variant(&vaht).as_deref(), Some("small"));
}

#[test]
fn a_variant_absorbs_its_parent_which_stays_as_it_is() {
    let vaht = start();
    done(&vaht, &["interface", "absorb-parent", "raised"]);
    let settings = written(&vaht, "settings.toml");
    assert_eq!(
        settings["interface_variants"].as_table(),
        Some(&table(
            "[small]\ntaskbar.rows = 2\n\
             [dense]\nparent = \"small\"\nmenus.icons = false\n\
             [raised]\nparent = \"small\"\nmenus.icons = false\ntaskbar.edge = \"top\"\n"
        ))
    );
    let why = refused(&vaht, &["interface", "absorb-parent", "small"]);
    assert!(why.contains("built-in"), "{why}");
}

#[test]
fn a_variant_is_made_by_setting_a_key_of_it_and_written_when_saved() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    config(
        &vaht,
        &["set", "interface_variants.new.taskbar.edge", "top"],
    );
    config(
        &vaht,
        &["set", "interface.outputs.HEADLESS-1.variant", "new"],
    );
    config(&vaht, &["save"]);
    assert_eq!(
        written(&vaht, "settings.toml"),
        table(
            "interface_variants.new.taskbar.edge = \"top\"\n\
             interface.outputs.HEADLESS-1.variant = \"new\"\n"
        )
    );
}

#[test]
fn a_variant_nothing_uses_is_taken_out_in_place() {
    let vaht = start();
    let unsaved = || {
        let settings = done(&vaht, &["config", "get", "interface_variants"]);
        settings
            .lines()
            .filter(|line| line.starts_with('*'))
            .count()
    };
    // One never saved leaves nothing to save.
    config(
        &vaht,
        &["set", "interface_variants.new.taskbar.edge", "top"],
    );
    assert_eq!(unsaved(), 1);
    config(&vaht, &["unset", "interface_variants.new"]);
    assert_eq!(unsaved(), 0);
    config(&vaht, &["unset", "interface_variants.raised"]);
    config(&vaht, &["save"]);
    let settings = written(&vaht, "settings.toml");
    let variants = settings["interface_variants"].as_table();
    let names: Vec<&str> = variants
        .into_iter()
        .flat_map(toml::Table::keys)
        .map(String::as_str)
        .collect();
    assert_eq!(names, ["dense", "small"]);
}

#[test]
fn nothing_is_rewritten_while_a_change_waits_to_be_saved() {
    let vaht = start();
    let key = "interface_variants.small.taskbar.auto_hide";
    config(&vaht, &["set", key, "true"]);
    let why = refused(&vaht, &["interface", "absorb-parent", "dense"]);
    assert!(why.contains("save or revert"), "{why}");
}

#[test]
fn what_every_output_shows_is_told_with_the_variants_there_are() {
    let vaht = start();
    let Reply::Profiles {
        current_interface, ..
    } = request(&vaht, &Request::Profiles {})
    else {
        panic!("vaht tells its profiles");
    };
    let shown = serde_json::to_value(current_interface).expect("the interface is plain data");
    assert_eq!(
        shown,
        serde_json::json!({
            "variant": "small",
            "outputs": { "HEADLESS-2": { "variant": "dense" } },
        })
    );
}
