//! The taskbar buttons block of the Interface tab.
//!
//! It covers the buttons of the user's own, added, changed and removed, with
//! the menus they can open.

use vaht_ipc::InterfaceSettings;

use super::*;

/// Returns the schema of the taskbar's widgets, which the buttons are
/// listed among.
fn schema() -> serde_json::Value {
    json!({
        "type": "object",
        "properties": {
            "taskbar": {
                "type": "object",
                "title": "Taskbar",
                "properties": {
                    "widgets": {
                        "title": "Widgets",
                        "type": "array",
                        "items": { "type": "string" },
                        "default": ["workspace-name", "clock"],
                    },
                },
            },
        },
    })
}

/// Returns a window on the Interface tab of a vaht that has the button `menu`.
///
/// It also has the menus root, window and games.
fn window_with_a_button() -> (OutputsApp<FakeLink>, FakeLink) {
    let mut read = reading(&json!({}));
    let said = InterfaceSettings::of(&json!({
        "taskbar": { "widgets": ["button:menu", "clock"] }
    }));
    read.settings.current_interface = said.clone();
    read.settings.general_interface = said;
    read.buttons = BTreeMap::from([(
        "menu".to_owned(),
        json!({ "label": "Menu", "clicks": { "Left": "root-menu" } }),
    )]);
    read.menus = ["root", "window", "games"].map(str::to_owned).to_vec();
    let (mut app, link) = window_of(read);
    link.to_tell
        .borrow_mut()
        .push_back(Update::Schema(schema()));
    app.tab = Tab::Interface;
    (app, link)
}

/// Returns the control labeled `label`, scrolled into view.
fn control<'a>(harness: &'a mut Harness<'_>, label: &'a str) -> egui_kittest::Node<'a> {
    harness.get_by_label(label).scroll_to_me();
    harness.run();
    harness.get_by_label(label)
}

/// Types `text` into the field labeled `label`.
fn type_into(harness: &mut Harness<'_>, label: &str, text: &str) {
    control(harness, label).click();
    harness.run();
    harness.get_by_label(label).type_text(text);
    harness.run();
}

fn path(text: &str) -> ConfigPath {
    ConfigPath::parse(text).expect("a path")
}

#[test]
fn a_new_button_is_made_with_a_menu_for_a_click_and_put_on_the_taskbar() {
    let (mut app, link) = window_with_a_button();
    let mut harness = harness_of(&mut app);
    harness.get_by_label("menu: Menu");
    control(&mut harness, "Add button").click();
    harness.run();
    type_into(&mut harness, "Name:", "games");
    type_into(&mut harness, "Label:", "Games");
    control(&mut harness, "Left button: does nothing").click();
    harness.run();
    control(&mut harness, "Or open a menu:").click();
    harness.run();
    control(&mut harness, "games").click();
    harness.run();
    control(&mut harness, "Apply").click();
    harness.run();
    assert_eq!(
        edits_sent(&link),
        [
            ConfigEdit::Set {
                path: path("taskbar.buttons.games"),
                value: json!({ "label": "Games", "clicks": { "Left": "custom-menu games" } }),
            },
            ConfigEdit::Set {
                path: path("taskbar.widgets"),
                value: json!(["button:games", "button:menu", "clock"]),
            },
        ]
    );
}

#[test]
fn a_button_is_removed_and_taken_off_the_taskbar_with_it() {
    let (mut app, link) = window_with_a_button();
    let mut harness = harness_of(&mut app);
    control(&mut harness, "menu: Menu").click();
    harness.run();
    control(&mut harness, "Remove button").click();
    harness.run();
    assert_eq!(
        edits_sent(&link),
        [
            ConfigEdit::Unset {
                path: path("taskbar.buttons.menu"),
            },
            ConfigEdit::Set {
                path: path("taskbar.widgets"),
                value: json!(["clock"]),
            },
        ]
    );
}

#[test]
fn a_button_without_a_face_or_a_click_is_explained_and_nothing_is_sent() {
    let (mut app, link) = window_with_a_button();
    let mut harness = harness_of(&mut app);
    control(&mut harness, "Add button").click();
    harness.run();
    type_into(&mut harness, "Name:", "empty");
    control(&mut harness, "Apply").click();
    harness.run();
    harness.get_by_label("give the button a label or an icon");
    assert_eq!(edits_sent(&link), []);
}

#[test]
fn what_vaht_refuses_stays_in_the_editor_with_the_reason() {
    let (mut app, link) = window_with_a_button();
    let mut harness = harness_of(&mut app);
    control(&mut harness, "menu: Menu").click();
    harness.run();
    control(&mut harness, "Apply").click();
    harness.run();
    link.to_tell
        .borrow_mut()
        .push_back(Update::Refused("no such menu".to_owned()));
    harness.run();
    harness.get_by_label("no such menu");
    harness.get_by_label("Button menu");
}

/// Returns a window whose vaht describes the button `root-menu` itself, as
/// the settings say it if `changed`.
fn window_with_the_built_in_button(changed: bool) -> (OutputsApp<FakeLink>, FakeLink) {
    let built_in = json!({ "label": "vaht", "clicks": { "Left": "root-menu" } });
    let mut read = reading(&json!({}));
    let said = InterfaceSettings::of(&json!({ "taskbar": { "widgets": ["clock"] } }));
    read.settings.current_interface = said.clone();
    read.settings.general_interface = said;
    let mine = json!({ "icon": "start-here", "clicks": { "Left": "root-menu" } });
    read.buttons = BTreeMap::from([(
        "root-menu".to_owned(),
        if changed { mine } else { built_in.clone() },
    )]);
    read.built_in_buttons = BTreeMap::from([("root-menu".to_owned(), built_in)]);
    let (mut app, link) = window_of(read);
    link.to_tell
        .borrow_mut()
        .push_back(Update::Schema(schema()));
    app.tab = Tab::Interface;
    (app, link)
}

#[test]
fn the_button_vaht_describes_is_marked_until_changed_and_has_nothing_to_put_back() {
    let (mut app, _link) = window_with_the_built_in_button(false);
    let mut harness = harness_of(&mut app);
    control(&mut harness, "root-menu: vaht (built in)").click();
    harness.run();
    assert!(harness.query_by_label("Remove button").is_none());
    assert!(harness.query_by_label("Put back how vaht has it").is_none());
}

#[test]
fn a_changed_button_vaht_describes_is_put_back_by_leaving_the_settings_own_out() {
    let (mut app, link) = window_with_the_built_in_button(true);
    let mut harness = harness_of(&mut app);
    control(&mut harness, "root-menu (changed)").click();
    harness.run();
    control(&mut harness, "Put back how vaht has it").click();
    harness.run();
    assert_eq!(
        edits_sent(&link),
        [ConfigEdit::Unset {
            path: path("taskbar.buttons.root-menu"),
        }]
    );
}
