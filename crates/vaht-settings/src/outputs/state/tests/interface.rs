//! The Interface tab: the interface variant each output shows, the one edited,
//! and what the Profile tab says a profile carries.

use vaht_ipc::interface::{TASKBAR_AUTO_HIDE, TASKBAR_EDGE};
use vaht_ipc::{Interface, InterfaceVariantEdit, UsesOfRemoved};
use vaht_settings_model::outputs::interface_variant_changes::InterfaceVariantChange;

use super::*;

/// Returns the schema of interface variants that have the settings `taskbar` of
/// the taskbar.
pub(super) fn schema_of(taskbar: &Value) -> Value {
    json!({
        "type": "object",
        "properties": {
            "interface_variants": {
                "type": "object",
                "additionalProperties": {
                    "type": "object",
                    "properties": {
                        "taskbar": {
                            "type": "object",
                            "title": "Taskbar",
                            "properties": taskbar,
                        },
                    },
                },
            },
        },
    })
}

/// Returns the schema of two interface settings of the taskbar.
fn schema() -> Value {
    schema_of(&json!({
        "edge": {
            "title": "Edge",
            "oneOf": [
                { "const": "bottom", "description": "The bottom." },
                { "const": "top", "description": "The top." },
                { "const": "left", "description": "The left." },
            ],
            "default": "bottom",
        },
        "auto_hide": { "title": "Auto-hide", "type": "boolean", "default": false },
    }))
}

/// Returns what vaht says where `interface` shows the interface variants
/// `variants`, as `settings.toml` says both.
pub(super) fn interface_reading(interface: &Value, variants: &Value) -> Reading {
    let mut read = reading(&json!({}));
    let shown: Interface =
        serde_json::from_value(interface.clone()).expect("the test's JSON has the type's shape");
    read.settings.current_interface = shown.clone();
    read.settings.general_interface = shown;
    read.settings.interface_variants.all =
        serde_json::from_value(variants.clone()).expect("the test's JSON has the type's shape");
    read
}

/// Returns the variants `compact`, and `dense` whose parent that is.
fn compact_and_dense() -> Value {
    json!({
        "compact": { "taskbar": { "edge": "top" } },
        "dense": { "parent": "compact", "taskbar": { "auto_hide": true } },
    })
}

/// Returns a window on the Interface tab, told the schema and that `interface`
/// shows [`compact_and_dense`].
fn window_on_tab(interface: &Value) -> (State, FakeLink) {
    let read = interface_reading(interface, &compact_and_dense());
    let (mut state, link) = window_told(read, [Update::Schema(schema())]);
    link.sent.borrow_mut().clear();
    act(&mut state, |state| state.show_tab(Tab::Interface));
    (state, link)
}

/// Returns the variant `name`.
fn named(name: &str) -> InterfaceVariantName {
    InterfaceVariantName::named(name)
}

/// Returns the variant edited.
fn edited(state: &State) -> InterfaceVariantName {
    state.edited_variant()
}

/// Returns the variant `scope` is assigned itself.
fn assigned(state: &State, scope: &Scope) -> Option<InterfaceVariantName> {
    match state.variant_choice(scope) {
        VariantChoice::Variant(variant) => Some(variant),
        VariantChoice::Wider => None,
        VariantChoice::New => panic!("no scope shows one not made yet"),
    }
}

/// Sets the Taskbar's Edge to `value` in the variant edited, as its control
/// does.
fn set_edge(state: &mut State, value: &str) {
    act(state, |state| {
        state.edit_interface_setting(&set("taskbar.edge", json!(value)));
    });
}

/// Returns the Edge of the Taskbar the variant edited has.
fn edge_shown(state: &State) -> Value {
    state
        .edited_interface()
        .at(TASKBAR_EDGE)
        .cloned()
        .expect("it has a default")
}

#[test]
fn the_settings_are_listed_under_their_table_as_the_variant_edited_has_them() {
    let (mut state, _link) = window_on_tab(&json!({ "variant": "dense" }));
    let rows: Vec<(String, String)> = state
        .interface_rows()
        .into_iter()
        .map(|row| (row.heading, row.title))
        .collect();
    let taskbar = |title: &str| ("Taskbar".to_owned(), title.to_owned());
    assert_eq!(rows, [taskbar("Edge"), taskbar("Auto-hide")]);
    let shown = state.edited_interface();
    assert_eq!(edge_shown(&state), "top", "its parent's");
    assert!(!shown.is_own(TASKBAR_EDGE));
    assert!(shown.is_own(TASKBAR_AUTO_HIDE));
    assert_eq!(shown.inherited(TASKBAR_AUTO_HIDE).as_deref(), Some("off"));
    act(&mut state, |state| {
        state.edit_variant(InterfaceVariantName::default());
    });
    let shown = state.edited_interface();
    assert_eq!(edge_shown(&state), "bottom", "as vaht comes");
    assert!(!shown.is_own(TASKBAR_EDGE));
    assert_eq!(shown.inherited(TASKBAR_EDGE), None);
    assert!(!state.can_reset_interface_variant());
}

#[test]
fn a_setting_is_changed_and_put_back_in_the_variant_edited() {
    let (mut state, link) = window_on_tab(&json!({ "variant": "dense" }));
    set_edge(&mut state, "left");
    act(&mut state, |state| {
        state.reset_interface_setting(TASKBAR_EDGE);
    });
    act(&mut state, |state| {
        state.change_variant::<InterfaceVariantName>(InterfaceVariantChange::Reset);
    });
    assert_eq!(
        edits_sent(&link),
        [
            set("interface_variants.dense.taskbar.edge", json!("left")),
            ConfigEdit::Unset {
                path: key("interface_variants.dense.taskbar.edge"),
            },
            ConfigEdit::Unset {
                path: key("interface_variants.dense.taskbar.auto_hide"),
            },
        ]
    );
}

#[test]
fn a_setting_shows_what_was_chosen_until_vaht_has_answered_it() {
    let (mut state, link) = window_on_tab(&json!({ "variant": "compact" }));
    let read_as = |edge: &str| {
        Update::Reading(Box::new(interface_reading(
            &json!({ "variant": "compact" }),
            &json!({ "compact": { "taskbar": { "edge": edge } } }),
        )))
    };
    set_edge(&mut state, "bottom");
    assert_eq!(edge_shown(&state), "bottom", "at once");
    set_edge(&mut state, "left");
    // Something else changed; neither is answered.
    link.tell(read_as("top"));
    act(&mut state, |_| {});
    assert_eq!(edge_shown(&state), "left");
    // The first is, which the second is newer than.
    link.tell(Update::SettingsAnswered);
    link.tell(read_as("bottom"));
    act(&mut state, |_| {});
    assert_eq!(edge_shown(&state), "left");
    // vaht refuses the second.
    link.tell(Update::SettingsAnswered);
    link.tell(Update::Refused("no".to_owned()));
    link.tell(read_as("bottom"));
    act(&mut state, |_| {});
    assert_eq!(edge_shown(&state), "bottom");
}

#[test]
fn changing_how_vaht_comes_asks_for_the_name_of_a_new_variant_with_the_change() {
    let (mut state, link) = window_on_tab(&json!({}));
    set_edge(&mut state, "bottom");
    assert_eq!(state.naming(), None, "it is so already");
    set_edge(&mut state, "left");
    assert_eq!(edits_sent(&link), [], "not until it has a name");
    assert_eq!(state.naming().map(Naming::name), Some("custom"));
    for (name, can) in [("compact", false), ("built-in", false), ("mine", true)] {
        act(&mut state, |state| state.type_name(name));
        assert_eq!(state.can_name(), can, "{name:?}");
    }
    act(&mut state, Outputs::finish_naming);
    assert_eq!(edited(&state), named("mine"));
    assert_eq!(assigned(&state, &everywhere()), Some(named("mine")));
    assert_eq!(edge_shown(&state), "left");
    assert_eq!(state.unsaved_list(), "interface, interface variants");
    assert_eq!(state.save_label(), "Save defaults and interface variants");
}

#[test]
fn an_output_is_assigned_a_variant_until_it_is_as_the_default_again() {
    let (mut state, link) = window_on_tab(&json!({ "variant": "compact" }));
    let own = on_output("DP-2");
    act(&mut state, |state| {
        state.choose_variant(&own, &VariantChoice::Variant(named("dense")));
    });
    assert_eq!(assigned(&state, &own), Some(named("dense")));
    act(&mut state, |state| {
        state.choose_variant::<InterfaceVariantName>(&own, &VariantChoice::Wider);
    });
    assert_eq!(assigned(&state, &own), None);
    assert_eq!(
        edits_sent(&link),
        [
            set("interface.outputs.DP-2.variant", json!("dense")),
            ConfigEdit::Unset {
                path: key("interface.outputs.DP-2.variant"),
            },
        ]
    );
}

#[test]
fn every_variant_is_offered_the_built_in_one_first() {
    let (state, _link) = window_on_tab(&json!({}));
    let offered = state.variants_offered::<InterfaceVariantName>(&on_output("DP-2"));
    let titles: Vec<String> = offered.into_iter().map(|offered| offered.title).collect();
    assert_eq!(
        titles,
        [
            "Same as Default",
            InterfaceVariantName::default().title(),
            "compact",
            "dense",
            "New variant…",
        ]
    );
}

#[test]
fn a_variant_is_renamed_and_deleted_with_its_uses_given_its_parent() {
    let (mut state, link) = window_on_tab(&json!({ "variant": "compact" }));
    let uses = state.uses_of_edited::<InterfaceVariantName>();
    assert_eq!(uses.sentence(), "Used by Default. Parent of dense.");
    act(
        &mut state,
        Outputs::start_rename_variant::<InterfaceVariantName>,
    );
    act(&mut state, |state| state.type_name("small"));
    act(&mut state, Outputs::finish_naming);
    act(&mut state, |state| {
        state.delete_variant(&named("compact"), &uses);
    });
    assert_eq!(
        *link.sent.borrow(),
        [
            Command::EditInterfaceVariant(InterfaceVariantEdit::Rename {
                from: named("compact"),
                to: named("small"),
            }),
            Command::EditInterfaceVariant(InterfaceVariantEdit::Remove {
                name: named("compact"),
                uses: UsesOfRemoved::UseParent,
            }),
        ]
    );
}

#[test]
fn absorbing_the_parent_says_what_comes_of_it_and_then_makes_it_the_variants_own() {
    let (mut state, link) = window_on_tab(&json!({ "variant": "dense" }));
    let asked = state
        .absorbing_asked::<InterfaceVariantName>()
        .expect("its parent is not the built-in one");
    assert_eq!(asked.headline, "Have dense absorb its parent, compact?");
    let built_in = InterfaceVariantName::default();
    assert_eq!(
        asked.consequence,
        format!(
            "dense stays the same. What it has from compact becomes its own: Taskbar: Edge. Its \
             parent is then {}, so later changes to compact no longer reach it. compact is not \
             changed. Revert undoes this until it is saved.",
            built_in.title()
        )
    );
    act(&mut state, Outputs::absorb_parent::<InterfaceVariantName>);
    assert_eq!(state.parent_of_edited(), Some(built_in));
    assert_eq!(edge_shown(&state), "top");
    assert!(state.edited_interface().is_own(TASKBAR_EDGE));
    assert_eq!(
        edits_sent(&link),
        [set(
            "interface_variants.dense",
            json!({ "taskbar": { "edge": "top", "auto_hide": true } }),
        )]
    );
    assert_eq!(
        state.absorbing_asked::<InterfaceVariantName>(),
        None,
        "nothing is left to absorb"
    );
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
    act(&mut state, |state| {
        state.assign_variant(&on_output("DP-2"), Some(&named("dense")));
    });
    assert_eq!(edits_sent(&link), [], "kept by the window");
    assert_eq!(state.unsaved_list(), "interface");
    let lines = state
        .carried(Part::Interface)
        .expect("the test's change is carried");
    assert!(lines.iter().any(|line| line.title == "DP-2"), "{lines:?}");
    act(&mut state, Outputs::save);
    let (_, fields) = saved_fields(&link);
    assert_eq!(
        serde_json::to_value(fields.interface).expect("it is written as JSON"),
        json!({ "outputs": { "DP-2": { "variant": "dense" } } })
    );
}

#[test]
fn an_output_with_an_interface_variant_of_its_own_is_marked_in_the_picture() {
    let (state, _link) = window_on_tab(&json!({
        "outputs": { "DP-2": { "variant": "compact" } },
    }));
    let has_own: Vec<bool> = state.faces().into_iter().map(|face| face.has_own).collect();
    assert_eq!(has_own, [false, true]);
}
