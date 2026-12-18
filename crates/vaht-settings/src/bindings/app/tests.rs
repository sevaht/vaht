use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use serde_json::json;
use vaht_ipc::{Binding, BindingList, MouseContext};

use super::*;

/// A line to a pretend vaht.
#[derive(Debug, Clone, Default)]
struct FakeLink {
    /// What the window sent.
    sent: Rc<RefCell<Vec<Command>>>,
    /// What it is to be told.
    updates: Rc<RefCell<VecDeque<Update>>>,
}

impl FakeLink {
    fn tell(&self, update: Update) {
        self.updates.borrow_mut().push_back(update);
    }

    /// Returns the edits sent, taking everything sent.
    fn edits(&self) -> Vec<BindingEdit> {
        self.sent
            .take()
            .into_iter()
            .flat_map(|command| match command {
                Command::Edit(edits) => edits,
                Command::Reload
                | Command::Save
                | Command::Revert
                | Command::Record
                | Command::Complete(_) => Vec::new(),
            })
            .collect()
    }
}

impl Link for FakeLink {
    fn send(&self, command: Command) {
        self.sent.borrow_mut().push(command);
    }

    fn receive(&self) -> Option<Update> {
        self.updates.borrow_mut().pop_front()
    }
}

/// Returns a reading of two keys and a desktop button.
fn reading(is_changed: bool) -> Update {
    let binding = |trigger: &str, command: &str| Binding {
        trigger: trigger.to_owned(),
        command: json!(command),
    };
    Update::Reading {
        tables: vec![
            BindingList {
                table: BindingTable::Keys,
                bindings: vec![binding("Super+T", "exec kitty"), binding("Alt+F4", "close")],
            },
            BindingList {
                table: BindingTable::Mouse(MouseContext::Desktop),
                bindings: vec![binding("Right", "root-menu")],
            },
            BindingList {
                table: BindingTable::Switches,
                bindings: Vec::new(),
            },
            BindingList {
                table: BindingTable::Modifiers,
                bindings: Vec::new(),
            },
        ],
        popups: std::collections::BTreeMap::default(),
        is_changed,
        problems: Vec::new(),
    }
}

/// Returns a window that has read the bindings, and its line.
fn window() -> (BindingsApp<FakeLink>, FakeLink) {
    let link = FakeLink::default();
    link.tell(reading(false));
    (BindingsApp::new(link.clone()), link)
}

fn harness_of(app: &mut BindingsApp<FakeLink>) -> Harness<'_> {
    let mut harness = Harness::builder()
        .with_size(WINDOW_SIZE)
        .build_ui(|ui| app.show(ui));
    harness.run();
    harness
}

fn click(harness: &mut Harness<'_>, label: &str) {
    harness.get_by_label(label).click();
    harness.run();
}

/// Types `text` over what the field `label` holds.
fn retype(harness: &mut Harness<'_>, label: &str, text: &str) {
    let field = harness.get_by_role_and_label(egui::accesskit::Role::TextInput, label);
    field.focus();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness
        .get_by_role_and_label(egui::accesskit::Role::TextInput, label)
        .type_text(text);
    harness.run();
}

#[test]
fn a_binding_picked_is_changed_and_its_editor_closes_once_vaht_has_it() {
    let (mut app, link) = window();
    let mut harness = harness_of(&mut app);
    click(&mut harness, "Alt+F4");
    retype(&mut harness, "Do:", "kill");
    click(&mut harness, "Apply");
    assert_eq!(
        link.edits(),
        [BindingEdit::Set {
            table: BindingTable::Keys,
            trigger: "Alt+F4".to_owned(),
            command: json!("kill"),
        }]
    );
    link.tell(Update::Edited);
    harness.run();
    assert!(harness.query_by_label("Apply").is_none());
}

#[test]
fn what_vaht_refuses_stays_in_the_editor_with_the_reason() {
    let (mut app, link) = window();
    let mut harness = harness_of(&mut app);
    click(&mut harness, "Alt+F4");
    click(&mut harness, "Apply");
    link.tell(Update::Refused("`nope` is not an action".to_owned()));
    harness.run();
    harness.get_by_label("`nope` is not an action");
    harness.get_by_label("Apply");
}

#[test]
fn a_recorded_chord_fills_the_field_that_asked() {
    let (mut app, link) = window();
    let mut harness = harness_of(&mut app);
    click(&mut harness, "Add to Keys");
    click(&mut harness, "Record");
    assert!(link.sent.borrow().contains(&Command::Record));
    link.tell(Update::Recorded(Some("Super+Left".to_owned())));
    harness.run();
    retype(&mut harness, "Do:", "show-desktop");
    click(&mut harness, "Apply");
    assert_eq!(
        link.edits(),
        [BindingEdit::Set {
            table: BindingTable::Keys,
            trigger: "Super+Left".to_owned(),
            command: json!("show-desktop"),
        }]
    );
}

#[test]
fn a_mouse_binding_is_made_from_its_boxes() {
    let (mut app, link) = window();
    let mut harness = harness_of(&mut app);
    click(&mut harness, "Mouse");
    click(&mut harness, "Add to Desktop");
    click(&mut harness, "Super");
    retype(&mut harness, "Do:", "root-menu");
    click(&mut harness, "Apply");
    assert_eq!(
        link.edits(),
        [BindingEdit::Set {
            table: BindingTable::Mouse(MouseContext::Desktop),
            trigger: "Super+Left".to_owned(),
            command: json!("root-menu"),
        }]
    );
}

#[test]
fn a_completion_offered_is_put_in_the_command() {
    let (mut app, link) = window();
    let mut harness = harness_of(&mut app);
    click(&mut harness, "Alt+F4");
    retype(&mut harness, "Do:", "work");
    assert!(
        link.sent
            .borrow()
            .contains(&Command::Complete("work".to_owned()))
    );
    link.tell(Update::Completions {
        line: "work".to_owned(),
        names: vec!["workspace".to_owned()],
    });
    harness.run();
    click(&mut harness, "workspace");
    click(&mut harness, "Apply");
    assert!(matches!(
        link.edits().as_slice(),
        [BindingEdit::Set { command, .. }] if *command == json!("workspace")
    ));
}

#[test]
fn a_key_mode_is_added_by_name() {
    let (mut app, link) = window();
    let mut harness = harness_of(&mut app);
    click(&mut harness, "Key modes");
    retype(&mut harness, "New key mode:", "resize");
    click(&mut harness, "Add key mode");
    assert_eq!(
        link.edits(),
        [BindingEdit::AddMode {
            mode: "resize".to_owned()
        }]
    );
}

/// Returns a window that has read a key mode `power` with one key, whose
/// popup is titled "Power".
fn window_with_a_mode() -> (BindingsApp<FakeLink>, FakeLink) {
    let link = FakeLink::default();
    let Update::Reading {
        mut tables,
        is_changed,
        problems,
        ..
    } = reading(false)
    else {
        unreachable!("a reading");
    };
    tables.push(BindingList {
        table: BindingTable::KeyMode("power".to_owned()),
        bindings: vec![Binding {
            trigger: "L".to_owned(),
            command: json!("exec loginctl lock-session"),
        }],
    });
    link.tell(Update::Reading {
        tables,
        popups: [(
            "power".to_owned(),
            KeyModePopup {
                title: Some("Power".to_owned()),
                ..KeyModePopup::default()
            },
        )]
        .into(),
        is_changed,
        problems,
    });
    (BindingsApp::new(link.clone()), link)
}

#[test]
fn a_key_modes_popup_title_is_changed_where_the_mode_is_listed() {
    let (mut app, link) = window_with_a_mode();
    let mut harness = harness_of(&mut app);
    click(&mut harness, "Key modes");
    retype(&mut harness, "Popup title:", "Shut down");
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert_eq!(
        link.edits(),
        [BindingEdit::SetPopup {
            mode: "power".to_owned(),
            popup: KeyModePopup {
                title: Some("Shut down".to_owned()),
                ..KeyModePopup::default()
            },
        }]
    );
}

#[test]
fn when_a_popup_shows_is_chosen_from_a_list() {
    let (mut app, link) = window_with_a_mode();
    let mut harness = harness_of(&mut app);
    click(&mut harness, "Key modes");
    harness
        .get_by_role_and_label(egui::accesskit::Role::ComboBox, "Show popup")
        .click();
    harness.run();
    click(&mut harness, "Never");
    assert_eq!(
        link.edits(),
        [BindingEdit::SetPopup {
            mode: "power".to_owned(),
            popup: KeyModePopup {
                title: Some("Power".to_owned()),
                show: Some(PopupShow::Never),
                ..KeyModePopup::default()
            },
        }]
    );
}

#[test]
fn a_keys_popup_label_is_typed_with_the_binding() {
    let (mut app, link) = window_with_a_mode();
    let mut harness = harness_of(&mut app);
    click(&mut harness, "Key modes");
    click(&mut harness, "L");
    retype(&mut harness, "Popup label:", "Lock the screen");
    click(&mut harness, "Apply");
    let edits = link.edits();
    let Some(BindingEdit::SetPopup { popup, .. }) = edits.last() else {
        panic!("the popup is set last: {edits:?}");
    };
    assert_eq!(popup.labels["L"], "Lock the screen");
    assert_eq!(popup.title.as_deref(), Some("Power"));
}

#[test]
fn a_template_is_picked_and_added_in_one_request_and_the_window_closes_when_vaht_has_it() {
    let (mut app, link) = window();
    let mut harness = harness_of(&mut app);
    click(&mut harness, "Key modes");
    click(&mut harness, "Add from a template…");
    click(&mut harness, "Power");
    click(&mut harness, "Add");
    let edits = link.edits();
    assert!(
        matches!(edits.first(), Some(BindingEdit::AddMode { mode }) if mode == "power"),
        "{edits:?}"
    );
    assert!(
        matches!(
            edits.last(),
            Some(BindingEdit::Set {
                table: BindingTable::Keys,
                trigger,
                ..
            }) if trigger == "Super+End"
        ),
        "{edits:?}"
    );
    link.tell(Update::Edited);
    harness.run();
    assert!(
        harness.query_by_label("Add").is_none(),
        "the window is closed"
    );
}

#[test]
fn a_template_whose_name_is_taken_is_suggested_another_and_a_refusal_is_shown() {
    let (mut app, link) = window_with_a_mode();
    let mut harness = harness_of(&mut app);
    click(&mut harness, "Key modes");
    click(&mut harness, "Add from a template…");
    click(&mut harness, "Power");
    click(&mut harness, "Add");
    let edits = link.edits();
    assert!(
        matches!(edits.first(), Some(BindingEdit::AddMode { mode }) if mode == "power-2"),
        "{edits:?}"
    );
    link.tell(Update::Refused("`Super+End` cannot be".to_owned()));
    harness.run();
    harness.get_by_label("`Super+End` cannot be");
    harness.get_by_label("Add");
}

#[test]
fn a_template_that_is_not_picked_cannot_be_added_and_cancel_closes_it() {
    let (mut app, link) = window();
    let mut harness = harness_of(&mut app);
    click(&mut harness, "Key modes");
    click(&mut harness, "Add from a template…");
    click(&mut harness, "Add");
    assert_eq!(link.edits(), []);
    click(&mut harness, "Cancel");
    assert!(harness.query_by_label("Cancel").is_none());
}

#[test]
fn a_switch_is_given_a_command_and_has_no_trigger_to_type() {
    let (mut app, link) = window();
    let mut harness = harness_of(&mut app);
    click(&mut harness, "Switches");
    click(&mut harness, "The lid closes");
    assert!(harness.query_by_label("When pressed:").is_none());
    assert!(harness.query_by_label("Do nothing").is_none());
    retype(&mut harness, "Do:", "exec swaylock");
    click(&mut harness, "Apply");
    assert_eq!(
        link.edits(),
        [BindingEdit::Set {
            table: BindingTable::Switches,
            trigger: "lid-close".to_owned(),
            command: json!("exec swaylock"),
        }]
    );
}

#[test]
fn a_modifier_on_its_own_is_given_a_command_and_has_no_trigger_to_type() {
    let (mut app, link) = window();
    let mut harness = harness_of(&mut app);
    click(&mut harness, "Modifiers");
    assert!(harness.query_by_label("Add to Modifiers").is_none());
    click(&mut harness, "Super on its own");
    assert!(harness.query_by_label("When pressed:").is_none());
    retype(&mut harness, "Do:", "click-button root-menu");
    click(&mut harness, "Apply");
    assert_eq!(
        link.edits(),
        [BindingEdit::Set {
            table: BindingTable::Modifiers,
            trigger: "Super".to_owned(),
            command: json!("click-button root-menu"),
        }]
    );
}

#[test]
fn a_search_narrows_the_list() {
    let (mut app, _link) = window();
    let mut harness = harness_of(&mut app);
    retype(&mut harness, "Search:", "kitty");
    harness.get_by_label("Super+T");
    assert!(harness.query_by_label("Alt+F4").is_none());
}

#[test]
fn save_and_revert_wait_for_a_change() {
    let (mut app, link) = window();
    let mut harness = harness_of(&mut app);
    assert!(harness.get_by_label("Save").accesskit_node().is_disabled());
    link.tell(reading(true));
    harness.run();
    click(&mut harness, "Save");
    assert!(link.sent.borrow().contains(&Command::Save));
}

#[test]
fn restoring_the_built_ins_asks_first() {
    let (mut app, link) = window();
    let mut harness = harness_of(&mut app);
    click(&mut harness, "Restore built-in bindings…");
    assert_eq!(link.edits().len(), 0);
    click(&mut harness, "Restore");
    assert_eq!(link.edits(), [BindingEdit::RestoreBuiltIn {}]);
}

#[test]
fn the_keyboard_opens_a_binding_and_starts_in_its_first_field() {
    let (mut app, _link) = window();
    let mut harness = harness_of(&mut app);
    for _ in 0..20 {
        harness.key_press(egui::Key::Tab);
        harness.run();
        if harness.get_by_label("Alt+F4").is_focused() {
            break;
        }
    }
    harness.key_press(egui::Key::Enter);
    harness.run();
    harness.run();
    assert!(
        harness
            .get_by_role_and_label(egui::accesskit::Role::TextInput, "When pressed:")
            .is_focused()
    );
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(harness.query_by_label("Apply").is_none());
    harness.key_press_modifiers(
        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        egui::Key::Tab,
    );
    harness.run();
    // Backwards from the first tab goes round to the last.
    harness.get_by_label("Super on its own");
}
