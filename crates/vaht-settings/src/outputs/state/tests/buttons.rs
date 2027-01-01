//! The taskbar buttons of the Interface tab: those of the user's own,
//! added, changed and removed, with the menus they can open.

use super::interface::{interface_reading, schema_of};
use super::*;

/// Returns the schema of the taskbar's widgets, which the buttons are
/// listed among.
fn schema() -> Value {
    schema_of(&json!({
        "widgets": {
            "title": "Widgets",
            "type": "array",
            "items": { "type": "string" },
            "default": ["workspace-name", "clock"],
        },
    }))
}

/// Returns a window on the Interface tab of a vaht that has the button `menu`.
///
/// It also has the menus root, window and games.
fn window_with_a_button() -> (State, FakeLink) {
    window_with_a_button_listed_by(
        &json!({ "variant": "mine" }),
        &json!({ "mine": { "taskbar": { "widgets": ["button:menu", "clock"] } } }),
    )
}

/// Returns a window as [`window_with_a_button`], whose vaht shows `interface`,
/// of the interface variants `variants`.
fn window_with_a_button_listed_by(interface: &Value, variants: &Value) -> (State, FakeLink) {
    let mut read = interface_reading(interface, variants);
    read.buttons = BTreeMap::from([(
        "menu".to_owned(),
        json!({ "label": "Menu", "clicks": { "Left": "root-menu" } }),
    )]);
    read.menus = ["root", "window", "games"].map(str::to_owned).to_vec();
    let (mut state, link) = window_told(read, [Update::Schema(schema())]);
    link.sent.borrow_mut().clear();
    act(&mut state, |state| state.show_tab(Tab::Interface));
    (state, link)
}

/// Returns where the click titled `title` is among the button's.
fn click(state: &State, title: &str) -> usize {
    state
        .button()
        .and_then(|editing| {
            editing
                .draft
                .clicks
                .iter()
                .position(|click| click.title == title)
        })
        .unwrap_or_else(|| panic!("{title}"))
}

fn path(text: &str) -> ConfigPath {
    ConfigPath::parse(text).expect("the test's key is well-formed")
}

#[test]
fn a_new_button_is_made_with_a_menu_for_a_click_and_put_on_the_taskbar() {
    let (mut state, link) = window_with_a_button();
    let words: Vec<String> = state
        .button_rows()
        .into_iter()
        .map(|row| row.words)
        .collect();
    assert_eq!(words, ["menu: Menu"]);
    act(&mut state, |state| state.open_button(None));
    act(&mut state, |state| {
        state.edit_button(|draft| {
            draft.name = "games".to_owned();
            draft.label = "Games".to_owned();
        });
    });
    let left = click(&state, "Left button");
    let games = state
        .menu_openers()
        .into_iter()
        .find(|opener| opener.menu == "games")
        .expect("the games menu");
    act(&mut state, |state| state.open_menu_on(left, &games));
    act(&mut state, |state| state.act_on_button(ButtonAsked::Apply));
    assert_eq!(
        edits_sent(&link),
        [
            ConfigEdit::Set {
                path: path("taskbar.buttons.games"),
                value: json!({ "label": "Games", "clicks": { "Left": "custom-menu games" } }),
            },
            ConfigEdit::Set {
                path: path("interface_variants.mine.taskbar.widgets"),
                value: json!(["button:games", "button:menu", "clock"]),
            },
        ]
    );
}

#[test]
fn the_menus_of_vahts_own_actions_are_opened_by_them() {
    let (state, _link) = window_with_a_button();
    let commands: Vec<String> = state
        .menu_openers()
        .into_iter()
        .map(|opener| opener.command)
        .collect();
    assert_eq!(commands, ["root-menu", "window-menu", "custom-menu games"]);
}

#[test]
fn a_button_is_removed_and_taken_off_the_taskbar_with_it() {
    let (mut state, link) = window_with_a_button();
    act(&mut state, |state| state.open_button(Some("menu")));
    assert_eq!(state.removal_label(), Some("Remove button"));
    act(&mut state, |state| state.act_on_button(ButtonAsked::Remove));
    assert_eq!(
        edits_sent(&link),
        [
            ConfigEdit::Unset {
                path: path("taskbar.buttons.menu"),
            },
            ConfigEdit::Set {
                path: path("interface_variants.mine.taskbar.widgets"),
                value: json!(["clock"]),
            },
        ]
    );
}

#[test]
fn a_button_without_a_face_or_a_click_is_explained_and_nothing_is_sent() {
    let (mut state, link) = window_with_a_button();
    act(&mut state, |state| state.open_button(None));
    act(&mut state, |state| {
        state.edit_button(|draft| draft.name = "empty".to_owned());
    });
    act(&mut state, |state| state.act_on_button(ButtonAsked::Apply));
    assert_eq!(
        state
            .button()
            .and_then(|editing| editing.problem.as_deref()),
        Some("give the button a label or an icon")
    );
    assert_eq!(edits_sent(&link), []);
}

#[test]
fn what_vaht_refuses_stays_in_the_editor_with_the_reason() {
    let (mut state, link) = window_with_a_button();
    act(&mut state, |state| state.open_button(Some("menu")));
    act(&mut state, |state| state.act_on_button(ButtonAsked::Apply));
    link.tell(Update::Refused("no such menu".to_owned()));
    act(&mut state, |_| {});
    let editing = state.button().expect("still open");
    assert_eq!(editing.problem.as_deref(), Some("no such menu"));
    assert!(!editing.is_sent, "it can be applied again");
}

#[test]
fn cancel_leaves_the_button_as_it_was() {
    let (mut state, link) = window_with_a_button();
    act(&mut state, |state| state.open_button(Some("menu")));
    act(&mut state, |state| {
        state.edit_button(|draft| draft.label = "Other".to_owned());
    });
    act(&mut state, |state| state.act_on_button(ButtonAsked::Cancel));
    assert_eq!(state.button(), None);
    assert_eq!(edits_sent(&link), []);
}

#[test]
fn a_reshaped_command_has_its_fields_made_anew_and_a_new_editing_too() {
    let (mut state, _link) = window_with_a_button();
    act(&mut state, |state| state.open_button(Some("menu")));
    let first = state
        .button()
        .map(|editing| (editing.number, editing.shape));
    act(&mut state, |state| state.reshape_click(0, |_| {}));
    let reshaped = state
        .button()
        .map(|editing| (editing.number, editing.shape));
    act(&mut state, |state| state.open_button(None));
    let other = state.button().map(|editing| editing.number);
    assert_eq!(
        first.map(|(number, _)| number),
        reshaped.map(|(number, _)| number)
    );
    assert_ne!(first, reshaped);
    assert_ne!(first.map(|(number, _)| number), other);
}

/// Returns a window whose vaht describes the button `root-menu` itself, as
/// the settings say it if `changed`.
fn window_with_the_built_in_button(changed: bool) -> (State, FakeLink) {
    let built_in = json!({ "label": "vaht", "clicks": { "Left": "root-menu" } });
    let mut read = interface_reading(
        &json!({ "variant": "mine" }),
        &json!({ "mine": { "taskbar": { "widgets": ["button:root-menu", "clock"] } } }),
    );
    let mine = json!({ "icon": "start-here", "clicks": { "Left": "root-menu" } });
    read.buttons = BTreeMap::from([(
        "root-menu".to_owned(),
        if changed { mine } else { built_in.clone() },
    )]);
    read.built_in_buttons = BTreeMap::from([("root-menu".to_owned(), built_in)]);
    let (state, link) = window_told(read, [Update::Schema(schema())]);
    link.sent.borrow_mut().clear();
    (state, link)
}

#[test]
fn the_button_vaht_describes_is_marked_until_changed_and_has_nothing_to_put_back() {
    let (mut state, _link) = window_with_the_built_in_button(false);
    let words: Vec<String> = state
        .button_rows()
        .into_iter()
        .map(|row| row.words)
        .collect();
    assert_eq!(words, ["root-menu: vaht (built in)"]);
    act(&mut state, |state| state.open_button(Some("root-menu")));
    assert_eq!(state.removal_label(), None);
}

#[test]
fn a_changed_button_vaht_describes_is_put_back_by_leaving_the_settings_own_out() {
    let (mut state, link) = window_with_the_built_in_button(true);
    let words: Vec<String> = state
        .button_rows()
        .into_iter()
        .map(|row| row.words)
        .collect();
    assert_eq!(words, ["root-menu (changed)"]);
    act(&mut state, |state| state.open_button(Some("root-menu")));
    assert_eq!(state.removal_label(), Some("Put back how vaht has it"));
    act(&mut state, |state| state.act_on_button(ButtonAsked::Remove));
    assert_eq!(
        edits_sent(&link),
        [ConfigEdit::Unset {
            path: path("taskbar.buttons.root-menu"),
        }]
    );
}

#[test]
fn a_button_shown_on_the_built_in_variants_taskbar_asks_for_the_name_of_a_new_one() {
    let (mut state, link) = window_with_a_button_listed_by(&json!({}), &json!({}));
    act(&mut state, |state| state.open_button(Some("menu")));
    act(&mut state, |state| {
        state.edit_button(|draft| draft.is_shown = true);
    });
    act(&mut state, |state| state.act_on_button(ButtonAsked::Apply));
    assert_eq!(
        edits_sent(&link).len(),
        1,
        "the button's own, and no variant's yet"
    );
    act(&mut state, |state| state.type_name("mine"));
    act(&mut state, Outputs::finish_naming);
    assert_eq!(
        edits_sent(&link).get(1..),
        Some(
            [
                set("interface_variants.mine", json!({})),
                set(
                    "interface_variants.mine.taskbar.widgets",
                    json!(["button:menu", "workspace-name", "clock"]),
                ),
                set("interface.variant", json!("mine")),
            ]
            .as_slice()
        )
    );
}

#[test]
fn a_button_renamed_or_removed_is_so_in_every_variant_that_lists_it() {
    let variants = json!({
        "mine": { "taskbar": { "widgets": ["button:menu", "clock"] } },
        "child": { "parent": "mine" },
        "other": { "taskbar": { "widgets": ["clock", "button:menu"] } },
        "without": { "taskbar": { "widgets": ["clock"] } },
    });
    let widgets_of = |variant: &str| format!("interface_variants.{variant}.taskbar.widgets");
    let opened = |shown: &str| {
        let (mut state, link) =
            window_with_a_button_listed_by(&json!({ "variant": shown }), &variants);
        act(&mut state, |state| state.open_button(Some("menu")));
        (state, link)
    };
    let (mut state, link) = opened("mine");
    act(&mut state, |state| {
        state.edit_button(|draft| draft.name = "start".to_owned());
    });
    act(&mut state, |state| state.act_on_button(ButtonAsked::Apply));
    assert_eq!(
        edits_sent(&link).get(2..),
        Some(
            [
                set(&widgets_of("other"), json!(["clock", "button:start"])),
                set(&widgets_of("mine"), json!(["button:start", "clock"])),
            ]
            .as_slice()
        )
    );
    let (mut state, link) = opened("child");
    act(&mut state, |state| state.act_on_button(ButtonAsked::Remove));
    assert_eq!(
        edits_sent(&link).get(1..),
        Some(
            [
                set(&widgets_of("mine"), json!(["clock"])),
                set(&widgets_of("other"), json!(["clock"])),
            ]
            .as_slice()
        ),
        "the one edited has its parent's"
    );
}
