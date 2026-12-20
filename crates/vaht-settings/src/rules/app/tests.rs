use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use serde_json::json;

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

fn rules() -> Vec<Value> {
    vec![
        json!({ "match": { "app_id": "kitty" }, "sticky": true }),
        json!({ "match": { "app_id": "steam" }, "workspace": 2 }),
    ]
}

fn reading(is_changed: bool) -> Update {
    Update::Reading {
        rules: rules(),
        is_changed,
        problems: Vec::new(),
    }
}

/// Returns a window that has read the rules, and its line.
fn window() -> (RulesApp<FakeLink>, FakeLink) {
    let link = FakeLink::default();
    link.tell(reading(false));
    link.tell(Update::Windows(vec![OpenWindow {
        app_id: "foot".to_owned(),
        title: "shell".to_owned(),
    }]));
    (RulesApp::new(link.clone()), link)
}

fn harness_of(app: &mut RulesApp<FakeLink>) -> Harness<'_> {
    let mut harness = Harness::builder()
        .with_size(WINDOW_SIZE)
        .build_ui(|ui| app.show(ui));
    harness.run();
    harness
}

fn click(harness: &mut Harness<'_>, label: &str) {
    harness.get_by_label(label).scroll_to_me();
    harness.run();
    harness.get_by_label(label).click();
    harness.run();
}

const SECOND: &str = "2. app id steam: workspace 2";

#[test]
fn a_rule_picked_is_changed_and_applied() {
    let (mut app, link) = window();
    let mut harness = harness_of(&mut app);
    click(&mut harness, SECOND);
    // A rule can match the tag a program gives its window.
    harness.get_by_label("Window tag:");
    click(&mut harness, "Skipped when cycling");
    click(&mut harness, "Apply");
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
    let (mut app, link) = window();
    let mut harness = harness_of(&mut app);
    click(&mut harness, "Add rule");
    harness.get_by_label("Take from:").click();
    harness.run();
    click(&mut harness, "foot — shell");
    click(&mut harness, "Sticky");
    click(&mut harness, "Apply");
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
    let (mut app, link) = window();
    link.tell(Update::Asked("mpv".to_owned()));
    let harness = harness_of(&mut app);
    harness.get_by_label("New rule");
}

#[test]
fn alt_and_an_arrow_move_the_rule_picked() {
    let (mut app, link) = window();
    let mut harness = harness_of(&mut app);
    click(&mut harness, SECOND);
    harness.key_press_modifiers(egui::Modifiers::ALT, egui::Key::ArrowUp);
    harness.run();
    assert_eq!(link.edits(), [RuleEdit::Move { from: 1, to: 0 }]);
}

#[test]
fn what_vaht_refuses_stays_in_the_editor_with_the_reason() {
    let (mut app, link) = window();
    let mut harness = harness_of(&mut app);
    click(&mut harness, SECOND);
    click(&mut harness, "Apply");
    link.tell(Update::Refused("no".to_owned()));
    harness.run();
    harness.get_by_label("no");
    harness.get_by_label("Rule 2");
}

#[test]
fn save_waits_for_a_change_and_removing_every_rule_asks() {
    let (mut app, link) = window();
    let mut harness = harness_of(&mut app);
    assert!(harness.get_by_label("Save").accesskit_node().is_disabled());
    click(&mut harness, "Remove every rule…");
    assert_eq!(link.edits().len(), 0);
    click(&mut harness, "Restore");
    assert_eq!(link.edits(), [RuleEdit::RestoreBuiltIn {}]);
    link.tell(reading(true));
    harness.run();
    click(&mut harness, "Save");
    assert!(link.sent.borrow().contains(&Command::Save));
}

#[test]
fn a_window_picked_by_a_click_fills_the_application_and_offers_its_title() {
    let (mut app, link) = window();
    let mut harness = harness_of(&mut app);
    click(&mut harness, "Add rule");
    click(&mut harness, "Pick a window");
    assert!(link.sent.borrow().contains(&Command::Pick));
    harness.get_by_label("Click the window, or press Escape");
    assert!(harness.query_by_label("Pick a window").is_none());
    link.tell(Update::Picked(Some(OpenWindow {
        app_id: "mpv".to_owned(),
        title: "a film".to_owned(),
    })));
    harness.run();
    harness.get_by_label("Picked: a film");
    assert!(
        harness
            .query_by_label("Click the window, or press Escape")
            .is_none()
    );
    click(&mut harness, "Use title");
    click(&mut harness, "Sticky");
    click(&mut harness, "Apply");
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
    let (mut app, link) = window();
    let mut harness = harness_of(&mut app);
    click(&mut harness, "Add rule");
    click(&mut harness, "Pick a window");
    link.tell(Update::Picked(None));
    harness.run();
    harness.get_by_label("Pick a window");
    assert!(harness.query_by_label_contains("Picked:").is_none());
}
