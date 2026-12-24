//! The Global settings window's decisions, against a pretend vaht.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use serde_json::json;

use super::*;

/// A line to a pretend vaht.
///
/// What the window sends is kept, and what it is to be told is handed over.
#[derive(Debug, Clone, Default)]
struct FakeLink {
    /// What the window sent.
    sent: Rc<RefCell<Vec<Command>>>,
    /// What it has yet to be told.
    to_tell: Rc<RefCell<VecDeque<Update>>>,
}

impl Link for FakeLink {
    fn send(&self, command: Command) {
        self.sent.borrow_mut().push(command);
    }

    fn receive(&self) -> Option<Update> {
        self.to_tell.borrow_mut().pop_front()
    }
}

impl FakeLink {
    /// Has the window told `update` next.
    fn tell(&self, update: Update) {
        self.to_tell.borrow_mut().push_back(update);
    }
}

/// The schema of a small settings file.
fn schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "focus": {
                "type": "object",
                "description": "How focus works.",
                "properties": {
                    "raise_on_click": {
                        "type": "boolean", "default": true,
                        "description": "Whether clicking raises a window."
                    },
                    "model": { "enum": ["click", "sloppy"], "default": "click" },
                },
            },
            "device": {
                "type": "object",
                "additionalProperties": {
                    "type": "object",
                    "properties": { "tap": { "type": "boolean" } },
                },
            },
        },
    })
}

/// Returns what the settings say with focus following `model`.
fn focus_settings(model: &str) -> Value {
    json!({ "focus": { "raise_on_click": true, "model": model } })
}

/// Returns a reading of `value` over `defaults`, with `changed` keys not
/// written.
fn reading(value: Value, defaults: Value, changed: &[&str]) -> Update {
    Update::Reading {
        value,
        defaults,
        changed: changed
            .iter()
            .map(|key| ConfigPath::parse(key).expect("each changed key is a path"))
            .collect(),
        styles: Vec::new(),
        problems: Vec::new(),
    }
}

/// Returns a window's state told the schema and that the settings are at
/// their defaults, and the line it uses.
fn settings() -> (Settings<FakeLink>, FakeLink) {
    settings_of(schema(), focus_settings("click"))
}

/// Returns a window's state told `schema` and a reading of `value`, which
/// is also the default, and the line it uses.
fn settings_of(schema: Value, value: Value) -> (Settings<FakeLink>, FakeLink) {
    let link = FakeLink::default();
    link.tell(Update::Schema(schema));
    link.tell(reading(value.clone(), value, &[]));
    let mut state = Settings::new(link.clone(), Notifications::default());
    state.take_updates();
    (state, link)
}

/// Returns the setting at `key`.
fn setting(state: &Settings<FakeLink>, key: &str) -> Setting {
    let path = ConfigPath::parse(key).expect("the test's key is well-formed");
    state
        .editor()
        .and_then(|editor| editor.form().setting(&path))
        .expect("the setting")
        .clone()
}

/// Returns the edits the window sent.
fn edits_sent(link: &FakeLink) -> Vec<ConfigEdit> {
    link.sent
        .borrow()
        .iter()
        .filter_map(|command| match command {
            Command::Edit(edits) => Some(edits.clone()),
            Command::Reload
            | Command::Save
            | Command::Revert
            | Command::Run(_)
            | Command::SetBrightness(_) => None,
        })
        .flatten()
        .collect()
}

#[test]
fn it_waits_for_vaht_until_the_first_reading() {
    let state = Settings::new(FakeLink::default(), Notifications::default());
    assert_eq!(*state.status(), Status::Loading);
    assert!(!state.form_shape().has_form);
    let (state, _link) = settings();
    assert_eq!(*state.status(), Status::Ready);
    assert!(state.form_shape().has_form);
}

#[test]
fn a_value_chosen_is_shown_until_vaht_answers() {
    let (mut state, link) = settings();
    let model = setting(&state, "focus.model");
    state.edit(ConfigEdit::Set {
        path: model.path.clone(),
        value: json!("sloppy"),
    });
    assert_eq!(state.shown_value(&model), Some(&json!("sloppy")));
    assert!(!state.is_default(&model), "Reset is offered at once");
    assert_eq!(
        edits_sent(&link),
        [ConfigEdit::Set {
            path: model.path.clone(),
            value: json!("sloppy"),
        }]
    );
    link.tell(reading(
        focus_settings("sloppy"),
        focus_settings("click"),
        &["focus.model"],
    ));
    state.take_updates();
    assert_eq!(state.shown_value(&model), Some(&json!("sloppy")));
    assert!(state.is_unsaved(&model));
    assert_eq!(state.unsaved_count(), 1);
}

#[test]
fn a_reset_shows_the_default_until_vaht_answers() {
    let (mut state, link) = settings();
    link.tell(reading(
        focus_settings("sloppy"),
        focus_settings("click"),
        &[],
    ));
    state.take_updates();
    let model = setting(&state, "focus.model");
    assert!(!state.is_default(&model));
    state.edit(ConfigEdit::Unset {
        path: model.path.clone(),
    });
    assert_eq!(state.shown_value(&model), Some(&json!("click")));
}

#[test]
fn a_refusal_says_why_and_drops_what_was_pending() {
    let (mut state, link) = settings();
    let model = setting(&state, "focus.model");
    state.edit(ConfigEdit::Set {
        path: model.path.clone(),
        value: json!("sloppy"),
    });
    link.tell(Update::Refused("not a model".to_owned()));
    state.take_updates();
    assert_eq!(*state.status(), Status::Refused("not a model".to_owned()));
    assert_eq!(state.shown_value(&model), Some(&json!("click")));
    state.edit(ConfigEdit::Unset { path: model.path });
    assert_eq!(*state.status(), Status::Ready, "the next edit clears it");
}

#[test]
fn a_lost_connection_is_reported_and_stays_through_a_reading() {
    let (mut state, link) = settings();
    link.tell(Update::Disconnected(
        "vaht cannot be reached: closed".to_owned(),
    ));
    link.tell(reading(
        focus_settings("click"),
        focus_settings("click"),
        &[],
    ));
    state.take_updates();
    assert_eq!(
        *state.status(),
        Status::Disconnected("vaht cannot be reached: closed".to_owned())
    );
}

#[test]
fn save_and_revert_are_sent_only_with_changes() {
    let (mut state, link) = settings();
    state.save();
    state.revert();
    assert!(link.sent.borrow().is_empty(), "{:?}", link.sent.borrow());
    link.tell(reading(
        focus_settings("sloppy"),
        focus_settings("click"),
        &["focus.model"],
    ));
    state.take_updates();
    state.save();
    state.revert();
    assert_eq!(*link.sent.borrow(), [Command::Save, Command::Revert]);
}

#[test]
fn the_output_settings_window_is_opened_through_vaht() {
    let (state, link) = settings();
    state.open_output_settings();
    assert_eq!(
        *link.sent.borrow(),
        [Command::Run("output-settings".to_owned())]
    );
}

#[test]
fn a_search_narrows_the_form_and_its_shape() {
    let (mut state, _link) = settings();
    let model = setting(&state, "focus.model");
    let raise = setting(&state, "focus.raise_on_click");
    state.search("raise");
    let editor = state.editor().expect("the form");
    assert!(editor.is_shown(&raise));
    assert!(!editor.is_shown(&model));
    assert!(state.is_searching());
    assert_eq!(state.form_shape().search, "raise");
}

#[test]
fn a_search_made_before_the_form_arrives_applies_to_it() {
    let link = FakeLink::default();
    let mut state = Settings::new(link.clone(), Notifications::default());
    state.search("raise");
    link.tell(Update::Schema(schema()));
    link.tell(reading(
        focus_settings("click"),
        focus_settings("click"),
        &[],
    ));
    state.take_updates();
    let model = setting(&state, "focus.model");
    assert!(!state.editor().expect("the form").is_shown(&model));
}

#[test]
fn a_table_by_name_is_added_by_a_name_not_taken() {
    let mut value = focus_settings("click");
    value["device"] = json!({ "Mouse": {} });
    let (mut state, link) = settings_of(schema(), value);
    let device = setting(&state, "device");
    assert_eq!(state.scope_names(&device), ["Mouse"]);
    assert!(!state.can_add_scope(&device, " "));
    assert!(!state.can_add_scope(&device, "Mouse"));
    state.add_scope(&device, "Mouse");
    state.add_scope(&device, " Trackball ");
    assert_eq!(
        edits_sent(&link),
        [ConfigEdit::Set {
            path: ConfigPath::from_parts(vec!["device".to_owned(), "Trackball".to_owned()])
                .expect("the test's key is well-formed"),
            value: json!({}),
        }]
    );
}

#[test]
fn a_table_by_name_is_removed() {
    let mut value = focus_settings("click");
    value["device"] = json!({ "Mouse": {} });
    let (mut state, link) = settings_of(schema(), value);
    let device = setting(&state, "device");
    state.remove_scope(&device, "Mouse");
    assert_eq!(
        edits_sent(&link),
        [ConfigEdit::Unset {
            path: ConfigPath::from_parts(vec!["device".to_owned(), "Mouse".to_owned()])
                .expect("the test's key is well-formed"),
        }]
    );
}

#[test]
fn the_shape_changes_with_the_tables_there_are() {
    let (mut state, link) = settings();
    let before = state.form_shape();
    let mut value = focus_settings("click");
    value["device"] = json!({ "Mouse": {} });
    link.tell(reading(value, focus_settings("click"), &[]));
    state.take_updates();
    assert_ne!(state.form_shape(), before);
    link.tell(reading(
        focus_settings("sloppy"),
        focus_settings("click"),
        &[],
    ));
    state.take_updates();
    assert_eq!(state.form_shape(), before, "a value is no change of shape");
}

#[test]
fn a_setting_that_names_a_style_chooses_from_the_styles_there_are() {
    let schema = json!({
        "type": "object",
        "properties": {
            "menu_style": {
                "anyOf": [{ "type": "string" }, { "type": "null" }],
                "x-vaht-names": "styles",
            },
        },
    });
    let link = FakeLink::default();
    link.tell(Update::Schema(schema));
    link.tell(Update::Reading {
        value: json!({ "menu_style": null }),
        defaults: json!({ "menu_style": null }),
        changed: Vec::new(),
        styles: vec!["default".to_owned(), "nord".to_owned()],
        problems: Vec::new(),
    });
    let mut state = Settings::new(link, Notifications::default());
    state.take_updates();
    let style = setting(&state, "menu_style");
    assert_eq!(state.names_for(&style), ["default", "nord"]);
}

#[test]
fn the_brightness_follows_vaht_and_sets_it() {
    let (mut state, link) = settings();
    assert_eq!(state.shown_brightness(), None, "no backlight");
    link.tell(Update::Brightness(Some(40)));
    state.take_updates();
    assert_eq!(state.shown_brightness(), Some(40));
    state.set_brightness(40);
    state.set_brightness(41);
    assert_eq!(*link.sent.borrow(), [Command::SetBrightness(41)]);
    state.search("bright");
    assert_eq!(state.shown_brightness(), Some(41));
    state.search("focus");
    assert_eq!(state.shown_brightness(), None, "the search asks for else");
}

#[test]
fn what_vaht_left_out_of_its_files_is_counted() {
    let (mut state, link) = settings();
    assert_eq!(state.problems(), [] as [String; 0]);
    link.tell(Update::Reading {
        value: focus_settings("click"),
        defaults: focus_settings("click"),
        changed: Vec::new(),
        styles: Vec::new(),
        problems: vec!["settings.toml: taskbar.windows: unknown field".to_owned()],
    });
    state.take_updates();
    assert_eq!(
        problems_heading(state.problems()),
        "1 problem in the configuration files: what could be used is in effect"
    );
    assert_eq!(
        problems_heading(&["a".to_owned(), "b".to_owned()]),
        "2 problems in the configuration files: what could be used is in effect"
    );
}
