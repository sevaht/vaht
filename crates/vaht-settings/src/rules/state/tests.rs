use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use serde_json::json;
use vaht_settings_model::rules::{KEYS, MatcherFields};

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
    fn edits(&self) -> Vec<RuleEdit> {
        self.sent
            .take()
            .into_iter()
            .flat_map(|command| {
                if let Command::Edit(edits) = command {
                    edits
                } else {
                    Vec::new()
                }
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

fn reading(is_changed: bool) -> Update {
    Update::Reading {
        rules: vec![
            json!({ "match": { "app_id": "kitty" }, "sticky": true }),
            json!({ "match": { "app_id": "steam" }, "workspace": 2 }),
        ],
        is_changed,
        problems: Vec::new(),
    }
}

/// Returns a window's state that has read the rules, and its line.
fn rules() -> (Rules<FakeLink>, FakeLink) {
    let link = FakeLink::default();
    link.tell(reading(false));
    link.tell(Update::Windows(vec![OpenWindow {
        app_id: "foot".to_owned(),
        title: "shell".to_owned(),
    }]));
    let mut rules = Rules::new(link.clone());
    assert!(rules.take_updates());
    (rules, link)
}

/// Returns the key titled `title`.
fn key(title: &str) -> &'static vaht_settings_model::rules::KeySpec {
    KEYS.iter()
        .find(|spec| spec.title == title)
        .unwrap_or_else(|| panic!("no key is titled {title}"))
}

/// Returns the conditions of the rule being edited.
fn fields(rules: &mut Rules<FakeLink>) -> &mut MatcherFields {
    match &mut rules.draft_mut().expect("a rule is edited").matcher {
        MatcherDraft::Fields(fields) => fields,
        MatcherDraft::Written(_) => panic!("the conditions are in fields"),
    }
}

#[test]
fn a_rule_opened_is_changed_and_applied() {
    let (mut rules, link) = rules();
    rules.open(1);
    rules
        .draft_mut()
        .expect("a rule is edited")
        .set(key("Skipped when cycling"), true);
    rules.act(Asked::Apply);
    assert_eq!(
        link.edits(),
        [RuleEdit::Replace {
            at: 1,
            rule: json!({
                "match": { "app_id": "steam" },
                "workspace": 2,
                "hidden_from_cycling": true,
            }),
        }]
    );
}

#[test]
fn a_new_rule_takes_an_open_windows_application() {
    let (mut rules, link) = rules();
    rules.add();
    rules.take_application_of(0);
    rules
        .draft_mut()
        .expect("a rule is edited")
        .set(key("Sticky"), true);
    rules.act(Asked::Apply);
    assert_eq!(
        link.edits(),
        [RuleEdit::Insert {
            at: None,
            rule: json!({ "match": { "app_id": "foot" }, "sticky": true }),
        }]
    );
}

#[test]
fn a_rule_asked_for_a_window_opens_filled_in() {
    let (mut rules, link) = rules();
    link.tell(Update::Asked("mpv".to_owned()));
    rules.take_updates();
    assert_eq!(rules.editing_at(), None);
    assert_eq!(fields(&mut rules).app_id.text, "mpv");
}

#[test]
fn a_rule_moved_stays_in_the_editor_where_it_went() {
    let (mut rules, link) = rules();
    rules.open(1);
    rules.act(Asked::Up);
    assert_eq!(link.edits(), [RuleEdit::Move { from: 1, to: 0 }]);
    link.tell(Update::Edited);
    rules.take_updates();
    assert_eq!(rules.editing_at(), Some(0));
}

#[test]
fn the_first_rule_does_not_move_up_nor_the_last_down() {
    let (mut rules, link) = rules();
    rules.open(0);
    rules.act(Asked::Up);
    rules.open(1);
    rules.act(Asked::Down);
    assert_eq!(link.edits(), []);
}

#[test]
fn what_vaht_refuses_stays_in_the_editor_with_the_reason() {
    let (mut rules, link) = rules();
    rules.open(1);
    rules.act(Asked::Apply);
    link.tell(Update::Refused("no".to_owned()));
    rules.take_updates();
    let editing = rules.editing().expect("the rule is still edited");
    assert_eq!(editing.problem.as_deref(), Some("no"));
    assert_eq!(editing.draft.at, Some(1));
    assert_eq!(rules.status(), &Status::Ready);
}

#[test]
fn a_refusal_of_nothing_pending_is_the_windows_to_show() {
    let (mut rules, link) = rules();
    rules.save();
    link.tell(Update::Refused("no".to_owned()));
    rules.take_updates();
    assert_eq!(rules.status(), &Status::Refused("no".to_owned()));
}

#[test]
fn restoring_removes_every_rule_and_closes_the_editor() {
    let (mut rules, link) = rules();
    rules.open(0);
    rules.restore();
    assert_eq!(link.edits(), [RuleEdit::RestoreBuiltIn {}]);
    link.tell(Update::Edited);
    link.tell(reading(true));
    rules.take_updates();
    assert!(rules.editing().is_none());
    assert!(rules.is_changed());
}

#[test]
fn a_rule_changed_by_another_hand_closes_the_editor() {
    let (mut rules, link) = rules();
    rules.open(1);
    link.tell(Update::Reading {
        rules: vec![json!({ "match": { "app_id": "kitty" }, "sticky": true })],
        is_changed: true,
        problems: Vec::new(),
    });
    rules.take_updates();
    assert!(rules.editing().is_none());
}

#[test]
fn a_window_picked_by_a_click_fills_the_application_and_offers_its_title() {
    let (mut rules, link) = rules();
    rules.add();
    rules.pick();
    assert!(link.sent.borrow().contains(&Command::Pick));
    assert!(rules.picking().is_waiting);
    link.tell(Update::Picked(Some(OpenWindow {
        app_id: "mpv".to_owned(),
        title: "a film".to_owned(),
    })));
    rules.take_updates();
    assert!(!rules.picking().is_waiting);
    rules.use_picked_title();
    rules
        .draft_mut()
        .expect("a rule is edited")
        .set(key("Sticky"), true);
    rules.act(Asked::Apply);
    assert_eq!(
        link.edits(),
        [RuleEdit::Insert {
            at: None,
            rule: json!({ "match": { "app_id": "mpv", "title": "a film" }, "sticky": true }),
        }]
    );
}

#[test]
fn a_pick_that_ends_with_no_window_changes_nothing() {
    let (mut rules, link) = rules();
    rules.add();
    rules.pick();
    link.tell(Update::Picked(None));
    rules.take_updates();
    assert!(!rules.picking().is_waiting);
    assert!(rules.picking().picked.is_none());
    assert_eq!(fields(&mut rules).app_id.text, "");
}

#[test]
fn revert_closes_the_editor() {
    let (mut rules, link) = rules();
    rules.open(0);
    rules.revert();
    assert!(rules.editing().is_none());
    assert!(link.sent.borrow().contains(&Command::Revert));
}
