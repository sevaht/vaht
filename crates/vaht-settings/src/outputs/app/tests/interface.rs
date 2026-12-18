//! Tests of the Interface tab.
//!
//! They cover each interface setting's control for the Default and the selected
//! output, where a change goes, and what the Profile tab says a profile
//! carries.

use egui::accesskit::Role;
use vaht_ipc::InterfaceSettings;
use vaht_ipc::interface::KEYS;

use super::*;

/// What the taskbar's Edge says of its bottom: wider than a column.
const BOTTOM_SAYS: &str = "The bottom edge, along which the taskbar runs from the output's \
                           left side to its right side, under every window it does not cover.";

/// Returns the schema of two interface settings of the taskbar and one
/// other setting.
fn schema() -> serde_json::Value {
    json!({
        "type": "object",
        "properties": {
            "taskbar": {
                "type": "object",
                "title": "Taskbar",
                "properties": {
                    "edge": {
                        "title": "Edge",
                        "oneOf": [
                            { "const": "bottom", "description": BOTTOM_SAYS },
                            { "const": "top", "description": "The top." },
                        ],
                        "default": "bottom",
                    },
                    "auto_hide": { "title": "Auto-hide", "type": "boolean", "default": false },
                    "height": { "title": "Height", "type": "integer", "default": 30 },
                },
            },
        },
    })
}

/// Returns a window on the Interface tab, told the schema, the settings'
/// interface settings being `interface` (as `settings.toml` says them).
fn window_on_tab(interface: &serde_json::Value) -> (OutputsApp<FakeLink>, FakeLink) {
    let mut read = reading(&json!({}));
    let said = InterfaceSettings::of(interface);
    read.settings.current_interface = said.clone();
    read.settings.general_interface = said;
    let (mut app, link) = window_of(read);
    link.to_tell
        .borrow_mut()
        .push_back(Update::Schema(schema()));
    app.tab = Tab::Interface;
    (app, link)
}

/// Picks `choice` from the list labeled `list` in `column`.
fn pick(harness: &mut Harness<'_>, column: Column, list: &str, choice: &str) {
    harness
        .get_all_by_role_and_label(Role::ComboBox, list)
        .nth(column.index())
        .unwrap_or_else(|| panic!("{list} in the {column:?} column"))
        .click();
    harness.run();
    harness.get_by_label(choice).click();
    harness.run();
}

/// Returns the edit that sets the setting at `text` to `value`.
fn set(text: &str, value: serde_json::Value) -> ConfigEdit {
    ConfigEdit::Set {
        path: key(text),
        value,
    }
}

#[test]
fn the_defaults_settings_are_shown_under_their_table_and_changed_at_once() {
    let (mut app, link) = window_on_tab(&json!({}));
    let mut harness = harness_of(&mut app);
    harness.get_by_label("Taskbar");
    let level = |role, label| {
        let tops: Vec<f32> = harness
            .get_all_by_role_and_label(role, label)
            .map(|control| control.rect().top())
            .collect();
        assert_eq!(tops.len(), 2, "{label}: a control in each column");
        assert_eq!(tops[0], tops[1], "{label} is level in both columns");
    };
    level(Role::ComboBox, "Edge");
    level(Role::CheckBox, "Auto-hide");
    assert!(
        harness.query_by_label("Height").is_none(),
        "not an interface setting"
    );
    pick(&mut harness, Column::Default, "Edge", "top");
    assert_eq!(edits_sent(&link), [set("taskbar.edge", json!("top"))]);
    harness
        .get_by_label("Reset all to vaht's built-in values")
        .scroll_to_me();
    harness.run();
    harness
        .get_by_label("Reset all to vaht's built-in values")
        .click();
    harness.run();
    assert_eq!(
        edits_sent(&link).len(),
        1 + KEYS.len() + 1,
        "every interface setting unset, and every scope's"
    );
}

#[test]
fn a_long_note_on_the_choice_made_stays_in_its_column() {
    let (mut app, _link) = window_on_tab(&json!({}));
    let mut harness = harness_of(&mut app);
    choose_output(&mut harness, "DP-2");
    let notes: Vec<_> = harness
        .get_all_by_label(BOTTOM_SAYS)
        .map(|note| note.rect())
        .collect();
    assert_eq!(notes.len(), 2, "a note in each column");
    assert!(
        notes[0].right() < notes[1].left(),
        "the Default's note ends before the output's begins: {notes:?}"
    );
}

#[test]
fn an_output_is_given_its_own_setting_starting_as_it_shows_it() {
    let (mut app, link) = window_on_tab(&json!({ "taskbar": { "edge": "top" } }));
    let mut harness = harness_of(&mut app);
    choose_output(&mut harness, "DP-2");
    harness.get_by_label("DP-2");
    assert_eq!(harness.get_all_by_label("Shows Default.").count(), 2);
    let own = harness
        .get_all_by_label("Own")
        .next()
        .expect("the Edge row's");
    let edge = harness
        .get_all_by_role_and_label(Role::ComboBox, "Edge")
        .nth(Column::Output.index())
        .expect("the output's Edge");
    assert!(
        own.rect().bottom() <= edge.rect().top(),
        "Own is above the control, not beside it"
    );
    own.click();
    harness.run();
    assert_eq!(
        edits_sent(&link),
        [set("interface.outputs.DP-2.taskbar.edge", json!("top"))]
    );
}

#[test]
fn an_outputs_own_setting_is_changed_and_unticking_own_takes_it_away() {
    let (mut app, link) = window_on_tab(&json!({
        "interface": { "outputs": { "DP-2": { "taskbar": { "edge": "top" } } } },
    }));
    let mut harness = harness_of(&mut app);
    choose_output(&mut harness, "DP-2");
    assert_eq!(
        harness.get_all_by_label("Shows Default.").count(),
        1,
        "auto-hide only"
    );
    pick(&mut harness, Column::Output, "Edge", "bottom");
    harness
        .get_all_by_label("Own")
        .next()
        .expect("the Edge row's")
        .click();
    harness.run();
    assert_eq!(
        edits_sent(&link),
        [
            set("interface.outputs.DP-2.taskbar.edge", json!("bottom")),
            ConfigEdit::Unset {
                path: key("interface.outputs.DP-2.taskbar.edge"),
            },
        ]
    );
}

#[test]
fn a_profile_not_in_use_keeps_its_interface_changes_until_it_is_saved() {
    let (mut app, link) = window_on_tab(&json!({}));
    let mut harness = harness_of(&mut app);
    choose(&mut harness, "single");
    harness
        .get_by_label("Give \"single\" its own interface settings")
        .click();
    harness.run();
    harness.get_by_label_contains("Profile \"single\" has its own interface settings");
    choose_output(&mut harness, "DP-2");
    harness
        .get_all_by_label("Own")
        .next()
        .expect("the Edge row's")
        .click();
    harness.run();
    pick(&mut harness, Column::Output, "Edge", "top");
    assert_eq!(edits_sent(&link), [], "kept by the window");
    harness.get_by_label("Not saved: interface");
    open_tab(&mut harness, "Profile");
    harness.get_by_label("DP-2: Taskbar: Edge: ");
    harness.get_by_label("Save to \"single\"").click();
    harness.run();
    let sent = link.sent.borrow();
    let Some(Command::Edit(edit)) = sent.last() else {
        panic!("a save: {sent:?}");
    };
    let ProfileEdit::Save { fields, .. } = &**edit else {
        panic!("a save: {sent:?}");
    };
    assert_eq!(
        fields.interface.as_deref().map(InterfaceSettings::to_value),
        Some(json!({ "outputs": { "DP-2": { "taskbar": { "edge": "top" } } } }))
    );
}

#[test]
fn a_profile_carrying_nothing_of_the_interface_says_so_and_can_carry_it() {
    let (mut app, _link) = window_on_tab(&json!({}));
    let mut harness = harness_of(&mut app);
    choose(&mut harness, "single");
    open_tab(&mut harness, "Profile");
    harness.get_by_label_contains("Not carried: the default interface settings are used");
    harness
        .get_by_label("Carry the interface settings shown")
        .click();
    harness.run();
    harness.get_by_label("Carried: each at its default.");
}
