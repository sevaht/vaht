//! The Global settings window.

use serde_json::Value;
use vaht_ipc::{ConfigFile, Reply, Request};
use vaht_test_support::keys;

use crate::{Changes, Desktop, NOT_SAVED};

/// What the window logs once its form is made.
const SHOWN: &str = "the settings vaht says are shown";

/// Returns what `desktop`'s vaht says its settings are now.
fn settings_of(desktop: &Desktop) -> Value {
    let reply = desktop
        .ipc()
        .request(&Request::ConfigRead {
            file: ConfigFile::Settings,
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
