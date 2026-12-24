//! The Menus window.

use vaht_ipc::{MenuListing, Reply, Request};
use vaht_test_support::keys;

use crate::{Changes, Desktop, NOT_SAVED};

/// A menu of two games.
const MENUS: &str = r#"
[menu.games]
title = "Games"
items = [
  { label = "Steam", command = "exec steam" },
  { label = "Lutris", command = "exec lutris" },
]
"#;

/// What the window logs once it shows the menus vaht says.
const SHOWN: &str = "the menus vaht says are shown";

/// Returns the menus `menus.toml` defines in `desktop`'s vaht.
fn own_menus(desktop: &Desktop) -> Vec<MenuListing> {
    let reply = desktop
        .ipc()
        .request(&Request::MenusRead {})
        .expect("vaht says its menus");
    let Reply::Menus { menus, .. } = reply else {
        panic!("vaht answered {reply:?}");
    };
    menus
}

/// Returns the file's menu `name` in `desktop`'s vaht, if it defines one.
fn own_menu(desktop: &Desktop, name: &str) -> Option<MenuListing> {
    own_menus(desktop)
        .into_iter()
        .find(|menu| menu.menu == name)
}

/// Returns the labels of the items of the file's menu `name`.
fn labels(desktop: &Desktop, name: &str) -> Vec<String> {
    own_menu(desktop, name)
        .map(|menu| menu.items)
        .unwrap_or_default()
        .iter()
        .map(|item| item["label"].as_str().unwrap_or_default().to_owned())
        .collect()
}

#[test]
fn a_built_in_menu_retitled_by_the_keyboard_is_applied_with_enter_and_saved_with_control_s() {
    let desktop = Desktop::start_with_config(&[("menus.toml", MENUS)]);
    let mut changes = Changes::follow(&desktop);
    let mut window = desktop.open("vaht-menus", &[]);
    desktop.wait_for_first_window();
    window.wait_for_said(SHOWN);
    let mut keyboard = desktop.keyboard();
    // The root menu has the focus; its name is vaht's, so its title has the
    // focus once it is opened, all of it chosen.
    keyboard.type_chord(&[keys::ENTER]);
    keyboard.type_text("Start");
    keyboard.type_chord(&[keys::ENTER]);
    changes.wait_until("the root menu has the title", || {
        own_menu(&desktop, "root").and_then(|menu| menu.title) == Some("Start".to_owned())
    });
    window.wait_for_said(NOT_SAVED);
    keyboard.type_chord(&[keys::LEFT_CONTROL, keys::LETTER_S]);
    let file = desktop.vaht.config_directory().join("menus.toml");
    changes.wait_until("menus.toml was saved", || {
        std::fs::read_to_string(&file)
            .expect("menus.toml can be read")
            .contains("Start")
    });
    keyboard.type_chord(&[keys::LEFT_CONTROL, keys::LETTER_W]);
    assert!(window.wait_for_exit().success());
}

#[test]
fn an_item_picked_by_the_keyboard_moves_down_with_alt() {
    let desktop = Desktop::start_with_config(&[("menus.toml", MENUS)]);
    let mut changes = Changes::follow(&desktop);
    let mut window = desktop.open("vaht-menus", &[]);
    desktop.wait_for_first_window();
    window.wait_for_said(SHOWN);
    let mut keyboard = desktop.keyboard();
    // games is under root, window and workspace.
    for _ in 0..3 {
        keyboard.type_chord(&[keys::DOWN]);
    }
    keyboard.type_chord(&[keys::ENTER]);
    window.wait_for_said("the menu games is shown");
    // From its name, past its title and the choice of an item to add (the
    // other buttons wait for an item to be picked), to the first item.
    keyboard.type_chord(&[keys::TAB]);
    keyboard.type_chord(&[keys::TAB]);
    keyboard.type_chord(&[keys::TAB]);
    keyboard.type_chord(&[keys::ENTER]);
    window.wait_for_said("the fields of item 1 are shown");
    keyboard.type_chord(&[keys::LEFT_ALT, keys::DOWN]);
    // The item's label keeps the focus: Enter applies.
    keyboard.type_chord(&[keys::ENTER]);
    changes.wait_until("the items swapped", || {
        labels(&desktop, "games") == ["Lutris", "Steam"]
    });
    keyboard.type_chord(&[keys::LEFT_CONTROL, keys::LETTER_W]);
    assert!(window.wait_for_exit().success());
}

#[test]
fn escape_leaves_the_menu_opened_unchanged() {
    let desktop = Desktop::start_with_config(&[("menus.toml", MENUS)]);
    let mut window = desktop.open("vaht-menus", &[]);
    desktop.wait_for_first_window();
    window.wait_for_said(SHOWN);
    let mut keyboard = desktop.keyboard();
    keyboard.type_chord(&[keys::ENTER]);
    keyboard.type_text("Start");
    keyboard.type_chord(&[keys::ESCAPE]);
    keyboard.type_chord(&[keys::LEFT_CONTROL, keys::LETTER_W]);
    assert!(window.wait_for_exit().success());
    assert!(own_menu(&desktop, "root").is_none());
    let titles: Vec<Option<String>> = own_menus(&desktop)
        .into_iter()
        .map(|menu| menu.title)
        .collect();
    assert_eq!(titles, [Some("Games".to_owned())]);
}
