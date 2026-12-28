//! The Interface tab: each interface setting for the Default and the
//! selected output, where a change goes, and what the Profile tab says a
//! profile carries.

use vaht_ipc::InterfaceSettings;
use vaht_ipc::interface::KEYS;

use super::*;
use crate::outputs::state::interface::InterfaceCell;

/// Returns the schema of two interface settings of the taskbar and one
/// other setting.
fn schema() -> Value {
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
                            { "const": "bottom", "description": "The bottom." },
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
fn window_on_tab(interface: &Value) -> (State, FakeLink) {
    let mut read = reading(&json!({}));
    let said = InterfaceSettings::of(interface);
    read.settings.current_interface = said.clone();
    read.settings.general_interface = said;
    let (mut state, link) = window_told(read, [Update::Schema(schema())]);
    link.sent.borrow_mut().clear();
    act(&mut state, |state| state.show_tab(Tab::Interface));
    (state, link)
}

/// Returns the interface setting `title` of the Taskbar.
fn row(state: &State, title: &str) -> InterfaceRow {
    state
        .interface_rows()
        .into_iter()
        .find(|row| row.title == title)
        .unwrap_or_else(|| panic!("{title}"))
}

/// Sets the Taskbar's Edge to `value` in `scope`'s column, as its control
/// does.
fn set_edge(state: &mut State, scope: &Scope, value: &str) {
    let edge = row(state, "Edge").settings.remove(0);
    let scoped = Outputs::<FakeLink>::scoped_setting(scope, &edge).expect("a path");
    act(state, |state| {
        state.edit_interface(vec![ConfigEdit::Set {
            path: scoped.path,
            value: json!(value),
        }]);
    });
}

#[test]
fn the_defaults_settings_are_listed_under_their_table_and_changed_at_once() {
    let (mut state, link) = window_on_tab(&json!({}));
    let rows: Vec<(String, String)> = state
        .interface_rows()
        .into_iter()
        .map(|row| (row.heading, row.title))
        .collect();
    assert!(rows.contains(&("Taskbar".to_owned(), "Edge".to_owned())));
    assert!(rows.contains(&("Taskbar".to_owned(), "Auto-hide".to_owned())));
    assert!(
        !rows.iter().any(|(_, title)| title == "Height"),
        "not an interface setting"
    );
    set_edge(&mut state, &everywhere(), "top");
    assert_eq!(edits_sent(&link), [set("taskbar.edge", json!("top"))]);
    act(&mut state, Outputs::reset_interface);
    assert_eq!(
        edits_sent(&link).len(),
        1 + KEYS.len() + 1,
        "every interface setting unset, and every scope's"
    );
}

/// Returns the Edge of the Taskbar that `scope`'s column shows.
fn edge_shown(state: &State, scope: &Scope) -> Value {
    let edge = row(state, "Edge").settings.remove(0);
    state
        .interface_value(scope, &edge)
        .0
        .expect("it has a default")
}

/// Returns what vaht says when the settings' interface settings are
/// `interface`.
fn read_as(interface: &Value) -> Update {
    let mut read = reading(&json!({}));
    let said = InterfaceSettings::of(interface);
    read.settings.current_interface = said.clone();
    read.settings.general_interface = said;
    Update::Reading(Box::new(read))
}

#[test]
fn a_setting_shows_what_was_chosen_until_vaht_has_answered_it() {
    let (mut state, link) = window_on_tab(&json!({}));
    set_edge(&mut state, &everywhere(), "top");
    assert_eq!(edge_shown(&state, &everywhere()), "top", "at once");
    set_edge(&mut state, &everywhere(), "left");
    // Something else changed; neither is answered.
    link.tell(read_as(&json!({})));
    act(&mut state, |_| {});
    assert_eq!(edge_shown(&state, &everywhere()), "left");
    // The first is, which the second is newer than.
    link.tell(Update::SettingsAnswered);
    link.tell(read_as(&json!({ "taskbar": { "edge": "top" } })));
    act(&mut state, |_| {});
    assert_eq!(edge_shown(&state, &everywhere()), "left");
    // vaht refuses the second.
    link.tell(Update::SettingsAnswered);
    link.tell(Update::Refused("no".to_owned()));
    link.tell(read_as(&json!({ "taskbar": { "edge": "top" } })));
    act(&mut state, |_| {});
    assert_eq!(edge_shown(&state, &everywhere()), "top");
}

#[test]
fn a_setting_shows_its_default_until_it_is_said() {
    let (state, _link) = window_on_tab(&json!({ "taskbar": { "edge": "top" } }));
    let [edge] = row(&state, "Edge")
        .settings
        .try_into()
        .expect("one setting");
    let [hide] = row(&state, "Auto-hide")
        .settings
        .try_into()
        .expect("one setting");
    assert_eq!(
        state.interface_value(&everywhere(), &edge),
        (Some(json!("top")), false)
    );
    assert_eq!(
        state.interface_value(&everywhere(), &hide),
        (Some(json!(false)), true)
    );
}

#[test]
fn an_output_is_given_its_own_setting_starting_as_it_shows_it() {
    let (mut state, link) = window_on_tab(&json!({ "taskbar": { "edge": "top" } }));
    act(&mut state, |state| state.select_output("DP-2"));
    let edge = row(&state, "Edge").key;
    let cell = state.interface_cell(&on_output("DP-2"), edge);
    assert_eq!(
        cell,
        InterfaceCell {
            is_own: false,
            from: everywhere(),
        }
    );
    act(&mut state, |state| {
        state.set_interface_own(&on_output("DP-2"), edge, true);
    });
    assert_eq!(
        edits_sent(&link),
        [set("interface.outputs.DP-2.taskbar.edge", json!("top"))]
    );
}

#[test]
fn an_outputs_own_setting_is_changed_and_unticking_own_takes_it_away() {
    let (mut state, link) = window_on_tab(&json!({
        "interface": { "outputs": { "DP-2": { "taskbar": { "edge": "top" } } } },
    }));
    act(&mut state, |state| state.select_output("DP-2"));
    let edge = row(&state, "Edge").key;
    let hide = row(&state, "Auto-hide").key;
    assert!(state.interface_cell(&on_output("DP-2"), edge).is_own);
    assert!(!state.interface_cell(&on_output("DP-2"), hide).is_own);
    set_edge(&mut state, &on_output("DP-2"), "bottom");
    act(&mut state, |state| {
        state.set_interface_own(&on_output("DP-2"), edge, false);
    });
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
fn the_default_column_has_no_own_to_take_away() {
    let (mut state, link) = window_on_tab(&json!({}));
    let edge = row(&state, "Edge").key;
    act(&mut state, |state| {
        state.set_interface_own(&everywhere(), edge, false);
    });
    assert_eq!(edits_sent(&link), []);
}

#[test]
fn a_profile_not_in_use_keeps_its_interface_changes_until_it_is_saved() {
    let (mut state, link) = window_on_tab(&json!({}));
    act(&mut state, |state| state.choose_profile(Some("single")));
    assert_eq!(
        state.target(Part::Interface),
        Target::Shared("single".to_owned())
    );
    act(&mut state, |state| state.set_carried(Part::Interface, true));
    assert_eq!(
        state.target(Part::Interface),
        Target::Profile("single".to_owned())
    );
    act(&mut state, |state| state.select_output("DP-2"));
    let edge = row(&state, "Edge").key;
    act(&mut state, |state| {
        state.set_interface_own(&on_output("DP-2"), edge, true);
    });
    set_edge(&mut state, &on_output("DP-2"), "top");
    assert_eq!(edits_sent(&link), [], "kept by the window");
    assert_eq!(state.unsaved_list(), "interface");
    let lines = state
        .carried(Part::Interface)
        .expect("the test's change is carried");
    assert!(
        lines.iter().any(|line| line.title == "DP-2: Taskbar: Edge"),
        "{lines:?}"
    );
    act(&mut state, Outputs::save);
    let (_, fields) = saved_fields(&link);
    assert_eq!(
        fields.interface.as_deref().map(InterfaceSettings::to_value),
        Some(json!({ "outputs": { "DP-2": { "taskbar": { "edge": "top" } } } }))
    );
}

#[test]
fn a_profile_carrying_nothing_of_the_interface_can_carry_it() {
    let (mut state, _link) = window_on_tab(&json!({}));
    act(&mut state, |state| state.choose_profile(Some("single")));
    assert_eq!(state.carried(Part::Interface), None);
    act(&mut state, |state| state.set_carried(Part::Interface, true));
    assert_eq!(
        state.carried(Part::Interface),
        Some(Vec::new()),
        "each at its default"
    );
}

#[test]
fn an_output_with_its_own_interface_setting_is_marked_in_the_picture() {
    let (state, _link) = window_on_tab(&json!({
        "interface": { "outputs": { "DP-2": { "taskbar": { "edge": "top" } } } },
    }));
    let has_own: Vec<bool> = state.faces().into_iter().map(|face| face.has_own).collect();
    assert_eq!(has_own, [false, true]);
}
