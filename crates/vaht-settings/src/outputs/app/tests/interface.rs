//! The Interface tab: each interface setting's control, where a change
//! goes, and what the Profile tab says a profile carries.

use super::*;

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
                    "edge": { "title": "Edge", "enum": ["bottom", "top"], "default": "bottom" },
                    "auto_hide": { "title": "Auto-hide", "type": "boolean", "default": false },
                    "height": { "title": "Height", "type": "integer", "default": 30 },
                },
            },
        },
    })
}

/// Returns a window on the Interface tab, told the schema.
fn window_on_tab() -> (OutputsApp<FakeLink>, FakeLink) {
    let (mut app, link) = window_of(reading(&json!({})));
    link.to_tell
        .borrow_mut()
        .push_back(Update::Schema(schema()));
    app.tab = Tab::Interface;
    (app, link)
}

/// Picks `choice` from the list labeled `list`.
fn pick(harness: &mut Harness<'_>, list: &str, choice: &str) {
    harness
        .get_by_role_and_label(egui::accesskit::Role::ComboBox, list)
        .click();
    harness.run();
    harness.get_by_label(choice).click();
    harness.run();
}

#[test]
fn the_interface_settings_are_shown_under_their_table_and_changed_at_once() {
    let (mut app, link) = window_on_tab();
    let mut harness = harness_of(&mut app);
    harness.get_by_label("Taskbar");
    harness.get_by_label("Auto-hide");
    assert!(
        harness.query_by_label("Height").is_none(),
        "not an interface setting"
    );
    pick(&mut harness, "Edge", "top");
    assert_eq!(
        edits_sent(&link),
        [ConfigEdit::Set {
            path: key("taskbar.edge"),
            value: json!("top"),
        }]
    );
    harness.get_by_label("Reset all to defaults").click();
    harness.run();
    assert_eq!(
        edits_sent(&link).len(),
        1 + vaht_ipc::interface::KEYS.len(),
        "every interface setting unset"
    );
}

#[test]
fn a_profile_not_in_use_keeps_its_interface_changes_until_it_is_saved() {
    let (mut app, link) = window_on_tab();
    let mut harness = harness_of(&mut app);
    choose(&mut harness, "single");
    harness
        .get_by_label("Give \"single\" its own interface settings")
        .click();
    harness.run();
    harness.get_by_label_contains("Profile \"single\" has its own interface settings");
    pick(&mut harness, "Edge", "top");
    assert_eq!(edits_sent(&link), [], "kept by the window");
    harness.get_by_label("Not saved: interface");
    open_tab(&mut harness, "Profile");
    harness.get_by_label("Taskbar: Edge: ");
    harness.get_by_label("top");
    harness.get_by_label("Save to \"single\"").click();
    harness.run();
    let sent = link.sent.borrow();
    let Some(Command::Edit(ProfileEdit::Save { fields, .. })) = sent.last() else {
        panic!("a save: {sent:?}");
    };
    assert_eq!(
        fields
            .interface
            .as_deref()
            .map(vaht_ipc::InterfaceSettings::to_value),
        Some(json!({ "taskbar": { "edge": "top" } }))
    );
}

#[test]
fn a_profile_carrying_nothing_of_the_interface_says_so_and_can_carry_it() {
    let (mut app, _link) = window_on_tab();
    let mut harness = harness_of(&mut app);
    choose(&mut harness, "single");
    open_tab(&mut harness, "Profile");
    harness.get_by_label_contains("Not carried: the settings' interface settings are used");
    harness
        .get_by_label("Carry the interface settings shown")
        .click();
    harness.run();
    harness.get_by_label("Carried: each at its default.");
}
