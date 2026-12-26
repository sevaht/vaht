//! The Global settings window.

use serde_json::Value;
use vaht_ipc::{ConfigFile, Reply, Request};
use vaht_test_support::{keys, wait_for_file};

use crate::{Changes, Desktop, NOT_SAVED};

/// What the window logs once its form is made.
const SHOWN: &str = "the settings vaht says are shown";

/// Returns what `desktop`'s vaht says its settings are now.
fn settings_of(desktop: &Desktop) -> Value {
    let reply = desktop
        .ipc()
        .request(&Request::ConfigRead {
            file: ConfigFile::Settings,
            path: None,
        })
        .expect("vaht says its settings");
    let Reply::ConfigRead { value, .. } = reply else {
        panic!("vaht answered {reply:?}");
    };
    value
}

/// Returns whether `desktop`'s vaht has a taskbar on every output.
fn is_on_every_output(desktop: &Desktop) -> Option<bool> {
    settings_of(desktop)["taskbar"]["on_every_output"].as_bool()
}

#[test]
fn control_f_searches_and_a_switch_turned_by_the_keyboard_is_saved_with_control_s() {
    let desktop = Desktop::start();
    let mut changes = Changes::follow(&desktop);
    let was = is_on_every_output(&desktop).expect("the setting is there");
    let mut window = desktop.open("vaht-settings", &[]);
    desktop.wait_for_first_window();
    window.wait_for_said(SHOWN);
    let mut keyboard = desktop.keyboard();
    keyboard.type_chord(&[keys::LEFT_CONTROL, keys::LETTER_F]);
    keyboard.type_text("on every output");
    window.wait_for_said(r#"the search for "on every output" is shown"#);
    // A search opens what it finds: the Taskbar's heading, then its first
    // setting found, the switch.
    keyboard.type_chord(&[keys::TAB]);
    keyboard.type_chord(&[keys::TAB]);
    keyboard.type_chord(&[keys::SPACE]);
    changes.wait_until("the switch was turned", || {
        is_on_every_output(&desktop) == Some(!was)
    });
    window.wait_for_said(NOT_SAVED);
    keyboard.type_chord(&[keys::LEFT_CONTROL, keys::LETTER_S]);
    let file = desktop.vaht.config_directory().join("settings.toml");
    changes.wait_until("settings.toml was saved", || {
        std::fs::read_to_string(&file)
            .is_ok_and(|written| written.contains(&format!("on_every_output = {}", !was)))
    });
    keyboard.type_chord(&[keys::LEFT_CONTROL, keys::LETTER_W]);
    assert!(window.wait_for_exit().success());
}

#[test]
fn a_device_is_added_by_typing_its_name_and_enter() {
    let desktop = Desktop::start();
    let mut changes = Changes::follow(&desktop);
    let mut window = desktop.open("vaht-settings", &[]);
    desktop.wait_for_first_window();
    window.wait_for_said(SHOWN);
    let mut keyboard = desktop.keyboard();
    keyboard.type_chord(&[keys::LEFT_CONTROL, keys::LETTER_F]);
    keyboard.type_text("device");
    window.wait_for_said(r#"the search for "device" is shown"#);
    // Input's heading, Device's, then the field a device is named in: there
    // is none yet.
    keyboard.type_chord(&[keys::TAB]);
    keyboard.type_chord(&[keys::TAB]);
    keyboard.type_chord(&[keys::TAB]);
    keyboard.type_text("Trackpad");
    keyboard.type_chord(&[keys::ENTER]);
    changes.wait_until("the device was added", || {
        settings_of(&desktop)["input"]["device"]
            .get("Trackpad")
            .is_some()
    });
    keyboard.type_chord(&[keys::LEFT_CONTROL, keys::LETTER_W]);
    assert!(window.wait_for_exit().success());
}

/// Returns the workspaces' names `desktop`'s vaht has.
fn workspace_names(desktop: &Desktop) -> Value {
    settings_of(desktop)["workspaces"]["names"].clone()
}

#[test]
fn a_chosen_item_moves_down_twice_with_alt_and_down_and_is_saved() {
    let desktop = Desktop::start();
    let mut changes = Changes::follow(&desktop);
    let mut window = desktop.open("vaht-settings", &[]);
    desktop.wait_for_first_window();
    window.wait_for_said(SHOWN);
    let mut keyboard = desktop.keyboard();
    keyboard.type_chord(&[keys::LEFT_CONTROL, keys::LETTER_F]);
    keyboard.type_text("names");
    // GTK moves the focus by where widgets are drawn: the form found is
    // drawn first.
    window.wait_for_said(&format!("{SHOWN}: 6 controls"));
    // Workspaces' heading, the list's Add, then the first name's box: the
    // other buttons wait for a name to be chosen.
    for _ in 0..3 {
        keyboard.type_chord(&[keys::TAB]);
    }
    keyboard.type_chord(&[keys::SPACE]);
    keyboard.type_chord(&[keys::LEFT_ALT, keys::DOWN]);
    keyboard.type_chord(&[keys::LEFT_ALT, keys::DOWN]);
    window.wait_for_said(NOT_SAVED);
    keyboard.type_chord(&[keys::LEFT_CONTROL, keys::LETTER_S]);
    changes.wait_until("the names were saved in their new order", || {
        workspace_names(&desktop)
            == serde_json::json!(["Workspace 2", "Workspace 3", "Workspace 1", "Workspace 4"])
    });
    keyboard.type_chord(&[keys::LEFT_CONTROL, keys::LETTER_W]);
    assert!(window.wait_for_exit().success());
}

#[test]
fn reset_leaves_the_focus_on_its_setting_where_space_adds_a_name() {
    let desktop = Desktop::start();
    let mut changes = Changes::follow(&desktop);
    let mut window = desktop.open("vaht-settings", &[]);
    desktop.wait_for_first_window();
    window.wait_for_said(SHOWN);
    let mut keyboard = desktop.keyboard();
    keyboard.type_chord(&[keys::LEFT_CONTROL, keys::LETTER_F]);
    keyboard.type_text("names");
    window.wait_for_said(&format!("{SHOWN}: 6 controls"));
    for _ in 0..3 {
        keyboard.type_chord(&[keys::TAB]);
    }
    keyboard.type_chord(&[keys::SPACE]);
    keyboard.type_chord(&[keys::LEFT_ALT, keys::DOWN]);
    window.wait_for_said(NOT_SAVED);
    // Past the four names' fields to Reset, which is hidden once pressed:
    // the focus goes to the first widget of its setting, the list's Add. GTK
    // drops keys typed before the window's next frame (upstream.md, issue
    // 22), so the next waits for it.
    for _ in 0..6 {
        keyboard.type_chord(&[keys::TAB]);
    }
    keyboard.type_chord(&[keys::SPACE]);
    window.wait_for_said("the focus is moved near a widget taken away");
    keyboard.type_chord(&[keys::SPACE]);
    keyboard.type_chord(&[keys::LEFT_CONTROL, keys::LETTER_S]);
    changes.wait_until("a fifth name was saved", || {
        workspace_names(&desktop).as_array().is_some_and(|names| {
            names.len() == 5 && names.first() == Some(&Value::from("Workspace 1"))
        })
    });
    keyboard.type_chord(&[keys::LEFT_CONTROL, keys::LETTER_W]);
    assert!(window.wait_for_exit().success());
}

#[test]
fn escape_empties_the_search() {
    let desktop = Desktop::start();
    let window = desktop.open("vaht-settings", &[]);
    desktop.wait_for_first_window();
    window.wait_for_said(SHOWN);
    let mut keyboard = desktop.keyboard();
    keyboard.type_chord(&[keys::LEFT_CONTROL, keys::LETTER_F]);
    keyboard.type_text("device");
    window.wait_for_said(r#"the search for "device" is shown"#);
    keyboard.type_chord(&[keys::ESCAPE]);
    window.wait_for_said(r#"the search for "" is shown"#);
}

#[test]
fn installing_the_mako_appearance_has_mako_read_it() {
    let desktop = Desktop::start();
    // The mako there is: its control program, which says how it was run.
    let programs =
        tempfile::tempdir().expect("the system's temporary directory takes new directories");
    let said = programs.path().join("said");
    let makoctl = programs.path().join("makoctl");
    std::fs::write(
        &makoctl,
        format!("#!/bin/sh\necho \"$@\" >> '{}'\n", said.display()),
    )
    .expect("a test's temporary directory takes files");
    std::fs::set_permissions(
        &makoctl,
        std::os::unix::fs::PermissionsExt::from_mode(0o755),
    )
    .expect("the test owns the file it changes");
    let window = desktop.open_with_environment(
        "vaht-settings",
        &[],
        &[("PATH", programs.path().as_os_str())],
    );
    desktop.wait_for_first_window();
    window.wait_for_said(SHOWN);
    let mut keyboard = desktop.keyboard();
    keyboard.type_chord(&[keys::LEFT_CONTROL, keys::LETTER_F]);
    keyboard.type_text("mako");
    window.wait_for_said(r#"the search for "mako" is shown"#);
    // The search, then the button.
    keyboard.type_chord(&[keys::TAB]);
    keyboard.type_chord(&[keys::SPACE]);
    wait_for_file(&said, |text| text == "reload\n");
}

#[test]
fn dark_or_light_colors_are_chosen_for_every_program_at_once() {
    let desktop = Desktop::start();
    let settings = desktop.home.path().join("config/glib-2.0/settings/keyfile");
    std::fs::create_dir_all(settings.parent().expect("the file is in a directory"))
        .expect("a test's temporary directory takes directories");
    let window = desktop.open("vaht-settings", &[]);
    desktop.wait_for_first_window();
    window.wait_for_said(SHOWN);
    let mut keyboard = desktop.keyboard();
    keyboard.type_chord(&[keys::LEFT_CONTROL, keys::LETTER_F]);
    keyboard.type_text("dark light");
    window.wait_for_said(r#"the search for "dark light" is shown"#);
    // Dark's button, as none is chosen; an arrow key chooses the next.
    keyboard.type_chord(&[keys::TAB]);
    keyboard.type_chord(&[keys::RIGHT]);
    wait_for_file(&settings, |text| {
        text.contains("color-scheme='prefer-light'")
    });
}
