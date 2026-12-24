use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use serde_json::json;
use vaht_ipc::{Binding, BindingList, MouseContext};
use vaht_settings_model::bindings::{CommandDraft, MouseChord};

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

/// Returns a window's state that has read the bindings, and its line.
fn window() -> (Bindings<FakeLink>, FakeLink) {
    let link = FakeLink::default();
    link.tell(reading(false));
    let mut bindings = Bindings::new(link.clone());
    assert!(bindings.take_updates());
    (bindings, link)
}

/// Returns a window's state that has read a key mode `power` with one key, whose
/// popup is titled "Power".
fn window_with_a_mode() -> (Bindings<FakeLink>, FakeLink) {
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
    let mut bindings = Bindings::new(link.clone());
    assert!(bindings.take_updates());
    (bindings, link)
}

/// Has the binding being edited do `line`.
fn command(bindings: &mut Bindings<FakeLink>, line: &str) {
    bindings.draft_mut().expect("a binding is edited").command = CommandDraft::Steps {
        steps: vec![line.to_owned()],
        repeat: None,
    };
}

#[test]
fn a_binding_opened_is_changed_and_its_editor_closes_once_vaht_has_it() {
    let (mut bindings, link) = window();
    bindings.open(&BindingTable::Keys, "Alt+F4");
    command(&mut bindings, "kill");
    bindings.act(Asked::Apply);
    assert_eq!(
        link.edits(),
        [BindingEdit::Set {
            table: BindingTable::Keys,
            trigger: "Alt+F4".to_owned(),
            command: json!("kill"),
        }]
    );
    assert!(bindings.editing().is_some(), "it waits for vaht");
    link.tell(Update::Edited);
    bindings.take_updates();
    assert!(bindings.editing().is_none());
}

#[test]
fn what_vaht_refuses_stays_in_the_editor_with_the_reason() {
    let (mut bindings, link) = window();
    bindings.open(&BindingTable::Keys, "Alt+F4");
    bindings.act(Asked::Apply);
    link.tell(Update::Refused("`nope` is not an action".to_owned()));
    bindings.take_updates();
    let editing = bindings.editing().expect("still edited");
    assert_eq!(editing.problem.as_deref(), Some("`nope` is not an action"));
}

#[test]
fn a_recorded_chord_fills_the_field_that_asked() {
    let (mut bindings, link) = window();
    bindings.add(BindingTable::Keys);
    bindings.record(0);
    assert!(link.sent.borrow().contains(&Command::Record));
    link.tell(Update::Recorded(Some("Super+Left".to_owned())));
    bindings.take_updates();
    command(&mut bindings, "show-desktop");
    bindings.act(Asked::Apply);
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
fn a_mouse_binding_is_made_from_its_chord() {
    let (mut bindings, link) = window();
    bindings.show_tab(Tab::Mouse);
    bindings.add(BindingTable::Mouse(MouseContext::Desktop));
    let draft = bindings.draft_mut().expect("a binding is edited");
    let mut chord = MouseChord::parse(&draft.triggers[0]).expect("a mouse chord");
    chord.modifiers[0] = true;
    draft.triggers[0] = chord.to_string();
    command(&mut bindings, "root-menu");
    bindings.act(Asked::Apply);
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
fn what_could_finish_a_line_is_asked_once_and_kept_for_it() {
    let (mut bindings, link) = window();
    bindings.open(&BindingTable::Keys, "Alt+F4");
    bindings.complete("work");
    bindings.complete("work");
    let asked = link
        .sent
        .borrow()
        .iter()
        .filter(|command| **command == Command::Complete("work".to_owned()))
        .count();
    assert_eq!(asked, 1);
    link.tell(Update::Completions {
        line: "work".to_owned(),
        names: vec!["workspace".to_owned()],
    });
    bindings.take_updates();
    let editing = bindings.editing().expect("still edited");
    let offer = editing.completion.offer("work").expect("words are offered");
    assert_eq!(offer.names, ["workspace"]);
}

#[test]
fn a_key_mode_is_added_by_a_name_no_other_has() {
    let (mut bindings, link) = window_with_a_mode();
    assert!(!bindings.add_mode("power"));
    assert!(!bindings.add_mode("  "));
    assert!(bindings.add_mode(" resize "));
    assert_eq!(
        link.edits(),
        [BindingEdit::AddMode {
            mode: "resize".to_owned()
        }]
    );
}

#[test]
fn a_key_mode_is_renamed_to_a_name_typed() {
    let (mut bindings, link) = window_with_a_mode();
    bindings.start_renaming("power");
    bindings.type_new_name(" ");
    bindings.rename();
    assert_eq!(link.edits(), [], "a blank name renames nothing");
    bindings.type_new_name("session");
    bindings.rename();
    assert_eq!(
        link.edits(),
        [BindingEdit::RenameMode {
            from: "power".to_owned(),
            to: "session".to_owned(),
        }]
    );
    assert!(bindings.renaming().is_none());
}

#[test]
fn a_key_modes_popup_title_is_changed_only_when_it_differs() {
    let (mut bindings, link) = window_with_a_mode();
    bindings.set_popup_title("power", " Power ");
    assert_eq!(link.edits(), []);
    bindings.set_popup_title("power", "Shut down");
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
fn when_a_popup_shows_is_chosen() {
    let (mut bindings, link) = window_with_a_mode();
    bindings.set_popup_show("power", Some(PopupShow::Never));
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
fn a_keys_popup_label_is_sent_with_the_binding() {
    let (mut bindings, link) = window_with_a_mode();
    bindings.show_tab(Tab::Modes);
    let table = BindingTable::KeyMode("power".to_owned());
    bindings.open(&table, "L");
    "Lock the screen".clone_into(&mut bindings.draft_mut().expect("the test began editing").label);
    bindings.act(Asked::Apply);
    let edits = link.edits();
    let Some(BindingEdit::SetPopup { popup, .. }) = edits.last() else {
        panic!("the popup is set last: {edits:?}");
    };
    assert_eq!(popup.labels["L"], "Lock the screen");
    assert_eq!(popup.title.as_deref(), Some("Power"));
}

/// Returns where the template named `name` is.
fn template(name: &str) -> usize {
    TEMPLATES
        .iter()
        .position(|template| template.name == name)
        .unwrap_or_else(|| panic!("no template is named {name}"))
}

#[test]
fn a_template_is_added_in_one_request_and_its_window_closes_when_vaht_has_it() {
    let (mut bindings, link) = window();
    bindings.open_templates();
    bindings.pick_template(template("Power"));
    bindings.add_template();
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
    bindings.take_updates();
    assert!(!bindings.templates().is_open);
}

#[test]
fn a_template_whose_name_is_taken_is_given_another_and_a_refusal_is_its_own() {
    let (mut bindings, link) = window_with_a_mode();
    bindings.open_templates();
    bindings.pick_template(template("Power"));
    bindings.add_template();
    let edits = link.edits();
    assert!(
        matches!(edits.first(), Some(BindingEdit::AddMode { mode }) if mode == "power-2"),
        "{edits:?}"
    );
    link.tell(Update::Refused("`Super+End` cannot be".to_owned()));
    bindings.take_updates();
    let templates = bindings.templates();
    assert!(templates.is_open);
    assert_eq!(templates.problem.as_deref(), Some("`Super+End` cannot be"));
    assert_eq!(bindings.status(), &Status::Ready);
}

#[test]
fn a_recorded_chord_is_the_templates_hotkey_while_it_asked() {
    let (mut bindings, link) = window();
    bindings.open_templates();
    bindings.pick_template(template("Power"));
    bindings.record_hotkey();
    link.tell(Update::Recorded(Some("Super+P".to_owned())));
    bindings.take_updates();
    let hotkey = bindings
        .templates()
        .draft
        .as_ref()
        .map(|draft| draft.hotkey.clone());
    assert_eq!(hotkey.as_deref(), Some("Super+P"));
}

#[test]
fn nothing_is_added_before_a_template_is_picked() {
    let (mut bindings, link) = window();
    bindings.open_templates();
    bindings.add_template();
    assert_eq!(link.edits(), []);
    bindings.close_templates();
    assert!(!bindings.templates().is_open);
}

#[test]
fn a_switch_is_given_a_command_with_its_trigger_fixed() {
    let (mut bindings, link) = window();
    bindings.show_tab(Tab::Switches);
    bindings.open(&BindingTable::Switches, "lid-close");
    assert!(
        bindings
            .editing()
            .is_some_and(|editing| editing.draft.has_fixed_trigger())
    );
    command(&mut bindings, "exec swaylock");
    bindings.act(Asked::Apply);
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
fn a_search_narrows_the_list_and_holds_through_a_reading() {
    let (mut bindings, link) = window();
    bindings.search_for("kitty");
    let triggers = |bindings: &Bindings<FakeLink>| -> Vec<String> {
        bindings.model().groups(Tab::Keys)[0]
            .rows
            .iter()
            .map(|row| row.binding.trigger.clone())
            .collect()
    };
    assert_eq!(triggers(&bindings), ["Super+T"]);
    link.tell(reading(true));
    bindings.take_updates();
    assert_eq!(triggers(&bindings), ["Super+T"]);
}

#[test]
fn another_tab_leaves_the_binding_being_edited_and_goes_round() {
    let (mut bindings, _link) = window();
    bindings.open(&BindingTable::Keys, "Alt+F4");
    bindings.step_tab(Tab::ALL.len() - 1);
    assert_eq!(bindings.tab(), Tab::Modifiers);
    assert!(bindings.editing().is_none());
}

#[test]
fn removing_a_binding_sends_it_and_closes_the_editor() {
    let (mut bindings, link) = window();
    bindings.open(&BindingTable::Keys, "Alt+F4");
    bindings.act(Asked::Remove);
    assert_eq!(
        link.edits(),
        [BindingEdit::Remove {
            table: BindingTable::Keys,
            trigger: "Alt+F4".to_owned(),
        }]
    );
    assert!(bindings.editing().is_none());
}

#[test]
fn a_trigger_taken_away_ends_its_recording_and_reshapes_the_fields() {
    let (mut bindings, _link) = window();
    bindings.add(BindingTable::Keys);
    bindings.reshape(|draft| draft.triggers.push(String::new()));
    bindings.record(1);
    bindings.reshape(|draft| {
        draft.triggers.remove(1);
    });
    let editing = bindings.editing().expect("the test began editing");
    assert_eq!(editing.recording, None);
    assert_eq!(editing.shape, 2);
}

#[test]
fn restoring_the_built_ins_sends_it_and_closes_the_editor() {
    let (mut bindings, link) = window();
    bindings.open(&BindingTable::Keys, "Alt+F4");
    bindings.restore();
    assert_eq!(link.edits(), [BindingEdit::RestoreBuiltIn {}]);
    assert!(bindings.editing().is_none());
}
