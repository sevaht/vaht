//! The Bindings window.

use serde_json::{Value, json};
use vaht_ipc::{BindingTable, Reply, Request};
use vaht_test_support::keys;

use crate::{Changes, Desktop, NOT_SAVED};

/// Two keys: Super+T runs kitty and Alt+F4 closes.
const BINDINGS: &str = r#"
[keys]
"Super+T" = "exec kitty"
"Alt+F4" = "close"
"#;

/// What the window logs once it shows the bindings vaht says.
const SHOWN: &str = "the bindings vaht says are shown";

/// Returns what `desktop`'s vaht binds in `table`: each trigger and its
/// command.
fn bound(desktop: &Desktop, table: &BindingTable) -> Vec<(String, Value)> {
    let reply = desktop
        .ipc()
        .request(&Request::BindingsRead {})
        .expect("vaht says its bindings");
    let Reply::Bindings { tables, .. } = reply else {
        panic!("vaht answered {reply:?}");
    };
    tables
        .into_iter()
        .filter(|list| list.table == *table)
        .flat_map(|list| list.bindings)
        .map(|binding| (binding.trigger, binding.command))
        .collect()
}

/// Returns what `desktop`'s vaht has the key `trigger` do, if anything.
fn command_of(desktop: &Desktop, trigger: &str) -> Option<Value> {
    bound(desktop, &BindingTable::Keys)
        .into_iter()
        .find(|(each, _)| each == trigger)
        .map(|(_, command)| command)
}

#[test]
fn a_binding_opened_by_the_keyboard_is_moved_with_enter_and_saved_with_control_s() {
    let desktop = Desktop::start_with_config(&[("bindings.toml", BINDINGS)]);
    let mut changes = Changes::follow(&desktop);
    let mut window = desktop.open("vaht-bindings", &[]);
    desktop.wait_for_first_window();
    window.wait_for_said(SHOWN);
    let mut keyboard = desktop.keyboard();
    // Super+T has the focus: Alt+F4 is opened, its trigger all chosen.
    keyboard.type_chord(&[keys::DOWN]);
    keyboard.type_chord(&[keys::ENTER]);
    keyboard.type_text("F12");
    keyboard.type_chord(&[keys::ENTER]);
    changes.wait_until("F12 closes", || {
        command_of(&desktop, "F12") == Some(json!("close"))
    });
    assert_eq!(command_of(&desktop, "Alt+F4"), None);
    window.wait_for_said(NOT_SAVED);
    keyboard.type_chord(&[keys::LEFT_CONTROL, keys::LETTER_S]);
    let file = desktop.vaht.config_directory().join("bindings.toml");
    changes.wait_until("bindings.toml was saved", || {
        std::fs::read_to_string(&file)
            .expect("bindings.toml can be read")
            .contains("F12")
    });
    keyboard.type_chord(&[keys::LEFT_CONTROL, keys::LETTER_W]);
    assert!(window.wait_for_exit().success());
}

#[test]
fn control_tab_goes_to_the_key_modes_where_one_is_added_by_name() {
    let desktop = Desktop::start_with_config(&[("bindings.toml", BINDINGS)]);
    let mut changes = Changes::follow(&desktop);
    let mut window = desktop.open("vaht-bindings", &[]);
    desktop.wait_for_first_window();
    window.wait_for_said(SHOWN);
    let mut keyboard = desktop.keyboard();
    keyboard.type_chord(&[keys::LEFT_CONTROL, keys::TAB]);
    // Once it shows; keys typed in the same frame as a shortcut come first
    // (upstream.md, issue 22).
    window.wait_for_said("the Key modes tab is shown");
    // With no key modes, the name of a new one has the focus.
    keyboard.type_text("resize");
    keyboard.type_chord(&[keys::ENTER]);
    let resize = BindingTable::KeyMode("resize".to_owned());
    changes.wait_until("the key mode was added", || {
        let reply = desktop
            .ipc()
            .request(&Request::BindingsRead {})
            .expect("vaht says its bindings");
        matches!(reply, Reply::Bindings { tables, .. }
            if tables.iter().any(|list| list.table == resize))
    });
    keyboard.type_chord(&[keys::LEFT_CONTROL, keys::LETTER_W]);
    assert!(window.wait_for_exit().success());
}

#[test]
fn escape_leaves_the_binding_opened_unchanged() {
    let desktop = Desktop::start_with_config(&[("bindings.toml", BINDINGS)]);
    let mut window = desktop.open("vaht-bindings", &[]);
    desktop.wait_for_first_window();
    window.wait_for_said(SHOWN);
    let mut keyboard = desktop.keyboard();
    keyboard.type_chord(&[keys::ENTER]);
    keyboard.type_text("F12");
    keyboard.type_chord(&[keys::ESCAPE]);
    keyboard.type_chord(&[keys::LEFT_CONTROL, keys::LETTER_W]);
    assert!(window.wait_for_exit().success());
    assert_eq!(command_of(&desktop, "Super+T"), Some(json!("exec kitty")));
    assert_eq!(command_of(&desktop, "F12"), None);
}
